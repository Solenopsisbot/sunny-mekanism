// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Tests over hand-built block grids.
//!
//! Every expected value comes from Mekanism's own code: the cuboid a shape gives
//! (`StructureHelper.fetchCuboid`), the frame/valve/inner classification
//! (`CuboidStructureValidator`), the volume (`bounds.length * width * height`), and the failure
//! lines (`MekanismLang.MULTIBLOCK_INVALID_FRAME`, `…_INNER`).
//!
//! The grid is a [`StructureWorld`] whose cells are air, the tank's casing, its valve, or a block
//! that is not part of a multiblock at all; a multiblock cell also answers the [`NodeInfo`] the
//! framework asks for. Block states come from `mod_api`'s token factories, which is how a test
//! names a block without a running registry (see the module's `Blocks`).

use crate::cache::{BaseMultiblockCache, CachePrefabs, MultiblockCache};
use crate::controller::{ControllerTick, MultiblockController};
use crate::data::{BaseMultiblockData, MultiblockBase};
use crate::formation::{FormationResult, explore_default, text_of_pos};
use crate::manager::{MultiblockKind, MultiblockManager};
use crate::structure::{StructureNotice, StructureStore};
use crate::tiles::InternalMultiblock;
use crate::validator::{
    CasingType, CuboidRules, CuboidStructureValidator, StructureHelper, StructureValidator,
};
use crate::valve::{ValveData, Valves};
use crate::world::{MultiblockType, NodeInfo, StructureWorld, from_array, offset, to_array};
use mekanism_api::MekanismLang;
use mekanism_api::text::{EnumColor, LangEntry};
use mekanism_helpers::math::voxel::VoxelCuboid;
use mod_api::testing::FakeHost;
use mod_api::{BlockEntityRef, BlockPos, BlockState, Compound, Direction, HostTransaction};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// The multiblock type the tests form (`MekanismMultiblocks.TANK`).
const TANK: MultiblockType = MultiblockType::new("mekanism", "dynamic_tank");

// ---------------------------------------------------------------------------------------------
// Block states and the grid
// ---------------------------------------------------------------------------------------------

/// The test's block states, minted from `mod_api`'s token factories.
///
/// A mod names a block state through the registry; a test has no registry, so these four states are
/// distinct opaque block slots. What the framework compares is which state a cell holds
/// (`TankRules::casing_type`), which is what these slots give it.
struct Blocks {
    air: BlockState,
    casing: BlockState,
    valve: BlockState,
    gravel: BlockState,
}

impl Blocks {
    fn new() -> Self {
        let key = |slot: u32| mod_api::__private::parts_installation::block_key(slot);
        Self {
            air: mod_api::__private::block_state_from_ordinal(key(1), 0),
            casing: mod_api::__private::block_state_from_ordinal(key(2), 0),
            valve: mod_api::__private::block_state_from_ordinal(key(3), 0),
            gravel: mod_api::__private::block_state_from_ordinal(key(4), 0),
        }
    }
}

/// What a grid cell is.
#[derive(Clone, Copy, Debug)]
struct Cell {
    state: BlockState,
    node: Option<NodeInfo>,
}

/// A level made of hand-placed cells: unset positions are air, and positions in `unloaded` answer
/// no state at all (the unloaded-chunk case).
struct GridWorld {
    host: FakeHost,
    blocks: Blocks,
    cells: HashMap<BlockPos, Cell>,
    unloaded: HashSet<BlockPos>,
    refuses_interface: HashSet<BlockPos>,
}

impl GridWorld {
    fn new() -> Self {
        Self {
            blocks: Blocks::new(),
            host: FakeHost::new(),
            cells: HashMap::new(),
            unloaded: HashSet::new(),
            refuses_interface: HashSet::new(),
        }
    }

    fn casing(&mut self, pos: BlockPos) -> &mut Self {
        self.place(
            pos,
            self.blocks.casing,
            Some(NodeInfo::controller(TANK, true)),
        )
    }

    fn valve(&mut self, pos: BlockPos) -> &mut Self {
        self.place(
            pos,
            self.blocks.valve,
            Some(NodeInfo::controller(TANK, true)),
        )
    }

    fn gravel(&mut self, pos: BlockPos) -> &mut Self {
        self.place(pos, self.blocks.gravel, None)
    }

    fn internal(&mut self, pos: BlockPos) -> &mut Self {
        self.place(pos, self.blocks.gravel, Some(NodeInfo::internal()))
    }

    fn structural(&mut self, pos: BlockPos) -> &mut Self {
        self.place(pos, self.blocks.casing, Some(NodeInfo::structural()))
    }

    fn place(&mut self, pos: BlockPos, state: BlockState, node: Option<NodeInfo>) -> &mut Self {
        self.cells.insert(pos, Cell { state, node });
        self
    }

    fn unloaded(&mut self, pos: BlockPos) -> &mut Self {
        self.unloaded.insert(pos);
        self
    }
}

impl StructureWorld for GridWorld {
    fn host(&self) -> &dyn mod_api::Host {
        &self.host
    }

    fn block_state(&self, pos: BlockPos) -> Option<BlockState> {
        if self.unloaded.contains(&pos) {
            return None;
        }
        Some(
            self.cells
                .get(&pos)
                .map_or(self.blocks.air, |cell| cell.state),
        )
    }

    fn is_air(&self, state: BlockState) -> bool {
        state == self.blocks.air
    }

    fn block_entity(&self, _pos: BlockPos) -> Option<BlockEntityRef> {
        // The framework's tests never look a block entity up: validators that do are package E9's.
        None
    }

    fn node(&self, pos: BlockPos) -> Option<NodeInfo> {
        self.cells.get(&pos).and_then(|cell| cell.node)
    }

    fn can_interface(&self, pos: BlockPos, _multiblock_type: Option<MultiblockType>) -> bool {
        !self.refuses_interface.contains(&pos)
    }
}

// ---------------------------------------------------------------------------------------------
// The dynamic tank's rules and type
// ---------------------------------------------------------------------------------------------

/// `TankValidator`'s casing table (`MekanismBlockTypes.DYNAMIC_TANK` / `DYNAMIC_VALVE`).
struct TankRules {
    blocks: Blocks,
}

impl TankRules {
    fn new() -> Self {
        Self {
            blocks: Blocks::new(),
        }
    }
}

impl CuboidRules for TankRules {
    fn casing_type(&self, state: BlockState) -> CasingType {
        if state == self.blocks.casing {
            CasingType::Frame
        } else if state == self.blocks.valve {
            CasingType::Valve
        } else {
            CasingType::Invalid
        }
    }
}

/// The multiblock type's factories (`MekanismMultiblocks.TANK`).
struct TankKind;

impl MultiblockKind for TankKind {
    fn multiblock_type(&self) -> MultiblockType {
        TANK
    }

    fn create_data(&self) -> crate::data::SharedData {
        crate::data::shared(BaseMultiblockData::new())
    }

    fn create_cache(&self) -> Arc<Mutex<dyn MultiblockCache>> {
        Arc::new(Mutex::new(
            BaseMultiblockCache::new(CachePrefabs::default()),
        ))
    }

    fn create_validator(&self) -> Box<dyn StructureValidator> {
        Box::new(CuboidStructureValidator::new(TankRules::new()))
    }
}

/// A tank that accepts a non-air inner block, for the inner-block tests.
struct PorousKind;

impl MultiblockKind for PorousKind {
    fn multiblock_type(&self) -> MultiblockType {
        TANK
    }

    fn create_data(&self) -> crate::data::SharedData {
        crate::data::shared(BaseMultiblockData::new())
    }

    fn create_cache(&self) -> Arc<Mutex<dyn MultiblockCache>> {
        Arc::new(Mutex::new(
            BaseMultiblockCache::new(CachePrefabs::default()),
        ))
    }

    fn create_validator(&self) -> Box<dyn StructureValidator> {
        Box::new(CuboidStructureValidator::new(PorousRules::new()))
    }
}

/// `TankRules` that also accepts one non-air inner block (the tank's own item slots, in miniature).
struct PorousRules {
    blocks: Blocks,
}

impl PorousRules {
    fn new() -> Self {
        Self {
            blocks: Blocks::new(),
        }
    }
}

impl CuboidRules for PorousRules {
    fn casing_type(&self, state: BlockState) -> CasingType {
        if state == self.blocks.casing {
            CasingType::Frame
        } else if state == self.blocks.valve {
            CasingType::Valve
        } else {
            CasingType::Invalid
        }
    }

    fn validate_inner(
        &self,
        state: BlockState,
        world: &dyn StructureWorld,
        _pos: BlockPos,
    ) -> bool {
        world.is_air(state) || state == self.blocks.gravel
    }
}

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

/// The level's multiblock state, as package E9 owns it.
struct Level {
    store: StructureStore,
    manager: MultiblockManager,
}

impl Level {
    fn new() -> Self {
        Self {
            store: StructureStore::new(),
            manager: MultiblockManager::new(TANK),
        }
    }

    /// Runs one protocol for `structure`, marked for update on tick 1 and run on tick 2.
    /// Builds the structure the way a placement does — the validation walk merges the node's
    /// neighbours — then marks it and runs the protocol on the next tick.
    fn form(
        &mut self,
        host: &mut FakeHost,
        world: &GridWorld,
        kind: &dyn MultiblockKind,
        controller: BlockPos,
    ) -> (crate::structure::StructureId, Option<FormationResult>) {
        self.store.validate(world, 1, controller, Some(TANK));
        let structure = self
            .store
            .node_structure(controller, Some(TANK))
            .expect("the controller names a structure");
        self.store.mark_for_update(world, structure, 1, false);
        let result = host
            .transaction(|host, tx| -> Result<Option<FormationResult>, ()> {
                let tick =
                    self.store
                        .tick(world, kind, &mut self.manager, host, tx, 2, structure, true);
                Ok(tick.formation)
            })
            .unwrap();
        (structure, result)
    }

    fn data(&self, structure: crate::structure::StructureId) -> Option<crate::data::SharedData> {
        self.store
            .structure(structure)
            .and_then(|entry| entry.data())
            .cloned()
    }
}

/// A casing shell from `min` to `max` inclusive: every cell of the cuboid except the inside.
fn shell(world: &mut GridWorld, min: i32, max: i32) {
    for x in min..=max {
        for y in min..=max {
            for z in min..=max {
                let inside = x > min && x < max && y > min && y < max && z > min && z < max;
                if !inside {
                    world.casing(BlockPos::new(x, y, z));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// StructureHelper: the cuboid the plane maps give
// ---------------------------------------------------------------------------------------------

#[test]
fn a_three_cube_of_casings_gives_a_three_cuboid() {
    let mut world = GridWorld::new();
    shell(&mut world, 0, 2);
    let mut level = Level::new();
    // One structure holding every casing: Java gets there by merging neighbours as they are
    // placed, and the port's `add` merges the same way.
    let first = level
        .store
        .reset(&world, BlockPos::new(0, 0, 0), Some(TANK));
    for x in 0..=2 {
        for y in 0..=2 {
            for z in 0..=2 {
                let pos = BlockPos::new(x, y, z);
                if pos == BlockPos::new(0, 0, 0) {
                    continue;
                }
                let single = level.store.reset(&world, pos, Some(TANK));
                level.store.add(&world, first, single);
            }
        }
    }
    let structure = level.store.structure(first).expect("the structure is kept");
    let bounds = StructureHelper::fetch_cuboid(
        structure,
        VoxelCuboid::from_dimensions(3, 3, 3),
        VoxelCuboid::from_dimensions(18, 18, 18),
    )
    .expect("a 3x3x3 shell is a cuboid");
    assert_eq!(bounds.min_pos(), BlockPos::new(0, 0, 0));
    assert_eq!(bounds.max_pos(), BlockPos::new(2, 2, 2));
    assert_eq!(bounds.length(), 3);
    assert_eq!(bounds.height(), 3);
    assert_eq!(bounds.width(), 3);
}

#[test]
fn a_missing_corner_is_not_a_cuboid() {
    let mut world = GridWorld::new();
    shell(&mut world, 0, 2);
    // One corner is a different block, so its three planes never complete.
    world.gravel(BlockPos::new(0, 0, 0));
    let mut level = Level::new();
    let first = level
        .store
        .reset(&world, BlockPos::new(1, 0, 0), Some(TANK));
    for x in 0..=2 {
        for y in 0..=2 {
            for z in 0..=2 {
                let pos = BlockPos::new(x, y, z);
                if pos == BlockPos::new(1, 0, 0) || pos == BlockPos::new(0, 0, 0) {
                    continue;
                }
                let single = level.store.reset(&world, pos, Some(TANK));
                level.store.add(&world, first, single);
            }
        }
    }
    let structure = level.store.structure(first).expect("the structure is kept");
    assert!(
        StructureHelper::fetch_cuboid(
            structure,
            VoxelCuboid::from_dimensions(3, 3, 3),
            VoxelCuboid::from_dimensions(18, 18, 18),
        )
        .is_none(),
        "a missing corner leaves the cuboid unfindable"
    );
}

// ---------------------------------------------------------------------------------------------
// The validator: a hand-built tank
// ---------------------------------------------------------------------------------------------

#[test]
fn a_casing_shell_forms_a_tank() {
    let mut world = GridWorld::new();
    shell(&mut world, 0, 2);
    let mut level = Level::new();
    let mut host = FakeHost::new();
    let controller = BlockPos::new(0, 0, 0);
    let (id, result) = level.form(&mut host, &world, &TankKind, controller);
    assert_eq!(result, Some(FormationResult::SUCCESS));
    let data = level.data(id).expect("a formed structure has data");
    let guard = data.lock().unwrap();
    // 3 * 3 * 3 blocks in the bounds, 26 of them frame blocks (`setShape` and `locations`).
    assert_eq!(guard.base().volume(), 27);
    assert_eq!(guard.base().locations.len(), 26);
    assert!(guard.base().is_formed());
    assert!(
        guard.base().internal_locations.is_empty(),
        "a 3x3x3 tank has no inner block"
    );
    // The render location is the minimum corner, one up (`setShape`).
    assert_eq!(guard.base().render_location, Some(BlockPos::new(0, 1, 0)));
    // The manager filed the cache under the data's id.
    assert!(level.manager.get_cache(guard.base().inventory_id).is_some());
}

#[test]
fn a_hole_in_the_shell_fails_the_precheck() {
    let mut world = GridWorld::new();
    shell(&mut world, 0, 2);
    // The corner that would close the frame is gravel, so its planes never complete.
    world.gravel(BlockPos::new(2, 2, 2));
    let mut level = Level::new();
    let mut host = FakeHost::new();
    let (id, result) = level.form(&mut host, &world, &TankKind, BlockPos::new(0, 0, 0));
    assert_eq!(result, Some(FormationResult::FAIL));
    assert!(
        level.data(id).is_none(),
        "a failed formation leaves no data"
    );
}

#[test]
fn an_inner_block_is_named_in_the_failure_line() {
    // `CuboidStructureValidator.validateNode`: a non-air inner block fails with
    // MULTIBLOCK_INVALID_INNER, the position in indigo and the block's name in white.
    let mut world = GridWorld::new();
    shell(&mut world, 0, 2);
    world.gravel(BlockPos::new(1, 1, 1));
    let mut level = Level::new();
    let mut host = FakeHost::new();
    let (_, result) = level.form(&mut host, &world, &TankKind, BlockPos::new(0, 0, 0));
    let result = result.expect("the protocol ran");
    assert!(!result.is_formed());
    let text = result.text().expect("an inner failure names the block");
    let expected = MekanismLang::MultiblockInvalidInner.translate_colored_args(
        EnumColor::Gray,
        &[
            EnumColor::Indigo.into(),
            text_of_pos(BlockPos::new(1, 1, 1)).into(),
            EnumColor::White.into(),
            world.block_name(world.blocks.gravel).unwrap().into(),
        ],
    );
    assert_eq!(
        text, &expected,
        "the line is the invalid-inner key with its position and block"
    );
}

#[test]
fn a_valve_on_the_wall_is_recorded_with_its_side() {
    let mut world = GridWorld::new();
    shell(&mut world, 0, 2);
    // The east wall's middle block is a valve, so `cuboid.getSide(pos)` is East.
    world.valve(BlockPos::new(2, 1, 1));
    let mut level = Level::new();
    let mut host = FakeHost::new();
    let (id, result) = level.form(&mut host, &world, &TankKind, BlockPos::new(0, 0, 0));
    assert_eq!(result, Some(FormationResult::SUCCESS));
    let data = level.data(id).expect("formed");
    let guard = data.lock().unwrap();
    let valve = guard
        .base()
        .valves
        .data()
        .get(&BlockPos::new(2, 1, 1))
        .expect("the valve is on the east wall");
    assert_eq!(valve.side, Direction::East);
}

#[test]
fn a_cuboid_smaller_than_the_minimum_fails_the_precheck() {
    // `CuboidStructureValidator`'s default bounds are 3x3x3, so a 2x2x2 shell is refused before any
    // block is walked.
    let mut world = GridWorld::new();
    shell(&mut world, 0, 1);
    let mut level = Level::new();
    let mut host = FakeHost::new();
    let (_, result) = level.form(&mut host, &world, &TankKind, BlockPos::new(0, 0, 0));
    assert_eq!(result, Some(FormationResult::FAIL));
}

#[test]
fn an_unloaded_chunk_fails_formation() {
    // `validateNode` fails when the position has no state: an unloaded chunk, or outside the world.
    let mut world = GridWorld::new();
    shell(&mut world, 0, 2);
    world.unloaded(BlockPos::new(1, 2, 1));
    let mut level = Level::new();
    let mut host = FakeHost::new();
    let (_, result) = level.form(&mut host, &world, &TankKind, BlockPos::new(0, 0, 0));
    assert_eq!(result, Some(FormationResult::FAIL));
}

// ---------------------------------------------------------------------------------------------
// The update flow and the structure merge
// ---------------------------------------------------------------------------------------------

#[test]
fn a_marked_structure_forms_on_the_next_tick_only() {
    let mut world = GridWorld::new();
    shell(&mut world, 0, 2);
    let mut level = Level::new();
    let mut host = FakeHost::new();
    // Build the structure the way a placement does, then mark it for tick 10.
    let controller = BlockPos::new(0, 0, 0);
    level.store.validate(&world, 1, controller, Some(TANK));
    let id = level
        .store
        .node_structure(controller, Some(TANK))
        .expect("the controller names a structure");
    let (same_tick, next_tick) = host
        .transaction(
            |host, tx| -> Result<(Option<FormationResult>, Option<FormationResult>), ()> {
                level.store.mark_for_update(&world, id, 10, false);
                let same = level.store.tick(
                    &world,
                    &TankKind,
                    &mut level.manager,
                    host,
                    tx,
                    10,
                    id,
                    true,
                );
                let next = level.store.tick(
                    &world,
                    &TankKind,
                    &mut level.manager,
                    host,
                    tx,
                    11,
                    id,
                    true,
                );
                Ok((same.formation, next.formation))
            },
        )
        .unwrap();
    assert_eq!(same_tick, None, "the tick that marked it does not form");
    assert_eq!(
        next_tick,
        Some(FormationResult::SUCCESS),
        "the next tick forms"
    );
}

#[test]
fn two_casing_structures_merge_into_one() {
    let mut world = GridWorld::new();
    world.casing(BlockPos::new(0, 0, 0));
    world.casing(BlockPos::new(1, 0, 0));
    let mut level = Level::new();
    let a = level
        .store
        .reset(&world, BlockPos::new(0, 0, 0), Some(TANK));
    let b = level
        .store
        .reset(&world, BlockPos::new(1, 0, 0), Some(TANK));
    assert_ne!(a, b);
    level.store.add(&world, a, b);
    let structure = level.store.structure(a).expect("the survivor is kept");
    assert_eq!(
        structure.size(),
        2,
        "both nodes are in the merged structure"
    );
    assert_eq!(
        level
            .store
            .node_structure(BlockPos::new(1, 0, 0), Some(TANK)),
        Some(a)
    );
}

#[test]
fn a_validation_walk_merges_adjacent_casings() {
    // `Structure.validate`'s flood fill: two adjacent casings of the same type become one
    // structure, and a third that is not adjacent is untouched.
    let mut world = GridWorld::new();
    world.casing(BlockPos::new(0, 0, 0));
    world.casing(BlockPos::new(1, 0, 0));
    world.casing(BlockPos::new(4, 0, 0));
    let mut level = Level::new();
    let start = BlockPos::new(0, 0, 0);
    level.store.reset(&world, start, Some(TANK));
    level
        .store
        .reset(&world, BlockPos::new(1, 0, 0), Some(TANK));
    let far = level
        .store
        .reset(&world, BlockPos::new(4, 0, 0), Some(TANK));
    level.store.validate(&world, 5, start, Some(TANK));
    let merged = level.store.node_structure(start, Some(TANK)).unwrap();
    assert_eq!(
        level
            .store
            .node_structure(BlockPos::new(1, 0, 0), Some(TANK)),
        Some(merged)
    );
    assert_eq!(level.store.structure(merged).unwrap().size(), 2);
    assert_eq!(
        level
            .store
            .node_structure(BlockPos::new(4, 0, 0), Some(TANK)),
        Some(far)
    );
    assert_eq!(level.store.structure(far).unwrap().size(), 1);
}

#[test]
fn a_structural_block_joins_the_controller_structure() {
    // `Structure.isCompatible`: a structural block that accepts the type joins a casing.
    let mut world = GridWorld::new();
    world.casing(BlockPos::new(0, 0, 0));
    world.structural(BlockPos::new(1, 0, 0));
    let mut level = Level::new();
    let controller = BlockPos::new(0, 0, 0);
    let structural = BlockPos::new(1, 0, 0);
    level.store.reset(&world, controller, Some(TANK));
    level.store.reset(&world, structural, None);
    level.store.validate(&world, 5, structural, None);
    assert_eq!(
        level.store.node_structure(structural, Some(TANK)),
        level.store.node_structure(controller, Some(TANK)),
        "the structural block ends up in the tank's structure"
    );
}

#[test]
fn a_structural_block_that_refuses_the_type_stays_alone() {
    // `IStructuralMultiblock.canInterface`: structural glass refuses reactor types.
    let mut world = GridWorld::new();
    world.casing(BlockPos::new(0, 0, 0));
    world.structural(BlockPos::new(1, 0, 0));
    world.refuses_interface.insert(BlockPos::new(1, 0, 0));
    let mut level = Level::new();
    let controller = BlockPos::new(0, 0, 0);
    let structural = BlockPos::new(1, 0, 0);
    let controller_structure = level.store.reset(&world, controller, Some(TANK));
    let structural_structure = level.store.reset(&world, structural, None);
    level.store.validate(&world, 5, structural, None);
    assert_eq!(
        level.store.node_structure(structural, None),
        Some(structural_structure)
    );
    assert_eq!(
        level.store.node_structure(controller, Some(TANK)),
        Some(controller_structure)
    );
}

// ---------------------------------------------------------------------------------------------
// Data, controller and the inner block
// ---------------------------------------------------------------------------------------------

#[test]
fn the_update_tag_round_trips_the_bounds() {
    // `MultiblockData.writeUpdateTag` / `readUpdateTag`: volume, render location, min, max and the
    // inventory id, under Mekanism's own keys.
    let mut data = MultiblockBase::new();
    assert!(data.set_shape(Some(VoxelCuboid::new(
        BlockPos::new(10, 20, 30),
        BlockPos::new(12, 22, 32)
    ))));
    data.inventory_id = Some(7);
    let mut tag = Compound::new();
    data.write_update_tag(&mut tag);
    assert_eq!(
        tag.get(&mod_api::JavaString::from(
            mekanism_api::serialization_constants::VOLUME
        )),
        Some(&mod_api::Tag::Int(27))
    );
    let mut read = MultiblockBase::new();
    read.read_update_tag(&tag);
    assert_eq!(read.volume(), 27);
    assert_eq!(read.min_pos(), BlockPos::new(10, 20, 30));
    assert_eq!(read.max_pos(), BlockPos::new(12, 22, 32));
    assert_eq!(read.render_location, Some(BlockPos::new(10, 21, 30)));
    assert_eq!(read.inventory_id, Some(7));
}

#[test]
fn a_valve_only_exposes_its_own_tanks() {
    // `getValveFluidTanks`: a formed multiblock with a wrapped valve hands that valve's tanks, and
    // an unformed one hands nothing.
    let mut data = MultiblockBase::new();
    assert!(data.set_shape(Some(VoxelCuboid::from_dimensions(3, 3, 3))));
    data.set_formed_force(true);
    let pos = BlockPos::new(1, 1, 0);
    let mut valves = Valves::new();
    valves.insert(pos, ValveData::new(Direction::North));
    data.valves = valves;
    assert!(
        data.valve_fluid_tanks(BlockPos::new(2, 1, 0), true, false)
            .is_empty()
    );
    assert!(data.valve_fluid_tanks(pos, true, false).is_empty());
    data.set_formed_force(false);
    assert!(data.valve_fluid_tanks(pos, true, false).is_empty());
}

#[test]
fn the_controller_masters_a_formed_structure() {
    // `TileEntityMultiblock.structureChanged`: the first controller on a formed structure becomes
    // the master, and it tells the valves about the comparator level.
    let mut world = GridWorld::new();
    shell(&mut world, 0, 2);
    world.valve(BlockPos::new(2, 1, 1));
    let mut level = Level::new();
    let mut host = FakeHost::new();
    let controller_pos = BlockPos::new(0, 0, 0);
    // Build the structure the way a placement does, then mark it for tick 10.
    level.store.validate(&world, 1, controller_pos, Some(TANK));
    let id = level
        .store
        .node_structure(controller_pos, Some(TANK))
        .expect("the controller names a structure");
    level.store.mark_for_update(&world, id, 10, false);
    let mut controller = MultiblockController::new(&TankKind, true);
    controller.set_structure(id);
    let (became_formed, comparator_valves, needs_packet) = host
        .transaction(|host, tx| -> Result<(bool, usize, bool), ()> {
            let mut tick = ControllerTick {
                world: &world,
                kind: &TankKind,
                manager: &mut level.manager,
                store: &mut level.store,
                host,
                tx,
                now: 11,
                pos: controller_pos,
                ticker: 3,
            };
            let result = controller.tick_server(&mut tick);
            Ok((
                result.became_formed,
                result.comparator_valves.len(),
                result.needs_packet,
            ))
        })
        .unwrap();
    assert!(
        became_formed,
        "the controller sees the newly formed structure"
    );
    assert!(needs_packet, "the forming edge asks for a packet");
    assert_eq!(
        comparator_valves, 1,
        "the one valve is told about the comparator level"
    );
    assert!(controller.is_master(), "a casing that may master does so");
    assert_eq!(
        controller.cache_id(),
        level
            .data(id)
            .map(|data| data.lock().unwrap().base().inventory_id.unwrap()),
        "the controller remembers the cache id"
    );
}

#[test]
fn an_inner_block_reads_its_multiblock_id() {
    let mut world = GridWorld::new();
    shell(&mut world, 0, 2);
    world.internal(BlockPos::new(1, 1, 1));
    let mut level = Level::new();
    let mut host = FakeHost::new();
    let (id, result) = level.form(&mut host, &world, &PorousKind, BlockPos::new(0, 0, 0));
    assert_eq!(result, Some(FormationResult::SUCCESS));
    let data = level.data(id).expect("formed");
    let mut inner = InternalMultiblock::new(BlockPos::new(1, 1, 1));
    assert!(inner.apply_notice(&StructureNotice::Internal {
        pos: BlockPos::new(1, 1, 1),
        data: Some(data.clone()),
    }));
    assert!(
        inner.has_formed_multiblock(),
        "the inner block learned its multiblock"
    );
    assert_eq!(
        inner.multiblock_uuid(),
        Some(data.lock().unwrap().base().inventory_id.unwrap())
    );
}

#[test]
fn explore_visits_the_connected_positions() {
    // `FormationProtocol.explore`: a flood fill over the positions `check` accepts.
    let mut world = GridWorld::new();
    world.casing(BlockPos::new(0, 0, 0));
    world.casing(BlockPos::new(1, 0, 0));
    world.casing(BlockPos::new(2, 0, 0));
    world.casing(BlockPos::new(5, 0, 0));
    let count = explore_default(
        &world,
        BlockPos::new(0, 0, 0),
        &(),
        |world, _start, _node, pos| world.node(pos).is_some(),
    );
    assert_eq!(count, 3, "three casings are connected, the fourth is not");
}

#[test]
fn the_failure_line_is_gray_with_an_indigo_position() {
    let result = FormationResult::fail_entry_pos(
        MekanismLang::MultiblockInvalidFrame,
        BlockPos::new(1, 2, 3),
    );
    assert!(!result.is_formed());
    assert!(!result.is_no_ignore());
    let text = result.text().expect("the failure has a line");
    // `MULTIBLOCK_INVALID_FRAME`'s `%1$s` is the position in parentheses, colored indigo inside the
    // gray line (`translateColored(GRAY, INDIGO, text(pos))`).
    let pos = text_of_pos(BlockPos::new(1, 2, 3));
    assert_eq!(
        text,
        &MekanismLang::MultiblockInvalidFrame
            .translate_colored_args(EnumColor::Gray, &[EnumColor::Indigo.into(), pos.into()])
    );
}

#[test]
fn a_neighbour_offset_follows_the_direction() {
    let pos = BlockPos::new(4, 5, 6);
    assert_eq!(offset(pos, Direction::Up), BlockPos::new(4, 6, 6));
    assert_eq!(offset(pos, Direction::West), BlockPos::new(3, 5, 6));
    assert_eq!(from_array(to_array(pos)), pos);
}

/// A dynamic tank whose data keeps two item slots and two fluid tanks, as package E9's tank does.
struct StorageKind;

impl MultiblockKind for StorageKind {
    fn multiblock_type(&self) -> MultiblockType {
        TANK
    }
    fn create_validator(&self) -> Box<dyn StructureValidator> {
        TankKind.create_validator()
    }
    fn create_cache(&self) -> Arc<Mutex<dyn MultiblockCache>> {
        Arc::new(Mutex::new(BaseMultiblockCache::with_default_prefabs()))
    }
    fn create_data(&self) -> crate::data::SharedData {
        use crate::data::MultiblockData;
        let mut data = BaseMultiblockData::new();
        let factories = crate::cache::default_prefabs();
        data.base_mut().inventory_slots = (0..2).map(|_| factories.item.unwrap()()).collect();
        data.base_mut().fluid_tanks = (0..2).map(|_| factories.fluid.unwrap()()).collect();
        crate::data::shared(data)
    }
}

/// A tank frame whose two controllers remember a saved cache each, as a split frame leaves them:
/// the controller at the origin names cache 41 (50 stones in slot 1, 1,200 mB of water in tank 0
/// and 125 mB of water in tank 1) and the one two blocks east names cache 42 (30 stones, 700 mB
/// of water and 125 mB of lava). Returns the level, the frame, stone, water and lava.
fn split_tank(
    host: &mut FakeHost,
) -> (
    Level,
    GridWorld,
    mod_api::ItemResource,
    mod_api::FluidResource,
    mod_api::FluidResource,
) {
    use mekanism_api::resource::LargeResourceStack;
    use mod_api::prelude::ItemsHost;
    use mod_api::{FluidIdentity, FluidStack, Identifier, ItemStack};

    let id = Identifier::parse("minecraft:stone").unwrap();
    host.registries.resolve_items([id.clone()]).unwrap();
    let stone = mod_api::ItemResource::of(&ItemStack::new(host.item_key(&id).unwrap(), 1).unwrap());
    let fluid = |name: &str| {
        mod_api::FluidResource::of(&FluidStack {
            fluid: FluidIdentity::of_name(name).unwrap(),
            amount: 1,
            components: None,
        })
    };
    let (water, lava) = (fluid("minecraft:water"), fluid("minecraft:lava"));
    let mut world = GridWorld::new();
    shell(&mut world, 0, 2);
    let mut level = Level::new();
    for (id, controller, items, tank, second) in [
        (41, BlockPos::new(0, 0, 0), 50, 1200, water.clone()),
        (42, BlockPos::new(2, 0, 0), 30, 700, lava.clone()),
    ] {
        let data = StorageKind.create_data();
        let guard = data.lock().unwrap();
        guard.base().inventory_slots[1]
            .set_contents(LargeResourceStack::of(stone.clone(), items).unwrap(), None)
            .unwrap();
        guard.base().fluid_tanks[0]
            .set_contents(LargeResourceStack::of(water.clone(), tank).unwrap(), None)
            .unwrap();
        guard.base().fluid_tanks[1]
            .set_contents(LargeResourceStack::of(second, 125).unwrap(), None)
            .unwrap();
        let cache = StorageKind.create_cache();
        host.transaction(|host, tx| cache.lock().unwrap().sync(&*guard, host, tx))
            .unwrap();
        level.manager.track_cache(id, cache);
        world
            .cells
            .get_mut(&controller)
            .unwrap()
            .node
            .as_mut()
            .unwrap()
            .cache_id = Some(id);
    }
    (level, world, stone, water, lava)
}

/// What a tank cache holds: the stones in slot 1, water in tank 0 and the second tank's fluid.
fn tank_amounts(cache: &Arc<Mutex<dyn MultiblockCache>>) -> [i64; 3] {
    let guard = cache.lock().unwrap();
    let base = guard
        .as_any()
        .downcast_ref::<BaseMultiblockCache>()
        .expect("a tank keeps a base cache");
    [
        base.inventory_slots()[1].amount_as_long(),
        base.fluid_tanks()[0].amount_as_long(),
        base.fluid_tanks()[1].amount_as_long(),
    ]
}

/// FormationProtocol.java:110–121: the first cache becomes the multiblock's, every other one is
/// merged into it, and only what did not fit is rejected. MultiblockCache.java:68–82 and
/// ResourceContainerType.java:279–299 insert at the same index, so slot 1 keeps the stack limit
/// of 64 and the second tank keeps its own fluid.
fn assert_merged(
    level: &mut Level,
    data: &crate::data::SharedData,
    stone: &mod_api::ItemResource,
    water: &mod_api::FluidResource,
    lava: &mod_api::FluidResource,
) {
    let guard = data.lock().unwrap();
    assert!(guard.base().inventory_slots[0].is_empty());
    assert_eq!(
        guard.base().inventory_slots[1].resource(),
        Some(stone.clone())
    );
    assert_eq!(guard.base().inventory_slots[1].amount_as_long(), 64);
    assert_eq!(guard.base().fluid_tanks[0].resource(), Some(water.clone()));
    assert_eq!(guard.base().fluid_tanks[0].amount_as_long(), 1900);
    let rejects = level.manager.take_rejects();
    assert_eq!(rejects.len(), 1);
    assert_eq!(rejects[0].contents.rejected_items, [(stone.clone(), 16)]);
    // HashMap order decides which cache is merged first, so either fluid can be the one retained.
    let retained = guard.base().fluid_tanks[1].resource().unwrap();
    assert_eq!(guard.base().fluid_tanks[1].amount_as_long(), 125);
    let refused = if retained == *water { lava } else { water };
    assert_eq!(
        rejects[0].contents.rejected_fluids,
        [(refused.clone(), 125)]
    );
}

#[test]
fn two_saved_caches_form_one_multiblock_and_reject_only_what_did_not_fit() {
    let mut host = FakeHost::new();
    let (mut level, world, stone, water, lava) = split_tank(&mut host);
    let pointer = BlockPos::new(0, 0, 0);
    let (structure, result) = level.form(&mut host, &world, &StorageKind, pointer);
    assert_eq!(result, Some(FormationResult::SUCCESS));
    let data = level.data(structure).unwrap();
    assert_merged(&mut level, &data, &stone, &water, &lava);
}

/// A formed master whose structure is to be rechecked runs `Structure.doImmediateUpdate`
/// (`TileEntityMultiblock.java:113-115`). Its protocol reads each controller tile's cache id as it
/// is now (`CuboidStructureValidator.java:137`): after a formation every controller names the merged
/// cache, so the run merges that cache's contents into a new one. The walk that follows gives the
/// tiles a fresh structure (`Structure.java:141`, `256-259`), so the frame is left unformed, and the
/// next formation takes the contents from the cache its controllers name.
#[test]
fn an_immediate_update_keeps_the_formed_cache_for_the_next_formation() {
    use crate::structure::StructureTick;
    let mut host = FakeHost::new();
    let (mut level, mut world, stone, water, lava) = split_tank(&mut host);
    let pointer = BlockPos::new(0, 0, 0);
    let (formed, result) = level.form(&mut host, &world, &StorageKind, pointer);
    assert_eq!(result, Some(FormationResult::SUCCESS));
    let data = level.data(formed).unwrap();
    assert_merged(&mut level, &data, &stone, &water, &lava);
    let merged = level.manager.cache_ids();
    let [first] = merged[..] else {
        panic!("one merged cache: {merged:?}");
    };
    // The formed tiles name the merged cache.
    for cell in world.cells.values_mut() {
        if let Some(node) = cell.node.as_mut()
            && node.is_controller()
        {
            node.cache_id = Some(first);
        }
    }
    let tick = host
        .transaction(|host, tx| -> Result<StructureTick, ()> {
            Ok(level.store.do_immediate_update(
                &world,
                &StorageKind,
                &mut level.manager,
                host,
                tx,
                3,
                formed,
            ))
        })
        .unwrap();
    assert_eq!(tick.formation, Some(FormationResult::SUCCESS));
    assert!(level.data(formed).is_none(), "the frame is left unformed");
    assert!(level.manager.get_cache(Some(first)).is_none());
    assert!(level.manager.take_rejects().is_empty());
    let merged = level.manager.cache_ids();
    let [second] = merged[..] else {
        panic!("one cache after the update: {merged:?}");
    };
    assert_ne!(second, first, "a formation files its cache under a new id");
    let cache = level
        .manager
        .get_cache(Some(second))
        .unwrap_or_else(|| panic!("cache {second} holds the update's merge"));
    assert_eq!(tank_amounts(&cache), [64, 1900, 125]);
    // The protocol's notices gave the controllers the new id.
    for cell in world.cells.values_mut() {
        if let Some(node) = cell.node.as_mut()
            && node.is_controller()
        {
            node.cache_id = Some(second);
        }
    }
    let (reformed, result) = level.form(&mut host, &world, &StorageKind, pointer);
    assert_eq!(result, Some(FormationResult::SUCCESS));
    assert_ne!(reformed, formed);
    let data = level.data(reformed).unwrap();
    let guard = data.lock().unwrap();
    assert_eq!(guard.base().inventory_slots[1].resource(), Some(stone));
    assert_eq!(guard.base().inventory_slots[1].amount_as_long(), 64);
    assert_eq!(guard.base().fluid_tanks[0].amount_as_long(), 1900);
    drop(guard);
    assert!(level.manager.take_rejects().is_empty());
    assert!(level.manager.get_cache(Some(second)).is_none());
    let merged = level.manager.cache_ids();
    assert_eq!(
        merged.len(),
        1,
        "one cache after the reformation: {merged:?}"
    );
    assert_ne!(merged, [second]);
}

/// An enclosing interaction can veto a fully applied formation. Every write of
/// `FormationProtocol.doUpdate` runs in its transaction (`MultiblockCache.java:75`, the root
/// transaction around `merge`), so the abort leaves each saved cache exactly as it was and the
/// next formation merges the same contents.
#[test]
fn an_aborted_formation_leaves_the_saved_caches_and_the_reform_takes_them() {
    use mekanism_api::resource::LargeResourceStack;

    let mut host = FakeHost::new();
    let (mut level, mut world, stone, water, lava) = split_tank(&mut host);
    let pointer = BlockPos::new(0, 0, 0);
    level.store.validate(&world, 1, pointer, Some(TANK));
    let trial = level.store.node_structure(pointer, Some(TANK)).unwrap();
    let aborted = host.transaction(|host, tx| {
        let (_, result) =
            level
                .store
                .run_update(&world, &StorageKind, &mut level.manager, host, tx, trial);
        assert_eq!(result, FormationResult::SUCCESS);
        Err::<(), _>("cancel enclosing interaction")
    });
    assert!(aborted.is_err());
    assert!(level.data(trial).is_none());
    assert!(level.manager.take_rejects().is_empty());
    for (id, amounts) in [(41, [50, 1200, 125]), (42, [30, 700, 125])] {
        let cache = level
            .manager
            .get_cache(Some(id))
            .unwrap_or_else(|| panic!("cache {id} survives the abort"));
        assert_eq!(tank_amounts(&cache), amounts, "cache {id} after the abort");
    }
    let (structure, result) = level.form(&mut host, &world, &StorageKind, pointer);
    assert_eq!(result, Some(FormationResult::SUCCESS));
    let data = level.data(structure).unwrap();
    assert_merged(&mut level, &data, &stone, &water, &lava);
    let id = {
        let mut guard = data.lock().unwrap();
        guard.base().inventory_slots[1]
            .set_contents(LargeResourceStack::of(stone.clone(), 61).unwrap(), None)
            .unwrap();
        guard.base_mut().mark_for_save();
        guard.base().inventory_id.unwrap()
    };
    level.manager.mark_ticked(data);
    level.manager.end_of_tick(&mut host);
    // Both old IDs were consumed. All casing references now share the one saved cache.
    assert_eq!(level.manager.cache_ids(), [id]);
    let image = level.manager.save(&mut host).unwrap();
    let mut reopened = Level::new();
    reopened
        .manager
        .load(&StorageKind, &mut host, &image)
        .unwrap();
    for cell in world.cells.values_mut() {
        cell.node.as_mut().unwrap().cache_id = Some(id);
    }
    let (structure, result) = reopened.form(&mut host, &world, &StorageKind, pointer);
    assert_eq!(result, Some(FormationResult::SUCCESS));
    let data = reopened.data(structure).unwrap();
    let guard = data.lock().unwrap();
    assert_ne!(guard.base().inventory_id, Some(id));
    assert!(reopened.manager.get_cache(Some(id)).is_none());
    assert!(reopened.manager.take_rejects().is_empty());
    assert!(guard.base().inventory_slots[0].is_empty());
    assert_eq!(guard.base().inventory_slots[1].resource(), Some(stone));
    assert_eq!(guard.base().inventory_slots[1].amount_as_long(), 61);
    assert_eq!(guard.base().fluid_tanks[0].amount_as_long(), 1900);
}
