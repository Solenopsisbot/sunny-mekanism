// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The reactor's saved contents (`common/content/fission/FissionReactorCache`).
//!
//! A broken reactor keeps its damage, its burn rate, the two partial millibucket counters, its
//! running flag and its force-disabled flag; the four tanks and the heat capacitor are the
//! framework's five cached substances. When two reactors merge their caches merge too: the damage
//! and the burn rate take the higher value, the two partials add, and the two flags or together.
//!
//! # The burn rate's sentinel
//!
//! Java starts `rateLimit` at `NO_RATE_LIMIT_SET` (`-1`) so a cache that never had one applied reads
//! the configured default instead, while one saved at exactly zero stays zero. [`Self::rate_limit`]
//! keeps the sentinel and [`Self::resolved_rate_limit`] substitutes the default, as
//! `getRateLimit()` does.

use crate::reactor::{CachedFissionState, FissionReactorMultiblockData};
use mekanism_api::serialization_constants as keys;
use mekanism_generators::GeneratorsConfig;
use mekanism_multiblock::cache::{BaseMultiblockCache, MultiblockCache, RejectContents};
use mekanism_multiblock::data::MultiblockData;
use mod_api::{Compound, JavaString, ServerHost, Tag, TransactionContext};
use std::any::Any;
use std::sync::Arc;

/// `FissionReactorCache.NO_RATE_LIMIT_SET`: the burn rate a cache that never had one is.
pub const NO_RATE_LIMIT_SET: f64 = -1.0;

/// The reactor's saved state (`FissionReactorCache`).
pub struct FissionReactorCache {
    base: BaseMultiblockCache,
    reactor_damage: f64,
    rate_limit: f64,
    burn_remaining: f64,
    partial_waste: f64,
    active: bool,
    force_disable: bool,
    /// The module's live settings, which a cache with no saved burn rate reads.
    config: Arc<GeneratorsConfig>,
}

impl FissionReactorCache {
    /// An empty cache whose unsaved burn rate is `config`'s default.
    pub fn new(config: Arc<GeneratorsConfig>) -> Self {
        Self {
            base: BaseMultiblockCache::with_default_prefabs(),
            reactor_damage: crate::reactor::DEFAULT_REACTOR_DAMAGE,
            rate_limit: NO_RATE_LIMIT_SET,
            burn_remaining: crate::reactor::DEFAULT_BURN_REMAINING,
            partial_waste: crate::reactor::DEFAULT_PARTIAL_WASTE,
            active: crate::reactor::DEFAULT_ACTIVE,
            force_disable: crate::reactor::DEFAULT_FORCE_DISABLE,
            config,
        }
    }

    /// The cache's containers, for a caller that wants to read them.
    pub const fn contents(&self) -> &BaseMultiblockCache {
        &self.base
    }

    /// `getRateLimit`: the saved rate, or the configured default when one was never set.
    pub fn resolved_rate_limit(&self) -> f64 {
        if self.rate_limit == NO_RATE_LIMIT_SET {
            self.config.default_burn_rate.get()
        } else {
            self.rate_limit
        }
    }

    /// The damage the cache holds.
    pub const fn reactor_damage(&self) -> f64 {
        self.reactor_damage
    }

    /// The burn rate the cache holds, sentinel included.
    pub const fn rate_limit(&self) -> f64 {
        self.rate_limit
    }

    /// The fuel the last burn could not take out, `0..1`.
    pub const fn burn_remaining(&self) -> f64 {
        self.burn_remaining
    }

    /// The waste that did not fit, `0..1`.
    pub const fn partial_waste(&self) -> f64 {
        self.partial_waste
    }

    /// Whether the reactor was running.
    pub const fn active(&self) -> bool {
        self.active
    }

    /// Whether the reactor was forced off.
    pub const fn force_disable(&self) -> bool {
        self.force_disable
    }
}

use mekanism_multiblock::cache::CacheResult;

impl MultiblockCache for FissionReactorCache {
    /// `apply`: hand the scalars to the data's next tick, after Java's own clamps.
    ///
    /// `MultiblockCache.apply` takes the data read-only, so the values travel in the data's
    /// [`CachedFissionState`] slot, which [`FissionReactorMultiblockData`]'s tick takes before
    /// anything can read them (`crates/mekanism-multiblocks/PORTING.md` §2's reading, kept here).
    fn apply(
        &mut self,
        data: &dyn MultiblockData,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        if !host.transaction_matches(Some(tx)) {
            return Err(mod_api::InvalidTransactionContext.into());
        }
        self.base.apply_to(data, host, tx)?;
        if let Some(reactor) = data.as_any().downcast_ref::<FissionReactorMultiblockData>() {
            let max = f64::from(reactor.max_burn_rate());
            let rate_limit = self.resolved_rate_limit();
            reactor.set_pending_state(CachedFissionState {
                reactor_damage: self.reactor_damage,
                rate_limit: rate_limit.clamp(0.0, max),
                burn_remaining: self.burn_remaining,
                partial_waste: self.partial_waste,
                active: self.active,
                force_disable: self.force_disable,
            });
        }
        Ok(())
    }

    /// `sync`: copy the data's scalars into the cache (`FissionReactorCache.java:57-65`).
    ///
    /// Uses [`FissionReactorMultiblockData::effective_cached_state`] so a save or break that
    /// happens after `apply` and before the reactor's first tick never overwrites restored scalars
    /// with uninitialized defaults.
    fn sync(
        &mut self,
        data: &dyn MultiblockData,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        if !host.transaction_matches(Some(tx)) {
            return Err(mod_api::InvalidTransactionContext.into());
        }
        self.base.sync_from(data, host, tx)?;
        if let Some(reactor) = data.as_any().downcast_ref::<FissionReactorMultiblockData>() {
            let state = reactor.effective_cached_state();
            self.reactor_damage = state.reactor_damage;
            self.rate_limit = state.rate_limit;
            self.burn_remaining = state.burn_remaining;
            self.partial_waste = state.partial_waste;
            self.force_disable = state.force_disable;
            self.active = state.active;
        }
        Ok(())
    }

    /// `merge`: the higher damage and burn rate, the partials added, the flags or-ed.
    fn merge(
        &mut self,
        other: &dyn MultiblockCache,
        reject: &mut RejectContents,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> CacheResult {
        if let Some(other) = other.as_any().downcast_ref::<FissionReactorCache>() {
            self.base.merge_from(&other.base, reject, host, tx)?;
            self.reactor_damage = self.reactor_damage.max(other.reactor_damage);
            self.rate_limit = self.rate_limit.max(other.rate_limit);
            self.burn_remaining += other.burn_remaining;
            self.partial_waste += other.partial_waste;
            self.active |= other.active;
            self.force_disable |= other.force_disable;
        }
        Ok(())
    }

    /// `load`.
    fn load(&mut self, host: &mut dyn ServerHost, tag: &Compound) -> CacheResult {
        self.base.load_tag(host, tag)?;
        self.reactor_damage = read_double(tag, keys::REACTOR_DAMAGE)
            .unwrap_or(crate::reactor::DEFAULT_REACTOR_DAMAGE);
        self.rate_limit = read_double(tag, keys::INJECTION_RATE).unwrap_or(NO_RATE_LIMIT_SET);
        self.burn_remaining =
            read_double(tag, keys::BURN_TIME).unwrap_or(crate::reactor::DEFAULT_BURN_REMAINING);
        self.partial_waste =
            read_double(tag, keys::PARTIAL_WASTE).unwrap_or(crate::reactor::DEFAULT_PARTIAL_WASTE);
        self.force_disable =
            read_bool(tag, keys::DISABLED).unwrap_or(crate::reactor::DEFAULT_FORCE_DISABLE);
        self.active = read_bool(tag, keys::ACTIVE).unwrap_or(crate::reactor::DEFAULT_ACTIVE);
        Ok(())
    }

    /// `save`.
    fn save(&self, host: &mut dyn ServerHost) -> CacheResult<Compound> {
        let mut tag = self.base.save_tag(host)?;
        tag.insert(
            JavaString::from(keys::REACTOR_DAMAGE),
            Tag::Double(self.reactor_damage.to_bits()),
        );
        tag.insert(
            JavaString::from(keys::INJECTION_RATE),
            Tag::Double(self.rate_limit.to_bits()),
        );
        tag.insert(
            JavaString::from(keys::BURN_TIME),
            Tag::Double(self.burn_remaining.to_bits()),
        );
        tag.insert(
            JavaString::from(keys::PARTIAL_WASTE),
            Tag::Double(self.partial_waste.to_bits()),
        );
        tag.insert(
            JavaString::from(keys::DISABLED),
            Tag::Byte(i8::from(self.force_disable)),
        );
        tag.insert(
            JavaString::from(keys::ACTIVE),
            Tag::Byte(i8::from(self.active)),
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

/// `input.getDoubleOr(key, fallback).isPresent()`.
fn read_double(tag: &Compound, key: &str) -> Option<f64> {
    match tag.get(&JavaString::from(key)) {
        Some(Tag::Double(bits)) => Some(f64::from_bits(*bits)),
        _ => None,
    }
}

/// `input.getBooleanOr(key, fallback)`.
fn read_bool(tag: &Compound, key: &str) -> Option<bool> {
    match tag.get(&JavaString::from(key)) {
        Some(Tag::Byte(value)) => Some(*value != 0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::chemical::{ChemicalResource, ids as chemical_ids};
    use mekanism_api::datamaps::chemical::attribute::ChemicalRadioactivity;
    use mekanism_api::heat::{AMBIENT_TEMP, HeatCapacitor, HeatHandler};
    use mekanism_api::registries;
    use mekanism_api::resource::ResourceContainer;
    use mekanism_helpers::math::voxel::VoxelCuboid;
    use mekanism_multiblock::valve::Valves;
    use mod_api::testing::FakeHost;
    use mod_api::{BlockPos, FluidIdentity, FluidResource, FluidStack, HostTransaction};

    fn make_reactor(
        assemblies: i32,
        config: Arc<GeneratorsConfig>,
    ) -> FissionReactorMultiblockData {
        let mut reactor = FissionReactorMultiblockData::new(AMBIENT_TEMP, config, None);
        reactor.set_assemblies(assemblies);
        reactor.set_surface_area(assemblies * 6);
        reactor.set_volume(27);
        reactor.base_mut().set_shape(Some(VoxelCuboid::new(
            BlockPos::new(0, 0, 0),
            BlockPos::new(2, 2, 2),
        )));
        let locations = (0..3)
            .flat_map(|x| (0..3).flat_map(move |y| (0..3).map(move |z| BlockPos::new(x, y, z))))
            .collect();
        reactor
            .base_mut()
            .adopt(locations, Default::default(), Valves::new());
        reactor.base_mut().set_formed_force(true);
        reactor.on_created();
        reactor
    }

    /// `FissionReactorCache.java:42-87`: full save -> NBT -> reload -> apply -> sync round-trip
    /// preserving radioactive fuel/waste, coolant/steam, heat capacitor, rate clamping, and
    /// un-ticked pending scalar preservation.
    #[test]
    fn cache_round_trip_preserves_tanks_heat_and_unticked_pending_scalars() {
        let mut host = FakeHost::new();
        host.data_maps.set(
            registries::keys::CHEMICAL,
            ChemicalRadioactivity::ID,
            &[(
                chemical_ids::NUCLEAR_WASTE,
                ChemicalRadioactivity::new(0.01).unwrap().to_tag(),
            )],
        );
        let config = Arc::new(GeneratorsConfig::default());
        let mut source = make_reactor(4, Arc::clone(&config));
        let fuel = ChemicalResource::parse(chemical_ids::FISSILE_FUEL).unwrap();
        let waste = ChemicalResource::parse(chemical_ids::NUCLEAR_WASTE).unwrap();
        let steam = ChemicalResource::parse(chemical_ids::STEAM).unwrap();
        let water = FluidResource::of(&FluidStack {
            fluid: FluidIdentity::of_name("minecraft:water").unwrap(),
            amount: 1,
            components: None,
        });
        source
            .fuel_tank
            .set_contents_parts(Some(fuel), 1_234, None)
            .unwrap();
        source
            .waste_tank
            .set_contents_parts(Some(waste), 567, None)
            .unwrap();
        source
            .heated_coolant_tank
            .set_contents_parts(Some(steam), 8_900, None)
            .unwrap();
        source
            .coolant_tank
            .fluid_tank()
            .set_contents_parts(Some(water), 45_000, None)
            .unwrap();
        source
            .heat_capacitor
            .set_heat_and_capacity(950.0 * 27_000.0, 27_000.0, &mut host)
            .unwrap();
        source.reactor_damage = 37.5;
        source.set_rate_limit(3.5);
        source.burn_remaining = 0.25;
        source.partial_waste = 0.75;
        source.set_active(true);

        // Sync to cache and save to NBT.
        let mut cache = FissionReactorCache::new(Arc::clone(&config));
        host.transaction(|host, tx| -> Result<(), ()> {
            cache.sync(&source, host, tx).unwrap();
            Ok(())
        })
        .unwrap();
        let saved = cache.save(&mut host).unwrap();

        // Reload into a fresh cache and apply to a smaller 2-assembly reactor (`maxBurnRate = 2`).
        let mut reloaded = FissionReactorCache::new(Arc::clone(&config));
        reloaded.load(&mut host, &saved).unwrap();
        let mut smaller = make_reactor(2, Arc::clone(&config));
        host.transaction(|host, tx| -> Result<(), ()> {
            reloaded.apply(&smaller, host, tx).unwrap();
            Ok(())
        })
        .unwrap();

        // Sync BEFORE `smaller.tick()` runs: must preserve the clamped restored scalars instead of
        // overwriting them with defaults!
        let mut before_tick_sync = FissionReactorCache::new(Arc::clone(&config));
        host.transaction(|host, tx| -> Result<(), ()> {
            before_tick_sync.sync(&smaller, host, tx).unwrap();
            Ok(())
        })
        .unwrap();
        assert_eq!(before_tick_sync.reactor_damage(), 37.5);
        assert_eq!(
            before_tick_sync.rate_limit(),
            2.0,
            "rate limit clamped to smaller reactor maxBurnRate=2"
        );
        assert_eq!(before_tick_sync.burn_remaining(), 0.25);
        assert_eq!(before_tick_sync.partial_waste(), 0.75);
        assert!(before_tick_sync.active());
        assert!(!before_tick_sync.force_disable());

        // Now tick once to drain pending scalars into live fields and verify every container.
        assert!(
            !smaller.tick(),
            "hostless MultiblockData::tick returns false after draining pending state"
        );
        assert_eq!(smaller.reactor_damage, 37.5);
        assert_eq!(smaller.rate_limit, 2.0);
        assert_eq!(smaller.burn_remaining, 0.25);
        assert_eq!(smaller.partial_waste, 0.75);
        assert!(smaller.is_active());
        assert_eq!(smaller.fuel_tank.amount_as_long(), 1_234);
        assert_eq!(smaller.waste_tank.amount_as_long(), 567);
        assert_eq!(smaller.heated_coolant_tank.amount_as_long(), 8_900);
        assert_eq!(smaller.coolant_tank.fluid_tank().amount_as_long(), 45_000);
        assert!((smaller.heat_capacitor.temperature(&mut host) - 950.0).abs() < 1e-6);
    }

    /// `FissionReactorCache.java:48-53`: applying a cache with `force_disable = true` and
    /// `active = true` forces `active = false` so a forced-off reactor never restarts.
    #[test]
    fn applying_force_disabled_cache_keeps_reactor_inactive() {
        let mut host = FakeHost::new();
        let config = Arc::new(GeneratorsConfig::default());
        let mut cache = FissionReactorCache::new(Arc::clone(&config));
        let tag = Compound::from([
            (
                JavaString::from(keys::REACTOR_DAMAGE),
                Tag::Double(105.0_f64.to_bits()),
            ),
            (
                JavaString::from(keys::INJECTION_RATE),
                Tag::Double(0.5_f64.to_bits()),
            ),
            (JavaString::from(keys::ACTIVE), Tag::Byte(1)),
            (JavaString::from(keys::DISABLED), Tag::Byte(1)),
        ]);
        cache.load(&mut host, &tag).unwrap();
        let mut reactor = make_reactor(2, Arc::clone(&config));
        host.transaction(|host, tx| -> Result<(), ()> {
            cache.apply(&reactor, host, tx).unwrap();
            Ok(())
        })
        .unwrap();
        assert!(!reactor.tick());
        assert!(reactor.is_force_disabled());
        assert!(!reactor.is_active());
        assert_eq!(reactor.reactor_damage, 105.0);
    }
}
