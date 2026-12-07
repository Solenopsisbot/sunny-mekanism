// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! E16: the five QIO blocks — the drive array, the dashboard, the importer, the exporter and the
//! redstone adapter — and their menus.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `MekanismBlocks.QIO_DRIVE_ARRAY` … `.QIO_REDSTONE_ADAPTER` (`:911-943`) | [`MACHINE_TILES`], the five ids in Java's declaration order |
//! | `TileEntityQIODriveArray` … `TileEntityQIORedstoneAdapter` | `mekanism_qio`'s [`QioTile`], one value for all five (`docs/gaps/port-w57.md`) |
//! | `MekanismContainerTypes`' `QIO_*` rows (`:147-151`) | [`MENUS`] |
//! | `MekanismContainerTypes.QIO_FREQUENCY_SELECT_TILE` (`:165`) | [`QIO_FREQUENCY_SELECT_MENU`], opened by the dashboard's frequency button |
//! | `PacketGuiInteract`'s five QIO arms | [`MachineTileOf<QioTile>`]'s `GuiArms` |
//! | `QIODriveSlot`'s slot rules | [`QioSlotRules`] |
//!
//! Every QIO tile extends `TileEntityMekanism` (`TileEntityQIOComponent.java:26`), so it is a
//! machine in this table's sense: the block entity type, the tick order, the save/load and the GUI
//! handler are [`super::register_machines`]'s, and this file only says which value each of the five
//! ids builds and what its menu is.

use super::storage::{MachineItemFace as Face, MachineStorageLayout};
use super::{MachineFamily, MachineMenu, MachineTile, MachineTileOf, MenuContainer};
use mekanism_content::filter::FilterManager;
use mekanism_network::to_server::gui::{GuiInteraction, GuiInteractionItem};
use mekanism_qio::drive::QioDriveSlot;
use mekanism_qio::driver::{QIO_IDS, QioKind, QioTile, QioVariant};
use mekanism_tile::component::upgrade::TileComponentUpgrade;
use mekanism_tile::facts::TileFacts;
use mekanism_tile::gui_interaction::{GuiArms, InteractionOutcome};
use mekanism_tile::state::SharedState;
use mod_api::{ItemResource, ItemStack, MenuPart, MenuSlotRulesEvent, ServerHost};
use std::sync::{Arc, Mutex};

/// E16's five block ids, in Java's declaration order (`MekanismBlockTypes.java:658-699`), which is
/// also each block's block entity type id and its menu's name (`IHasTileEntity`'s one-type-per-block
/// rule). The tile value's own list, so the two cannot drift.
pub const MACHINE_TILES: [&str; 5] = QIO_IDS;

/// The drive array's menu: its twelve drive slots, and the only QIO menu whose slots a player's
/// click rules are declared here for.
pub const DRIVE_ARRAY_MENU: &str = QIO_IDS[0];

/// The QIO frequency window's menu type (`MekanismContainerTypes.java:165`), which the dashboard's
/// button opens blockless at the tile's position.
pub const QIO_FREQUENCY_SELECT_MENU: &str = "mekanism:qio_frequency_select_tile";

/// Selector values travel through the per-opening payload tracker, using no integer slots.
pub const QIO_FREQUENCY_SELECT_SLOTS: i32 = 0;

/// E16's menus, in [`MACHINE_TILES`]' order.
///
/// The counts are Java's (`MekanismTileContainer.addSlots`, then the tile's own slots):
///
/// - the drive array's twelve are `addQIODriveSlots(2 * 6)` (`ItemSlotsBuilder.java:162-164`),
///   `TileEntityQIODriveArray.getInitialInventory`'s two rows of six (`:56-64`);
/// - the dashboard's thirty are three crafting windows of nine inputs and an output
///   (`QIOItemViewerContainer.java:185-194`);
/// - the importer and exporter each expose the upgrade input and output
///   (`MekanismTileContainer.java:77-90`); the exporter's internal slot returns no menu slot
///   (`InternalInventorySlot.java:19-23`);
/// - the redstone adapter's none.
///
/// The drive slots and crafting windows refuse external access. The upgrade slots belong to the
/// component and are outside the persisted item handler.
pub static MENUS: [MachineMenu; 5] = [
    MachineMenu {
        block: QioKind::DriveArray.block_id(),
        slots: QioKind::DriveArray.menu_slots(),
        inputs: &[],
        outputs: &[],
    },
    MachineMenu {
        block: QioKind::Dashboard.block_id(),
        slots: QioKind::Dashboard.menu_slots(),
        inputs: &[],
        outputs: &[],
    },
    MachineMenu {
        block: QioKind::Importer.block_id(),
        slots: QioKind::Importer.menu_slots(),
        inputs: &[],
        outputs: &[],
    },
    MachineMenu {
        block: QioKind::Exporter.block_id(),
        slots: QioKind::Exporter.menu_slots(),
        inputs: &[],
        outputs: &[],
    },
    MachineMenu {
        block: QioKind::RedstoneAdapter.block_id(),
        slots: QioKind::RedstoneAdapter.menu_slots(),
        inputs: &[],
        outputs: &[],
    },
];

/// E16: the five QIO blocks.
pub struct E16;

// TileEntityQIOImporter keeps no inventory: no side offers a handler.
const IMPORTER_FACES: [Face; 6] = [Face::CLOSED; 6];
// TileEntityQIOExporter.java:86–91: the transporter slot sits behind the block and, being an
// `InternalInventorySlot`, moves nothing either way.
const EXPORTER_FACES: [Face; 6] = [
    Face::CLOSED,
    Face::CLOSED,
    Face::CLOSED,
    Face::new(&[0], false, false),
    Face::CLOSED,
    Face::CLOSED,
];

impl MachineFamily for E16 {
    fn menus(&self) -> &'static [MachineMenu] {
        &MENUS
    }

    fn storage_layout(&self, block: &str) -> Option<MachineStorageLayout> {
        match QioKind::of(block)? {
            QioKind::Importer => {
                Some(MachineStorageLayout::new(&[None, None], &[], &[]).with_faces(&IMPORTER_FACES))
            }
            QioKind::Exporter => Some(
                MachineStorageLayout::new(&[None, None], &[], &[])
                    .with_transient_slots(1)
                    .with_faces(&EXPORTER_FACES),
            ),
            _ => None,
        }
    }

    fn menu_container(&self, menu: &MachineMenu) -> MenuContainer {
        match QioKind::of(menu.block) {
            Some(QioKind::RedstoneAdapter) | None => MenuContainer::Handler,
            Some(_) => MenuContainer::Closed,
        }
    }

    /// The values each QIO menu carries: the security mode, the base tile's redstone set (the
    /// importer and the exporter), the port-only active flag and the variant's own
    /// (`docs/gaps/port-w59.md`). The width is the tracked list's (`TrackedList::next_slot()`).
    fn tracked_slots(&self, menu: &str) -> Option<i32> {
        QioKind::of(menu)?;
        let block_type = mekanism_blocks::block_type(menu)?;
        QioTile::menu_width(block_type)
    }

    /// The QIO tile of `block_id` (`TileEntityQIOComponent`'s subclass), or `None` for a block this
    /// family does not drive.
    fn machine_value(
        &self,
        host: &mut dyn ServerHost,
        block_id: &str,
        _pos: [i32; 3],
        saved: Option<&mod_api::Compound>,
    ) -> Option<Box<dyn MachineTile>> {
        // A block this family does not drive builds nothing.
        QioKind::of(block_id)?;
        let block_type = mekanism_blocks::block_type(block_id)?;
        // `TileEntityQIOComponent`'s constructor and then `loadAdditional`: the sustained data (the
        // colour and the variant's own keys) is read here, where the host is.
        let tile = QioTile::new(block_type, saved, &*host)?;
        Some(Box::new(MachineTileOf(tile)))
    }
}

// The QIO tick reads the level, the block state (the facing) and the inventory behind the block, so
// it is step 7 of C3's order and not a `MachineTile::run`: `TileTick::on_update_server` carries the
// level and the state (`docs/gaps/port-w57.md`).
impl MachineTile for MachineTileOf<QioTile> {
    fn container_slots(&self) -> Vec<Arc<mekanism_inventory::slot::BasicInventorySlot>> {
        self.0
            .internal_slot()
            .map(|slot| Arc::clone(slot.base()))
            .into_iter()
            .collect()
    }

    fn qio_tile_mut(&mut self) -> Option<&mut QioTile> {
        Some(&mut self.0)
    }

    fn facts(&self) -> TileFacts {
        self.0.facts()
    }

    fn state(&self) -> SharedState {
        self.0.state()
    }

    fn attributes(&self) -> &mekanism_blocks::AttributeSet {
        self.0.attributes()
    }

    fn run(&mut self, _host: &mut dyn ServerHost) -> bool {
        false
    }

    fn tick_server(
        &mut self,
        host: &mut dyn ServerHost,
        level: mod_api::LevelRef,
        pos: [i32; 3],
        state: mod_api::BlockState,
    ) -> bool {
        mekanism_tile::tick::run(host, self, level, pos, state)
    }

    /// `saveAdditional`'s sustained data (`writeSustainedData`): the QIO component's colour and the
    /// variant's own keys, in Mekanism's names.
    fn save(&self, tag: &mut mod_api::Compound) {
        self.0.save(tag);
    }

    fn save_with_host(&self, host: &dyn mod_api::LevelHost, tag: &mut mod_api::Compound) {
        self.0.save_with_host(host, tag);
    }

    /// `readSustainedData`, over the load's host.
    fn load(&mut self, host: &mut dyn ServerHost, tag: &mod_api::Compound) {
        self.0.load(host, tag);
    }

    /// `TileEntityQIORedstoneAdapter.getRedstoneLevel` (`:52-59`): the tile's signal when it is
    /// active and emitting, else the block's emitter fallback.
    fn redstone_level(
        &self,
        side: Option<mod_api::Direction>,
        back: mod_api::Direction,
    ) -> Option<i32> {
        self.0.redstone_level(side, back)
    }

    /// `IUpgradeTile.getComponent`: built from the block type's `AttributeUpgradeSupport`, which
    /// only the importer's and the exporter's block types declare (`MekanismBlockTypes.java:674-691`).
    fn upgrades(&self) -> Option<TileComponentUpgrade> {
        self.0.upgrades_component()
    }

    /// `ITileFilterHolder.getFilterManager` for the importer and the exporter, which is the first
    /// non-miner tile the `filters` action reaches (`docs/briefs/wiring-11.md` § "The
    /// `ServerActions` rows").
    fn filter_manager(&self) -> Option<Arc<Mutex<FilterManager>>> {
        self.0.filter_manager()
    }

    /// `IFrequencyHandler`'s frequency handler (`TileEntityQIOComponent`'s, `:27-31`): what
    /// `PacketSetTileFrequency` selects a network through, and what the configuration and frequency
    /// payloads read.
    fn frequency_component(
        &self,
    ) -> Option<Arc<mekanism_tile::component::frequency::TileComponentFrequency>> {
        Some(self.0.frequency())
    }

    /// The values the QIO tile's menu carries (`TileEntityQIOComponent.addContainerTrackers` and
    /// its four subclasses), in Java's order (`docs/gaps/port-w59.md`).
    fn track_container(&self, tracked: &mut mekanism_tile::menu_data::TrackedList) {
        self.0.track_container(tracked);
    }

    /// The tile's own scalar a tracked menu value reads, by name.
    fn menu_value(&self, name: &str) -> Option<mekanism_menus::sync::MenuScalar> {
        self.0.menu_value(name)
    }

    /// The tile's own payload value, by name: the adapter's compared item.
    fn menu_payload(&self, name: &str) -> Option<Vec<u8>> {
        self.0.menu_payload(name)
    }

    /// `TileEntityQIO{Importer,Exporter,Dashboard,RedstoneAdapter}`'s own arms (`PacketGuiInteract`),
    /// implemented on this value so the handler can hand them out mutably.
    fn gui_arms(&mut self) -> Option<&mut dyn GuiArms> {
        Some(self)
    }
}

impl mekanism_tile::tick::TileTick for MachineTileOf<QioTile> {
    fn facts(&self) -> TileFacts {
        <Self as MachineTile>::facts(self)
    }

    fn state(&self) -> SharedState {
        <Self as MachineTile>::state(self)
    }

    fn attributes(&self) -> &mekanism_blocks::AttributeSet {
        <Self as MachineTile>::attributes(self)
    }

    /// `TileComponentUpgrade.tickServer` at step 3 of C3's order, then the transit limits the
    /// installed speed upgrades set (`TileEntityQIOFilterHandler.recalculateUpgrades`).
    fn tick_upgrades(
        &mut self,
        host: &mut dyn ServerHost,
        _level: mod_api::LevelRef,
        _pos: [i32; 3],
    ) {
        self.0.tick_upgrades(host);
    }

    /// `onUpdateServer`: the container into the tile, the network, the variant's own tick and the
    /// tile's changes back into the container. The network is the tile's frequency component's
    /// selection, resolved through the manager.
    fn on_update_server(
        &mut self,
        host: &mut dyn ServerHost,
        level: mod_api::LevelRef,
        pos: [i32; 3],
        state: mod_api::BlockState,
    ) -> bool {
        self.0.tick(host, level, pos, state)
    }

    /// `TileComponentFrequency.tickServer` at step 2 of C3's order: the five-tick re-check of the
    /// tile's tracked frequencies, after the first tick has given the binding its place.
    fn tick_frequency(
        &mut self,
        host: &mut dyn ServerHost,
        level: mod_api::LevelRef,
        pos: [i32; 3],
    ) {
        self.0.tick_frequency(host, level, pos);
    }
}

/// `PacketGuiInteract`'s five QIO arms and `PacketTileGuiInteractItem`'s one, on the tile the
/// payload reached.
///
/// Java's handler is a chain of `instanceof`s over one tile class
/// (`PacketGuiInteract.java:95-160`), so an arm whose class this tile is not answers
/// [`InteractionOutcome::Ignored`] and the base tile's arms run. `InverseButton` is the miner's and
/// the adapter's (`:160-163`): this value runs before the base tile's and after the machine's own
/// arms, so only the adapter's reaches here.
impl GuiArms for MachineTileOf<QioTile> {
    fn consume(
        &mut self,
        _host: &mut dyn ServerHost,
        interaction: u16,
        extra: i32,
    ) -> InteractionOutcome {
        let marker = self.0.save_marker();
        match (
            GuiInteraction::from_tag(u32::from(interaction)),
            self.0.variant_mut(),
        ) {
            // `redstoneAdapter.handleCountChange(extra)` (`TileEntityQIORedstoneAdapter.java:79-84`);
            // the packet carries the count as an `int` (`GuiQIORedstoneAdapter.java:94`).
            (GuiInteraction::QioRedstoneAdapterCount, QioVariant::RedstoneAdapter(adapter)) => {
                adapter.set_count(i64::from(extra), &marker);
                InteractionOutcome::Handled
            }
            // `redstoneAdapter.toggleFuzzyMode()` (`:86-88`).
            (GuiInteraction::QioRedstoneAdapterFuzzy, QioVariant::RedstoneAdapter(adapter)) => {
                adapter.toggle_fuzzy(&marker);
                InteractionOutcome::Handled
            }
            // `importer.toggleImportWithoutFilter()` (`TileEntityQIOImporter.java:129-132`).
            (GuiInteraction::QioToggleImportWithoutFilter, QioVariant::Importer(importer)) => {
                importer.toggle_import_without_filter(&marker);
                InteractionOutcome::Handled
            }
            // `exporter.toggleExportWithoutFilter()` (`TileEntityQIOExporter.java:159-162`).
            (GuiInteraction::QioToggleExportWithoutFilter, QioVariant::Exporter(exporter)) => {
                exporter.toggle_export_without_filter(&marker);
                InteractionOutcome::Handled
            }
            // `dashboard.toggleShiftClickDirection()` (`TileEntityQIODashboard.java:121-124`).
            (GuiInteraction::TargetDirectionButton, QioVariant::Dashboard(dashboard)) => {
                dashboard.toggle_shift_click_direction(&marker);
                InteractionOutcome::Handled
            }
            // `adapter.invertSignal()` (`TileEntityQIORedstoneAdapter.java:97-99`);
            // `PacketGuiInteract.java:160-163` sends it to the miner too, which is another machine.
            (GuiInteraction::InverseButton, QioVariant::RedstoneAdapter(adapter)) => {
                adapter.invert(&marker);
                InteractionOutcome::Handled
            }
            // `ROUND_ROBIN_BUTTON`'s `IAdvancedTransportEjector.toggleRoundRobin`
            // (`PacketGuiInteract.java:300-304`), which `TileEntityQIOExporter` implements and
            // `GuiQIOExporter.java:30` sends.
            (GuiInteraction::RoundRobinButton, QioVariant::Exporter(exporter)) => {
                exporter.toggle_round_robin(&marker);
                InteractionOutcome::Handled
            }
            _ => InteractionOutcome::Ignored,
        }
    }

    /// `QIO_REDSTONE_ADAPTER_STACK`: `redstoneAdapter.handleStackChange(stack)`
    /// (`TileEntityQIORedstoneAdapter.java:74-77`), which stores the compared item and marks the
    /// tile for save even when the stack is empty (`ItemResource.of(ItemStack.EMPTY)` is the empty
    /// resource).
    fn consume_item(
        &mut self,
        _host: &mut dyn ServerHost,
        interaction: u16,
        stack: Option<&ItemStack>,
    ) -> InteractionOutcome {
        let marker = self.0.save_marker();
        match (
            GuiInteractionItem::from_tag(u32::from(interaction)),
            self.0.variant_mut(),
        ) {
            (GuiInteractionItem::QioRedstoneAdapterStack, QioVariant::RedstoneAdapter(adapter)) => {
                adapter.set_item_type(stack.map(ItemResource::of), &marker);
                InteractionOutcome::Handled
            }
            _ => InteractionOutcome::Ignored,
        }
    }
}

// ============================================================================================
// The drive array's slots
// ============================================================================================

/// `QIODriveSlot`'s rules, as a menu-part for the drive array's menu.
///
/// Java spells them on the slot, not on the container: `IS_QIO_ITEM` is the validator
/// (`QIODriveSlot.java:25`) and the capacity is one (`:34-40`), while `notExternal` for insertion
/// and extraction (`:35`) is the container's closed shape ([`E16::menu_container`]).
pub struct QioSlotRules;

/// What the drive array's menu slot answers for `stack`: `Some((may_place, max_stack))` when `menu`
/// is the drive array's, and `None` for every other menu — the part returns without touching
/// anything, which is the cost Java's own `Slot.mayPlace` has.
///
/// A drive is admitted one deep and nothing else is admitted at all (`IS_QIO_ITEM` over the
/// `mekanism:drive_metadata` component). A pickup is the slot's own answer: Java's
/// `InventoryContainerSlot` extracts through the slot's `MANUAL` rule, which `notExternal` allows.
pub fn drive_slot_rules(menu: &str, stack: &ItemStack) -> Option<(bool, u32)> {
    if menu != DRIVE_ARRAY_MENU {
        return None;
    }
    let resource = ItemResource::of(stack);
    Some((QioDriveSlot::is_qio_drive(&resource), 1))
}

#[mod_api::sunrise_part]
impl MenuPart for QioSlotRules {
    fn menu_clicked(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::MenuClickedEvent<'_>,
    ) -> mod_api::Flow {
        use mekanism_network::to_server::qio::current;
        use mekanism_qio::menu::QioItemViewer;
        if event.menu != QioKind::Dashboard.block_id() || !(0..30).contains(&event.slot) {
            return mod_api::Flow::Continue;
        }
        let result = (|| -> Result<mod_api::Flow, String> {
            let player = host.player(event.uuid).ok_or("missing viewer")?;
            let Some((menu, opening)) = current(host, player)? else {
                return Ok(mod_api::Flow::Cancel);
            };
            let selected = opening.selected(host, menu, player)?;
            let grid = event.slot as usize / 10;
            if QioItemViewer::selected_crafting_grid(selected) != Some(grid) {
                return Ok(mod_api::Flow::Cancel);
            }
            if event.slot % 10 != 9 {
                return Ok(mod_api::Flow::Continue);
            }
            opening.refresh(host, grid)?;
            let inv = &opening.inventory;
            match event.mode {
                0 if matches!(event.button, 0 | 1) => {
                    opening
                        .viewer
                        .take_crafting_result(host, player, selected, inv, &inv.slots); // An uncraftable result still consumes the click.
                }
                1 => {
                    let (hotbar, main): (Vec<_>, Vec<_>) = inv
                        .slots
                        .iter()
                        .cloned()
                        .partition(|s| s.player_slot().is_some_and(|p| p.inventory_index < 9));
                    opening
                        .viewer
                        .window(grid)
                        .expect("selected grid")
                        .perform_craft(host, player, inv, &inv.slots, &hotbar, &main);
                }
                _ => {}
            }
            Ok(mod_api::Flow::Cancel)
        })();
        match result {
            Ok(flow) => flow,
            Err(error) => {
                log::warn!("QIO result click refused: {error}");
                mod_api::Flow::Cancel
            }
        }
    }

    fn menu_slot_rules(&self, _host: &dyn mod_api::Host, event: &mut MenuSlotRulesEvent<'_>) {
        if let Some((may_place, max_stack)) = drive_slot_rules(event.menu, event.stack) {
            event.may_place = may_place;
            event.max_stack = max_stack;
        }
    }
}

/// Registers the QIO menu parts: the drive array's slot rules, on that one menu type. The engine
/// asks a part only for the menus it is attached to, so a click in a dashboard or a machine costs
/// nothing here (`docs/gaps/port-w58.md`).
pub fn register_menu_parts(registrar: &mut dyn mod_api::Registrar) {
    registrar.menu_part(DRIVE_ARRAY_MENU, QioSlotRules);
    registrar.menu_part(QioKind::Dashboard.block_id(), QioSlotRules);
    if let Err(error) = mekanism_network::to_server::qio::register_viewer(registrar) {
        log::error!("QIO viewer attachment refused: {error}");
    }
    if let Err(error) = mekanism_feature_screens::qio::register(registrar) {
        log::error!("QIO screens refused: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::text::HasTranslationKey;
    use mekanism_components::qio::{
        DriveCapacity, DriveContents, DriveMetadata, DriveMetadataComponent,
    };
    use mekanism_qio::drive::drive_stack_with;
    use mod_api::prelude::ItemsHost;

    #[test]
    fn both_viewers_select_all_three_grids() {
        use mekanism_menus::selected_window::{SelectedWindowData, WindowType};
        use mekanism_network::to_server::misc::{MenuWindows, select_window};
        for id in ["mekanism:qio_dashboard", "mekanism:portable_qio_dashboard"] {
            let mut state =
                MenuWindows::new(Default::default(), crate::actions::declared_windows(id));
            for i in 0..3 {
                let selected = Some(SelectedWindowData::new(WindowType::Crafting, i));
                assert!(select_window(&mut state, 42, selected));
                assert_eq!(state.windows.lock().unwrap().of(42), selected);
            }
        }
    }

    /// A host for the build path: the tile's constructor reads the registry through one.
    fn host() -> mod_api::testing::FakeHost {
        mod_api::testing::FakeHost::new()
    }

    /// The one item table these tests use, resolved by one helper (`minecraft:stone`), whose two
    /// forms are the plain item and a QIO drive.
    fn stone(host: &mut mod_api::testing::FakeHost) -> ItemResource {
        let id = mod_api::Identifier::parse("minecraft:stone").expect("a valid id");
        crate::test_items::resolve(host);
        let key = host.item_key(&id).expect("resolved item");
        ItemResource::of(&ItemStack::new(key, 1).expect("one item"))
    }

    /// A base drive (`mekanism:qio_drive_base`, 16 000 count and 128 types,
    /// `crates/mekanism/src/items.rs`'s tier table) with the metadata component that makes it one.
    fn drive(host: &mut mod_api::testing::FakeHost) -> ItemStack {
        let resource = drive_stack_with(
            &stone(host),
            DriveContents::EMPTY,
            DriveMetadata {
                count: 0,
                types: 0,
                capacity: DriveCapacity {
                    count: 16_000,
                    types: 128,
                },
            },
        )
        .expect("a drive stack takes its metadata");
        assert!(resource.as_stack().get(&DriveMetadataComponent).is_some());
        resource.to_stack(1).expect("one drive")
    }

    /// A tile of `kind`, built the way `block_entity_on_load` builds it.
    fn tile(kind: QioKind, host: &mut mod_api::testing::FakeHost) -> MachineTileOf<QioTile> {
        let block_type = mekanism_blocks::block_type(kind.block_id()).expect("a declared block");
        MachineTileOf(QioTile::new(block_type, None, &*host).expect("the kind's tile"))
    }

    /// Each of the five blocks builds its tile, and a block this family does not drive builds none
    /// — the check [`super::super::machine_value`]'s family walk relies on.
    #[test]
    fn every_qio_block_builds_its_tile_and_no_other_block_does() {
        let mut host = host();
        for id in MACHINE_TILES {
            let kind = QioKind::of(id).expect("one of the five");
            assert_eq!(kind.block_id(), id);
            let block_type = mekanism_blocks::block_type(id)
                .unwrap_or_else(|| panic!("{id} is a declared block type"));
            assert_eq!(block_type.tile_type(), Some(id), "one type per block");
            let tile =
                QioTile::new(block_type, None, &host).unwrap_or_else(|| panic!("{id} has no tile"));
            assert_eq!(tile.kind(), kind);
            assert!(
                E16.machine_value(&mut host, id, [0, 0, 0], None).is_some(),
                "{id} builds a machine value"
            );
        }
        assert!(
            E16.machine_value(&mut host, "mekanism:enrichment_chamber", [0, 0, 0], None)
                .is_none(),
            "E1's machine is not E16's"
        );
    }

    /// `IFrequencyHandler`'s frequency handler (`TileEntityQIOComponent`'s, `:27-31`): a QIO
    /// machine answers its tile's one component, which `PacketSetTileFrequency` selects the network
    /// through; a block this family does not drive builds no machine at all.
    #[test]
    fn a_qio_machine_answers_its_frequency_component() {
        let mut host = host();
        let machine = E16
            .machine_value(&mut host, "mekanism:qio_drive_array", [0, 0, 0], None)
            .expect("the drive array builds a machine value");
        assert!(
            machine.frequency_component().is_some(),
            "the frequency handler is what a frequency packet reaches"
        );
        assert!(
            E16.machine_value(&mut host, "mekanism:enrichment_chamber", [0, 0, 0], None)
                .is_none(),
            "E1's machine is not E16's, so it answers no QIO frequency"
        );
    }

    /// The five menus declare Java's slot counts (`MekanismTileContainer.addSlots` plus each tile's
    /// own), which are the counts the committed files carry.
    #[test]
    fn the_five_menus_are_java_s_slot_counts() {
        let expected = [
            (QioKind::DriveArray, 12),
            // `ItemSlotsBuilder.java:162-164`'s two rows of six.
            (QioKind::Dashboard, 30),
            // `QIOItemViewerContainer.java:185-194`'s three windows of nine inputs and an output.
            // MekanismContainerTypes.java:149-150 uses MekanismTileContainer for both.
            // TileEntityMekanism.java:1229-1231 (importer's inherited getInitialInventory)
            // and TileEntityQIOExporter.java:86-97 leave no persisted item slots. The
            // exporter's InternalInventorySlot.java:19-23 returns null, so
            // MekanismTileContainer.java:77-90 adds only upgrade input 0 and output 1.
            (QioKind::Importer, 2),
            (QioKind::Exporter, 2),
            (QioKind::RedstoneAdapter, 0),
        ];
        assert_eq!(MENUS.len(), expected.len());
        for (menu, (kind, slots)) in MENUS.iter().zip(expected) {
            assert_eq!(menu.block, kind.block_id());
            assert_eq!(menu.slots, slots, "{}", menu.block);
            assert!(
                menu.inputs.is_empty() && menu.outputs.is_empty(),
                "{}: no QIO slot is an automation role",
                menu.block
            );
        }
    }

    #[test]
    fn each_qio_menu_declares_its_container_shape() {
        for menu in &MENUS {
            match QioKind::of(menu.block).unwrap() {
                QioKind::Importer | QioKind::Exporter => {
                    let layout = E16.storage_layout(menu.block).unwrap();
                    assert_eq!(layout.block_slots, &[None, None]);
                    assert_eq!(layout.container_slots(), 0);
                    assert!(layout.inputs.is_empty() && layout.outputs.is_empty());
                }
                kind => {
                    assert!(E16.storage_layout(menu.block).is_none());
                    let expected = if kind == QioKind::RedstoneAdapter {
                        MenuContainer::Handler
                    } else {
                        MenuContainer::Closed
                    };
                    assert_eq!(E16.menu_container(menu), expected);
                }
            }
        }
    }

    /// TileComponentUpgrade.java:205,257-262 saves input/output in that order;
    /// IListContainerType.java:80-108 writes only occupied indices. The exporter's separate
    /// transporter slot is excluded by TileEntityQIOExporter.java:94-97.
    #[test]
    fn qio_upgrade_output_reopens_at_component_index_one() {
        use crate::content::storage;
        use mekanism_api::resource::LargeResourceStack;
        use mod_api::{Compound, MenuSlotPlace, PlaceProvider, Tag};

        let mut host = host();
        let pos = [31, 64, 0];
        host.level.block_entity(pos);
        let entity = mod_api::LevelHost::block_entity(&host, pos).unwrap();
        let plain = stone(&mut host);
        let mut upgrade = plain.to_stack(1).unwrap();
        upgrade
            .apply_components(&Compound::from([(
                "mekanism:upgrade_type".into(),
                Tag::String("mekanism:speed".into()),
            )]))
            .unwrap();

        for kind in [QioKind::Importer, QioKind::Exporter] {
            let tile = tile(kind, &mut host);
            if kind == QioKind::Exporter {
                tile.0
                    .internal_slot()
                    .unwrap()
                    .base()
                    .set_contents(LargeResourceStack::of(plain.clone(), 1).unwrap(), None)
                    .unwrap();
            }
            tile.upgrades()
                .unwrap()
                .output_slot()
                .base()
                .set_contents(
                    LargeResourceStack::of(ItemResource::of(&upgrade), 1).unwrap(),
                    None,
                )
                .unwrap();

            let mut saved = Compound::new();
            tile.save_with_host(&host, &mut saved);
            assert!(!saved.contains_key(&"Items".into()));
            let Some(Tag::List(rows)) = saved
                .get(&"component_upgrade".into())
                .and_then(|component| component.get("items"))
            else {
                panic!("missing upgrade items")
            };
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].get("container"), Some(&Tag::Byte(1)));

            let id = kind.block_id();
            let loaded = E16.machine_value(&mut host, id, pos, Some(&saved)).unwrap();
            assert!(storage::register_machine(
                entity,
                E16.storage_layout(id).unwrap(),
                loaded.container_slots(),
                &[],
                loaded.upgrades()
            ));
            let places = storage::session(entity).unwrap().places();
            let [
                MenuSlotPlace::Mod { key: input, .. },
                MenuSlotPlace::Mod { key: output, .. },
            ] = places.as_slice()
            else {
                panic!("expected two component places")
            };
            assert_eq!(storage::MachineSlotProvider.stack(&mut host, *input), None);
            assert_eq!(
                storage::MachineSlotProvider.stack(&mut host, *output),
                Some(upgrade.clone())
            );
            storage::remove_machine(entity);
        }
    }

    /// `QIODriveSlot`'s rules: a drive is admitted one deep, anything else is refused, and every
    /// other menu answers nothing at all.
    #[test]
    fn the_drive_array_takes_a_drive_one_deep_and_nothing_else() {
        let mut host = host();
        let drive = drive(&mut host);
        let plain = stone(&mut host).to_stack(1).expect("one stone");

        assert_eq!(
            drive_slot_rules(DRIVE_ARRAY_MENU, &drive),
            Some((true, 1)),
            "`IS_QIO_ITEM` and the slot's capacity of one"
        );
        assert_eq!(
            drive_slot_rules(DRIVE_ARRAY_MENU, &plain),
            Some((false, 1)),
            "a stack without the drive's metadata is refused"
        );
        for menu in [QioKind::Dashboard.block_id(), "mekanism:enrichment_chamber"] {
            assert_eq!(
                drive_slot_rules(menu, &plain),
                None,
                "{menu} is not the drive array's menu"
            );
        }
    }

    /// `PacketGuiInteract`'s QIO arms, each on the tile class that owns it: the adapter's count,
    /// fuzzy and inverse, the importer's and the exporter's toggles, the exporter's round robin and
    /// the dashboard's shift-click direction. Every one marks the tile for save, and every other
    /// arm is ignored, which lets the base tile's run.
    #[test]
    fn the_qio_arms_reach_their_own_tiles_state() {
        let mut host = host();

        // `QIO_REDSTONE_ADAPTER_COUNT(4)`: `handleCountChange(extra)` (`:79-84`).
        let mut adapter = tile(QioKind::RedstoneAdapter, &mut host);
        assert_eq!(
            GuiArms::consume(
                &mut adapter,
                &mut host,
                GuiInteraction::QioRedstoneAdapterCount.tag() as u16,
                5
            ),
            InteractionOutcome::Handled
        );
        assert_eq!(adapter.0.count(), Some(5), "the count the arm set");
        assert!(adapter.0.take_dirty(), "the arm marked the tile for save");

        // `QIO_REDSTONE_ADAPTER_FUZZY(5)` (`:86-88`) and `INVERSE_BUTTON(15)` (`:97-99`).
        assert_eq!(
            GuiArms::consume(
                &mut adapter,
                &mut host,
                GuiInteraction::QioRedstoneAdapterFuzzy.tag() as u16,
                0
            ),
            InteractionOutcome::Handled
        );
        assert_eq!(adapter.0.fuzzy(), Some(true));
        assert_eq!(
            GuiArms::consume(
                &mut adapter,
                &mut host,
                GuiInteraction::InverseButton.tag() as u16,
                0
            ),
            InteractionOutcome::Handled
        );
        assert_eq!(adapter.0.inverted(), Some(true));

        // `QIO_REDSTONE_ADAPTER_STACK`: `handleStackChange(stack)` (`:74-77`).
        let drive = drive(&mut host);
        assert_eq!(
            GuiArms::consume_item(
                &mut adapter,
                &mut host,
                GuiInteractionItem::QioRedstoneAdapterStack.tag() as u16,
                Some(&drive)
            ),
            InteractionOutcome::Handled
        );
        assert_eq!(
            adapter.0.item_type(),
            Some(&ItemResource::of(&drive)),
            "the compared item the payload carried"
        );

        // `QIO_TOGGLE_IMPORT_WITHOUT_FILTER(6)` (`TileEntityQIOImporter.java:129-132`).
        let mut importer = tile(QioKind::Importer, &mut host);
        assert_eq!(importer.0.imports_without_filter(), Some(true));
        assert_eq!(
            GuiArms::consume(
                &mut importer,
                &mut host,
                GuiInteraction::QioToggleImportWithoutFilter.tag() as u16,
                0
            ),
            InteractionOutcome::Handled
        );
        assert_eq!(importer.0.imports_without_filter(), Some(false));

        // `QIO_TOGGLE_EXPORT_WITHOUT_FILTER(7)` and `ROUND_ROBIN_BUTTON(43)`
        // (`TileEntityQIOExporter.java:159-162`, `:236-239`).
        let mut exporter = tile(QioKind::Exporter, &mut host);
        assert_eq!(exporter.0.exports_without_filter(), Some(false));
        assert_eq!(
            GuiArms::consume(
                &mut exporter,
                &mut host,
                GuiInteraction::QioToggleExportWithoutFilter.tag() as u16,
                0
            ),
            InteractionOutcome::Handled
        );
        assert_eq!(exporter.0.exports_without_filter(), Some(true));
        assert_eq!(
            GuiArms::consume(
                &mut exporter,
                &mut host,
                GuiInteraction::RoundRobinButton.tag() as u16,
                0
            ),
            InteractionOutcome::Handled
        );
        assert_eq!(exporter.0.round_robin(), Some(true));

        // `TARGET_DIRECTION_BUTTON(9)` (`TileEntityQIODashboard.java:121-124`).
        let mut dashboard = tile(QioKind::Dashboard, &mut host);
        assert_eq!(dashboard.0.insert_into_frequency(), Some(true));
        assert_eq!(
            GuiArms::consume(
                &mut dashboard,
                &mut host,
                GuiInteraction::TargetDirectionButton.tag() as u16,
                0
            ),
            InteractionOutcome::Handled
        );
        assert_eq!(dashboard.0.insert_into_frequency(), Some(false));

        // An arm no QIO class owns is Java's failed `instanceof`, and the base tile's own arms run
        // after this one (`NEXT_REDSTONE_CONTROL(34)`).
        assert_eq!(
            GuiArms::consume(
                &mut dashboard,
                &mut host,
                GuiInteraction::NextRedstoneControl.tag() as u16,
                0
            ),
            InteractionOutcome::Ignored
        );
        // The adapter's inverse is the only QIO arm a dashboard could have claimed.
        assert_eq!(
            GuiArms::consume(
                &mut dashboard,
                &mut host,
                GuiInteraction::InverseButton.tag() as u16,
                0
            ),
            InteractionOutcome::Ignored
        );
    }

    /// The frequency window's committed file declares what its opener passes: no container slots,
    /// no values, no player inventory (`PacketTileButtonPress.java:55-57`'s
    /// `getProviderNoTileData`; the two values the window would show are payloads this round does
    /// not carry, `docs/gaps/port-w58.md`).
    #[test]
    fn the_frequency_window_opens_with_no_values() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(crate::content::menus::MENU_DATA_DIR)
            .join("qio_frequency_select_tile.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let value: serde_json::Value =
            serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(
            value["slots"].as_u64(),
            Some(0),
            "a window, not a menu with slots"
        );
        assert_eq!(
            value["data_slots"].as_i64(),
            Some(i64::from(QIO_FREQUENCY_SELECT_SLOTS)),
            "the engine refuses an open whose data is not exactly this count"
        );
        assert_eq!(
            value["player_inventory"].as_bool(),
            Some(false),
            "Java's EmptyTileContainer shows no inventory"
        );
        // The title the opener passes: `MekanismLang.QIO_FREQUENCY_SELECT`
        // (`PacketTileButtonPress.java:55`).
        assert_eq!(
            crate::MekanismLang::QioFrequencySelect.translation_key(),
            "qio.mekanism.qio_frequency_select"
        );
    }

    /// `TileEntityQIORedstoneAdapter.getRedstoneLevel` (`:52-59`) through the shared
    /// [`MachineTile`] interface: the adapter answers (never `None`, which would leave the block's
    /// emitter closure as the answer), and a QIO block without that class answers nothing. Its
    /// 0 until `getActive()` (`TileEntityMekanism.java:1394-1400`) and `isEmitting` (`:46`) are both
    /// on, which the tile's own `mekanism-qio` test drives.
    #[test]
    fn the_redstone_adapter_answers_its_signal_through_the_machine_trait() {
        let mut host = host();
        let adapter = tile(QioKind::RedstoneAdapter, &mut host);
        assert_eq!(
            MachineTile::redstone_level(&adapter, None, mod_api::Direction::North),
            Some(0),
            "no network yet, so `getActive()` is false"
        );
        adapter.0.state().lock().active.request(true, true, true, 0);
        assert_eq!(
            MachineTile::redstone_level(
                &adapter,
                Some(mod_api::Direction::South),
                mod_api::Direction::North
            ),
            Some(0),
            "active but not emitting"
        );
        let drive_array = tile(QioKind::DriveArray, &mut host);
        assert_eq!(
            MachineTile::redstone_level(&drive_array, None, mod_api::Direction::North),
            None,
            "not the adapter's class, so the block's emitter attribute answers"
        );
    }
}
