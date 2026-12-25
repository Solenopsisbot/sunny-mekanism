// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The QIO tile as a block entity value: the five tiles' construction, their slots, their
//! sustained data and their server tick (`mekanism.common.tile.qio`).
//!
//! Java's five tiles share `TileEntityQIOComponent` and differ only in what they add.
//! [`crate::tile`] holds each tile's *state machine*; [`QioTile`] is the value a block entity
//! keeps, so a content crate builds one, ticks it and saves it:
//!
//! | Java | Here |
//! |---|---|
//! | `TileEntityQIOComponent`'s constructor | [`QioTile::new`] |
//! | `getInitialInventory` (the drive slots, the crafting windows, the exporter's slot) | [`QioVariant`] |
//! | `onUpdateServer` | [`QioTile::tick`] |
//! | `saveAdditional` + `writeSustainedData` | [`QioTile::save`] |
//! | `loadAdditional` + `readSustainedData` | [`QioTile::load`] |
//! | the tile's getters (`getImportWithoutFilter`, `getCount`, …) | [`QioTile`]'s named getters |
//!
//! # The slots a player sees
//!
//! The engine saves the block entity's declared container as `Items`, which is
//! Java's own store: `ContainerType.ITEM.saveTo` writes the tile's `getInventorySlots()`
//! (`TileEntityMekanism.java:782-786`). For the drive array (twelve drive slots,
//! `ItemSlotsBuilder.java:162-164`) and the dashboard (three windows of nine inputs and one
//! output, `:166-172`) the menu's slots *are* the handler's, so the container **is** the store and
//! this value's slots are its working copy: they are filled from the container at the start of the
//! tick ([`QioTile::absorb_container`]) and the ones the network changed are written back at its
//! end ([`QioTile::container_writes`]).
//!
//! The importer and exporter expose their upgrade input and output through the component.
//! The exporter also owns a private transporter connection slot. It supplies no menu slot and
//! the exporter skips item persistence (`InternalInventorySlot.java:19-23`,
//! `TileEntityQIOExporter.java:86-97`).
//!
//! # What is not here yet
//!
//! The frequency and security components, the store and the drives' reconciliation are W59's:
//! [`QioTile::tick`] takes the network as a parameter, and a tile whose network is `None` behaves
//! as Java's does with no frequency. The tile's ten-tick phases count its own ticks rather than
//! `level.getGameTime()`, because no block-entity hook hands a part the level's time
//! (`docs/gaps/port-w57.md`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use mekanism_api::resource::{LargeResourceStack, TransferError};
use mekanism_api::text::EnumColor;
use mekanism_api::upgrade::ids as upgrade_ids;
use mekanism_blocks::content::blocktype::BlockType;
use mekanism_inventory::BasicInventorySlot;
use mekanism_inventory::slot::InternalInventorySlot;
use mekanism_menus::sync::{MenuScalar, SyncValue, TrackedList};
use mekanism_security::frequency::manager::with_manager;
use mekanism_security::{FrequencyIdentity, FrequencyType};
use mekanism_tile::active::DEFAULT_BLOCK_DEACTIVATION_DELAY;
use mekanism_tile::component::TileComponent;
use mekanism_tile::component::frequency::{ManagerBinding, TileComponentFrequency, Track};
use mekanism_tile::component::host::ComponentHost;
use mekanism_tile::component::security::TileComponentSecurity;
use mekanism_tile::component::upgrade::{MachineUpgrades, TileComponentUpgrade};
use mekanism_tile::facts::TileFacts;
use mekanism_tile::menu_data::{BaseValues, MenuPlan, MenuShape};
use mekanism_tile::state::SharedState;
use mod_api::{
    BlockEntityItemError, BlockEntityRef, BlockState, Compound, Direction, Host, HostTransaction,
    ITEMS, ItemResource, ItemStack, LevelRef, NeighbourUpdate, Overanswered, ResourceHandler,
    ServerHost, TransactionContext, TransactionError,
};

use crate::crafting::{
    CraftingRecipes, LevelCraftingRecipes, MAX_CRAFTING_WINDOWS, QioCraftingWindow,
};
use crate::crafting::{SLOTS_PER_WINDOW, StoreHandle};
use crate::drive::QioDriveSlot;
use crate::frequency::{QioFrequency, QioStore};
use crate::tile::{
    AdjacentItems, DRIVE_SLOTS, DriveStatus, ExportOutcome, QioComponent, QioDashboard,
    QioDriveArray, QioExporter, QioFilterHandler, QioImporter, QioRedstoneAdapter,
    TICKS_PER_HALF_SECOND,
};

/// The five blocks this value drives, in Java's declaration order
/// (`MekanismBlockTypes.java:658-699`).
pub const QIO_IDS: [&str; 5] = [
    "mekanism:qio_drive_array",
    "mekanism:qio_dashboard",
    "mekanism:qio_importer",
    "mekanism:qio_exporter",
    "mekanism:qio_redstone_adapter",
];

/// How many menu slots one dashboard crafting window contributes: nine inputs and the output
/// (`QIOItemViewerContainer.java:185-194`).
pub const WINDOW_MENU_SLOTS: usize = SLOTS_PER_WINDOW + 1;

/// The dashboard's menu slots: three windows of [`WINDOW_MENU_SLOTS`]
/// (`ItemSlotsBuilder.java:166-172`).
pub const DASHBOARD_MENU_SLOTS: usize = WINDOW_MENU_SLOTS * MAX_CRAFTING_WINDOWS;

/// Which of the five QIO blocks a value is (`MekanismBlockTypes.java:658-699`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QioKind {
    /// `TileEntityQIODriveArray`.
    DriveArray,
    /// `TileEntityQIODashboard`.
    Dashboard,
    /// `TileEntityQIOImporter`.
    Importer,
    /// `TileEntityQIOExporter`.
    Exporter,
    /// `TileEntityQIORedstoneAdapter`.
    RedstoneAdapter,
}

impl QioKind {
    /// The kind of block `block_id`, `None` for an id this value does not drive.
    pub fn of(block_id: &str) -> Option<Self> {
        Some(match block_id {
            "mekanism:qio_drive_array" => Self::DriveArray,
            "mekanism:qio_dashboard" => Self::Dashboard,
            "mekanism:qio_importer" => Self::Importer,
            "mekanism:qio_exporter" => Self::Exporter,
            "mekanism:qio_redstone_adapter" => Self::RedstoneAdapter,
            _ => return None,
        })
    }

    /// The block id (`MekanismBlocks.java:911-943`).
    pub const fn block_id(self) -> &'static str {
        match self {
            Self::DriveArray => QIO_IDS[0],
            Self::Dashboard => QIO_IDS[1],
            Self::Importer => QIO_IDS[2],
            Self::Exporter => QIO_IDS[3],
            Self::RedstoneAdapter => QIO_IDS[4],
        }
    }

    /// The menu's slot count: the upgrade component's slots when the block declares
    /// `AttributeUpgradeSupport` (`MekanismTileContainer.addSlots`,
    /// `MekanismTileContainer.java:71-90`), then the tile's own.
    pub const fn menu_slots(self) -> usize {
        match self {
            // `addQIODriveSlots(2 * 6)` (`ItemSlotsBuilder.java:162-164`).
            Self::DriveArray => DRIVE_SLOTS,
            // `addQIODashboardSlots()` (`:166-172`).
            Self::Dashboard => DASHBOARD_MENU_SLOTS,
            // InternalInventorySlot.createContainerSlot returns null (Java :19-23).
            Self::Importer | Self::Exporter => 2,
            Self::RedstoneAdapter => 0,
        }
    }

    /// How many of the menu's slots are the block entity's container: the handler slots Java
    /// persists as `Items` (`TileEntityMekanism.java:782-786`).
    ///
    /// The importer has none, and the exporter's one is in a container type it does not persist
    /// (`TileEntityQIOExporter.java:94-97`). Both upgrade windows have component backing.
    pub const fn container_slots(self) -> usize {
        match self {
            Self::DriveArray => DRIVE_SLOTS,
            Self::Dashboard => DASHBOARD_MENU_SLOTS,
            Self::Importer | Self::Exporter | Self::RedstoneAdapter => 0,
        }
    }
}

/// One tile's own state machine and slots (`TileEntityQIOComponent`'s five subclasses).
pub enum QioVariant {
    /// `TileEntityQIODriveArray`: twelve drive slots.
    DriveArray(QioDriveArray),
    /// `TileEntityQIODashboard`: three crafting windows.
    Dashboard(QioDashboard),
    /// `TileEntityQIOImporter`: a filter handler and its delay.
    Importer(QioImporter),
    /// `TileEntityQIOExporter`: a filter handler and its delay.
    Exporter(QioExporter),
    /// `TileEntityQIORedstoneAdapter`: the target and the emitted signal.
    RedstoneAdapter(QioRedstoneAdapter),
}

impl QioVariant {
    /// The tile's shared QIO component (`TileEntityQIOComponent`'s colour and active refresh),
    /// which every one of the five carries.
    pub fn component(&self) -> &QioComponent {
        match self {
            Self::DriveArray(array) => &array.component,
            Self::Dashboard(dashboard) => &dashboard.component,
            Self::Importer(importer) => &importer.handler.component,
            Self::Exporter(exporter) => &exporter.handler.component,
            Self::RedstoneAdapter(adapter) => &adapter.component,
        }
    }

    /// The QIO component, for a load (`readSustainedData`).
    pub fn component_mut(&mut self) -> &mut QioComponent {
        match self {
            Self::DriveArray(array) => &mut array.component,
            Self::Dashboard(dashboard) => &mut dashboard.component,
            Self::Importer(importer) => &mut importer.handler.component,
            Self::Exporter(exporter) => &mut exporter.handler.component,
            Self::RedstoneAdapter(adapter) => &mut adapter.component,
        }
    }

    /// The importer's or the exporter's filter handler, `None` for the other three.
    pub fn filter_handler(&self) -> Option<&QioFilterHandler> {
        match self {
            Self::Importer(importer) => Some(&importer.handler),
            Self::Exporter(exporter) => Some(&exporter.handler),
            _ => None,
        }
    }

    /// The importer's or the exporter's filter handler, for the transit-limit recalculation.
    pub fn filter_handler_mut(&mut self) -> Option<&mut QioFilterHandler> {
        match self {
            Self::Importer(importer) => Some(&mut importer.handler),
            Self::Exporter(exporter) => Some(&mut exporter.handler),
            _ => None,
        }
    }

    /// How many of the block entity's container slots this variant works with
    /// ([`QioKind::container_slots`]).
    pub fn container_slot_count(&self) -> usize {
        match self {
            Self::DriveArray(_) => DRIVE_SLOTS,
            Self::Dashboard(_) => DASHBOARD_MENU_SLOTS,
            Self::Importer(_) | Self::Exporter(_) | Self::RedstoneAdapter(_) => 0,
        }
    }

    /// The variant's slot at container index `index`, in Java's `getInitialInventory` order.
    pub fn container_slot(&self, index: usize) -> Option<&Arc<BasicInventorySlot>> {
        match self {
            Self::DriveArray(array) => array.drive_slots().get(index).map(|slot| slot.slot()),
            // `QIOItemViewerContainer.addSlots`: window by window, its nine inputs and its output.
            Self::Dashboard(dashboard) => {
                let window = dashboard.windows().get(index / WINDOW_MENU_SLOTS)?;
                let slot = index % WINDOW_MENU_SLOTS;
                if slot < SLOTS_PER_WINDOW {
                    Some(window.input_slot(slot))
                } else {
                    Some(window.output_slot().base())
                }
            }
            Self::Importer(_) | Self::Exporter(_) | Self::RedstoneAdapter(_) => None,
        }
    }
}

/// One QIO block entity's tile (`TileEntityQIOComponent`'s value).
pub struct QioTile {
    /// Which of the five (`MekanismBlockTypes.java:658-699`).
    kind: QioKind,
    /// The block type's support flags (`setSupportedTypes`).
    facts: TileFacts,
    /// The block type's attributes, for the facing read and the active state.
    attributes: &'static mekanism_blocks::AttributeSet,
    /// The tile's live state (`currentActive`, the redstone mode).
    state: SharedState,
    /// The variant's own state and slots.
    variant: QioVariant,
    dashboard_recipes: Option<Arc<LevelCraftingRecipes>>,
    dashboard_bound: bool,
    /// The importer's and the exporter's upgrade component (`TileComponentUpgrade`), `None` for a
    /// block type without `AttributeUpgradeSupport`.
    upgrades: Option<Arc<MachineUpgrades>>,
    /// The port's own tick count: the ten-tick phases measure it, not the level's game time
    /// (`docs/gaps/port-w57.md`).
    ticks: i64,
    /// Whether the tile asked to be saved (`markForSave`), which a caller takes with
    /// [`Self::take_dirty`].
    dirty: Arc<AtomicBool>,
    /// The block's handle, learned at the first tick: the container read and the drive keys need
    /// it.
    entity: Option<BlockEntityRef>,
    /// The container's slots as the last tick read them: what [`Self::container_writes`] compares
    /// the tile's copy against.
    container: Vec<Option<ItemStack>>,
    /// The exporter's one internal slot (`TileEntityQIOExporter.getInitialInventory`): it is in a
    /// container type Java does not persist, so it lives only here
    /// (`docs/gaps/port-w57.md`).
    internal_slot: Option<Arc<InternalInventorySlot>>,
    /// The tile's own methods as its components call them (`TileEntityMekanism`'s half of
    /// [`ComponentHost`]).
    host: Arc<QioComponentHost>,
    /// The tile's one frequency component (`TileComponentFrequency`): the QIO network it tracks
    /// and the security frequency its security component tracks
    /// (`TileEntityQIOComponent.java:27-31`).
    frequency: Arc<TileComponentFrequency>,
    /// The typed binding the frequency component selects through, kept so the first tick can set
    /// its place.
    binding: Arc<ManagerBinding<QioFrequency>>,
    /// Who owns the tile and who may use it (`TileComponentSecurity`), over the same frequency
    /// component.
    security: TileComponentSecurity,
    /// The network the selected identity resolved to, and the identity it was resolved for
    /// (`QIOFrequency#update`'s walk, done on the tile's own tick).
    network: Mutex<NetworkMemo>,
    /// Whether the frequency binding's place is set (the first tick that has a block entity).
    placed: bool,
    /// Outcome of the exporter's most recent tick pass, including unavailable level draws.
    last_export_outcome: Option<ExportOutcome>,
}

/// The store the tile's selected frequency resolved to: `QIOFrequency#getStored` and `getColor`
/// through the manager.
#[derive(Clone)]
struct SelectedNetwork {
    /// The frequency's item store.
    store: Arc<QioStore>,
    /// The colour the tile shows (`QIOFrequency#getColor`).
    color: EnumColor,
}

/// The memo [`QioTile::resolve_network`] keeps: the identity last asked and what it resolved to,
/// so an unchanged selection costs one comparison.
#[derive(Default)]
struct NetworkMemo {
    identity: Option<FrequencyIdentity>,
    network: Option<SelectedNetwork>,
}

/// The tile's own methods as its components call them (`TileEntityMekanism`), over the dirty flag
/// the frequency and security components set, the facing the tick read, and the security
/// component's owner.
///
/// `invalidate_capabilities_full` and `notify_neighbours` are the trait's defaults: a
/// [`ComponentHost`] method gets no [`ServerHost`](mod_api::ServerHost), so the port cannot reach
/// the level from one, and the QIO blocks register no capability handler to invalidate
/// (`docs/gaps/port-w59.md`).
struct QioComponentHost {
    /// `markForSave`.
    dirty: Arc<AtomicBool>,
    /// `getDirection`, read from the block state at each tick.
    facing: Mutex<Direction>,
    /// The security component, for `getOwnerUUID`; attached right after it is built (the owner
    /// lookup the frequency binding reads closes over this host).
    security: Mutex<Option<TileComponentSecurity>>,
}

impl QioComponentHost {
    /// A host over `dirty`, facing north until the first tick reads the block state.
    fn new(dirty: Arc<AtomicBool>) -> Self {
        Self {
            dirty,
            facing: Mutex::new(Direction::North),
            security: Mutex::new(None),
        }
    }

    /// Records the facing the block state named (`getDirection`).
    fn set_facing(&self, facing: Direction) {
        *self
            .facing
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = facing;
    }

    /// Attaches the security component, whose owner [`ComponentHost::owner`] answers.
    fn attach_security(&self, security: TileComponentSecurity) {
        *self
            .security
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = Some(security);
    }

    /// The owner lookup a [`ManagerBinding`] reads (`tile.getOwnerUUID`).
    fn owner_lookup(self: &Arc<Self>) -> mekanism_tile::component::frequency::OwnerLookup {
        let host = Arc::clone(self);
        Arc::new(move || host.owner())
    }
}

impl ComponentHost for QioComponentHost {
    fn facing(&self) -> Direction {
        *self
            .facing
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn mark_for_save(&self) {
        self.dirty.store(true, Ordering::Release);
    }

    /// `recalculateUpgrades`: the transit limits the upgrade component changed are part of the
    /// tile's saved state (`TileEntityQIOFilterHandler.recalculateUpgrades`).
    fn recalculate_upgrades(&self, _upgrade: &str, _amount: u32) {
        self.mark_for_save();
    }

    fn owner(&self) -> Option<u128> {
        self.security
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .as_ref()
            .and_then(TileComponentSecurity::owner_uuid)
    }
}

impl std::fmt::Debug for QioTile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QioTile")
            .field("kind", &self.kind)
            .field("ticks", &self.ticks)
            .finish()
    }
}

impl QioTile {
    /// A tile of `block_type`, over `saved` when the block entity loaded one
    /// (`TileEntityQIOComponent(...)` and then `loadAdditional`).
    ///
    /// `None` for a block type this value does not drive ([`QioKind::of`]).
    pub fn new(
        block_type: &'static BlockType,
        saved: Option<&Compound>,
        host: &dyn Host,
    ) -> Option<Self> {
        let kind = QioKind::of(block_type.id())?;
        let facts = TileFacts::of(block_type, true);
        let dirty = Arc::new(AtomicBool::new(false));
        let dashboard_recipes =
            (kind == QioKind::Dashboard).then(|| Arc::new(LevelCraftingRecipes::unplaced()));
        let variant = Self::build_variant(kind, Arc::clone(&dirty), dashboard_recipes.clone());
        let upgrades = MachineUpgrades::new(block_type).map(Arc::new);
        // `TileEntityMekanism`'s constructor: the frequency component first, then (for a block
        // with `AttributeSecurity`) the security component over it (`:324-334`).
        let component_host = Arc::new(QioComponentHost::new(Arc::clone(&dirty)));
        let host_trait: Arc<dyn ComponentHost> =
            Arc::clone(&component_host) as Arc<dyn ComponentHost>;
        let binding = ManagerBinding::<QioFrequency>::new(component_host.owner_lookup());
        let frequency = Arc::new(TileComponentFrequency::new(
            Arc::clone(&host_trait),
            binding.clone(),
        ));
        // `TileEntityQIOComponent`: the tile tracks the QIO network for its container, its list
        // cache and its neighbours (`:27-31`); each selector tracks its own lists.
        frequency.track(FrequencyType::Qio, Track::new(true, true, true));
        let security = TileComponentSecurity::new(Arc::clone(&host_trait), Arc::clone(&frequency));
        component_host.attach_security(security.clone());
        let mut tile = Self {
            kind,
            facts,
            attributes: block_type.attributes(),
            state: SharedState::empty(),
            variant,
            dashboard_recipes,
            dashboard_bound: false,
            upgrades,
            ticks: 0,
            dirty,
            entity: None,
            container: Vec::new(),
            internal_slot: (kind == QioKind::Exporter).then(|| InternalInventorySlot::create(None)),
            host: component_host,
            frequency,
            binding,
            security,
            network: Mutex::new(NetworkMemo::default()),
            placed: false,
            last_export_outcome: None,
        };
        if let Some(saved) = saved {
            tile.restore(host, saved);
        }
        Some(tile)
    }

    /// The variant's state machine and slots (`getInitialInventory`).
    ///
    /// The drive slots are Java's twelve in `y * 6 + x` order at `(34 + 18x, 70 + 18y)`
    /// (`TileEntityQIODriveArray.java:58-63`); the dashboard's three windows share one network
    /// handle, which the dashboard fills when it joins a frequency.
    fn build_variant(
        kind: QioKind,
        dirty: Arc<AtomicBool>,
        recipes: Option<Arc<LevelCraftingRecipes>>,
    ) -> QioVariant {
        let mark_for_save = Box::new(move || dirty.store(true, Ordering::Relaxed));
        match kind {
            QioKind::DriveArray => {
                // `for (int y = 0; y < 2; y++) for (int x = 0; x < 6; x++)`, `y * 6 + x`, at
                // `(xSize / 2 - 54 + x * 18, 70 + y * 18)` with `xSize` 176
                // (`TileEntityQIODriveArray.java:56-64`).
                let slots: [Arc<QioDriveSlot>; DRIVE_SLOTS] = std::array::from_fn(|index| {
                    let x = (index % 6) as i32;
                    let y = (index / 6) as i32;
                    QioDriveSlot::new(index as u16, 34 + 18 * x, 70 + 18 * y)
                });
                QioVariant::DriveArray(QioDriveArray::new(slots))
            }
            QioKind::Dashboard => {
                let store = StoreHandle::empty();
                let recipes: Arc<dyn CraftingRecipes> = recipes.expect("dashboard recipe lookup");
                let windows = (0..MAX_CRAFTING_WINDOWS)
                    .map(|index| {
                        QioCraftingWindow::new(
                            index as u8,
                            Arc::clone(&store),
                            Arc::clone(&recipes),
                            [[0, 0]; SLOTS_PER_WINDOW],
                            [0, 0],
                        )
                    })
                    .collect();
                QioVariant::Dashboard(QioDashboard::new(windows))
            }
            QioKind::Importer => QioVariant::Importer(QioImporter::new(mark_for_save)),
            QioKind::Exporter => QioVariant::Exporter(QioExporter::new(mark_for_save)),
            QioKind::RedstoneAdapter => QioVariant::RedstoneAdapter(QioRedstoneAdapter::new()),
        }
    }

    /// Which of the five (`TileEntityQIOComponent`'s subclass).
    pub const fn kind(&self) -> QioKind {
        self.kind
    }

    /// The block type's support flags.
    pub const fn facts(&self) -> TileFacts {
        self.facts
    }

    /// The block type's attributes, for the active state's read and the facing.
    pub const fn attributes(&self) -> &'static mekanism_blocks::AttributeSet {
        self.attributes
    }

    /// The tile's live state (`currentActive`, the redstone mode).
    pub fn state(&self) -> SharedState {
        self.state.clone_handle()
    }

    /// The variant: the five tiles' own state and slots.
    pub const fn variant(&self) -> &QioVariant {
        &self.variant
    }

    /// The variant, for the GUI arms' edits (`set_count`, `toggle_fuzzy`, …).
    pub const fn variant_mut(&mut self) -> &mut QioVariant {
        &mut self.variant
    }

    /// The exporter's internal slot, `None` for the other four (`TileEntityQIOExporter`'s one
    /// handler slot).
    pub fn internal_slot(&self) -> Option<&Arc<InternalInventorySlot>> {
        self.internal_slot.as_ref()
    }

    /// Whether the tile asked to be saved since the last check (`markForSave`'s deferred notice).
    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::AcqRel)
    }

    /// The tile's `markForSave` as a marker a caller can hold while it borrows the variant
    /// ([`mekanism_content::filter::SaveMarker`]'s shape): a GUI arm passes it to the setter it
    /// calls (`QioImporter::toggle_import_without_filter`, `QioRedstoneAdapter::set_count`, …)
    /// without holding a second borrow of the tile.
    pub fn save_marker(&self) -> mekanism_content::filter::SaveMarker {
        let dirty = Arc::clone(&self.dirty);
        Box::new(move || dirty.store(true, Ordering::Release))
    }

    /// The tile's upgrade component (`IUpgradeTile.getComponent`), `None` for a block type without
    /// `AttributeUpgradeSupport`.
    pub fn upgrades_component(&self) -> Option<TileComponentUpgrade> {
        self.upgrades
            .as_ref()
            .map(|component| (**component.component()).clone())
    }

    /// The installed upgrades (`TileComponentUpgrade::upgrades_of`), which the transit limits read.
    pub fn upgrades_query(&self) -> Arc<dyn Fn(&str) -> u32 + Send + Sync> {
        match &self.upgrades {
            Some(component) => component.query(),
            None => Arc::new(|_| 0),
        }
    }

    /// The tile's frequency component (`IFrequencyHandler`'s frequency handler): the QIO network
    /// it tracks and the security frequency its security component tracks.
    pub fn frequency(&self) -> Arc<TileComponentFrequency> {
        Arc::clone(&self.frequency)
    }

    /// The tile's security component (`TileComponentSecurity`).
    pub const fn security(&self) -> &TileComponentSecurity {
        &self.security
    }

    /// `TileComponentFrequency.tickServer` at step 2 of C3's order
    /// (`TileEntityMekanism.tickServer`): the frequency component's five-tick re-check, then the
    /// capability/neighbour notice and the save a change asked for.
    ///
    /// `game_time` is the tick about to run: the base tick ticks the component before the tile's
    /// own tick, which counts it ([`Self::ticks`]).
    pub fn tick_frequency(&mut self, host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) {
        self.learn_place(host, level, pos);
        self.frequency.tick_server(host, self.ticks + 1);
    }

    /// Sets the frequency binding's place the first time the tile has a block entity and a level
    /// (`docs/gaps/port-w59.md`: the load hook has neither).
    fn learn_place(&mut self, host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) {
        if self.entity.is_none() {
            self.entity = host.block_entity(level, pos);
        }
        if !self.placed
            && let Some(entity) = self.entity
        {
            self.binding.set_place(level, entity);
            self.placed = true;
        }
    }

    /// The network the selected identity resolves to, and whether the selection changed since the
    /// last tick: `FrequencyManager#frequency` for the tracked identity, memoised by that identity.
    ///
    /// A selection that no longer resolves (unset, removed, or a manager that is not open) clears
    /// the memo, so the tile behaves as Java's does with no frequency.
    fn resolve_network(&self, host: &mut dyn ServerHost) -> (Option<SelectedNetwork>, bool) {
        let identity = self.frequency.identity(FrequencyType::Qio);
        let mut memo = self
            .network
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if memo.identity == identity
            && (identity.is_none()
                || memo
                    .network
                    .as_ref()
                    .is_some_and(|network| !network.store.removed()))
        {
            return (memo.network.clone(), false);
        }
        memo.identity = identity.clone();
        memo.network = identity.and_then(|identity| {
            with_manager(|manager| {
                let owner = identity.owner_uuid();
                let frequency = manager.frequency::<QioFrequency>(
                    &*host,
                    FrequencyType::Qio,
                    &identity,
                    owner,
                )?;
                Some(SelectedNetwork {
                    store: Arc::clone(frequency.store()),
                    color: frequency.color(),
                })
            })
            .flatten()
        });
        (memo.network.clone(), true)
    }

    /// Bind once to the actual placed dashboard. Ordinary clicks and crafting writes
    /// now share the engine container, including rollback and block replacement.
    fn refresh_dashboard(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        entity: BlockEntityRef,
    ) -> Result<(), BlockEntityItemError> {
        let Some(recipes) = &self.dashboard_recipes else {
            return Ok(());
        };
        recipes.bind(level);
        for i in 0..DASHBOARD_MENU_SLOTS {
            let slot = self.variant.container_slot(i).expect("dashboard slot");
            if self.dashboard_bound {
                slot.refresh_container(host)?;
            } else {
                let stack = entity.item_slot(host, i as u32)?;
                slot.bind_container_slot(entity, i as u32, stack.as_ref());
            }
        }
        self.dashboard_bound = true;
        Ok(())
    }

    pub fn dashboard_viewer(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        entity: BlockEntityRef,
    ) -> Result<Option<(crate::menu::QioItemViewer, Arc<LevelCraftingRecipes>)>, BlockEntityItemError>
    {
        if self.kind != QioKind::Dashboard {
            return Ok(None);
        }
        self.refresh_dashboard(host, level, entity)?;
        let (network, _) = self.resolve_network(host);
        let QioVariant::Dashboard(dashboard) = &mut self.variant else {
            unreachable!()
        };
        let store = dashboard.store_handle();
        if let Some(network) = network {
            store.set(network.store);
        } else {
            store.clear();
        }
        dashboard.tick_server(host, false); // All result slots have just been refreshed.
        Ok(Some((
            crate::menu::QioItemViewer::new(
                store,
                dashboard.windows().to_vec(),
                dashboard.shift_click_into_frequency(),
            ),
            self.dashboard_recipes.clone().expect("dashboard recipes"),
        )))
    }

    /// The network's store, `None` before a frequency resolves (what W57's `tick` took as its
    /// `store` argument).
    pub fn store(&self) -> Option<Arc<QioStore>> {
        self.network
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .network
            .as_ref()
            .map(|network| Arc::clone(&network.store))
    }

    /// The base tile's values as this machine tracks them (`BaseValues`), with the security
    /// component's mode as the leading value Java's component loop tracks first.
    fn base_values(&self) -> BaseValues {
        let mut values = BaseValues::new(self.facts, &self.state);
        values.leading = leading_values(self.facts);
        values
    }

    /// The layout of every value [`Self::track_container`] tracks (`TrackedList::next_slot()`,
    /// which is the menu file's `data_slots`).
    pub fn menu_plan(&self) -> MenuPlan {
        MenuPlan::of(&shape_for(self.kind, self.facts))
    }

    /// The data-slot width a QIO block's menu carries, from its block type alone (the family's
    /// `tracked_slots`, where no tile exists).
    pub fn menu_width(block_type: &'static BlockType) -> Option<i32> {
        let kind = QioKind::of(block_type.id())?;
        Some(MenuPlan::of(&shape_for(kind, TileFacts::of(block_type, false))).width())
    }

    /// Tracks every value a QIO tile's menu carries (`TileEntityQIOComponent.addContainerTrackers`
    /// and its four subclasses), in Java's order: the security component's mode (Java's components
    /// first), the base tile's redstone set and the port-only active flag, then the variant's own
    /// values and payload (`TileComponentSecurity.java:134-136`, `TileEntityMekanism.java:933-935`,
    /// `TileEntityQIO{Importer,Exporter,RedstoneAdapter,Dashboard}.java`'s four trackers).
    pub fn track_container(&self, tracked: &mut TrackedList) {
        let values = self.base_values();
        let mut plan = MenuPlan::of(&values.shape());
        // `for (ITileComponent component : components) component.trackForMainContainer(container)`:
        // the security component's mode, at slot 0.
        self.security.track(tracked);
        plan.track_base(tracked, &values);
        match &self.variant {
            QioVariant::DriveArray(_) => {}
            QioVariant::Dashboard(dashboard) => {
                // `TileEntityQIODashboard.java:127-130`.
                plan.track_machine(
                    tracked,
                    "insert_into_frequency",
                    dashboard.shift_click_into_frequency(),
                );
            }
            QioVariant::Importer(importer) => {
                // `TileEntityQIOImporter.java:135-138`.
                plan.track_machine(
                    tracked,
                    "import_without_filter",
                    importer.imports_without_filter(),
                );
            }
            QioVariant::Exporter(exporter) => {
                // `TileEntityQIOExporter.java:165-169`.
                plan.track_machine(
                    tracked,
                    "export_without_filter",
                    exporter.exports_without_filter(),
                );
                plan.track_machine(tracked, "round_robin", exporter.round_robin());
            }
            QioVariant::RedstoneAdapter(adapter) => {
                // `TileEntityQIORedstoneAdapter.java:215-222`: the target is a
                // `SyncableResource` (a payload), then the two longs and the two flags.
                plan.track_payload_machine::<Option<ItemStack>>(
                    tracked,
                    "item_type",
                    adapter
                        .item_type()
                        .map(|resource| resource.as_stack().clone()),
                );
                plan.track_machine(tracked, "count", adapter.count());
                plan.track_machine(tracked, "fuzzy", adapter.fuzzy());
                plan.track_machine(tracked, "inverted", adapter.inverted());
                plan.track_machine(tracked, "stored_count", adapter.client_stored_count());
            }
        }
        debug_assert_eq!(
            plan.width(),
            self.menu_plan().width(),
            "the tracked list and the plan are one layout"
        );
    }

    /// The variant's own scalar a tracked menu value reads, by name
    /// (`SyncableBoolean.create(this::getImportWithoutFilter, …)`'s getter).
    pub fn menu_value(&self, name: &str) -> Option<MenuScalar> {
        Some(match (name, &self.variant) {
            ("insert_into_frequency", QioVariant::Dashboard(dashboard)) => {
                MenuScalar::Bool(dashboard.shift_click_into_frequency())
            }
            ("import_without_filter", QioVariant::Importer(importer)) => {
                MenuScalar::Bool(importer.imports_without_filter())
            }
            ("export_without_filter", QioVariant::Exporter(exporter)) => {
                MenuScalar::Bool(exporter.exports_without_filter())
            }
            ("round_robin", QioVariant::Exporter(exporter)) => {
                MenuScalar::Bool(exporter.round_robin())
            }
            ("count", QioVariant::RedstoneAdapter(adapter)) => MenuScalar::Long(adapter.count()),
            ("fuzzy", QioVariant::RedstoneAdapter(adapter)) => MenuScalar::Bool(adapter.fuzzy()),
            ("inverted", QioVariant::RedstoneAdapter(adapter)) => {
                MenuScalar::Bool(adapter.inverted())
            }
            ("stored_count", QioVariant::RedstoneAdapter(adapter)) => {
                MenuScalar::Long(adapter.client_stored_count())
            }
            _ => return None,
        })
    }

    /// The variant's own payload value, by name (`SyncableResource.createItem(this::getItemType, …)`):
    /// the adapter's compared item as a count-1 `Option<ItemStack>`, which
    /// `MenuPlan::track_payload_machine` decodes for the payload the menu tracks.
    pub fn menu_payload(&self, name: &str) -> Option<Vec<u8>> {
        if name != "item_type" {
            return None;
        }
        let QioVariant::RedstoneAdapter(adapter) = &self.variant else {
            return None;
        };
        let stack = adapter
            .item_type()
            .map(|resource| resource.as_stack().clone());
        let mut writer = mod_api::wire::Writer::new();
        writer.put(&stack);
        Some(writer.into_bytes())
    }

    /// `TileComponentUpgrade.tickServer`, then the transit limits when an upgrade changed
    /// (`TileEntityQIOFilterHandler.recalculateUpgrades`, `TileEntityQIOFilterHandler.java:92-98`).
    pub fn tick_upgrades(&mut self, host: &mut dyn ServerHost) {
        let Some(component) = &self.upgrades else {
            return;
        };
        component.tick_server(host);
        if !component.take_recalculated() {
            return;
        }
        let Ok(speed) = i32::try_from((component.query())(upgrade_ids::SPEED)) else {
            log::error!("QIO speed upgrade count exceeds a Java int");
            return;
        };
        if let Some(handler) = self.variant.filter_handler_mut() {
            handler.recalculate_upgrades(speed);
        }
    }

    /// Writes the sustained data (`writeSustainedData`) that requires no item-ID lookup: the QIO
    /// component's colour, variant flags, exporter `round_robin_target`, and frequency/security
    /// components.
    ///
    /// Host-backed saves should call [`Self::save_with_host`], which also writes filter lists,
    /// the redstone adapter's `single_item`, upgrade slots, and flushes drive-array slots.
    pub fn save(&self, tag: &mut Compound) {
        self.variant.component().write_sustained_data(tag);
        match &self.variant {
            QioVariant::DriveArray(_) => {}
            QioVariant::Dashboard(dashboard) => dashboard.write_sustained_data(tag),
            QioVariant::Importer(importer) => importer.write_sustained_data_without_host(tag),
            QioVariant::Exporter(exporter) => {
                exporter.write_sustained_data_without_host(tag);
                exporter.save_additional(tag);
            }
            QioVariant::RedstoneAdapter(adapter) => adapter.write_sustained_data_without_host(tag),
        }
        self.save_components(tag);
    }

    /// Writes the tile's full `saveAdditional` / `writeSustainedData` payload through the level's
    /// item-ID lookup:
    /// - flushes drive-array slot metadata/contents from the active frequency (`TileEntityQIODriveArray.java:124-131`),
    /// - writes importer/exporter filter lists (`TileEntityQIOFilterHandler.java:75-78`),
    /// - writes exporter `round_robin_target` (`TileEntityQIOExporter.java:172-175`),
    /// - writes redstone adapter `single_item` (`TileEntityQIORedstoneAdapter.java:132-140`),
    /// - writes frequency, security, and upgrade components.
    pub fn save_with_host(&self, host: &dyn mod_api::LevelHost, tag: &mut Compound) {
        if let QioVariant::DriveArray(array) = &self.variant {
            self.flush_drive_array_slots(array);
        }
        self.variant.component().write_sustained_data(tag);
        match &self.variant {
            QioVariant::DriveArray(_) => {}
            QioVariant::Dashboard(dashboard) => dashboard.write_sustained_data(tag),
            QioVariant::Importer(importer) => importer.write_sustained_data(host, tag),
            QioVariant::Exporter(exporter) => {
                exporter.write_sustained_data(host, tag);
                exporter.save_additional(tag);
            }
            QioVariant::RedstoneAdapter(adapter) => adapter.write_sustained_data(host, tag),
        }
        self.save_components(tag);
        if let Some(upgrades) = &self.upgrades {
            upgrades.save_with_host(host, tag);
        }
    }

    /// Copies each active drive's in-memory contents and metadata onto its resident
    /// [`QioDriveSlot`] (`TileEntityQIODriveArray.java:124-131` pre-save flush).
    fn flush_drive_array_slots(&self, array: &QioDriveArray) {
        let (Some(store), Some(entity)) = (self.store(), self.entity) else {
            return;
        };
        for (index, slot) in array.drive_slots().iter().enumerate() {
            let key = QioDriveArray::drive_key(entity, index);
            let Some(drive) = store.drive_data(key) else {
                continue;
            };
            let Some(current) = slot.resource() else {
                log::warn!("mekanism: QIO drive {key:?} slot empty during save_with_host");
                continue;
            };
            match crate::drive::drive_stack_with(
                &current,
                drive.drive_contents(),
                drive.as_drive_metadata(),
            ) {
                Some(updated) => slot.update_save_data(&updated),
                None => {
                    log::warn!("mekanism: QIO drive {key:?} stack invalid during save_with_host");
                }
            }
        }
    }

    /// Calls `freq.saveAll()` and flushes any updated drive stacks into the block entity's
    /// container (`TileEntityQIODriveArray.java:124-131`), for server callers with `&mut dyn ServerHost`.
    pub fn flush_drive_array(&mut self, host: &mut dyn ServerHost) {
        if let QioVariant::DriveArray(_) = &self.variant
            && let Some(store) = self.store()
        {
            store.save_all(host);
            if let Some(entity) = self.entity {
                self.flush_container(host, entity);
            }
        }
    }

    /// Restores the tile's components and sustained data before its first tick.
    pub fn load(&mut self, host: &mut dyn ServerHost, tag: &Compound) {
        self.restore(host, tag);
    }

    fn restore(&mut self, host: &dyn Host, tag: &Compound) {
        self.load_sustained(host, tag);
        self.load_components(tag);
        if let Some(upgrades) = &self.upgrades {
            upgrades.load_with_host(host, tag);
        }
    }

    /// The tile's components under their own keys (`ComponentList::write`'s shape,
    /// `component/mod.rs:127-145`): `component_frequency` and `component_security`, each left out
    /// when empty (`ITileComponent.write`'s `output.discard(key)`).
    fn save_components(&self, tag: &mut Compound) {
        let mut frequency = Compound::new();
        self.frequency.save(&mut frequency);
        if !frequency.is_empty() {
            tag.insert(
                mod_api::JavaString::from(
                    mekanism_api::serialization_constants::COMPONENT_FREQUENCY,
                ),
                mod_api::Tag::Compound(frequency),
            );
        }
        let mut security = Compound::new();
        self.security.save(&mut security);
        if !security.is_empty() {
            tag.insert(
                mod_api::JavaString::from(
                    mekanism_api::serialization_constants::COMPONENT_SECURITY,
                ),
                mod_api::Tag::Compound(security),
            );
        }
    }

    /// Reads the two components' child compounds (`ComponentList::read`).
    fn load_components(&self, tag: &Compound) {
        if let Some(mod_api::Tag::Compound(child)) = tag.get(&mod_api::JavaString::from(
            mekanism_api::serialization_constants::COMPONENT_FREQUENCY,
        )) {
            self.frequency.deserialize(child);
        }
        if let Some(mod_api::Tag::Compound(child)) = tag.get(&mod_api::JavaString::from(
            mekanism_api::serialization_constants::COMPONENT_SECURITY,
        )) {
            self.security.deserialize(child);
        }
    }

    fn load_sustained(&mut self, host: &dyn Host, tag: &Compound) {
        self.variant.component_mut().read_sustained_data(tag);
        match &mut self.variant {
            QioVariant::DriveArray(_) => {}
            QioVariant::Dashboard(dashboard) => dashboard.read_sustained_data(tag),
            QioVariant::Importer(importer) => importer.read_sustained_data(host, tag),
            QioVariant::Exporter(exporter) => {
                exporter.read_sustained_data(host, tag);
                exporter.load_additional(tag);
            }
            QioVariant::RedstoneAdapter(adapter) => adapter.read_sustained_data(host, tag),
        }
    }

    // The tile's own getters, which Java's `addContainerTrackers` and its computer methods read.

    /// Whether the importer imports without filters (`getImportWithoutFilter`), `None` for
    /// another kind.
    pub fn imports_without_filter(&self) -> Option<bool> {
        match &self.variant {
            QioVariant::Importer(importer) => Some(importer.imports_without_filter()),
            _ => None,
        }
    }

    /// Whether the exporter exports without filters (`getExportWithoutFilter`).
    pub fn exports_without_filter(&self) -> Option<bool> {
        match &self.variant {
            QioVariant::Exporter(exporter) => Some(exporter.exports_without_filter()),
            _ => None,
        }
    }

    /// Whether the exporter rotates its target (`getRoundRobin`).
    pub fn round_robin(&self) -> Option<bool> {
        match &self.variant {
            QioVariant::Exporter(exporter) => Some(exporter.round_robin()),
            _ => None,
        }
    }

    /// The exporter's persisted round-robin destination (`getRoundRobinTarget`,
    /// `TileEntityQIOExporter.java:220-222`).
    pub fn round_robin_target(&self) -> Option<mekanism_helpers::SidedBlockPos> {
        match &self.variant {
            QioVariant::Exporter(exporter) => exporter.round_robin_target(),
            _ => None,
        }
    }

    /// Outcome of the exporter's most recent tick pass (`None` for non-exporters or before the
    /// first export attempt with a frequency and adjacent sink).
    pub const fn last_export_outcome(&self) -> Option<ExportOutcome> {
        self.last_export_outcome
    }

    /// Whether the dashboard sends a shift-clicked item into the network
    /// (`shiftClickIntoFrequency`).
    pub fn insert_into_frequency(&self) -> Option<bool> {
        match &self.variant {
            QioVariant::Dashboard(dashboard) => Some(dashboard.shift_click_into_frequency()),
            _ => None,
        }
    }

    /// The adapter's target item (`getItemType`).
    pub fn item_type(&self) -> Option<&ItemResource> {
        match &self.variant {
            QioVariant::RedstoneAdapter(adapter) => adapter.item_type(),
            _ => None,
        }
    }

    /// The adapter's trigger amount (`getCount`).
    pub fn count(&self) -> Option<i64> {
        match &self.variant {
            QioVariant::RedstoneAdapter(adapter) => Some(adapter.count()),
            _ => None,
        }
    }

    /// Whether the adapter's fuzzy mode is on (`getFuzzyMode`).
    pub fn fuzzy(&self) -> Option<bool> {
        match &self.variant {
            QioVariant::RedstoneAdapter(adapter) => Some(adapter.fuzzy()),
            _ => None,
        }
    }

    /// Whether the adapter's signal is inverted (`isInverted`).
    pub fn inverted(&self) -> Option<bool> {
        match &self.variant {
            QioVariant::RedstoneAdapter(adapter) => Some(adapter.inverted()),
            _ => None,
        }
    }

    /// How much the network held at the adapter's last sync (`getStoredCount`); what it holds now
    /// is [`QioRedstoneAdapter::stored`] over the store.
    pub fn client_stored_count(&self) -> Option<i64> {
        match &self.variant {
            QioVariant::RedstoneAdapter(adapter) => Some(adapter.client_stored_count()),
            _ => None,
        }
    }

    /// Whether the adapter is emitting (`isEmitting`).
    pub fn emitting(&self) -> Option<bool> {
        match &self.variant {
            QioVariant::RedstoneAdapter(adapter) => Some(adapter.emitting()),
            _ => None,
        }
    }

    /// `TileEntityQIORedstoneAdapter.getRedstoneLevel` (`:52-59`): 15 on every side but the back
    /// while `getActive() && isEmitting`, 0 otherwise; `None` for any other QIO block, which has no
    /// such method. `getActive()` is the tile's `currentActive` (`TileEntityMekanism.java:1394-1400`,
    /// set by `TileEntityQIOComponent.onUpdateServer`, `:52`), not the block state's delayed mirror.
    pub fn redstone_level(&self, side: Option<Direction>, back: Direction) -> Option<i32> {
        let QioVariant::RedstoneAdapter(adapter) = &self.variant else {
            return None;
        };
        if !self.state.lock().active.current() || !adapter.emitting() {
            return Some(0);
        }
        Some(adapter.redstone_level(side, back))
    }

    /// The drive slot's status light (`getStatus`).
    pub fn drive_status(&self, slot: usize) -> Option<DriveStatus> {
        match &self.variant {
            QioVariant::DriveArray(array) => Some(array.status(slot)),
            _ => None,
        }
    }

    /// The most items one import or export moves (`getMaxTransitCount`).
    pub fn max_transit_count(&self) -> Option<i32> {
        self.variant
            .filter_handler()
            .map(QioFilterHandler::max_transit_count)
    }

    /// The most item types one import or export moves (`getMaxTransitTypes`).
    pub fn max_transit_types(&self) -> Option<i32> {
        self.variant
            .filter_handler()
            .map(QioFilterHandler::max_transit_types)
    }

    /// The importer's or the exporter's filter list (`ITileFilterHolder.getFilterManager`).
    pub fn filter_manager(&self) -> Option<Arc<Mutex<mekanism_content::filter::FilterManager>>> {
        self.variant
            .filter_handler()
            .map(QioFilterHandler::filter_manager)
    }

    // The container, in both directions.

    /// Takes the container's slots, as the tick read them, into the tile's own slots
    /// (`QIODriveSlot.onContentsChanged`, and the window slots' save listener).
    ///
    /// A slot whose stack differs (item and components) is written into the tile's copy, which
    /// marks it the way Java's own slot write does: a drive slot records the change the next
    /// `reconcile_drives` applies, a window slot its dirty flag. Returns whether anything moved.
    pub fn absorb_container(
        &mut self,
        container: &[Option<ItemStack>],
    ) -> Result<bool, TransferError> {
        let mut changed = false;
        for (index, stack) in container.iter().enumerate() {
            let Some(slot) = self.variant.container_slot(index) else {
                break;
            };
            // A network commit can update the drive after this array's last tick.
            // Only a changed engine slot supersedes that pending save.
            if self.container.get(index) == Some(stack) {
                continue;
            }
            if slot.as_item_stack().as_ref() != stack.as_ref() {
                slot.set_contents(container_stack(stack)?, None)?;
                changed = true;
            }
        }
        self.container = container.to_vec();
        Ok(changed)
    }

    /// The slots the tile changed since [`Self::absorb_container`], as the pairs to write back
    /// into the container: a drive the network saved onto (`QioDriveSlot::update_save_data`) or a
    /// crafting window's output.
    ///
    /// The tile's copy is left unchanged, so the next tick's comparison is a no-op.
    pub fn container_writes(&self) -> Vec<(usize, Option<ItemStack>)> {
        let mut writes = Vec::new();
        for (index, snapshot) in self.container.iter().enumerate() {
            let Some(slot) = self.variant.container_slot(index) else {
                break;
            };
            let current = slot.as_item_stack();
            if &current != snapshot {
                writes.push((index, current));
            }
        }
        writes
    }

    fn read_container(
        &self,
        host: &dyn mod_api::Host,
        entity: BlockEntityRef,
    ) -> Result<Vec<Option<ItemStack>>, BlockEntityItemError> {
        (0..self.variant.container_slot_count())
            .map(|slot| entity.item_slot(host, slot as u32))
            .collect()
    }

    fn flush_container(&mut self, host: &mut dyn ServerHost, entity: BlockEntityRef) {
        let writes = self.container_writes();
        if writes.is_empty() {
            return;
        }
        let outcome = host.transaction(|host, tx| -> Result<(), BlockEntityItemError> {
            for (slot, stack) in &writes {
                entity.set_item_slot(host, tx, *slot as u32, stack.clone())?;
            }
            Ok(())
        });
        match outcome {
            Ok(()) => {
                // A later player edit may restore the exact pre-flush stack.
                for (slot, stack) in writes {
                    self.container[slot] = stack;
                }
                // `onContentsChanged` -> `markForSave` (`TileEntityQIODriveArray`'s listener).
                if let Err(error) = entity.set_changed(host) {
                    log::error!("mark QIO container changed: {error:?}");
                }
            }
            Err(error) => log::warn!(
                "mekanism: could not write a QIO slot back into the block entity's container: \
                 {error:?}"
            ),
        }
    }

    /// The inventory behind the block, which an importer pulls from and an exporter pushes to:
    /// Java's `getDirection()` and `worldPosition.relative(direction.getOpposite())`
    /// (`TileEntityQIOImporter.java:68-80`).
    fn neighbour_items(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        state: BlockState,
    ) -> Option<NeighbourItems> {
        let facing = self.attributes.facing(&*host, state)?;
        let at = offset(pos, facing.opposite());
        NeighbourItems::at(host, level, at, Some(facing))
    }

    /// One server tick (`onUpdateServer`): the container into the tile, the network, the variant's
    /// own tick, then the tile's changes back into the container. `true` asks for an update packet.
    ///
    /// The network is the frequency component's selection resolved through the manager
    /// ([`Self::resolve_network`]); no selection behaves as Java's tile with no frequency. The
    /// inventory behind the block, which only an importer and an exporter use, is built from the
    /// facing each tick (Java caches it, `TileEntityQIOImporter.java:70-80`).
    pub fn tick(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        state: BlockState,
    ) -> bool {
        self.ticks += 1;
        let game_time = self.ticks;
        if self.entity.is_none() {
            self.entity = host.block_entity(level, pos);
        }
        // `getDirection()`: what the components and the neighbour lookups read.
        if let Some(facing) = self.attributes.facing(&*host, state) {
            self.host.set_facing(facing);
        }
        if let Some(entity) = self.entity {
            if self.kind == QioKind::Dashboard {
                if let Err(error) = self.refresh_dashboard(host, level, entity) {
                    log::warn!("Could not refresh dashboard at {pos:?}: {error:?}");
                    return false;
                }
            } else {
                let snapshot = match self.read_container(host, entity) {
                    Ok(slots) => slots,
                    Err(error) => {
                        log::error!("read QIO container at {pos:?}: {error:?}");
                        return false;
                    }
                };
                if let Err(error) = self.absorb_container(&snapshot) {
                    log::error!("apply QIO container at {pos:?}: {error}");
                    return false;
                }
            }
        }
        // The network: the selected identity resolved through the manager, memoised until it
        // changes.
        let (network, identity_changed) = self.resolve_network(host);
        let derives_neighbour = matches!(self.kind, QioKind::Importer | QioKind::Exporter);
        let derived = if derives_neighbour {
            self.neighbour_items(host, level, pos, state)
        } else {
            None
        };
        let neighbour: Option<&dyn AdjacentItems> = derived
            .as_ref()
            .map(|derived| derived as &dyn AdjacentItems);
        let (needs_update, update_neighbours) = self.tick_variant(
            host,
            level,
            game_time,
            network.as_ref(),
            identity_changed,
            neighbour,
        );
        // `TileEntityQIOComponent.onUpdateServer`: every half second, `setActive(frequency != null)`.
        // The block state's write is the base tick's (`mekanism_tile::tick::run` step 7's settle).
        if game_time.rem_euclid(i64::from(TICKS_PER_HALF_SECOND)) == 0 {
            let active = network.is_some();
            let facts = self.facts;
            // The base tick applies the requested state and handles the change flag.
            self.state.lock().active.request(
                active,
                facts.is_activatable,
                facts.has_active_state,
                DEFAULT_BLOCK_DEACTIVATION_DELAY,
            );
        }
        if update_neighbours {
            self.notify_adapter_neighbours(host, level, pos, state);
        }
        if self.kind != QioKind::Dashboard
            && let Some(entity) = self.entity
        {
            self.flush_container(host, entity);
        }
        needs_update
    }

    /// `TileEntityQIORedstoneAdapter.onUpdateServer`: when the signal flips, tell the neighbours on
    /// both sides of the block except its back
    /// (`level.updateNeighborsAtExceptFromFacing(worldPosition, block, back)` and the same at
    /// `worldPosition.relative(front)`, `:117-127`).
    fn notify_adapter_neighbours(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        state: BlockState,
    ) {
        let Some(facing) = self.attributes.facing(&*host, state) else {
            return;
        };
        let back = facing.opposite();
        for at in [pos, offset(pos, facing)] {
            if let Err(error) =
                level.update_neighbors(host, at, state, NeighbourUpdate::NeighboursExcept(back))
            {
                log::error!("notify QIO redstone adapter neighbours at {at:?}: {error:?}");
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tick_variant(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        game_time: i64,
        network: Option<&SelectedNetwork>,
        identity_changed: bool,
        neighbour: Option<&dyn AdjacentItems>,
    ) -> (bool, bool) {
        // `canFunction()`: the redstone gate (`TileEntityMekanism.java:1131-1133`).
        let can_function = self
            .state
            .lock()
            .redstone
            .is_redstone_activated(self.facts.supports_redstone);
        let color = network.map(|network| network.color);
        let store = network.map(|network| &network.store);
        let mut update_neighbours = false;
        let needs_update = match &mut self.variant {
            QioVariant::DriveArray(array) => match self.entity {
                Some(entity) => {
                    if let Some(network) = network {
                        // `QIOFrequency#update`'s walk, one tick later: a changed selection (or a
                        // network that just appeared) marks every drive, so `reconcile_drives`
                        // adds each one with its slot's resource.
                        if identity_changed {
                            for slot in array.drive_slots() {
                                slot.note_changed();
                            }
                        }
                        if let Err(error) = array.reconcile_drives(host, entity, &network.store) {
                            log::warn!("mekanism: a QIO drive array's reconcile failed: {error}");
                        }
                    }
                    array.tick_server(entity, game_time, store, color)
                }
                // No handle, no drive keys: the component's colour alone, this tick.
                None => array.component.tick(game_time, color, |_| {}),
            },
            QioVariant::Dashboard(dashboard) => {
                let needs_update = dashboard.component.tick(game_time, color, |_| {});
                match network {
                    Some(network) => dashboard.store_handle().set(Arc::clone(&network.store)),
                    None => dashboard.store_handle().clear(),
                }
                needs_update | dashboard.tick_server(host, false)
            }
            QioVariant::Importer(importer) => {
                let needs_update = importer.handler.component.tick(game_time, color, |_| {});
                if let (Some(store), Some(neighbour)) = (store, neighbour) {
                    match importer.tick_server(host, store, neighbour, can_function) {
                        Ok(()) => {}
                        Err(error) => {
                            log::warn!("mekanism: a QIO importer's transfer failed: {error}")
                        }
                    }
                }
                needs_update
            }
            QioVariant::Exporter(exporter) => {
                let needs_update = exporter.handler.component.tick(game_time, color, |_| {});
                if let (Some(store), Some(neighbour)) = (store, neighbour) {
                    match exporter.tick_server_checked(
                        host,
                        store,
                        neighbour,
                        |host| level.with_random(host, |random| random.next_double()),
                        can_function,
                    ) {
                        Ok(outcome) => {
                            if let ExportOutcome::RefusedRandomStreamUnavailable {
                                candidate_types,
                            } = outcome
                            {
                                log::warn!(
                                    "mekanism: QIO exporter stopped sampling {candidate_types} types because the level random stream was unavailable"
                                );
                            }
                            self.last_export_outcome = Some(outcome);
                        }
                        Err(error) => {
                            log::warn!("mekanism: a QIO exporter's transfer failed: {error}")
                        }
                    }
                }
                needs_update
            }
            QioVariant::RedstoneAdapter(adapter) => {
                let (needs_update, update) = adapter.tick_server(game_time, store, color);
                update_neighbours = update;
                needs_update
            }
        };
        (needs_update, update_neighbours)
    }
}

/// A neighbour inventory, reached through the game's item capability (`LevelRef::capability`).
///
/// Java holds a `BlockCapabilityCache` per tile (`TileEntityQIOImporter.backInventory`); the port
/// builds this from the facing each tick the caller passes none, which costs the lookup and no
/// behaviour.
pub struct NeighbourItems {
    handler: mod_api::Capability<dyn ResourceHandler<ItemResource>>,
    slots: usize,
}

impl NeighbourItems {
    /// The item handler at `pos`, reached from `side`.
    pub fn at(
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        side: Option<Direction>,
    ) -> Option<Self> {
        let handler = level.capability(host, &ITEMS, pos, side)?;
        let slots = handler.size(host);
        Some(Self { handler, slots })
    }

    /// The handler itself, for a caller that wants its rules.
    pub fn handler(&self) -> &dyn ResourceHandler<ItemResource> {
        &*self.handler
    }
}

impl AdjacentItems for NeighbourItems {
    fn slot_count(&self, _host: &mut dyn ServerHost) -> usize {
        self.slots
    }

    fn resource(&self, host: &mut dyn ServerHost, slot: usize) -> Option<ItemResource> {
        self.handler.resource(host, slot)
    }

    fn extract(
        &self,
        slot: usize,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<i32, TransferError> {
        let amount = u32::try_from(amount).map_err(|_| TransferError::NegativeAmount(amount))?;
        let taken = self
            .handler
            .extract_at(host, tx, slot, resource, amount)
            .map_err(transfer_error)?;
        Ok(taken as i32)
    }

    fn insert(
        &self,
        resource: &ItemResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> Result<i32, TransferError> {
        let amount = u32::try_from(amount).map_err(|_| TransferError::NegativeAmount(amount))?;
        let inserted = self
            .handler
            .insert(host, tx, resource, amount)
            .map_err(transfer_error)?;
        Ok(inserted as i32)
    }
}

/// The port's transfer error for a handler that refused the call (`ResourceHandler`'s own errors
/// are Sunrise's, and the importer's paths carry [`TransferError`]).
fn transfer_error(error: TransactionError<Overanswered>) -> TransferError {
    match error {
        TransactionError::InvalidContext => TransferError::InvalidTransaction,
        other => {
            log::warn!("mekanism: a QIO transfer's neighbour refused it: {other:?}");
            TransferError::InvalidTransaction
        }
    }
}

/// The position one block along `direction`.
fn offset(pos: [i32; 3], direction: Direction) -> [i32; 3] {
    let [dx, dy, dz] = direction.normal();
    [pos[0] + dx, pos[1] + dy, pos[2] + dz]
}

/// A `LargeResourceStack` of the container's stack (`setContents`'s argument).
fn container_stack(
    stack: &Option<ItemStack>,
) -> Result<LargeResourceStack<ItemResource>, TransferError> {
    let Some(stack) = stack else {
        return Ok(LargeResourceStack::empty());
    };
    LargeResourceStack::of(ItemResource::of(stack), i64::from(stack.count()))
        .map_err(|error| TransferError::InvalidStack(error.into()))
}

/// The width of a tracked `bool` (`SyncableBoolean`).
const BOOL_SLOTS: usize = <bool as SyncValue>::WIDTH;
/// The width of a tracked `i32` (Java's `SyncableEnum` ordinal).
const INT_SLOTS: usize = <i32 as SyncValue>::WIDTH;
/// The width of a tracked `i64` (`SyncableLong`).
const LONG_SLOTS: usize = <i64 as SyncValue>::WIDTH;

/// The values the tile's components track before the base tile's
/// (`for (ITileComponent component : components)`): the security component's mode, for a block that
/// declares `AttributeSecurity` — all five QIO blocks do (`MekanismBlockTypes.java:658-699`).
fn leading_values(facts: TileFacts) -> Vec<(&'static str, usize)> {
    if facts.has_security {
        vec![("security", INT_SLOTS)]
    } else {
        Vec::new()
    }
}

/// The variant's own tracked scalars, in Java's order
/// (`TileEntityQIO{Dashboard,Importer,Exporter,RedstoneAdapter}.java`'s `addContainerTrackers`).
fn variant_extras(kind: QioKind) -> Vec<(&'static str, usize)> {
    match kind {
        QioKind::DriveArray => Vec::new(),
        QioKind::Dashboard => vec![("insert_into_frequency", BOOL_SLOTS)],
        QioKind::Importer => vec![("import_without_filter", BOOL_SLOTS)],
        QioKind::Exporter => vec![
            ("export_without_filter", BOOL_SLOTS),
            ("round_robin", BOOL_SLOTS),
        ],
        // `SyncableLong.create(getCount)`, `SyncableBoolean` for fuzzy and inverted,
        // `SyncableLong.create(getFreqStored)` (`TileEntityQIORedstoneAdapter.java:215-222`).
        QioKind::RedstoneAdapter => vec![
            ("count", LONG_SLOTS),
            ("fuzzy", BOOL_SLOTS),
            ("inverted", BOOL_SLOTS),
            ("stored_count", LONG_SLOTS),
        ],
    }
}

/// The variant's own payload values (`SyncableResource.createItem(getItemType, …)`): a property
/// index and no data slot.
fn variant_payloads(kind: QioKind) -> Vec<&'static str> {
    match kind {
        QioKind::RedstoneAdapter => vec!["item_type"],
        _ => Vec::new(),
    }
}

/// The shape of a QIO tile's menu list: the security mode, the base tile's redstone set and the
/// port-only active flag, then the variant's own values and payload.
fn shape_for(kind: QioKind, facts: TileFacts) -> MenuShape {
    let mut values = BaseValues::new(facts, &SharedState::empty());
    values.leading = leading_values(facts);
    let mut shape = values.shape();
    shape.extras = variant_extras(kind);
    shape.payloads = variant_payloads(kind);
    shape
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::drive_stack_with;
    use mekanism_blocks::content::blocktype::types::block_type;
    use mekanism_components::data::SecurityModeName;
    use mekanism_components::qio::{DriveCapacity, DriveContents, DriveMetadata};
    use mekanism_security::frequency::manager;
    use mekanism_security::{Frequency, FrequencyIdentity};
    use mekanism_tile::component::frequency::FrequencyBinding;
    use mod_api::prelude::*;
    use mod_api::testing::FakeHost;

    /// `QioKind::of` names the five and nothing else.
    #[test]
    fn the_five_ids_are_the_ones_this_value_drives() {
        for id in QIO_IDS {
            let kind = QioKind::of(id).expect("a QIO id");
            assert_eq!(kind.block_id(), id);
        }
        assert_eq!(QioKind::of("mekanism:enrichment_chamber"), None);
    }

    /// The five block types resolve, and their menu and container counts are Java's.
    #[test]
    fn the_five_block_types_carry_their_java_slot_counts() {
        for id in QIO_IDS {
            let block_type = block_type(id).expect("a declared QIO block type");
            let kind = QioKind::of(id).expect("a QIO kind");
            // `MekanismTileContainer.addSlots` order: the upgrade window, then the tile's slots.
            match kind {
                QioKind::DriveArray => {
                    assert_eq!(kind.menu_slots(), 12);
                    assert_eq!(kind.container_slots(), 12);
                }
                QioKind::Dashboard => {
                    assert_eq!(kind.menu_slots(), 30);
                    assert_eq!(kind.container_slots(), 30);
                }
                // MekanismTileContainer.java:77-90 skips the exporter's null container slot
                // (InternalInventorySlot.java:19-23). Only the two upgrade positions remain.
                QioKind::Importer | QioKind::Exporter => {
                    assert_eq!(kind.menu_slots(), 2);
                    assert_eq!(kind.container_slots(), 0);
                }
                QioKind::RedstoneAdapter => {
                    assert_eq!(kind.menu_slots(), 0);
                    assert_eq!(kind.container_slots(), 0);
                }
            }
            assert!(block_type.has::<mekanism_blocks::attribute::types::AttributeGui>());
        }
    }

    /// A fake host with `minecraft:stone` resolved and a block entity standing at the origin.
    fn host() -> FakeHost {
        let mut host = FakeHost::new();
        let id = mod_api::Identifier::parse("minecraft:stone").expect("a valid id");
        let _ = host.registries.resolve_items([id.clone()]);
        host.level.block_entity([0, 0, 0]);
        host
    }

    /// A QIO tile of `id`, built the way the family builds it.
    fn qio_tile(host: &mut FakeHost, id: &str) -> QioTile {
        let block_type = block_type(id).expect("a declared QIO block type");
        QioTile::new(block_type, None, &*host).expect("a QIO tile value")
    }

    #[test]
    fn network_commit_between_array_ticks_reaches_the_engine_drive() {
        let mut fake = host();
        let mut tile = qio_tile(&mut fake, QioKind::DriveArray.block_id());
        let entity = fake.block_entity(fake.level.level(), [0, 0, 0]).unwrap();
        let empty = drive(&mut fake, 64, 4);
        let mut host = mekanism_test_host::TestHost::from(fake);
        host.slots
            .insert((entity, 0), Ok(Some(empty.as_stack().clone())));
        let before = [Some(empty.as_stack().clone())];
        tile.absorb_container(&before).unwrap();
        let store = QioStore::new(Arc::new(crate::global_lookup::QioGlobalItemLookup::new()));
        array(&tile)
            .reconcile_drives(&mut host, entity, &store)
            .unwrap();
        let stone = ItemResource::of(&ItemStack::of(empty.item()));
        host.transaction(|host, tx| store.mass_insert(host, tx, &stone, 7))
            .unwrap();

        assert!(!tile.absorb_container(&before).unwrap());
        tile.flush_container(&mut host, entity);
        let saved = entity.item_slot(&host, 0).unwrap().unwrap();
        let metadata = saved
            .get(&mekanism_components::qio::DriveMetadataComponent)
            .unwrap();
        assert_eq!((metadata.count, metadata.types), (7, 1));
        let contents = saved
            .get(&mekanism_components::qio::DriveContentsComponent)
            .unwrap();
        assert_eq!(contents.entries()[0].1, 7);
        // Substituting the original empty drive after the flush is a real edit.
        assert!(tile.absorb_container(&before).unwrap());
        assert_eq!(array(&tile).drive_slots()[0].resource(), Some(empty));
    }

    #[test]
    fn failed_drive_slot_read_never_returns_an_empty_slot_snapshot() {
        // TileEntityQIODriveArray.java:56-64 reads its twelve resident slots.
        let mut host = host();
        let tile = qio_tile(&mut host, QioKind::DriveArray.block_id());
        let entity = host.block_entity(host.level.level(), [0, 0, 0]).unwrap();
        let mut drive = mekanism_test_host::TestHost::from(host);
        drive.slots.insert((entity, 0), Ok(None));
        drive
            .slots
            .insert((entity, 1), Err(BlockEntityItemError::Stale));
        assert_eq!(
            tile.read_container(&drive, entity),
            Err(BlockEntityItemError::Stale)
        );
    }

    // PacketQIOClearCraftingWindow.java:35–44 dispatches to the chosen grid. Only
    // the amount the destination accepts leaves that grid.
    #[test]
    fn clearing_a_grid_moves_only_the_two_items_that_fit() {
        use mekanism_api::resource::TransferError;
        use mekanism_menus::slot::{MenuSlot, PlayerInventory, PlayerSlot};
        struct Hotbar(Mutex<Option<ItemStack>>);
        impl PlayerInventory for Hotbar {
            fn stack(&self, _: &dyn mod_api::Host, index: usize) -> Option<ItemStack> {
                assert_eq!(index, 0);
                self.0.lock().unwrap().clone()
            }
            fn set_stack(
                &self,
                _: &mut dyn ServerHost,
                _: &mod_api::TransactionContext,
                index: usize,
                stack: Option<ItemStack>,
            ) -> Result<(), TransferError> {
                assert_eq!(index, 0);
                *self.0.lock().unwrap() = stack;
                Ok(())
            }
            fn max_stack_size(
                &self,
                _: &dyn mod_api::Host,
                _: &PlayerSlot,
                _: &ItemResource,
            ) -> i32 {
                64
            }
        }
        let mut host = host();
        host.registries.item_component(
            "minecraft:stone",
            "minecraft:max_stack_size",
            mod_api::Tag::Int(64),
        );
        let tile = qio_tile(&mut host, QioKind::Dashboard.block_id());
        let QioVariant::Dashboard(dashboard) = tile.variant() else {
            unreachable!()
        };
        let item = host
            .item_key(&mod_api::Identifier::parse("minecraft:stone").unwrap())
            .unwrap();
        let resource = ItemResource::of(&ItemStack::new(item, 1).unwrap());
        for window in dashboard.windows() {
            window
                .input_slot(0)
                .set_contents(LargeResourceStack::of(resource.clone(), 5).unwrap(), None)
                .unwrap();
        }
        let hotbar = Hotbar(Mutex::new(ItemStack::new(item, 62)));
        let viewer = crate::menu::QioItemViewer::new(
            dashboard.store_handle(),
            dashboard.windows().to_vec(),
            true,
        );
        viewer
            .clear_crafting_window(
                &mut host,
                1,
                true,
                &hotbar,
                &[MenuSlot::Player(PlayerSlot::hot_bar(0, [0, 0]))],
            )
            .unwrap();
        assert_eq!(hotbar.0.lock().unwrap().as_ref().unwrap().count(), 64);
        let amounts: Vec<_> = dashboard
            .windows()
            .iter()
            .map(|w| w.input_slot(0).amount_as_int())
            .collect();
        assert_eq!(amounts, [5, 3, 5]);
    }

    /// A base drive's resource (`mekanism:qio_drive_base`'s 16 000 count and 128 types,
    /// `MekanismBlocks`' drive tier table).
    fn drive(host: &mut FakeHost, count: i64, types: i32) -> ItemResource {
        let id = mod_api::Identifier::parse("minecraft:stone").expect("a valid id");
        let key = host.item_key(&id).expect("resolved item");
        let stone = ItemResource::of(&ItemStack::new(key, 1).expect("one item"));
        drive_stack_with(
            &stone,
            DriveContents::EMPTY,
            DriveMetadata {
                count: 0,
                types: 0,
                capacity: DriveCapacity { count, types },
            },
        )
        .expect("a drive stack takes its metadata")
    }

    /// A drive slot holding `resource`, one deep.
    fn slot_with(slot: &Arc<QioDriveSlot>, resource: &ItemResource) {
        slot.slot()
            .set_contents(
                LargeResourceStack::of(resource.clone(), 1).expect("one drive"),
                None,
            )
            .expect("the slot takes one drive");
    }

    /// The tile's drive array variant, or a panic for another kind.
    fn array(tile: &QioTile) -> &QioDriveArray {
        let QioVariant::DriveArray(array) = tile.variant() else {
            panic!("a drive array tile");
        };
        array
    }

    /// `ManagerBinding` with no place answers the trait's "nothing": `select` and `refresh`
    /// `None`, `remove` false and `deactivate` no change. The place is the level and block entity a
    /// tile learns at its first tick (`docs/gaps/port-w59.md`).
    #[test]
    fn a_manager_binding_answers_nothing_until_its_place_is_set() {
        let mut host = host();
        let owner: mekanism_tile::component::frequency::OwnerLookup = Arc::new(|| Some(1));
        let binding = ManagerBinding::<QioFrequency>::new(owner);
        let identity =
            FrequencyIdentity::named("storage", SecurityModeName::Public, Some(1)).expect("a name");
        assert!(
            binding
                .select(&mut host, FrequencyType::Qio, &identity, Some(1))
                .is_none(),
            "no place, no selection"
        );
        assert!(
            binding
                .refresh(&mut host, FrequencyType::Qio, &identity)
                .is_none(),
            "no place, no re-check"
        );
        assert!(
            !binding.remove(&mut host, FrequencyType::Qio, &identity, Some(1)),
            "no place, no removal"
        );
        binding.deactivate(&mut host, FrequencyType::Qio, &identity);
        assert_eq!(binding.current(), None);
        assert_eq!(binding.owner_uuid(), Some(1));
    }

    // Hold this lock across each entire world lifecycle in tests using the global manager.
    static WORLD_LOCK: Mutex<()> = Mutex::new(());

    struct TestWorlds(std::path::PathBuf);

    impl Drop for TestWorlds {
        fn drop(&mut self) {
            manager::reset();
            crate::global_lookup::reset();
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Drive holders join and leave one frequency (QIOFrequency.java:521–556).
    /// Each basic drive contributes 16,000 items and 128 types (MekanismItems.java:116).
    #[test]
    fn arrays_share_a_manager_backed_frequency_saved_with_the_world() {
        let _lock = WORLD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!(
            "mekanism-qio-{}",
            crate::global_lookup::random_uuid().expect("OS entropy")
        ));
        std::fs::create_dir(&dir).expect("create isolated test root");
        let worlds = TestWorlds(dir);
        let mut host = host();
        host.players.set_profile(1, "Owner");
        host.world_dir = Some(worlds.0.join("first"));
        let open = |host: &FakeHost| {
            assert!(manager::server_load(host));
            assert!(crate::frequency::register_frequencies(host));
        };
        open(&host);
        let kind = FrequencyType::Qio;
        let identity =
            FrequencyIdentity::named("storage", SecurityModeName::Public, Some(1)).unwrap();
        let mut first = qio_tile(&mut host, "mekanism:qio_drive_array");
        let mut second = qio_tile(&mut host, "mekanism:qio_drive_array");
        first
            .frequency
            .set_frequency_from_data(&mut host, kind, &identity, Some(1));
        assert_eq!(first.frequency.identity(kind), None);

        let level = host.level.level();
        host.level.block_entity([1, 0, 0]);
        let drive = drive(&mut host, 16_000, 128);
        for (index, tile) in [&mut first, &mut second].into_iter().enumerate() {
            tile.learn_place(&mut host, level, [index as i32, 0, 0]);
            tile.frequency
                .set_frequency_from_data(&mut host, kind, &identity, Some(1));
            assert_eq!(
                tile.binding.refresh(&mut host, kind, &identity).as_ref(),
                Some(&identity)
            );
            slot_with(&array(tile).drive_slots()[index], &drive);
            let (network, changed) = tile.resolve_network(&mut host);
            tile.tick_variant(&mut host, level, 1, network.as_ref(), changed, None);
        }
        let store = first.store().expect("first array joined");
        assert!(Arc::ptr_eq(
            &store,
            &second.store().expect("second array joined")
        ));
        assert_eq!(
            (store.total_count_capacity(), store.total_type_capacity()),
            (32_000, 256)
        );

        // Five stone in the network (they land in the first drive, which joined first), then the
        // first array leaves the frequency: `QIOFrequency#onDeactivate` removes its drive with
        // `(update_item_map = true, save_data_to_key = true)`, so the contents go back onto the
        // stack (`QIOFrequency.java:520-534`).
        let stone = drive.as_stack().clone();
        let stone = ItemResource::of(&stone);
        host.transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                store.mass_insert(host, tx, &stone, 5)?;
                Ok(())
            },
        )
        .expect("the network takes five stone");
        first.frequency.unset_frequency(&mut host, kind);
        assert_eq!(first.binding.current(), None);
        assert_eq!(store.total_type_capacity(), 128);
        let written = array(&first).drive_slots()[0]
            .resource()
            .expect("the drive is back on its slot");
        assert_eq!(
            QioDriveSlot::drive_metadata(&written),
            Some(DriveMetadata {
                count: 5,
                types: 1,
                capacity: DriveCapacity {
                    count: 16_000,
                    types: 128,
                },
            }),
            "the network's contents are saved onto the drive"
        );
        assert_eq!(
            store.total_count_capacity(),
            16_000,
            "the second array stays"
        );

        // A player takes the second array's drive out: `QIODriveSlot.onContentsChanged` removes it
        // with `(true, false)` — the drive leaves the network, and its capacity with it.
        array(&second).drive_slots()[1]
            .slot()
            .set_contents(LargeResourceStack::empty(), None)
            .expect("the slot empties");
        array(&second).drive_slots()[1].note_changed();
        array(&second)
            .reconcile_drives(&mut host, second.entity.unwrap(), &store)
            .expect("removing a drive journals");
        assert_eq!(store.total_count_capacity(), 0);

        assert!(manager::save_dirty(&host) > 0);
        drop((first, second, store));
        for (folder, expected) in [("first", Some(&identity)), ("second", None)] {
            manager::reset();
            crate::global_lookup::reset();
            host.world_dir = Some(worlds.0.join(folder));
            open(&host);
            let stored = with_manager(|manager| {
                manager
                    .frequency::<QioFrequency>(&host, kind, &identity, Some(1))
                    .and_then(|frequency| frequency.base().identity())
            })
            .expect("open world");
            assert_eq!(stored.as_ref(), expected);
        }
    }

    /// The four menus' tracked widths are Java's trackers plus the port's active flag: the
    /// security mode (1), the redstone set for a block with `AttributeRedstone` (3), `active` (1)
    /// and the variant's own (`TileEntityQIO{Importer,Exporter,RedstoneAdapter,Dashboard}.java`).
    ///
    /// The adapter's two `long`s are two `i32` slots each (`SyncableLong`, port `SyncValue`), so
    /// its row is 8, not the four one-slot values the planning brief counted.
    #[test]
    fn every_qio_menu_tracks_java_s_values_in_its_own_width() {
        let mut host = host();
        let expected = [
            (QioKind::DriveArray, 2),
            (QioKind::Dashboard, 3),
            (QioKind::Importer, 6),
            (QioKind::Exporter, 7),
            (QioKind::RedstoneAdapter, 8),
        ];
        for (kind, width) in expected {
            let tile = qio_tile(&mut host, kind.block_id());
            let mut tracked = TrackedList::new();
            tile.track_container(&mut tracked);
            assert_eq!(
                tracked.next_slot(),
                width,
                "{}: the tracked list's width",
                kind.block_id()
            );
            assert_eq!(
                tile.menu_plan().width(),
                width,
                "{}: the plan and the list are one layout",
                kind.block_id()
            );
            assert_eq!(
                QioTile::menu_width(block_type(kind.block_id()).unwrap()),
                Some(width)
            );
        }

        // The values, by name, are the getters Java tracks: the port-only `active` is the base
        // list's, and the variant's own are the four `addContainerTrackers`.
        let adapter = qio_tile(&mut host, "mekanism:qio_redstone_adapter");
        assert_eq!(adapter.menu_value("count"), Some(MenuScalar::Long(0)));
        assert_eq!(adapter.menu_value("fuzzy"), Some(MenuScalar::Bool(false)));
        assert_eq!(
            adapter.menu_value("inverted"),
            Some(MenuScalar::Bool(false))
        );
        assert_eq!(
            adapter.menu_value("stored_count"),
            Some(MenuScalar::Long(0))
        );
        assert!(adapter.menu_payload("item_type").is_some());
        let importer = qio_tile(&mut host, "mekanism:qio_importer");
        assert_eq!(
            importer.menu_value("import_without_filter"),
            Some(MenuScalar::Bool(true)),
            "`DEFAULT_IMPORT_WITHOUT_FILTER`"
        );
        let exporter = qio_tile(&mut host, "mekanism:qio_exporter");
        assert_eq!(
            exporter.menu_value("round_robin"),
            Some(MenuScalar::Bool(false))
        );
        let dashboard = qio_tile(&mut host, "mekanism:qio_dashboard");
        assert_eq!(
            dashboard.menu_value("insert_into_frequency"),
            Some(MenuScalar::Bool(true))
        );
    }

    /// The two components save and load under their own keys: the frequency's selected identity
    /// under `component_frequency`, and the security component's mode and owner under
    /// `component_security` (`ComponentList::write`'s shape, `TileComponentSecurity`'s key table).
    #[test]
    fn the_two_components_round_trip_under_their_own_keys() {
        use mekanism_api::security::SecurityMode;

        let mut host = host();
        let tile = qio_tile(&mut host, "mekanism:qio_drive_array");
        let identity =
            FrequencyIdentity::named("storage", SecurityModeName::Public, Some(1)).expect("a name");
        let mut frequency = Compound::new();
        frequency.insert(
            mod_api::JavaString::from(FrequencyType::Qio.name()),
            identity.to_tag(),
        );
        let mut components = Compound::new();
        components.insert(
            mod_api::JavaString::from(mekanism_api::serialization_constants::COMPONENT_FREQUENCY),
            mod_api::Tag::Compound(frequency),
        );
        tile.load_components(&components);
        assert_eq!(
            tile.frequency().identity(FrequencyType::Qio),
            Some(identity.clone())
        );

        tile.security().set_mode(SecurityMode::Private);
        tile.security().set_owner_uuid(&mut host, Some(7));

        let mut saved = Compound::new();
        tile.save(&mut saved);
        let Some(mod_api::Tag::Compound(frequency)) = saved.get(&mod_api::JavaString::from(
            mekanism_api::serialization_constants::COMPONENT_FREQUENCY,
        )) else {
            panic!("component_frequency");
        };
        assert!(frequency.get(&mod_api::JavaString::from("qio")).is_some());
        let Some(mod_api::Tag::Compound(security)) = saved.get(&mod_api::JavaString::from(
            mekanism_api::serialization_constants::COMPONENT_SECURITY,
        )) else {
            panic!("component_security");
        };
        assert_eq!(
            security.get(&mod_api::JavaString::from(
                mekanism_api::serialization_constants::SECURITY_MODE
            )),
            Some(&mod_api::Tag::String(mod_api::JavaString::from("private")))
        );
        assert!(
            security
                .get(&mod_api::JavaString::from(
                    mekanism_api::serialization_constants::OWNER_UUID
                ))
                .is_some()
        );

        let loaded = qio_tile(&mut host, "mekanism:qio_drive_array");
        loaded.load_components(&saved);
        assert_eq!(
            loaded.frequency().identity(FrequencyType::Qio),
            Some(identity)
        );
        assert_eq!(loaded.security().mode(), SecurityMode::Private);
        assert_eq!(loaded.security().owner_uuid(), Some(7));
    }

    fn test_host_with_stone() -> (mekanism_test_host::TestHost, ItemResource) {
        let mut host = mekanism_test_host::TestHost::default();
        let id = mod_api::Identifier::parse("minecraft:stone").expect("valid id");
        host.fake.registries.resolve_items([id.clone()]).unwrap();
        host.fake.registries.item_component(
            "minecraft:stone",
            "minecraft:max_stack_size",
            mod_api::Tag::Int(64),
        );
        let key = host.fake.item_key(&id).expect("stone key");
        let stone = ItemResource::of(&ItemStack::new(key, 1).expect("one stone"));
        (host, stone)
    }

    /// TileEntityQIOExporter.java:101-133, 305-360: exporting into a real partially full `ITEMS`
    /// sink moves only the room that fits, preserves the undispatched amount atomically across
    /// ticks, and rolls back both endpoints if an enclosing transaction aborts.
    #[test]
    fn exporter_pushes_to_real_partially_full_sink_and_preserves_undispatched_remainder() {
        let (mut host, stone) = test_host_with_stone();
        let level = host.fake.level.level();
        let sink_pos = [0, 64, 1];
        host.fake.level.set_block(sink_pos, "minecraft:chest");
        let chest_be = host.fake.level.block_entity(sink_pos).with_items(1);
        chest_be.items.as_mut().unwrap().slots[0] = stone.to_stack(47);

        let store = crate::frequency::QioStore::new(Arc::new(
            crate::global_lookup::QioGlobalItemLookup::new(),
        ));
        let drive_res = drive_stack_with(
            &stone,
            DriveContents::EMPTY,
            DriveMetadata {
                count: 0,
                types: 0,
                capacity: DriveCapacity {
                    count: 1_000,
                    types: 16,
                },
            },
        )
        .expect("drive stack");
        let drive_slot = QioDriveSlot::new(0, 0, 0);
        drive_slot
            .slot()
            .set_contents(LargeResourceStack::of(drive_res.clone(), 1).unwrap(), None)
            .unwrap();
        host.fake.level.block_entity([5, 64, 5]);
        let array_entity = host.block_entity(level, [5, 64, 5]).expect("array entity");
        store
            .add_drive(
                &mut host,
                crate::drive::QioDriveKey::new(array_entity, 0),
                drive_slot,
                &drive_res,
            )
            .expect("add drive");
        host.transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                assert_eq!(store.mass_insert(host, tx, &stone, 100)?, 100);
                Ok(())
            },
        )
        .expect("seed 100 stone");

        let mut tile = QioTile::new(
            block_type("mekanism:qio_exporter").expect("exporter type"),
            None,
            &host,
        )
        .expect("exporter tile");
        let QioVariant::Exporter(exporter) = tile.variant_mut() else {
            unreachable!()
        };
        exporter.toggle_export_without_filter(|| {});

        let network = SelectedNetwork {
            store: Arc::clone(&store),
            color: EnumColor::Aqua,
        };
        let neighbour = NeighbourItems::at(&mut host, level, sink_pos, Some(Direction::North))
            .expect("real chest ITEMS capability");

        // Aborted outer transaction must roll back both sink and QIO frequency.
        let aborted = host.transaction(|host, _| -> Result<(), ()> {
            tile.tick_variant(host, level, 1, Some(&network), false, Some(&neighbour));
            Err(())
        });
        assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
        assert_eq!(store.stored(&stone), 100);
        assert_eq!(
            host.fake
                .level
                .block_entity_at(sink_pos)
                .unwrap()
                .items
                .as_ref()
                .unwrap()
                .slots[0]
                .as_ref()
                .map(ItemStack::count),
            Some(47)
        );
        // Reset delay after aborted transaction (delay is plain tile memory, not journaled).
        let marker = tile.save_marker();
        let QioVariant::Exporter(exporter) = tile.variant_mut() else {
            unreachable!()
        };
        *exporter = QioExporter::new(marker);
        exporter.toggle_export_without_filter(|| {});

        // Committed pass moves exactly 17 (64 - 47), preserving 83 in QIO.
        tile.tick_variant(&mut host, level, 1, Some(&network), false, Some(&neighbour));
        assert_eq!(
            tile.last_export_outcome(),
            Some(ExportOutcome::Completed {
                moved: 17,
                types_moved: 1,
            })
        );
        assert_eq!(store.stored(&stone), 83);
        assert_eq!(
            host.fake
                .level
                .block_entity_at(sink_pos)
                .unwrap()
                .items
                .as_ref()
                .unwrap()
                .slots[0]
                .as_ref()
                .map(ItemStack::count),
            Some(64)
        );

        // Next 10 ticks count down MAX_DELAY without moving anything; after freeing 10 space,
        // the following pass dispatches exactly 10 more and preserves 73.
        for tick in 2..=11 {
            tile.tick_variant(
                &mut host,
                level,
                tick,
                Some(&network),
                false,
                Some(&neighbour),
            );
            assert_eq!(
                tile.last_export_outcome(),
                Some(ExportOutcome::Completed {
                    moved: 0,
                    types_moved: 0,
                })
            );
        }
        host.fake
            .level
            .block_entity(sink_pos)
            .items
            .as_mut()
            .unwrap()
            .slots[0] = stone.to_stack(54);
        tile.tick_variant(
            &mut host,
            level,
            12,
            Some(&network),
            false,
            Some(&neighbour),
        );
        assert_eq!(
            tile.last_export_outcome(),
            Some(ExportOutcome::Completed {
                moved: 10,
                types_moved: 1,
            })
        );
        assert_eq!(store.stored(&stone), 73);
        assert_eq!(
            host.fake
                .level
                .block_entity_at(sink_pos)
                .unwrap()
                .items
                .as_ref()
                .unwrap()
                .slots[0]
                .as_ref()
                .map(ItemStack::count),
            Some(64)
        );
    }

    /// TileEntityQIOExporter.java:326-340: draw only for candidates visited before quota.
    #[test]
    fn exporter_samples_the_live_level_only_until_its_type_quota() {
        let (mut host, stone) = test_host_with_stone();
        let level = host.fake.level.level();
        let sink_pos = [0, 64, 1];
        host.fake.level.set_block(sink_pos, "minecraft:chest");
        host.fake.level.block_entity(sink_pos).with_items(1);

        let store = crate::frequency::QioStore::new(Arc::new(
            crate::global_lookup::QioGlobalItemLookup::new(),
        ));
        let drive_res = drive_stack_with(
            &stone,
            DriveContents::EMPTY,
            DriveMetadata {
                count: 0,
                types: 0,
                capacity: DriveCapacity {
                    count: 10_000,
                    types: 256,
                },
            },
        )
        .expect("drive stack");
        let drive_slot = QioDriveSlot::new(0, 0, 0);
        drive_slot
            .slot()
            .set_contents(LargeResourceStack::of(drive_res.clone(), 1).unwrap(), None)
            .unwrap();
        host.fake.level.block_entity([5, 64, 5]);
        let array_entity = host.block_entity(level, [5, 64, 5]).expect("array entity");
        store
            .add_drive(
                &mut host,
                crate::drive::QioDriveKey::new(array_entity, 0),
                drive_slot,
                &drive_res,
            )
            .expect("add drive");

        // 101 distinct component-patched forms exceed MAX_EJECT_ATTEMPTS (100).
        host.transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                for variant in 0..101_i32 {
                    let mut stack = stone.to_stack(1).expect("stone stack");
                    stack
                        .apply_components(&Compound::from([(
                            "minecraft:custom_model_data".into(),
                            mod_api::Tag::Int(variant),
                        )]))
                        .expect("patch stack");
                    let form = ItemResource::of(&stack);
                    assert_eq!(store.mass_insert(host, tx, &form, 1)?, 1);
                }
                Ok(())
            },
        )
        .expect("seed 101 forms");
        assert_eq!(store.total_types(), 101);

        let mut tile = QioTile::new(
            block_type("mekanism:qio_exporter").expect("exporter type"),
            None,
            &host,
        )
        .expect("exporter tile");
        let QioVariant::Exporter(exporter) = tile.variant_mut() else {
            unreachable!()
        };
        exporter.toggle_export_without_filter(|| {});

        let network = SelectedNetwork {
            store: Arc::clone(&store),
            color: EnumColor::Red,
        };
        let neighbour = NeighbourItems::at(&mut host, level, sink_pos, Some(Direction::North))
            .expect("real chest ITEMS capability");
        tile.tick_variant(&mut host, level, 1, Some(&network), false, Some(&neighbour));

        assert_eq!(
            tile.last_export_outcome(),
            Some(ExportOutcome::RefusedRandomStreamUnavailable {
                candidate_types: 101,
            })
        );
        assert_eq!(store.total_count(), 101);
        assert_eq!(
            host.fake
                .level
                .block_entity_at(sink_pos)
                .unwrap()
                .items
                .as_ref()
                .unwrap()
                .slots[0],
            None
        );

        // Java Random(5189) gives 0.999980538 then 0.098714410. At 100/101 the
        // first candidate is skipped and the second fills the one-type quota.
        let mut candidates = Vec::new();
        store.for_all_stored_types(|item, _| candidates.push(item.clone()));
        host.server_level_randoms
            .insert(level, mod_api::LegacyRandomSource::new(5189));
        for tick in 2..=12 {
            tile.tick_variant(
                &mut host,
                level,
                tick,
                Some(&network),
                false,
                Some(&neighbour),
            );
        }
        assert_eq!(
            tile.last_export_outcome(),
            Some(ExportOutcome::Completed {
                moved: 1,
                types_moved: 1
            })
        );
        assert_eq!(store.total_count(), 100);
        assert_eq!(store.stored(&candidates[0]), 1);
        assert_eq!(store.stored(&candidates[1]), 0);
        let items = host
            .fake
            .level
            .block_entity_at(sink_pos)
            .unwrap()
            .items
            .as_ref()
            .unwrap();
        let stack = items.slots[0].as_ref().unwrap();
        assert_eq!(stack.count(), 1);
        assert_eq!(ItemResource::of(stack), candidates[1]);
        let mut probe = mod_api::LegacyRandomSource::new(5189);
        mod_api::RandomSource::next_double(&mut probe);
        mod_api::RandomSource::next_double(&mut probe);
        assert_eq!(
            level.with_random(&mut host, |r| r.next_long()),
            Some(mod_api::RandomSource::next_long(&mut probe))
        );
    }

    /// P43 persistence findings:
    /// 1. Importer & exporter persist `filter_manager` (`TileEntityQIOFilterHandler.java:75-84`).
    /// 2. Exporter persists `round_robin_target` and clears it on `toggle_round_robin`
    ///    (`TileEntityQIOExporter.java:172-181, 236-240`).
    /// 3. Redstone adapter persists `single_item` in `save_with_host`
    ///    (`TileEntityQIORedstoneAdapter.java:132-140`).
    /// 4. Drive array `save_with_host` flushes active drive data onto its `QioDriveSlot`
    ///    (`TileEntityQIODriveArray.java:124-131`).
    #[test]
    fn p43_qio_tiles_persist_filters_round_robin_target_adapter_item_and_flush_drives() {
        use mekanism_content::filter::FilterKind;
        use mekanism_content::filter::qio::{QioItemStackFilter, QioTagFilter};
        use mekanism_helpers::SidedBlockPos;

        let (mut host, stone) = test_host_with_stone();
        let item_filter =
            FilterKind::QioItemStack(QioItemStackFilter::with(true, Some(stone.clone()), true));
        let tag_filter = FilterKind::QioTag(QioTagFilter::with(true, "c:ingots".to_owned()));

        // 1 & 2. Importer and Exporter filter lists + Exporter round_robin_target.
        for id in ["mekanism:qio_importer", "mekanism:qio_exporter"] {
            let bt = block_type(id).expect("qio block");
            let mut tile = QioTile::new(bt, None, &host).expect("tile");
            {
                let fm = tile.filter_manager().expect("filter manager");
                let mut guard = fm.lock().unwrap();
                assert!(guard.add_filter(item_filter.clone()));
                assert!(guard.add_filter(tag_filter.clone()));
            }
            if let QioVariant::Exporter(exporter) = tile.variant_mut() {
                exporter.toggle_round_robin(|| {});
                exporter.set_round_robin_target(Some(SidedBlockPos::new(-913, Direction::West)));
            }
            let mut saved = Compound::new();
            let level_host: &dyn mod_api::LevelHost = &host.fake;
            tile.save_with_host(level_host, &mut saved);

            let loaded = QioTile::new(bt, Some(&saved), &host).expect("reloaded tile");
            let loaded_filters = loaded
                .filter_manager()
                .unwrap()
                .lock()
                .unwrap()
                .filters()
                .to_vec();
            assert_eq!(
                loaded_filters,
                vec![item_filter.clone(), tag_filter.clone()]
            );
            if id == "mekanism:qio_exporter" {
                assert_eq!(loaded.round_robin(), Some(true));
                assert_eq!(
                    loaded.round_robin_target(),
                    Some(SidedBlockPos::new(-913, Direction::West))
                );
                let mut toggled = loaded;
                let QioVariant::Exporter(exporter) = toggled.variant_mut() else {
                    unreachable!()
                };
                exporter.toggle_round_robin(|| {});
                assert_eq!(toggled.round_robin(), Some(false));
                assert_eq!(toggled.round_robin_target(), None);
            }
        }

        // 3. Redstone adapter saves `single_item` through `&dyn LevelHost`.
        let adapter_bt = block_type("mekanism:qio_redstone_adapter").expect("adapter type");
        let mut adapter_tile = QioTile::new(adapter_bt, None, &host).expect("adapter");
        if let QioVariant::RedstoneAdapter(adapter) = adapter_tile.variant_mut() {
            adapter.set_item_type(Some(stone.clone()), || {});
            adapter.set_count(512, || {});
            adapter.set_fuzzy(true, || {});
            adapter.set_inverted(true, || {});
        }
        let mut adapter_saved = Compound::new();
        let level_host: &dyn mod_api::LevelHost = &host.fake;
        adapter_tile.save_with_host(level_host, &mut adapter_saved);
        assert!(
            adapter_saved
                .get(&mod_api::JavaString::from(
                    mekanism_api::serialization_constants::SINGLE_ITEM
                ))
                .is_some()
        );
        let reloaded_adapter =
            QioTile::new(adapter_bt, Some(&adapter_saved), &host).expect("reloaded adapter");
        assert_eq!(reloaded_adapter.item_type(), Some(&stone));
        assert_eq!(reloaded_adapter.count(), Some(512));
        assert_eq!(reloaded_adapter.fuzzy(), Some(true));
        assert_eq!(reloaded_adapter.inverted(), Some(true));

        // 4. Drive array `save_with_host` flushes active drive data onto its `QioDriveSlot`.
        let array_bt = block_type("mekanism:qio_drive_array").expect("array type");
        let mut array_tile = QioTile::new(array_bt, None, &host).expect("array");
        let level = host.fake.level.level();
        host.fake.level.block_entity([2, 64, 2]);
        let entity = host.block_entity(level, [2, 64, 2]).expect("array entity");
        array_tile.entity = Some(entity);
        let store = crate::frequency::QioStore::new(Arc::new(
            crate::global_lookup::QioGlobalItemLookup::new(),
        ));
        let empty_drive = drive_stack_with(
            &stone,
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
        .expect("empty drive");
        let slot0 = Arc::clone(&array(&array_tile).drive_slots()[0]);
        slot_with(&slot0, &empty_drive);
        store
            .add_drive(
                &mut host,
                QioDriveArray::drive_key(entity, 0),
                Arc::clone(&slot0),
                &empty_drive,
            )
            .expect("attach drive");
        host.transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                assert_eq!(store.mass_insert(host, tx, &stone, 7)?, 7);
                Ok(())
            },
        )
        .expect("insert 7 stone");
        // Overwrite slot stack with stale zero metadata to prove `save_with_host` flushes it.
        slot0.update_save_data(&empty_drive);
        assert_eq!(
            QioDriveSlot::drive_metadata(&slot0.resource().unwrap())
                .unwrap()
                .count,
            0
        );
        array_tile.network.lock().unwrap().network = Some(SelectedNetwork {
            store: Arc::clone(&store),
            color: EnumColor::BrightGreen,
        });
        let mut array_saved = Compound::new();
        let level_host: &dyn mod_api::LevelHost = &host.fake;
        array_tile.save_with_host(level_host, &mut array_saved);
        assert_eq!(
            QioDriveSlot::drive_metadata(&slot0.resource().unwrap()),
            Some(DriveMetadata {
                count: 7,
                types: 1,
                capacity: DriveCapacity {
                    count: 16_000,
                    types: 128,
                },
            })
        );
    }
}
