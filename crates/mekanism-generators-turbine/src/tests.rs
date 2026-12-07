// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The turbine's numbers and its rotor column, against Mekanism's own.
//!
//! Every expected value here is Mekanism's: the config defaults in
//! `GeneratorsConfig.java`'s `server.turbine` section, the formulas in
//! `TurbineMultiblockData`/`TurbineValidator`, and the blade rules in `TileEntityTurbineRotor`
//! and `BlockTurbineRotor`. None is derived from the Rust under test.

use crate::turbine::{
    MAX_BASE, MAX_BLADES, TurbineMultiblockData, VentData, client_rotation, dispersers,
    energy_capacity, flow_for, max_flow_rate, max_production, max_water_output,
    min_flow_rate_for_spin, production_rate, spins, steam_capacity, take_steam_input, usable_coils,
};
use mekanism_api::AutomationType;
use mekanism_api::chemical::{ChemicalResource, ids};
use mekanism_api::energy::{EnergyContainer, EnergyHandler};
use mekanism_api::resource::ResourceContainer;
use mekanism_generators::GeneratorsConfig;
use mekanism_helpers::math::voxel::VoxelCuboid;
use mekanism_helpers::transaction::SimpleLongJournal;
use mekanism_multiblock::data::MultiblockData;
use mekanism_multiblocks::output::Outputs;
use mod_api::testing::FakeHost;
use mod_api::{BlockPos, Direction, FluidResource, HostTransaction, ResourceHandler};
use std::sync::Arc;

/// The steam a valve would pipe in (`ChemicalIds.STEAM`).
fn steam() -> ChemicalResource {
    ChemicalResource::parse(ids::STEAM).expect("mekanism:steam is a valid chemical id")
}

/// `MekanismGeneratorsConfig.generators` as a fresh server builds it: every key of the turbine's
/// section is `GeneratorsConfig.java`'s registered default.
fn config() -> Arc<GeneratorsConfig> {
    Arc::new(GeneratorsConfig::default())
}

/// A turbine that has just formed as a `5 × 5 × 5` structure with `lower_volume` 1, one vent, one
/// condenser, four blades and one coil — the smallest turbine that makes anything.
///
/// The vent matters: `getMaxFlowRate` is `min(dispersers' share, vents · ventChemicalFlow)`, so a
/// turbine with no vents moves no steam at all, whatever else it has.
fn formed_turbine() -> TurbineMultiblockData {
    // The carried data maps give steam and water no attributes, which is what the fake host does
    // not answer yet (sunrise-org/sunrise#7729), so the tank is given that answer directly.
    let mut turbine =
        TurbineMultiblockData::with_attributes(config(), crate::turbine::no_attributes());
    turbine
        .base_mut()
        .set_shape(Some(VoxelCuboid::from_dimensions(5, 5, 5)));
    turbine.base_mut().set_formed_force(true);
    turbine.set_lower_volume(1);
    turbine.set_condensers(1);
    turbine.set_blades(4);
    turbine.coils = 1;
    // One vent on the structure's north face: the flow needs one, and its 32 000 mB does not bind
    // against the eight dispersers' 10 240.
    turbine.update_vent_data(vec![VentData {
        location: BlockPos::new(1, 1, 1),
        side: Direction::North,
    }]);
    // The framework's half of the tick is what tells the tanks the structure is formed; a test
    // that skips it would have them refuse everything.
    turbine.tick();
    // Formation reaches `onCreated`; a test that skips the walk must do the same.
    turbine.on_created();
    turbine
}

/// A fluid resource of `id`.
fn fluid(id: &str, amount: i32) -> mod_api::FluidResource {
    mod_api::FluidResource::of(&mod_api::FluidStack {
        fluid: mod_api::FluidIdentity::of_name(id).expect("a valid fluid id"),
        amount: u32::try_from(amount).expect("a non-negative amount"),
        components: None,
    })
}

/// `MathUtils.multiplyClamped(int, int)` of what a full rotor makes.
#[test]
fn a_full_rotor_makes_1001_joules_a_tick() {
    // `DEFAULT_ENERGY_PER_TURBINE_COIL = ceil(1000 / (MAX_BLADES / DEFAULT_BLADES_PER_COIL))`.
    assert_eq!(MAX_BLADES, 28);
    assert_eq!(usable_coils(28, 4), 7);
    assert_eq!(max_production(7, 143), 1001);
    // More coils than the blades feed are not used; fewer are.
    assert_eq!(usable_coils(10, 4), 7);
    assert_eq!(max_production(usable_coils(3, 4), 143), 429);
    // A blade per coil of 12 leaves two usable coils.
    assert_eq!(usable_coils(10, 12), 2);
    // `getProductionRate = clampToInt(getMaxProduction() * clientFlowRatio)`.
    assert_eq!(production_rate(1001, 0.5), 500);
    assert_eq!(production_rate(1001, 1.0), 1001);
}

#[test]
fn the_spin_threshold_is_ten_percent_plus_one_and_a_half_per_blade() {
    // `minFlowRateForSpin = MIN_FLOW_ROTATION_RATIO + blades * EXTRA_RATIO_PER_BLADE`, in Java's
    // `double`: the expectation is the same arithmetic spelled out, so it is exact.
    assert_eq!(min_flow_rate_for_spin(0), 0.1);
    assert_eq!(min_flow_rate_for_spin(1), 0.1 + 0.015);
    assert_eq!(min_flow_rate_for_spin(10), 0.1 + 10.0 * 0.015);
    assert_eq!(min_flow_rate_for_spin(28), 0.1 + 28.0 * 0.015);
    // `newRotation = flowRatio > minFlowRateForSpin ? flowRatio : 0`, a strict comparison.
    assert!(!spins(0.1, 0.1));
    assert!(spins(0.100931, 0.1));
    assert_eq!(client_rotation(0.1, 0.1), 0.0);
    assert_eq!(client_rotation(0.75, 0.25), 0.75_f32);
}

#[test]
fn the_disperser_plane_is_the_inside_one_less() {
    // `getDispersers() = (length - 2) * (width - 2) - 1`.
    assert_eq!(dispersers(5, 5), 8);
    assert_eq!(dispersers(5, 7), 14);
    // The largest base the validator accepts.
    assert_eq!(MAX_BASE, 17);
    assert_eq!(dispersers(MAX_BASE, MAX_BASE), 224);
}

#[test]
fn the_flow_rate_is_the_smaller_of_dispersers_and_vents() {
    let config = config();
    // Eight dispersers at 1 280 mB are less than one vent at 32 000 mB.
    assert_eq!(max_flow_rate(1, 8, 1, &config), f64::from(8 * 1_280));
    // One vent is less than 224 dispersers.
    assert_eq!(max_flow_rate(1, 224, 1, &config), 32_000.0);
    // Two vents at full disperser flow.
    assert_eq!(max_flow_rate(1, 224, 2, &config), 64_000.0);
    // A rotor column with three blocks of volume triples the dispersers' share.
    assert_eq!(max_flow_rate(3, 8, 100, &config), f64::from(3 * 8 * 1_280));
    // With no vents the turbine moves nothing: `Math.min(rate, 0 * ventChemicalFlow)`.
    assert_eq!(max_flow_rate(1, 224, 0, &config), 0.0);
    assert_eq!(
        flow_for(32_000, 64_000, max_flow_rate(1, 224, 0, &config)),
        None
    );
}

/// `getSteamCapacity` and `getMaxFlowRateDouble` read `MekanismGeneratorsConfig.generators.*.get()`
/// at each call (`TurbineMultiblockData.java:207-211,249-251`), so a value the config's listener
/// writes is the one the next answer uses; a snapshot taken at formation would keep the old one.
#[test]
fn the_turbines_numbers_come_from_the_live_config() {
    let config = config();
    let mut turbine = TurbineMultiblockData::with_attributes(
        Arc::clone(&config),
        crate::turbine::no_attributes(),
    );
    turbine
        .base_mut()
        .set_shape(Some(VoxelCuboid::from_dimensions(5, 5, 5)));
    turbine.base_mut().set_formed_force(true);
    turbine.set_lower_volume(1);
    turbine.update_vent_data(vec![VentData {
        location: BlockPos::new(1, 1, 1),
        side: Direction::North,
    }]);
    // The 5×5 base's eight dispersers at 1 280 mB are less than one vent's 32 000.
    assert_eq!(turbine.steam_capacity(), 64_000);
    assert_eq!(turbine.max_flow_rate(), f64::from(8 * 1_280));
    // The same two keys, written by the config's own listener while the structure stands.
    config.turbine_chemical_per_tank.set(128_000);
    config.turbine_disperser_chemical_flow.set(2_560.0);
    assert_eq!(turbine.steam_capacity(), 128_000);
    assert_eq!(turbine.max_flow_rate(), f64::from(8 * 2_560));
}

#[test]
fn capacities_follow_the_volumes() {
    // `getSteamCapacity() = lowerVolume * chemicalPerTank` (64 000 mB a block).
    assert_eq!(steam_capacity(0, 64_000), 0);
    assert_eq!(steam_capacity(1, 64_000), 64_000);
    // A 17 × 17 cross-section one rotor tall holds 289 blocks of lower volume.
    assert_eq!(steam_capacity(289, 64_000), 18_496_000);
    // `energyCapacity = volume * energyCapacityPerVolume` (100 J a block).
    assert_eq!(energy_capacity(125, 100), 12_500);
    // 17 × 18 × 17 is the largest turbine the validator forms.
    assert_eq!(energy_capacity(17 * 18 * 17, 100), 520_200);
    // `getMaxWaterOutput() = condensers * condenserRate`.
    assert_eq!(max_water_output(0, 64_000), 0);
    assert_eq!(max_water_output(1, 64_000), 64_000);
    assert_eq!(max_water_output(5, 64_000), 320_000);
}

#[test]
fn a_half_full_tank_moves_half_the_maximum_flow() {
    // `mbToProcess = min(stored, maxFlowRate) * steamFilledRatio`, `flowRatio =
    // mbToProcess / maxFlowRate`.
    let (flow, ratio) = flow_for(32_000, 64_000, 32_000.0).expect("half a tank moves");
    assert_eq!(flow, 16_000);
    assert_eq!(ratio, 0.5);

    // A tank holding a tenth of its capacity moves `min(stored, maxFlowRate) * 0.1`: 640 mB,
    // which is 2 % of the maximum flow.
    let (flow, ratio) = flow_for(6_400, 64_000, 32_000.0).expect("a tenth of a tank moves");
    assert_eq!(flow, 640);
    // `mbToProcess / maxFlowRate`, in Java's `double`.
    assert_eq!(ratio, 640.0 / 32_000.0);

    // Under a millibucket, nothing moves (`if (mbToProcess >= 1)`).
    assert_eq!(flow_for(1, 64_000, 32_000.0), None);
    assert_eq!(flow_for(0, 64_000, 32_000.0), None);
    // A turbine with no vents has no flow at all.
    assert_eq!(flow_for(32_000, 64_000, 0.0), None);
}

#[test]
fn a_tick_burns_steam_makes_energy_and_condenses_water() {
    // Eight dispersers at 1 280 mB cap the flow at 10 240 mB/t; one vent's 32 000 does not bind.
    // Half a tank (32 000 of 64 000) moves `min(32 000, 10 240) * 0.5` = 5 120 mB, which is half
    // the maximum flow, so 143 * 0.5 = 71 J (clamped down), and 5 120 mB of water condense.
    let mut host = FakeHost::new();
    let mut turbine = formed_turbine();
    let mut energy: Outputs<dyn EnergyHandler> = Outputs::new();
    let mut fluid: Outputs<dyn ResourceHandler<FluidResource>> = Outputs::new();

    host.transaction(|host, tx| -> Result<(), ()> {
        let inserted = turbine
            .chemical_tank
            .insert(&steam(), 32_000, host, tx, AutomationType::Internal)
            .expect("the steam fits");
        assert_eq!(inserted, 32_000);
        let needs_packet = turbine.tick_server(host, tx, &mut energy, &mut fluid);
        assert!(needs_packet, "the rotation went from 0 to 1/2");
        Ok(())
    })
    .expect("the tick commits");

    assert_eq!(turbine.chemical_tank.amount_as_long(), 32_000 - 5_120);
    assert_eq!(turbine.energy_container.amount_as_long(), 71);
    assert_eq!(turbine.vent_tank.amount_as_long(), 5_120);
    assert_eq!(turbine.client_flow, 5_120);
    // `getFlowRate`'s `clientFlowRatio`, a `float`: 5 120 of 10 240 is exactly a half.
    assert_eq!(turbine.client_flow_ratio, 0.5);
    // `getScale(prevSteamScale, chemicalTank)` is not the fill: the target is
    // `(float) (stored / (double) capacity)` = 26 880 of 64 000, and the first tick eases a tenth
    // of the way there from 0, `(9 * prevScale + target) / 10`. The rest comes one tenth a tick.
    let target = (26_880.0_f64 / 64_000.0_f64) as f32;
    assert_eq!(turbine.prev_steam_scale, (9.0_f32 * 0.0 + target) / 10.0);
    // `getRedstoneSignalFromContainer`: `lerpDiscrete(0.42, 0, 15)` = 6.
    assert_eq!(turbine.redstone_level(), 6);
}

#[test]
fn a_full_vent_tank_undoes_the_ticks_steam_and_energy() {
    // Java opens a root transaction and commits only when the condensed water finds room, so a
    // turbine whose vent tank is full takes no steam this tick even though it reports the flow.
    let mut host = FakeHost::new();
    let mut turbine = formed_turbine();
    let mut energy: Outputs<dyn EnergyHandler> = Outputs::new();
    let mut fluid: Outputs<dyn ResourceHandler<FluidResource>> = Outputs::new();
    let water = crate::turbine::water(64_000).expect("water is a fluid");

    host.transaction(|host, tx| -> Result<(), ()> {
        turbine
            .chemical_tank
            .insert(&steam(), 32_000, host, tx, AutomationType::Internal)
            .expect("the steam fits");
        // One condenser: the vent tank holds 64 000 mB, which is exactly what fills it.
        let filled = turbine
            .vent_tank
            .insert(&water, 64_000, host, tx, AutomationType::Internal)
            .expect("the water fits");
        assert_eq!(filled, 64_000);
        turbine.tick_server(host, tx, &mut energy, &mut fluid);
        Ok(())
    })
    .expect("the tick ends");

    assert_eq!(turbine.chemical_tank.amount_as_long(), 32_000);
    assert_eq!(turbine.energy_container.amount_as_long(), 0);
    assert_eq!(turbine.vent_tank.amount_as_long(), 64_000);
    // The flow and the rotation are locals, so they survive the aborted transaction.
    assert_eq!(turbine.client_flow, 5_120);
    assert_eq!(turbine.client_flow_ratio, 0.5);
}

#[test]
fn a_turbine_without_condensers_runs_and_condenses_nothing() {
    // `waterProduced = min(flow, getMaxWaterOutput())` with no condensers is 0, and inserting 0
    // succeeds, so the transaction commits and the turbine still makes energy.
    let mut host = FakeHost::new();
    let mut turbine = formed_turbine();
    turbine.set_condensers(0);
    let mut energy: Outputs<dyn EnergyHandler> = Outputs::new();
    let mut fluid: Outputs<dyn ResourceHandler<FluidResource>> = Outputs::new();

    host.transaction(|host, tx| -> Result<(), ()> {
        turbine
            .chemical_tank
            .insert(&steam(), 32_000, host, tx, AutomationType::Internal)
            .expect("the steam fits");
        turbine.tick_server(host, tx, &mut energy, &mut fluid);
        Ok(())
    })
    .expect("the tick commits");

    assert_eq!(turbine.chemical_tank.amount_as_long(), 32_000 - 5_120);
    assert_eq!(turbine.energy_container.amount_as_long(), 71);
    assert!(turbine.vent_tank.is_empty());
}

#[test]
fn the_steam_journal_is_read_and_reset_once_a_tick() {
    // `SteamInput.getSteamInputAndReset`: the value is handed over and zeroed.
    let journal = SimpleLongJournal::zero();
    assert_eq!(take_steam_input(&journal), 0);
    journal.set(5_000);
    assert_eq!(take_steam_input(&journal), 5_000);
    assert_eq!(journal.get(), 0);
}

#[test]
fn set_blades_follows_the_spin_threshold_and_rejects_a_negative_count() {
    let mut turbine =
        TurbineMultiblockData::with_attributes(config(), crate::turbine::no_attributes());
    assert_eq!(turbine.blades(), 0);
    assert_eq!(turbine.min_flow_rate_for_spin, 0.1);
    turbine.set_blades(28);
    assert_eq!(turbine.blades(), 28);
    assert_eq!(turbine.min_flow_rate_for_spin, 0.1 + 28.0 * 0.015);
}

#[test]
#[should_panic(expected = "value must be positive")]
fn set_blades_throws_like_java() {
    TurbineMultiblockData::with_attributes(config(), crate::turbine::no_attributes())
        .set_blades(-1);
}

#[test]
fn the_steam_tank_takes_only_steam_and_only_while_formed() {
    let mut host = FakeHost::new();
    let mut turbine =
        TurbineMultiblockData::with_attributes(config(), crate::turbine::no_attributes());
    turbine.set_lower_volume(1);
    let oxygen = ChemicalResource::parse("mekanism:oxygen").expect("a valid chemical id");

    host.transaction(|host, tx| -> Result<(), ()> {
        // An unformed structure takes nothing: the tank's insertion is gated on `isFormed`.
        let inserted = turbine
            .chemical_tank
            .insert(&steam(), 1_000, host, tx, AutomationType::Internal)
            .expect("the tank answers");
        assert_eq!(inserted, 0);
        Ok(())
    })
    .expect("the transaction ends");

    turbine.base_mut().set_formed_force(true);
    host.transaction(|host, tx| -> Result<(), ()> {
        turbine.tick_server(host, tx, &mut Outputs::new(), &mut Outputs::new());
        // A chemical that is not steam is refused.
        let inserted = turbine
            .chemical_tank
            .insert(&oxygen, 1_000, host, tx, AutomationType::Internal)
            .expect("the tank answers");
        assert_eq!(inserted, 0);
        let inserted = turbine
            .chemical_tank
            .insert(&steam(), 1_000, host, tx, AutomationType::Internal)
            .expect("the tank answers");
        assert_eq!(inserted, 1_000);
        // The journal records what a formed turbine took in.
        assert_eq!(turbine.chemical_tank.steam_input(), 1_000);
        Ok(())
    })
    .expect("the transaction ends");
}

#[test]
fn the_vent_tank_takes_water_only() {
    let mut host = FakeHost::new();
    let turbine = formed_turbine();
    let lava = fluid("minecraft:lava", 1);
    let water = crate::turbine::water(1_000).expect("water is a fluid");

    host.transaction(|host, tx| -> Result<(), ()> {
        let inserted = turbine
            .vent_tank
            .insert(&lava, 1_000, host, tx, AutomationType::Internal)
            .expect("the tank answers");
        assert_eq!(inserted, 0);
        let inserted = turbine
            .vent_tank
            .insert(&water, 1_000, host, tx, AutomationType::Internal)
            .expect("the tank answers");
        assert_eq!(inserted, 1_000);
        Ok(())
    })
    .expect("the transaction ends");
}

#[test]
fn vents_are_counted_when_the_structure_reports_them() {
    let mut turbine = formed_turbine();
    turbine.update_vent_data(vec![
        crate::turbine::VentData {
            location: BlockPos::new(1, 2, 3),
            side: Direction::North,
        },
        crate::turbine::VentData {
            location: BlockPos::new(1, 2, 4),
            side: Direction::South,
        },
    ]);
    assert_eq!(turbine.vents, 2);
    assert_eq!(turbine.vent_data().len(), 2);
    // Eight dispersers at 1 280 mB are less than two vents at 32 000 mB each.
    assert_eq!(turbine.max_flow_rate(), f64::from(8 * 1_280));
    // A hundred blocks of rotor column is 1 024 000 mB, so the two vents cap it at 64 000.
    turbine.set_lower_volume(100);
    assert_eq!(turbine.max_flow_rate(), 64_000.0);
}

// ---------------------------------------------------------------------------------------------
// The rotor column (`TileEntityTurbineRotor`, `BlockTurbineRotor`)
// ---------------------------------------------------------------------------------------------

/// A rotor column a test builds by hand (`WorldUtils.getTileEntity(TileEntityTurbineRotor.class,
/// level, pos)`).
#[derive(Default)]
struct TestColumn {
    blades: std::collections::HashMap<BlockPos, i32>,
    positions: std::collections::HashMap<BlockPos, i32>,
    /// What `multiblock.setBlades(multiblock.blades() ± 1)` made of the structure's count.
    structure_blades: i32,
    /// The rotors asked for an update packet.
    packets: Vec<BlockPos>,
}

impl TestColumn {
    /// A column of `count` rotors from `bottom` up, each holding `blades` and never yet scanned.
    fn new(bottom: BlockPos, count: i32, blades: i32) -> Self {
        let mut column = Self::default();
        for index in 0..count {
            let pos = bottom.offset(0, index, 0);
            column.blades.insert(pos, blades);
            column.positions.insert(pos, -1);
        }
        column
    }

    /// The blades at each rotor, bottom first.
    fn stack(&self, bottom: BlockPos, count: i32) -> Vec<i32> {
        (0..count)
            .map(|index| self.blades[&bottom.offset(0, index, 0)])
            .collect()
    }

    /// The positions at each rotor, bottom first.
    fn indices(&self, bottom: BlockPos, count: i32) -> Vec<i32> {
        (0..count)
            .map(|index| self.positions[&bottom.offset(0, index, 0)])
            .collect()
    }
}

impl crate::tiles::RotorColumn for TestColumn {
    fn blades(&self, pos: BlockPos) -> Option<i32> {
        self.blades.get(&pos).copied()
    }

    fn set_blades(&mut self, pos: BlockPos, blades: i32, delta: i32) {
        self.blades.insert(pos, blades);
        self.structure_blades += delta;
    }

    fn position(&self, pos: BlockPos) -> Option<i32> {
        self.positions.get(&pos).copied()
    }

    fn set_position(&mut self, pos: BlockPos, position: i32) {
        self.positions.insert(pos, position);
        if self.blades.get(&pos).copied().unwrap_or(0) > 0 {
            self.packets.push(pos);
        }
    }
}

#[test]
fn blades_fill_from_the_bottom_up_and_stop_at_two_each() {
    use crate::tiles::add_blade;
    let bottom = BlockPos::new(0, 0, 0);
    let top = BlockPos::new(0, 2, 0);
    let mut column = TestColumn::new(bottom, 3, 0);

    // A click anywhere looks downward first, so the stack fills from its bottom.
    assert!(add_blade(&mut column, top, true));
    assert_eq!(column.stack(bottom, 3), vec![1, 0, 0]);
    assert!(add_blade(&mut column, top, true));
    assert_eq!(column.stack(bottom, 3), vec![2, 0, 0]);
    assert!(add_blade(&mut column, top, true));
    assert_eq!(column.stack(bottom, 3), vec![2, 1, 0]);
    assert!(add_blade(&mut column, top, true));
    assert_eq!(column.stack(bottom, 3), vec![2, 2, 0]);
    assert!(add_blade(&mut column, top, true));
    assert_eq!(column.stack(bottom, 3), vec![2, 2, 1]);
    assert!(add_blade(&mut column, top, true));
    assert_eq!(column.stack(bottom, 3), vec![2, 2, 2]);
    // A full column takes no more: `addBlade` walks past the top and answers false.
    assert!(!add_blade(&mut column, top, true));
    assert_eq!(column.structure_blades, 6);
    // The first blade of a never-scanned rotor also numbers the column, bottom 0.
    assert_eq!(column.indices(bottom, 3), vec![0, 1, 2]);
}

#[test]
fn blades_drain_from_the_top_down() {
    use crate::tiles::{RotorColumn, remove_blade};
    let bottom = BlockPos::new(0, 0, 0);
    let mut column = TestColumn::new(bottom, 3, 2);

    // The rotor above is drained first, so the stack empties from its top.
    assert!(remove_blade(&mut column, bottom));
    assert_eq!(column.stack(bottom, 3), vec![2, 2, 1]);
    assert!(remove_blade(&mut column, bottom));
    assert_eq!(column.stack(bottom, 3), vec![2, 2, 0]);
    assert!(remove_blade(&mut column, bottom));
    assert_eq!(column.stack(bottom, 3), vec![2, 1, 0]);
    assert_eq!(column.structure_blades, -3);

    // A gap stops the walk upward: with the middle empty, a click on the bottom takes from the
    // bottom rather than reaching the top (`else if (blades > 0)`).
    let mut gapped = TestColumn::new(bottom, 3, 2);
    gapped.set_blades(BlockPos::new(0, 1, 0), 0, -2);
    assert!(remove_blade(&mut gapped, bottom));
    assert_eq!(gapped.stack(bottom, 3), vec![1, 0, 2]);
}

#[test]
fn the_radius_grows_one_every_four_rotors() {
    use crate::tiles::radius_for;
    // `updateRadius`: `position < 0 ? -1 : 1 + position / 4`.
    assert_eq!(radius_for(-1), -1);
    assert_eq!(radius_for(0), 1);
    assert_eq!(radius_for(3), 1);
    assert_eq!(radius_for(4), 2);
    assert_eq!(radius_for(7), 2);
    assert_eq!(radius_for(8), 3);
    // The tallest column the validator forms is 17 rotors (MAX_SIZE − 1 above the bottom block).
    assert_eq!(radius_for(16), 5);
}

#[test]
fn a_scan_renumbers_the_column_from_its_bottom() {
    use crate::tiles::update_rotors;
    let bottom = BlockPos::new(0, 0, 0);
    let mut column = TestColumn::new(bottom, 3, 1);
    // Only rotors with blades ask for an update packet, and only when their index changed.
    update_rotors(&mut column, BlockPos::new(0, 1, 0));
    assert_eq!(column.indices(bottom, 3), vec![0, 1, 2]);
    assert_eq!(column.packets.len(), 3);
    column.packets.clear();
    update_rotors(&mut column, bottom);
    assert!(column.packets.is_empty(), "nothing changed");

    // Without blades, the indices are still assigned but nothing is sent: the client does not
    // need a position for a rotor it cannot see.
    let mut bare = TestColumn::new(bottom, 2, 0);
    update_rotors(&mut bare, bottom);
    assert_eq!(bare.indices(bottom, 2), vec![0, 1]);
    assert!(bare.packets.is_empty());
}

#[test]
fn the_rotational_complex_rescans_the_rotor_below_on_the_server() {
    use crate::tiles::RotationalComplexTile;
    let bottom = BlockPos::new(0, 0, 0);
    let complex = BlockPos::new(0, 3, 0);
    let mut column = TestColumn::new(bottom, 3, 1);

    // A client is told nothing: `multiblockChanged` only walks on the server.
    RotationalComplexTile.multiblock_changed(false, complex, &mut column);
    assert_eq!(column.indices(bottom, 3), vec![-1, -1, -1]);
    RotationalComplexTile.multiblock_changed(true, complex, &mut column);
    assert_eq!(column.indices(bottom, 3), vec![0, 1, 2]);
}

#[test]
fn a_held_blade_adds_one_and_a_shift_click_asks_for_an_empty_hand() {
    use crate::tiles::{HeldStack, RotorInteraction, TurbineRotorTile};
    let bottom = BlockPos::new(0, 0, 0);
    let mut column = TestColumn::new(bottom, 2, 0);
    let mut rotor = TurbineRotorTile::new();

    // A client is answered without changing anything: the server adds the blade.
    assert_eq!(
        rotor.use_with_item(&mut column, bottom, HeldStack::blade(1, 64, false), false),
        RotorInteraction::Success
    );
    assert_eq!(column.stack(bottom, 2), vec![0, 0]);

    // The server adds it, and the caller consumes one blade from the stack.
    assert_eq!(
        rotor.use_with_item(&mut column, bottom, HeldStack::blade(1, 64, false), true),
        RotorInteraction::SuccessConsumedBlade
    );
    assert_eq!(column.stack(bottom, 2), vec![1, 0]);

    // Sneaking with room in the stack asks for another try with an empty hand.
    assert_eq!(
        rotor.use_with_item(&mut column, bottom, HeldStack::blade(1, 64, true), true),
        RotorInteraction::TryWithEmptyHand
    );
    // A full stack is not a blade click at all: it falls through to the block.
    assert_eq!(
        rotor.use_with_item(&mut column, bottom, HeldStack::blade(64, 64, true), true),
        RotorInteraction::Pass
    );
    // A turbine structure block placed against the shaft's top or bottom is a placement.
    assert_eq!(
        rotor.use_with_item(&mut column, bottom, HeldStack::other(true), true),
        RotorInteraction::Pass
    );
    assert_eq!(
        rotor.use_with_item(&mut column, bottom, HeldStack::other(false), true),
        RotorInteraction::Pass
    );
}

#[test]
fn an_empty_hand_takes_a_blade_out() {
    use crate::tiles::{RotorInteraction, TurbineRotorTile};
    let bottom = BlockPos::new(0, 0, 0);
    let mut column = TestColumn::new(bottom, 1, 1);
    let mut rotor = TurbineRotorTile::with_position(0);

    // The client is answered, the server takes the blade and the caller hands it over.
    assert_eq!(
        rotor.use_without_item(&mut column, bottom, false),
        RotorInteraction::Success
    );
    assert_eq!(column.stack(bottom, 1), vec![1]);
    assert_eq!(
        rotor.use_without_item(&mut column, bottom, true),
        RotorInteraction::SuccessTookBlade
    );
    assert_eq!(column.stack(bottom, 1), vec![0]);

    // An empty rotor passes the click on.
    assert_eq!(
        rotor.use_without_item(&mut column, bottom, true),
        RotorInteraction::Pass
    );
}

#[test]
fn breaking_a_rotor_drops_the_blades_it_housed() {
    use crate::tiles::{TurbineRotorTile, clear_blades};
    let bottom = BlockPos::new(0, 0, 0);
    let mut column = TestColumn::new(bottom, 1, 2);
    let rotor = TurbineRotorTile::with_position(0);
    assert_eq!(rotor.housed_blades(&column, bottom), Some(2));
    // `preRemoveSideEffects` pops one turbine blade item per blade.
    assert_eq!(rotor.dropped_blades(&column, bottom), Some(2));
    // `clearContent` empties it when its own item is taken.
    clear_blades(&mut column, bottom);
    assert_eq!(rotor.housed_blades(&column, bottom), Some(0));
    assert_eq!(rotor.dropped_blades(&column, bottom), Some(0));
    assert_eq!(
        column.structure_blades, 0,
        "a cleared rotor does not tell the structure"
    );
}

#[test]
fn a_rotor_restores_its_index_and_radius() {
    use crate::tiles::TurbineRotorTile;
    let mut rotor = TurbineRotorTile::new();
    assert_eq!(rotor.position(), -1);
    assert_eq!(rotor.radius(), -1);
    // `loadAdditional` reads the saved index, then `updateRadius`.
    rotor.load(5);
    assert_eq!(rotor.position(), 5);
    assert_eq!(rotor.radius(), 2);
    // A scan that changes the index answers whether an update packet is needed: only a rotor
    // with blades sends one.
    assert!(rotor.set_position(8, 1));
    assert_eq!(rotor.radius(), 3);
    assert!(!rotor.set_position(8, 1));
    assert!(!TurbineRotorTile::new().set_position(0, 0));
}

// ---------------------------------------------------------------------------------------------
// What the boiler feeds the turbine (`BoilerMultiblockData` and `GeneratorsConfig`)
// ---------------------------------------------------------------------------------------------

/// The numbers the two multiblocks share: what one superheating element boils, and how many vents
/// and condensers that takes.
#[test]
fn one_boiler_element_feeds_ten_vents_and_five_condensers() {
    use mekanism_api::math::clamp_to_int;
    use mekanism_util::heat::{get_steam_energy_efficiency, get_water_thermal_enthalpy};

    // `BoilerMultiblockData.getBoilCapacity(1)`: `clampToInt(superheatingHeatTransfer * 1 /
    // waterThermalEnthalpy * steamEnergyEfficiency)`.
    let general = mekanism_config::MekanismConfig::general();
    let per_element = clamp_to_int(
        general.superheating_heat_transfer.get() / get_water_thermal_enthalpy() as f64
            * get_steam_energy_efficiency(),
    );
    assert_eq!(per_element, 320_000);

    let config = config();
    // A vent passes 32 000 mB a tick and a condenser turns 64 000 back into water.
    let vents_needed =
        (f64::from(per_element) / config.turbine_vent_chemical_flow.get()).ceil() as i32;
    let condensers_needed =
        (per_element + config.condenser_rate.get() - 1) / config.condenser_rate.get();
    assert_eq!(vents_needed, 10);
    assert_eq!(condensers_needed, 5);
    // A turbine with ten vents and two blocks of rotor-column volume passes a whole element's
    // steam at full flow: the vents' 320 000 mB is less than the 17 × 17 inside's 224 dispersers
    // can spread over two blocks (573 440 mB).
    assert_eq!(
        max_flow_rate(2, dispersers(MAX_BASE, MAX_BASE), 10, &config),
        320_000.0
    );
    assert!(max_flow_rate(1, dispersers(MAX_BASE, MAX_BASE), 10, &config) < 320_000.0);
    assert_eq!(
        max_water_output(5, config.condenser_rate.get()),
        per_element
    );
}

// ---------------------------------------------------------------------------------------------
// P48: Live valve/vent IO, capacity-limited recipients, remainder persistence, split & visuals
// ---------------------------------------------------------------------------------------------

/// Resolves `expected` whenever `expected` is still formed and `pos` holds `entity` (used by
/// crate-local live IO tests).
fn test_resolve_live(
    host: &dyn mod_api::Host,
    level: mod_api::LevelRef,
    pos: BlockPos,
    entity: mod_api::BlockEntityRef,
    expected: &mekanism_multiblock::data::SharedData,
) -> Option<mekanism_multiblock::data::SharedData> {
    if host.block_entity(level, [pos.x, pos.y, pos.z]) != Some(entity) {
        return None;
    }
    let formed = expected.lock().expect("turbine lock").base().is_formed();
    formed.then(|| Arc::clone(expected))
}

#[test]
fn valve_and_vent_io_exchanges_steam_capacity_limits_recipients_persists_remainder_and_stops_on_split()
 {
    // Oracle: TurbineMultiblockData.java:103-107,146-202, TileEntityTurbineValve.java:32-39,
    // TileEntityTurbineVent.java:31-33, MultiblockCache.java:68-82.
    // 5×5×5 turbine, lower_volume = 1, 1 vent, 1 condenser, 4 blades, 1 coil:
    // - max_flow = min(1 * 8 * 1280, 1 * 32000) = 10_240 mB/t
    // - steam_capacity = 64_000 mB, energy_capacity = 125 * 100 = 12_500 J
    // - Insert 32_000 mB steam (half full): flow = 5_120 mB, flow_ratio = 0.5 (>= 0.16 min spin),
    //   energy produced = floor(143 * 0.5) = 71 J, water condensed = 5_120 mB.
    // - Recipient battery capped at 40 J receives 40 J, leaving 31 J in energy_container.
    // - Recipient fluid tank capped at 2_000 mB receives 2_000 mB, leaving 3_120 mB in vent_tank.
    use crate::io::{
        TurbineValveChemicalHandler, TurbineValveEnergyHandler, TurbineVentFluidHandler,
        clear_all_outputs, tick_formed_turbine,
    };
    use mekanism_multiblock::cache::{BaseMultiblockCache, MultiblockCache};
    use mekanism_multiblock::valve::ValveData;
    use mod_api::testing::{FakeBattery, FakeTank};
    use mod_api::{ENERGY, LevelHost, TransactionError, move_energy};

    clear_all_outputs();
    let mut host = FakeHost::new();
    let level = host.level.level();

    let valve_pos = BlockPos::new(0, 1, 2);
    let battery_pos = [-1, 1, 2]; // valve_pos + West
    let vent_pos = BlockPos::new(4, 3, 2);
    let tank_pos = [5, 3, 2]; // vent_pos + East

    host.level.set_block(
        [valve_pos.x, valve_pos.y, valve_pos.z],
        "mekanismgenerators:turbine_valve",
    );
    host.level
        .block_entity([valve_pos.x, valve_pos.y, valve_pos.z]);
    let valve_entity =
        LevelHost::block_entity(&host, [valve_pos.x, valve_pos.y, valve_pos.z]).unwrap();
    host.level.set_block(battery_pos, "minecraft:stone");
    host.level.block_entity(battery_pos).energy = Some(FakeBattery::new(0, 40));

    host.level.set_block(
        [vent_pos.x, vent_pos.y, vent_pos.z],
        "mekanismgenerators:turbine_vent",
    );
    host.level
        .block_entity([vent_pos.x, vent_pos.y, vent_pos.z]);
    let vent_entity = LevelHost::block_entity(&host, [vent_pos.x, vent_pos.y, vent_pos.z]).unwrap();
    host.level.set_block(tank_pos, "minecraft:stone");
    host.level
        .block_entity(tank_pos)
        .tanks
        .push(FakeTank::new(2_000));

    let mut turbine = formed_turbine();
    turbine
        .base_mut()
        .valves
        .set_all(std::collections::HashMap::from([(
            valve_pos,
            ValveData::new(Direction::West),
        )]));
    turbine.update_vent_data(vec![VentData {
        location: vent_pos,
        side: Direction::East,
    }]);
    let shared = mekanism_multiblock::data::shared(turbine);

    let valve_chem = TurbineValveChemicalHandler {
        level,
        pos: valve_pos,
        entity: valve_entity,
        data: Arc::clone(&shared),
        resolve_live: test_resolve_live,
    };
    let valve_energy = TurbineValveEnergyHandler {
        level,
        pos: valve_pos,
        entity: valve_entity,
        data: Arc::clone(&shared),
        resolve_live: test_resolve_live,
    };
    let vent_fluid = TurbineVentFluidHandler {
        level,
        pos: vent_pos,
        entity: vent_entity,
        data: Arc::clone(&shared),
        resolve_live: test_resolve_live,
    };

    // 1. Insert steam through valve chemical handler; non-steam & external extraction are refused.
    let oxygen = ChemicalResource::parse("mekanism:oxygen").expect("valid oxygen id");
    host.transaction(|host, tx| -> Result<(), ()> {
        assert_eq!(valve_chem.insert(host, tx, &oxygen, 1_000).unwrap(), 0);
        assert_eq!(
            valve_chem.insert(host, tx, &steam(), 32_000).unwrap(),
            32_000
        );
        assert_eq!(valve_chem.extract(host, tx, &steam(), 1_000).unwrap(), 0);
        // External energy insertion into a turbine valve is forbidden (TurbineMultiblockData.java:106).
        assert_eq!(valve_energy.insert(host, tx, 100).unwrap(), 0);
        // External fluid insertion into an output-only vent is forbidden (TurbineMultiblockData.java:104).
        let water = crate::turbine::water(500).expect("water fluid");
        assert_eq!(vent_fluid.insert(host, tx, &water, 500).unwrap(), 0);
        Ok(())
    })
    .expect("valve input commits");

    // 2. Run production tick at game time 10; a second call on the same tick is deduplicated.
    let outcome = tick_formed_turbine(&mut host, level, &shared, 10, test_resolve_live);
    assert!(outcome.ticked);
    assert!(outcome.needs_packet);
    assert!(outcome.redstone_changed);
    assert_eq!(outcome.valve_positions, vec![valve_pos]);

    let duplicate = tick_formed_turbine(&mut host, level, &shared, 10, test_resolve_live);
    assert!(!duplicate.ticked, "only one host tick per game tick");

    // Verify recipient capacity limits and persisted remainders.
    assert_eq!(
        host.level
            .block_entity_at(battery_pos)
            .and_then(|e| e.energy.as_ref())
            .map(|b| b.amount),
        Some(40)
    );
    assert_eq!(
        host.level
            .block_entity_at(tank_pos)
            .and_then(|e| e.tanks.first())
            .map(|t| t.amount()),
        Some(2_000)
    );
    {
        let guard = shared.lock().expect("turbine lock");
        let t = guard
            .as_any()
            .downcast_ref::<TurbineMultiblockData>()
            .unwrap();
        assert_eq!(t.last_steam_input, 32_000);
        assert_eq!(t.chemical_tank.amount_as_long(), 32_000 - 5_120);
        assert_eq!(t.energy_container.amount_as_long(), 31);
        assert_eq!(t.vent_tank.amount_as_long(), 3_120);
        assert_eq!(t.client_flow, 5_120);
        assert_eq!(t.client_flow_ratio, 0.5);
    }

    // 3. Pull 10 J of the persisted 31 J remainder via EnergyEndpoint -> 21 J remains.
    let pull_pos = [-2, 1, 2];
    host.level.set_block(pull_pos, "minecraft:stone");
    host.level.block_entity(pull_pos).energy = Some(FakeBattery::new(0, 10));
    let pull_cap = level
        .capability(&mut host, &ENERGY, pull_pos, None)
        .expect("pull battery capability");
    let moved = host
        .transaction(|host, tx| {
            move_energy(host, &valve_energy as &dyn EnergyHandler, &pull_cap, 50, tx)
        })
        .expect("energy endpoint transfer commits");
    assert_eq!(moved, 10);
    assert_eq!(valve_energy.amount(&mut host), 21);

    // 4. Persist remainder through BaseMultiblockCache and reform: 26_880 mB steam, 21 J energy,
    //    and 3_120 mB water (> 1_000 mB unformed BUCKET_VOLUME!) must all survive intact.
    let mut cache = BaseMultiblockCache::with_default_prefabs();
    let saved_tag = host
        .transaction(|host, tx| -> Result<mod_api::Compound, ()> {
            let guard = shared.lock().expect("turbine lock");
            cache.sync(&*guard, host, tx).expect("cache sync");
            Ok(cache.save(host).expect("cache save"))
        })
        .expect("cache save transaction");

    let mut reloaded_cache = BaseMultiblockCache::with_default_prefabs();
    let mut reformed =
        TurbineMultiblockData::with_attributes(config(), crate::turbine::no_attributes());
    reformed
        .base_mut()
        .set_shape(Some(VoxelCuboid::from_dimensions(5, 5, 5)));
    reformed.set_lower_volume(1);
    reformed.set_condensers(1);
    reformed.set_blades(4);
    reformed.coils = 1;
    reformed.update_energy_capacity(reformed.base().volume());
    host.transaction(|host, tx| -> Result<(), ()> {
        reloaded_cache.load(host, &saved_tag).expect("cache load");
        reloaded_cache
            .apply(&reformed, host, tx)
            .expect("cache apply");
        reformed.on_created();
        mekanism_multiblock::data::clamp_contents(&mut reformed, host, tx).expect("clamp");
        Ok(())
    })
    .expect("reformation cache apply");
    assert_eq!(reformed.chemical_tank.amount_as_long(), 26_880);
    assert_eq!(reformed.energy_container.amount_as_long(), 21);
    assert_eq!(
        reformed.vent_tank.amount_as_long(),
        3_120,
        "on_created must sync formed state so vent_tank is not clamped to 1000 mB BUCKET_VOLUME"
    );

    // 5. Split the structure: tick stops cleanly and all stale valve/vent handlers refuse transfers.
    shared.lock().expect("turbine lock").base_mut().remove();
    let after_split = tick_formed_turbine(&mut host, level, &shared, 11, test_resolve_live);
    assert!(!after_split.ticked);
    assert_eq!(valve_chem.size(&mut host), 0);
    assert_eq!(valve_energy.amount(&mut host), 0);
    assert_eq!(vent_fluid.size(&mut host), 0);
    host.transaction(|host, tx| -> Result<(), ()> {
        assert_eq!(
            valve_chem.insert(host, tx, &steam(), 1_000),
            Err(TransactionError::Unavailable)
        );
        assert_eq!(
            valve_energy.extract(host, tx, 10),
            Err(TransactionError::Unavailable)
        );
        let water = crate::turbine::water(100).expect("water");
        assert_eq!(
            vent_fluid.extract(host, tx, &water, 100),
            Err(TransactionError::Unavailable)
        );
        Ok(())
    })
    .expect("split refusal check");

    // Contents remain untouched after the split tick.
    {
        let guard = shared.lock().expect("turbine lock");
        let t = guard
            .as_any()
            .downcast_ref::<TurbineMultiblockData>()
            .unwrap();
        assert_eq!(t.chemical_tank.amount_as_long(), 26_880);
        assert_eq!(t.energy_container.amount_as_long(), 21);
        assert_eq!(t.vent_tank.amount_as_long(), 3_120);
    }
    clear_all_outputs();
}

#[test]
fn update_tag_round_trips_turbine_visualization_fields() {
    // Oracle: TurbineMultiblockData.java:219-242.
    let mut turbine = formed_turbine();
    turbine.complex = Some(BlockPos::new(2, 2, 2));
    turbine.client_flow_ratio = 0.5;
    turbine.prev_steam_scale = 0.25;

    let mut tag = mod_api::Compound::new();
    turbine.write_update_tag(&mut tag);

    let mut client =
        TurbineMultiblockData::with_attributes(config(), crate::turbine::no_attributes());
    client.read_update_tag(&tag);
    assert_eq!(client.complex, Some(BlockPos::new(2, 2, 2)));
    assert_eq!(client.client_flow_ratio, 0.5);
    assert_eq!(client.prev_steam_scale, 0.25);
    assert_eq!(client.lower_volume(), 1);
    assert_eq!(client.energy_capacity(), 12_500);
}

#[test]
fn rotor_visualization_state_advances_and_resets_independently_of_blade_count() {
    // Oracle: TileEntityTurbineRotor.java:155-165,199-219; RenderTurbineRotor.java:22,46-52,83-97;
    // RenderIndustrialTurbine.java:55-62.
    use crate::tiles::{DEFAULT_ROTOR_RENDER_BOUNDS, RotorVisualizationState};

    let mut tag = mod_api::Compound::new();
    RotorVisualizationState::write_update_tag(2, 0, &mut tag);

    let mut vis = RotorVisualizationState::from_update_tag(&tag);
    assert_eq!(vis.blades, 2);
    assert_eq!(vis.position, 0);
    assert_eq!(vis.radius, 1);
    assert_eq!(vis.lower_blade_index(), 0);
    assert_eq!(vis.upper_blade_index(), 1);
    assert_eq!(vis.render_bounding_box(), [-1.0, 0.0, -1.0, 2.0, 1.0, 2.0]);
    assert!(vis.should_render_standalone(false));
    assert!(!vis.should_render_standalone(true));

    // At flow_ratio 0.5: rotateSpeed = 0.5 * 512 = 256.
    // baseIndex = 0 -> lower += 256/1 = 256, upper += 256/2 = 128.
    vis.advance_rotation(0.5);
    assert_eq!(vis.rotation_lower, 256.0);
    assert_eq!(vis.rotation_upper, 128.0);
    assert_eq!(vis.blades, 2);

    // Second frame wraps modulo 360: (256 + 256) % 360 = 152, (128 + 128) % 360 = 256.
    vis.advance_rotation(0.5);
    assert_eq!(vis.rotation_lower, 152.0);
    assert_eq!(vis.rotation_upper, 256.0);

    // Unchanged update tag preserves spin angles.
    vis.apply_update_tag(&tag);
    assert_eq!(vis.rotation_lower, 152.0);
    assert_eq!(vis.rotation_upper, 256.0);

    // Position moving to 4 widens radius to 1 + 4/4 = 2 and resets rotation to 0.
    let mut moved_tag = mod_api::Compound::new();
    RotorVisualizationState::write_update_tag(2, 4, &mut moved_tag);
    vis.apply_update_tag(&moved_tag);
    assert_eq!(vis.radius, 2);
    assert_eq!(vis.lower_blade_index(), 8);
    assert_eq!(vis.upper_blade_index(), 9);
    assert_eq!(vis.render_bounding_box(), [-2.0, 0.0, -2.0, 3.0, 1.0, 3.0]);
    assert_eq!((vis.rotation_lower, vis.rotation_upper), (0.0, 0.0));

    // Upper rotor at position 1 (baseIndex = 2): lower += 256/3, upper += 256/4 = 64.
    let mut upper_tag = mod_api::Compound::new();
    RotorVisualizationState::write_update_tag(1, 1, &mut upper_tag);
    let mut upper = RotorVisualizationState::from_update_tag(&upper_tag);
    upper.advance_rotation(0.5);
    assert_eq!(upper.rotation_lower, 256.0 / 3.0);
    assert_eq!(upper.rotation_upper, 64.0);

    // Zero blades returns the default culling box and refuses standalone rendering.
    let mut empty_tag = mod_api::Compound::new();
    RotorVisualizationState::write_update_tag(0, 0, &mut empty_tag);
    let empty = RotorVisualizationState::from_update_tag(&empty_tag);
    assert_eq!(empty.render_bounding_box(), DEFAULT_ROTOR_RENDER_BOUNDS);
    assert!(!empty.should_render_standalone(false));
}
