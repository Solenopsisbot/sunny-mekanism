// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What survives a fusion reactor's restructure (`common/content/fusion/FusionReactorCache`).
//!
//! When a reactor is broken and rebuilt — or two reactors are merged — the containers are merged by
//! [`BaseMultiblockCache`], and the three scalars Java keeps are merged here:
//!
//! - the plasma temperature takes the **hottest** of the merged reactors (`Math.max`), because
//!   losing the plasma's heat to a rebuild would make a reactor colder than it was;
//! - the injection rate takes the **larger** rate, whose derived water and steam capacities the
//!   reactor then recomputes;
//! - burning is `|=`, so a burning reactor stays alight.
//!
//! A value that was never set is `-1` (`NO_PLASMA_TEMPERATURE_SET`, `NO_INJECTION_RATE_SET`) so a
//! fresh cache does not overwrite its reactor with a zero temperature.

use crate::config::DEFAULT_BURNING;
use crate::data::FusionReactorMultiblockData;
use crate::math::defaulted_injection_rate;
use mekanism_api::serialization_constants;
use mekanism_multiblock::cache::{BaseMultiblockCache, MultiblockCache, RejectContents};
use mekanism_multiblock::data::MultiblockData;
use mod_api::{Compound, JavaString, ServerHost, Tag, TransactionContext};
use std::any::Any;

/// `FusionReactorCache.NO_PLASMA_TEMPERATURE_SET`.
pub const NO_PLASMA_TEMPERATURE_SET: f64 = -1.0;

/// `FusionReactorCache.NO_INJECTION_RATE_SET`.
pub const NO_INJECTION_RATE_SET: i32 = -1;

/// The scalars a fusion reactor's cache carries (`FusionReactorCache`'s fields).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FusionScalars {
    /// The plasma temperature (`plasmaTemperature`), `-1` when never set.
    pub plasma_temperature: f64,
    /// The injection rate (`injectionRate`), `-1` when never set.
    pub injection_rate: i32,
    /// Whether the reactor was burning (`burning`).
    pub burning: bool,
}

impl Default for FusionScalars {
    fn default() -> Self {
        Self {
            plasma_temperature: NO_PLASMA_TEMPERATURE_SET,
            injection_rate: NO_INJECTION_RATE_SET,
            burning: DEFAULT_BURNING,
        }
    }
}

impl FusionScalars {
    /// `getInjectionRate`: the configured rate, or the default when the cache never set one.
    ///
    /// A rate set *down to zero* is kept: only the unsaved `-1` falls back to the default.
    pub fn injection_rate(&self) -> i32 {
        defaulted_injection_rate(self.injection_rate)
    }
}

/// A fusion reactor's saved scalars (`FusionReactorCache`).
pub struct FusionCache {
    base: BaseMultiblockCache,
    scalars: FusionScalars,
}

impl Default for FusionCache {
    fn default() -> Self {
        Self::new()
    }
}

impl FusionCache {
    /// An empty cache.
    pub fn new() -> Self {
        Self {
            base: BaseMultiblockCache::with_default_prefabs(),
            scalars: FusionScalars::default(),
        }
    }

    /// The scalars the cache carries.
    pub const fn scalars(&self) -> FusionScalars {
        self.scalars
    }

    /// Puts `scalars` in the cache, which is what [`MultiblockCache::sync`] does from a reactor and
    /// what a caller restoring an already-read cache does with it.
    pub fn set_scalars(&mut self, scalars: FusionScalars) {
        self.scalars = scalars;
    }
}

use mekanism_multiblock::cache::CacheResult;

impl MultiblockCache for FusionCache {
    fn apply(
        &mut self,
        data: &dyn MultiblockData,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        self.base.apply_to(data, host, tx)?;
        let Some(reactor) = data.as_any().downcast_ref::<FusionReactorMultiblockData>() else {
            return Ok(());
        };
        // `FusionReactorCache.java:38-43`: apply plasma temp, injection rate (with tank clamp),
        // burning flag, and snapshot temperatures immediately inside `tx`.
        if self.scalars.plasma_temperature >= 0.0 {
            reactor.set_plasma_temperature_tx(self.scalars.plasma_temperature, host, tx)?;
        }
        reactor.set_injection_rate_shared(self.scalars.injection_rate(), Some((host, tx)))?;
        reactor.set_burning_tx(self.scalars.burning, host, tx)?;
        reactor.update_temperatures_shared(host);
        Ok(())
    }

    fn sync(
        &mut self,
        data: &dyn MultiblockData,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        self.base.sync_from(data, host, tx)?;
        if let Some(reactor) = data.as_any().downcast_ref::<FusionReactorMultiblockData>() {
            self.scalars = FusionScalars {
                plasma_temperature: reactor.plasma_temperature(),
                injection_rate: reactor.injection_rate(),
                burning: reactor.is_burning(),
            };
        }
        Ok(())
    }

    fn merge(
        &mut self,
        other: &dyn MultiblockCache,
        reject: &mut RejectContents,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        if let Some(other) = other.as_any().downcast_ref::<FusionCache>() {
            self.base.merge_from(&other.base, reject, host, tx)?;
            self.scalars.plasma_temperature = self
                .scalars
                .plasma_temperature
                .max(other.scalars.plasma_temperature);
            self.scalars.injection_rate = self
                .scalars
                .injection_rate
                .max(other.scalars.injection_rate);
            self.scalars.burning |= other.scalars.burning;
        }
        Ok(())
    }

    fn load(&mut self, host: &mut dyn ServerHost, tag: &Compound) -> CacheResult {
        self.base.load_tag(host, tag)?;
        let plasma_temperature =
            match tag.get(&JavaString::from(serialization_constants::PLASMA_TEMP)) {
                Some(Tag::Double(bits)) => f64::from_bits(*bits),
                _ => NO_PLASMA_TEMPERATURE_SET,
            };
        let injection_rate =
            match tag.get(&JavaString::from(serialization_constants::INJECTION_RATE)) {
                Some(Tag::Int(value)) => *value,
                _ => NO_INJECTION_RATE_SET,
            };
        let burning = match tag.get(&JavaString::from(serialization_constants::BURNING)) {
            Some(Tag::Byte(value)) => *value != 0,
            _ => DEFAULT_BURNING,
        };
        self.scalars = FusionScalars {
            plasma_temperature,
            injection_rate,
            burning,
        };
        Ok(())
    }

    fn save(&self, host: &mut dyn ServerHost) -> CacheResult<Compound> {
        let mut tag = self.base.save_tag(host)?;
        tag.insert(
            JavaString::from(serialization_constants::PLASMA_TEMP),
            Tag::Double(self.scalars.plasma_temperature.to_bits()),
        );
        tag.insert(
            JavaString::from(serialization_constants::INJECTION_RATE),
            Tag::Int(self.scalars.injection_rate),
        );
        tag.insert(
            JavaString::from(serialization_constants::BURNING),
            Tag::Byte(i8::from(self.scalars.burning)),
        );
        Ok(tag)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::DEFAULT_TEMPERATURE;
    use mekanism_api::AutomationType;
    use mekanism_api::chemical::{ChemicalResource, ids};
    use mekanism_api::energy::EnergyContainer;
    use mekanism_api::heat::{HeatCapacitor, HeatHandler};
    use mekanism_api::resource::ResourceContainer;
    use mekanism_generators::GeneratorsConfig;
    use mod_api::testing::FakeHost;
    use mod_api::{FluidIdentity, FluidResource, FluidStack, HostTransaction};
    use std::sync::Arc;

    fn formed_reactor() -> FusionReactorMultiblockData {
        let mut reactor = FusionReactorMultiblockData::new(
            Arc::new(GeneratorsConfig::default()),
            DEFAULT_TEMPERATURE,
            Arc::new(|_, _| true),
            crate::data::no_attributes(),
        );
        reactor.base_mut().set_formed_force(true);
        reactor.sync_form();
        reactor
    }

    fn chem(id: &str) -> ChemicalResource {
        ChemicalResource::parse(id).expect("valid chemical id")
    }

    fn water() -> FluidResource {
        FluidResource::of(&FluidStack {
            fluid: FluidIdentity::of_name("minecraft:water").expect("water id"),
            amount: 1,
            components: None,
        })
    }

    /// `FusionReactorCache.java:36-68`: syncing, saving to NBT, loading into a fresh cache, and
    /// applying to a new reactor retains plasma temperature, casing heat, burning, injection rate,
    /// and all three fuel tanks (deuterium, tritium, D-T fuel) plus water, steam, and energy
    /// immediately — before any tick runs.
    #[test]
    fn loaded_cache_retains_temperature_burning_and_all_fuel_amounts_immediately() {
        let mut host = FakeHost::new();
        let mut source = formed_reactor();
        let deuterium = chem(ids::DEUTERIUM);
        let tritium = chem(ids::TRITIUM);
        let dt_fuel = chem(ids::FUSION_FUEL);
        let steam = chem(ids::STEAM);
        let water_res = water();

        host.transaction(|host, tx| -> Result<(), ()> {
            assert!(source.set_injection_rate(12, Some((host, tx))).unwrap());
            assert_eq!(
                source
                    .deuterium_tank
                    .insert(&deuterium, 340, host, tx, AutomationType::Internal),
                Ok(340)
            );
            assert_eq!(
                source
                    .tritium_tank
                    .insert(&tritium, 520, host, tx, AutomationType::Internal),
                Ok(520)
            );
            assert_eq!(
                source
                    .fuel_tank
                    .insert(&dt_fuel, 180, host, tx, AutomationType::Internal),
                Ok(180)
            );
            assert_eq!(
                source
                    .water_tank
                    .insert(&water_res, 250_000, host, tx, AutomationType::Internal),
                Ok(250_000)
            );
            assert_eq!(
                source
                    .steam_tank
                    .insert(&steam, 750_000, host, tx, AutomationType::Internal),
                Ok(750_000)
            );
            assert_eq!(
                source
                    .energy_container
                    .insert_energy(12_345, host, tx, AutomationType::Internal),
                Ok(12_345)
            );
            source
                .heat_capacitor
                .set_heat(1_500_000.0, Some((host, tx)))
                .unwrap();
            source.set_plasma_temperature_tx(2.75e8, host, tx).unwrap();
            source.set_burning_tx(true, host, tx).unwrap();
            Ok(())
        })
        .unwrap();

        let mut saved_cache = FusionCache::new();
        host.transaction(|host, tx| -> Result<(), ()> {
            saved_cache.sync(&source, host, tx).unwrap();
            Ok(())
        })
        .unwrap();
        let nbt = saved_cache.save(&mut host).unwrap();

        let mut loaded = FusionCache::new();
        loaded.load(&mut host, &nbt).unwrap();
        assert_eq!(loaded.scalars().plasma_temperature, 2.75e8);
        assert_eq!(loaded.scalars().injection_rate, 12);
        assert!(loaded.scalars().burning);

        let restored = formed_reactor();
        host.transaction(|host, tx| -> Result<(), ()> {
            loaded.apply(&restored, host, tx).unwrap();
            Ok(())
        })
        .unwrap();

        // Immediately after `apply`, with no tick run yet (`FusionReactorCache.java:38-43`):
        assert_eq!(restored.plasma_temperature(), 2.75e8);
        assert_eq!(restored.last_plasma_temperature(), 2.75e8);
        assert_eq!(restored.heat_capacitor.temperature(&mut host), 1_500_000.0);
        assert_eq!(restored.last_case_temperature(), 1_500_000.0);
        assert!(restored.is_burning());
        assert_eq!(restored.injection_rate(), 12);
        assert_eq!(restored.max_water(), 12_000_000);
        assert_eq!(restored.max_steam(), 1_200_000_000);
        assert_eq!(restored.deuterium_tank.amount_as_long(), 340);
        assert_eq!(restored.tritium_tank.amount_as_long(), 520);
        assert_eq!(restored.fuel_tank.amount_as_long(), 180);
        assert_eq!(restored.water_tank.amount_as_long(), 250_000);
        assert_eq!(restored.steam_tank.amount_as_long(), 750_000);
        assert_eq!(restored.energy_container.amount_as_long(), 12_345);
    }

    /// Aborting a formation transaction that called `FusionCache::apply` rolls back plasma
    /// temperature, burning, injection rate, derived water/steam capacities, and all fuel tanks.
    #[test]
    fn aborted_cache_apply_rolls_back_temperature_rate_burning_and_fuels() {
        let mut host = FakeHost::new();
        let source = formed_reactor();
        let deuterium = chem(ids::DEUTERIUM);
        let tritium = chem(ids::TRITIUM);
        let dt_fuel = chem(ids::FUSION_FUEL);
        host.transaction(|host, tx| -> Result<(), ()> {
            source
                .set_injection_rate_shared(20, Some((host, tx)))
                .unwrap();
            source
                .deuterium_tank
                .insert(&deuterium, 400, host, tx, AutomationType::Internal)
                .unwrap();
            source
                .tritium_tank
                .insert(&tritium, 300, host, tx, AutomationType::Internal)
                .unwrap();
            source
                .fuel_tank
                .insert(&dt_fuel, 200, host, tx, AutomationType::Internal)
                .unwrap();
            source.set_plasma_temperature_tx(4.2e8, host, tx).unwrap();
            source.set_burning_tx(true, host, tx).unwrap();
            Ok(())
        })
        .unwrap();

        let mut cache = FusionCache::new();
        host.transaction(|host, tx| -> Result<(), ()> {
            cache.sync(&source, host, tx).unwrap();
            Ok(())
        })
        .unwrap();

        let target = formed_reactor();
        let aborted: Result<(), mod_api::TransactionError<&'static str>> =
            host.transaction(|host, tx| {
                cache.apply(&target, host, tx).unwrap();
                assert_eq!(target.plasma_temperature(), 4.2e8);
                assert_eq!(target.injection_rate(), 20);
                assert!(target.is_burning());
                assert_eq!(target.deuterium_tank.amount_as_long(), 400);
                Err("abort formation")
            });
        assert!(aborted.is_err());

        assert_eq!(target.plasma_temperature(), DEFAULT_TEMPERATURE);
        assert_eq!(target.injection_rate(), 2);
        assert_eq!(target.max_water(), 0);
        assert_eq!(target.max_steam(), 0);
        assert!(!target.is_burning());
        assert_eq!(target.deuterium_tank.amount_as_long(), 0);
        assert_eq!(target.tritium_tank.amount_as_long(), 0);
        assert_eq!(target.fuel_tank.amount_as_long(), 0);
    }

    /// `FusionReactorCache.merge` (`:28-33`): merges two caches taking `max` plasma temperature,
    /// `max` injection rate, `|=` burning, and combining fuel tanks while recording overflow
    /// rejects above tank capacity (`1_000` mB).
    #[test]
    fn merged_caches_retain_fuels_and_report_overflow_rejects() {
        let mut host = FakeHost::new();
        let deuterium = chem(ids::DEUTERIUM);
        let tritium = chem(ids::TRITIUM);
        let dt_fuel = chem(ids::FUSION_FUEL);

        let r1 = formed_reactor();
        let r2 = formed_reactor();
        host.transaction(|host, tx| -> Result<(), ()> {
            r1.deuterium_tank
                .insert(&deuterium, 700, host, tx, AutomationType::Internal)
                .unwrap();
            r1.tritium_tank
                .insert(&tritium, 400, host, tx, AutomationType::Internal)
                .unwrap();
            r1.fuel_tank
                .insert(&dt_fuel, 250, host, tx, AutomationType::Internal)
                .unwrap();
            r1.set_plasma_temperature_tx(3.5e8, host, tx).unwrap();
            r1.set_injection_rate_shared(6, Some((host, tx))).unwrap();

            r2.deuterium_tank
                .insert(&deuterium, 600, host, tx, AutomationType::Internal)
                .unwrap();
            r2.tritium_tank
                .insert(&tritium, 300, host, tx, AutomationType::Internal)
                .unwrap();
            r2.fuel_tank
                .insert(&dt_fuel, 150, host, tx, AutomationType::Internal)
                .unwrap();
            r2.set_plasma_temperature_tx(1.2e8, host, tx).unwrap();
            r2.set_injection_rate_shared(16, Some((host, tx))).unwrap();
            r2.set_burning_tx(true, host, tx).unwrap();
            Ok(())
        })
        .unwrap();

        let mut c1 = FusionCache::new();
        let mut c2 = FusionCache::new();
        let mut reject = RejectContents::new();
        host.transaction(|host, tx| -> Result<(), ()> {
            c1.sync(&r1, host, tx).unwrap();
            c2.sync(&r2, host, tx).unwrap();
            c1.merge(&c2, &mut reject, host, tx).unwrap();
            Ok(())
        })
        .unwrap();

        let mut merged = formed_reactor();
        host.transaction(|host, tx| -> Result<(), ()> {
            c1.apply(&merged, host, tx).unwrap();
            mekanism_multiblock::data::clamp_contents(&mut merged, host, tx).unwrap();
            Ok(())
        })
        .unwrap();

        assert_eq!(merged.plasma_temperature(), 3.5e8);
        assert_eq!(merged.injection_rate(), 16);
        assert!(merged.is_burning());
        // `MultiblockCache.merge` adds into unbounded cache tanks (700 + 600 = 1300 mB), and
        // `MultiblockData.onCreated` (`clamp_contents`) clamps to the reactor's 1000 mB tank.
        assert_eq!(merged.deuterium_tank.amount_as_long(), 1_000);
        assert_eq!(merged.tritium_tank.amount_as_long(), 700);
        assert_eq!(merged.fuel_tank.amount_as_long(), 400);
        assert!(reject.rejected_chemicals.is_empty());

        // Merging incompatible chemicals in the same tank index records them in `RejectContents`.
        let mut conflicting = FusionCache::new();
        let mut reject_conflict = RejectContents::new();
        host.transaction(|host, tx| -> Result<(), ()> {
            conflicting.sync(&r1, host, tx).unwrap();
            // Overwrite tank 0 of `conflicting` with tritium so it conflicts with `c1`'s deuterium.
            conflicting.base.chemical_tanks[0]
                .set_contents(
                    mekanism_api::resource::LargeResourceStack::of(tritium.clone(), 250).unwrap(),
                    Some((host, tx)),
                )
                .unwrap();
            c1.merge(&conflicting, &mut reject_conflict, host, tx)
                .unwrap();
            Ok(())
        })
        .unwrap();
        assert_eq!(reject_conflict.rejected_chemicals.len(), 1);
        assert_eq!(
            reject_conflict.rejected_chemicals[0].0.id().as_str(),
            ids::TRITIUM
        );
        assert_eq!(reject_conflict.rejected_chemicals[0].1, 250);
    }
}
