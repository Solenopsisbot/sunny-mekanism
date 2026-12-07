// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The teleporter block (`MekanismBlocks.java:421-427`) and its resident.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `MekanismBlocks.TELEPORTER` | [`BLOCK`], the declared `Machine` type, and [`register_blocks`] |
//! | `MekanismTileEntityTypes.TELEPORTER` (`:395-398`) | [`register`]: one block entity type, `serverTicker` only |
//! | `MekanismContainerTypes.TELEPORTER` (`:141`) | [`MENU`], over the committed `teleporter.json` |
//! | `TileEntityTeleporter` | `mekanism_teleport::teleporter::TeleporterTile` (package P19) |
//! | `EnergyInventorySlot.fillOrConvert(…, 153, 7)` | the resident's charging slot, in the menu's handler 0 |
//!
//! The tile's behaviour — the frame, the opening, the four `canTeleport` outcomes and the trip —
//! is the teleporter crate's (`PORTING.md` there). This file is the block: the declaration, the
//! block entity type, the attachment, the energy and security capabilities, the menu's storage
//! and the tick forwarding.
//!
//! # The container
//!
//! Java's teleporter container is `MekanismTileContainer.addSlots`' upgrade window followed by
//! `getInitialInventory`: two upgrade slots, then the one energy slot. The committed
//! `teleporter.json` is three slots and nine data values, which is why [`LAYOUT`]'s first two
//! positions are the upgrade component's and only handler 0 is the tile's own.
//!
//! # What is left
//!
//! The chunk loader (`IChunkLoader`/`TileComponentChunkLoader`) is package P24's ticket seam, and
//! the teleporter screen belongs to another package (`menus.rs` lists `teleporter` among
//! `ELSEWHERE`), so the frequency payloads P29 is changing are not tracked here; the tenant's
//! screen owner adds them through `track_for_player` when it lands. `writeReducedUpdatedTag`'s
//! colour is written by the resident but the engine has no block-entity update-tag hook to send
//! it, and the in-game trip belongs to P73. `docs/gaps/port-p19.md` carries the rows.

use crate::{
    ReportError as _,
    content::{
        self, MachineMenu,
        storage::{self, MachineStorageLayout},
    },
};
use mekanism_api::energy::EnergyHandlerAdapter;
use mekanism_blocks::content::blocktype::{BlockType, parts};
use mekanism_helpers::transaction::LastEnergyTracker;
use mekanism_inventory::slot::EnergyConversions;
use mekanism_machines::base::Recipes;
use mekanism_machines::conversions::EnergyConversionTable;
use mekanism_registration::{BlockEntityRegister, BlockRegister};
use mekanism_teleport::teleporter::part::{TeleporterTick, TeleporterTile};
use mekanism_tile::component::MachineUpgrades;
use mekanism_tile::gui_interaction::{self, InteractionOutcome, ordinal};
use mod_api::{
    AttachmentDescriptor, AttachmentKey, BlockEntityPartState, BlockEntityRef, Compound,
    EnergyHandler, Host, LevelHost, LevelRef, Overanswered, Registrar, ServerHost,
    TransactionContext, TransactionError,
};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicI64, Ordering},
    },
};

/// The teleporter's block id: its block, block entity type and menu (`IHasTileEntity`'s rule).
pub const ID: &str = "mekanism:teleporter";

/// `MekanismContainerTypes.TELEPORTER` over the committed `teleporter.json`: the two upgrade
/// slots, then the energy slot (handler 0), with nine synced values.
pub static MENU: MachineMenu = MachineMenu {
    block: ID,
    slots: 3,
    inputs: &[0],
    outputs: &[0],
};

/// `MekanismTileContainer.addSlots` (two upgrade positions) then `getInitialInventory` (handler 0
/// is the energy slot). A fill-or-convert energy slot both inserts and lets an item out, so it is
/// listed as an input and an output (`EnergyInventorySlot.java:32-35`).
static LAYOUT: MachineStorageLayout = MachineStorageLayout::new(&[None, None, Some(0)], &[0], &[0]);

/// The teleporter's block type, from `mekanism-blocks`' declared table
/// (`MekanismBlockTypes.TELEPORTER`).
fn block_type() -> Option<&'static BlockType> {
    let block = mekanism_blocks::block_type(ID);
    if block.is_none() {
        log::error!("{} {ID} has no declared block type", crate::LOG_TAG);
    }
    block
}

/// `MekanismBlocks.TELEPORTER`: a `BlockTile` copying the machine template, its item a
/// `MekanismBlockItem` with the security, redstone, upgrade and description components the type
/// derives.
pub fn register_blocks(event: &mut mod_api::BlocksEvent<'_>) {
    let Some(block) = block_type() else {
        return;
    };
    if let Err(error) = BlockRegister::new(event).register_mek(
        block.entry(),
        content::MACHINE_TEMPLATE,
        &block.item_defaults(),
        |declaration| block.declare(declaration),
    ) {
        log::error!("declaring {ID}: {error:?}");
    }
}

/// One teleporter's block entity value: the resident, the last-received-energy tracker the menu
/// reads and the game time it is keyed to.
struct Resident {
    tile: Arc<TeleporterTile>,
    received: Arc<LastEnergyTracker>,
    time: Arc<AtomicI64>,
}
type State = Option<Arc<Resident>>;

#[derive(Clone)]
struct Part {
    key: AttachmentKey<State>,
    /// The residents by block entity: `set_removed` may have lost its attachment view, so the
    /// departing generation is retired through the handle it loaded under.
    loaded: Arc<Mutex<HashMap<BlockEntityRef, Weak<Resident>>>>,
    conversions: Arc<dyn EnergyConversions>,
    capacity: Arc<dyn Fn() -> i64 + Send + Sync>,
}

/// `MekanismTileEntityTypes.TELEPORTER`: the type, its block, its Part, the container and the
/// energy and security capabilities.
pub fn register(registrar: &mut dyn Registrar) {
    let Some(key) = registrar
        .register_attachment_type(AttachmentDescriptor::new(ID, || None))
        .reported("register teleporter attachment")
    else {
        return;
    };
    if let Err(error) = declare(key, registrar) {
        log::error!("mekanism: registering the teleporter: {error:?}");
    }
}

fn declare(key: AttachmentKey<State>, registrar: &mut dyn Registrar) -> Result<Part, String> {
    let block = block_type().ok_or_else(|| format!("{ID} has no declared block type"))?;
    let capacity = block
        .get::<mekanism_blocks::attribute::types::AttributeEnergyStorage>()
        .map(|storage| Arc::clone(&storage.energy_storage))
        .ok_or_else(|| format!("{ID} declares no energy storage"))?;
    let part = Part {
        key,
        loaded: Arc::default(),
        conversions: Arc::new(EnergyConversionTable::new(Recipes::installed())),
        capacity,
    };
    let block_key = registrar.block_key(ID);
    let model = parts::machine_part(
        block,
        &parts::MachineParts::request(registrar),
        Arc::new(part.clone()),
    );
    registrar.block_part(block_key, model);
    let item = registrar.item_key(ID);
    registrar.item_part(item, part.clone());
    let tile = BlockEntityRegister::for_block(registrar, block.entry())
        .server_ticker_only()
        .part_with_state(part.clone())
        .build()
        .map_err(|error| format!("{error:?}"))?;
    storage::declare_container(registrar, &MENU, LAYOUT);
    let kind = tile.key();

    let energy = part.clone();
    registrar.block_entity_capability(
        &mod_api::ENERGY,
        &kind,
        move |level, _at, _state, entity, offer| {
            let Some(resident) = energy.read_in(level, entity) else {
                return;
            };
            offer.offer(|| {
                Box::new(Received {
                    adapter: EnergyHandlerAdapter::external(resident.tile.energy().clone()),
                    received: Arc::clone(&resident.received),
                })
            });
        },
    );
    let owner = part.clone();
    registrar.block_entity_capability(
        &mekanism_api::security::BLOCK_OWNER,
        &kind,
        move |level, _, _, entity, offer| {
            if let Some(resident) = owner.read_in(level, entity) {
                offer.offer(|| Box::new(Security(resident)));
            }
        },
    );
    let secured = part.clone();
    registrar.block_entity_capability(
        &mekanism_api::security::BLOCK_SECURITY,
        &kind,
        move |level, _, _, entity, offer| {
            if let Some(resident) = secured.read_in(level, entity) {
                offer.offer(|| Box::new(Security(resident)));
            }
        },
    );
    Ok(part)
}

/// The energy capability: the resident's buffer, with the accepted energy recorded into the
/// last-received tracker the menu reads (`EnergyHandlerManager.TrackingEnergyHandler`).
struct Received {
    adapter: EnergyHandlerAdapter<mekanism_capabilities::energy::BasicEnergyContainer>,
    received: Arc<LastEnergyTracker>,
}

impl EnergyHandler for Received {
    fn amount(&self, host: &mut dyn ServerHost) -> u64 {
        self.adapter.amount(host)
    }
    fn capacity(&self, host: &mut dyn ServerHost) -> u64 {
        self.adapter.capacity(host)
    }
    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        let moved = self.adapter.insert(host, tx, amount)?;
        if moved > 0 {
            self.received
                .received(i64::from(moved), host, tx)
                .map_err(|_| TransactionError::InvalidContext)?;
        }
        Ok(moved)
    }
    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        self.adapter.extract(host, tx, amount)
    }
}

/// The security and owner capabilities (`TileComponentSecurity`).
struct Security(Arc<Resident>);

impl mekanism_api::security::OwnerObject for Security {
    fn owner_uuid(&self, _: &dyn Host) -> Option<u128> {
        self.0.tile.security().component.owner_uuid()
    }
    fn owner_name(&self, _: &dyn Host) -> Option<String> {
        self.0.tile.security().component.owner_name()
    }
    fn set_owner_uuid(
        &self,
        host: &mut dyn ServerHost,
        owner: Option<u128>,
        _: Option<&TransactionContext>,
    ) {
        self.0.tile.security().component.set_owner_uuid(host, owner);
    }
}

impl mekanism_api::security::SecurityObject for Security {
    fn security_mode(&self, _: &dyn Host) -> mekanism_api::security::SecurityMode {
        self.0.tile.security().component.mode()
    }
    fn set_security_mode(
        &self,
        _: &mut dyn ServerHost,
        mode: mekanism_api::security::SecurityMode,
        _: Option<&TransactionContext>,
    ) {
        self.0.tile.security().component.set_mode(mode);
    }
}

/// The GUI payloads the tile answers: the frequency component (for `PacketSetTileFrequency`) and
/// the base tile's redstone stepping.
struct Gui(Arc<Resident>);

impl gui_interaction::GuiInteraction for Gui {
    fn consume(
        &self,
        _host: &mut dyn ServerHost,
        interaction: u16,
        _extra: i32,
    ) -> InteractionOutcome {
        match interaction {
            ordinal::NEXT_REDSTONE_CONTROL => {
                self.0.tile.step_redstone_control(true);
                InteractionOutcome::Handled
            }
            ordinal::PREVIOUS_REDSTONE_CONTROL => {
                self.0.tile.step_redstone_control(false);
                InteractionOutcome::Handled
            }
            _ => InteractionOutcome::Ignored,
        }
    }

    fn frequency(&self) -> Option<&mekanism_tile::component::frequency::TileComponentFrequency> {
        Some(self.0.tile.frequency())
    }

    fn mark_for_save(&self) {}
}

impl Part {
    fn read_in(&self, level: &dyn LevelHost, entity: BlockEntityRef) -> State {
        self.state_existing_in(level, entity, |state| state.cloned().flatten())
            .reported("read teleporter")
            .flatten()
    }
    fn read(&self, host: &dyn Host, entity: BlockEntityRef) -> State {
        self.state_existing(host, entity, |state| state.cloned().flatten())
            .reported("read teleporter")
            .flatten()
    }
    fn load(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        entity: BlockEntityRef,
        pos: [i32; 3],
        tag: &Compound,
        contents: &[Option<mod_api::ItemStack>],
    ) -> State {
        if let Some(resident) = self.read(host, entity) {
            return Some(resident);
        }
        let capacity = Arc::clone(&self.capacity);
        let energy = mekanism_capabilities::energy::VariableCapacityEnergyContainer::input(
            move || capacity(),
            None,
        )
        .reported("teleporter energy buffer")?;
        let upgrades = block_type().and_then(MachineUpgrades::new).map(Arc::new);
        let tile = Arc::new(TeleporterTile::new(
            host,
            level,
            entity,
            pos,
            tag,
            energy,
            Arc::clone(&self.conversions),
            upgrades,
        )?);
        let time = Arc::new(AtomicI64::new(0));
        let clock = Arc::clone(&time);
        let resident = Arc::new(Resident {
            received: LastEnergyTracker::new(move || clock.load(Ordering::Acquire)),
            tile,
            time,
        });
        self.edit_state(host, entity, |_, _, state| {
            *state = Some(Arc::clone(&resident))
        })
        .reported("install teleporter")?;
        let upgrades = resident
            .tile
            .upgrades()
            .map(|upgrades| upgrades.component().as_ref().clone());
        if !storage::register_machine(
            entity,
            LAYOUT,
            vec![resident.tile.energy_slot().base().clone()],
            contents,
            upgrades,
        ) {
            log::error!("invalid teleporter storage layout");
        }
        self.loaded
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(entity, Arc::downgrade(&resident));
        gui_interaction::install(entity, Arc::new(Gui(Arc::clone(&resident))));
        Some(resident)
    }
    fn unload(&self, host: Option<&mut dyn ServerHost>, entity: BlockEntityRef) {
        if let Some(resident) = self
            .loaded
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(&entity)
            .and_then(|resident| resident.upgrade())
        {
            match host {
                Some(host) => resident.tile.unload(host),
                None => resident.tile.retire(),
            }
        }
        gui_interaction::remove(entity);
        storage::remove_machine(entity);
    }
}

#[mod_api::sunrise_part]
impl mod_api::BlockPart for Part {}

#[mod_api::sunrise_part]
impl mod_api::ItemPart for Part {
    /// `TileComponentFrequency.applyImplicitComponents`: a placed teleporter takes the frequency
    /// component its block item carries, and `TileComponentSecurity.applyPlacement` claims the
    /// owner.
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
        let contents = vec![None; LAYOUT.container_slots()];
        if let Some(resident) = self.load(host, event.level, entity, event.pos, &tag, &contents) {
            resident.tile.security().component.apply_placement(
                host,
                event.stack,
                event.placer.map(|player| player.uuid()),
            );
            if let Some(identity) = event
                .stack
                .get(&mekanism_components::registry::descriptors::TELEPORTER_FREQUENCY)
                .and_then(|frequency| frequency.identity)
            {
                resident.tile.select(host, &identity);
            }
        }
    }
}

impl BlockEntityPartState for Part {
    type Data = State;
    fn state_key(&self) -> &AttachmentKey<State> {
        &self.key
    }
}

#[mod_api::sunrise_part]
impl mod_api::BlockEntityPart for Part {
    fn block_entity_on_load(&self, event: &mut mod_api::BlockEntityOnLoadEvent<'_>) {
        let mod_api::BlockEntitySideScope::Server(scope) = &mut event.subject else {
            return;
        };
        let Some((level, entity, pos, tag, contents)) = scope.with_view(|view| {
            let count = view.item_slots();
            let contents: Vec<Option<mod_api::ItemStack>> = (0..count as u32)
                .map(|slot| view.item_slot(slot).and_then(|stack| stack.to_owned()))
                .collect();
            (
                view.level(),
                view.handle(),
                view.position(),
                view.nbt().clone(),
                contents,
            )
        }) else {
            return;
        };
        if let Some(resident) = self.load(scope.host(), level, entity, pos, &tag, &contents) {
            // `TileEntityMekanism.addContainerTrackers`: the teleporter's nine values are the
            // security mode, three redstone words, last-received and stored energy (two each) and
            // the status.
            let words = resident.tile.peek_words();
            let slots = teleporter_data(words, &resident);
            // `set_data_slots` returns `false` on a no-op (unchanged values), and `None` when
            // the load has no view to write.
            match scope.with_view(|mut view| view.set_data_slots(&slots)) {
                Some(_) => {}
                None => log::warn!("teleporter load has no view for its menu data slots"),
            }
        }
    }

    fn block_entity_tick(&self, event: &mut mod_api::BlockEntityTickEvent<'_>) {
        let Some((level, entity, pos)) = event
            .subject
            .with_view(|view| (view.level(), view.handle(), view.position()))
        else {
            return;
        };
        let host = event.subject.host();
        let Some(resident) = self.read(host, entity) else {
            return;
        };
        let Some(time) = level.game_time(host) else {
            return;
        };
        resident.time.store(time, Ordering::Release);
        let powered = level.has_neighbor_signal(host, pos);
        let (words, needs_update) = resident.tile.tick(host, level, pos, powered);
        resident.received.check_tick_changed();
        if needs_update
            && let Err(error) =
                mekanism_util::world::notify_loaded_neighbors_of_tile_change(host, level, pos)
        {
            log::error!("notifying teleporter neighbours: {error:?}");
        }
        if resident.tile.take_dirty()
            && let Err(error) = entity.set_changed(host)
        {
            log::error!("marking teleporter changed: {error:?}");
        }
        let slots = teleporter_data(words, &resident);
        // `set_data_slots` returns `false` when the menu data is unchanged and `None` on a missing
        // view.
        match event
            .subject
            .with_view(|mut view| view.set_data_slots(&slots))
        {
            Some(_) => {}
            None => log::warn!("teleporter tick has no view for its menu data slots"),
        }
    }

    fn block_entity_save_additional(
        &self,
        host: &dyn LevelHost,
        event: &mut mod_api::BlockEntitySaveAdditionalEvent<'_>,
    ) {
        if host.block_entity(event.pos) == Some(event.entity)
            && let Some(resident) = self.read_in(host, event.entity)
        {
            resident.tile.save(host, event.tag);
        }
    }

    fn set_removed(
        &self,
        _: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::SetRemovedEvent,
    ) {
        // The hook's host is the level's, not a `ServerHost`, so the frequency manager cannot be
        // told here; the network view skips a coordinate whose teleporter is no longer resident.
        self.unload(None, event.block_entity);
    }

    fn on_chunk_unloaded(
        &self,
        host: mod_api::HostSide<'_>,
        event: &mut mod_api::OnChunkUnloadedEvent<'_>,
    ) {
        if let mod_api::HostSide::Server(host) = host {
            self.unload(Some(host), event.block_entity);
        }
    }
}

fn teleporter_data(words: TeleporterTick, resident: &Resident) -> Vec<i32> {
    let mut slots = vec![words.security_mode];
    slots.extend(words.redstone);
    slots.extend(mekanism_menus::sync::split_long(
        resident.received.last_energy_received(),
    ));
    slots.extend(mekanism_menus::sync::split_long(words.energy));
    slots.push(words.status.ordinal() as i32);
    slots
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
            .reported("open teleporter")
            .is_some()
        {
            InteractionResult::Consume
        } else {
            InteractionResult::Fail
        }
    }

    /// `supportsComparator` (the `Machine` type's `AttributeComparator`).
    fn supports_comparator(&self) -> bool {
        true
    }

    /// `getRedstoneLevel`: full signal while the portal is ready (`:692-695`).
    fn comparator_output(&self, level: &dyn LevelHost, pos: [i32; 3]) -> Option<i32> {
        let entity = level.block_entity(pos)?;
        let resident = self.read_in(level, entity)?;
        Some(if resident.tile.status().is_ready() {
            mekanism_teleport::teleporter::SIGNAL_MAX
        } else {
            0
        })
    }
}

/// `MekanismContainerTypes.TELEPORTER`'s storage: the two upgrade window positions are provided
/// by the upgrade component and the energy slot is the engine container's own handler 0.
pub fn back_open_menu(
    host: &mut dyn ServerHost,
    event: &mut mod_api::PlayerContainerOpenEvent<'_>,
) {
    if event.menu_type != ID {
        return;
    }
    LAYOUT.back_open_menu(host, event);
}
