// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Quantum entangloporter block, resident, network-facing capabilities and upgrade window.

use crate::{
    ReportError as _,
    content::{
        self, MachineMenu,
        storage::{self, MachineStorageLayout},
    },
};
use mekanism_api::{
    RelativeSide,
    energy::EnergyContainer,
    heat::{HeatCapacitor, HeatHandler, HeatTransfer},
    resource::ResourceContainer,
};
use mekanism_blocks::{
    attribute::{
        constants,
        features::{AttributeSideConfig, transmission},
        state::AttributeStateFacing,
        types::{AttributeCustomShape, AttributeGui},
    },
    content::blocktype::{BlockType, block_shapes, parts},
};
use mekanism_components::side_config::{AttachedEjector, AttachedSideConfig, TransmissionType};
use mekanism_helpers::transaction::LastEnergyTracker;
use mekanism_registration::{BlockEntityRegister, BlockRegister};
use mekanism_security::{FrequencyType, frequency::FrequencyIdentity};
use mekanism_teleport::entangloporter::{
    access::{self, Face},
    eject,
    frequency::Buffers,
    node::{Node, Security},
};
use mekanism_tile::{component::MachineUpgrades, gui_interaction};
use mod_api::{
    AttachmentDescriptor, AttachmentKey, BlockEntityPartState, BlockEntityRef, BlockSide, Compound,
    Direction, EnergyHandler, Host, HostTransaction, LevelHost, LevelRef, Overanswered, Registrar,
    ServerHost, TransactionContext, TransactionError,
};
use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock, Mutex, Weak,
        atomic::{AtomicI64, Ordering},
    },
};

const ID: &str = "mekanism:quantum_entangloporter";
const MENU: MachineMenu = MachineMenu {
    block: ID,
    slots: 2,
    inputs: &[],
    outputs: &[],
};
const LAYOUT: MachineStorageLayout = MachineStorageLayout::new(&[None, None], &[], &[]);
/// The quantum entangloporter's block type (`MekanismBlockTypes.QUANTUM_ENTANGLOPORTER`): the
/// one declaration its registration declares and the test item list names the item of.
pub(crate) static BLOCK: LazyLock<BlockType> = LazyLock::new(|| {
    let mut block = BlockType::tile(ID, "description.mekanism.quantum_entangloporter").named(ID);
    block.add(AttributeGui::new(ID));
    block.add(AttributeStateFacing::six_way_facing());
    block.add(constants::INVENTORY);
    block.add(constants::SECURITY);
    block.add(constants::REDSTONE);
    block.add(constants::ANCHOR_ONLY);
    block.add(AttributeSideConfig::create([
        transmission::ITEM,
        transmission::FLUID,
        transmission::CHEMICAL,
        transmission::ENERGY,
        transmission::HEAT,
    ]));
    block.add(AttributeCustomShape::LazyFacing(
        block_shapes::quantum_entangloporter,
    ));
    block
});

pub fn register_blocks(event: &mut mod_api::BlocksEvent<'_>) {
    if let Err(e) = BlockRegister::new(event).register_mek(
        BLOCK.entry(),
        content::MACHINE_TEMPLATE,
        &BLOCK.item_defaults(),
        |block| {
            BLOCK.declare(block);
            block.components.push((
                "mekanism:side_config".into(),
                Some(AttachedSideConfig::entangloporter().to_tag()),
            ));
            block.components.push((
                "mekanism:ejector".into(),
                Some(AttachedEjector::default().to_tag()),
            ));
        },
    ) {
        log::error!("declaring {ID}: {e:?}");
    }
}

struct Resident {
    node: Arc<Node>,
    upgrades: MachineUpgrades,
    time: Arc<AtomicI64>,
    received: Arc<LastEnergyTracker>,
    ambient: mekanism_containers::heat::CachedAmbientTemperature,
}
type State = Option<Arc<Resident>>;
#[derive(Clone)]
struct Part {
    key: AttachmentKey<State>,
    // set_removed may already have lost its attachment view. Retire exactly that generation.
    loaded: Arc<Mutex<HashMap<BlockEntityRef, Weak<Resident>>>>,
}

pub fn register(registrar: &mut dyn Registrar) {
    let Some(key) = registrar
        .register_attachment_type(AttachmentDescriptor::new(ID, || None))
        .reported("register entangloporter attachment")
    else {
        return;
    };
    if let Err(error) = declare(key, registrar) {
        log::error!("mekanism: registering the quantum entangloporter: {error:?}");
    }
}

/// The Part for one registered attachment type, with its block, item, block entity and
/// capability providers. A block entity that does not build leaves the block without a
/// resident: nothing saves, ticks or offers a capability, and the error says why.
fn declare(
    key: AttachmentKey<State>,
    registrar: &mut dyn Registrar,
) -> Result<Part, mod_api::BlockEntityStateError> {
    let part = Part {
        key,
        loaded: Arc::default(),
    };
    let model = parts::tile_part(
        &BLOCK,
        &parts::MachineParts::request(registrar),
        Arc::new(part.clone()),
    );
    let block = registrar.block_key(ID);
    registrar.block_part(block, model);
    let item = registrar.item_key(ID);
    registrar.item_part(item, part.clone());
    let tile = BlockEntityRegister::for_block(registrar, BLOCK.entry())
        .server_ticker_only()
        .part_with_state(part.clone())
        .build()?;
    storage::declare_menu_container(registrar, &MENU, LAYOUT);
    let kind = tile.key();
    macro_rules! provider {
        ($key:expr,$kind:expr,$make:expr) => {{
            let part = part.clone();
            registrar.block_entity_capability_before_game(
                $key,
                &kind,
                move |level, at, state, entity, offer| {
                    let Some(resident) = part.read_in(level, entity) else {
                        return;
                    };
                    let Some(facing) =
                        AttributeStateFacing::six_way_facing().facing_in(level, state)
                    else {
                        return;
                    };
                    if let Some(face) = resident.bind(at, entity)
                        && face.mode(facing, $kind).is_some()
                    {
                        offer.offer(|| Box::new(($make)(face, &resident)));
                    }
                },
            );
        }};
    }
    provider!(
        &mod_api::ITEMS,
        TransmissionType::Item,
        |face: Face, _: &Resident| face.items()
    );
    provider!(
        &mod_api::FLUIDS,
        TransmissionType::Fluid,
        |face: Face, _: &Resident| face.fluids()
    );
    provider!(
        &mekanism_capabilities::CHEMICALS,
        TransmissionType::Chemical,
        |face: Face, _: &Resident| face.chemicals()
    );
    provider!(
        &mod_api::ENERGY,
        TransmissionType::Energy,
        |face: Face, r: &Resident| Received(face, r.received.clone())
    );
    provider!(
        &mekanism_api::heat::HEAT,
        TransmissionType::Heat,
        |face: Face, _: &Resident| face
    );
    let owner = part.clone();
    registrar.block_entity_capability(
        &mekanism_api::security::BLOCK_OWNER,
        &kind,
        move |level, _, _, entity, offer| {
            if let Some(r) = owner.read_in(level, entity) {
                offer.offer(|| Box::new(Security(r.node.clone())));
            }
        },
    );
    let secured = part.clone();
    registrar.block_entity_capability(
        &mekanism_api::security::BLOCK_SECURITY,
        &kind,
        move |level, _, _, entity, offer| {
            if let Some(r) = secured.read_in(level, entity) {
                offer.offer(|| Box::new(Security(r.node.clone())));
            }
        },
    );
    Ok(part)
}

struct Received(Face, Arc<LastEnergyTracker>);
impl EnergyHandler for Received {
    fn amount(&self, host: &mut dyn ServerHost) -> u64 {
        self.0.amount(host)
    }
    fn capacity(&self, host: &mut dyn ServerHost) -> u64 {
        self.0.capacity(host)
    }
    fn insert(
        &self,
        h: &mut dyn ServerHost,
        tx: &TransactionContext,
        n: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        let moved = self.0.insert(h, tx, n)?;
        if moved > 0 {
            self.1
                .received(i64::from(moved), h, tx)
                .map_err(|_| TransactionError::InvalidContext)?;
        }
        Ok(moved)
    }
    fn extract(
        &self,
        h: &mut dyn ServerHost,
        tx: &TransactionContext,
        n: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        self.0.extract(h, tx, n)
    }
}

fn current_facing(host: &dyn Host, at: BlockSide) -> Option<Direction> {
    BLOCK
        .attributes()
        .facing(host, at.level.block_state(host, at.pos)?)
}
impl Resident {
    fn bind(&self, at: BlockSide, entity: BlockEntityRef) -> Option<Face> {
        Face::bind(at, entity, &self.node, current_facing)
    }
}

impl Part {
    fn read_in(&self, level: &dyn LevelHost, entity: BlockEntityRef) -> State {
        self.state_existing_in(level, entity, |s| s.cloned().flatten())
            .reported("read entangloporter")
            .flatten()
    }
    fn read(&self, host: &dyn Host, entity: BlockEntityRef) -> State {
        self.state_existing(host, entity, |s| s.cloned().flatten())
            .reported("read entangloporter")
            .flatten()
    }
    fn load(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        entity: BlockEntityRef,
        pos: [i32; 3],
        tag: &Compound,
    ) -> State {
        if let Some(r) = self.read(host, entity)
            && r.node.loaded.load(Ordering::Acquire)
        {
            return Some(r);
        }
        let coords = mekanism_teleport::teleporter::global_pos(host, level, pos)?;
        let facing = current_facing(
            host,
            BlockSide {
                level,
                pos,
                side: None,
            },
        )?;
        let node = Arc::new(Node::new(host, level, entity, coords, facing, tag));
        let upgrades = MachineUpgrades::new(&BLOCK)?;
        upgrades.load_with_host(host, tag);
        let time = Arc::new(AtomicI64::new(0));
        let clock = time.clone();
        let r = Arc::new(Resident {
            node: node.clone(),
            upgrades,
            time,
            ambient: mekanism_containers::heat::CachedAmbientTemperature::new(
                move |_| Some(level),
                move || mod_api::BlockPos::new(pos[0], pos[1], pos[2]),
            ),
            received: LastEnergyTracker::new(move || clock.load(Ordering::Acquire)),
        });
        self.edit_state(host, entity, |_, _, s| *s = Some(r.clone()))
            .reported("install entangloporter")?;
        if !storage::register_machine(
            entity,
            LAYOUT,
            Vec::new(),
            &[],
            Some(r.upgrades.component().as_ref().clone()),
        ) {
            log::error!("invalid entangloporter upgrade layout");
        }
        self.loaded
            .lock()
            .unwrap()
            .insert(entity, Arc::downgrade(&r));
        gui_interaction::install(entity, node);
        Some(r)
    }
    fn unload(&self, entity: BlockEntityRef) {
        if let Some(r) = self
            .loaded
            .lock()
            .unwrap()
            .remove(&entity)
            .and_then(|r| r.upgrade())
        {
            r.node.unload();
        }
        WINDOWS.lock().unwrap().remove(&entity);
        gui_interaction::remove(entity);
        storage::remove_machine(entity);
    }
    fn targets(
        &self,
        host: &mut dyn ServerHost,
        id: &FrequencyIdentity,
        coords: &[mod_api::GlobalPos],
        storage: &Buffers,
    ) -> eject::Targets {
        let mut targets = eject::Targets::default();
        for coord in coords {
            let Some(level) = host.level(coord.dimension().as_str()) else {
                continue;
            };
            let p = coord.pos();
            let pos = [p.x, p.y, p.z];
            let Some(entity) = host.block_entity(level, pos) else {
                continue;
            };
            let Some(r) = self.read(host, entity) else {
                continue;
            };
            if !r.node.loaded.load(Ordering::Acquire) || r.node.identity().as_ref() != Some(id) {
                continue;
            }
            let Some(facing) = current_facing(
                host,
                BlockSide {
                    level,
                    pos,
                    side: None,
                },
            ) else {
                continue;
            };
            for side in Direction::ALL {
                let dest = neighbor(pos, side);
                if self.same_frequency(host, level, dest, id) {
                    continue;
                }
                let relative = RelativeSide::from_directions(facing, side);
                let outputs = |kind, empty: bool| {
                    !empty
                        && r.node.can_eject(kind)
                        && r.node
                            .config
                            .data_type(kind, relative)
                            .is_some_and(|m| m.can_output())
                };
                macro_rules! collect {
                    ($kind:ident,$key:expr,$empty:expr,$field:ident) => {
                        if outputs(TransmissionType::$kind, $empty)
                            && let Some(cap) =
                                level.capability(host, $key, dest, Some(side.opposite()))
                        {
                            targets.$field.push(cap);
                        }
                    };
                }
                collect!(
                    Energy,
                    &mod_api::ENERGY,
                    storage.energy.amount_as_long() == 0,
                    energy
                );
                collect!(Fluid, &mod_api::FLUIDS, storage.fluid.is_empty(), fluid);
                collect!(
                    Chemical,
                    &mekanism_capabilities::CHEMICALS,
                    storage.chemical.is_empty(),
                    chemical
                );
            }
        }
        targets
    }
    fn same_frequency(
        &self,
        host: &dyn Host,
        level: LevelRef,
        pos: [i32; 3],
        id: &FrequencyIdentity,
    ) -> bool {
        host.block_entity(level, pos)
            .and_then(|entity| {
                self.loaded
                    .lock()
                    .unwrap()
                    .get(&entity)
                    .and_then(Weak::upgrade)
            })
            .is_some_and(|r| r.node.identity().as_ref() == Some(id))
    }
}

fn neighbor(pos: [i32; 3], side: Direction) -> [i32; 3] {
    let step = side.normal();
    std::array::from_fn(|i| pos[i].wrapping_add(step[i]))
}

impl mekanism_blocks::TileBehaviour for Part {
    fn has_gui(&self) -> bool {
        true
    }
    fn open_gui(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        player: mod_api::PlayerRef,
    ) -> mod_api::InteractionResult {
        use mod_api::InteractionResult;
        let Some(entity) = host.block_entity(level, pos) else {
            return InteractionResult::Pass;
        };
        if player.is_secondary_use_active(host) != Some(false) {
            return InteractionResult::TryWithEmptyHand;
        }
        let [x, y, z] = pos;
        if !mekanism_security::security::block::can_access(
            host,
            player,
            level,
            mod_api::BlockPos::new(x, y, z),
        ) {
            return InteractionResult::Fail;
        }
        if player
            .open_menu(host, entity)
            .reported("open entangloporter")
            .is_some()
        {
            InteractionResult::Consume
        } else {
            InteractionResult::Fail
        }
    }
}

#[mod_api::sunrise_part]
impl mod_api::ItemPart for Part {
    fn on_block_placed_by(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::OnBlockPlacedByEvent<'_>,
    ) {
        let Some(entity) = host.block_entity(event.level, event.pos) else {
            return;
        };
        let Some(tag) = entity.data(host) else {
            return;
        };
        if let Some(r) = self.load(host, event.level, entity, event.pos, &tag) {
            r.node.security.component.apply_placement(
                host,
                event.stack,
                event.placer.map(|p| p.uuid()),
            );
            if let Some(identity) = event
                .stack
                .get(&mekanism_components::registry::descriptors::INVENTORY_FREQUENCY)
                .and_then(|f| f.identity)
            {
                r.node.frequency.set_frequency_from_data(
                    host,
                    FrequencyType::Inventory,
                    &identity,
                    r.node.security.component.owner_uuid(),
                );
            }
        }
    }
}
#[mod_api::sunrise_part]
impl mod_api::BlockPart for Part {}
impl BlockEntityPartState for Part {
    type Data = State;
    fn state_key(&self) -> &AttachmentKey<State> {
        &self.key
    }
}

struct HeatSink(mod_api::Capability<dyn HeatHandler>);
impl HeatHandler for HeatSink {
    fn temperature(&self, h: &mut dyn ServerHost) -> f64 {
        self.0.temperature(h)
    }
    fn heat_capacity(&self, h: &mut dyn ServerHost) -> f64 {
        self.0.heat_capacity(h)
    }
    fn inverse_conduction(&self, h: &mut dyn ServerHost) -> f64 {
        self.0.inverse_conduction(h)
    }
    fn handle_heat(
        &self,
        h: &mut dyn ServerHost,
        n: f64,
        tx: &TransactionContext,
    ) -> Result<(), mod_api::InvalidTransactionContext> {
        self.0.handle_heat(h, n, tx)
    }
}
struct HeatView<'a> {
    part: &'a Part,
    resident: &'a Resident,
    storage: &'a Buffers,
    id: &'a FrequencyIdentity,
    at: BlockSide,
    facing: Direction,
}
impl HeatView<'_> {
    fn enabled(&self, side: Direction) -> bool {
        self.resident
            .node
            .config
            .data_type(
                TransmissionType::Heat,
                RelativeSide::from_directions(self.facing, side),
            )
            .is_some_and(mekanism_teleport::entangloporter::access::can_input)
    }
}
impl mekanism_containers::heat::TileHeatHandler for HeatView<'_> {
    fn heat_capacitor(&self, side: Option<Direction>) -> Option<&dyn HeatCapacitor> {
        side.is_none_or(|d| self.enabled(d))
            .then_some(&self.storage.heat)
    }
    fn adjacent_heat_handler(
        &self,
        host: &mut dyn ServerHost,
        side: Direction,
    ) -> Option<Box<dyn HeatHandler>> {
        let pos = neighbor(self.at.pos, side);
        if !self.enabled(side) || self.part.same_frequency(host, self.at.level, pos, self.id) {
            return None;
        }
        let cap = self.at.level.capability(
            host,
            &mekanism_api::heat::HEAT,
            pos,
            Some(side.opposite()),
        )?;
        Some(Box::new(HeatSink(cap)))
    }
    fn ambient_temperature(&self, host: &dyn Host, side: Direction) -> f64 {
        self.resident.ambient.temperature(host, Some(side))
    }
}

impl Part {
    fn tick(&self, host: &mut dyn ServerHost, r: &Resident, at: BlockSide) -> Option<Vec<i32>> {
        use mekanism_containers::heat::TileHeatHandler as _;
        use mekanism_menus::sync::split_long;
        let time = at.level.game_time(host)?;
        let facing = current_facing(host, at)?;
        r.time.store(time, Ordering::Release);
        r.received.check_tick_changed();
        let node = &r.node;
        let powered = at.level.has_neighbor_signal(host, at.pos);
        node.tick(host, time, facing, powered);
        r.upgrades.tick_server(host);
        let mut losses = HeatTransfer::default();
        let mut energy = 0;
        if let Some(id) = node.identity()
            && let Some(buffer) = access::buffers(&id)
        {
            node.eject_items(host, at.level, at.pos, &id, &buffer);
            let pushed = if let Some((storage, coords)) = eject::begin(host, &id, time) {
                if storage.energy.amount_as_long() > 0
                    || !storage.fluid.is_empty()
                    || !storage.chemical.is_empty()
                {
                    let targets = self.targets(host, &id, &coords, &storage);
                    eject::push(host, &storage, &targets)
                } else {
                    false
                }
            } else {
                false
            };
            let heat = HeatView {
                part: self,
                resident: r,
                storage: &buffer,
                id: &id,
                at,
                facing,
            };
            let before = buffer.heat.heat(host);
            if let Some(loss) = host
                .transaction(|host: &mut dyn ServerHost, tx: &TransactionContext| {
                    heat.simulate(host, tx)
                })
                .reported("entangloporter heat exchange")
            {
                losses = loss;
            }
            if pushed || before != buffer.heat.heat(host) {
                access::mark_dirty(host, &id, &buffer);
            }
            energy = buffer.energy.amount_as_long();
        }
        let mut data = vec![node.security.component.mode().ordinal() as i32];
        data.extend(node.redstone_words());
        data.extend(split_long(losses.adjacent_transfer.to_bits() as i64));
        data.extend(split_long(losses.environment_transfer.to_bits() as i64));
        data.extend(split_long(r.received.last_energy_received()));
        data.extend(split_long(energy));
        Some(data)
    }
}
#[mod_api::sunrise_part]
impl mod_api::BlockEntityPart for Part {
    fn block_entity_on_load(&self, event: &mut mod_api::BlockEntityOnLoadEvent<'_>) {
        let mod_api::BlockEntitySideScope::Server(scope) = &mut event.subject else {
            return;
        };
        let Some((level, entity, pos, tag)) =
            scope.with_view(|v| (v.level(), v.handle(), v.position(), v.nbt().clone()))
        else {
            return;
        };
        self.load(scope.host(), level, entity, pos, &tag);
        scope.with_view(|mut v| v.set_data_slots(&[0; 12]));
    }
    fn block_entity_tick(&self, event: &mut mod_api::BlockEntityTickEvent<'_>) {
        let Some((level, entity, pos)) = event
            .subject
            .with_view(|v| (v.level(), v.handle(), v.position()))
        else {
            return;
        };
        let host = event.subject.host();
        let Some(r) = self.read(host, entity) else {
            return;
        };
        let data = self.tick(
            host,
            &r,
            BlockSide {
                level,
                pos,
                side: None,
            },
        );
        if r.node.take_dirty() {
            // The bool reports whether the invalidation advanced a loaded position.
            level.invalidate_capabilities(host, pos);
            if let Err(e) = entity.set_changed(host) {
                log::error!("marking entangloporter changed: {e:?}");
            }
        }
        sync_windows(host, entity);
        if let Some(data) = data {
            event.subject.with_view(|mut v| v.set_data_slots(&data));
        }
    }
    fn block_entity_save_additional(
        &self,
        host: &dyn LevelHost,
        event: &mut mod_api::BlockEntitySaveAdditionalEvent<'_>,
    ) {
        if host.block_entity(event.pos) == Some(event.entity)
            && let Some(r) = self.read_in(host, event.entity)
        {
            r.node.save(event.tag);
            r.upgrades.save_with_host(host, event.tag);
        }
    }
    fn set_removed(
        &self,
        _: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::SetRemovedEvent,
    ) {
        self.unload(event.block_entity);
    }
    fn on_chunk_unloaded(
        &self,
        host: mod_api::HostSide<'_>,
        event: &mut mod_api::OnChunkUnloadedEvent<'_>,
    ) {
        if matches!(host, mod_api::HostSide::Server(_)) {
            self.unload(event.block_entity);
        }
    }
}

struct Window {
    player: mod_api::PlayerRef,
    menu: mod_api::MenuRef,
    list: mekanism_menus::sync::TrackedList,
    initial: bool,
}
static WINDOWS: LazyLock<Mutex<HashMap<BlockEntityRef, Vec<Window>>>> =
    LazyLock::new(Mutex::default);

pub fn back_open_menu(
    host: &mut dyn ServerHost,
    event: &mut mod_api::PlayerContainerOpenEvent<'_>,
) {
    if event.menu_type != ID {
        return;
    }
    LAYOUT.back_open_menu(host, event);
    let (Some(player), Some(menu), Some(pos), Some(level)) = (
        host.player(event.player),
        event.menu,
        event.pos,
        host.level(event.dimension),
    ) else {
        return;
    };
    let Some(entity) = host.block_entity(level, pos) else {
        return;
    };
    if player.container_menu(host) != Some(menu) {
        return;
    }
    let Some(handler) = gui_interaction::handler(entity) else {
        return;
    };
    let Some(component) = handler.frequency() else {
        return;
    };
    let mut list = mekanism_menus::sync::TrackedList::new();
    Arc::new(component.clone())
        .track_for_player::<mekanism_teleport::entangloporter::InventoryFrequency>(
            host,
            event.player,
            FrequencyType::Inventory,
            &mut Default::default(),
            &mut list,
        );
    WINDOWS
        .lock()
        .unwrap()
        .entry(entity)
        .or_default()
        .push(Window {
            player,
            menu,
            list,
            initial: true,
        });
    sync_windows(host, entity);
}
fn sync_windows(host: &mut dyn ServerHost, entity: BlockEntityRef) {
    let Some(mut windows) = WINDOWS.lock().unwrap().remove(&entity) else {
        return;
    };
    windows.retain_mut(|w| {
        if w.player.container_menu(host) != Some(w.menu) {
            return false;
        }
        let Some(token) = w.menu.opening(host) else {
            return false;
        };
        let Some([x, y, z]) = entity.position(host) else {
            return false;
        };
        if mekanism_network::utils::accessible_block_entity(
            host,
            w.player,
            mod_api::BlockPos::new(x, y, z),
        ) != Some(entity)
        {
            w.menu.close_container(host);
            return false;
        }
        let update = if w.initial {
            w.list.take_all()
        } else {
            w.list.take_dirty()
        };
        if !update.payloads.is_empty() {
            w.initial = mekanism_network::to_client::tile::send_container_values(
                host,
                w.player,
                token,
                &update.payloads,
            ) != 1;
        }
        true
    });
    if !windows.is_empty() {
        WINDOWS
            .lock()
            .unwrap()
            .entry(entity)
            .or_default()
            .extend(windows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_components::data::SecurityModeName;
    use mekanism_security::frequency::manager;
    use mekanism_test_host::TestHost;
    use mod_api::prelude::{BlockEntitiesHost, ItemsHost};
    use mod_api::{
        BlockKey, BlockState, BlockUpdateFlags, Identifier, ItemResource, ItemStack,
        ResourceHandler,
    };

    const OWNER: u128 = 7;

    struct Fixture(Arc<Mutex<Option<(BlockKey, Part)>>>);
    #[mod_api::__subscriptions]
    impl mod_api::Hooks for Fixture {
        fn register(&self, r: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
            let Some(key) = r
                .register_attachment_type(AttachmentDescriptor::new(ID, || None))
                .reported("register entangloporter attachment")
            else {
                return;
            };
            let part = declare(key, r).expect("the entangloporter block entity builds");
            *self.0.lock().unwrap() = Some((r.block_key(ID), part));
        }
    }

    /// An entangloporter block at `pos`, facing north, with its Part loaded from `tag`.
    fn install(
        host: &mut TestHost,
        part: &Part,
        state: BlockState,
        pos: [i32; 3],
        tag: &Compound,
    ) -> (LevelRef, BlockEntityRef) {
        let level = host.fake.level.level();
        assert_eq!(
            level.set_block(host, pos, state, BlockUpdateFlags::CLIENTS),
            Ok(true)
        );
        let entity = host
            .block_entity(level, pos)
            .expect("the placed block has a tile");
        bind(host, entity);
        assert!(part.load(host, level, entity, pos, tag).is_some());
        (level, entity)
    }

    /// Points the fake attachment store at this block entity before its Part state is read or
    /// written: the store keeps one registration, the one bound last.
    fn bind(host: &mut TestHost, entity: BlockEntityRef) {
        host.index_attachments(mod_api::AttachmentHolder::BlockEntity(entity));
    }

    /// The block's loaded resident, which holds the node its window handler answers from.
    fn resident(part: &Part, host: &mut TestHost, entity: BlockEntityRef) -> Arc<Resident> {
        bind(host, entity);
        part.read(host, entity)
            .expect("the block has a loaded resident")
    }

    fn select(
        part: &Part,
        host: &mut TestHost,
        entity: BlockEntityRef,
        identity: &FrequencyIdentity,
    ) {
        resident(part, host, entity)
            .node
            .frequency
            .set_frequency_from_data(host, FrequencyType::Inventory, identity, Some(OWNER));
    }

    fn selection(
        part: &Part,
        host: &mut TestHost,
        entity: BlockEntityRef,
    ) -> Option<FrequencyIdentity> {
        resident(part, host, entity).node.identity()
    }

    #[test]
    fn a_reopened_entangloporter_keeps_its_network_and_shares_its_buffer() {
        // Each entangloporter saves its own frequency (`frequencyComponent.write`) and nothing
        // of the network's stock (`persists` is false for every container,
        // TileEntityQuantumEntangloporter.java:164–167); the network's buffer belongs to the
        // frequency. Two blocks reopened on one frequency hand out that one buffer again
        // (TileEntityQuantumEntangloporter.java:79–94).
        let key = Arc::new(Mutex::new(None));
        let entries = || {
            vec![mod_api::ModEntry::new(
                "mekanism",
                Box::new(Fixture(key.clone())),
            )]
        };
        mod_api::testing::with_mods(entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            mod_api::__private::resolve_block_entity_types([ID], |id| (id == ID).then_some(()))
                .unwrap();
            // The item table is the process's: the shared list resolves every test's items.
            let mut host = TestHost::default();
            crate::test_items::resolve(&mut host.fake);
            // This install's block keys and hook dispatch tables name the test's Parts: the Part
            // is the entangloporter block's and its block item's. `MachineParts::request`, which
            // builds the block Part's tile model, also requests the bounding block every
            // machine's extra cells are made of, so the keys cover that block too.
            mekanism_test_host::resolve_block_parts(
                &[
                    ID,
                    mekanism_blocks::content::blocktype::parts::BOUNDING_BLOCK,
                ],
                &[ID],
            );
            let (key, part) = key.lock().unwrap().take().expect("the registered Part");
            let state = mod_api::__private::block_state_from_ordinal(key, 0);
            // The frequency manager writes the network's buffer into the open world's folder.
            let world_dir =
                std::env::temp_dir().join(format!("p20-entangloporter-{}", std::process::id()));
            std::fs::create_dir_all(&world_dir).expect("a scratch world folder");
            host.world_dir = Some(world_dir.clone());
            host.block_entity_templates.insert(key, ID);
            // Looking north: the front is north and outputs, the back is south and inputs.
            host.state_properties
                .entry(state)
                .or_default()
                .insert("facing".into(), "north".into());
            manager::server_load(&host);
            assert!(mekanism_teleport::binding::register_frequencies(&host));
            let identity = FrequencyIdentity::named("net", SecurityModeName::Public, Some(OWNER))
                .expect("a valid identity");
            let empty = Compound::new();
            let (a, b) = ([0, 64, 0], [1, 64, 0]);
            let (level, first_a) = install(&mut host, &part, state, a, &empty);
            let (_, first_b) = install(&mut host, &part, state, b, &empty);
            select(&part, &mut host, first_a, &identity);
            select(&part, &mut host, first_b, &identity);
            assert_eq!(selection(&part, &mut host, first_a), Some(identity.clone()));

            // Each block saves its own selection; the stock stays with the network.
            bind(&mut host, first_a);
            let mut saved_a = Compound::new();
            mod_api::dispatch_block_entity_save_additional(
                &host.level_host(),
                first_a.kind(&host.fake).unwrap(),
                first_a,
                a,
                level,
                &mut saved_a,
            );
            bind(&mut host, first_b);
            // The save hook reads the block's resident through the level it is given, so it is
            // saved through the level that lends Part state, as the game's does.
            // TileComponentFrequency.java:251–252, 331–347: the component's own compound
            // (`SerializationConstants.COMPONENT_FREQUENCY`) holds each selected type's identity
            // under the type's name.
            let component = saved_a.get(&mod_api::JavaString::from(
                mekanism_api::serialization_constants::COMPONENT_FREQUENCY,
            ));
            assert_eq!(
                component.and_then(|component| match component {
                    mod_api::Tag::Compound(fields) => {
                        fields.get(&mod_api::JavaString::from(FrequencyType::Inventory.name()))
                    }
                    _ => None,
                }),
                Some(&identity.to_tag()),
                "the block saves its selection; the saved compound's keys are {:?}",
                saved_a.keys().collect::<Vec<_>>()
            );
            let mut saved_b = Compound::new();
            mod_api::dispatch_block_entity_save_additional(
                &host.level_host(),
                first_b.kind(&host.fake).unwrap(),
                first_b,
                b,
                level,
                &mut saved_b,
            );

            // Reopen: the chunk unloads and loads the saved data into new block entities.
            part.unload(first_a);
            part.unload(first_b);
            first_a.remove(&mut host).unwrap();
            first_b.remove(&mut host).unwrap();
            host.fake.level.block_entity(a).of_type(ID);
            host.fake.level.block_entity(b).of_type(ID);
            let again_a = host.block_entity(level, a).unwrap();
            let again_b = host.block_entity(level, b).unwrap();
            assert_ne!(again_a, first_a);
            // TileComponentFrequency.java:313–326 reads each saved identity back, and the
            // lookup keeps the frequency itself (`FrequencyLookup.java:122`): unloading a block
            // does not remove the network from its manager.
            let held = access::with_frequency(&identity, |frequency| {
                mekanism_security::frequency::Frequency::base(frequency).identity()
            });
            assert_eq!(
                held,
                Some(Some(identity.clone())),
                "the manager still holds the network"
            );
            bind(&mut host, again_a);
            assert!(part.load(&mut host, level, again_a, a, &saved_a).is_some());
            assert_eq!(
                selection(&part, &mut host, again_a),
                Some(identity.clone()),
                "the first reopened block has its selection as soon as it loads"
            );
            bind(&mut host, again_b);
            assert!(part.load(&mut host, level, again_b, b, &saved_b).is_some());
            assert_eq!(
                selection(&part, &mut host, again_b),
                Some(identity.clone()),
                "the second reopened block has its selection"
            );
            assert_eq!(
                selection(&part, &mut host, again_a),
                Some(identity.clone()),
                "loading the second block leaves the first one's selection"
            );

            // An item put into the first block's back comes out of the second block's front.
            let id = Identifier::parse("minecraft:dirt").unwrap();
            let dirt = ItemResource::of(
                &ItemStack::new(host.fake.item_key(&id).unwrap(), 1).expect("a stack of one"),
            );
            let back = level
                .capability(&mut host, &mod_api::ITEMS, a, Some(Direction::South))
                .expect("the back offers items");
            let front = level
                .capability(&mut host, &mod_api::ITEMS, b, Some(Direction::North))
                .expect("the front offers items");
            assert_eq!(
                host.transaction(|host: &mut dyn ServerHost, tx| {
                    front.extract_at(host, tx, 0, &dirt, 1)
                }),
                Ok(0),
                "the reopened network starts empty"
            );
            assert_eq!(
                host.transaction(|host: &mut dyn ServerHost, tx| {
                    back.insert_at(host, tx, 0, &dirt, 3)
                }),
                Ok(3)
            );
            assert_eq!(front.amount(&mut host, 0), 3);
            // One network, one record: the buffer is saved once for both blocks.
            assert_eq!(manager::save_dirty(&host), 1);
            manager::reset();
            std::fs::remove_dir_all(&world_dir).expect("the scratch world folder goes away");
        });
    }
}
