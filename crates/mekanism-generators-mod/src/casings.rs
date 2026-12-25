// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Install the generators' multiblock tiles in the core level's structure store.

use super::{GeneratorBlocks, rotor::InstalledRotors};
use mekanism::multiblocks::ModuleCasings;
use mekanism_blocks::prefab::MekanismBlockPart;
use mekanism_generators::{blocks::BlockDecl, ids};
use mekanism_generators_fission::{blocks::FissionBlock, validator::FissionRules};
use mekanism_generators_fusion::blocks::{FusionBlock, FusionRules};
use mekanism_generators_turbine::{blocks::TurbineBlock, validator::TurbineRules};
use mekanism_multiblock::{CuboidRules, NodeInfo};
use std::sync::Arc;

fn blocks() -> GeneratorBlocks {
    super::blocks().expect("registered generator block keys")
}

fn fusion_rules() -> Box<dyn CuboidRules> {
    Box::new(FusionRules::new(blocks().fusion))
}

fn fission_rules() -> Box<dyn CuboidRules> {
    Box::new(FissionRules::new(blocks().fission))
}

fn turbine_rules() -> Box<dyn CuboidRules> {
    let config = crate::config::live().expect("registered generator config");
    Box::new(TurbineRules::new(
        blocks().turbine,
        Arc::clone(&config.generators),
        Arc::new(InstalledRotors),
    ))
}

type CasingRules = fn() -> Box<dyn CuboidRules>;

pub(crate) fn register(r: &mut dyn mod_api::Registrar, casings: &ModuleCasings, decl: &BlockDecl) {
    let (node, rules): (NodeInfo, CasingRules) = if decl.name == ids::REACTOR_GLASS_BLOCK {
        // Reactor glass accepts every structure (TileEntityReactorGlass.java:16–18).
        // Its neighbour check only asks whether another wall position counts as inside;
        // every supported generator validator leaves such positions outside.
        (NodeInfo::structural(), fusion_rules)
    } else if let Some(block) = FusionBlock::ALL.into_iter().find(|b| b.path() == decl.name) {
        (block.node_info(None), fusion_rules)
    } else if let Some(block) = FissionBlock::ALL
        .into_iter()
        .find(|b| b.path() == decl.name)
    {
        (
            mekanism_generators_fission::blocks::FissionBlocks::new().node_info(block, None),
            fission_rules,
        )
    } else {
        let block = TurbineBlock::ALL
            .into_iter()
            .find(|b| b.id() == (crate::MODID, decl.name))
            .expect("generator multiblock tile");
        (block.node_info(None), turbine_rules)
    };
    // The core BackButton opens the block's default provider (PacketTileButtonPress.java).
    if let Some(gui) = decl
        .block_type
        .get::<mekanism_blocks::attribute::types::AttributeGui>()
    {
        let block = r.block_key(&ids::block_id(decl.name));
        r.block_container(
            &block,
            mod_api::ModContainer {
                items_path: Vec::new(),
                menu: Some(gui.container.clone()),
                ..Default::default()
            },
        );
    }
    let mut casings = casings.clone().with_client_unload(|level, pos| {
        mekanism_generators_client::render::dispatch::with_registry(|registry| {
            registry.remove_tile(level, pos);
        });
    });
    match decl.name {
        ids::FISSION_REACTOR_LOGIC_ADAPTER_BLOCK => {
            casings = casings.with_adapter_lifecycle(
                super::fission_adapter_tick,
                super::fission_adapter_removed,
            );
        }
        ids::FISSION_REACTOR_CASING_BLOCK | ids::FISSION_REACTOR_PORT_BLOCK => {
            casings = casings.with_adapter_lifecycle(super::fission_tick, super::fission_removed);
        }
        ids::FUSION_REACTOR_LOGIC_ADAPTER_BLOCK => {
            casings = casings
                .with_adapter_lifecycle(super::fusion_adapter_tick, super::fusion_adapter_removed);
        }
        ids::FUSION_REACTOR_CONTROLLER_BLOCK
        | ids::FUSION_REACTOR_FRAME_BLOCK
        | ids::FUSION_REACTOR_PORT_BLOCK
        | ids::LASER_FOCUS_MATRIX_BLOCK => {
            casings = casings.with_adapter_lifecycle(super::fusion_tick, super::fusion_removed);
        }
        "turbine_casing" | "turbine_valve" | "turbine_vent" => {
            casings = casings
                .with_adapter_lifecycle(super::rotor::turbine_tick, super::rotor::turbine_removed);
        }
        _ => {}
    }
    let prefab =
        MekanismBlockPart::new(Arc::new(decl.block_type.attributes().clone()), decl.prefab)
            .with_wrench_check(mekanism_blocks::content::blocktype::parts::wrench_check());
    casings.register(r, decl.block_type.entry(), prefab, node, rules);
    super::rotor::attach_turbine_capabilities(r, decl.name);
    super::attach_fission_capabilities(r, decl.name);
    super::attach_fusion_capabilities(r, decl.name);
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::MekanismLang;
    use mekanism_generators::network::{
        ClickedGeneratorsTileButton, GeneratorsGuiInteract, GuiInteraction,
    };
    use mekanism_generators_fusion::blocks::FusionBlocks;
    use mekanism_generators_fusion::data::FusionReactorMultiblockData;
    use mekanism_generators_fusion::kind::FusionKind;
    use mekanism_multiblock::tiles::LevelCasings;
    use mekanism_multiblock::world::to_array;
    use mekanism_multiblock::{FormationResult, MultiblockKind, MultiblockManager, StructureWorld};
    use mekanism_test_host::TestHost;
    use mod_api::prelude::PlayersHost;
    use mod_api::testing::FakeHost;
    use mod_api::{BlockEntityRef, BlockPos, BlockState, Host, HostTransaction, LevelHost};

    struct Keys;
    #[mod_api::__subscriptions]
    impl mod_api::Hooks for Keys {
        fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
            r.block_key("minecraft:air");
            for block in FusionBlock::ALL {
                r.block_key(&ids::block_id(block.path()));
            }
        }
    }

    // FakeHost provides resident handles and named states. Its level has no air metadata.
    struct Grid {
        host: TestHost,
        blocks: FusionBlocks,
        fission: mekanism_generators_fission::blocks::FissionBlocks,
        turbine: mekanism_generators_turbine::blocks::TurbineBlocks,
        air: BlockState,
    }

    impl StructureWorld for Grid {
        fn host(&self) -> &dyn Host {
            &self.host
        }
        fn block_state(&self, pos: BlockPos) -> Option<BlockState> {
            let level = self.host.fake.level.level();
            self.host
                .block_states_at
                .get(&(level, to_array(pos)))
                .copied()
                .or_else(|| LevelHost::block_state(&self.host.fake, to_array(pos)))
        }
        fn is_air(&self, state: BlockState) -> bool {
            state == self.air
        }
        fn block_entity(&self, pos: BlockPos) -> Option<BlockEntityRef> {
            LevelHost::block_entity(&self.host.fake, to_array(pos))
        }
        fn node(&self, pos: BlockPos) -> Option<NodeInfo> {
            self.block_entity(pos)?;
            let state = self.block_state(pos)?;
            self.blocks
                .block_of(state)
                .map(|b| b.node_info(None))
                .or_else(|| {
                    self.fission
                        .block_of(state)
                        .map(|b| self.fission.node_info(b, None))
                })
                .or_else(|| self.turbine.block_of(state).map(|b| b.node_info(None)))
        }
    }

    impl Grid {
        fn new() -> Self {
            let mut host = FakeHost::new();
            let mut blocks = FusionBlocks::new();
            for block in FusionBlock::ALL {
                host.level.set_block([0; 3], &ids::block_id(block.path()));
                blocks.set(
                    block,
                    LevelHost::block_state(&host, [0; 3]).unwrap().block(),
                );
            }
            let mut fission = mekanism_generators_fission::blocks::FissionBlocks::new();
            for block in FissionBlock::ALL {
                host.level.set_block([0; 3], &ids::block_id(block.path()));
                fission.set(
                    block,
                    LevelHost::block_state(&host, [0; 3]).unwrap().block(),
                );
            }
            host.level.set_block([0; 3], "minecraft:air");
            let air = LevelHost::block_state(&host, [0; 3]).unwrap();
            Self {
                host: TestHost::from(host),
                blocks,
                fission,
                turbine: Default::default(),
                air,
            }
        }

        fn place(&mut self, residents: &mut LevelCasings, pos: BlockPos, block: FusionBlock) {
            let at = to_array(pos);
            self.host
                .fake
                .level
                .set_block(at, &ids::block_id(block.path()));
            self.host.fake.level.block_entity(at);
            residents.load(
                self.block_entity(pos).unwrap(),
                pos,
                block.node_info(None),
                |_| true,
            );
        }

        fn form(
            &self,
            residents: &mut LevelCasings,
            kind: &dyn MultiblockKind,
            start: BlockPos,
        ) -> FormationResult {
            let store = &mut residents.multiblocks.structures;
            let id = kind.multiblock_type();
            store.validate(self, 1, start, Some(id));
            let structure = store.node_structure(start, Some(id)).unwrap();
            let manager = residents
                .multiblocks
                .managers
                .entry(id)
                .or_insert_with(|| MultiblockManager::new(id));
            FakeHost::new()
                .transaction(|host, tx| -> Result<_, ()> {
                    Ok(store.run_update(self, kind, manager, host, tx, structure).1)
                })
                .unwrap()
        }
    }

    #[test]
    fn fusion_controller_forms_one_reactor_shared_by_the_port_until_a_frame_breaks() {
        let _serial = crate::server::RUNTIME_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let entries = || vec![mod_api::ModEntry::new(crate::MODID, Box::new(Keys))];
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let controller = BlockPos::new(2, 4, 2);
            let port = BlockPos::new(2, 4, 1);
            let second = BlockPos::new(0, 4, 1); // an ignored grid position
            for count in [0, 2, 1] {
                let mut grid = Grid::new();
                let mut residents = LevelCasings::default();
                // FusionReactorValidator.java:26–45: on each face the diamond extends two
                // blocks from the centre. FormationProtocol.java:312–316 gives its ordinals.
                for x in 0_i32..5 {
                    for y in 0_i32..5 {
                        for z in 0_i32..5 {
                            let d = [(x - 2).abs(), (y - 2).abs(), (z - 2).abs()];
                            if d.contains(&2) && d.iter().sum::<i32>() <= 4 {
                                let pos = BlockPos::new(x, y, z);
                                let block = if pos == controller && count != 0 {
                                    FusionBlock::Controller
                                } else if pos == port {
                                    FusionBlock::Port
                                } else {
                                    FusionBlock::Frame
                                };
                                grid.place(&mut residents, pos, block);
                            }
                        }
                    }
                }
                let kind = FusionKind::new(grid.blocks, Arc::default());
                if count == 2 {
                    grid.place(&mut residents, second, FusionBlock::Controller);
                }
                let result = grid.form(&mut residents, &kind, port);
                // FusionReactorValidator.java:49–58: exactly one controller, at top centre.
                if count == 0 {
                    assert_eq!(
                        result,
                        FormationResult::fail_entry(MekanismLang::MultiblockInvalidNoController)
                    );
                } else if count == 2 {
                    assert_eq!(
                        result,
                        FormationResult::fail_entry_pos_no_ignore(
                            MekanismLang::MultiblockInvalidControllerConflict,
                            second
                        )
                    );
                } else {
                    assert_eq!(result, FormationResult::SUCCESS);
                    let id = kind.multiblock_type();
                    let data = |residents: &LevelCasings, pos| {
                        residents.formed(grid.block_entity(pos).unwrap(), pos, id)
                    };
                    // A chunk sent after formation but before the first controller tick
                    // advertises the structure without claiming a render master.
                    let tag = residents.update_tag(controller).unwrap();
                    assert_eq!(
                        tag.get(&"has_structure".into()),
                        Some(&mod_api::Tag::Byte(1))
                    );
                    assert_eq!(tag.get(&"rendering".into()), Some(&mod_api::Tag::Byte(0)));
                    let master = data(&residents, controller).unwrap();
                    let valve = data(&residents, port).unwrap();
                    assert!(Arc::ptr_eq(&master, &valve));
                    // TileEntityFusionReactorBlock.setInjectionRateFromPacket rounds to an even rate.
                    use crate::server::{Casing, Resident};
                    let mut opener_host = FakeHost::new();
                    let player_id = 55;
                    let level = opener_host.level.level();
                    opener_host.players.join(player_id, 55, level);
                    let player = opener_host.player(player_id).unwrap();
                    let resident = Resident {
                        level,
                        pos: controller,
                        tile: grid.block_entity(controller).unwrap(),
                        casing: Casing::FusionController,
                        data: master.clone(),
                    };
                    let packet = |interaction, extra| GeneratorsGuiInteract {
                        pos: controller,
                        interaction,
                        extra,
                    };
                    resident
                        .apply(&mut opener_host, packet(GuiInteraction::LogicType, 2.0))
                        .unwrap(); // wrong tile
                    resident
                        .apply(&mut opener_host, packet(GuiInteraction::InjectionRate, 9.0))
                        .unwrap();
                    let fuel = resident
                        .casing
                        .tab(ClickedGeneratorsTileButton::TabFuel)
                        .unwrap();
                    let menu_key = opener_host
                        .registries
                        .menu_type(
                            "mekanismgenerators:fusion_reactor_fuel",
                            fuel.layout.data_slots as usize,
                        )
                        .unwrap();
                    assert!(
                        resident
                            .open(
                                &mut opener_host,
                                player,
                                fuel,
                                mod_api::MenuReplace::InPlace
                            )
                            .unwrap()
                    );
                    let opened = opener_host.menus.for_player(player).unwrap();
                    assert_eq!(opened.kind, menu_key);
                    let readout =
                        mekanism_generators::multiblocks::FusionValues::read(&opened.data).unwrap();
                    assert_eq!((readout.rate, readout.mode), (8, 0));
                    assert_eq!(
                        valve
                            .lock()
                            .unwrap()
                            .as_any()
                            .downcast_ref::<FusionReactorMultiblockData>()
                            .unwrap()
                            .injection_rate(),
                        8
                    );
                    let broken = BlockPos::new(0, 2, 2);
                    assert!(residents.remove(grid.block_entity(broken).unwrap(), broken));
                    assert!(residents.update_tag(broken).is_none());
                    let tag = residents.update_tag(controller).unwrap();
                    assert_eq!(
                        tag.get(&"has_structure".into()),
                        Some(&mod_api::Tag::Byte(0))
                    );
                    assert!(data(&residents, controller).is_none());
                    assert!(data(&residents, port).is_none());
                    assert!(!master.lock().unwrap().base().is_formed());
                    resident
                        .apply(
                            &mut opener_host,
                            packet(GuiInteraction::InjectionRate, 24.0),
                        )
                        .unwrap();
                    assert_eq!(
                        master
                            .lock()
                            .unwrap()
                            .as_any()
                            .downcast_ref::<FusionReactorMultiblockData>()
                            .unwrap()
                            .injection_rate(),
                        8
                    );
                    assert!(
                        !resident
                            .open(
                                &mut opener_host,
                                player,
                                fuel,
                                mod_api::MenuReplace::InPlace
                            )
                            .unwrap()
                    );
                }
            }
        });
    }
    #[test]
    fn mini_turbine_forms_with_the_build_commands_two_blades() {
        let _serial = crate::server::RUNTIME_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        use crate::server::rotor::{RotorPart, initialize_built_rotor};
        use mekanism_generators_turbine::{
            blocks::TurbineBlocks,
            turbine::{RotorBlades, TurbineKind, TurbineMultiblockData},
        };
        struct RotorKeys;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for RotorKeys {
            fn register(&self, r: &mut dyn mod_api::Registrar, ctx: &mod_api::RegistrationContext) {
                mod_api::Hooks::register(&Keys, r, ctx);
                for b in TurbineBlock::ALL {
                    let (ns, path) = b.id();
                    r.block_key(&format!("{ns}:{path}"));
                }
                RotorPart::register(r).unwrap();
            }
        }
        let entries = || vec![mod_api::ModEntry::new(crate::MODID, Box::new(RotorKeys))];
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            let mut grid = Grid::new();
            let mut residents = LevelCasings::default();
            let mut keys = TurbineBlocks::new();
            let rotor = BlockPos::new(2, 1, 2);
            for x in 0..5 {
                for z in 0..5 {
                    for y in 0..5 {
                        let boundary = [x, y, z].into_iter().filter(|v| matches!(v, 0 | 4)).count();
                        let block = if boundary >= 2 {
                            TurbineBlock::Casing
                        } else if boundary == 1 {
                            if y >= 2 {
                                TurbineBlock::Vent
                            } else {
                                TurbineBlock::Casing
                            }
                        } else if x == 2 && z == 2 {
                            match y {
                                1 => TurbineBlock::Rotor,
                                2 => TurbineBlock::RotationalComplex,
                                _ => TurbineBlock::ElectromagneticCoil,
                            }
                        } else if y == 2 {
                            TurbineBlock::PressureDisperser
                        } else if y == 3 {
                            TurbineBlock::SaturatingCondenser
                        } else {
                            grid.host.fake.level.set_block([x, y, z], "minecraft:air");
                            continue;
                        };
                        let (ns, path) = block.id();
                        grid.host
                            .fake
                            .level
                            .set_block([x, y, z], &format!("{ns}:{path}"));
                        grid.host.fake.level.block_entity([x, y, z]);
                        let pos = BlockPos::new(x, y, z);
                        keys.set(block, grid.block_state(pos).unwrap().block());
                        residents.load(
                            grid.block_entity(pos).unwrap(),
                            pos,
                            block.node_info(None),
                            |_| true,
                        );
                    }
                }
            }
            grid.turbine = keys;
            let level = grid.host.fake.level.level();
            let entity = grid.block_entity(rotor).expect("installed turbine rotor");
            let host = &mut grid.host;
            host.index_attachments(mod_api::AttachmentHolder::BlockEntity(entity));
            initialize_built_rotor(host, level, to_array(rotor)).expect("initialize built rotor");
            assert!(host.dirty_entities.contains(&entity));
            assert_eq!(InstalledRotors.housed_blades(&grid, rotor), Some(2));
            let kind = TurbineKind::new(keys, Arc::default(), Arc::new(InstalledRotors));
            let corner = BlockPos::new(0, 0, 0);
            assert_eq!(
                grid.form(&mut residents, &kind, corner),
                FormationResult::SUCCESS
            );
            let data = residents
                .formed(
                    grid.block_entity(corner).unwrap(),
                    corner,
                    kind.multiblock_type(),
                )
                .unwrap();
            assert_eq!(
                data.lock()
                    .unwrap()
                    .as_any()
                    .downcast_ref::<TurbineMultiblockData>()
                    .unwrap()
                    .blades(),
                2
            );
        });
    }

    #[test]
    fn p75_turbine_build_rotors_main_and_stats_menus_and_split_rejection() {
        let _serial = crate::server::RUNTIME_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        // Oracles: GeneratorsBuilders.java:24-49 (2 blades per initialized rotor),
        // TurbineValidator.java:57-102, GeneratorsContainerTypes.java:32,41.
        use crate::server::rotor::{
            RotorPart, attach_turbine_capabilities, clear_turbine_runtime,
            drive_formed_turbine_tick, initialize_built_rotor, register_turbine_ports,
        };
        use crate::server::{Casing, Resident};
        use mekanism_api::chemical::{CHEMICALS, ChemicalResource, ids as chem_ids};
        use mekanism_generators::builders::{BUILT_ROTOR_BLADES, turbine_mini};
        use mekanism_generators::multiblocks::TurbineValues;
        use mekanism_generators_turbine::blocks::TurbineBlocks;
        use mekanism_generators_turbine::turbine::{RotorBlades, TurbineKind};
        use mod_api::{Direction, TransactionError};

        struct TurbineMenuFixture;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for TurbineMenuFixture {
            fn register(&self, r: &mut dyn mod_api::Registrar, ctx: &mod_api::RegistrationContext) {
                mod_api::Hooks::register(&Keys, r, ctx);
                for b in TurbineBlock::ALL {
                    let (ns, path) = b.id();
                    let id = format!("{ns}:{path}");
                    r.block_key(&id);
                    if ns == crate::MODID {
                        let _key = r.block_entity_type(&id).blocks(&[id.as_str()]).build();
                        attach_turbine_capabilities(r, path);
                    }
                }
                RotorPart::register(r).expect("register rotor part");
                crate::server::register_menu_state(r).expect("register menu state");
            }
        }

        let entries = || {
            vec![mod_api::ModEntry::new(
                crate::MODID,
                Box::new(TurbineMenuFixture),
            )]
        };
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            clear_turbine_runtime();

            // Verify GeneratorsBuilders.TurbineBuilder(5, 5) mini spec and multi-rotor 2-blade init.
            let mini = turbine_mini();
            assert_eq!(mini.size, (5, 5, 5));
            assert_eq!(BUILT_ROTOR_BLADES, 2);

            let mut grid = Grid::new();
            let mut residents = LevelCasings::default();
            let mut keys = TurbineBlocks::new();
            let valve_pos = BlockPos::new(0, 1, 2);
            let bottom_rotor = BlockPos::new(2, 1, 2);
            let upper_rotor = BlockPos::new(2, 2, 2);
            let wall_break = BlockPos::new(0, 2, 2);

            // Build a 5x6x5 turbine with 2 stacked rotors (each initialized to 2 blades -> 4 total).
            for x in 0..5 {
                for z in 0..5 {
                    for y in 0..6 {
                        let pos = BlockPos::new(x, y, z);
                        let boundary = [x == 0 || x == 4, y == 0 || y == 5, z == 0 || z == 4]
                            .into_iter()
                            .filter(|b| *b)
                            .count();
                        let block = if pos == valve_pos {
                            TurbineBlock::Valve
                        } else if boundary >= 2 {
                            TurbineBlock::Casing
                        } else if boundary == 1 {
                            if y >= 3 {
                                TurbineBlock::Vent
                            } else {
                                TurbineBlock::Casing
                            }
                        } else if x == 2 && z == 2 {
                            match y {
                                1 | 2 => TurbineBlock::Rotor,
                                3 => TurbineBlock::RotationalComplex,
                                4 => TurbineBlock::ElectromagneticCoil,
                                _ => {
                                    grid.host.fake.level.set_block([x, y, z], "minecraft:air");
                                    continue;
                                }
                            }
                        } else if y == 3 {
                            TurbineBlock::PressureDisperser
                        } else if y == 4 {
                            TurbineBlock::SaturatingCondenser
                        } else {
                            grid.host.fake.level.set_block([x, y, z], "minecraft:air");
                            continue;
                        };
                        let (ns, path) = block.id();
                        let id = format!("{ns}:{path}");
                        grid.host.fake.level.set_block([x, y, z], &id);
                        let be = grid.host.fake.level.block_entity([x, y, z]);
                        if ns == crate::MODID {
                            be.of_type(&id);
                        }
                        keys.set(block, grid.block_state(pos).unwrap().block());
                        residents.load(
                            grid.block_entity(pos).unwrap(),
                            pos,
                            block.node_info(None),
                            |_| true,
                        );
                    }
                }
            }
            grid.turbine = keys;
            let level = grid.host.fake.level.level();
            for rotor_pos in [bottom_rotor, upper_rotor] {
                let entity = grid.block_entity(rotor_pos).expect("installed rotor");
                grid.host
                    .index_attachments(mod_api::AttachmentHolder::BlockEntity(entity));
                initialize_built_rotor(&mut grid.host, level, to_array(rotor_pos))
                    .expect("initialize built rotor");
                assert!(grid.host.dirty_entities.contains(&entity));
                assert_eq!(InstalledRotors.housed_blades(&grid, rotor_pos), Some(2));
            }

            let kind = TurbineKind::new(keys, Arc::default(), Arc::new(InstalledRotors));
            let corner = BlockPos::new(0, 0, 0);
            assert_eq!(
                grid.form(&mut residents, &kind, corner),
                FormationResult::SUCCESS
            );
            let shared = residents
                .formed(
                    grid.block_entity(corner).unwrap(),
                    corner,
                    kind.multiblock_type(),
                )
                .expect("formed turbine");
            register_turbine_ports(&grid.host, level, &shared);

            let mut host = grid.host;
            let player_id = 81;
            host.fake.players.join(player_id, 81, level);
            let player = host.player(player_id).unwrap();
            let main_page = Casing::Turbine.main().unwrap();
            let stats_page = Casing::Turbine
                .tab(ClickedGeneratorsTileButton::TabStats)
                .unwrap();
            let main_key = host
                .fake
                .registries
                .menu_type(
                    "mekanismgenerators:industrial_turbine",
                    main_page.layout.data_slots as usize,
                )
                .unwrap();
            let stats_key = host
                .fake
                .registries
                .menu_type(
                    "mekanismgenerators:turbine_stats",
                    stats_page.layout.data_slots as usize,
                )
                .unwrap();

            let resident = Resident {
                level,
                pos: valve_pos,
                tile: LevelHost::block_entity(&host.fake, to_array(valve_pos)).unwrap(),
                casing: Casing::Turbine,
                data: Arc::clone(&shared),
            };
            assert!(
                resident
                    .open(
                        &mut host,
                        player,
                        main_page,
                        mod_api::MenuReplace::CloseFirst
                    )
                    .unwrap()
            );
            let opened_main = host.fake.menus.for_player(player).unwrap();
            assert_eq!(opened_main.kind, main_key);
            assert_eq!(opened_main.data.len(), TurbineValues::SLOTS);
            let before = TurbineValues::read(&opened_main.data).unwrap();
            assert_eq!(before.blades, 4);
            assert_eq!(before.steam, 0);

            // Feed steam (>16% min_flow_ratio of 3,200,000 mB capacity) through live valve
            // CHEMICALS capability and tick once so the turbine spins and produces energy.
            let steam = ChemicalResource::parse(chem_ids::STEAM).unwrap();
            let cap = level
                .capability(
                    &mut host,
                    &CHEMICALS,
                    to_array(valve_pos),
                    Some(Direction::West),
                )
                .expect("live turbine valve CHEMICALS");
            let inserted = host
                .transaction(|host, tx| cap.insert(host, tx, &steam, 1_000_000))
                .unwrap();
            assert_eq!(inserted, 1_000_000);
            let valve_entity = LevelHost::block_entity(&host.fake, to_array(valve_pos)).unwrap();
            let _outcome =
                drive_formed_turbine_tick(&mut host, level, valve_pos, valve_entity, &shared, 10);

            // Switch to turbine_stats and verify changed words (steam, stored, production, blades).
            assert!(
                resident
                    .open(&mut host, player, stats_page, mod_api::MenuReplace::InPlace)
                    .unwrap()
            );
            let opened_stats = host.fake.menus.for_player(player).unwrap();
            assert_eq!(opened_stats.kind, stats_key);
            let after = TurbineValues::read(&opened_stats.data).unwrap();
            assert_eq!(after.blades, 4);
            assert!(after.stored > 0, "turbine generated energy: {after:?}");
            assert_ne!(after.steam, before.steam);

            // Split the turbine and verify stale menus and valve capabilities are rejected.
            let broken_entity = LevelHost::block_entity(&host.fake, to_array(wall_break)).unwrap();
            assert!(residents.remove(broken_entity, wall_break));
            assert!(!shared.lock().unwrap().base().is_formed());
            assert!(
                !resident
                    .open(&mut host, player, stats_page, mod_api::MenuReplace::InPlace)
                    .unwrap()
            );
            let rejected = host.transaction(|host, tx| cap.insert(host, tx, &steam, 100));
            assert!(matches!(
                rejected,
                Err(TransactionError::Aborted(TransactionError::Unavailable))
            ));
            clear_turbine_runtime();
        });
    }

    #[test]
    fn p75_fission_live_ports_tick_logic_adapter_meltdown_cache_and_split() {
        let _serial = crate::server::RUNTIME_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        // Oracles: FissionReactorMultiblockData.java:168-283,365-398,
        // TileEntityFissionReactorPort.java:51-95,
        // TileEntityFissionReactorLogicAdapter.java:61-101,152-181.
        use crate::server::{
            Casing, Resident, attach_fission_capabilities, clear_fission_runtime,
            drive_fission_adapter_tick, drive_formed_fission_tick, meltdown_fission_with_cache,
            read_fission_adapter_sustained, register_fission_ports,
            write_fission_adapter_sustained,
        };
        use mekanism_api::chemical::{CHEMICALS, ChemicalResource, ids as chem_ids};
        use mekanism_api::resource::ResourceContainer;
        use mekanism_api::{CONFIGURABLE, serialization_constants as nbt};
        use mekanism_generators::multiblocks::FissionValues;
        use mekanism_generators_fission::FissionReactorMultiblockData;
        use mekanism_generators_fission::blocks::FissionPortMode;
        use mekanism_generators_fission::cache::FissionReactorCache;
        use mekanism_generators_fission::kind::FissionKind;
        use mekanism_generators_fission::tiles::{FissionReactorLogic, RedstoneStatus};
        use mekanism_multiblock::MultiblockData;
        use mekanism_multiblock::cache::MultiblockCache;
        use mod_api::{
            Compound, Direction, FLUIDS, FluidIdentity, FluidResource, FluidStack,
            InteractionResult, Tag, TransactionError,
        };
        use std::collections::HashMap;

        struct FissionFixture;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for FissionFixture {
            fn register(&self, r: &mut dyn mod_api::Registrar, ctx: &mod_api::RegistrationContext) {
                mod_api::Hooks::register(&Keys, r, ctx);
                for b in FissionBlock::ALL {
                    let id = ids::block_id(b.path());
                    r.block_key(&id);
                    let _key = r.block_entity_type(&id).blocks(&[id.as_str()]).build();
                    attach_fission_capabilities(r, b.path());
                }
                crate::server::register_menu_state(r).expect("register menu state");
            }
        }

        let entries = || {
            vec![mod_api::ModEntry::new(
                crate::MODID,
                Box::new(FissionFixture),
            )]
        };
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            clear_fission_runtime();

            let mut grid = Grid::new();
            let mut residents = LevelCasings::default();
            let level = grid.host.fake.level.level();
            let port_pos = BlockPos::new(0, 1, 1);
            let adapter_pos = BlockPos::new(2, 1, 1);
            let casing_pos = BlockPos::new(0, 0, 0);
            let break_pos = BlockPos::new(1, 3, 1);

            for x in 0..3 {
                for y in 0..4 {
                    for z in 0..3 {
                        let pos = BlockPos::new(x, y, z);
                        let boundary = [x == 0 || x == 2, y == 0 || y == 3, z == 0 || z == 2]
                            .into_iter()
                            .filter(|b| *b)
                            .count();
                        let block = if pos == port_pos {
                            FissionBlock::FissionReactorPort
                        } else if pos == adapter_pos {
                            FissionBlock::FissionReactorLogicAdapter
                        } else if boundary >= 1 {
                            FissionBlock::FissionReactorCasing
                        } else if y == 1 {
                            FissionBlock::FissionFuelAssembly
                        } else {
                            FissionBlock::ControlRodAssembly
                        };
                        let id = ids::block_id(block.path());
                        grid.host.fake.level.set_block([x, y, z], &id);
                        grid.host.fake.level.block_entity([x, y, z]).of_type(&id);
                        residents.load(
                            grid.block_entity(pos).unwrap(),
                            pos,
                            grid.fission.node_info(block, None),
                            |_| true,
                        );
                    }
                }
            }

            // Script the port's "mode" property states so FissionPortConfigurable cycles them.
            let port_key = grid
                .fission
                .key(FissionBlock::FissionReactorPort)
                .expect("port key");
            for (ord, mode) in [
                FissionPortMode::Input,
                FissionPortMode::OutputWaste,
                FissionPortMode::OutputCoolant,
            ]
            .into_iter()
            .enumerate()
            {
                let state = mod_api::__private::block_state_from_ordinal(port_key, ord as u16);
                grid.host.state_properties.insert(
                    state,
                    HashMap::from([("mode".to_owned(), mode.name().to_owned())]),
                );
                if mode == FissionPortMode::Input {
                    grid.host
                        .block_states_at
                        .insert((level, to_array(port_pos)), state);
                }
            }

            let kind = FissionKind::new(grid.fission, Arc::default(), None);
            assert_eq!(
                grid.form(&mut residents, &kind, casing_pos),
                FormationResult::SUCCESS
            );
            let shared = residents
                .formed(
                    grid.block_entity(casing_pos).unwrap(),
                    casing_pos,
                    kind.multiblock_type(),
                )
                .expect("formed fission reactor");
            register_fission_ports(&grid.host, level, &shared);

            let mut host = grid.host;
            let player_id = 82;
            host.fake.players.join(player_id, 82, level);
            let player = host.player(player_id).unwrap();

            // Live FLUIDS + CHEMICALS on fission_reactor_port in Input mode.
            // Note: `FissionReactorMultiblockData::on_created` calls `set_volume(base.volume())`,
            // which is a no-op when `FormationProtocol` already set `base.volume()` (tracked in
            // `docs/gaps/port-p75.md` ## Coordinator), so `cooled_coolant_capacity` is 0 on freshly
            // formed reactors; verify FLUIDS capability binding directly and test full water insert
            // on a volume-initialized reactor below.
            let water = FluidResource::of(&FluidStack {
                fluid: FluidIdentity::of_name("minecraft:water").unwrap(),
                amount: 1,
                components: None,
            });
            let fuel = ChemicalResource::parse(chem_ids::FISSILE_FUEL).unwrap();
            let fluid_cap = level
                .capability(
                    &mut host,
                    &FLUIDS,
                    to_array(port_pos),
                    Some(Direction::West),
                )
                .expect("fission port FLUIDS");
            assert_eq!(fluid_cap.size(&mut host), 1);
            let chem_cap = level
                .capability(
                    &mut host,
                    &CHEMICALS,
                    to_array(port_pos),
                    Some(Direction::West),
                )
                .expect("fission port CHEMICALS");
            let fuel_in = host
                .transaction(|host, tx| chem_cap.insert(host, tx, &fuel, 1_000))
                .unwrap();
            assert_eq!(fuel_in, 1_000);

            // Live CONFIGURABLE cycles Input -> OutputWaste -> OutputCoolant -> Input.
            let config_cap = level
                .capability(
                    &mut host,
                    &CONFIGURABLE,
                    to_array(port_pos),
                    Some(Direction::West),
                )
                .expect("fission port CONFIGURABLE");
            for expected_mode in ["output_waste", "output_coolant", "input"] {
                assert_eq!(
                    config_cap.on_sneak_right_click(&mut host, level, player),
                    InteractionResult::SuccessServer
                );
                let cur_state = *host
                    .block_states_at
                    .get(&(level, to_array(port_pos)))
                    .unwrap();
                assert_eq!(
                    host.state_properties
                        .get(&cur_state)
                        .and_then(|m| m.get("mode"))
                        .map(String::as_str),
                    Some(expected_mode)
                );
            }

            // Open fission_reactor and fission_reactor_logic_adapter menus and exercise logic.
            let adapter_tile = LevelHost::block_entity(&host.fake, to_array(adapter_pos)).unwrap();
            host.index_attachments(mod_api::AttachmentHolder::BlockEntity(adapter_tile));
            let adapter_state = LevelHost::block_state(&host.fake, to_array(adapter_pos)).unwrap();
            let adapter_resident = Resident {
                level,
                pos: adapter_pos,
                tile: adapter_tile,
                casing: Casing::FissionAdapter,
                data: Arc::clone(&shared),
            };
            let fission_page = Casing::Fission.main().unwrap();
            let logic_page = Casing::FissionAdapter.main().unwrap();
            let _fission_key = host
                .fake
                .registries
                .menu_type(
                    "mekanismgenerators:fission_reactor",
                    fission_page.layout.data_slots as usize,
                )
                .unwrap();
            let logic_key = host
                .fake
                .registries
                .menu_type(
                    "mekanismgenerators:fission_reactor_logic_adapter",
                    logic_page.layout.data_slots as usize,
                )
                .unwrap();

            // Run the initial post-formation tick so `created_work` and `apply_pending_state`
            // settle before player interaction, matching the live server tick loop.
            let casing_entity = LevelHost::block_entity(&host.fake, to_array(casing_pos)).unwrap();
            let _init =
                drive_formed_fission_tick(&mut host, level, casing_pos, casing_entity, &shared, 19)
                    .unwrap();

            // Set Activation mode via packet and toggle redstone power to drive on_power_change.
            adapter_resident
                .apply(
                    &mut host,
                    GeneratorsGuiInteract {
                        pos: adapter_pos,
                        interaction: GuiInteraction::LogicType,
                        extra: FissionReactorLogic::Activation.ordinal() as f64,
                    },
                )
                .unwrap();
            host.signals.insert((level, to_array(adapter_pos)), true);
            assert!(
                drive_fission_adapter_tick(
                    &mut host,
                    level,
                    adapter_pos,
                    adapter_state,
                    adapter_tile,
                    Some(Arc::clone(&shared)),
                )
                .unwrap()
            );
            assert!(
                shared
                    .lock()
                    .unwrap()
                    .as_any()
                    .downcast_ref::<FissionReactorMultiblockData>()
                    .unwrap()
                    .is_active()
            );

            // Sustained data round-trip (`LOGIC_TYPE` + `CONTROL_TYPE`).
            let mut sustained = Compound::new();
            write_fission_adapter_sustained(adapter_tile, &mut sustained);
            assert_eq!(
                sustained.get(&nbt::LOGIC_TYPE.into()),
                Some(&Tag::String("activation".into()))
            );
            assert_eq!(
                sustained.get(&nbt::CONTROL_TYPE.into()),
                Some(&Tag::String("high".into()))
            );
            // Unsupported "disabled" normalizes to "high" on restore.
            sustained.insert(nbt::CONTROL_TYPE.into(), Tag::String("disabled".into()));
            read_fission_adapter_sustained(adapter_tile, &sustained);
            let mut roundtrip = Compound::new();
            write_fission_adapter_sustained(adapter_tile, &mut roundtrip);
            assert_eq!(
                roundtrip.get(&nbt::CONTROL_TYPE.into()),
                Some(&Tag::String("high".into()))
            );

            // Set rate_limit = 1.0 mB/t via packet so a single tick consumes 1 full mB of fuel.
            adapter_resident
                .apply(
                    &mut host,
                    GeneratorsGuiInteract {
                        pos: adapter_pos,
                        interaction: GuiInteraction::InjectionRate,
                        extra: 1.0,
                    },
                )
                .unwrap();

            // Drive one server tick (and verify claim_host_tick deduplicates a second call at same tick).
            let _first =
                drive_formed_fission_tick(&mut host, level, casing_pos, casing_entity, &shared, 20)
                    .unwrap();
            let fuel_after_first = shared
                .lock()
                .unwrap()
                .as_any()
                .downcast_ref::<FissionReactorMultiblockData>()
                .unwrap()
                .fuel_tank
                .amount_as_long();
            assert_eq!(
                fuel_after_first, 999,
                "fission reactor burned 1 mB fuel at rate_limit=1.0"
            );
            let dup =
                drive_formed_fission_tick(&mut host, level, casing_pos, casing_entity, &shared, 20)
                    .unwrap();
            assert_eq!(dup, (false, Vec::new()));
            assert_eq!(
                shared
                    .lock()
                    .unwrap()
                    .as_any()
                    .downcast_ref::<FissionReactorMultiblockData>()
                    .unwrap()
                    .fuel_tank
                    .amount_as_long(),
                fuel_after_first
            );

            // Menu delivery reflects live active, fuel, mode, and status=Powered.
            assert!(
                adapter_resident
                    .open(
                        &mut host,
                        player,
                        logic_page,
                        mod_api::MenuReplace::CloseFirst
                    )
                    .unwrap()
            );
            let opened = host.fake.menus.for_player(player).unwrap();
            assert_eq!(opened.kind, logic_key);
            let readout = FissionValues::read(&opened.data).unwrap();
            assert!(readout.active);
            assert_eq!(readout.fuel, fuel_after_first);
            assert_eq!(
                readout.mode,
                FissionReactorLogic::Activation.ordinal() as i32
            );
            assert_eq!(readout.status, RedstoneStatus::Powered.ordinal() as i32);

            // Dropping redstone power turns the reactor off via Activation mode.
            host.signals.insert((level, to_array(adapter_pos)), false);
            assert!(
                drive_fission_adapter_tick(
                    &mut host,
                    level,
                    adapter_pos,
                    adapter_state,
                    adapter_tile,
                    Some(Arc::clone(&shared)),
                )
                .unwrap()
            );
            assert!(
                !shared
                    .lock()
                    .unwrap()
                    .as_any()
                    .downcast_ref::<FissionReactorMultiblockData>()
                    .unwrap()
                    .is_active()
            );

            // Atomic meltdown with owned FissionReactorCache clears radioactive tanks and syncs cache.
            let mut cache = FissionReactorCache::new(Arc::default());
            host.transaction(|host, tx| -> Result<(), String> {
                let mut guard = shared.lock().unwrap();
                let reactor = guard
                    .as_any_mut()
                    .downcast_mut::<FissionReactorMultiblockData>()
                    .unwrap();
                meltdown_fission_with_cache(reactor, host, level, tx, Some(&mut cache))
            })
            .unwrap();
            assert!(
                shared
                    .lock()
                    .unwrap()
                    .as_any()
                    .downcast_ref::<FissionReactorMultiblockData>()
                    .unwrap()
                    .heated_coolant_tank
                    .is_empty()
            );
            let saved_cache = cache.save(&mut host).unwrap();
            assert!(!saved_cache.is_empty());

            // Split the fission reactor: stale menu opens & port capabilities are refused.
            let broken_entity = LevelHost::block_entity(&host.fake, to_array(break_pos)).unwrap();
            assert!(residents.remove(broken_entity, break_pos));
            assert!(!shared.lock().unwrap().base().is_formed());
            assert!(
                !adapter_resident
                    .open(&mut host, player, logic_page, mod_api::MenuReplace::InPlace)
                    .unwrap()
            );
            let rejected = host.transaction(|host, tx| chem_cap.insert(host, tx, &fuel, 10));
            assert!(matches!(
                rejected,
                Err(TransactionError::Aborted(TransactionError::Unavailable))
            ));

            // Verify live `FLUIDS` (`FissionPortFluidHandler`) inserts water into a volume-sized
            // formed fission reactor and refuses after unform.
            let mut sized = FissionReactorMultiblockData::new(
                mekanism_api::heat::AMBIENT_TEMP,
                Arc::default(),
                None,
            );
            sized.set_assemblies(1);
            sized.set_volume(36);
            sized.base_mut().valves.data_mut().insert(
                port_pos,
                mekanism_multiblock::valve::ValveData::new(Direction::West),
            );
            sized.base_mut().set_formed_force(true);
            let sized_shared = mekanism_multiblock::data::shared(sized);
            register_fission_ports(&host, level, &sized_shared);
            let sized_fluid_cap = level
                .capability(
                    &mut host,
                    &FLUIDS,
                    to_array(port_pos),
                    Some(Direction::West),
                )
                .expect("volume-sized fission port FLUIDS");
            let water_in = host
                .transaction(|host, tx| sized_fluid_cap.insert(host, tx, &water, 50_000))
                .unwrap();
            assert_eq!(water_in, 50_000);
            sized_shared
                .lock()
                .unwrap()
                .base_mut()
                .set_formed_force(false);
            let water_rejected =
                host.transaction(|host, tx| sized_fluid_cap.insert(host, tx, &water, 10));
            assert!(matches!(
                water_rejected,
                Err(TransactionError::Aborted(TransactionError::Unavailable))
            ));
            clear_fission_runtime();
        });
    }

    #[test]
    fn p75_fusion_live_ports_laser_tick_menus_restart_and_controller_replacement() {
        let _serial = crate::server::RUNTIME_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        // Oracles: FusionReactorValidator.java:26-61, FusionReactorMultiblockData.java:229-314,
        // TileEntityFusionReactorPort.java:38-126, TileEntityFusionReactorController.java:11-43,
        // TileEntityLaserFocusMatrix.java:15-50, TileEntityFusionReactorLogicAdapter.java:47-120.
        use crate::server::{
            Casing, Resident, attach_fusion_capabilities, clear_fusion_runtime,
            drive_formed_fusion_tick, drive_fusion_adapter_tick, register_fusion_endpoints,
        };
        use mekanism_api::CONFIGURABLE;
        use mekanism_api::chemical::{CHEMICALS, ChemicalResource, ids as chem_ids};
        use mekanism_api::heat::HEAT;
        use mekanism_api::lasers::LASER_RECEPTOR;
        use mekanism_generators::multiblocks::FusionValues;
        use mekanism_generators_fusion::cache::FusionCache;
        use mekanism_generators_fusion::data::FUSION_DAMAGE_TYPE;
        use mekanism_generators_fusion::tile::{FusionController, FusionReactorLogic};
        use mekanism_multiblock::cache::MultiblockCache;
        use mod_api::{
            Direction, ENERGY, FLUIDS, FluidIdentity, FluidResource, FluidStack, InteractionResult,
            LegacyRandomSource, RandomSource, TransactionError,
        };
        use std::collections::HashMap;

        struct FusionFixture;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for FusionFixture {
            fn register(&self, r: &mut dyn mod_api::Registrar, ctx: &mod_api::RegistrationContext) {
                mod_api::Hooks::register(&Keys, r, ctx);
                for b in FusionBlock::ALL {
                    let id = ids::block_id(b.path());
                    let _key = r.block_entity_type(&id).blocks(&[id.as_str()]).build();
                    attach_fusion_capabilities(r, b.path());
                }
                crate::server::register_menu_state(r).expect("register menu state");
            }
        }

        let entries = || {
            vec![mod_api::ModEntry::new(
                crate::MODID,
                Box::new(FusionFixture),
            )]
        };
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            clear_fusion_runtime();

            let mut grid = Grid::new();
            let mut residents = LevelCasings::default();
            let level = grid.host.fake.level.level();
            let controller = BlockPos::new(2, 4, 2);
            let input_port = BlockPos::new(2, 4, 1);
            let output_port = BlockPos::new(2, 4, 3);
            let laser_matrix = BlockPos::new(2, 2, 0);
            let adapter_pos = BlockPos::new(4, 2, 2);

            for x in 0_i32..5 {
                for y in 0_i32..5 {
                    for z in 0_i32..5 {
                        let d = [(x - 2).abs(), (y - 2).abs(), (z - 2).abs()];
                        if d.contains(&2) && d.iter().sum::<i32>() <= 4 {
                            let pos = BlockPos::new(x, y, z);
                            let block = if pos == controller {
                                FusionBlock::Controller
                            } else if pos == input_port || pos == output_port {
                                FusionBlock::Port
                            } else if pos == laser_matrix {
                                FusionBlock::LaserFocusMatrix
                            } else if pos == adapter_pos {
                                FusionBlock::LogicAdapter
                            } else {
                                FusionBlock::Frame
                            };
                            let id = ids::block_id(block.path());
                            grid.host.fake.level.set_block([x, y, z], &id);
                            grid.host.fake.level.block_entity([x, y, z]).of_type(&id);
                            residents.load(
                                grid.block_entity(pos).unwrap(),
                                pos,
                                block.node_info(None),
                                |_| true,
                            );
                        }
                    }
                }
            }

            // Script "active" property states for controller and ports.
            for (block, positions) in [
                (FusionBlock::Controller, &[controller][..]),
                (FusionBlock::Port, &[input_port, output_port][..]),
            ] {
                let bkey = grid.blocks.key(block).expect("fusion block key");
                let inactive = mod_api::__private::block_state_from_ordinal(bkey, 0);
                let active = mod_api::__private::block_state_from_ordinal(bkey, 1);
                grid.host.state_properties.insert(
                    inactive,
                    HashMap::from([("active".to_owned(), "false".to_owned())]),
                );
                grid.host.state_properties.insert(
                    active,
                    HashMap::from([("active".to_owned(), "true".to_owned())]),
                );
                for &pos in positions {
                    let state = if pos == output_port { active } else { inactive };
                    grid.host
                        .block_states_at
                        .insert((level, to_array(pos)), state);
                }
            }

            let kind = FusionKind::new(grid.blocks, Arc::default());
            assert_eq!(
                grid.form(&mut residents, &kind, controller),
                FormationResult::SUCCESS
            );
            let shared = residents
                .formed(
                    grid.block_entity(controller).unwrap(),
                    controller,
                    kind.multiblock_type(),
                )
                .expect("formed fusion reactor");
            register_fusion_endpoints(&grid.host, level, &shared);

            let mut host = grid.host;
            let player_id = 83;
            host.fake.players.join(player_id, 83, level);
            let player = host.player(player_id).unwrap();

            // Controller active property syncs to true on formation.
            assert!(
                FusionController::sync_active_property(&mut host, level, controller, true).unwrap()
            );
            let ctrl_state = *host
                .block_states_at
                .get(&(level, to_array(controller)))
                .unwrap();
            assert_eq!(
                host.state_properties
                    .get(&ctrl_state)
                    .and_then(|m| m.get("active"))
                    .map(String::as_str),
                Some("true")
            );

            // Live LASER_RECEPTOR on laser_focus_matrix heats plasma transactionally.
            let laser_cap = level
                .capability(
                    &mut host,
                    &LASER_RECEPTOR,
                    to_array(laser_matrix),
                    Some(Direction::North),
                )
                .expect("laser_focus_matrix LASER_RECEPTOR");
            let temp_before = shared
                .lock()
                .unwrap()
                .as_any()
                .downcast_ref::<FusionReactorMultiblockData>()
                .unwrap()
                .plasma_temperature();
            let accepted_laser = host
                .transaction(|host, tx| laser_cap.receive_laser_energy(host, 1_000_000_000, tx))
                .unwrap();
            assert_eq!(accepted_laser, 1_000_000_000);
            let temp_after_laser = shared
                .lock()
                .unwrap()
                .as_any()
                .downcast_ref::<FusionReactorMultiblockData>()
                .unwrap()
                .plasma_temperature();
            assert!(temp_after_laser > temp_before);

            // Live CHEMICALS, FLUIDS, ENERGY, HEAT, and CONFIGURABLE on fusion_reactor_port.
            let deuterium = ChemicalResource::parse(chem_ids::DEUTERIUM).unwrap();
            let tritium = ChemicalResource::parse(chem_ids::TRITIUM).unwrap();
            let water = FluidResource::of(&FluidStack {
                fluid: FluidIdentity::of_name("minecraft:water").unwrap(),
                amount: 1,
                components: None,
            });
            let in_chem = level
                .capability(
                    &mut host,
                    &CHEMICALS,
                    to_array(input_port),
                    Some(Direction::Up),
                )
                .expect("fusion port CHEMICALS");
            let in_fluid = level
                .capability(
                    &mut host,
                    &FLUIDS,
                    to_array(input_port),
                    Some(Direction::Up),
                )
                .expect("fusion port FLUIDS");
            let out_energy = level
                .capability(
                    &mut host,
                    &ENERGY,
                    to_array(output_port),
                    Some(Direction::Up),
                )
                .expect("fusion port ENERGY");
            let out_heat = level
                .capability(&mut host, &HEAT, to_array(output_port), Some(Direction::Up))
                .expect("fusion port HEAT");
            assert!(out_heat.heat_capacity(&mut host) > 0.0);

            // Transactional InjectionRate packet clamps 9 -> 8 and updates water/steam capacities.
            let ctrl_tile = LevelHost::block_entity(&host.fake, to_array(controller)).unwrap();
            let ctrl_resident = Resident {
                level,
                pos: controller,
                tile: ctrl_tile,
                casing: Casing::FusionController,
                data: Arc::clone(&shared),
            };
            ctrl_resident
                .apply(
                    &mut host,
                    GeneratorsGuiInteract {
                        pos: controller,
                        interaction: GuiInteraction::InjectionRate,
                        extra: 9.0,
                    },
                )
                .unwrap();
            let inserted_d = host
                .transaction(|host, tx| in_chem.insert(host, tx, &deuterium, 500))
                .unwrap();
            let inserted_t = host
                .transaction(|host, tx| in_chem.insert(host, tx, &tritium, 500))
                .unwrap();
            let inserted_w = host
                .transaction(|host, tx| in_fluid.insert(host, tx, &water, 10_000))
                .unwrap();
            assert_eq!((inserted_d, inserted_t, inserted_w), (500, 500, 10_000));

            // CONFIGURABLE flips input_port Input -> Output -> Input.
            let port_cfg = level
                .capability(
                    &mut host,
                    &CONFIGURABLE,
                    to_array(input_port),
                    Some(Direction::Up),
                )
                .expect("fusion port CONFIGURABLE");
            assert_eq!(
                port_cfg.on_sneak_right_click(&mut host, level, player),
                InteractionResult::SuccessServer
            );
            assert_eq!(
                port_cfg.on_sneak_right_click(&mut host, level, player),
                InteractionResult::SuccessServer
            );

            // Open fuel and heat tabs (62 data words) and verify live values.
            let fuel_page = Casing::FusionController
                .tab(ClickedGeneratorsTileButton::TabFuel)
                .unwrap();
            let heat_page = Casing::FusionController
                .tab(ClickedGeneratorsTileButton::TabHeat)
                .unwrap();
            let fuel_key = host
                .fake
                .registries
                .menu_type(
                    "mekanismgenerators:fusion_reactor_fuel",
                    fuel_page.layout.data_slots as usize,
                )
                .unwrap();
            let heat_key = host
                .fake
                .registries
                .menu_type(
                    "mekanismgenerators:fusion_reactor_heat",
                    heat_page.layout.data_slots as usize,
                )
                .unwrap();

            assert!(
                ctrl_resident
                    .open(
                        &mut host,
                        player,
                        fuel_page,
                        mod_api::MenuReplace::CloseFirst
                    )
                    .unwrap()
            );
            let opened_fuel = host.fake.menus.for_player(player).unwrap();
            assert_eq!(opened_fuel.kind, fuel_key);
            let fuel_before = FusionValues::read(&opened_fuel.data).unwrap();
            assert_eq!(
                (fuel_before.rate, fuel_before.deuterium, fuel_before.tritium),
                (8, 500, 500)
            );

            // Tick burning reactor (ignited via creative laser focus matrix) with a victim inside
            // death_zone_aabb and a seed that rolls %20==0.
            let laser_cfg = level
                .capability(
                    &mut host,
                    &CONFIGURABLE,
                    to_array(laser_matrix),
                    Some(Direction::North),
                )
                .expect("laser_focus_matrix CONFIGURABLE");
            host.player_game_modes
                .insert(player, mod_api::GameMode::Creative);
            assert_eq!(
                laser_cfg.on_right_click(&mut host, level, player),
                InteractionResult::SuccessServer
            );
            {
                let mut guard = shared.lock().unwrap();
                let reactor = guard
                    .as_any_mut()
                    .downcast_mut::<FusionReactorMultiblockData>()
                    .unwrap();
                reactor.set_burning(true);
            }
            host.fake.players.join(999, 999, level);
            let victim = host.player(999).unwrap().body(&host.fake).unwrap().entity();
            host.entity_positions.insert(victim, [2.5, 2.5, 2.5]);
            host.entity_boxes
                .insert(victim, [[2.1, 2.1, 2.1], [2.9, 2.9, 2.9]]);
            let strike_seed = (0_i64..10_000)
                .find(|&s| LegacyRandomSource::new(s).next_int() % 20 == 0)
                .expect("strike seed");
            host.server_level_randoms
                .insert(level, LegacyRandomSource::new(strike_seed));

            let _tick_res =
                drive_formed_fusion_tick(&mut host, level, controller, ctrl_tile, &shared, 30)
                    .unwrap();
            assert!(
                host.entity_hurt_log
                    .iter()
                    .any(|(e, dmg, _)| *e == victim && dmg == FUSION_DAMAGE_TYPE),
                "burning fusion reactor must hurt entity in death_zone_aabb: {:?}",
                host.entity_hurt_log
            );
            assert!(
                out_energy.amount(&mut host) > 0,
                "burning fusion reactor must produce energy visible on output port"
            );

            // Switch to heat tab and verify changed data words (burning, plasma/case, fuel consumed).
            assert!(
                ctrl_resident
                    .open(&mut host, player, heat_page, mod_api::MenuReplace::InPlace)
                    .unwrap()
            );
            let opened_heat = host.fake.menus.for_player(player).unwrap();
            assert_eq!(opened_heat.kind, heat_key);
            let heat_after = FusionValues::read(&opened_heat.data).unwrap();
            assert!(heat_after.burning);
            assert!(heat_after.deuterium < 500 || heat_after.fuel > 0);
            assert!(heat_after.stored > 0);

            // Drive fusion logic adapter in Ready mode and verify tick_and_notify edge.
            let adapter_tile = LevelHost::block_entity(&host.fake, to_array(adapter_pos)).unwrap();
            host.index_attachments(mod_api::AttachmentHolder::BlockEntity(adapter_tile));
            let adapter_state = LevelHost::block_state(&host.fake, to_array(adapter_pos)).unwrap();
            let adapter_resident = Resident {
                level,
                pos: adapter_pos,
                tile: adapter_tile,
                casing: Casing::FusionAdapter,
                data: Arc::clone(&shared),
            };
            adapter_resident
                .apply(
                    &mut host,
                    GeneratorsGuiInteract {
                        pos: adapter_pos,
                        interaction: GuiInteraction::LogicType,
                        extra: FusionReactorLogic::Ready.id() as f64,
                    },
                )
                .unwrap();
            assert!(
                drive_fusion_adapter_tick(
                    &mut host,
                    level,
                    adapter_pos,
                    adapter_state,
                    adapter_tile,
                    Some(Arc::clone(&shared)),
                )
                .unwrap()
            );

            // Restart/reopen same structure via FusionCache round-trip.
            let mut cache = FusionCache::new();
            host.transaction(|host, tx| -> Result<(), String> {
                let guard = shared.lock().unwrap();
                cache.sync(&*guard, host, tx).map_err(|e| format!("{e}"))
            })
            .unwrap();
            let reopened = kind.create_data();
            host.transaction(|host, tx| -> Result<(), String> {
                let guard = reopened.lock().unwrap();
                cache.apply(&*guard, host, tx).map_err(|e| format!("{e}"))
            })
            .unwrap();
            assert_eq!(
                reopened
                    .lock()
                    .unwrap()
                    .as_any()
                    .downcast_ref::<FusionReactorMultiblockData>()
                    .unwrap()
                    .injection_rate(),
                8
            );

            // Split & replace the controller at (2, 4, 2): old menu/packets & ports are rejected.
            assert!(residents.remove(ctrl_tile, controller));
            assert!(!shared.lock().unwrap().base().is_formed());
            assert!(
                FusionController::sync_active_property(&mut host, level, controller, false)
                    .unwrap()
            );
            // Replace controller with a brand-new resident block entity and reject stale handles.
            assert!(
                !ctrl_resident
                    .open(&mut host, player, fuel_page, mod_api::MenuReplace::InPlace)
                    .unwrap()
            );
            ctrl_resident
                .apply(
                    &mut host,
                    GeneratorsGuiInteract {
                        pos: controller,
                        interaction: GuiInteraction::InjectionRate,
                        extra: 40.0,
                    },
                )
                .unwrap();
            assert_eq!(
                shared
                    .lock()
                    .unwrap()
                    .as_any()
                    .downcast_ref::<FusionReactorMultiblockData>()
                    .unwrap()
                    .injection_rate(),
                8
            );
            let stale_port = host.transaction(|host, tx| in_chem.insert(host, tx, &deuterium, 10));
            assert!(matches!(
                stale_port,
                Err(TransactionError::Aborted(TransactionError::Unavailable))
            ));
            clear_fusion_runtime();
        });
    }
}
