// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use super::*;
use mekanism_api::MekanismLang;
use mekanism_multiblock::{FormationResult, MultiblockKind};
use mod_api::testing::FakeHost;
use mod_api::{BlockEntityRef, BlockState, Host};

pub(super) struct GridWorld {
    pub(super) host: FakeHost,
    blocks: MultiblockBlocks,
    placed: HashMap<BlockPos, MultiblockBlock>,
    pub(super) casings: LevelCasings,
}

impl GridWorld {
    fn frame(block: MultiblockBlock, [width, height, depth]: [i32; 3]) -> Self {
        let mut grid = Self {
            host: FakeHost::new(),
            blocks: MultiblockBlocks::new(),
            placed: HashMap::new(),
            casings: LevelCasings::default(),
        };
        for (slot, block) in MultiblockBlock::ALL.into_iter().enumerate() {
            grid.blocks.set(
                block,
                mod_api::__private::parts_installation::block_key(slot as u32 + 1),
            );
        }
        for x in 0..width {
            for y in 0..height {
                for z in 0..depth {
                    if x == 0
                        || y == 0
                        || z == 0
                        || x == width - 1
                        || y == height - 1
                        || z == depth - 1
                    {
                        grid.place(BlockPos::new(x, y, z), block);
                    }
                }
            }
        }
        grid
    }

    fn place(&mut self, pos: BlockPos, block: MultiblockBlock) {
        self.placed.insert(pos, block);
        self.host.level.block_entity(to_array(pos));
        self.casings.load(
            self.block_entity(pos).unwrap(),
            pos,
            self.blocks.node_info(block, None),
            |_| true,
        );
    }

    fn form(&mut self, kind: &dyn MultiblockKind) -> FormationResult {
        let mut casings = std::mem::take(&mut self.casings);
        let state = &mut casings.multiblocks;
        let id = kind.multiblock_type();
        let pos = BlockPos::new(0, 0, 0);
        state.structures.validate(self, 1, pos, Some(id));
        let structure = state.structures.node_structure(pos, Some(id)).unwrap();
        let manager = state
            .managers
            .entry(id)
            .or_insert_with(|| mekanism_multiblock::MultiblockManager::new(id));
        let result = FakeHost::new()
            .transaction(|host, tx| -> Result<_, ()> {
                Ok(state
                    .structures
                    .run_update(self, kind, manager, host, tx, structure)
                    .1)
            })
            .unwrap();
        self.casings = casings;
        result
    }

    pub(super) fn data(&self, pos: BlockPos, kind: MultiblockType) -> Option<SharedData> {
        self.casings.formed(self.block_entity(pos)?, pos, kind)
    }
}

impl StructureWorld for GridWorld {
    fn host(&self) -> &dyn Host {
        &self.host
    }
    fn block_state(&self, pos: BlockPos) -> Option<BlockState> {
        let key = self
            .placed
            .get(&pos)
            .and_then(|block| self.blocks.key(*block))
            .unwrap_or_else(|| mod_api::__private::parts_installation::block_key(0));
        Some(mod_api::__private::block_state_from_ordinal(key, 0))
    }
    fn is_air(&self, state: BlockState) -> bool {
        state.block() == mod_api::__private::parts_installation::block_key(0)
    }
    fn block_entity(&self, pos: BlockPos) -> Option<BlockEntityRef> {
        self.host()
            .block_entity(self.host.level.level(), to_array(pos))
    }
    fn node(&self, pos: BlockPos) -> Option<NodeInfo> {
        self.block_entity(pos)?;
        Some(self.blocks.node_info(*self.placed.get(&pos)?, None))
    }
}

#[test]
fn boiler_checks_resident_dispersers_and_excludes_elements_from_water_volume() {
    use MultiblockBlock::*;
    use mekanism_multiblocks::boiler::{BoilerKind, BoilerMultiblockData};
    // BoilerValidator.java:55–85,122–151. The lower two 3×3 layers hold water except
    // at the element. The two layers above the disperser hold steam.
    let mut world = GridWorld::frame(BoilerCasing, [3, 5, 3]);
    let kind = BoilerKind::new(world.blocks);
    let disperser = BlockPos::new(1, 2, 1);
    world.place(BlockPos::new(1, 1, 1), SuperheatingElement);
    world.place(disperser, PressureDisperser);
    world.host.level.remove_block_entity(to_array(disperser));
    assert_eq!(
        world.form(&kind),
        FormationResult::fail_entry(MekanismLang::BoilerInvalidNoDisperser)
    );
    world.place(disperser, PressureDisperser);
    assert_eq!(world.form(&kind), FormationResult::SUCCESS);
    let data = world
        .data(BlockPos::new(0, 0, 0), kind.multiblock_type())
        .unwrap();
    let data = data.lock().unwrap();
    let boiler = data
        .as_any()
        .downcast_ref::<BoilerMultiblockData>()
        .unwrap();
    assert_eq!(
        (
            boiler.water_volume(),
            boiler.steam_volume(),
            boiler.superheating_elements
        ),
        (17, 18, 1)
    );
}

#[test]
fn a_connected_shell_of_elements_can_seal_an_invalid_boiler_air_pocket() {
    use MultiblockBlock::*;
    use mekanism_multiblocks::boiler::BoilerKind;
    // BoilerValidator.java:115–151. A 5×4×5 pocket behind a closed shell leaves more
    // unreachable air than the 9×9 bottom frame adds to the water flood fill.
    let mut world = GridWorld::frame(BoilerCasing, [9, 9, 9]);
    for x in 1..8 {
        for z in 1..8 {
            world.place(BlockPos::new(x, 7, z), PressureDisperser);
            for y in 1..7 {
                if x == 1 || x == 7 || y == 1 || y == 6 || z == 1 || z == 7 {
                    world.place(BlockPos::new(x, y, z), SuperheatingElement);
                }
            }
        }
    }
    assert_eq!(
        world.form(&BoilerKind::new(world.blocks)),
        FormationResult::fail_entry(MekanismLang::BoilerInvalidAirPockets)
    );
}

struct Members(HashMap<BlockEntityRef, MatrixMember>);
impl MatrixCells for Members {
    fn member(&self, world: &dyn StructureWorld, pos: BlockPos) -> Option<MatrixMember> {
        self.0.get(&world.block_entity(pos)?).cloned()
    }
}

#[test]
fn matrix_requires_resident_cells_then_providers_and_both_casings_lose_a_split_frame() {
    use MultiblockBlock::*;
    use mekanism_api::tier::BaseTier;
    use mekanism_multiblocks::matrix::{MatrixKind, MatrixMultiblockData};
    use mekanism_multiblocks::tiles::matrix_member;

    // MatrixValidator.java:38–72. The frame surrounds two inner blocks. Absence of both
    // reports the cell first. The basic cell owns 8 GJ, the basic provider allows 256 kJ/t.
    let mut world = GridWorld::frame(InductionCasing, [4, 3, 3]);
    let mut members = HashMap::new();
    let kind = |members: &HashMap<_, _>, blocks| {
        MatrixKind::new(blocks, Arc::new(Members(members.clone())))
    };
    assert_eq!(
        world.form(&kind(&members, world.blocks)),
        FormationResult::fail_entry(MekanismLang::MatrixNoCells)
    );
    for (x, block) in [
        (1, InductionCell(BaseTier::Basic)),
        (2, InductionProvider(BaseTier::Basic)),
    ] {
        let pos = BlockPos::new(x, 1, 1);
        world.place(pos, block);
        let member = matrix_member(block).unwrap();
        if let MatrixMember::Cell(cell) = &member {
            cell.set_energy(5_000_000_123, None).unwrap();
        }
        members.insert(world.block_entity(pos).unwrap(), member);
        if x == 1 {
            assert_eq!(
                world.form(&kind(&members, world.blocks)),
                FormationResult::fail_entry(MekanismLang::MatrixNoProviders)
            );
        }
    }
    let kind = kind(&members, world.blocks);
    assert_eq!(world.form(&kind), FormationResult::SUCCESS);
    let left = BlockPos::new(0, 1, 1);
    let right = BlockPos::new(3, 1, 1);
    let id = kind.multiblock_type();
    let shared = world.data(left, id).unwrap();
    assert!(Arc::ptr_eq(&shared, &world.data(right, id).unwrap()));
    {
        let guard = shared.lock().unwrap();
        let matrix = guard
            .as_any()
            .downcast_ref::<MatrixMultiblockData>()
            .unwrap();
        assert_eq!(
            (
                matrix.get_energy(),
                matrix.storage_cap(),
                matrix.transfer_cap()
            ),
            (5_000_000_123, 8_000_000_000, 256_000)
        );
    }
    let corner = BlockPos::new(0, 0, 0);
    assert!(
        world
            .casings
            .remove(world.block_entity(corner).unwrap(), corner)
    );
    assert!(world.data(left, id).is_none() && world.data(right, id).is_none());
    assert!(!shared.lock().unwrap().base().is_formed());
}

impl GridWorld {
    pub(super) fn formed_boiler() -> Self {
        use MultiblockBlock::*;
        let mut grid = Self::frame(BoilerCasing, [3, 5, 3]);
        grid.place(BlockPos::new(1, 1, 1), SuperheatingElement);
        grid.place(BlockPos::new(1, 2, 1), PressureDisperser);
        let kind = mekanism_multiblocks::boiler::BoilerKind::new(grid.blocks);
        assert_eq!(grid.form(&kind), FormationResult::SUCCESS);
        grid
    }

    pub(super) fn formed_matrix() -> Self {
        use MultiblockBlock::*;
        use mekanism_api::tier::BaseTier;
        let mut grid = Self::frame(InductionCasing, [4, 3, 3]);
        let mut members = HashMap::new();
        for (x, block) in [
            (1, InductionCell(BaseTier::Basic)),
            (2, InductionProvider(BaseTier::Basic)),
        ] {
            let pos = BlockPos::new(x, 1, 1);
            grid.place(pos, block);
            let member = mekanism_multiblocks::tiles::matrix_member(block).unwrap();
            members.insert(grid.block_entity(pos).unwrap(), member);
        }
        let kind =
            mekanism_multiblocks::matrix::MatrixKind::new(grid.blocks, Arc::new(Members(members)));
        assert_eq!(grid.form(&kind), FormationResult::SUCCESS);
        grid
    }
}
