// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The logistical sorter (`TileEntityLogisticalSorter`, declared at `MekanismBlocks.java:447`):
//! the family row that makes the block a machine, and the value its block entity keeps.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityLogisticalSorter` | [`SorterTile`], over the transporter's `Sorter` |
//! | `MekanismContainerTypes.java:171` (`.custom(…).offset(50, 88)`) | [`MENU`], over the committed `logistical_sorter.json` |
//! | `PacketGuiInteract`'s four sorter arms (`:152-159`, `:301-314`) | [`GuiArms`] on the tile |
//! | `addContainerTrackers` (`:378-384`) | [`MachineTile::track_container`], through [`sorter_menu_plan`] |
//! | `GuiLogisticalSorter` | `mekanism_machine_screens::sorter` |
//!
//! **The tick** is P8's: `TileEntityMekanism.onUpdateServer` (`:114-159`) steps the sorter's
//! cooldown and, while the redstone mode lets it run, moves one filter's worth of items from the
//! inventory behind the block to the inventory or transporter in front of it
//! (`mekanism_transmitter_blocks::logistical::tick_sorter`). The two sided capability caches are
//! not `Send`, so they live in a thread-local map on the level thread that ticks the block
//! entity ([`retire`] drops a departed resident's pair, [`clear`] the server's) and never on the
//! value, which the engine may move between threads.
//!
//! **The menu** is the block's own: the committed file's three positions are the two upgrade
//! slots and a third the engine keeps, since Java's internal slot makes no container slot
//! (`InternalInventorySlot.java:19-23`), and no side reaches them (`MenuContainer::Closed`: the
//! internal slot is `internalOnly`, `:16`).

use crate::content::{MachineFamily, MachineMenu, MachineTile, MenuContainer};
use mekanism_content::filter::FilterManager;
use mekanism_machine_screens::sorter::{
    FILTERS_PAYLOAD, logistical_sorter_elements, sorter_menu_plan,
};
use mekanism_network::filter::{FilterValue, filter_values};
use mekanism_network::to_server::gui::GuiInteraction;
use mekanism_screens::screen::registry::ScreenElements;
use mekanism_tile::active::DEFAULT_BLOCK_DEACTIVATION_DELAY;
use mekanism_tile::component::upgrade::{MachineUpgrades, TileComponentUpgrade};
use mekanism_tile::facts::TileFacts;
use mekanism_tile::gui_interaction::{GuiArms, InteractionOutcome};
use mekanism_tile::menu_data::{BaseValues, MenuScalar, TrackedList, track};
use mekanism_tile::state::SharedState;
use mekanism_tile::tick::TileTick;
use mekanism_transporter::sorter::{Sorter, SorterConnections};
use mekanism_util::transporter::read_color;
use mod_api::{
    BlockEntityRef, BlockState, Compound, Direction, Host, ItemIdLookup, LevelHost, LevelRef,
    ServerHost,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The sorter's block, which is also its block entity type's id and its menu type's name
/// (`IHasTileEntity`'s one-type-per-block rule).
pub const ID: &str = "mekanism:logistical_sorter";

/// `MekanismContainerTypes.LOGISTICAL_SORTER` over the committed `logistical_sorter.json`:
/// two upgrade-window positions (`None` -> `MACHINE_SLOT_PROVIDER`) followed by the sorter's one
/// internal slot (`Some(0)`), closed on every external face.
pub static MENU: MachineMenu = MachineMenu {
    block: ID,
    slots: 3,
    inputs: &[],
    outputs: &[],
};

const CLOSED_FACES: [crate::content::storage::MachineItemFace; 6] =
    [crate::content::storage::MachineItemFace::CLOSED; 6];

static LAYOUT: crate::content::storage::MachineStorageLayout =
    crate::content::storage::MachineStorageLayout::new(&[None, None, Some(0)], &[], &[])
        .with_faces(&CLOSED_FACES);

/// The sorter's row of the content family table ([`crate::content::FAMILIES`]).
pub struct Family;

impl MachineFamily for Family {
    fn menus(&self) -> &'static [MachineMenu] {
        std::slice::from_ref(&MENU)
    }

    fn storage_layout(&self, block: &str) -> Option<crate::content::storage::MachineStorageLayout> {
        (block == ID).then_some(LAYOUT)
    }

    /// `MekContainerHelper.forSide(...).addContainer(InternalInventorySlot.create(listener),
    /// RelativeSide.FRONT)` (`TileEntityLogisticalSorter.java:100-105`): the one slot is
    /// internal, so no side reaches the container.
    fn menu_container(&self, _menu: &MachineMenu) -> MenuContainer {
        MenuContainer::Closed
    }

    /// The tile tracks its list ([`SorterTile::track_container`]): the file's `data_slots` is
    /// the list's width, which the agreement test in [`crate::content::menus`] compares. Java's
    /// ninth property is the security mode (`TileComponentSecurity.trackForMainContainer`), which
    /// no family tracks, and the filter list is a payload: a property and no slot.
    fn tracked_slots(&self, _menu: &str) -> Option<i32> {
        Some(sorter_menu_plan().width())
    }

    /// The elements of `GuiLogisticalSorter` and `GuiFilterHolder`
    /// (`mekanism_machine_screens::sorter`), built from the menu's values.
    fn elements(&self, menu: &str) -> Option<ScreenElements> {
        (menu == ID).then(|| logistical_sorter_elements(sorter_menu_plan()))
    }

    /// The sorter of the one block this family drives, over its saved compound
    /// (`loadAdditional`), or `None` for any other block.
    fn machine_value(
        &self,
        host: &mut dyn ServerHost,
        block_id: &str,
        _pos: [i32; 3],
        saved: Option<&Compound>,
    ) -> Option<Box<dyn MachineTile>> {
        if block_id != ID {
            return None;
        }
        let block_type = mekanism_blocks::block_type(ID)?;
        let mut tile = SorterTile::new(block_type);
        if let Some(tag) = saved {
            tile.load(host, tag);
        }
        Some(Box::new(tile))
    }
}

/// One logistical sorter block entity's value: the transporter's sorter (its filter list and
/// settings), the base tile's state and the upgrade component.
pub struct SorterTile {
    /// The filter list and the four settings, with the transfer itself (`Sorter`).
    pub sorter: Sorter,
    /// Whether the filter list moved since the menu's payload was last built: the manager's
    /// `markForSave` sets it, and the next tick rebuilds the payload (a read that needs a host).
    filters_dirty: Arc<AtomicBool>,
    /// The filter list as the menu's `filters` payload carries it (`addContainerTrackers`).
    filters_payload: Vec<FilterValue>,
    /// The upgrade component (`TileComponentUpgrade`), `None` for a block type without
    /// `AttributeUpgradeSupport`: the sorter's allows the muffling upgrade only.
    upgrades: Option<Arc<MachineUpgrades>>,
    /// The block type's support flags (`setSupportedTypes`).
    facts: TileFacts,
    /// The block type's attributes, for the facing read and the active state.
    attributes: &'static mekanism_blocks::AttributeSet,
    /// The tile's live state (`currentActive`, the redstone mode).
    state: SharedState,
    /// `TileEntityLogisticalSorter.java:100-105`: internal-only slot backing menu position 2.
    internal_slot: Arc<mekanism_inventory::slot::BasicInventorySlot>,
}

impl SorterTile {
    /// `TileEntityLogisticalSorter`'s constructor: an empty filter list, no settings set, the
    /// upgrade component and the block type's facts.
    fn new(block_type: &'static mekanism_blocks::content::blocktype::BlockType) -> Self {
        let filters_dirty = Arc::new(AtomicBool::new(false));
        let marked = Arc::clone(&filters_dirty);
        let sorter = Sorter::new(Box::new(move || marked.store(true, Ordering::Relaxed)));
        Self {
            sorter,
            filters_dirty,
            filters_payload: Vec::new(),
            upgrades: MachineUpgrades::new(block_type).map(Arc::new),
            facts: TileFacts::of(block_type, true),
            attributes: block_type.attributes(),
            state: SharedState::empty(),
            internal_slot: mekanism_inventory::slot::BasicInventorySlot::at(None, 0, 0),
        }
    }

    /// The filter list as the menu's payload carries it, rebuilt when the list moved since the
    /// last build (`SyncableStreamCodec`'s getter half, which Java calls from the tick after
    /// `markForSave`).
    fn refresh_filters_payload(&mut self, host: &dyn Host) -> Result<(), String> {
        if !self.filters_dirty.swap(false, Ordering::Relaxed) {
            return Ok(());
        }
        let values = filter_values(host, &self.sorter.lock_filters());
        match values {
            Ok(values) => self.filters_payload = values,
            Err(error) => {
                // The next tick tries again (`TileEntityOredictionificator`'s retry).
                self.filters_dirty.store(true, Ordering::Relaxed);
                return Err(error);
            }
        }
        Ok(())
    }

    /// `writeSustainedData` (`:307-314`) and `saveAdditional` (`:162-165`) over the state: the
    /// base tile's keys, the sorter's settings, its filter list and its round-robin target.
    fn save_with(&self, lookup: &(impl ItemIdLookup + ?Sized), tag: &mut Compound) {
        self.state.lock().write(self.facts, tag);
        self.sorter.save(lookup, tag);
        if let Some(component) = &self.upgrades {
            component.save_with_host(lookup, tag);
        }
    }

    /// `loadAdditional` (`:168-171`) and `readSustainedData` (`:317-324`).
    fn load_from(&mut self, host: &mut dyn ServerHost, tag: &Compound) {
        self.state.lock().read(self.facts, tag);
        self.sorter.load(&*host, tag);
        self.filters_dirty.store(true, Ordering::Relaxed);
        if let Err(error) = self.refresh_filters_payload(&*host) {
            log::error!("mekanism: restoring logistical sorter filter snapshot: {error}");
        }
        if let Some(component) = &self.upgrades {
            component.load_with_host(&*host, tag);
        }
    }
}

impl MachineTile for SorterTile {
    fn facts(&self) -> TileFacts {
        self.facts
    }

    fn state(&self) -> SharedState {
        self.state.clone_handle()
    }

    fn attributes(&self) -> &mekanism_blocks::AttributeSet {
        self.attributes
    }

    /// `onUpdateServer` needs its level, position and block state (the facing), so it runs in
    /// [`TileTick::on_update_server`]; nothing asks for an update packet here.
    fn run(&mut self, _host: &mut dyn ServerHost) -> bool {
        false
    }

    fn tick_server(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        state: BlockState,
    ) -> bool {
        mekanism_tile::tick::run(host, self, level, pos, state)
    }

    /// `getRedstoneLevel`: full signal while a transfer is in flight, none otherwise
    /// (`:353-356`). `getCurrentRedstoneLevel` reads it live (`:361-363`).
    fn redstone_level(&self, _side: Option<Direction>, _back: Direction) -> Option<i32> {
        Some(if self.sorter.active() { 15 } else { 0 })
    }

    fn save(&self, tag: &mut Compound) {
        self.save_with(&RegistryItems, tag);
    }

    fn save_with_host(&self, host: &dyn LevelHost, tag: &mut Compound) {
        self.save_with(host, tag);
    }

    fn load(&mut self, host: &mut dyn ServerHost, tag: &Compound) {
        self.load_from(host, tag);
    }

    /// The values the sorter's menu carries (`TileEntityMekanism.addContainerTrackers`, then
    /// `TileEntityLogisticalSorter.java:378-384`): the base list, the four settings and the
    /// filter list's payload.
    fn track_container(&self, tracked: &mut TrackedList) {
        let mut plan = track(tracked, &self.base_values());
        let sorter = &self.sorter;
        plan.track_machine(tracked, "auto_eject", sorter.auto_eject);
        plan.track_machine(tracked, "round_robin", sorter.round_robin());
        plan.track_machine(tracked, "single_item", sorter.single_item);
        plan.track_machine(tracked, "color", color_index(sorter.color));
        // `filterManager.addContainerTrackers(container)`: the list as its wire filters.
        plan.track_payload_machine::<Vec<FilterValue>>(tracked, FILTERS_PAYLOAD, Vec::new());
        debug_assert_eq!(plan.width(), sorter_menu_plan().width());
        debug_assert_eq!(plan.next_property(), sorter_menu_plan().next_property());
    }

    /// The sorter's own scalar a tracked menu value reads (`SyncableBoolean.create(this::getAutoEject,
    /// …)` and the colour's index).
    fn menu_value(&self, name: &str) -> Option<MenuScalar> {
        let sorter = &self.sorter;
        Some(match name {
            "auto_eject" => MenuScalar::Bool(sorter.auto_eject),
            "round_robin" => MenuScalar::Bool(sorter.round_robin()),
            "single_item" => MenuScalar::Bool(sorter.single_item),
            "color" => MenuScalar::Int(color_index(sorter.color)),
            _ => return None,
        })
    }

    /// The filter list as the menu's payload carries it: memoised at the tick whose list moved,
    /// because building it needs a host and a getter has none.
    fn menu_payload(&self, name: &str) -> Option<Vec<u8>> {
        if name != FILTERS_PAYLOAD {
            return None;
        }
        let mut writer = mod_api::wire::Writer::new();
        writer.put(&self.filters_payload);
        Some(writer.into_bytes())
    }

    /// `IUpgradeTile.getComponent`.
    fn upgrades(&self) -> Option<TileComponentUpgrade> {
        self.upgrades
            .as_ref()
            .map(|component| (**component.component()).clone())
    }

    fn container_slots(&self) -> Vec<Arc<mekanism_inventory::slot::BasicInventorySlot>> {
        vec![Arc::clone(&self.internal_slot)]
    }

    /// `ITileFilterHolder.getFilterManager`: the same handle the sorter reads its filters
    /// through, which is what the filter payloads edit.
    fn filter_manager(&self) -> Option<Arc<Mutex<FilterManager>>> {
        Some(Arc::clone(&self.sorter.filters))
    }

    /// The sorter's four arms, which run before the base tile's.
    fn gui_arms(&mut self) -> Option<&mut dyn GuiArms> {
        Some(self)
    }
}

impl SorterTile {
    /// The base tile's values (`TileEntityMekanism.addContainerTrackers`): the redstone set and
    /// `getActive`. The sorter has no energy container (`MachineBuilder.createMachine` adds
    /// none), so nothing else is tracked.
    fn base_values(&self) -> BaseValues {
        BaseValues::new(self.facts, &self.state)
    }
}

/// `TransporterUtils.getColorIndex(color)`: the ordinal, or `-1` for none.
fn color_index(color: Option<mekanism_api::text::EnumColor>) -> i32 {
    mekanism_util::transporter::get_color_index(color)
}

/// `PacketGuiInteract`'s sorter arms, on the tile the payload reached (`:212-227` for the
/// toggles and `:222-227` for the colour).
impl GuiArms for SorterTile {
    fn consume(
        &mut self,
        _host: &mut dyn ServerHost,
        interaction: u16,
        extra: i32,
    ) -> InteractionOutcome {
        match GuiInteraction::from_tag(u32::from(interaction)) {
            // `sorter.toggleAutoEject()` (`:152-159`).
            GuiInteraction::AutoEjectButton => {
                self.sorter.toggle_auto_eject();
                InteractionOutcome::Handled
            }
            // `IAdvancedTransportEjector.toggleRoundRobin()` (`:301-304`).
            GuiInteraction::RoundRobinButton => {
                self.sorter.toggle_round_robin();
                InteractionOutcome::Handled
            }
            // `sorter.toggleSingleItem()` (`:306-309`).
            GuiInteraction::SingleItemButton => {
                self.sorter.toggle_single_item();
                InteractionOutcome::Handled
            }
            // `sorter.changeColor(TransporterUtils.readColor(extra))` (`:311-314`).
            GuiInteraction::ChangeColor => {
                self.sorter.change_color(read_color(extra));
                InteractionOutcome::Handled
            }
            _ => InteractionOutcome::Ignored,
        }
    }
}

impl TileTick for SorterTile {
    fn facts(&self) -> TileFacts {
        MachineTile::facts(self)
    }

    fn state(&self) -> SharedState {
        MachineTile::state(self)
    }

    fn attributes(&self) -> &mekanism_blocks::AttributeSet {
        MachineTile::attributes(self)
    }

    /// `TileComponentUpgrade.tickServer`, at step 3 of the order. The sorter has no energy rates
    /// to recalculate.
    fn tick_upgrades(&mut self, host: &mut dyn ServerHost, _level: LevelRef, _pos: [i32; 3]) {
        if let Some(component) = &self.upgrades {
            component.tick_server(host);
        }
    }

    /// `onUpdateServer` (`TileEntityLogisticalSorter.java:114-159`): the cooldown and one
    /// transfer while the redstone mode lets the sorter run, then the filter payload and the
    /// active flag the base tick settles into the block state.
    fn on_update_server(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        state: BlockState,
    ) -> bool {
        // `getDirection()`: the block state's facing (`TileEntityMekanism.java:1027-1047` answers
        // NORTH for a block that has none).
        let facing = self
            .attributes
            .facing(&*host, state)
            .unwrap_or(Direction::North);
        let can_function = self
            .state
            .lock()
            .redstone
            .is_redstone_activated(self.facts.supports_redstone);
        let Some(entity) = host.block_entity(level, pos) else {
            return false;
        };
        let outcome = CONNECTIONS.with_borrow_mut(|cells| {
            let connections = cells
                .entry(entity)
                .or_insert_with(|| SorterConnections::new(level, pos, facing));
            connections.set_facing(facing);
            let outcome = mekanism_transmitter_blocks::logistical::tick_sorter(
                host,
                &mut self.sorter,
                connections,
                can_function,
            );
            // The rotation and its destination, for the ejector a stack returning home enters
            // (`getRoundRobin`/`getRoundRobinTarget`).
            connections
                .set_round_robin(self.sorter.round_robin(), self.sorter.round_robin_target());
            outcome
        });
        if let Err(error) = outcome {
            log::error!("mekanism: logistical sorter at {pos:?}: {error:?}");
        }
        // The filter payload is a read that needs a host, so the tick that has one builds it.
        if let Err(error) = self.refresh_filters_payload(&*host) {
            log::error!("mekanism: logistical sorter filter snapshot at {pos:?}: {error}");
        }
        // `setActive(…)`: the flag the tick's own step 7 settles into the block state, on this
        // tick, with the write Java makes at once (`Active::settle`).
        {
            let mut tile = self.state.lock();
            let mut active = tile.active;
            active.request(
                self.sorter.active(),
                self.facts.is_activatable,
                self.facts.has_active_state,
                DEFAULT_BLOCK_DEACTIVATION_DELAY,
            );
            tile.active = active;
        }
        false
    }

    /// `getCurrentRedstoneLevel` reads `getRedstoneLevel` live (`:361-363`); the tile never
    /// marks its comparator dirty (`makesComparatorDirty` is false, `:358-360`).
    fn read_comparator_level(&mut self, _host: &mut dyn ServerHost) -> i32 {
        if self.sorter.active() { 15 } else { 0 }
    }
}

/// Item-id reads for the host-free save: the same published item registry as the level callback.
struct RegistryItems;
impl ItemIdLookup for RegistryItems {}

thread_local! {
    /// Each loaded sorter's pair of sided capability caches, on the level thread that ticks it
    /// (`homeInventory` and `targetInventory`, `TileEntityLogisticalSorter.java:78-81`).
    static CONNECTIONS: RefCell<HashMap<BlockEntityRef, SorterConnections>> =
        RefCell::new(HashMap::new());
}

/// Forgets the connection pair of the sorter `entity`: its block entity left, so its caches name
/// a position whose neighbour may be gone (`invalidateDirectionCaches`'s end of life).
pub fn retire(entity: BlockEntityRef) {
    CONNECTIONS.with_borrow_mut(|cells| {
        cells.remove(&entity);
    });
}

/// Forgets every sorter's connection pair: the server stopped, so no block entity is loaded.
pub fn clear() {
    CONNECTIONS.with_borrow_mut(HashMap::clear);
}

/// The resident sorter at `pos` as the `IAdvancedTransportEjector` a stack returning home enters
/// (`TransporterUtils.java:88-89`, `TransitRequest.java:100-102`).
///
/// The ejector is the sorter's own: its home is the inventory behind it and its rotation is the
/// one its last tick recorded (`TileEntityLogisticalSorter.java:269-282`). A sorter that has not
/// ticked since it loaded has no connection pair yet, so it answers `None`; the stack keeps
/// idling home and enters on a later tick.
pub fn ejector_at(
    host: &dyn Host,
    level: LevelRef,
    pos: [i32; 3],
) -> Option<Box<dyn mekanism_inventory::transit::AdvancedTransportEjector>> {
    let entity = host.block_entity(level, pos)?;
    CONNECTIONS.with_borrow(|cells| {
        cells.get(&entity).map(|connections| {
            Box::new(connections.ejector())
                as Box<dyn mekanism_inventory::transit::AdvancedTransportEjector>
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::machine_value;
    use mekanism_content::filter::FilterKind;
    use mekanism_content::filter::sorter::{SorterFilter, SorterItemStackFilter};
    use mekanism_machine_screens::sorter::SORTER_VALUES;
    use mekanism_test_host::TestHost;
    use mod_api::prelude::{BlockEntitiesHost, ItemsHost};
    use mod_api::testing::FakeHost;
    use mod_api::{ITEMS, ItemResource, ItemStack, Tag};

    const POS: [i32; 3] = [0, 64, 0];
    /// The inventories behind and before a sorter whose block state carries no facing: Java reads
    /// NORTH then (`TileEntityMekanism.java:1027-1047`), so its front is to the north and its
    /// back, `worldPosition.relative(direction.getOpposite())` (`TileEntityLogisticalSorter.java:236-240`),
    /// to the south.
    const BACK: [i32; 3] = [0, 64, 1];
    const FRONT: [i32; 3] = [0, 64, -1];

    /// A host with stone resolved.
    fn host() -> (FakeHost, ItemStack) {
        let mut host = FakeHost::new();
        let stone = mod_api::Identifier::parse("minecraft:stone").unwrap();
        host.registries.resolve_items([stone.clone()]).unwrap();
        let stack = ItemStack::new(host.item_key(&stone).unwrap(), 1).unwrap();
        (host, stack)
    }

    fn sorter_of(host: &mut dyn ServerHost, saved: Option<&Compound>) -> Box<dyn MachineTile> {
        machine_value(host, ID, POS, saved).expect("the sorter builds a machine value")
    }

    /// One of the sorter's arms, as `PacketGuiInteract` carries it.
    fn press(
        tile: &mut Box<dyn MachineTile>,
        interaction: GuiInteraction,
        extra: i32,
    ) -> InteractionOutcome {
        tile.gui_arms().expect("the sorter owns arms").consume(
            &mut FakeHost::new(),
            interaction.tag() as u16,
            extra,
        )
    }

    fn filters(tile: &dyn MachineTile) -> Arc<Mutex<FilterManager>> {
        tile.filter_manager()
            .expect("the sorter keeps a filter list")
    }

    #[test]
    fn the_sorter_family_drives_the_sorter_and_no_other_block() {
        // `MekanismBlocks.java:447` and `MekanismTileEntityTypes.java:300`: one block, whose tile
        // type and menu are named after it (`IHasTileEntity`).
        let block_type = mekanism_blocks::block_type(ID).expect("a declared block type");
        assert_eq!(block_type.tile_type(), Some(ID));
        assert_eq!(MENU.block, ID);
        assert_eq!(Family.menus().len(), 1);
        // `InternalInventorySlot` is internal only: no side reaches the container.
        assert_eq!(Family.menu_container(&MENU), MenuContainer::Closed);
        let (mut host, _) = host();
        assert!(Family.machine_value(&mut host, ID, POS, None).is_some());
        assert!(
            Family
                .machine_value(&mut host, "mekanism:electric_pump", POS, None)
                .is_none()
        );
        assert!(Family.elements(ID).is_some());
    }

    #[test]
    fn the_sorter_menu_tracks_the_base_values_then_its_four_settings() {
        // `TileEntityMekanism.java:932-934` tracks the redstone set (slots 0 to 2), the port
        // adds `getActive` (slot 3), and `TileEntityLogisticalSorter.java:379-383` the three
        // flags and the colour's index (slots 4 to 7). The sorter has no energy container
        // (`MachineBuilder.createMachine` adds none), and its filter list (`:384`) is one
        // payload: a property index and no slot.
        let plan = sorter_menu_plan();
        assert_eq!(plan.width(), 8);
        assert_eq!(plan.next_property(), 9);
        assert_eq!(plan.active, Some(3));
        let names: Vec<&str> = plan.extras.iter().map(|extra| extra.name).collect();
        assert_eq!(names, SORTER_VALUES);
        // The tile's list is the plan's: nine entries, eight slots wide.
        let (mut host, _) = host();
        let tile = sorter_of(&mut host, None);
        let mut tracked = TrackedList::new();
        tile.track_container(&mut tracked);
        assert_eq!(tracked.len(), 9);
        assert_eq!(tracked.next_slot(), 8);
    }

    #[test]
    fn the_sorter_arms_toggle_the_settings_and_step_the_colour() {
        // `TileEntityLogisticalSorter.java:212-227`: each toggle flips its flag, and
        // `changeColor` takes `TransporterUtils.readColor(extra)`; `-1` is no colour
        // (`TransporterUtils.java:30-35`).
        let (mut host, _) = host();
        let mut tile = sorter_of(&mut host, None);
        assert_eq!(
            tile.menu_value("single_item"),
            Some(MenuScalar::Bool(false))
        );
        assert_eq!(
            press(&mut tile, GuiInteraction::SingleItemButton, 0),
            InteractionOutcome::Handled
        );
        assert_eq!(tile.menu_value("single_item"), Some(MenuScalar::Bool(true)));
        press(&mut tile, GuiInteraction::AutoEjectButton, 0);
        press(&mut tile, GuiInteraction::RoundRobinButton, 0);
        assert_eq!(tile.menu_value("auto_eject"), Some(MenuScalar::Bool(true)));
        assert_eq!(tile.menu_value("round_robin"), Some(MenuScalar::Bool(true)));
        // `EnumColor.AQUA` is the twelfth value (`EnumColor.java:26-43`), index 11.
        assert_eq!(tile.menu_value("color"), Some(MenuScalar::Int(-1)));
        press(&mut tile, GuiInteraction::ChangeColor, 11);
        assert_eq!(tile.menu_value("color"), Some(MenuScalar::Int(11)));
        press(&mut tile, GuiInteraction::ChangeColor, -1);
        assert_eq!(tile.menu_value("color"), Some(MenuScalar::Int(-1)));
        // An arm the sorter does not own is Java's failed `instanceof`: the base tile's.
        assert_eq!(
            press(&mut tile, GuiInteraction::DumpButton, 0),
            InteractionOutcome::Ignored
        );
        // An empty list is still a delivered payload.
        let payload = tile
            .menu_payload(FILTERS_PAYLOAD)
            .expect("the filter list's payload");
        let mut reader = mod_api::wire::Reader::new(&payload);
        let list: Vec<FilterValue> = reader.take().expect("a filter list");
        assert!(list.is_empty());
    }

    #[test]
    fn a_saved_sorter_comes_back_with_its_settings_and_its_filters() {
        // `writeSustainedData` (`:307-314`) and `saveAdditional` (`:162-165`): the flags, the
        // colour, the filter list and the round-robin target all return on load
        // (`readSustainedData`, `:317-324`).
        let (mut host, stone) = host();
        let mut tile = sorter_of(&mut host, None);
        press(&mut tile, GuiInteraction::SingleItemButton, 0);
        press(&mut tile, GuiInteraction::AutoEjectButton, 0);
        press(&mut tile, GuiInteraction::ChangeColor, 11);
        assert!(
            filters(tile.as_ref())
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .add_filter(FilterKind::SorterItemStack(SorterItemStackFilter::with(
                    SorterFilter::with(
                        true,
                        true,
                        false,
                        1,
                        4,
                        Some(mekanism_api::text::EnumColor::Red)
                    ),
                    Some(ItemResource::of(&stone)),
                    false,
                )))
        );
        let mut tag = Compound::new();
        tile.save_with_host(&host, &mut tag);
        // `MekanismDataComponents.EJECT` and `SINGLE_ITEM` are the sustained keys.
        assert_eq!(tag.get(&"eject".into()), Some(&Tag::Byte(1)));
        let reloaded = sorter_of(&mut host, Some(&tag));
        assert_eq!(
            reloaded.menu_value("single_item"),
            Some(MenuScalar::Bool(true))
        );
        assert_eq!(
            reloaded.menu_value("auto_eject"),
            Some(MenuScalar::Bool(true))
        );
        assert_eq!(reloaded.menu_value("color"), Some(MenuScalar::Int(11)));
        let manager = filters(reloaded.as_ref());
        let list = manager.lock().unwrap_or_else(|poison| poison.into_inner());
        assert_eq!(list.count(), 1);
        let FilterKind::SorterItemStack(filter) = &list.filters()[0] else {
            panic!("the saved filter comes back a sorter item filter");
        };
        assert_eq!(filter.sorter.min, 1);
        assert_eq!(filter.sorter.max, 4);
        assert_eq!(
            filter.sorter.color,
            Some(mekanism_api::text::EnumColor::Red)
        );
        assert!(filter.sorter.allow_default);
        drop(list);
        let payload = reloaded
            .menu_payload(FILTERS_PAYLOAD)
            .expect("the filter list's payload");
        let list: Vec<FilterValue> = mod_api::wire::Reader::new(&payload)
            .take()
            .expect("a filter list");
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn the_tick_moves_items_and_keeps_each_sorters_connections_on_its_thread() {
        // `TileEntityLogisticalSorter.java:121-157`: with auto-eject on and no filter, the first
        // eligible tick moves a whole stack from the inventory behind the block to the one in
        // front, and the caches outlive the tick (`homeInventory` is built once, `:234-242`). The
        // whole of `tickServer` runs (`TileEntityMekanism.java`'s step order): the redstone gate
        // is `canFunction()` (`:1131-1133`, DISABLED lets it run) and the first tick's cooldown is
        // zero.
        let (fake, stone) = host();
        let mut host = TestHost::from(fake);
        let level = host.fake.level.level();
        for at in [BACK, FRONT] {
            // A chest: its items are the block entity's, standing in a block. A capability
            // cache asks for the block (`Capabilities.ITEM.createCache(level, pos, side)`,
            // `TileEntityLogisticalSorter.java:236-240` and `:127-129`), and the fixture
            // answers a capability query only where a block stands.
            host.fake.level.set_block(at, "minecraft:chest");
            host.fake.level.block_entity(at).with_items(1);
            host.fake
                .level
                .block_entity(at)
                .items
                .as_mut()
                .unwrap()
                .limit = 64;
        }
        host.fake
            .level
            .block_entity(BACK)
            .items
            .as_mut()
            .unwrap()
            .slots[0] = Some(ItemStack::new(stone.item(), 4).unwrap());
        host.fake.level.block_entity(POS).of_type(ID);
        // The sorter's block states, as the fixture scripts them: the one it stands on says
        // `active=false`, and its sibling `active=true` (`AttributeStateActive`).
        let off = host.fake.block_state(POS).expect("a block state");
        let on = mod_api::__private::block_state_from_ordinal(off.block(), 1);
        host.block_states_at.insert((level, POS), off);
        host.state_properties
            .insert(off, [("active".to_owned(), "false".to_owned())].into());
        host.state_properties
            .insert(on, [("active".to_owned(), "true".to_owned())].into());
        let entity = host
            .block_entity(level, POS)
            .expect("the sorter is standing");
        let mut tile = sorter_of(&mut host, None);
        press(&mut tile, GuiInteraction::AutoEjectButton, 0);
        let items_at = |host: &TestHost, at: [i32; 3]| {
            host.fake
                .level
                .block_entity_at(at)
                .unwrap()
                .items
                .as_ref()
                .unwrap()
                .slots[0]
                .as_ref()
                .map(|stack| stack.count())
        };
        let tick = |host: &mut TestHost, tile: &mut Box<dyn MachineTile>| {
            // Each tick is handed the block's current state, as the game's ticker does.
            let state = host.block_states_at[&(level, POS)];
            tile.tick_server(host, level, POS, state);
        };
        // The fixture offers the items of both sides: the sorter's caches reach them through
        // the south (its back) and the north (its front).
        for (at, side) in [(BACK, Direction::South), (FRONT, Direction::North)] {
            assert!(
                level
                    .capability(&mut host, &ITEMS, at, Some(side))
                    .is_some(),
                "the chest at {at:?} offers its items"
            );
        }
        let standing = |host: &TestHost| host.block_states_at[&(level, POS)];
        tick(&mut host, &mut tile);
        assert_eq!(
            (items_at(&host, BACK), items_at(&host, FRONT)),
            (None, Some(4)),
            "the whole stack moved from the back inventory to the front one"
        );
        assert_eq!(items_at(&host, FRONT), Some(4));
        assert_eq!(tile.redstone_level(None, Direction::North), Some(15));
        // `setActive(true)` writes the state at once (`TileEntityMekanism.java`'s `setActive`).
        assert_eq!(standing(&host), on);
        // The transfer armed `delayTicks = TICKS_PER_HALF_SECOND` (`:155`): it counts 9, 8, 7
        // on the next three ticks, and on the fourth reaches 6, which calls `setActive(false)`
        // (`:118-120`). No deactivation delay is pending, so the state turns off on that same
        // tick (`TileEntityMekanism.java:1413-1415`); the sorter has nothing left to move.
        for elapsed in 1..=3 {
            tick(&mut host, &mut tile);
            assert_eq!(
                standing(&host),
                on,
                "the sorter is still shown active {elapsed} ticks after the transfer"
            );
            assert_eq!(tile.redstone_level(None, Direction::North), Some(15));
        }
        assert_eq!(items_at(&host, FRONT), Some(4));
        tick(&mut host, &mut tile);
        assert_eq!(tile.redstone_level(None, Direction::North), Some(0));
        assert_eq!(standing(&host), off, "the fourth tick turns the state off");
        assert_eq!(items_at(&host, FRONT), Some(4));
        // A departed resident's pair is forgotten, and a fresh one is built on its next tick.
        retire(entity);
        clear();
        tick(&mut host, &mut tile);
        assert_eq!(items_at(&host, FRONT), Some(4));
    }
}
