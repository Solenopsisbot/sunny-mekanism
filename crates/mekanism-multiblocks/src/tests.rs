// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The five multiblocks' numbers, against Mekanism's own.
//!
//! Every expected value here is Mekanism's: the config defaults in `config/GeneralConfig.java`, the
//! formulas in `BoilerMultiblockData`/`EvaporationMultiblockData`/`SPSMultiblockData`/
//! `MatrixEnergyContainer`/`TankMultiblockData`, and the tier tables in `config/tier/*`. None is
//! derived from the Rust under test.

use crate::blocks::MultiblockBlock;
use crate::boiler::{
    BASE_BOIL_TEMP, CASING_HEAT_CAPACITY, boil_capacity, boil_rate, boiler_heat_available,
    coolant_heat_gained, coolant_to_cool, environment_loss, heat_used_by_boiling, is_hot,
    steam_volume, water_thermal_enthalpy,
};
use crate::evaporation::{
    MAX_HEIGHT, baseline_max_operations, input_capacity, last_gain, required_ticks,
    simulate_environment, solar_corners, temperature_multiplier,
};
use crate::matrix::{MatrixEnergyContainer, redstone_level};
use crate::output::BoilerValveMode;
use crate::sps::{CoilData, SyncableCoilData, requirement_of};
use crate::tank::{DEFAULT_FLUID_PER_TANK, TankCache, TankMultiblockData};
use crate::tiers;
use mekanism_api::AutomationType;
use mekanism_api::energy::{EnergyContainer, EnergyTransferError};
use mekanism_api::resource::ResourceContainer;
use mekanism_api::tier::BaseTier;
use mekanism_capabilities::energy::VariableCapacityEnergyContainer;
use mekanism_config::MekanismConfig;
use mekanism_inventory::slot::ContainerEditMode;

use mekanism_multiblock::validator::StructureRequirement;
use mod_api::testing::FakeHost;
use mod_api::{BlockPos, Direction, HostTransaction};
use std::sync::Arc;

/// ```sh
/// cd mekanism-src/src/main/java/mekanism/common
/// grep -n "boilerSteamPerTank\|evaporationTempMultiplier\|spsInputPerAntimatter" config/GeneralConfig.java
/// ```
#[test]
fn tank_capacity_is_volume_times_the_configured_per_block() {
    // `TankMultiblockData.setVolume`: `volume * MekanismConfig.general.dynamicTankFluidPerTank`.
    let mut host = FakeHost::new();
    let mut tank = TankMultiblockData::new(DEFAULT_FLUID_PER_TANK);
    assert_eq!(tank.tank_capacity(), 0);
    assert!(tank.is_empty());

    tank.set_volume(27);
    assert_eq!(tank.tank_capacity(), 27 * 16_000_000);
    // The tanks the multiblock exposes read the same capacity.
    let capacity = tank.fluid_tank().capacity_as_long(&host, None);
    assert_eq!(capacity, 27 * 16_000_000);

    // A second call with the same volume changes nothing (`if (waterVolume != volume)`).
    tank.set_volume(27);
    assert_eq!(tank.tank_capacity(), 27 * 16_000_000);

    // `getRedstoneSignalFromContainer` of an empty tank is no signal.
    host.transaction(|host, tx| -> Result<(), ()> {
        let _ = tx;
        assert!(!tank.tick_contents(host));
        Ok(())
    })
    .unwrap();
}

#[test]
fn tank_edit_mode_cycles_through_three_values() {
    // `ContainerEditMode#getNext`: BOTH → FILL → EMPTY → BOTH.
    let mut tank = TankMultiblockData::new(DEFAULT_FLUID_PER_TANK);
    assert_eq!(tank.edit_mode(), ContainerEditMode::Both);
    tank.increment_edit_mode();
    assert_eq!(tank.edit_mode(), ContainerEditMode::Fill);
    tank.increment_edit_mode();
    assert_eq!(tank.edit_mode(), ContainerEditMode::Empty);
    tank.increment_edit_mode();
    assert_eq!(tank.edit_mode(), ContainerEditMode::Both);
    tank.decrement_edit_mode();
    assert_eq!(tank.edit_mode(), ContainerEditMode::Empty);
    assert!(tank.is_dirty());
}

#[test]
fn matrix_sums_cells_and_providers_and_splits_input_over_them() {
    // `InductionCellTier`: basic 8 GJ, advanced 64 GJ; `InductionProviderTier`: basic 256 kJ/t.
    let mut host = FakeHost::new();
    let matrix = MatrixEnergyContainer::new();
    assert_eq!(matrix.capacity_as_long(), 0);
    assert_eq!(matrix.max_transfer(), 0);

    let basic = Arc::new(
        VariableCapacityEnergyContainer::create(|| 8_000_000_000, None).expect("a valid capacity"),
    );
    let advanced = Arc::new(
        VariableCapacityEnergyContainer::create(|| 64_000_000_000, None).expect("a valid capacity"),
    );
    matrix.add_cell(BlockPos::new(0, 0, 0), basic.clone());
    matrix.add_cell(BlockPos::new(1, 0, 0), advanced.clone());
    matrix.add_provider(BlockPos::new(0, 0, 1), BaseTier::Basic);
    assert_eq!(matrix.capacity_as_long(), 72_000_000_000);
    assert_eq!(matrix.max_transfer(), 256_000);
    assert_eq!(matrix.cells(), 2);
    assert_eq!(matrix.providers(), 1);

    // `insert` queues up to `min(amount, getRemainingInput())` where the remaining input is
    // `min(transferCap - queuedInput, needed)`.
    host.transaction(|host, tx| -> Result<(), ()> {
        let inserted = matrix
            .insert_energy(1_000, host, tx, AutomationType::External)
            .expect("the queue can take it");
        assert_eq!(inserted, 1_000);
        // `getAmountAsLong` = `cachedTotal + (queuedInput - queuedOutput)`.
        assert_eq!(matrix.amount_as_long(), 1_000);
        // The rate cap is 256 000 a tick, so the rest of this tick's input is refused.
        let inserted = matrix
            .insert_energy(1_000_000, host, tx, AutomationType::External)
            .expect("the queue can take it");
        assert_eq!(inserted, 256_000 - 1_000);
        Ok(())
    })
    .unwrap();

    // External automation may not pull energy out of the matrix (`isValidForExtraction`).
    host.transaction(|host, tx| -> Result<(), ()> {
        assert_eq!(
            matrix
                .extract_energy(10, host, tx, AutomationType::External)
                .expect("an answer"),
            0
        );
        Ok(())
    })
    .unwrap();

    // `setEnergy` throws in Java; the port refuses it.
    assert!(matches!(
        matrix.set_energy(5, None),
        Err(EnergyTransferError::NegativeAmount(_))
    ));
}

#[test]
fn a_refused_cell_write_keeps_the_matrix_queue_available_for_retry() {
    // MatrixEnergyContainer.java:134-146 settles before clearing the tick's queued input.
    let mut host = FakeHost::new();
    let matrix = MatrixEnergyContainer::new();
    let cell = Arc::new(VariableCapacityEnergyContainer::create(|| 100, None).unwrap());
    matrix.add_cell(BlockPos::new(0, 0, 0), cell.clone());
    matrix.add_provider(BlockPos::new(0, 0, 1), BaseTier::Basic);
    host.transaction(|host, tx| {
        matrix.insert_energy(40, host, tx, AutomationType::External)?;
        host.transaction(|host, _| {
            assert_eq!(
                matrix.tick(host, tx, &mut crate::output::Outputs::new()),
                Err(EnergyTransferError::InvalidTransaction)
            );
            Ok::<(), ()>(())
        })
        .unwrap();
        assert_eq!(cell.amount_as_long(), 0);
        assert_eq!(matrix.amount_as_long(), 40);
        assert!(matrix.tick(host, tx, &mut crate::output::Outputs::new())?);
        Ok::<(), EnergyTransferError>(())
    })
    .unwrap();
    assert_eq!(cell.amount_as_long(), 40);
    assert_eq!(matrix.last_input(), 40);
}

#[test]
fn matrix_redstone_level_is_the_floor_of_the_fill() {
    // `MekanismUtils.redstoneLevelFromContents`: the fill over the capacity, times 15, floored.
    assert_eq!(redstone_level(0, 1_000), 0);
    assert_eq!(redstone_level(500, 1_000), 7);
    assert_eq!(redstone_level(1_000, 1_000), 15);
    assert_eq!(redstone_level(2_000, 1_000), 15);
    assert_eq!(redstone_level(10, 0), 0);
}

#[test]
fn boiler_heat_matches_mekanism_arithmetic() {
    // `HeatUtils.BASE_BOIL_TEMP` = `TemperatureUnit.CELSIUS.zeroOffset + 100`.
    assert_eq!(BASE_BOIL_TEMP, 373.15);
    // `HeatUtils.getWaterThermalEnthalpy()` = `general.maxEnergyPerSteam` (10 by default).
    assert_eq!(water_thermal_enthalpy(), 10.0);

    let general = MekanismConfig::general();
    let conductivity = general.boiler_water_conductivity.get();
    let transfer = general.superheating_heat_transfer.get();

    // `getHeatAvailable`: `(T - BASE_BOIL_TEMP) * heatCapacity * conductivity`, capped by the
    // elements: with twelve elements and 16 MJ each the cap is 192 MJ.
    let heat_capacity = CASING_HEAT_CAPACITY * 1_000.0;
    let available = boiler_heat_available(1_373.15, heat_capacity, 12);
    let uncapped = (1_373.15 - BASE_BOIL_TEMP) * (heat_capacity * conductivity);
    assert!((available - uncapped.min(transfer * 12.0)).abs() < 1.0e-6);
    // 1000 K over the boil temperature with a 50 000 J/K casing and 0.7 conductivity is 35 MJ,
    // under the twelve elements' 192 MJ.
    assert!((available - 35_000_000.0).abs() < 1.0e-3);

    // `lastMaxBoil = floor(0.2 * heatAvailable / waterThermalEnthalpy)`.
    assert_eq!(boil_rate(35_000_000.0), 700_000);
    // Boiling takes `waterThermalEnthalpy / 0.2` joules each: 50 per millibucket.
    assert_eq!(heat_used_by_boiling(1), 50.0);
    assert_eq!(heat_used_by_boiling(700_000), 35_000_000.0);

    // `getBoilCapacity`: `superheatingHeatTransfer * elements / waterThermalEnthalpy * 0.2`.
    assert_eq!(boil_capacity(12), (16_000_000.0 * 12.0 / 10.0 * 0.2) as i32);

    // `simulateEnvironment`: `(T - ambient) / (10_000 + 100_000 + 1) * heatCapacity`.
    let loss = environment_loss(373.15 + 100.0, 300.0, 50.0);
    let expected = (173.15 / 110_001.0) * 50.0;
    assert!((loss - expected).abs() < 1.0e-12);
    // A boiler colder than the air loses nothing.
    assert_eq!(environment_loss(280.0, 300.0, 50.0), 0.0);

    // `hotMap`: `getTemperature() >= BASE_BOIL_TEMP - 0.01`.
    assert!(is_hot(BASE_BOIL_TEMP - 0.01));
    assert!(!is_hot(BASE_BOIL_TEMP - 0.02));
}

#[test]
fn boiler_coolant_cooling_rounds_like_java() {
    // `Ints.saturatedCast(Math.round(conductivity * amount * (1 - T / coolantTemperature)))`.
    // Sodium: conductivity 5, temperature 1200 K, thermal enthalpy 30.
    let to_cool = coolant_to_cool(5.0, 1_000, 600.0, 1_200.0);
    assert_eq!(to_cool, 2_500);
    assert_eq!(coolant_heat_gained(to_cool, 30.0), 75_000.0);
    // At the coolant's own temperature nothing cools.
    assert_eq!(coolant_to_cool(5.0, 1_000, 1_200.0, 1_200.0), 0);
    // Above it the formula is negative, which the caller clamps away.
    assert!(coolant_to_cool(5.0, 1_000, 1_500.0, 1_200.0) < 0);
}

#[test]
fn boiler_volumes_follow_the_structure() {
    let mut boiler = crate::boiler::BoilerMultiblockData::new(300.0);
    // `setWaterVolume`: `waterVolume * boilerWaterPerTank` and `* boilerHeatedCoolantPerTank`.
    boiler.set_water_volume(100);
    assert_eq!(boiler.water_volume(), 100);
    // `setSteamVolume`: `steamVolume * boilerSteamPerTank`.
    boiler.set_steam_volume(50);
    assert_eq!(boiler.steam_volume(), 50);
    // Steam sits above the dispersers: `width * length * (renderY + height - 2 - disperserY)`.
    assert_eq!(steam_volume(5, 5, 10, 64, 66), 5 * 5 * 6);
}

#[test]
fn evaporation_temperature_model_is_exact() {
    // `MAX_MULTIPLIER_TEMP` 3000 K over the 300 K ambient, 0.4, in an 18-high tower: 1080.
    let multiplier = temperature_multiplier(3_000.0, MAX_HEIGHT);
    assert!((multiplier - (3_000.0 - 300.0) * 0.4 * 1.0).abs() < 1.0e-9);
    assert!((multiplier - 1_080.0).abs() < 1.0e-9);
    // Half the height is half the multiplier, and above the cap the temperature stops mattering.
    assert!((temperature_multiplier(3_000.0, 9) - 540.0).abs() < 1.0e-9);
    assert!((temperature_multiplier(9_000.0, 18) - 1_080.0).abs() < 1.0e-9);

    // `requiredTicks`: `ceil(1 / multiplier)` under 1, else 1.
    assert_eq!(required_ticks(0.25), 4);
    assert_eq!(required_ticks(0.3), 4);
    assert_eq!(required_ticks(1.0), 1);
    assert_eq!(required_ticks(12.0), 1);
    // `baselineMaxOperations`: one under 1, else `(int) multiplier`.
    assert_eq!(baseline_max_operations(0.25), 1);
    assert_eq!(baseline_max_operations(12.9), 12);
    // `lastGain`: `1 / ceil(1 / multiplier)` under 1, else the multiplier.
    assert!((last_gain(0.25) - 0.25).abs() < 1.0e-9);
    assert!((last_gain(0.3) - 0.25).abs() < 1.0e-9);
    assert!((last_gain(12.0) - 12.0).abs() < 1.0e-9);

    // `setVolume`: `(volume / 4) * evaporationFluidPerTank` (64 000 mB per layer by default).
    assert_eq!(input_capacity(4 * 3), 3 * 64_000);
    assert_eq!(input_capacity(7), 64_000);
}

#[test]
fn evaporation_environment_heats_with_the_sun() {
    // At the ambient, `|T - ambient| < 0.001`: the plant snaps to the ambient and gains only the
    // solar heat: `activeSolars * 0.2 * heatCapacity`.
    let capacity = 100.0 * 18.0;
    // `getTemperature()` is `heat / heatCapacity`, so heat = capacity * 300 K is the ambient.
    let (transfer, loss) = simulate_environment(capacity, capacity * 300.0, 300.0, 4);
    assert!((transfer - 4.0 * 0.2 * capacity).abs() < 1.0e-9);
    assert_eq!(loss, 0.0);
    // A hot plant loses `heatDissipation * sqrt(difference)` of its capacity: at 400 K, 0.02 * 10.
    let heat = 400.0 * capacity;
    let (transfer, loss) = simulate_environment(capacity, heat, 300.0, 0);
    let incr = 0.02 * 100.0_f64.sqrt();
    assert!((transfer - (-incr * capacity)).abs() < 1.0e-9);
    assert!((loss - incr).abs() < 1.0e-9);

    // The four solar corners are `maxPos`, three west, three north and three of each.
    let corners = solar_corners(BlockPos::new(10, 80, 10));
    assert_eq!(corners[0], BlockPos::new(10, 80, 10));
    assert_eq!(corners[1], BlockPos::new(7, 80, 10));
    assert_eq!(corners[2], BlockPos::new(10, 80, 7));
    assert_eq!(corners[3], BlockPos::new(7, 80, 7));
}

#[test]
fn sps_coils_and_grid_match_mekanism() {
    // `SPSValidator.ALLOWED_GRID` (`SPSValidator.java:31-51`, `FormationProtocol.java:312-320`):
    // `0` corners are ignored, `1` octagon outline requires frame (`sps_casing`), and `2` inner
    // face positions are `OTHER` (allowing `sps_casing`, `sps_port`, or `structural_glass`).
    assert_eq!(
        requirement_of(crate::sps::ALLOWED_GRID[0][0]),
        StructureRequirement::Ignored
    );
    assert_eq!(
        requirement_of(crate::sps::ALLOWED_GRID[0][2]),
        StructureRequirement::Frame
    );
    assert_eq!(
        requirement_of(crate::sps::ALLOWED_GRID[2][2]),
        StructureRequirement::Other
    );
    assert_eq!(
        requirement_of(crate::sps::ALLOWED_GRID[3][3]),
        StructureRequirement::Other
    );

    // `CoilData.receiveEnergy`: `1 + max(0, (int)((log10(energy) - 3) * 1.8))`.
    let mut coil = CoilData::new(BlockPos::new(0, 0, 0), Direction::Up);
    coil.receive_energy(1_000);
    // log10(1000) = 3, so the level is 1.
    assert_eq!(coil.laser_level, 1);
    coil.receive_energy(1_000_000);
    // log10(1e6) = 6, (6 - 3) * 1.8 = 5.4, truncated to 5, plus 1.
    assert_eq!(coil.laser_level, 1 + 6);
    // Nothing for zero or negative energy.
    let before = coil.laser_level;
    coil.receive_energy(0);
    assert_eq!(coil.laser_level, before);

    // `SyncableCoilData.tick` rolls `laserLevel` into `prevLevel` and zeroes the tick's.
    let mut coils = SyncableCoilData::default();
    coils.coil_map.insert(
        BlockPos::new(1, 2, 3),
        CoilData::new(BlockPos::new(1, 2, 3), Direction::Up),
    );
    coils
        .coil_map
        .get_mut(&BlockPos::new(1, 2, 3))
        .unwrap()
        .receive_energy(10_000);
    assert!(coils.tick());
    let coil = coils.coil_map.get(&BlockPos::new(1, 2, 3)).unwrap();
    // log10(10 000) = 4, (4 - 3) * 1.8 = 1.8, truncated to 1, plus 1: two levels.
    assert_eq!(coil.prev_level, 2);
    assert_eq!(coil.laser_level, 0);
    // The second tick copies the zero level over the two, which changes the hash, so it reports a
    // change; only the third tick, with nothing received, reports none.
    assert!(coils.tick());
    assert_eq!(
        coils
            .coil_map
            .get(&BlockPos::new(1, 2, 3))
            .unwrap()
            .prev_level,
        0
    );
    assert!(!coils.tick());
}

#[test]
fn sps_tanks_hold_two_antimatters_of_polonium_and_one_of_antimatter() {
    let mut host = FakeHost::new();
    let sps = crate::sps::SpsMultiblockData::new();
    // `getMaxInputGas`: `spsInputPerAntimatter * 2` (1 000 by default, so 2 000 mB).
    assert_eq!(sps.input_tank.capacity_as_long(&host, None), 2_000);
    // `spsOutputTankCapacity` (1 000 mB).
    assert_eq!(sps.output_tank.capacity_as_long(&host, None), 1_000);
    // `getScaledProgress` of a fresh SPS is zero, and so is `getProcessRate`.
    assert_eq!(sps.scaled_progress(), 0.0);
    assert_eq!(sps.process_rate(), 0.0);
    let _ = host.transaction(|_, _| Ok::<(), ()>(()));
}

#[test]
fn tiers_come_from_the_configured_tables() {
    // `InductionCellTier#getBaseMaxEnergy` and `InductionProviderTier#getBaseOutput`.
    assert_eq!(tiers::cell_capacity(BaseTier::Basic), 8_000_000_000);
    assert_eq!(tiers::cell_capacity(BaseTier::Advanced), 64_000_000_000);
    assert_eq!(tiers::cell_capacity(BaseTier::Elite), 512_000_000_000);
    assert_eq!(tiers::cell_capacity(BaseTier::Ultimate), 4_000_000_000_000);
    assert_eq!(tiers::provider_output(BaseTier::Basic), 256_000);
    assert_eq!(tiers::provider_output(BaseTier::Advanced), 2_048_000);
    assert_eq!(tiers::provider_output(BaseTier::Elite), 16_384_000);
    assert_eq!(tiers::provider_output(BaseTier::Ultimate), 131_072_000);
}

#[test]
fn boiler_valve_modes_cycle_both_ways() {
    // `BoilerValveMode`: INPUT → OUTPUT_STEAM → OUTPUT_COOLANT → INPUT.
    assert_eq!(BoilerValveMode::Input.next(), BoilerValveMode::OutputSteam);
    assert_eq!(
        BoilerValveMode::OutputSteam.next(),
        BoilerValveMode::OutputCoolant
    );
    assert_eq!(
        BoilerValveMode::OutputCoolant.next(),
        BoilerValveMode::Input
    );
    assert_eq!(
        BoilerValveMode::Input.previous(),
        BoilerValveMode::OutputCoolant
    );
    assert_eq!(
        BoilerValveMode::from_name(BoilerValveMode::OutputSteam.name()),
        Some(BoilerValveMode::OutputSteam)
    );
    assert_eq!(BoilerValveMode::from_name("nonsense"), None);
}

#[test]
fn blocks_classify_as_frame_valve_and_inner() {
    assert_eq!(
        MultiblockBlock::Tank.multiblock_type(),
        crate::MekanismMultiblocks::TANK
    );
    assert!(MultiblockBlock::Tank.casing_type().is_frame());
    assert!(MultiblockBlock::TankValve.casing_type().is_valve());
    assert!(MultiblockBlock::InductionCell(BaseTier::Basic).is_internal());
    assert!(!MultiblockBlock::EvaporationBlock.can_be_master());
    assert!(MultiblockBlock::EvaporationController.can_be_master());
}

#[test]
fn a_reformed_tank_takes_its_edit_mode_back_from_the_cache() {
    // `TankCache.apply` → the new multiblock's edit mode once its tick runs.
    use mekanism_multiblock::cache::MultiblockCache;
    use mekanism_multiblock::data::MultiblockData;
    let mut host = FakeHost::new();
    let mut old = TankMultiblockData::new(DEFAULT_FLUID_PER_TANK);
    old.increment_edit_mode();
    assert_eq!(old.edit_mode(), ContainerEditMode::Fill);
    let mut cache = TankCache::new();
    let mut reformed = TankMultiblockData::new(DEFAULT_FLUID_PER_TANK);
    host.transaction(|host, tx| -> Result<(), ()> {
        cache.sync(&old, host, tx).unwrap();
        cache.apply(&reformed, host, tx).unwrap();
        Ok(())
    })
    .unwrap();
    reformed.tick();
    assert_eq!(reformed.edit_mode(), ContainerEditMode::Fill);
}
