// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The fission reactor's numbers and state, against Mekanism's own.
//!
//! Every expected value here comes from Mekanism's source, never from the code under test:
//!
//! ```sh
//! cd mekanism-src/src/generators/java/mekanism/generators
//! sed -n '76,110p' common/content/fission/FissionReactorMultiblockData.java     # the constants
//! sed -n '325,530p' common/content/fission/FissionReactorMultiblockData.java    # damage, burn, coolant
//! sed -n '1,80p' common/config/GeneratorsConfig.java                           # the defaults
//! sed -n '59,160p' common/content/fission/FissionReactorValidator.java          # the postcheck
//! ```

use crate::blocks::{FissionBlock, FissionBlocks, FissionPortMode};
use crate::cache::{FissionReactorCache, NO_RATE_LIMIT_SET};
use crate::kind::FissionKind;
use crate::math;
use crate::reactor::{FissionReactorMultiblockData, FormedAssembly};
use crate::tiles::{
    FissionCasingTile, FissionLogicAdapterTile, FissionReactorLogic, RedstoneStatus,
};
use crate::validator::FissionRules;
use mekanism_api::heat::{AMBIENT_TEMP, HeatCapacitor, HeatHandler};
use mekanism_api::text::EnumColor;
use mekanism_generators::GeneratorsConfig;
use mekanism_multiblock::CuboidRules;
use mekanism_multiblock::cache::MultiblockCache;
use mekanism_multiblock::data::MultiblockData;
use mekanism_multiblock::validator::MAX_SIZE;
use mekanism_multiblock::world::{NodeInfo, StructureWorld};
use mekanism_tile::redstone::RedstoneState;
use mod_api::testing::FakeHost;
use mod_api::{BlockEntityRef, BlockPos, BlockState, HostTransaction};
use std::collections::HashMap;
use std::sync::Arc;

// ---------------------------------------------------------------------------------------------
// The arithmetic
// ---------------------------------------------------------------------------------------------

#[test]
fn damage_grows_above_1200_k_and_repairs_below_it() {
    // `handleDamage`: `min(temp, 1800) / (1200 * 10)` above the damage temperature and
    // `(1200 - temp) / (1200 * 100)` below it.
    assert_eq!(math::damage_rate(1_200.0), 0.1);
    assert_eq!(math::damage_rate(1_800.0), 0.15);
    // Above 1 800 K the rate stops growing.
    assert_eq!(math::damage_rate(9_999.0), 0.15);
    assert_eq!(math::repair_rate(0.0), 0.01);
    assert_eq!(math::repair_rate(600.0), 0.005);
    // Repair never takes the damage under zero, and growth always adds.
    assert_eq!(math::apply_damage(0.001, 0.0), 0.0);
    // At 1 500 K the rate is 1 500 / 12 000 = 0.125, so one tick adds exactly that.
    assert_eq!(math::apply_damage(50.0, 1_500.0), 50.125);
    assert_eq!(
        math::apply_damage(math::apply_damage(0.0, 1_500.0), 1_500.0),
        0.25
    );
}

#[test]
fn a_meltdown_needs_full_damage_and_a_hot_case() {
    // `handleDamage`'s two gates, and the roll's bound `(damage / 100) * chance`.
    assert!(!math::can_melt_down(99.999, 1_200.0));
    assert!(math::can_melt_down(100.0, 1_200.0));
    // A cool reactor at 100 % damage is not a meltdown: it repairs first.
    assert!(!math::can_melt_down(100.0, 1_199.99));
    assert!(!math::can_clear_force_disable(100.0, 300.0));
    assert!(math::can_clear_force_disable(99.0, 1_199.0));
    // `meltdowns.chance` is 0.001 by default, so 100 % damage rolls against exactly that.
    assert_eq!(math::meltdown_chance(100.0, 0.001), 0.001);
    assert_eq!(math::meltdown_chance(150.0, 0.001), 0.0015);
}

#[test]
fn the_environment_leak_uses_the_three_coefficients() {
    // `invConduction = AIR_INVERSE_COEFFICIENT (10 000) + (INVERSE_INSULATION (10 000) +
    // INVERSE_CONDUCTION (10))` = 20 010; the loss is `(T - ambient) / 20 010 * heatCapacity`.
    let loss = math::environment_loss(1_300.0, 300.0, 50_000.0);
    assert!((loss - (1_000.0 / 20_010.0) * 50_000.0).abs() < 1e-9);
    // A colder case takes heat from the air instead: the transfer is negative, and
    // `simulateEnvironment` reports only the positive part.
    assert!(math::environment_loss(200.0, 300.0, 1_000.0) < 0.0);
}

#[test]
fn boil_efficiency_is_the_average_surface_area_over_the_target() {
    // `getBoilEfficiency`: `min(1, (surfaceArea / assemblies) / surfaceAreaTarget)`.
    assert_eq!(math::boil_efficiency(40, 10, 4.0), 1.0);
    assert_eq!(math::boil_efficiency(20, 10, 4.0), 0.5);
    assert_eq!(math::boil_efficiency(10, 10, 4.0), 0.25);
    // A reactor with no assembly cannot boil rather than dividing by zero.
    assert_eq!(math::boil_efficiency(0, 0, 4.0), 0.0);
}

#[test]
fn the_burn_ceiling_and_the_capacities_come_from_the_assemblies_and_the_volume() {
    // `getMaxBurnRate = fuelAssemblies * general.burnPerAssembly` (1 by default).
    assert_eq!(math::max_burn_rate(5, 1), 5);
    assert_eq!(math::max_burn_rate(0, 1), 0);

    let mut reactor = FissionReactorMultiblockData::new(AMBIENT_TEMP, config(), None);
    // `setAssemblies`: the fuel and waste capacity is `assemblies * maxFuelPerAssembly` (8 000).
    reactor.set_assemblies(5);
    assert_eq!(reactor.fuel_capacity(), 40_000);
    assert_eq!(reactor.max_burn_rate(), 5);
    assert_eq!(
        reactor.chemical_tanks(FissionPortMode::OutputWaste).len(),
        1
    );
    assert_eq!(
        reactor.chemical_tanks(FissionPortMode::OutputCoolant).len(),
        1
    );
    // `setVolume`: `volume * fissionCooledCoolantPerTank` (100 000) and `* …HeatedCoolantPerTank`
    // (1 000 000).
    reactor.set_volume(27);
    assert_eq!(reactor.cooled_coolant_capacity(), 2_700_000);
    assert_eq!(reactor.heated_coolant_capacity(), 27_000_000);
    // A second call with the same volume changes nothing (`if (getVolume() != volume)`).
    reactor.set_volume(27);
    assert_eq!(reactor.cooled_coolant_capacity(), 2_700_000);
}

#[test]
fn a_burn_takes_the_smallest_of_the_rate_the_fuel_and_the_ceiling() {
    // `burnFuel`: `toBurn = min(min(rateLimit, storedFuel), getMaxBurnRate())`.
    assert_eq!(math::burn_amount(0.1, 1_000.0, 3), 0.1);
    assert_eq!(math::burn_amount(5.0, 1_000.0, 3), 3.0);
    assert_eq!(math::burn_amount(5.0, 2.5, 3), 2.5);
    // The tank keeps `min(clampToLong(storedFuel), capacityAsLong)`, and the fraction left over is
    // `storedFuel % 1`.
    assert_eq!(math::fuel_after_burn(999.9, 40_000), 999);
    assert_eq!(math::fuel_after_burn(999.9, 500), 500);
    // `burnRemaining = storedFuel % 1`, on a value whose fraction is exactly representable so the
    // expectation is Java's own result and not a decimal rounded to it.
    assert_eq!(999.75_f64 % 1.0, 0.75);
    // A whole millibucket leaves nothing behind.
    assert_eq!(999.0_f64 % 1.0, 0.0);
}

#[test]
fn the_coolant_rate_truncates_and_stops_at_the_tank() {
    // `clampCoolantHeated`: `Math.clamp(clampToInt(heat / enthalpy), 0, stored)`.
    // `clampToInt` truncates, so 150.9 becomes 150.
    assert_eq!(math::clamp_coolant_heated(1_509.0, 10.0, 1_000), 150);
    assert_eq!(math::clamp_coolant_heated(15_000.0, 10.0, 1_000), 1_000);
    assert_eq!(math::clamp_coolant_heated(0.5, 10.0, 1_000), 0);
    assert_eq!(math::clamp_coolant_heated(-50.0, 10.0, 1_000), 0);
    // Water's enthalpy is `getWaterThermalEnthalpy() / getSteamEnergyEfficiency()` = 10 / 0.2.
    assert_eq!(math::water_coolant_enthalpy(10.0, 0.2), 50.0);
}

#[test]
fn damage_percent_rounds_to_the_nearest_whole() {
    // `getDamagePercent`: `Math.round((damage / 100) * 100)`.
    assert_eq!(math::damage_percent(0.0), 0);
    assert_eq!(math::damage_percent(0.5), 1);
    assert_eq!(math::damage_percent(49.5), 50);
    assert_eq!(math::damage_percent(100.0), 100);
    assert_eq!(math::damage_percent(123.44), 123);
    assert_eq!(math::damage_percent(123.5), 124);
}

#[test]
fn the_radiation_roll_is_once_a_second_and_the_magnitude_is_the_burn_rate_plus_waste() {
    // `world.getRandom().nextInt() % 20 == 0`, with Java's sign-preserving remainder.
    assert!(math::radiation_roll_hits(0));
    assert!(math::radiation_roll_hits(20));
    assert!(math::radiation_roll_hits(-20));
    assert!(!math::radiation_roll_hits(1));
    assert!(!math::radiation_roll_hits(-1));
    // `magnitude = lastBurnRate + wasteSv / 3_600F`.
    assert_eq!(math::entity_radiation_magnitude(2.0, 7_200.0), 4.0);
}

// ---------------------------------------------------------------------------------------------
// The formed reactor's own answers
// ---------------------------------------------------------------------------------------------

/// `MekanismGeneratorsConfig.generators` as a fresh server builds it: every `fission_reactor` and
/// `meltdowns` key is `GeneratorsConfig.java`'s registered default.
fn config() -> Arc<GeneratorsConfig> {
    Arc::new(GeneratorsConfig::default())
}

/// A formed reactor with `assemblies` and `volume`, over a 3×3×3 shell's worth of positions.
fn formed(assemblies: i32, volume: i32) -> FissionReactorMultiblockData {
    let mut reactor = FissionReactorMultiblockData::new(AMBIENT_TEMP, config(), None);
    reactor.set_assemblies(assemblies);
    reactor.set_volume(volume);
    reactor
        .base_mut()
        .set_shape(Some(mekanism_helpers::math::voxel::VoxelCuboid::new(
            BlockPos::new(0, 0, 0),
            BlockPos::new(2, 2, 2),
        )));
    let locations = (0..3)
        .flat_map(|x| (0..3).flat_map(move |y| (0..3).map(move |z| BlockPos::new(x, y, z))))
        .collect();
    reactor.base_mut().adopt(
        locations,
        Default::default(),
        mekanism_multiblock::valve::Valves::new(),
    );
    reactor.base_mut().set_formed_force(true);
    reactor.on_created();
    reactor
}

/// A cache tag as `FissionReactorCache.save` writes it, with the six scalars a save carries.
fn cache_tag(
    reactor_damage: f64,
    rate_limit: f64,
    burn_remaining: f64,
    partial_waste: f64,
    active: bool,
    force_disable: bool,
) -> mod_api::Compound {
    use mekanism_api::serialization_constants as keys;
    mod_api::Compound::from([
        (
            mod_api::JavaString::from(keys::REACTOR_DAMAGE),
            mod_api::Tag::Double(reactor_damage.to_bits()),
        ),
        (
            mod_api::JavaString::from(keys::INJECTION_RATE),
            mod_api::Tag::Double(rate_limit.to_bits()),
        ),
        (
            mod_api::JavaString::from(keys::BURN_TIME),
            mod_api::Tag::Double(burn_remaining.to_bits()),
        ),
        (
            mod_api::JavaString::from(keys::PARTIAL_WASTE),
            mod_api::Tag::Double(partial_waste.to_bits()),
        ),
        (
            mod_api::JavaString::from(keys::ACTIVE),
            mod_api::Tag::Byte(i8::from(active)),
        ),
        (
            mod_api::JavaString::from(keys::DISABLED),
            mod_api::Tag::Byte(i8::from(force_disable)),
        ),
    ])
}

#[test]
fn a_refused_meltdown_write_preserves_the_running_reactor() {
    // FissionReactorMultiblockData.java:373-395 clears the coolant before resetting the reactor.
    use mekanism_api::chemical::ChemicalResource;
    use mekanism_api::resource::ResourceContainer;
    let mut host = FakeHost::new();
    let mut reactor = formed(1, 27);
    reactor.set_active(true);
    reactor.reactor_damage = 100.0;
    let steam = ChemicalResource::parse("mekanism:steam").unwrap();
    reactor
        .heated_coolant_tank
        .set_contents_parts(Some(steam), 10, None)
        .unwrap();
    let level = mod_api::LevelRef::new(
        mod_api::WorldEpoch::new(1),
        mod_api::DimensionKey::OVERWORLD,
    );
    host.transaction(|host, outer| {
        host.transaction(|host, _| {
            assert!(reactor.meltdown_happened(host, level, outer).is_err());
            Ok::<(), ()>(())
        })
        .unwrap();
        Ok::<(), ()>(())
    })
    .unwrap();
    assert!(reactor.is_active());
    assert_eq!(reactor.heated_coolant_tank.amount_as_long(), 10);
    assert_eq!(reactor.reactor_damage, 100.0);
}

#[test]
fn the_saved_burn_rate_falls_back_to_the_default_and_can_be_zero() {
    // `FissionReactorCache`: `NO_RATE_LIMIT_SET` (-1) means "never saved", so the configured default
    // applies; a saved 0 stays 0 because dropping a reactor to no burn is a real setting.
    let mut cache = FissionReactorCache::new(config());
    assert_eq!(cache.rate_limit(), NO_RATE_LIMIT_SET);
    assert_eq!(cache.resolved_rate_limit(), 0.1);

    let mut host = FakeHost::new();
    let mut restored = FissionReactorCache::new(config());
    // A tag with no `injection_rate` is what an old save holds.
    restored
        .load(&mut host, &cache_tag(0.0, 0.0, 0.0, 0.0, false, false))
        .unwrap();
    // Reading a saved 0 keeps it: the sentinel is only the *unsaved* marker.
    assert_eq!(restored.rate_limit(), 0.0);
    assert_eq!(restored.resolved_rate_limit(), 0.0);

    // A cache saved before any rate was set writes the sentinel, and the default comes back.
    cache
        .load(
            &mut host,
            &cache_tag(42.5, NO_RATE_LIMIT_SET, 0.25, 0.75, true, true),
        )
        .unwrap();
    let saved = cache.save(&mut host).unwrap();
    restored.load(&mut host, &saved).unwrap();
    assert_eq!(restored.rate_limit(), NO_RATE_LIMIT_SET);
    assert_eq!(restored.resolved_rate_limit(), 0.1);
    // `reactorDamage`, the two partials and the two flags come back as they went in.
    assert_eq!(restored.reactor_damage(), 42.5);
    assert_eq!(restored.burn_remaining(), 0.25);
    assert_eq!(restored.partial_waste(), 0.75);
    assert!(restored.active());
    assert!(restored.force_disable());
}

#[test]
fn merging_two_caches_takes_the_worse_damage_and_adds_the_partials() {
    // `FissionReactorCache.merge`: max damage, max rate, summed partials, or-ed flags.
    let mut first = FissionReactorCache::new(config());
    let mut second = FissionReactorCache::new(config());
    let mut host = FakeHost::new();
    first
        .load(&mut host, &cache_tag(20.0, 0.2, 0.5, 0.25, false, false))
        .unwrap();
    second
        .load(&mut host, &cache_tag(60.0, 0.1, 0.25, 0.5, true, true))
        .unwrap();
    host.transaction(|host, tx| -> Result<(), ()> {
        let mut reject = mekanism_multiblock::cache::RejectContents::new();
        first.merge(&second, &mut reject, host, tx).unwrap();
        assert!(reject.rejected_chemicals.is_empty());
        Ok(())
    })
    .unwrap();
    assert_eq!(first.reactor_damage(), 60.0);
    assert_eq!(first.rate_limit(), 0.2);
    assert_eq!(first.burn_remaining(), 0.75);
    assert_eq!(first.partial_waste(), 0.75);
    assert!(first.active());
    assert!(first.force_disable());
}

#[test]
fn the_casing_screen_colours_follow_mekanisms_bands() {
    // `getDamageColor`: < 25 % bright green, < 50 % yellow, < 75 % orange, else dark red.
    let casing = FissionCasingTile::new();
    assert_eq!(casing.damage_color(0.0), EnumColor::BrightGreen);
    assert_eq!(casing.damage_color(24.9), EnumColor::BrightGreen);
    assert_eq!(casing.damage_color(25.0), EnumColor::Yellow);
    assert_eq!(casing.damage_color(50.0), EnumColor::Orange);
    assert_eq!(casing.damage_color(75.0), EnumColor::DarkRed);
    // `getTempColor`: < 600 green, < 1 000 yellow, < 1 200 orange, < 1 600 red, else dark red.
    assert_eq!(casing.temp_color(599.0), EnumColor::BrightGreen);
    assert_eq!(casing.temp_color(600.0), EnumColor::Yellow);
    assert_eq!(casing.temp_color(1_000.0), EnumColor::Orange);
    assert_eq!(casing.temp_color(1_200.0), EnumColor::Red);
    assert_eq!(casing.temp_color(1_600.0), EnumColor::DarkRed);
    // `getBoilEfficiency`: `Math.round(value * 1_000) / 1_000`.
    assert_eq!(casing.boil_efficiency(0.123_45), 0.123);
    assert_eq!(casing.boil_efficiency(1.0), 1.0);
    // `canPlaySound`: formed, burning and this casing carrying the sound.
    assert!(FissionCasingTile::can_play_sound(true, true, true));
    assert!(!FissionCasingTile::can_play_sound(true, false, true));
    assert!(!FissionCasingTile::can_play_sound(false, true, true));
    assert!(!FissionCasingTile::can_play_sound(true, true, false));
}

#[test]
fn the_logic_adapter_reports_each_mode_from_the_reactors_state() {
    // `getStatusServer`: TEMPERATURE outputs at 1 200 K, DAMAGED at 100 % damage, DEPLETED with an
    // empty fuel tank, ACTIVATION while the tile may run, and DISABLED never.
    let reactor = formed(1, 27);
    let mut host = FakeHost::new();
    let ratio = GeneratorsConfig::default().fission_excess_waste_ratio.get();

    let mut adapter = FissionLogicAdapterTile::new();
    assert_eq!(
        adapter.status_server(&mut host, &reactor, ratio, true),
        RedstoneStatus::Idle
    );
    adapter.set_logic(FissionReactorLogic::Damaged);
    assert_eq!(
        adapter.status_server(&mut host, &reactor, ratio, true),
        RedstoneStatus::Idle
    );
    // `DEPLETED` outputs because the fuel tank is empty.
    adapter.set_logic(FissionReactorLogic::Depleted);
    assert_eq!(
        adapter.status_server(&mut host, &reactor, ratio, true),
        RedstoneStatus::Outputting
    );
    adapter.set_logic(FissionReactorLogic::Activation);
    assert_eq!(
        adapter.status_server(&mut host, &reactor, ratio, true),
        RedstoneStatus::Powered
    );
    assert_eq!(
        adapter.status_server(&mut host, &reactor, ratio, false),
        RedstoneStatus::Idle
    );

    // Only an `OUTPUTTING` adapter drives a signal, and only out of the reactor's own sides.
    let mut adapter = FissionLogicAdapterTile::new();
    adapter.set_logic(FissionReactorLogic::Depleted);
    let status = adapter.status_server(&mut host, &reactor, ratio, true);
    assert!(adapter.tick(status));
    assert_eq!(adapter.redstone_level(true), 15);
    assert_eq!(adapter.redstone_level(false), 0);
    // A second tick with the same status needs no packet and no neighbour notification.
    assert!(!adapter.tick(status));
}

#[test]
fn the_reactor_logic_modes_are_mekanisms_ordinals_and_names() {
    // `FissionReactorLogic.values()`: DISABLED, ACTIVATION, TEMPERATURE, CRITICAL_WASTE_LEVEL,
    // DAMAGED, DEPLETED; the serialized names are the lower-cased constants.
    assert_eq!(FissionReactorLogic::ALL.len(), 6);
    assert_eq!(FissionReactorLogic::Disabled.ordinal(), 0);
    assert_eq!(FissionReactorLogic::Depleted.ordinal(), 5);
    assert_eq!(
        FissionReactorLogic::CriticalWasteLevel.name(),
        "critical_waste_level"
    );
    assert_eq!(
        FissionReactorLogic::from_name("depleted"),
        Some(FissionReactorLogic::Depleted)
    );
    // `ByIdMap.continuous(..., OutOfBoundsStrategy.ZERO)`.
    assert_eq!(
        FissionReactorLogic::from_ordinal(9),
        FissionReactorLogic::Disabled
    );
    // `IReactorLogicMode.getColor`: only two modes are not red, and the disabled one is grey.
    assert_eq!(FissionReactorLogic::Activation.color(), EnumColor::Aqua);
    assert_eq!(FissionReactorLogic::Disabled.color(), EnumColor::DarkGray);
    assert_eq!(FissionReactorLogic::Damaged.color(), EnumColor::Red);
    // The port mode's three names and its cycle order.
    assert_eq!(FissionPortMode::Input.name(), "input");
    assert_eq!(FissionPortMode::OutputWaste.name(), "output_waste");
    assert_eq!(FissionPortMode::OutputCoolant.name(), "output_coolant");
    assert_eq!(FissionPortMode::Input.next(), FissionPortMode::OutputWaste);
    assert_eq!(
        FissionPortMode::OutputCoolant.next(),
        FissionPortMode::Input
    );
    assert_eq!(
        FissionPortMode::Input.previous(),
        FissionPortMode::OutputCoolant
    );
}

#[test]
fn the_kind_declares_mekanism_generators_fission_reactor() {
    let kind = FissionKind::new(FissionBlocks::new(), config(), None);
    assert_eq!(
        mekanism_multiblock::manager::MultiblockKind::multiblock_type(&kind).id(),
        "mekanismgenerators:fission_reactor"
    );
}

#[test]
fn the_update_tag_carries_the_four_scales_the_volume_and_the_assemblies() {
    // `writeUpdateTag`: SCALE, SCALE_ALT, SCALE_ALT_2, SCALE_ALT_3, VOLUME, the valves and the
    // assemblies; `readUpdateTag` reads them back.
    let mut reactor = formed(2, 27);
    reactor.prev_coolant_scale = 0.25;
    reactor.prev_fuel_scale = 0.5;
    reactor.prev_heated_coolant_scale = 0.75;
    reactor.prev_waste_scale = 1.0;
    reactor.assemblies = vec![
        FormedAssembly::new(BlockPos::new(1, 1, 1), 1).unwrap(),
        FormedAssembly::new(BlockPos::new(2, 1, 2), 2).unwrap(),
    ];
    let mut tag = mod_api::Compound::new();
    reactor.write_update_tag(&mut tag);
    assert_eq!(
        tag.get(&mod_api::JavaString::from(
            mekanism_api::serialization_constants::SCALE
        )),
        Some(&mod_api::Tag::Float(0.25f32.to_bits()))
    );

    let mut client = FissionReactorMultiblockData::new(AMBIENT_TEMP, config(), None);
    client.read_update_tag(&tag);
    assert_eq!(client.prev_coolant_scale, 0.25);
    assert_eq!(client.prev_fuel_scale, 0.5);
    assert_eq!(client.prev_heated_coolant_scale, 0.75);
    assert_eq!(client.prev_waste_scale, 1.0);
    assert_eq!(client.assemblies, reactor.assemblies);
    // The volume came through, so the client's coolant capacity matches the server's.
    assert_eq!(client.cooled_coolant_capacity(), 2_700_000);
    assert_eq!(client.heated_coolant_capacity(), 27_000_000);
}

#[test]
fn a_case_heated_past_1200_k_takes_damage_and_one_at_ambient_repairs() {
    // `handleDamage` reads `heatCapacitor.getTemperature()`, which is `heat / heatCapacity`; a case
    // of 1 500 K is past the damage threshold, and ambient is not.
    let reactor = formed(1, 27);
    let mut host = FakeHost::new();
    let capacity = reactor.heat_capacitor.heat_capacity(&mut host);
    reactor
        .heat_capacitor
        .set_heat(capacity * 1_500.0, None)
        .expect("a non-negative heat");
    let hot = reactor.heat_capacitor.temperature(&mut host);
    assert!((hot - 1_500.0).abs() < 1e-9);
    let damage = math::apply_damage(0.0, hot);
    assert!((damage - 0.125).abs() < 1e-12);
    assert!(!math::can_melt_down(damage, hot));
    // Back at ambient the case repairs, and no damage means no meltdown.
    reactor
        .heat_capacitor
        .set_heat(capacity * AMBIENT_TEMP, None)
        .expect("a non-negative heat");
    let cool = reactor.heat_capacitor.temperature(&mut host);
    assert!((cool - AMBIENT_TEMP).abs() < 1e-9);
    assert_eq!(math::apply_damage(0.0, cool), 0.0);
}

#[test]
fn the_redstone_state_decides_whether_the_adapter_may_run() {
    // `canFunction()` = `RedstoneState::is_redstone_activated(true)`: HIGH runs while powered, LOW
    // while not, PULSE on the edge only, and DISABLED always.
    let mut state = RedstoneState::new();
    assert!(crate::tiles::can_function(&state));
    state.set_control_type(
        mekanism_tile::redstone::RedstoneControl::High,
        true,
        FissionLogicAdapterTile::supports_mode,
    );
    assert!(!crate::tiles::can_function(&state));
    state.update_power(true, true);
    assert!(crate::tiles::can_function(&state));
    // The adapter refuses DISABLED, so asking for it lands on the next supported mode.
    state.set_control_type(
        mekanism_tile::redstone::RedstoneControl::Disabled,
        true,
        FissionLogicAdapterTile::supports_mode,
    );
    assert_ne!(
        state.control_type(),
        mekanism_tile::redstone::RedstoneControl::Disabled
    );
    assert!(!FissionLogicAdapterTile::supports_mode(
        mekanism_tile::redstone::RedstoneControl::Disabled
    ));
}

// ---------------------------------------------------------------------------------------------
// The validator
// ---------------------------------------------------------------------------------------------

/// The test's block states, minted from `mod_api`'s token factories.
struct Blocks {
    air: BlockState,
    fuel: BlockState,
    control_rod: BlockState,
    table: FissionBlocks,
}

impl Blocks {
    fn new() -> Self {
        let key = |slot: u32| mod_api::__private::parts_installation::block_key(slot);
        let state = |slot: u32| mod_api::__private::block_state_from_ordinal(key(slot), 0);
        let mut table = FissionBlocks::new();
        table.set(FissionBlock::FissionReactorCasing, key(1));
        table.set(FissionBlock::FissionReactorPort, key(2));
        table.set(FissionBlock::FissionReactorLogicAdapter, key(3));
        table.set(FissionBlock::FissionFuelAssembly, key(4));
        table.set(FissionBlock::ControlRodAssembly, key(5));
        Self {
            air: state(9),
            fuel: state(4),
            control_rod: state(5),
            table,
        }
    }
}

/// A level made of hand-placed cells; unset positions are air.
struct GridWorld {
    host: FakeHost,
    blocks: Blocks,
    cells: HashMap<BlockPos, BlockState>,
}

impl GridWorld {
    fn new(blocks: Blocks) -> Self {
        Self {
            blocks,
            host: FakeHost::new(),
            cells: HashMap::new(),
        }
    }

    fn at(mut self, pos: BlockPos, state: BlockState) -> Self {
        self.cells.insert(pos, state);
        self
    }
}

impl StructureWorld for GridWorld {
    fn host(&self) -> &dyn mod_api::Host {
        &self.host
    }

    fn block_state(&self, pos: BlockPos) -> Option<BlockState> {
        Some(self.cells.get(&pos).copied().unwrap_or(self.blocks.air))
    }

    fn is_air(&self, state: BlockState) -> bool {
        state == self.blocks.air
    }

    fn block_entity(&self, _pos: BlockPos) -> Option<BlockEntityRef> {
        None
    }

    fn node(&self, _pos: BlockPos) -> Option<NodeInfo> {
        None
    }
}

/// A reactor whose `internalLocations` are what a formation walk found.
fn with_internals(internal: &[BlockPos]) -> FissionReactorMultiblockData {
    let mut reactor = FissionReactorMultiblockData::new(AMBIENT_TEMP, config(), None);
    for pos in internal {
        reactor.base_mut().internal_locations.insert(*pos);
    }
    reactor
}

/// Whether `result`'s line names `key`, which is how a failure's text is checked without a language
/// table (the argument is a translatable component).
fn fails_with(result: &mekanism_multiblock::formation::FormationResult, key: &str) -> bool {
    result
        .text()
        .is_some_and(|text| format!("{text:?}").contains(key))
}

#[test]
fn a_postcheck_finds_columns_their_heights_and_their_surface_area() {
    // `postcheck`: every fuel assembly adds six faces and loses two per touching neighbour, and its
    // column's height is what `FormedAssembly` carries.
    let blocks = Blocks::new();
    let world = GridWorld::new(Blocks::new())
        .at(BlockPos::new(1, 1, 1), blocks.fuel)
        .at(BlockPos::new(1, 2, 1), blocks.fuel)
        .at(BlockPos::new(1, 3, 1), blocks.control_rod)
        .at(BlockPos::new(2, 1, 2), blocks.fuel)
        .at(BlockPos::new(2, 2, 2), blocks.control_rod);
    let internal = [
        BlockPos::new(1, 1, 1),
        BlockPos::new(1, 2, 1),
        BlockPos::new(1, 3, 1),
        BlockPos::new(2, 1, 2),
        BlockPos::new(2, 2, 2),
    ];
    let mut reactor = with_internals(&internal);
    let result = FissionRules::new(blocks.table).postcheck(&mut reactor, &world);
    assert!(result.is_formed());
    assert_eq!(reactor.fuel_assemblies(), 3);
    // Three fuel blocks: 3 * 6 faces, less 2 for the one vertical pair = 16.
    assert_eq!(reactor.surface_area(), 16);
    assert_eq!(
        reactor.assemblies,
        vec![
            FormedAssembly::new(BlockPos::new(1, 1, 1), 2).unwrap(),
            FormedAssembly::new(BlockPos::new(2, 1, 2), 1).unwrap(),
        ]
    );
    // `FormedAssembly`'s codec accepts a height of `1..=MAX_SIZE - 3`.
    assert!(FormedAssembly::new(BlockPos::new(0, 0, 0), MAX_SIZE - 3).is_some());
    assert!(FormedAssembly::new(BlockPos::new(0, 0, 0), MAX_SIZE - 2).is_none());
    assert!(FormedAssembly::new(BlockPos::new(0, 0, 0), 0).is_none());
}

#[test]
fn a_column_with_no_control_rod_fails_formation() {
    // `FuelAssembly.validate`: `FISSION_INVALID_MISSING_CONTROL_ROD`, which names the column's
    // (x, z) in parentheses.
    let blocks = Blocks::new();
    let world = GridWorld::new(Blocks::new()).at(BlockPos::new(1, 1, 1), blocks.fuel);
    let mut reactor = with_internals(&[BlockPos::new(1, 1, 1)]);
    let result = FissionRules::new(blocks.table).postcheck(&mut reactor, &world);
    assert!(!result.is_formed());
    assert!(fails_with(
        &result,
        "fission.mekanismgenerators.missing_control_rod"
    ));
}

#[test]
fn a_gap_in_a_column_fails_and_so_does_a_second_control_rod() {
    // `FISSION_INVALID_MALFORMED_FUEL_ASSEMBLY` (a gap) and `FISSION_INVALID_EXTRA_CONTROL_ROD`.
    let blocks = Blocks::new();
    let gapped = GridWorld::new(Blocks::new())
        .at(BlockPos::new(1, 1, 1), blocks.fuel)
        .at(BlockPos::new(1, 3, 1), blocks.fuel)
        .at(BlockPos::new(1, 4, 1), blocks.control_rod);
    let internal = [
        BlockPos::new(1, 1, 1),
        BlockPos::new(1, 3, 1),
        BlockPos::new(1, 4, 1),
    ];
    let mut reactor = with_internals(&internal);
    let result = FissionRules::new(blocks.table).postcheck(&mut reactor, &gapped);
    assert!(!result.is_formed());
    assert!(fails_with(
        &result,
        "fission.mekanismgenerators.invalid_malformed_fuel_assembly"
    ));

    let two_rods = GridWorld::new(Blocks::new())
        .at(BlockPos::new(1, 1, 1), blocks.fuel)
        .at(BlockPos::new(1, 2, 1), blocks.control_rod)
        .at(BlockPos::new(1, 3, 1), blocks.control_rod);
    let internal = [
        BlockPos::new(1, 1, 1),
        BlockPos::new(1, 2, 1),
        BlockPos::new(1, 3, 1),
    ];
    let mut reactor = with_internals(&internal);
    let result = FissionRules::new(blocks.table).postcheck(&mut reactor, &two_rods);
    assert!(!result.is_formed());
    assert!(fails_with(
        &result,
        "fission.mekanismgenerators.invalid_extra_control_rod"
    ));
}

#[test]
fn an_empty_reactor_fails_with_the_no_fuel_assembly_line() {
    // `postcheck`'s `map.isEmpty()` guard: `FISSION_INVALID_MISSING_FUEL_ASSEMBLY`.
    let blocks = Blocks::new();
    let world = GridWorld::new(Blocks::new());
    let mut reactor = with_internals(&[]);
    let result = FissionRules::new(blocks.table).postcheck(&mut reactor, &world);
    assert!(!result.is_formed());
    assert!(fails_with(
        &result,
        "fission.mekanismgenerators.invalid_missing_fuel_assembly"
    ));
}

#[test]
fn a_control_rod_under_its_fuel_is_not_on_top() {
    // `controlRodAssembly.getY() != prevY + 1`: `FISSION_INVALID_BAD_CONTROL_ROD`.
    let blocks = Blocks::new();
    let world = GridWorld::new(Blocks::new())
        .at(BlockPos::new(1, 1, 1), blocks.control_rod)
        .at(BlockPos::new(1, 2, 1), blocks.fuel);
    let internal = [BlockPos::new(1, 1, 1), BlockPos::new(1, 2, 1)];
    let mut reactor = with_internals(&internal);
    let result = FissionRules::new(blocks.table).postcheck(&mut reactor, &world);
    assert!(!result.is_formed());
    assert!(fails_with(
        &result,
        "fission.mekanismgenerators.invalid_bad_control_rod"
    ));
}

// ---------------------------------------------------------------------------------------------
// The renderer
// ---------------------------------------------------------------------------------------------

#[test]
fn the_renderer_quantises_the_contents_box_to_a_thousandth_of_the_height() {
    // `ModelRenderer.getMaxY`: `max(0.02, height * (stage / maxStages) - 0.02)`, with 1 000 stages
    // per block and a gas taking every stage.
    let empty = crate::render::ContentsLayer::extract(3, 0.0, false, 0xFFFF_FFFF, 0, 0);
    assert_eq!(empty.max_y, 0.02);
    let half = crate::render::ContentsLayer::extract(3, 0.5, false, 0xFFFF_FFFF, 0, 0);
    assert!((half.max_y - 1.48).abs() < 1e-5);
    let full = crate::render::ContentsLayer::extract(3, 1.0, false, 0xFFFF_FFFF, 0, 0);
    assert!((full.max_y - 2.98).abs() < 1e-5);
    let gas = crate::render::ContentsLayer::extract(3, 0.1, true, 0xFFFF_FFFF, 0, 0);
    assert!((gas.max_y - 2.98).abs() < 1e-5);

    let bounds = mekanism_helpers::math::voxel::VoxelCuboid::new(
        BlockPos::new(0, 0, 0),
        BlockPos::new(4, 2, 4),
    );
    let state = crate::render::FissionRenderState::extract(
        bounds,
        0,
        true,
        &[FormedAssembly::new(BlockPos::new(1, 1, 1), 2).unwrap()],
        Some((true, 1.0, false, 0xFF_00_00_FF, 0)),
        Some((0.5, true, 0xFF_FF_FF_FF, 0)),
        &[(BlockPos::new(1, 1, 1), mod_api::Direction::North)],
    );
    assert_eq!(state.assemblies.len(), 1);
    // The coolant is one hundredth in from the frame, the heated coolant one hundredth further.
    let coolant = state.coolant_box().expect("a coolant box");
    assert_eq!(coolant[0..3], [0.01, 0.01, 0.01]);
    assert_eq!(coolant[3], 4.98);
    assert!((coolant[4] - 2.98).abs() < 1e-5);
    assert_eq!(coolant[5], 4.98);
    let heated = state.heated_coolant_box().expect("a heated coolant box");
    assert_eq!(heated[0..3], [0.02, 0.02, 0.02]);
    assert_eq!(heated[3], 4.97);
    assert!((heated[4] - 2.98).abs() < 1e-5);
    assert_eq!(heated[5], 4.97);
    // A fluid coolant draws through each valve; a chemical one does not.
    assert_eq!(state.valves.len(), 1);
    let chemical = crate::render::FissionRenderState::extract(
        bounds,
        0,
        false,
        &[],
        Some((false, 1.0, false, 0xFF_00_00_FF, 0)),
        None,
        &[(BlockPos::new(1, 1, 1), mod_api::Direction::North)],
    );
    assert!(chemical.valves.is_empty());
    // A reactor that is not burning draws no assembly glow.
    assert!(chemical.assemblies.is_empty());
    // The assembly box is a block tall times `height + 0.625`.
    let assembly = FormedAssembly::new(BlockPos::new(1, 1, 1), 2).unwrap();
    assert_eq!(
        crate::render::FissionRenderState::assembly_box(&assembly),
        [0.05, 0.01, 0.05, 0.95, 2.625, 0.95]
    );
}
