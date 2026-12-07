// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use super::super::Tab;
use super::*;
use mekanism_api::datamaps::chemical::attribute::{CooledCoolant, HeatedCoolant};
use mekanism_api::registries;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::tier::BaseTier;
use mekanism_containers::chemical::VariableCapacityChemicalTank;
use mekanism_containers::heat::BasicHeatCapacitor;
use mekanism_inventory::slot::EnergyConversion;
use mekanism_multiblock::formation::FormationResult;
use mekanism_multiblock::manager::MultiblockKind;
use mekanism_multiblock::world::{NodeInfo, StructureWorld};
use mekanism_multiblocks::blocks::MultiblockBlocks;
use mekanism_multiblocks::boiler::BoilerKind;
use mekanism_multiblocks::matrix::{MatrixCells, MatrixKind};
use mekanism_registration::BlockEntityRegister;
use mekanism_test_host::TestHost;
use mod_api::prelude::*;
use mod_api::testing::FakeBattery;
use mod_api::{
    AttachmentDescriptor, AttachmentKey, BlockKey, BlockState, EnergyEndpoint, FluidIdentity,
    FluidStack, Identifier, ItemStack, MenuReplace, ModEntry, Registrar, RegistrationContext,
    move_energy,
};

const P46_BLOCKS: [(MultiblockBlock, &str); 10] = [
    (
        MultiblockBlock::InductionCasing,
        "mekanism:induction_casing",
    ),
    (MultiblockBlock::InductionPort, "mekanism:induction_port"),
    (
        MultiblockBlock::InductionCell(BaseTier::Basic),
        "mekanism:basic_induction_cell",
    ),
    (
        MultiblockBlock::InductionCell(BaseTier::Advanced),
        "mekanism:advanced_induction_cell",
    ),
    (
        MultiblockBlock::InductionProvider(BaseTier::Basic),
        "mekanism:basic_induction_provider",
    ),
    (
        MultiblockBlock::InductionProvider(BaseTier::Elite),
        "mekanism:elite_induction_provider",
    ),
    (MultiblockBlock::BoilerCasing, "mekanism:boiler_casing"),
    (MultiblockBlock::BoilerValve, "mekanism:boiler_valve"),
    (
        MultiblockBlock::PressureDisperser,
        "mekanism:pressure_disperser",
    ),
    (
        MultiblockBlock::SuperheatingElement,
        "mekanism:superheating_element",
    ),
];

const STEAM_SINK_ID: &str = "mekanism:p46_steam_sink";
const COOLANT_SINK_ID: &str = "mekanism:p46_coolant_sink";
const HEAT_SINK_ID: &str = "mekanism:p46_heat_sink";
const BATTERY_BLOCK_ID: &str = "mekanism:p46_battery_sink";

#[derive(Clone)]
struct DummyCasingPart(AttachmentKey<Option<CasingState>>);

impl BlockEntityPartState for DummyCasingPart {
    type Data = Option<CasingState>;
    fn state_key(&self) -> &AttachmentKey<Self::Data> {
        &self.0
    }
}

#[mod_api::sunrise_part]
impl mod_api::BlockPart for DummyCasingPart {}

#[mod_api::sunrise_part]
impl mod_api::BlockEntityPart for DummyCasingPart {}

struct ChemicalSinkHandler(Arc<VariableCapacityChemicalTank>);

impl ResourceHandler<ChemicalResource> for ChemicalSinkHandler {
    fn size(&self, _: &mut dyn ServerHost) -> usize {
        1
    }
    fn resource(&self, _: &mut dyn ServerHost, index: usize) -> Option<ChemicalResource> {
        (index == 0).then(|| self.0.resource()).flatten()
    }
    fn amount(&self, _: &mut dyn ServerHost, index: usize) -> u64 {
        if index == 0 {
            self.0.amount_as_long().max(0) as u64
        } else {
            0
        }
    }
    fn capacity(
        &self,
        host: &mut dyn ServerHost,
        index: usize,
        resource: Option<&ChemicalResource>,
    ) -> u64 {
        if index == 0 {
            self.0.capacity_as_long(host, resource).max(0) as u64
        } else {
            0
        }
    }
    fn is_valid(
        &self,
        host: &mut dyn ServerHost,
        index: usize,
        resource: &ChemicalResource,
    ) -> bool {
        index == 0
            && self
                .0
                .is_valid_for_insertion(host, resource, AutomationType::External)
    }
    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ChemicalResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if index != 0 || amount == 0 {
            return Ok(0);
        }
        self.0
            .insert(
                resource,
                amount.min(i32::MAX as u32) as i32,
                host,
                tx,
                AutomationType::External,
            )
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }
    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ChemicalResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if index != 0 || amount == 0 {
            return Ok(0);
        }
        self.0
            .extract(
                resource,
                amount.min(i32::MAX as u32) as i32,
                host,
                tx,
                AutomationType::External,
            )
            .map(|n| n as u32)
            .map_err(TransferError::into_transaction_error)
    }
}

struct HeatSinkHandler(BasicHeatCapacitor);

impl HeatHandler for HeatSinkHandler {
    fn temperature(&self, host: &mut dyn ServerHost) -> f64 {
        self.0.temperature(host)
    }
    fn inverse_conduction(&self, host: &mut dyn ServerHost) -> f64 {
        self.0.inverse_conduction(host)
    }
    fn heat_capacity(&self, host: &mut dyn ServerHost) -> f64 {
        self.0.heat_capacity(host)
    }
    fn handle_heat(
        &self,
        host: &mut dyn ServerHost,
        transfer: f64,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        self.0.handle_heat(host, transfer, tx)
    }
}

struct FixedEnergyConversion;

impl EnergyConversions for FixedEnergyConversion {
    fn find(&self, host: &dyn Host, stack: &ItemStack) -> Option<EnergyConversion> {
        // `datagen/.../recipe/energy_conversion/redstone.json` energy quantum: 1 item -> 10 000 J.
        // Uses `minecraft:coal` from `crate::test_items::TEST_ITEMS` so process-wide `resolve_items`
        // stays shared across parallel crate tests.
        let fuel = host.item_key(&Identifier::parse("minecraft:coal").unwrap())?;
        if stack.item() != fuel || stack.count() < 1 {
            return None;
        }
        Some(EnergyConversion {
            input: ItemStack::new(fuel, 1).unwrap(),
            energy: 10_000,
        })
    }
}

struct LiveMatrixCells;

impl MatrixCells for LiveMatrixCells {
    fn member(&self, world: &dyn StructureWorld, pos: BlockPos) -> Option<MatrixMember> {
        matrix_member_for(world.block_entity(pos)?)
    }
}

struct P46FixtureData {
    blocks: MultiblockBlocks,
    part: DummyCasingPart,
    steam_sink_key: BlockKey,
    coolant_sink_key: BlockKey,
    heat_sink_key: BlockKey,
    battery_key: BlockKey,
    steam_tank: Arc<VariableCapacityChemicalTank>,
    coolant_tank: Arc<VariableCapacityChemicalTank>,
    heat_sink: BasicHeatCapacitor,
}

struct P46Fixture(Arc<Mutex<Option<P46FixtureData>>>);

#[mod_api::__subscriptions]
impl mod_api::Hooks for P46Fixture {
    fn register(&self, registrar: &mut dyn Registrar, _cx: &RegistrationContext) {
        let key = registrar
            .register_attachment_type(AttachmentDescriptor::new(
                "mekanism:p46_casing_state",
                || None::<CasingState>,
            ))
            .expect("register p46 test casing attachment");
        let part = DummyCasingPart(key);
        let mut table = MultiblockBlocks::new();
        for (block, id) in P46_BLOCKS {
            let block_key = registrar.block_key(id);
            table.set(block, block_key);
            let block_type = mekanism_blocks::content::multiblock::block_type(id)
                .unwrap_or_else(|| panic!("{id} missing block_type"));
            let builder = BlockEntityRegister::for_block(registrar, block_type.entry())
                .server_ticker_only()
                .part_with_state(part.clone());
            attach_capabilities(block, part.clone(), builder)
                .build()
                .unwrap_or_else(|e| panic!("{id} build failed: {e:?}"));
        }
        let steam_sink_key = registrar.block_key(STEAM_SINK_ID);
        let steam_tank = Arc::new(VariableCapacityChemicalTank::create_full(
            || 400,
            |_, _| true,
            |_, _| true,
            |_, _| true,
            None,
            None,
            None,
            None,
        ));
        let steam_for_cap = Arc::clone(&steam_tank);
        registrar.block_capability(
            &CHEMICALS,
            &steam_sink_key,
            move |_level, _at, _state, _entity, offer| {
                let tank = Arc::clone(&steam_for_cap);
                offer.offer(move || Box::new(ChemicalSinkHandler(tank)));
            },
        );
        let coolant_sink_key = registrar.block_key(COOLANT_SINK_ID);
        let coolant_tank = Arc::new(VariableCapacityChemicalTank::create_full(
            || 50_000,
            |_, _| true,
            |_, _| true,
            |_, _| true,
            None,
            None,
            None,
            None,
        ));
        let coolant_for_cap = Arc::clone(&coolant_tank);
        registrar.block_capability(
            &CHEMICALS,
            &coolant_sink_key,
            move |_level, _at, _state, _entity, offer| {
                let tank = Arc::clone(&coolant_for_cap);
                offer.offer(move || Box::new(ChemicalSinkHandler(tank)));
            },
        );
        let heat_sink_key = registrar.block_key(HEAT_SINK_ID);
        let heat_sink = BasicHeatCapacitor::create(100.0, None, None).unwrap();
        let heat_for_cap = heat_sink.clone();
        registrar.block_capability(
            &HEAT,
            &heat_sink_key,
            move |_level, _at, _state, _entity, offer| {
                let sink = heat_for_cap.clone();
                offer.offer(move || Box::new(HeatSinkHandler(sink)));
            },
        );
        let battery_key = registrar.block_key(BATTERY_BLOCK_ID);
        *self.0.lock().unwrap() = Some(P46FixtureData {
            blocks: table,
            part,
            steam_sink_key,
            coolant_sink_key,
            heat_sink_key,
            battery_key,
            steam_tank,
            coolant_tank,
            heat_sink,
        });
    }
}

struct P46World {
    host: TestHost,
    level: LevelRef,
    data: P46FixtureData,
    air_key: BlockKey,
    port_states: (BlockState, BlockState),
    valve_states: [BlockState; 3],
    element_states: (BlockState, BlockState),
}

impl P46World {
    fn with_fixture(dimension: &'static str, run: impl FnOnce(Self)) {
        let slot = Arc::new(Mutex::new(None));
        let mods: mod_api::Mods = vec![ModEntry::new(
            crate::MODID,
            Box::new(P46Fixture(Arc::clone(&slot))),
        )]
        .into();
        mod_api::testing::with_mods(mods.clone(), || {
            mod_api::__private::part_tests::install_parts_fixture(&mods).unwrap();
            let mut ids: Vec<&str> = P46_BLOCKS.iter().map(|(_, id)| *id).collect();
            ids.extend([
                "minecraft:air",
                STEAM_SINK_ID,
                COOLANT_SINK_ID,
                HEAT_SINK_ID,
                BATTERY_BLOCK_ID,
            ]);
            mekanism_test_host::resolve_block_parts(&ids, &[]);
            let data = slot.lock().unwrap().take().expect("fixture registered");
            let mut host = TestHost::default();
            host.fake.level = mod_api::testing::FakeLevel::new(dimension);
            let level = host.fake.level.level();
            for (block, id) in P46_BLOCKS {
                host.block_entity_templates
                    .insert(data.blocks.key(block).unwrap(), id);
            }
            let air_key = host.block_key("minecraft:air").unwrap();

            // Register scripted block-state properties for InductionPort (`active`),
            // BoilerValve (`mode`), and SuperheatingElement (`active`).
            let port_key = data.blocks.key(MultiblockBlock::InductionPort).unwrap();
            let port_in = mod_api::__private::block_state_from_ordinal(port_key, 0);
            let port_out = mod_api::__private::block_state_from_ordinal(port_key, 1);
            host.state_properties.insert(
                port_in,
                HashMap::from([("active".to_owned(), "false".to_owned())]),
            );
            host.state_properties.insert(
                port_out,
                HashMap::from([("active".to_owned(), "true".to_owned())]),
            );

            let valve_key = data.blocks.key(MultiblockBlock::BoilerValve).unwrap();
            let v_in = mod_api::__private::block_state_from_ordinal(valve_key, 0);
            let v_steam = mod_api::__private::block_state_from_ordinal(valve_key, 1);
            let v_cool = mod_api::__private::block_state_from_ordinal(valve_key, 2);
            host.state_properties.insert(
                v_in,
                HashMap::from([("mode".to_owned(), "input".to_owned())]),
            );
            host.state_properties.insert(
                v_steam,
                HashMap::from([("mode".to_owned(), "output_steam".to_owned())]),
            );
            host.state_properties.insert(
                v_cool,
                HashMap::from([("mode".to_owned(), "output_coolant".to_owned())]),
            );

            let elem_key = data
                .blocks
                .key(MultiblockBlock::SuperheatingElement)
                .unwrap();
            let elem_off = mod_api::__private::block_state_from_ordinal(elem_key, 0);
            let elem_on = mod_api::__private::block_state_from_ordinal(elem_key, 1);
            host.state_properties.insert(
                elem_off,
                HashMap::from([("active".to_owned(), "false".to_owned())]),
            );
            host.state_properties.insert(
                elem_on,
                HashMap::from([("active".to_owned(), "true".to_owned())]),
            );

            let world = Self {
                host,
                level,
                data,
                air_key,
                port_states: (port_in, port_out),
                valve_states: [v_in, v_steam, v_cool],
                element_states: (elem_off, elem_on),
            };
            run(world);
            LEVELS.lock().unwrap().remove(&level);
            INDUCTION_PORTS
                .lock()
                .unwrap()
                .retain(|(l, _), _| *l != level);
            BOILER_VALVES
                .lock()
                .unwrap()
                .retain(|(l, _), _| *l != level);
            MATRIX_MEMBERS
                .lock()
                .unwrap()
                .retain(|_, entry| entry.level != level);
            MATRIX_OUTPUT_CACHES.with(|c| c.borrow_mut().retain(|_, e| e.level != level));
            BOILER_OUTPUT_CACHES.with(|c| c.borrow_mut().retain(|_, e| e.level != level));
        });
    }

    fn place_multiblock(
        &mut self,
        pos: BlockPos,
        block: MultiblockBlock,
        state: Option<BlockState>,
        initial_cell_energy: Option<i64>,
    ) -> BlockEntityRef {
        let key = self.data.blocks.key(block).unwrap();
        let state = state.unwrap_or_else(|| mod_api::__private::block_state_from_ordinal(key, 0));
        let id = P46_BLOCKS
            .iter()
            .find(|(b, _)| *b == block)
            .expect("p46 block id")
            .1;
        let arr = to_array(pos);
        self.host.block_states_at.insert((self.level, arr), state);
        self.host.fake.level.block_entity(arr).of_type(id);
        let entity = self.host.block_entity(self.level, arr).unwrap();
        self.host
            .index_attachments(mod_api::AttachmentHolder::BlockEntity(entity));
        let member_with_dirty = create_matrix_member(block);
        if let (Some((MatrixMember::Cell(cell), _)), Some(energy)) =
            (&member_with_dirty, initial_cell_energy)
        {
            cell.set_energy(energy, None).unwrap();
        }
        let member = member_with_dirty.as_ref().map(|(m, _)| m.clone());
        self.data
            .part
            .edit_state(&mut self.host, entity, |_, _, slot| {
                *slot = Some(CasingState {
                    level: self.level,
                    member,
                });
            })
            .unwrap();
        LEVELS.lock().unwrap().entry(self.level).or_default().load(
            entity,
            pos,
            self.data.blocks.node_info(block, None),
            |_| true,
        );
        load_casing(
            &self.host,
            block,
            entity,
            self.level,
            pos,
            member_with_dirty,
        );
        entity
    }

    fn form_at(&mut self, start: BlockPos, kind: &dyn MultiblockKind) -> FormationResult {
        let mut casings = LEVELS
            .lock()
            .unwrap()
            .remove(&self.level)
            .unwrap_or_default();
        let kind_id = kind.multiblock_type();
        let state = &mut casings.multiblocks;
        let view = WorldView {
            host: &self.host,
            level: self.level,
            blocks: self.data.blocks,
            air_key: self.air_key,
        };
        let notices = state.structures.validate(&view, 1, start, Some(kind_id));
        let _ = notices;
        let structure = state
            .structures
            .node_structure(start, Some(kind_id))
            .expect("validated structure");
        let manager = state
            .managers
            .entry(kind_id)
            .or_insert_with(|| mekanism_multiblock::MultiblockManager::new(kind_id));
        let (run_notices, result) = self
            .host
            .transaction(|host, tx| -> Result<_, ()> {
                let view = WorldViewSource {
                    level: self.level,
                    blocks: self.data.blocks,
                    air_key: self.air_key,
                };
                Ok(state
                    .structures
                    .run_update(&view, kind, manager, host, tx, structure))
            })
            .unwrap();
        let _ = run_notices;
        LEVELS.lock().unwrap().insert(self.level, casings);
        result
    }
}

struct WorldView<'a> {
    host: &'a TestHost,
    level: LevelRef,
    blocks: MultiblockBlocks,
    air_key: BlockKey,
}

impl StructureWorld for WorldView<'_> {
    fn host(&self) -> &dyn Host {
        self.host
    }
    fn block_state(&self, pos: BlockPos) -> Option<BlockState> {
        Some(
            self.level
                .block_state(self.host, to_array(pos))
                .unwrap_or_else(|| mod_api::__private::block_state_from_ordinal(self.air_key, 0)),
        )
    }
    fn is_air(&self, state: BlockState) -> bool {
        state.block() == self.air_key
    }
    fn block_entity(&self, pos: BlockPos) -> Option<BlockEntityRef> {
        self.host.block_entity(self.level, to_array(pos))
    }
    fn node(&self, pos: BlockPos) -> Option<NodeInfo> {
        let _entity = self.block_entity(pos)?;
        let state = self.level.block_state(self.host, to_array(pos))?;
        let block = self.blocks.block_of(state)?;
        Some(self.blocks.node_info(block, None))
    }
}

struct WorldViewSource {
    level: LevelRef,
    blocks: MultiblockBlocks,
    air_key: BlockKey,
}

impl mekanism_multiblock::world::WorldSource for WorldViewSource {
    fn read<R>(&self, host: &dyn Host, f: impl FnOnce(&dyn StructureWorld) -> R) -> R {
        struct DynView<'a> {
            host: &'a dyn Host,
            level: LevelRef,
            blocks: MultiblockBlocks,
            air_key: BlockKey,
        }
        impl StructureWorld for DynView<'_> {
            fn host(&self) -> &dyn Host {
                self.host
            }
            fn block_state(&self, pos: BlockPos) -> Option<BlockState> {
                Some(
                    self.level
                        .block_state(self.host, to_array(pos))
                        .unwrap_or_else(|| {
                            mod_api::__private::block_state_from_ordinal(self.air_key, 0)
                        }),
                )
            }
            fn is_air(&self, state: BlockState) -> bool {
                state.block() == self.air_key
            }
            fn block_entity(&self, pos: BlockPos) -> Option<BlockEntityRef> {
                self.host.block_entity(self.level, to_array(pos))
            }
            fn node(&self, pos: BlockPos) -> Option<NodeInfo> {
                let _entity = self.block_entity(pos)?;
                let state = self.level.block_state(self.host, to_array(pos))?;
                let block = self.blocks.block_of(state)?;
                Some(self.blocks.node_info(block, None))
            }
        }
        f(&DynView {
            host,
            level: self.level,
            blocks: self.blocks,
            air_key: self.air_key,
        })
    }
}

#[test]
fn induction_port_energy_items_configurable_conversion_and_output_cache() {
    P46World::with_fixture("mekanism:p46_matrix_io", |mut w| {
        crate::test_items::resolve(&mut w.host.fake);
        w.host.fake.registries.item_component(
            "minecraft:coal",
            "minecraft:max_stack_size",
            mod_api::Tag::Int(64),
        );
        let fuel_key = w
            .host
            .item_key(&Identifier::parse("minecraft:coal").unwrap())
            .unwrap();
        let fuel_res = ItemResource::of(&ItemStack::new(fuel_key, 1).unwrap());

        let port_in_pos = BlockPos::new(0, 1, 1);
        let port_out_pos = BlockPos::new(3, 1, 1);
        let casing_pos = BlockPos::new(0, 0, 0);
        let cell_pos = BlockPos::new(1, 1, 1);
        let provider_pos = BlockPos::new(2, 1, 1);

        // Build 4x3x3 Induction Matrix frame with 2 ports on opposite X faces.
        for x in 0..4 {
            for y in 0..3 {
                for z in 0..3 {
                    if x == 0 || y == 0 || z == 0 || x == 3 || y == 2 || z == 2 {
                        let pos = BlockPos::new(x, y, z);
                        if pos == port_in_pos || pos == port_out_pos {
                            w.place_multiblock(
                                pos,
                                MultiblockBlock::InductionPort,
                                Some(w.port_states.0),
                                None,
                            );
                        } else {
                            w.place_multiblock(pos, MultiblockBlock::InductionCasing, None, None);
                        }
                    }
                }
            }
        }
        w.place_multiblock(
            cell_pos,
            MultiblockBlock::InductionCell(BaseTier::Basic),
            None,
            Some(0),
        );
        w.place_multiblock(
            provider_pos,
            MultiblockBlock::InductionProvider(BaseTier::Basic),
            None,
            None,
        );

        let kind = MatrixKind::with_conversions(
            w.data.blocks,
            Arc::new(LiveMatrixCells),
            Arc::new(FixedEnergyConversion),
        );
        assert_eq!(w.form_at(casing_pos, &kind), FormationResult::SUCCESS);

        // `MekanismTileEntityTypes.java:277`: InductionCasing exposes neither ENERGY nor ITEMS.
        assert!(
            w.level
                .capability(
                    &mut w.host,
                    &ENERGY,
                    to_array(casing_pos),
                    Some(Direction::West)
                )
                .is_none()
        );
        assert!(
            w.level
                .capability(
                    &mut w.host,
                    &ITEMS,
                    to_array(casing_pos),
                    Some(Direction::West)
                )
                .is_none()
        );

        // Place adjacent recipient battery outside `port_out_pos` (East -> [4, 1, 1]) with 4 000 J room.
        let sink_pos = [4, 1, 1];
        w.host.block_states_at.insert(
            (w.level, sink_pos),
            mod_api::__private::block_state_from_ordinal(w.data.battery_key, 0),
        );
        w.host.fake.level.block_entity(sink_pos).energy = Some(FakeBattery::new(0, 4_000));

        // Sneak-right-click `port_out_pos` via CONFIGURABLE -> flips to Output mode (`active = true`).
        w.host.fake.players.join(4601, 4601, w.level);
        let player = w.host.player(4601).unwrap();
        let cfg = w
            .level
            .capability(
                &mut w.host,
                &CONFIGURABLE,
                to_array(port_out_pos),
                Some(Direction::East),
            )
            .expect("induction port CONFIGURABLE");
        assert_eq!(
            cfg.on_sneak_right_click(&mut w.host, w.level, player),
            InteractionResult::SuccessServer
        );
        assert_eq!(
            w.level
                .block_state(&w.host, to_array(port_out_pos))
                .unwrap()
                .property(&w.host.block_states(), "active")
                .unwrap(),
            Some("true")
        );

        // Output port refuses external insertion; input port accepts 10 000 J via real `move_energy`
        // (`EnergyEndpoint`) from a scripted source battery.
        let src_pos = [-1, 1, 1];
        w.host.block_states_at.insert(
            (w.level, src_pos),
            mod_api::__private::block_state_from_ordinal(w.data.battery_key, 0),
        );
        w.host.fake.level.block_entity(src_pos).energy = Some(FakeBattery::new(10_000, 10_000));

        let out_energy = w
            .level
            .capability(
                &mut w.host,
                &ENERGY,
                to_array(port_out_pos),
                Some(Direction::East),
            )
            .expect("output port ENERGY");
        let in_energy = w
            .level
            .capability(
                &mut w.host,
                &ENERGY,
                to_array(port_in_pos),
                Some(Direction::West),
            )
            .expect("input port ENERGY");
        let src_energy = w
            .level
            .capability(&mut w.host, &ENERGY, src_pos, Some(Direction::East))
            .expect("source battery ENERGY");

        w.host
            .transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(out_energy.insert(host, tx, 500).unwrap(), 0);
                // `EnergyEndpoint` move: 10 000 J from source battery -> input port.
                let moved = move_energy(
                    host,
                    EnergyEndpoint::from(&src_energy),
                    EnergyEndpoint::from(&in_energy),
                    10_000,
                    tx,
                )
                .unwrap();
                assert_eq!(moved, 10_000);
                // External extraction refused on both input and output ports (`MatrixEnergyContainer.java:238`).
                assert_eq!(in_energy.extract(host, tx, 100).unwrap(), 0);
                assert_eq!(out_energy.extract(host, tx, 100).unwrap(), 0);
                Ok(())
            })
            .unwrap();

        // `TileEntityMultiblock.java:320-329`: insert 1 fuel item into slot 1 (`fillOrConvert`) via `ITEMS`.
        let port_items = w
            .level
            .capability(
                &mut w.host,
                &ITEMS,
                to_array(port_in_pos),
                Some(Direction::West),
            )
            .expect("induction port ITEMS");
        assert_eq!(port_items.size(&mut w.host), 2);
        w.host
            .transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(port_items.insert_at(host, tx, 1, &fuel_res, 1).unwrap(), 1);
                Ok(())
            })
            .unwrap();

        // Tick the formed matrix (now = 10):
        // - `energy_output_slot` converts 1 redstone -> +10 000 J (total input = 20 000 J)
        // - output port pushes 4 000 J into `sink_pos` via generation-invalidated `BlockCapabilityCache`
        // - net +16 000 J settles into the Basic induction cell!
        let port_in_entity = w.host.block_entity(w.level, to_array(port_in_pos)).unwrap();
        let mut tick_res = ControllerTickResult::default();
        tick_casing(
            &mut w.host,
            w.level,
            port_in_pos,
            port_in_entity,
            MultiblockBlock::InductionPort,
            10,
            &mut tick_res,
        );
        assert_eq!(in_energy.amount(&mut w.host), 16_000);
        assert_eq!(
            w.host
                .fake
                .level
                .block_entity_at(sink_pos)
                .unwrap()
                .energy
                .as_ref()
                .unwrap()
                .amount,
            4_000
        );

        // Replace battery at `sink_pos` with a 10 000 J empty battery and invalidate capabilities:
        // the cached endpoint refreshes and tick 11 pushes 10 000 J, leaving 6 000 J in the cell.
        w.host.fake.level.block_entity(sink_pos).energy = Some(FakeBattery::new(0, 10_000));
        assert!(w.level.invalidate_capabilities(&mut w.host, sink_pos));
        let mut tick_res2 = ControllerTickResult::default();
        tick_casing(
            &mut w.host,
            w.level,
            port_in_pos,
            port_in_entity,
            MultiblockBlock::InductionPort,
            11,
            &mut tick_res2,
        );
        assert_eq!(in_energy.amount(&mut w.host), 6_000);
        assert_eq!(
            w.host
                .fake
                .level
                .block_entity_at(sink_pos)
                .unwrap()
                .energy
                .as_ref()
                .unwrap()
                .amount,
            10_000
        );

        // Unforming the matrix immediately revokes previously acquired ENERGY & ITEMS handles.
        let corner_entity = w.host.block_entity(w.level, to_array(casing_pos)).unwrap();
        assert!(
            LEVELS
                .lock()
                .unwrap()
                .get_mut(&w.level)
                .unwrap()
                .remove(corner_entity, casing_pos)
        );
        assert_eq!(in_energy.amount(&mut w.host), 0);
        assert_eq!(port_items.size(&mut w.host), 0);
        w.host
            .transaction(|host, tx| -> Result<(), ()> {
                assert!(matches!(
                    in_energy.insert(host, tx, 10),
                    Err(TransactionError::Unavailable)
                ));
                assert!(matches!(
                    port_items.insert(host, tx, &fuel_res, 1),
                    Err(TransactionError::Unavailable)
                ));
                Ok(())
            })
            .unwrap();
    });
}

#[test]
fn reopen_matrix_from_another_casing_and_recalculate_after_cell_and_provider_change() {
    P46World::with_fixture("mekanism:p46_matrix_reopen", |mut w| {
        let stats_json = include_str!("../../../data/mekanism/sunrise/menu/matrix_stats.json");
        let stats_layout: serde_json::Value = serde_json::from_str(stats_json).unwrap();
        let stats_kind = w
            .host
            .fake
            .registries
            .menu_type(
                Tab::MatrixStats.id(),
                stats_layout["data_slots"].as_u64().unwrap() as usize,
            )
            .unwrap();
        w.host.fake.players.join(4602, 4602, w.level);
        let player = w.host.player(4602).unwrap();

        let casing_a = BlockPos::new(0, 1, 1);
        let casing_b = BlockPos::new(3, 1, 1);
        let cell_pos = BlockPos::new(1, 1, 1);
        let provider_pos = BlockPos::new(2, 1, 1);

        for x in 0..4 {
            for y in 0..3 {
                for z in 0..3 {
                    if x == 0 || y == 0 || z == 0 || x == 3 || y == 2 || z == 2 {
                        w.place_multiblock(
                            BlockPos::new(x, y, z),
                            MultiblockBlock::InductionCasing,
                            None,
                            None,
                        );
                    }
                }
            }
        }
        let old_cell = w.place_multiblock(
            cell_pos,
            MultiblockBlock::InductionCell(BaseTier::Basic),
            None,
            Some(5_000_000_000),
        );
        let old_provider = w.place_multiblock(
            provider_pos,
            MultiblockBlock::InductionProvider(BaseTier::Basic),
            None,
            None,
        );

        let kind = MatrixKind::with_conversions(
            w.data.blocks,
            Arc::new(LiveMatrixCells),
            Arc::new(FixedEnergyConversion),
        );
        assert_eq!(w.form_at(casing_a, &kind), FormationResult::SUCCESS);

        // Open stats tab from casing A: Basic cell = 8 GJ, Basic provider = 256 kJ/t
        // (`InductionCellTier.java`, `InductionProviderTier.java`).
        let data_a = formed_in_level(
            w.level,
            w.host.block_entity(w.level, to_array(casing_a)).unwrap(),
            casing_a,
            MekanismMultiblocks::MATRIX,
        )
        .unwrap();
        assert!(Tab::MatrixStats.open_formed(
            &mut w.host,
            player,
            to_array(casing_a),
            &data_a,
            MenuReplace::CloseFirst
        ));
        let opened_a = w.host.fake.menus.for_player(player).unwrap();
        assert_eq!(opened_a.kind, stats_kind);
        let hi_lo = |slice: &[i32]| ((slice[0] as u64) << 32) | (slice[1] as u32 as u64);
        assert_eq!(hi_lo(&opened_a.data[12..14]), 5_000_000_000);
        assert_eq!(hi_lo(&opened_a.data[14..16]), 8_000_000_000);
        assert_eq!(hi_lo(&opened_a.data[16..18]), 256_000);
        assert_eq!(&opened_a.data[18..20], &[1, 1]);

        // Replace cell (Basic -> Advanced: 64 GJ, 1 GJ stored) & provider (Basic -> Elite: 16 384 kJ/t).
        {
            let mut levels = LEVELS.lock().unwrap();
            let casings = levels.get_mut(&w.level).unwrap();
            assert!(casings.remove(old_cell, cell_pos));
            assert!(casings.remove(old_provider, provider_pos));
        }
        retire_casing(
            MultiblockBlock::InductionCell(BaseTier::Basic),
            old_cell,
            cell_pos,
        );
        retire_casing(
            MultiblockBlock::InductionProvider(BaseTier::Basic),
            old_provider,
            provider_pos,
        );
        // Break and restore a frame block so structure reforms with the new interior.
        let corner = BlockPos::new(0, 0, 0);
        let old_corner = w.host.block_entity(w.level, to_array(corner)).unwrap();
        assert!(
            LEVELS
                .lock()
                .unwrap()
                .get_mut(&w.level)
                .unwrap()
                .remove(old_corner, corner)
        );
        w.place_multiblock(
            cell_pos,
            MultiblockBlock::InductionCell(BaseTier::Advanced),
            None,
            Some(1_000_000_000),
        );
        w.place_multiblock(
            provider_pos,
            MultiblockBlock::InductionProvider(BaseTier::Elite),
            None,
            None,
        );
        w.place_multiblock(corner, MultiblockBlock::InductionCasing, None, None);
        assert_eq!(w.form_at(casing_b, &kind), FormationResult::SUCCESS);

        // Reopen MatrixStats from casing B: recalculated limits match Advanced cell + Elite provider.
        let data_b = formed_in_level(
            w.level,
            w.host.block_entity(w.level, to_array(casing_b)).unwrap(),
            casing_b,
            MekanismMultiblocks::MATRIX,
        )
        .unwrap();
        assert!(!Arc::ptr_eq(&data_a, &data_b));
        assert!(Tab::MatrixStats.open_formed(
            &mut w.host,
            player,
            to_array(casing_b),
            &data_b,
            MenuReplace::InPlace
        ));
        let opened_b = w.host.fake.menus.for_player(player).unwrap();
        assert_eq!(opened_b.pos, Some(to_array(casing_b)));
        assert_eq!(hi_lo(&opened_b.data[12..14]), 1_000_000_000);
        assert_eq!(hi_lo(&opened_b.data[14..16]), 64_000_000_000);
        assert_eq!(hi_lo(&opened_b.data[16..18]), 16_384_000);
        assert_eq!(&opened_b.data[18..20], &[1, 1]);
    });
}

#[test]
fn boiler_valve_modes_io_balanced_boil_emit_adjacent_heat_and_element_glow() {
    P46World::with_fixture("mekanism:p46_boiler_io", |mut w| {
        let heated_sodium =
            HeatedCoolant::with_defaults(Identifier::parse("mekanism:sodium").unwrap(), 5.0)
                .unwrap();
        let cooled_sodium = CooledCoolant::new(
            Identifier::parse("mekanism:superheated_sodium").unwrap(),
            5.0,
            CooledCoolant::DEFAULT_CONDUCTIVITY,
        )
        .unwrap();
        w.host.fake.data_maps.set(
            registries::keys::CHEMICAL,
            HeatedCoolant::ID,
            &[("mekanism:superheated_sodium", heated_sodium.to_tag())],
        );
        w.host.fake.data_maps.set(
            registries::keys::CHEMICAL,
            CooledCoolant::ID,
            &[("mekanism:sodium", cooled_sodium.to_tag())],
        );

        let valve_in = BlockPos::new(0, 1, 1);
        let valve_steam = BlockPos::new(2, 3, 1);
        let valve_coolant = BlockPos::new(1, 3, 2);
        let heat_casing = BlockPos::new(1, 1, 0);
        let elem_pos = BlockPos::new(1, 1, 1);
        let disp_pos = BlockPos::new(1, 2, 1);

        // 3x5x3 Thermoelectric Boiler (`BoilerValidator.java:55-151`): 42 frame blocks,
        // 1 element, 17 water volume, 18 steam volume.
        for x in 0..3 {
            for y in 0..5 {
                for z in 0..3 {
                    if x == 0 || y == 0 || z == 0 || x == 2 || y == 4 || z == 2 {
                        let pos = BlockPos::new(x, y, z);
                        if pos == valve_in || pos == valve_steam || pos == valve_coolant {
                            w.place_multiblock(
                                pos,
                                MultiblockBlock::BoilerValve,
                                Some(w.valve_states[0]),
                                None,
                            );
                        } else {
                            w.place_multiblock(pos, MultiblockBlock::BoilerCasing, None, None);
                        }
                    }
                }
            }
        }
        let elem_entity = w.place_multiblock(
            elem_pos,
            MultiblockBlock::SuperheatingElement,
            Some(w.element_states.0),
            None,
        );
        w.place_multiblock(disp_pos, MultiblockBlock::PressureDisperser, None, None);

        // Place external chemical sinks outside `valve_steam` (East: [3,3,1], room 400 mB)
        // and `valve_coolant` (South: [1,3,3], room 50 000 mB), plus heat sink North of `heat_casing` ([1,1,-1]).
        w.host.block_states_at.insert(
            (w.level, [3, 3, 1]),
            mod_api::__private::block_state_from_ordinal(w.data.steam_sink_key, 0),
        );
        w.host.block_states_at.insert(
            (w.level, [1, 3, 3]),
            mod_api::__private::block_state_from_ordinal(w.data.coolant_sink_key, 0),
        );
        w.host.block_states_at.insert(
            (w.level, [1, 1, -1]),
            mod_api::__private::block_state_from_ordinal(w.data.heat_sink_key, 0),
        );

        let kind = BoilerKind::new(w.data.blocks);
        assert_eq!(w.form_at(heat_casing, &kind), FormationResult::SUCCESS);

        // Cycle `valve_steam` once (`Input -> OutputSteam`) and `valve_coolant` twice (`Input -> OutputSteam -> OutputCoolant`).
        w.host.fake.players.join(4603, 4603, w.level);
        let player = w.host.player(4603).unwrap();
        let steam_cfg = w
            .level
            .capability(
                &mut w.host,
                &CONFIGURABLE,
                to_array(valve_steam),
                Some(Direction::East),
            )
            .expect("boiler valve CONFIGURABLE");
        assert_eq!(
            steam_cfg.on_sneak_right_click(&mut w.host, w.level, player),
            InteractionResult::SuccessServer
        );
        let cool_cfg = w
            .level
            .capability(
                &mut w.host,
                &CONFIGURABLE,
                to_array(valve_coolant),
                Some(Direction::South),
            )
            .expect("boiler coolant valve CONFIGURABLE");
        assert_eq!(
            cool_cfg.on_sneak_right_click(&mut w.host, w.level, player),
            InteractionResult::SuccessServer
        );
        assert_eq!(
            cool_cfg.on_sneak_right_click(&mut w.host, w.level, player),
            InteractionResult::SuccessServer
        );
        assert_eq!(
            w.level
                .block_state(&w.host, to_array(valve_steam))
                .unwrap()
                .property(&w.host.block_states(), "mode")
                .unwrap(),
            Some("output_steam")
        );
        assert_eq!(
            w.level
                .block_state(&w.host, to_array(valve_coolant))
                .unwrap()
                .property(&w.host.block_states(), "mode")
                .unwrap(),
            Some("output_coolant")
        );

        // Output valves expose no FLUIDS (`TileEntityBoilerValve.java:57`).
        let steam_fluid = w
            .level
            .capability(
                &mut w.host,
                &FLUIDS,
                to_array(valve_steam),
                Some(Direction::East),
            )
            .expect("boiler valve FLUIDS");
        assert_eq!(steam_fluid.size(&mut w.host), 0);

        // Input valve accepts 10 000 mB water via FLUIDS and 100 000 mB superheated sodium via CHEMICALS.
        let water = FluidResource::of(&FluidStack {
            fluid: FluidIdentity::of_name("minecraft:water").unwrap(),
            amount: 1,
            components: None,
        });
        let hot_na = ChemicalResource::parse("mekanism:superheated_sodium").unwrap();
        let in_fluid = w
            .level
            .capability(
                &mut w.host,
                &FLUIDS,
                to_array(valve_in),
                Some(Direction::West),
            )
            .expect("input boiler valve FLUIDS");
        let in_chem = w
            .level
            .capability(
                &mut w.host,
                &CHEMICALS,
                to_array(valve_in),
                Some(Direction::West),
            )
            .expect("input boiler valve CHEMICALS");
        w.host
            .transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(in_fluid.insert(host, tx, &water, 10_000).unwrap(), 10_000);
                assert_eq!(in_chem.insert(host, tx, &hot_na, 100_000).unwrap(), 100_000);
                Ok(())
            })
            .unwrap();

        // Tick 1 at `valve_in`:
        // - Cool 39 880 mB superheated sodium -> +199 400 J -> T = 394.95238 K
        // - Boil 640 mB water -> 640 mB steam, -32 000 J -> T = 379.71429 K
        // - Emit steam via `valve_steam` to 400-room sink -> 400 emitted, 240 persisted in steam_tank!
        // - Emit cooled sodium via `valve_coolant` to 50 000-room sink -> all 39 880 emitted, 0 persisted!
        let valve_in_entity = w.host.block_entity(w.level, to_array(valve_in)).unwrap();
        let mut res1 = ControllerTickResult::default();
        tick_casing(
            &mut w.host,
            w.level,
            valve_in,
            valve_in_entity,
            MultiblockBlock::BoilerValve,
            10,
            &mut res1,
        );
        assert_eq!(w.data.steam_tank.amount_as_long(), 400);
        assert_eq!(w.data.coolant_tank.amount_as_long(), 39_880);
        let shared = formed_in_level(
            w.level,
            valve_in_entity,
            valve_in,
            MekanismMultiblocks::BOILER,
        )
        .unwrap();
        {
            let guard = shared.lock().unwrap();
            let boiler = guard
                .as_any()
                .downcast_ref::<BoilerMultiblockData>()
                .unwrap();
            assert_eq!(boiler.water_tank.amount_as_long(), 9_360);
            assert_eq!(boiler.steam_tank.amount_as_long(), 240);
            assert_eq!(boiler.cooled_coolant_tank.amount_as_long(), 0);
            assert_eq!(boiler.superheated_coolant_tank.amount_as_long(), 60_120);
        }

        // Tick 2: boiler starts hot (379.71 K >= 373.14 K) -> `SuperheatingElement` glows (`active = "true"`),
        // and `heat_casing` conducts heat into the cooler 300 K external `heat_sink` (`TileEntityBoilerCasing.java:58-63`).
        let heat_before = w.data.heat_sink.temperature(&mut w.host);
        let heat_casing_entity = w.host.block_entity(w.level, to_array(heat_casing)).unwrap();
        let mut res2 = ControllerTickResult::default();
        tick_casing(
            &mut w.host,
            w.level,
            heat_casing,
            heat_casing_entity,
            MultiblockBlock::BoilerCasing,
            11,
            &mut res2,
        );
        assert!(w.data.heat_sink.temperature(&mut w.host) > heat_before);
        tick_internal(
            &mut w.host,
            w.level,
            elem_pos,
            elem_entity,
            MultiblockBlock::SuperheatingElement,
        );
        assert_eq!(
            w.level
                .block_state(&w.host, to_array(elem_pos))
                .unwrap()
                .property(&w.host.block_states(), "active")
                .unwrap(),
            Some("true")
        );

        // Comparator output on `valve_in` reflects water fill (`1`).
        assert_eq!(
            comparator_output(
                &w.host.level_host(),
                to_array(valve_in),
                &w.data.part,
                MultiblockBlock::BoilerValve
            ),
            Some(1)
        );
    });
}
