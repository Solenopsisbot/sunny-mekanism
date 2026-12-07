// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The fusion reactor's behaviour, against Mekanism's numbers.
//!
//! Every expected value is Mekanism's: the formulas in `FusionReactorMultiblockData`, the config
//! defaults in `GeneratorsConfig.java:193-210`, and `HeatUtils`'s two constants. The arithmetic is
//! written out beside each claim so a reader can check it without running anything.

use crate::cache::{FusionCache, FusionScalars, NO_INJECTION_RATE_SET, NO_PLASMA_TEMPERATURE_SET};
use crate::data::{
    FusionIo, FusionReactorMultiblockData, Hohlraum, NoAdjacentHeat, TICKS_PER_SECOND,
};
use crate::math::{BURN_TEMPERATURE, DEFAULT_TEMPERATURE};
use crate::tile::{FusionReactorLogic, LogicAdapter};
use mekanism_api::AutomationType;
use mekanism_api::chemical::{ChemicalResource, ids};
use mekanism_api::energy::{EnergyContainer, EnergyHandler};
use mekanism_api::heat::HeatCapacitor;
use mekanism_api::resource::ResourceContainer;
use mekanism_generators::GeneratorsConfig;
use mekanism_multiblock::cache::MultiblockCache;
use mekanism_multiblock::data::MultiblockData;
use mekanism_multiblocks::output::Outputs;
use mod_api::prelude::ItemsHost;
use mod_api::testing::FakeHost;
use mod_api::{
    Compound, Direction, FluidIdentity, FluidResource, FluidStack, HostTransaction, Identifier,
    ItemResource, ItemStack, ResourceHandler, TransactionContext,
};
use std::sync::Arc;

/// The fusion fuel resource.
fn chemical(id: &str) -> ChemicalResource {
    ChemicalResource::parse(id).expect("a chemical id")
}

/// The water fluid, without a registry lookup (`FluidIdentity.of_name`).
fn water() -> FluidResource {
    FluidResource::of(&FluidStack {
        fluid: FluidIdentity::of_name("minecraft:water").expect("a fluid name"),
        amount: 1,
        components: None,
    })
}

/// A reactor with no structure yet.
fn reactor() -> FusionReactorMultiblockData {
    FusionReactorMultiblockData::new(
        Arc::new(GeneratorsConfig::default()),
        DEFAULT_TEMPERATURE,
        Arc::new(|_, _| true),
        crate::data::no_attributes(),
    )
}

/// A reactor whose form state is open, so its tanks accept contents.
fn formed() -> FusionReactorMultiblockData {
    let mut reactor = reactor();
    reactor.base_mut().set_formed_force(true);
    // The tanks are gated on the form state, which `tick` syncs from the framework's flag.
    reactor.tick();
    reactor
}

/// Fills a chemical tank, internally.
fn fill(
    host: &mut FakeHost,
    tank: &dyn ResourceContainer<ChemicalResource>,
    resource: &ChemicalResource,
    amount: i32,
) {
    host.transaction(|host, tx| -> Result<(), ()> {
        assert_eq!(
            tank.insert(resource, amount, host, tx, AutomationType::Internal),
            Ok(amount)
        );
        Ok(())
    })
    .unwrap();
}

/// `setInjectionRate(rate, transaction)` inside a root transaction.
fn set_rate(reactor: &mut FusionReactorMultiblockData, host: &mut FakeHost, rate: i32) -> bool {
    let mut changed = false;
    host.transaction(|host, tx| -> Result<(), ()> {
        changed = reactor.set_injection_rate(rate, Some((host, tx))).unwrap();
        Ok(())
    })
    .unwrap();
    changed
}

/// A Hohlraum holding `fuel` millibuckets of fusion fuel.
struct TestHohlraum(i32);

impl Hohlraum for TestHohlraum {
    fn extract_fuel(
        &self,
        _host: &mut dyn mod_api::ServerHost,
        _tx: &TransactionContext,
        _slot: &Arc<mekanism_inventory::slot::basic::BasicInventorySlot>,
        max: i32,
    ) -> i32 {
        self.0.min(max)
    }
}

/// One server tick of the reactor, through a root transaction.
fn tick(
    reactor: &mut FusionReactorMultiblockData,
    host: &mut FakeHost,
    hohlraum: &dyn Hohlraum,
) -> bool {
    let mut energy: Outputs<dyn EnergyHandler> = Outputs::new();
    let mut chemicals: Outputs<dyn ResourceHandler<ChemicalResource>> = Outputs::new();
    let mut adjacent = NoAdjacentHeat;
    host.transaction(|host, tx| -> Result<bool, ()> {
        let mut io = FusionIo {
            energy_outputs: &mut energy,
            chemical_outputs: &mut chemicals,
            adjacent_heat: &mut adjacent,
            hohlraum,
        };
        Ok(reactor.tick_server(host, tx, &mut io).unwrap())
    })
    .expect("the tick commits")
}

/// The Hohlraum item, resolved by the one list of ids these tests use.
fn hohlraum_item(host: &mut FakeHost) -> ItemResource {
    let id = Identifier::parse("mekanismgenerators:hohlraum").unwrap();
    let _ = host.registries.resolve_items([id.clone()]);
    let key = host.item_key(&id).expect("resolved hohlraum");
    ItemResource::of(&ItemStack::new(key, 1).unwrap())
}

/// Puts one Hohlraum in the reactor slot.
fn hold_hohlraum(reactor: &mut FusionReactorMultiblockData, host: &mut FakeHost) {
    let item = hohlraum_item(host);
    host.transaction(|host, tx| -> Result<(), ()> {
        assert_eq!(
            reactor
                .reactor_slot
                .insert(&item, 1, host, tx, AutomationType::Internal),
            Ok(1)
        );
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_fresh_reactor_has_no_water_or_steam_capacity_until_its_rate_changes() {
    // `setInjectionRate` only recomputes `maxWater`/`maxSteam` when the rate changes, and a fresh
    // reactor is already at the default rate of 2: its tanks have zero capacity until a player sets
    // a rate. Mekanism's `FusionReactorCache.apply` asks for the default too, which changes
    // nothing.
    let reactor = formed();
    let host = FakeHost::new();
    assert_eq!(reactor.injection_rate(), 2);
    assert_eq!(reactor.max_water(), 0);
    assert_eq!(reactor.max_steam(), 0);
    // The three fuel tanks are always `fuelCapacity`, and the buffer `energyCapacity`.
    assert_eq!(reactor.deuterium_tank.capacity_as_long(&host, None), 1_000);
    assert_eq!(reactor.tritium_tank.capacity_as_long(&host, None), 1_000);
    assert_eq!(reactor.fuel_tank.capacity_as_long(&host, None), 1_000);
    assert_eq!(reactor.energy_container.capacity_as_long(), 1_000_000_000);
}

#[test]
fn a_rate_change_recomputes_the_capacities_and_clamps_the_tanks() {
    let mut reactor = formed();
    let mut host = FakeHost::new();
    let steam = chemical(ids::STEAM);
    // A rate of 4: 4 · 1 000 000 mB of water, 4 · 100 000 000 mB of steam.
    assert!(set_rate(&mut reactor, &mut host, 4));
    assert_eq!(reactor.injection_rate(), 4);
    assert_eq!(reactor.max_water(), 4_000_000);
    assert_eq!(reactor.max_steam(), 400_000_000);
    assert_eq!(reactor.water_tank.capacity_as_long(&host, None), 4_000_000);
    assert_eq!(
        reactor.steam_tank.capacity_as_long(&host, Some(&steam)),
        400_000_000
    );
    // The same rate again changes nothing (`if (injectionRate != rate)`).
    assert!(!set_rate(&mut reactor, &mut host, 4));
    // Zero is a real rate: the capacities go to zero and the tanks are clamped with them.
    fill(&mut host, reactor.steam_tank.as_ref(), &steam, 500);
    assert!(set_rate(&mut reactor, &mut host, 0));
    assert_eq!(reactor.max_steam(), 0);
    assert!(reactor.steam_tank.is_empty());
}

#[test]
fn a_reactor_above_ignition_injects_then_burns_a_unit_a_degree() {
    // `injectFuel` moves `min(tankNeed, 2·min(deut, trit), rate)`: two at the default rate, one
    // millibucket a side. `burnFuel` then burns `clamp(plasma − 1e8, 0, tank)`: 40 units for a
    // plasma 40 K above ignition, which adds `40 · 10 000 000 / 100` = 4 000 000 K.
    let mut reactor = formed();
    let mut host = FakeHost::new();
    let fuel = chemical(ids::FUSION_FUEL);
    fill(&mut host, reactor.fuel_tank.as_ref(), &fuel, 50);
    fill(
        &mut host,
        reactor.deuterium_tank.as_ref(),
        &chemical(ids::DEUTERIUM),
        100,
    );
    fill(
        &mut host,
        reactor.tritium_tank.as_ref(),
        &chemical(ids::TRITIUM),
        100,
    );
    reactor.set_plasma_temperature(BURN_TEMPERATURE + 40.0);
    reactor.set_burning(true);

    tick(&mut reactor, &mut host, &TestHohlraum(0));

    // Injection: +2 into the fuel tank, −1 from each side; then 40 burned.
    assert_eq!(reactor.fuel_tank.amount_as_int(), 50 + 2 - 40);
    assert_eq!(reactor.deuterium_tank.amount_as_int(), 99);
    assert_eq!(reactor.tritium_tank.amount_as_int(), 99);
    // The burn's 4 000 000 K, then the plasma→casing transfer `0.2 · (104 000 040 − 300)` =
    // 20 799 948 J, which is 207 999.48 K of plasma, all in Java's order and types.
    let burned = BURN_TEMPERATURE + 40.0 + 4_000_000.0;
    let plasma_case_heat = 0.2 * (burned - DEFAULT_TEMPERATURE);
    assert_eq!(
        reactor.plasma_temperature(),
        burned - plasma_case_heat / 100.0
    );
    assert!(reactor.is_burning());
    assert_eq!(reactor.last_burned(), 40);
}

#[test]
fn a_reactor_below_ignition_goes_out() {
    let mut reactor = formed();
    let mut host = FakeHost::new();
    let fuel = chemical(ids::FUSION_FUEL);
    fill(&mut host, reactor.fuel_tank.as_ref(), &fuel, 500);
    reactor.set_plasma_temperature(BURN_TEMPERATURE - 1.0);
    reactor.set_burning(true);

    tick(&mut reactor, &mut host, &TestHohlraum(100));

    assert!(!reactor.is_burning());
    assert_eq!(reactor.last_burned(), 0);
    // The fuel was left alone, and the heat transfer still ran.
    assert_eq!(reactor.fuel_tank.amount_as_int(), 500);
    assert!(reactor.plasma_temperature() < BURN_TEMPERATURE);
}

#[test]
fn the_casing_radiates_a_tenth_of_its_heat_and_makes_five_percent_of_it() {
    // A plasma at 200 000 000 K over a casing at the ambient 300 K:
    //   plasma → casing: 0.2 · (200e6 − 300) = 39 999 940 J, i.e. 399 999.4 K out of the plasma;
    //   casing → air:    0.1 · 39 999 940 = 3 999 994 J, of which
    //                    (int) (3 999 994 · 0.05) = 199 999 J is the thermocouple's.
    let mut reactor = formed();
    let mut host = FakeHost::new();
    reactor.set_plasma_temperature(2.0e8);

    tick(&mut reactor, &mut host, &TestHohlraum(0));

    let plasma_case = 0.2 * (2.0e8 - DEFAULT_TEMPERATURE);
    let case_after_transfer = DEFAULT_TEMPERATURE + plasma_case;
    let case_air = 0.1 * (case_after_transfer - DEFAULT_TEMPERATURE);
    assert!((reactor.last_plasma_temperature() - (2.0e8 - plasma_case / 100.0)).abs() < 1.0e-3);
    assert!((reactor.last_case_temperature() - (case_after_transfer - case_air)).abs() < 1.0e-3);
    assert!((reactor.last_environment_loss - case_air).abs() < 1.0e-3);
    // Nothing touched a neighbour or the water, so the transfer loss is zero.
    assert_eq!(reactor.last_transfer_loss, 0.0);
    // The energy in the buffer is this tick's thermocouple: `(int) (3 999 994 · 0.05)`, from the
    // heat the casing radiated before it lost it, not from the temperature it ended at.
    assert_eq!(reactor.energy_container.amount_as_long(), 199_999);
    assert_eq!(
        reactor.energy_container.amount_as_long(),
        i64::from(crate::math::thermocouple_energy(
            &GeneratorsConfig::default(),
            case_air
        ))
    );
}

#[test]
fn water_cooling_turns_the_casing_heat_into_steam() {
    // A reactor at a rate of 4 (water 4 000 000 mB, steam 400 000 000 mB) with the casing and the
    // plasma both at 10 000 300 K, so nothing flows between them: casing → water is
    // `0.3 · (10 000 300 − 300)` = 3 000 000 J, which vaporises
    // `(int) (0.2 · 3 000 000 / 10)` = 60 000 mB of water.
    let mut reactor = formed();
    let mut host = FakeHost::new();
    assert!(set_rate(&mut reactor, &mut host, 4));
    let water = water();
    host.transaction(|host, tx| -> Result<(), ()> {
        assert_eq!(
            reactor
                .water_tank
                .insert(&water, 1_000_000, host, tx, AutomationType::Internal),
            Ok(1_000_000)
        );
        Ok(())
    })
    .unwrap();
    reactor.set_plasma_temperature(10_000_300.0);
    host.transaction(|host, tx| -> Result<(), ()> {
        reactor
            .heat_capacitor
            .set_heat(10_000_300.0, Some((host, tx)))
            .expect("a valid heat");
        Ok(())
    })
    .unwrap();

    tick(&mut reactor, &mut host, &TestHohlraum(0));

    assert_eq!(reactor.steam_tank.amount_as_int(), 60_000);
    assert_eq!(reactor.water_tank.amount_as_int(), 1_000_000 - 60_000);
    // The heat the water took is `60 000 · 10 / 0.2` = 3 000 000 J, all of it reported as the
    // tick's transfer loss (plus the air path's own, which the casing still loses).
    assert!(reactor.last_transfer_loss >= 3_000_000.0 - 1.0e-3);
    assert_eq!(reactor.max_steam(), 400_000_000);
}

#[test]
fn a_hohlraum_ignites_the_reaction_and_is_consumed() {
    // `vaporiseHohlraum`: a held Hohlraum gives the fuel tank up to its need and is consumed,
    // which sets burning, and the burn then runs in the same tick.
    let mut host = FakeHost::new();
    let mut reactor = formed();
    hold_hohlraum(&mut reactor, &mut host);
    reactor.set_plasma_temperature(BURN_TEMPERATURE + 40.0);

    tick(&mut reactor, &mut host, &TestHohlraum(100));

    assert!(reactor.reactor_slot.is_empty());
    assert!(reactor.is_burning());
    // 100 mB arrived and 40 were burned. Nothing is injected: `injectFuel` needs deuterium and
    // tritium, and this reactor holds neither.
    assert_eq!(reactor.fuel_tank.amount_as_int(), 100 - 40);
    assert_eq!(reactor.deuterium_tank.amount_as_int(), 0);
}

#[test]
fn a_hohlraum_with_no_fuel_leaves_the_reaction_cold() {
    let mut host = FakeHost::new();
    let mut reactor = formed();
    hold_hohlraum(&mut reactor, &mut host);
    reactor.set_plasma_temperature(BURN_TEMPERATURE + 40.0);

    tick(&mut reactor, &mut host, &TestHohlraum(0));

    assert!(!reactor.is_burning());
    // It gave nothing, so nothing was consumed.
    assert!(!reactor.reactor_slot.is_empty());
    assert_eq!(reactor.fuel_tank.amount_as_int(), 0);
}

#[test]
fn the_cache_takes_the_hottest_temperature_the_larger_rate_and_either_burning() {
    let mut hot = FusionCache::new();
    let mut cold = FusionCache::new();
    hot.set_scalars(FusionScalars {
        plasma_temperature: 5.0e8,
        injection_rate: 8,
        burning: false,
    });
    cold.set_scalars(FusionScalars {
        plasma_temperature: 1.0e8,
        injection_rate: 12,
        burning: true,
    });
    let mut host = FakeHost::new();
    let mut reject = mekanism_multiblock::cache::RejectContents::new();
    host.transaction(|host, tx| -> Result<(), ()> {
        hot.merge(&cold, &mut reject, host, tx).unwrap();
        Ok(())
    })
    .unwrap();
    // `Math.max` for the temperature and the rate, `|=` for burning.
    assert_eq!(hot.scalars().plasma_temperature, 5.0e8);
    assert_eq!(hot.scalars().injection_rate, 12);
    assert!(hot.scalars().burning);
}

#[test]
fn a_cache_that_never_set_a_rate_answers_the_default() {
    assert_eq!(FusionScalars::default().injection_rate(), 2);
    assert_eq!(
        FusionScalars {
            injection_rate: 0,
            ..FusionScalars::default()
        }
        .injection_rate(),
        0
    );
    assert_eq!(
        FusionScalars::default().plasma_temperature,
        NO_PLASMA_TEMPERATURE_SET
    );
    assert_eq!(
        FusionScalars::default().injection_rate,
        NO_INJECTION_RATE_SET
    );
}

#[test]
fn the_cache_saves_and_loads_its_three_scalars() {
    let mut cache = FusionCache::new();
    cache.set_scalars(FusionScalars {
        plasma_temperature: 2.5e8,
        injection_rate: 6,
        burning: true,
    });
    let mut host = FakeHost::new();
    let tag = cache.save(&mut host).unwrap();
    let mut loaded = FusionCache::new();
    loaded.load(&mut host, &tag).unwrap();
    assert_eq!(
        loaded.scalars(),
        FusionScalars {
            plasma_temperature: 2.5e8,
            injection_rate: 6,
            burning: true
        }
    );
    // A missing tag falls back to the sentinels, not to zero.
    loaded.load(&mut host, &Compound::new()).unwrap();
    assert_eq!(loaded.scalars(), FusionScalars::default());
}

#[test]
fn applying_a_cache_sets_the_rate_and_temperature_at_once() {
    // `FusionReactorCache.java:36-44`: `apply` sets plasma temp, injection rate (with tank
    // clamp), burning flag, and snapshot temperatures immediately inside the transaction.
    let mut reactor = formed();
    let mut cache = FusionCache::new();
    cache.set_scalars(FusionScalars {
        plasma_temperature: 3.0e8,
        injection_rate: 10,
        burning: true,
    });
    let mut host = FakeHost::new();
    host.transaction(|host, tx| -> Result<(), ()> {
        cache.apply(&reactor, host, tx).unwrap();
        Ok(())
    })
    .unwrap();
    assert_eq!(reactor.injection_rate(), 10);
    assert_eq!(reactor.max_water(), 10_000_000);
    assert_eq!(reactor.plasma_temperature(), 3.0e8);
    assert_eq!(reactor.last_plasma_temperature(), 3.0e8);
    assert!(reactor.is_burning());

    tick(&mut reactor, &mut host, &TestHohlraum(0));

    // The tick's heat transfer moved the plasma down from 3.0e8.
    assert!(reactor.plasma_temperature() < 3.0e8);
    assert!(reactor.plasma_temperature() > 2.9e8);
    // `sync` puts the reactor's live values back in the cache.
    host.transaction(|host, tx| -> Result<(), ()> {
        cache.sync(&reactor, host, tx).unwrap();
        Ok(())
    })
    .unwrap();
    assert_eq!(cache.scalars().injection_rate, 10);
    assert_eq!(
        cache.scalars().plasma_temperature,
        reactor.plasma_temperature()
    );
}

#[test]
fn the_update_tag_carries_the_plasma_temperature_and_burning() {
    let mut reactor = formed();
    let mut host = FakeHost::new();
    reactor.set_plasma_temperature(1.25e8);
    reactor.set_burning(true);
    reactor.update_temperatures(&mut host);
    let mut tag = Compound::new();
    reactor.write_update_tag(&mut tag);

    let mut client = self::reactor();
    client.read_update_tag(&tag);
    assert_eq!(client.last_plasma_temperature(), 1.25e8);
    assert!(client.is_burning());
    // A tag with neither key falls back to the ambient and not burning.
    client.read_update_tag(&Compound::new());
    assert_eq!(client.last_plasma_temperature(), DEFAULT_TEMPERATURE);
    assert!(!client.is_burning());
}

#[test]
fn the_death_zone_is_the_hole_inside_the_casing() {
    use mekanism_helpers::math::voxel::VoxelCuboid;

    let mut reactor = reactor();
    reactor.base_mut().set_shape(Some(VoxelCuboid::new(
        mod_api::BlockPos::new(10, 60, 10),
        mod_api::BlockPos::new(14, 64, 14),
    )));
    reactor.on_created();
    // `AABB.encapsulatingFullBlocks(min + 1, max - 1)`: three by three by three blocks.
    let (min, max) = reactor
        .death_zone()
        .expect("a formed reactor has a death zone");
    assert_eq!(min, mod_api::BlockPos::new(11, 61, 11));
    assert_eq!(max, mod_api::BlockPos::new(13, 63, 13));
    // `world.getRandom().nextInt() % 20 == 0` strikes once in twenty ticks.
    assert!(FusionReactorMultiblockData::kill_strike(0));
    assert!(FusionReactorMultiblockData::kill_strike(20));
    assert!(FusionReactorMultiblockData::kill_strike(-20));
    assert!(!FusionReactorMultiblockData::kill_strike(19));
    assert!(!FusionReactorMultiblockData::kill_strike(-1));
    assert_eq!(TICKS_PER_SECOND, 20);
}

#[test]
fn the_logic_adapter_reports_the_reactor_it_watches() {
    use mekanism_helpers::math::voxel::VoxelCuboid;

    let mut reactor = formed();
    let mut host = FakeHost::new();
    reactor.set_plasma_temperature(reactor.ignition_temperature(false));
    reactor.update_temperatures(&mut host);
    let adapter = LogicAdapter {
        logic: FusionReactorLogic::Ready,
        ..LogicAdapter::default()
    };
    assert!(adapter.check_mode(&reactor));
    // The adapter emits 15 on a side that leaves the reactor's bounds and 0 inside them.
    reactor.base_mut().set_shape(Some(VoxelCuboid::new(
        mod_api::BlockPos::new(10, 60, 10),
        mod_api::BlockPos::new(14, 64, 14),
    )));
    let pos = mod_api::BlockPos::new(12, 64, 12);
    assert_eq!(adapter.redstone_level(&reactor, None, pos), 15);
    assert_eq!(
        adapter.redstone_level(&reactor, Some(Direction::Up), pos),
        15
    );
    assert_eq!(
        adapter.redstone_level(&reactor, Some(Direction::Down), pos),
        0
    );
}
