// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What a machine screen reads from its tile, and the elements every machine repeats.
//!
//! Java's machine screens are thin: each one calls into its tile for four or five values and hands
//! the answers to package D2/D3 elements. The values are
//!
//! | Java | Here |
//! |---|---|
//! | `tile.energyContainer()` | [`MachineReadout::energy`] |
//! | `tile.energyContainer().getEnergyPerTick()` | [`MachineReadout::energy_per_tick`] |
//! | `tile.getEnergyUsed()`/`usedEnergy` | [`MachineReadout::with_energy_used`] |
//! | `tile.getScaledProgress()` | [`MachineReadout::scaled_progress`] |
//! | `tile::getActive` | [`MachineReadout::active`] |
//! | `tile.getWarningCheck(RecipeError.X)` | [`MachineReadout::warning`] |
//! | `tile.leftTank` / `tile.fluidTank` | [`TankView`], which a screen's caller fills in |
//!
//! **The tiles are package E's.** A screen takes these as closures and tank views instead of a tile
//! type, and the machine package fills them in: package E1's machines build this readout in
//! `crates/mekanism-machines/src/readout.rs` (`machine_readout`), E2's in
//! `mekanism_chemical_machines::readout` (with one `chemical_view`/`fluid_view` per gauge), E3d's in
//! each `mekanism_utility_machines` machine's `readout()`, E3b's miner in
//! [`crate::miner::miner_readout`], and E4's factories in
//! `mekanism_factories::factory::readout`. The warning lamps are already
//! `mekanism_tile::prefab::Errors`, so `getWarningCheck` is exactly [`Errors::warning_check`].
//!
//! **The elements here are the five every machine has.** `GuiVerticalPowerBar` and
//! `GuiHorizontalPowerBar` (`bar::PowerContents`), `GuiEnergyGauge`, `GuiProgress`,
//! `GuiChemicalBar`/`GuiFluidBar` (`bar::TankContents`), and the energy tab (`GuiEnergyTab`), whose
//! tooltip is the machine's `USING`/`NEEDED` pair. Each one is built with the numbers its Java
//! constructor takes, so a screen module only places it.

use std::sync::{Arc, Mutex};

use mekanism_api::AutomationType;
use mekanism_api::energy::{EnergyContainer, EnergyTransferError};
use mekanism_api::lang::MekanismLang;
use mekanism_api::security::SecurityMode;
use mekanism_api::text::{EnumColor, HasTextComponent, LangEntry, TextArg};
#[cfg(test)]
use mekanism_components::TransmissionType;
use mekanism_gui::bar::{Bar, PowerContents};
use mekanism_gui::element::ClickEvent;
use mekanism_gui::gauge::{
    Gauge, GaugeContents, GaugeType, TankKind as GaugeTankKind, TankReadout,
};
use mekanism_gui::geometry::{Rect, TextAlignment, Tooltip};
use mekanism_gui::progress::{LevelSource, Progress, ProgressType};
use mekanism_gui::tab::{Tab, TabKind};
use mekanism_gui::text_field::GuiTextField;
use mekanism_inventory::warning::WarningSupplier;
use mekanism_recipes::cache::RecipeError;
use mekanism_screens::screen::MekanismScreen;
use mekanism_screens::screen::registry::{ElementSources, MenuData};
use mekanism_screens::tile::{ConfigTabs, RedstoneTabState, SecurityTabState, TileTabs};
use mekanism_tile::component::{TileComponentConfig, TileComponentEjector, TileComponentSecurity};
use mekanism_tile::menu_data::{MenuPlan, MenuValues, PayloadSource};

pub use mekanism_tile::menu_data::SlotSource;
use mekanism_tile::prefab::Errors;
use mekanism_util::text::OwnerDisplay;
use mekanism_util::text::energy_display::EnergyDisplay;
use mod_api::{BlockPos, ServerHost, Text, TransactionContext};

/// A condition read every frame (`BooleanSupplier`): a warning lamp, a machine's activity or a
/// tank's emptiness.
pub type BoolSource = Arc<dyn Fn() -> bool + Send + Sync>;

/// A tank's contents as a gauge or bar draws them, read every frame (package D2's `TankSource`,
/// which the caller closes over its tanks).
pub type TankView = Arc<dyn Fn() -> TankReadout + Send + Sync>;

/// A long read every frame (`LongSupplier`): the energy the machine used on its last tick.
pub type LongSource = Arc<dyn Fn() -> i64 + Send + Sync>;

/// An `int` read every frame (`IntSupplier`): the machine's energy per tick.
pub type IntSource = Arc<dyn Fn() -> i32 + Send + Sync>;

/// A scaled progress read every frame (`IProgressInfoHandler.getProgress`).
pub type ProgressSource = Arc<dyn Fn() -> f32 + Send + Sync>;

/// What a machine screen reads from its tile.
///
/// The five values are the ones every `GuiElectricMachine`-shaped screen uses; a family's own
/// readouts (tanks, modes, burn time) are that family's parameters, because they differ per machine
/// and Java reaches them as fields, not through a common interface.
#[derive(Clone)]
pub struct MachineReadout {
    /// `tile.energyContainer()`.
    pub energy: Arc<dyn EnergyContainer>,
    /// `tile.getWarningCheck`'s lamps (`TileEntityRecipeMachine`'s tracked errors).
    pub errors: Arc<Errors>,
    /// `tile::getActive`.
    pub active: BoolSource,
    /// `tile.getScaledProgress`, the fraction the progress arrows fill to.
    pub scaled_progress: ProgressSource,
    /// `tile.energyContainer().getEnergyPerTick()`.
    pub energy_per_tick: IntSource,
    /// `tile.getEnergyUsed` (`usedEnergy`): the energy the machine used on its last tick, which the
    /// energy tab shows. `None` for a screen that passes `tile::getActive` instead, where Java
    /// builds the line from the energy per tick and the active flag.
    pub energy_used: Option<LongSource>,
}

impl MachineReadout {
    /// A readout over `energy` and `errors`, active per `active` and progressing per
    /// `scaled_progress`, with the energy per tick `energy_per_tick`.
    pub fn new(
        energy: Arc<dyn EnergyContainer>,
        errors: Arc<Errors>,
        active: BoolSource,
        scaled_progress: ProgressSource,
        energy_per_tick: IntSource,
    ) -> Self {
        Self {
            energy,
            errors,
            active,
            scaled_progress,
            energy_per_tick,
            energy_used: None,
        }
    }

    /// With the energy the machine used on its last tick, which the energy tab shows
    /// (`GuiEnergyTab(gui, container, tile::getEnergyUsed)`).
    pub fn with_energy_used(mut self, used: LongSource) -> Self {
        self.energy_used = Some(used);
        self
    }

    /// `tile.getWarningCheck(error)`: whether the lamp for `error` is lit.
    pub fn warning(&self, error: RecipeError) -> WarningSupplier {
        let errors = Arc::clone(&self.errors);
        Arc::new(move || errors.warning_check(error))
    }

    /// The condition any recipe machine's power bar warns on (`RecipeError.NOT_ENOUGH_ENERGY`).
    pub fn not_enough_energy(&self) -> WarningSupplier {
        self.warning(RecipeError::NOT_ENOUGH_ENERGY)
    }

    /// The stored energy (`container.amountAsLong`).
    pub fn energy_amount(&self) -> i64 {
        self.energy.amount_as_long()
    }

    /// The energy buffer's size (`container.capacityAsLong`).
    pub fn energy_capacity(&self) -> i64 {
        self.energy.capacity_as_long()
    }

    /// The energy the machine needs to be full (`getNeededAsLong`).
    pub fn energy_needed(&self) -> i64 {
        self.energy.needed_as_long()
    }

    /// The energy per tick, right now.
    pub fn per_tick(&self) -> i32 {
        (self.energy_per_tick)()
    }

    /// Whether the machine is running right now.
    pub fn is_active(&self) -> bool {
        (self.active)()
    }

    /// The energy the energy tab reports as in use: `getEnergyUsed`, or the energy per tick while
    /// the machine is active (`GuiEnergyTab`'s two machine constructors).
    pub fn energy_in_use(&self) -> i64 {
        match self.energy_used.as_ref() {
            Some(used) => used(),
            None => {
                if self.is_active() {
                    i64::from(self.per_tick())
                } else {
                    0
                }
            }
        }
    }

    /// The energy display `gui.energyDisplayOf(energy)` builds without a keyboard to read
    /// (`EnergyDisplay.of(energy, max, hasShiftDown())`); the full number is the shift-held form,
    /// which only a screen with a host can ask for.
    pub fn energy_display(&self, energy: i64) -> Text {
        EnergyDisplay::of(energy, false).text_component()
    }

    /// `gui.energyDisplayOf(container)`: the stored amount over the buffer's size.
    pub fn energy_display_of_container(&self) -> Text {
        EnergyDisplay::of_with_max(self.energy_amount(), self.energy_capacity(), false)
            .text_component()
    }

    // ---- the elements every machine repeats ------------------------------------------------

    /// A vertical power bar, 4 pixels wide and `height` tall inside its border
    /// (`new GuiVerticalPowerBar(gui, container, x, y, height)`): the panel's right edge in every
    /// machine, 52 tall unless the screen says otherwise.
    ///
    /// The bar carries no warning of its own: each screen adds its own `NOT_ENOUGH_ENERGY`
    /// condition with `Bar::add_warning`, as Java's `.warning(WarningType.NOT_ENOUGH_ENERGY, …)`
    /// does.
    pub fn vertical_power_bar(&self, x: i32, y: i32, height: i32) -> Bar {
        Bar::vertical_power(
            PowerContents::container(Arc::clone(&self.energy), None, true),
            x,
            y,
            height,
        )
    }

    /// A horizontal power bar, `width` wide and 4 tall inside its border
    /// (`new GuiHorizontalPowerBar(gui, container, x, y, width)`).
    pub fn horizontal_power_bar(&self, x: i32, y: i32, width: i32) -> Bar {
        Bar::horizontal_power(
            PowerContents::container(Arc::clone(&self.energy), None, false),
            x,
            y,
            width,
        )
    }

    /// A progress arrow filling to `getScaledProgress` (`new GuiProgress(tile::getScaledProgress,
    /// type, gui, x, y)`).
    pub fn progress(&self, progress_type: ProgressType, x: i32, y: i32) -> Progress {
        let level = Arc::clone(&self.scaled_progress);
        Progress::new(
            Box::new(move || level()) as LevelSource,
            progress_type,
            x,
            y,
        )
    }

    /// A progress arrow over one of the machine's own counters rather than its single fraction
    /// (`new GuiProgress(level, type, gui, x, y)` with the factory's per-process supplier).
    pub fn progress_with(
        &self,
        progress_type: ProgressType,
        x: i32,
        y: i32,
        level: Option<crate::readout::ProgressSource>,
    ) -> Progress {
        match level {
            None => self.progress(progress_type, x, y),
            Some(level) => Progress::new(
                Box::new(move || level()) as LevelSource,
                progress_type,
                x,
                y,
            ),
        }
    }

    /// A progress arrow that fills while the machine is active and is always drawn
    /// (`new GuiProgress(tile::getActive, type, gui, x, y)`, which Java reads as an
    /// `IBooleanProgressInfoHandler`).
    pub fn active_progress(&self, progress_type: ProgressType, x: i32, y: i32) -> Progress {
        Progress::boolean(bool_box(&self.active), progress_type, x, y)
    }

    /// An energy gauge (`new GuiEnergyGauge(container, gaugeType, gui, x, y)`).
    pub fn energy_gauge(&self, gauge_type: GaugeType, x: i32, y: i32) -> Gauge {
        Gauge::new(
            gauge_type,
            GaugeContents::Energy {
                container: Some(Arc::clone(&self.energy)),
                display: Box::new(|stored, capacity| {
                    EnergyDisplay::of_with_max(stored, capacity, false).text_component()
                }),
            },
            x,
            y,
        )
    }

    /// The energy tab on the panel's left edge, 26 by 26 at (-26, 137), with the `USING`/`NEEDED`
    /// pair (`new GuiEnergyTab(gui, container, tile::getActive)`).
    ///
    /// The tab's tooltip is rebuilt each frame, as Java's `updateTooltip` does, because both lines
    /// follow the machine.
    pub fn energy_tab(&self) -> Tab {
        let using = Arc::clone(&self.energy_per_tick);
        let active = Arc::clone(&self.active);
        let needed = Arc::clone(&self.energy);
        Tab::left(TabKind::Energy).tooltip(move || {
            let in_use = if active() { i64::from(using()) } else { 0 };
            energy_tooltip(
                EnergyDisplay::of(in_use, false).text_component(),
                EnergyDisplay::of(needed.needed_as_long(), false).text_component(),
            )
        })
    }

    /// The energy tab whose `USING` line is the energy the machine used (`new GuiEnergyTab(gui,
    /// container, tile::getEnergyUsed)`).
    pub fn energy_tab_with_used(&self) -> Tab {
        let used = Arc::clone(&self.active);
        let energy_used = self.energy_used.clone();
        let per_tick = Arc::clone(&self.energy_per_tick);
        let needed = Arc::clone(&self.energy);
        Tab::left(TabKind::Energy).tooltip(move || {
            let in_use = match energy_used.as_ref() {
                Some(source) => source(),
                None => {
                    if used() {
                        i64::from(per_tick())
                    } else {
                        0
                    }
                }
            };
            energy_tooltip(
                EnergyDisplay::of(in_use, false).text_component(),
                EnergyDisplay::of(needed.needed_as_long(), false).text_component(),
            )
        })
    }

    /// The energy tab with the lines the screen builds itself (`new GuiEnergyTab(gui, handler)`),
    /// which is what the digital miner's three-line tab is.
    pub fn energy_tab_with(info: impl Fn() -> Vec<Text> + Send + 'static) -> Tab {
        Tab::left(TabKind::Energy).tooltip(move || Tooltip::new(info()))
    }

    /// A warning condition as an element's (package D1/D2's `WarningSource`).
    pub fn warning_source(&self, warning: WarningSupplier) -> Box<dyn Fn() -> bool + Send> {
        Box::new(move || warning())
    }
}

/// A menu's live data slots as a [`SlotSource`] (`AbstractContainerMenu.getData`, which
/// `MenuData` keeps for the opening).
pub fn slot_source(data: &MenuData) -> SlotSource {
    let data = data.clone();
    Arc::new(move |slot: usize| data.get(slot))
}

/// The values a machine's menu tracks, read from the opening's live data slots and its payload
/// store.
///
/// `plan` is the machine crate's layout for this menu ([`MenuPlan`]): both halves of a value come
/// from it, so what the server tracked is what the screen decodes. A value too wide for a data slot
/// (a tank's type, an item stack) comes from the opening's payloads
/// (`menus::client::MenuPayloads`), which the channel filled.
pub fn menu_values(plan: MenuPlan, sources: &ElementSources) -> MenuValues {
    MenuValues::with_payloads(
        plan,
        slot_source(&sources.data),
        payload_source(&sources.payloads),
    )
}

/// An opening's payload store as a [`PayloadSource`], by property index
/// (`menus::client::MenuPayloads::get`).
pub fn payload_source(payloads: &mekanism_menus::client::MenuPayloads) -> PayloadSource {
    let payloads = payloads.clone();
    Arc::new(move |property: i32| payloads.get(property as i16))
}

/// A machine's energy container as a screen reads it on a client with no tile: the stored amount
/// and the capacity come from the menu's data slots, and every write is refused.
///
/// Java's menu keeps the container on the client because the tile's `energyContainer` is a field it
/// syncs into; a port screen has only the tracked values.
#[derive(Clone, Debug)]
pub struct MenuEnergy {
    values: MenuValues,
}

impl MenuEnergy {
    /// The energy of the machine whose values `values` holds.
    pub fn new(values: &MenuValues) -> Self {
        Self {
            values: values.clone(),
        }
    }
}

impl EnergyContainer for MenuEnergy {
    fn amount_as_long(&self) -> i64 {
        self.values.energy_amount()
    }

    fn capacity_as_long(&self) -> i64 {
        self.values.energy_capacity()
    }

    fn set_energy(
        &self,
        _energy: i64,
        _tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), EnergyTransferError> {
        // The client's values are the server's: nothing on this side may write them.
        Err(EnergyTransferError::InvalidTransaction)
    }

    fn insert_energy(
        &self,
        _amount: i32,
        _host: &mut dyn ServerHost,
        _tx: &TransactionContext,
        _automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        Err(EnergyTransferError::InvalidTransaction)
    }

    fn extract_energy(
        &self,
        _amount: i32,
        _host: &mut dyn ServerHost,
        _tx: &TransactionContext,
        _automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        Err(EnergyTransferError::InvalidTransaction)
    }
}

/// Which of a machine's tanks a [`tracked_tank`] reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TankKind {
    /// A chemical tank, in `getChemicalTanks()` order.
    Chemical,
    /// A fluid tank, in `getFluidTanks()` order.
    Fluid,
}

/// A machine's tank as a screen with no tile behind it draws it
/// (`new GuiChemicalGauge(() -> tank, tanks, …)` / `new GuiFluidBar(...)`, over the machine's own
/// tank).
///
/// The amount is the menu's tracked [`ResourceAmount`](mekanism_tile::menu_data::ResourceAmount)
/// and the capacity the machine's own constant; the type is the tank's payload value (W39's
/// channel), so the gauge can name what it holds and not only fill to it. A tank the menu does not
/// track a type for — every family until one supplies `BaseValues::with_chemical_tank_types` —
/// answers `resource: None`, as an empty one does.
///
/// `sprite`/`tint` stay empty for both kinds: there is no client-side chemical or fluid registry
/// yet (`docs/gaps/port-e2.md`), so neither has a texture or a colour here.
pub fn tracked_tank(values: &MenuValues, index: usize, capacity: i64, kind: TankKind) -> TankView {
    let values = values.clone();
    Arc::new(move || {
        let (amount, held) = match kind {
            TankKind::Chemical => (values.chemical_amount(index), values.chemical_type(index)),
            TankKind::Fluid => (values.fluid_amount(index), values.fluid_type(index)),
        };
        TankReadout {
            resource: held.and_then(|id| tank_name(kind, &id)),
            amount,
            capacity,
            sprite: None,
            tint: 0xFFFF_FFFF,
        }
    })
}

/// Resolves a fluid's translated display name from the host's fluid registry
/// (`FluidType.getDescriptionId`, `GuiFluidGauge.java:46-55`).
///
/// Returns `None` for `"minecraft:empty"`, unknown fluid IDs, or fluids with an empty description
/// key. Accepts any host or reload context exposing `BlockStatesHost + HostFluidStates`.
pub fn fluid_label<H: mod_api::prelude::BlockStatesHost + mod_api::HostFluidStates + ?Sized>(
    host: &H,
    id: &mod_api::Identifier,
) -> Option<Text> {
    if id.as_str() == "minecraft:empty" {
        return None;
    }
    let key = host.fluid_key(id.as_str())?;
    let properties = host.fluid_states().type_properties(key)?;
    if properties.description_id.is_empty() {
        return None;
    }
    Some(Text::translate(properties.description_id, Vec::new()))
}

static FLUID_LABELS: std::sync::LazyLock<
    std::sync::RwLock<std::collections::HashMap<String, Text>>,
> = std::sync::LazyLock::new(|| std::sync::RwLock::new(std::collections::HashMap::new()));

/// Rebuilds the client fluid-label table from `host`'s fluid registry for every fluid ID in `ids`.
///
/// Call on client setup and resource reload so tracked fluid gauges resolve `FluidType`
/// description IDs (`block.minecraft.water`, `fluid_type.mekanism.brine`, etc.) without a host
/// handle on every draw closure. Returns the number of resolved labels.
pub fn reload_fluid_labels<
    H: mod_api::prelude::BlockStatesHost + mod_api::HostFluidStates + ?Sized,
>(
    host: &H,
    ids: impl IntoIterator<Item = mod_api::Identifier>,
) -> usize {
    let mut table = std::collections::HashMap::new();
    for id in ids {
        if let Some(label) = fluid_label(host, &id) {
            table.insert(id.as_str().to_owned(), label);
        }
    }
    let count = table.len();
    let mut guard = FLUID_LABELS
        .write()
        .unwrap_or_else(|poison| poison.into_inner());
    *guard = table;
    count
}

/// Resolves a single fluid's label from `host`'s fluid registry and caches it for tracked gauges.
pub fn cache_fluid_label<
    H: mod_api::prelude::BlockStatesHost + mod_api::HostFluidStates + ?Sized,
>(
    host: &H,
    id: &mod_api::Identifier,
) -> Option<Text> {
    let label = fluid_label(host, id)?;
    let mut guard = FLUID_LABELS
        .write()
        .unwrap_or_else(|poison| poison.into_inner());
    guard.insert(id.as_str().to_owned(), label.clone());
    Some(label)
}

/// Returns the cached registry display name for fluid `id`, if resolved via [`reload_fluid_labels`]
/// or [`cache_fluid_label`].
pub fn fluid_label_cached(id: &mod_api::Identifier) -> Option<Text> {
    FLUID_LABELS
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .get(id.as_str())
        .cloned()
}

/// Clears all cached client fluid labels.
pub fn clear_fluid_labels() {
    FLUID_LABELS
        .write()
        .unwrap_or_else(|poison| poison.into_inner())
        .clear();
}

/// A tank's stored resource as its tooltip names it.
fn tank_name(kind: TankKind, id: &mod_api::Identifier) -> Option<Text> {
    match kind {
        // `Chemical.getTranslatedName`: `Util.makeDescriptionId("chemical", key)` through `Text`.
        TankKind::Chemical => Some(mekanism_api::chemical::translated_name(id)),
        // `FluidType.getDescriptionId`: resolved via `HostFluidStates::type_properties` and cached
        // by `reload_fluid_labels` / `cache_fluid_label`.
        TankKind::Fluid => fluid_label_cached(id),
    }
}

impl MachineReadout {
    /// The readout of a machine's tracked menu values, for a screen with no tile behind it: the    /// power bar and the energy tab read the slots, the arrow reads the tracked progress pair, and
    /// the warning lamps are `error_types`' — the machine's `TRACKED_ERROR_TYPES`, in order —
    /// answered from the same slots (`getWarningCheck`).
    pub fn from_values(
        values: &MenuValues,
        error_types: impl IntoIterator<Item = RecipeError>,
    ) -> Self {
        let types: Vec<RecipeError> = error_types.into_iter().collect();
        let lamps = values.clone();
        let looked_up = types.clone();
        let errors = Arc::new(Errors::new(types).with_source(move |error| {
            looked_up
                .iter()
                .position(|candidate| *candidate == error)
                .is_some_and(|index| lamps.warning(index))
        }));
        let active = values.clone();
        let progress = values.clone();
        let per_tick = values.clone();
        MachineReadout::new(
            Arc::new(MenuEnergy::new(values)),
            errors,
            Arc::new(move || active.active()),
            Arc::new(move || progress.scaled_progress()),
            Arc::new(move || per_tick.energy_per_tick()),
        )
    }
}

/// A shared condition as an element's own (`ActiveSource`, `WarningSource`): the element stores a
/// `Box`, the screen stores an `Arc` every element shares.
pub fn bool_box(source: &BoolSource) -> Box<dyn Fn() -> bool + Send> {
    let source = Arc::clone(source);
    Box::new(move || source())
}

/// The `USING`/`NEEDED` pair a machine's energy tab shows (`GuiEnergyTab`).
fn energy_tooltip(using: Text, needed: Text) -> Tooltip {
    Tooltip::new(vec![
        MekanismLang::Using.translate_args(&[TextArg::from(using)]),
        MekanismLang::Needed.translate_args(&[TextArg::from(needed)]),
    ])
}

/// A chemical bar (`new GuiChemicalBar(gui, provider, x, y, width, height, horizontal)`) reading
/// `view`: `width` by `height` inside its border.
pub fn chemical_bar(
    view: &TankView,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    horizontal: bool,
) -> Bar {
    tank_bar(
        GaugeTankKind::Chemical,
        view,
        x,
        y,
        width,
        height,
        horizontal,
    )
}

/// A fluid bar (`new GuiFluidBar(...)`), sized like [`chemical_bar`].
pub fn fluid_bar(
    view: &TankView,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    horizontal: bool,
) -> Bar {
    tank_bar(GaugeTankKind::Fluid, view, x, y, width, height, horizontal)
}

fn tank_bar(
    kind: GaugeTankKind,
    view: &TankView,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    horizontal: bool,
) -> Bar {
    let readout = Arc::clone(view);
    Bar::tank(
        kind,
        Box::new(move || readout()),
        x,
        y,
        width,
        height,
        horizontal,
    )
}

/// A chemical gauge (`new GuiChemicalGauge(() -> tank, tanks, gaugeType, gui, x, y)`).
pub fn chemical_gauge(view: &TankView, gauge_type: GaugeType, x: i32, y: i32) -> Gauge {
    tank_gauge(GaugeTankKind::Chemical, view, gauge_type, x, y)
}

/// A fluid gauge (`new GuiFluidGauge(...)`).
pub fn fluid_gauge(view: &TankView, gauge_type: GaugeType, x: i32, y: i32) -> Gauge {
    tank_gauge(GaugeTankKind::Fluid, view, gauge_type, x, y)
}

fn tank_gauge(
    kind: GaugeTankKind,
    view: &TankView,
    gauge_type: GaugeType,
    x: i32,
    y: i32,
) -> Gauge {
    let readout = Arc::clone(view);
    Gauge::new(
        gauge_type,
        GaugeContents::Tank {
            kind,
            source: Box::new(move || readout()),
        },
        x,
        y,
    )
}

/// The tabs a machine screen gets before its own elements (`GuiMekanismTile.addGenericTabs` and
/// `GuiConfigurableTile.addGuiElements`), and the position those tabs talk to.
pub struct ScreenTabs {
    /// The machine's block position, which every tab's and button's interaction names.
    pub pos: BlockPos,
    /// Which tabs the machine's block type and its own answers earn (package D4's `TileTabs`).
    pub tabs: TileTabs,
    /// The redstone control the machine follows, for the redstone tab.
    pub redstone: Option<RedstoneTabState>,
    /// The machine's security mode, for the security tab ([`MachineSecurityTab`] over C4's security
    /// component).
    pub security: Option<Arc<dyn SecurityTabState>>,
    /// The side configuration and upgrade windows' state ([`config_tabs`] over C4's config and
    /// ejector components).
    pub config: Option<ConfigTabs>,
}

/// A machine's security answer for its tab (`new GuiSecurityTab(this, tile)`).
///
/// Both the tab's icon and its tooltip follow `SecurityUtils.getFinalData(security, true)`'s mode:
/// the owner's settings win while they override and are more restrictive than the tile's own mode
/// (`SecurityMode::is_less_restrictive_than`, Java's `moreRestrictive`). The owner's settings are a
/// `SecurityData` out of `mekanism-security`'s client table, which this crate has no edge to, so
/// `owner_data` is that pair `(mode, overridden)` as the caller reads it.
///
/// **Stepping is queued, not sent.** [`SecurityTabState::step`] takes no host, and the interaction
/// goes to the machine's position (`GuiInteraction::NextSecurityMode`/`Previous`), so a step is put
/// on [`MachineSecurityTab::pending_steps`] for the security tab to drain and send.
pub struct MachineSecurityTab {
    security: Arc<TileComponentSecurity>,
    owner_data: Arc<dyn Fn() -> (SecurityMode, bool) + Send + Sync>,
    viewer: Option<u128>,
    steps: Arc<Mutex<Vec<bool>>>,
}

impl MachineSecurityTab {
    /// The tab of a machine whose security component is `security`, reading the owner's settings
    /// from `owner_data` and the viewer's own uuid from `viewer` for the owner line's colouring.
    pub fn new(
        security: Arc<TileComponentSecurity>,
        owner_data: Arc<dyn Fn() -> (SecurityMode, bool) + Send + Sync>,
        viewer: Option<u128>,
    ) -> Self {
        Self {
            security,
            owner_data,
            viewer,
            steps: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// The mode and the override flag `SecurityUtils.getFinalData(security, true)` answers.
    pub fn final_data(&self) -> (SecurityMode, bool) {
        final_data(self.security.mode(), (self.owner_data)())
    }

    /// The mode the icon and the tooltip show (`getFinalData`'s answer).
    pub fn mode(&self) -> SecurityMode {
        self.final_data().0
    }

    /// Whether the owner's settings override this machine's in the tab's tooltip.
    pub fn overridden(&self) -> bool {
        self.final_data().1
    }

    /// The steps the tab has to send, oldest first, drained by the tab's press
    /// (`true` is the next mode, `false` the previous one).
    pub fn pending_steps(&self) -> Arc<Mutex<Vec<bool>>> {
        Arc::clone(&self.steps)
    }
}

impl SecurityTabState for MachineSecurityTab {
    /// `GuiSecurityTab.getOverlay`: the public, private or protected icon.
    fn sprite(&self) -> &'static str {
        match self.mode() {
            SecurityMode::Public => "mekanism:security/public",
            SecurityMode::Private => "mekanism:security/private",
            SecurityMode::Trusted => "mekanism:security/protected",
        }
    }

    /// `GuiSecurityTab.updateTooltip`: the mode, the owner and, while the owner's settings override,
    /// `SECURITY_OVERRIDDEN`.
    fn tooltip(&self) -> Tooltip {
        let mode = self.mode();
        let mut lines = vec![
            MekanismLang::Security
                .translate_colored_args(EnumColor::Gray, &[TextArg::from(mode.lang_entry())]),
            OwnerDisplay::new(
                self.viewer,
                self.security.owner_uuid(),
                self.security.owner_name(),
                true,
            )
            .text_component(),
        ];
        if self.overridden() {
            lines.push(MekanismLang::SecurityOverridden.translate_colored(EnumColor::Red));
        }
        Tooltip::new(lines)
    }

    /// `GuiSecurityTab.onClick`: left steps forward, right steps back, and the tab sends it.
    fn step(&self, next: bool) {
        self.steps
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(next);
    }
}

/// `SecurityUtils.getFinalData`: the owner's settings win only while they override and are more
/// restrictive than the machine's own mode, and an answer that does not win carries no override
/// (`SecurityUtils.java:149-161`).
pub fn final_data(own: SecurityMode, owner: (SecurityMode, bool)) -> (SecurityMode, bool) {
    let (mode, overridden) = owner;
    if overridden && own.is_less_restrictive_than(mode) {
        (mode, true)
    } else {
        (own, false)
    }
}

/// The configuration windows' state from the machine's components (`ISideConfiguration`).
///
/// `GuiSideConfiguration` opens on the first transmission type the machine supports
/// (`getConfig().getTransmissions().getFirst()`, which is enum order — ENERGY, FLUID, CHEMICAL, ITEM,
/// HEAT — because `TileComponentConfig` is handed an `EnumSet`), with its eject button live while
/// that type's config can eject (`ConfigInfo.canEject`), and `GuiTransporterConfig`'s strict-input
/// button is the ejector's (`ITransporterConfig.strictInput`).
///
/// `upgrade_rows` is `GuiSupportedUpgrades.calculateNeededRows`' answer, which counts the upgrade
/// registry and the gui's width, not the machine.
pub fn config_tabs(
    config: &TileComponentConfig,
    ejector: Option<&TileComponentEjector>,
    upgrade_rows: i32,
) -> Option<ConfigTabs> {
    ConfigTabs::of(config, ejector, upgrade_rows)
}

impl ScreenTabs {
    /// A screen's tabs for the machine at `pos`, without a redstone or security answer yet.
    pub fn new(pos: BlockPos, tabs: TileTabs) -> Self {
        Self {
            pos,
            tabs,
            redstone: None,
            security: None,
            config: None,
        }
    }

    /// With the redstone mode the machine follows.
    pub fn with_redstone(mut self, redstone: RedstoneTabState) -> Self {
        self.redstone = Some(redstone);
        self
    }

    /// With the machine's security mode.
    pub fn with_security(mut self, security: Arc<dyn SecurityTabState>) -> Self {
        self.security = Some(security);
        self
    }

    /// With the security tab over the machine's own security component.
    pub fn with_security_component(
        mut self,
        security: Arc<TileComponentSecurity>,
        owner_data: Arc<dyn Fn() -> (SecurityMode, bool) + Send + Sync>,
        viewer: Option<u128>,
    ) -> Self {
        self.security = Some(Arc::new(MachineSecurityTab::new(
            security, owner_data, viewer,
        )));
        self
    }

    /// With the configuration windows' state.
    pub fn with_config(mut self, config: ConfigTabs) -> Self {
        self.config = Some(config);
        self
    }

    /// With the configuration windows' state read from the machine's own components.
    pub fn with_configuration(
        mut self,
        config: &TileComponentConfig,
        ejector: Option<&TileComponentEjector>,
        upgrade_rows: i32,
    ) -> Self {
        self.config = config_tabs(config, ejector, upgrade_rows);
        self
    }

    /// Adds the machine's tabs to `screen` (`GuiMekanismTile.addGenericTabs`).
    pub fn add(&self, screen: &mut MekanismScreen) {
        mekanism_screens::tile::add_standard_tabs(
            screen,
            self.pos,
            &self.tabs,
            self.redstone,
            self.security.clone(),
            self.config,
        );
    }
}

/// A text field's rectangle from Java's five arguments
/// (`new GuiTextField(this, x, y, width, height)`).
pub const fn field_rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
    Rect::new(x, y, width, height)
}

/// Builds a text field at Java's coordinates (`new GuiTextField(gui, x, y, width, height)`).
pub fn text_field(x: i32, y: i32, width: i32, height: i32) -> GuiTextField {
    GuiTextField::new(field_rect(x, y, width, height))
}

/// `renderTitleTextWithOffset(x)`: the title centred in the box from `x` to the panel's right edge,
/// with the four-pixel pad (`IFancyFontRenderer.java:64-65`).
pub fn title_from(screen: &mut MekanismScreen, x: i32) {
    title_in(
        screen,
        x,
        screen.frame().image_width,
        4,
        TextAlignment::Center,
    );
}

/// `renderTitleTextWithOffset(x, end, maxLengthPad, alignment)`: the title in a box of its own
/// (`GuiMekanism.java:283-285`).
pub fn title_in(
    screen: &mut MekanismScreen,
    x: i32,
    end: i32,
    max_length_pad: i32,
    alignment: TextAlignment,
) {
    let text = screen.root_mut().text_mut();
    text.title_centred = false;
    text.title_label[0] = x;
    text.title_end = Some(end);
    text.title_pad = max_length_pad;
    text.title_alignment = alignment;
}

/// `renderInventoryText(end)`: the inventory label ends `end` pixels along the panel, instead of six
/// pixels before its right edge (`GuiMekanism.java:291-293`).
pub fn inventory_ends_at(screen: &mut MekanismScreen, end: i32) {
    screen.root_mut().text_mut().inventory_end = Some(end);
}

/// A button's press that asks the machine to do something and takes the click, which is what every
/// machine button's handler does once it has sent its interaction.
pub fn take_click(
    on_press: impl FnMut(&mut dyn mod_api::ClientHost, &ClickEvent) -> bool + Send + 'static,
) -> impl FnMut(&mut dyn mod_api::ClientHost, &ClickEvent) -> bool + Send + 'static {
    let mut on_press = on_press;
    move |host, click| {
        on_press(host, click);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_tile::component::ComponentHost;
    use mod_api::Direction;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// The tile a component belongs to, for the two components a screen's tabs read.
    struct TestHost(AtomicUsize);

    impl ComponentHost for TestHost {
        fn facing(&self) -> Direction {
            Direction::North
        }

        fn mark_for_save(&self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn host() -> Arc<dyn ComponentHost> {
        Arc::new(TestHost(AtomicUsize::new(0)))
    }

    #[test]
    fn the_security_tabs_mode_is_the_owners_only_while_it_restricts_more() {
        // `SecurityUtils.getFinalData`: an override wins only while it is more restrictive than the
        // machine's own mode, and the answer that loses carries no override. `Public` is less
        // restrictive than `Trusted` and `Private`, `Trusted` less than `Private`
        // (`SecurityMode.is_less_restrictive_than`).
        assert_eq!(
            final_data(SecurityMode::Public, (SecurityMode::Private, true)),
            (SecurityMode::Private, true)
        );
        assert_eq!(
            final_data(SecurityMode::Trusted, (SecurityMode::Private, true)),
            (SecurityMode::Private, true)
        );
        // The owner's mode is the looser one, so the machine keeps its own.
        assert_eq!(
            final_data(SecurityMode::Private, (SecurityMode::Public, true)),
            (SecurityMode::Private, false)
        );
        // No override: the machine's own mode, and no line.
        assert_eq!(
            final_data(SecurityMode::Public, (SecurityMode::Private, false)),
            (SecurityMode::Public, false)
        );
        assert_eq!(
            final_data(SecurityMode::Public, (SecurityMode::Public, true)),
            (SecurityMode::Public, false)
        );
    }

    #[test]
    fn the_side_configuration_opens_on_the_first_transmission_type_the_machine_has() {
        // `GuiSideConfiguration`: `setCurrentType(getConfig().getTransmissions().getFirst())`, and
        // its eject button is live while that type's config can eject; `GuiTransporterConfig`'s
        // strict-input button is the ejector's.
        //
        // `TileComponentConfig(tile, Set<TransmissionType> types)` (`TileComponentConfig.java:58-63`)
        // is handed an `EnumSet`, so `getTransmissions()` lists the types in enum order — ENERGY,
        // FLUID, CHEMICAL, ITEM, HEAT (`TransmissionType.java:21-25`) — and the first of this
        // machine's two is CHEMICAL, not the ITEM it was declared after.
        let config = TileComponentConfig::new(
            host(),
            &[TransmissionType::Item, TransmissionType::Chemical],
        );
        let ejector = TileComponentEjector::new(host());

        let tabs = config_tabs(&config, Some(&ejector), 1).unwrap();
        assert_eq!(tabs.transmission, TransmissionType::Chemical);
        // A fresh `ConfigInfo` cannot eject and the ejector is not strict.
        assert_eq!(
            tabs.ejection,
            config
                .config_for(TransmissionType::Chemical)
                .map(|info| info.can_eject())
        );
        assert!(!tabs.strict_input);
        assert_eq!(tabs.upgrade_rows, 1);

        ejector.set_strict_input(true);
        assert!(
            config_tabs(&config, Some(&ejector), 3)
                .unwrap()
                .strict_input
        );
        assert_eq!(
            config_tabs(&config, Some(&ejector), 3)
                .unwrap()
                .upgrade_rows,
            3
        );

        // GuiSideConfiguration.java:59 opens on the first supported transmission.
        let empty = TileComponentConfig::new(host(), &[]);
        assert!(config_tabs(&empty, None, 1).is_none());
    }

    /// A machine's energy on a client with no tile: `MenuEnergy` answers the amount and the
    /// capacity the menu tracked (`TileEntityMekanism.java:954-967`), and every write is refused
    /// because the values are the server's.
    #[test]
    fn the_menu_energy_reads_the_tracked_slots_and_refuses_writes() {
        // A machine that supports upgrades: the capacity (a `long`, two slots), the per-tick rate
        // (`int`, one) and the amount (a `long`, two), then `getActive`.
        let plan = MenuPlan::of(&mekanism_tile::menu_data::MenuShape {
            energy: Some(true),
            active: true,
            ..Default::default()
        });
        let slots = [0, 20_000_000, 400, 0, 1_000, 1];
        let values = MenuValues::new(plan, Arc::new(move |slot: usize| slots.get(slot).copied()));
        let energy = MenuEnergy::new(&values);
        assert_eq!(energy.amount_as_long(), 1_000);
        assert_eq!(energy.capacity_as_long(), 20_000_000);
        assert_eq!(energy.needed_as_long(), 20_000_000 - 1_000);
        assert_eq!(values.energy_per_tick(), 400);
        assert_eq!(
            energy.set_energy(0, None),
            Err(EnergyTransferError::InvalidTransaction),
            "the client's values are the server's"
        );
    }

    /// A readout built from a menu's values instead of a tile: `getScaledProgress` is
    /// `operatingTicks / ticksRequired` (`TileEntityProgressMachine.java:40-42`) and the warning
    /// lamp follows the tracked error's slot.
    #[test]
    fn a_readout_from_menu_values_reads_the_tracked_progress() {
        let plan = MenuPlan::of(&mekanism_tile::menu_data::MenuShape {
            errors: 1,
            progress: true,
            active: true,
            ..Default::default()
        });
        // One lamp, lit; 100 of 200 ticks; active.
        let slots = [1, 100, 200, 1];
        let values = MenuValues::new(plan, Arc::new(move |slot: usize| slots.get(slot).copied()));
        let readout = MachineReadout::from_values(&values, [RecipeError::NOT_ENOUGH_ENERGY]);
        assert_eq!((readout.scaled_progress)(), 0.5);
        assert!(readout.is_active());
        assert_eq!(readout.energy_in_use(), 0, "no energy container is tracked");
        assert!(readout.warning(RecipeError::NOT_ENOUGH_ENERGY)());
        assert!(!readout.warning(RecipeError::NOT_ENOUGH_INPUT)());
    }

    /// A tank read from a decoded plan: the tracked amount, the machine's capacity, and the name
    /// of the chemical its type payload holds (`Chemical.getTranslatedName`). An empty tank — no
    /// type payload — answers `resource: None`, which is what an empty tank reads as.
    #[test]
    fn a_tracked_tank_answers_its_amount_capacity_and_chemical() {
        let hydrogen = mod_api::Identifier::parse("mekanism:hydrogen").expect("a key");
        let mut writer = mod_api::wire::Writer::new();
        writer.put(&Some(hydrogen.clone()));
        let bytes = writer.into_bytes();
        let plan = MenuPlan::of(&mekanism_tile::menu_data::MenuShape {
            chemical_tanks: 1,
            ..Default::default()
        });
        let property = plan.chemical_types[0].property;
        // `ResourceAmount`'s two slots: 400 units, high half then low.
        let slots = [0i32, 400];
        let values = MenuValues::with_payloads(
            plan,
            Arc::new(move |slot: usize| slots.get(slot).copied()),
            Arc::new(move |index: i32| (index == property).then(|| bytes.clone())),
        );
        let view = tracked_tank(&values, 0, 1_000, TankKind::Chemical);
        let readout = (*view)();
        assert_eq!(readout.amount, 400);
        assert_eq!(readout.capacity, 1_000);
        assert_eq!(
            readout.resource,
            Some(mekanism_api::chemical::translated_name(&hydrogen))
        );
        // No chemical registry on the client yet: no sprite, no tint (`docs/gaps/port-e2.md`).
        assert_eq!(readout.sprite, None);
        assert_eq!(readout.tint, 0xFFFF_FFFF);

        // An empty tank: the amount is zero and nothing names it.
        let plan = MenuPlan::of(&mekanism_tile::menu_data::MenuShape {
            chemical_tanks: 1,
            ..Default::default()
        });
        let values = MenuValues::with_payloads(
            plan.clone(),
            Arc::new(|_: usize| Some(0)),
            Arc::new(|_: i32| None),
        );
        let readout = (*tracked_tank(&values, 0, 1_000, TankKind::Chemical))();
        assert_eq!(readout.amount, 0);
        assert_eq!(readout.resource, None);
        // An empty fluid tank with no payload reports its amount and no resource name.
        let plan = MenuPlan::of(&mekanism_tile::menu_data::MenuShape {
            fluid_tanks: 1,
            ..Default::default()
        });
        let slots = [0i32, 250];
        let values = MenuValues::with_payloads(
            plan,
            Arc::new(move |slot: usize| slots.get(slot).copied()),
            Arc::new(|_: i32| None),
        );
        let readout = (*tracked_tank(&values, 0, 1_000, TankKind::Fluid))();
        assert_eq!(readout.amount, 250);
        assert_eq!(readout.resource, None);
    }

    static FLUID_LABEL_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct FluidLabelGuard(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

    impl FluidLabelGuard {
        fn acquire() -> Self {
            let guard = FLUID_LABEL_TEST_LOCK
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            clear_fluid_labels();
            Self(guard)
        }
    }

    impl Drop for FluidLabelGuard {
        fn drop(&mut self) {
            clear_fluid_labels();
        }
    }

    fn fluid_props(description_id: &str) -> mod_api::FluidTypeProperties {
        mod_api::FluidTypeProperties {
            description_id: description_id.to_owned(),
            light_level: 0,
            fall_distance_modifier: 0.0,
            can_push_entity: true,
            can_swim: true,
            can_drown: true,
            can_extinguish: true,
            can_hydrate: true,
            supports_boating: true,
            explosion_resistance: 100.0,
            randomly_ticks: false,
            drip_particle: None,
            temperature: 300,
            density: 1000,
            viscosity: 1000,
        }
    }

    struct FluidRegistryHost {
        keys: std::collections::HashMap<String, mod_api::FluidKey>,
        properties: std::collections::HashMap<mod_api::FluidKey, mod_api::FluidTypeProperties>,
    }

    impl FluidRegistryHost {
        fn with_fluids(entries: &[(&str, &str)]) -> Self {
            use mod_api::prelude::BlockStatesHost;
            let mut fake = mod_api::testing::FakeHost::new();
            fake.registries
                .resolve_fluids(entries.iter().map(|&(id, _)| id))
                .expect("resolve fluid keys");
            let mut keys = std::collections::HashMap::new();
            let mut properties = std::collections::HashMap::new();
            for &(id, desc) in entries {
                let key = fake.fluid_key(id).expect("resolved fluid key");
                keys.insert(id.to_owned(), key);
                properties.insert(key, fluid_props(desc));
            }
            Self { keys, properties }
        }
    }

    impl mod_api::Host for FluidRegistryHost {
        fn backend(&self) -> Option<mod_api::BackendRef<'_>> {
            Some(mod_api::__private::backend_ref(self))
        }
    }
    impl mod_api::Backend for FluidRegistryHost {}
    mod_api::impl_host_areas!(FluidRegistryHost, except(block_states));
    impl mod_api::prelude::BlockStatesHost for FluidRegistryHost {
        fn fluid_key(&self, id: &str) -> Option<mod_api::FluidKey> {
            self.keys.get(id).copied()
        }
    }
    mod_api::impl_backend_areas!(FluidRegistryHost, except(block_states));
    impl mod_api::prelude::BlockStatesBackend for FluidRegistryHost {
        fn fluid_type_properties(
            &self,
            fluid: mod_api::FluidKey,
        ) -> Option<mod_api::FluidTypeProperties> {
            self.properties.get(&fluid).cloned()
        }
    }

    type RegionDraw = (String, [f32; 4], [f32; 4], Option<u32>);

    #[derive(Default)]
    struct SnapshotDraw {
        sprites: Vec<(String, [f32; 4], Option<u32>)>,
        regions: Vec<RegionDraw>,
    }

    impl mod_api::DrawContext for SnapshotDraw {
        fn fill(&mut self, _rect: [f32; 4], _argb: u32) {}
        fn sprite_whole(&mut self, name: &str, dst: [f32; 4], tint: Option<u32>) -> bool {
            self.sprites.push((name.to_owned(), dst, tint));
            true
        }
        fn sprite_region(
            &mut self,
            name: &str,
            src: [f32; 4],
            dst: [f32; 4],
            tint: Option<u32>,
        ) -> bool {
            self.regions.push((name.to_owned(), src, dst, tint));
            true
        }
        fn text_with_font(
            &mut self,
            _font: &mod_api::Identifier,
            _text: &Text,
            _at: [f32; 2],
            _argb: u32,
            _shadow: bool,
        ) -> Result<f32, mod_api::TextFormError> {
            Ok(0.0)
        }
        fn text_width_styled(&self, _text: &Text) -> f32 {
            0.0
        }
        fn gui_tooltip(
            &mut self,
            _lines: &[Text],
            _at: [f32; 2],
        ) -> Result<(), mod_api::TextFormError> {
            Ok(())
        }
        fn translated(
            &mut self,
            _by: [f32; 2],
            draw: &mut dyn FnMut(&mut dyn mod_api::DrawContext),
        ) {
            draw(self);
        }
        fn with_scissor(
            &mut self,
            _rect: [f32; 4],
            draw: &mut dyn FnMut(&mut dyn mod_api::DrawContext),
        ) -> Result<(), mod_api::GuiClipRefusal> {
            draw(self);
            Ok(())
        }
        fn contains_point(&self, _at: [f32; 2]) -> bool {
            true
        }
    }

    #[test]
    fn fluid_labels_resolve_via_fluid_registry_and_update_tracked_fluid_tanks() {
        let _guard = FluidLabelGuard::acquire();
        let water = mod_api::Identifier::parse("minecraft:water").expect("water id");
        let brine = mod_api::Identifier::parse("mekanism:brine").expect("brine id");
        let empty = mod_api::Identifier::parse("minecraft:empty").expect("empty id");
        let missing = mod_api::Identifier::parse("mekanism:nonexistent").expect("missing id");

        let host = FluidRegistryHost::with_fluids(&[
            ("minecraft:water", "block.minecraft.water"),
            ("mekanism:brine", "fluid_type.mekanism.brine"),
            ("minecraft:empty", "block.minecraft.air"),
        ]);

        assert_eq!(
            fluid_label(&host, &water),
            Some(Text::translate("block.minecraft.water", Vec::new()))
        );
        assert_eq!(
            fluid_label(&host, &brine),
            Some(Text::translate("fluid_type.mekanism.brine", Vec::new()))
        );
        assert_eq!(fluid_label(&host, &empty), None);
        assert_eq!(fluid_label(&host, &missing), None);

        let loaded = reload_fluid_labels(
            &host,
            [water.clone(), brine.clone(), empty.clone(), missing.clone()],
        );
        assert_eq!(loaded, 2);

        let mut writer = mod_api::wire::Writer::new();
        writer.put(&Some(water.clone()));
        let bytes = writer.into_bytes();
        let plan = MenuPlan::of(&mekanism_tile::menu_data::MenuShape {
            fluid_tanks: 1,
            ..Default::default()
        });
        let property = plan.fluid_types[0].property;
        let slots = [0i32, 250];
        let values = MenuValues::with_payloads(
            plan,
            Arc::new(move |slot: usize| slots.get(slot).copied()),
            Arc::new(move |index: i32| (index == property).then(|| bytes.clone())),
        );
        let readout = (*tracked_tank(&values, 0, 1_000, TankKind::Fluid))();
        assert_eq!(readout.amount, 250);
        assert_eq!(
            readout.resource,
            Some(Text::translate("block.minecraft.water", Vec::new()))
        );

        // Reloading with only brine drops stale water entries.
        assert_eq!(reload_fluid_labels(&host, [brine.clone()]), 1);
        assert_eq!(fluid_label_cached(&water), None);
        assert_eq!(
            fluid_label_cached(&brine),
            Some(Text::translate("fluid_type.mekanism.brine", Vec::new()))
        );
    }

    #[test]
    fn e1_electric_machine_progress_bar_snapshot_draws_real_menu_values() {
        // `GuiElectricMachine.java:25-39` + `GuiProgress.java:57-100`:
        // ProgressType::Bar at (86, 38) is 25x9 with 1px horizontal gutter (`inner = 23`);
        // at 100/200 = 0.5 progress, fill width = ceil(0.5 * 22) + 1 = 12 at dst [87, 38, 12, 9].
        let plan = MenuPlan::of(&mekanism_tile::menu_data::MenuShape {
            energy: Some(true),
            errors: 2,
            progress: true,
            active: true,
            ..Default::default()
        });
        // Slot layout: energy capacity (hi, lo), energy_per_tick, energy amount (hi, lo),
        // 2 error lamps (0, 0), progress (100, 200), active (1).
        let slots = [0, 20_000, 400, 0, 10_000, 0, 0, 100, 200, 1];
        let values = MenuValues::new(plan, Arc::new(move |slot: usize| slots.get(slot).copied()));
        let read = MachineReadout::from_values(
            &values,
            [
                RecipeError::NOT_ENOUGH_ENERGY,
                RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
            ],
        );

        let mut screen = crate::testkit::screen_for("mekanism:enrichment_chamber");
        crate::electric::electric_machine(&mut screen, &read);

        let mut draw = SnapshotDraw::default();
        screen.render(&mut draw, [0, 0], 0.0);

        assert!(
            draw.sprites.iter().any(|(name, dst, _)| {
                name == "mekanism:progress/bar/empty" && *dst == [86.0, 38.0, 25.0, 9.0]
            }),
            "expected empty progress bar sprite, got: {:?}",
            draw.sprites
        );
        assert!(
            draw.regions.iter().any(|(name, src, dst, _)| {
                name == "mekanism:progress/bar/full"
                    && *src == [1.0, 0.0, 12.0, 9.0]
                    && *dst == [87.0, 38.0, 12.0, 9.0]
            }),
            "expected 50% filled progress bar region [87, 38, 12, 9], got: {:?}",
            draw.regions
        );
        assert!(
            draw.sprites.iter().any(|(name, dst, _)| {
                name == "mekanism:tab/energy_info" && *dst == [-21.0, 141.0, 18.0, 18.0]
            }) || draw
                .sprites
                .iter()
                .any(|(name, _, _)| name == "mekanism:tab/energy_info"),
            "expected energy tab icon, got: {:?}",
            draw.sprites
        );
    }

    #[test]
    fn e2_chemical_washer_tank_warning_snapshot_draws_warning_and_registry_fluid_tooltip() {
        // `GuiChemicalWasher.java:32-42` + `GuiGauge.java:110-156`:
        // Fluid input gauge at (7, 13, 18, 60) warns on `NOT_ENOUGH_SECONDARY_INPUT`, painting
        // `mekanism:warning_background` on [8, 14, 16, 58] and `mekanism:warning` while the
        // tracked error slot is lit, and nothing once cleared.
        use mekanism_gui::element::Element;
        use std::sync::atomic::{AtomicI32, Ordering};

        let _guard = FluidLabelGuard::acquire();
        let water = mod_api::Identifier::parse("minecraft:water").expect("water id");
        let host = FluidRegistryHost::with_fluids(&[("minecraft:water", "block.minecraft.water")]);
        assert_eq!(reload_fluid_labels(&host, [water.clone()]), 1);

        let mut writer = mod_api::wire::Writer::new();
        writer.put(&Some(water.clone()));
        let water_bytes = writer.into_bytes();

        let plan = MenuPlan::of(&mekanism_tile::menu_data::MenuShape {
            energy: Some(true),
            errors: 4,
            fluid_tanks: 1,
            chemical_tanks: 2,
            active: true,
            ..Default::default()
        });
        let fluid_prop = plan.fluid_types[0].property;
        let warn_slot = plan.errors.expect("error slots").first as usize + 2;
        let warn_flag = Arc::new(AtomicI32::new(1));
        let warn_read = Arc::clone(&warn_flag);

        // Provide non-zero capacity/amount for fluid tank 0 and toggle the secondary-input warning.
        let fluid_amount_start = plan.fluid_tanks[0] as usize;
        let values = MenuValues::with_payloads(
            plan,
            Arc::new(move |slot: usize| {
                if slot == warn_slot {
                    Some(warn_read.load(Ordering::Relaxed))
                } else if slot == fluid_amount_start + 1 {
                    Some(250)
                } else {
                    Some(0)
                }
            }),
            Arc::new(move |index: i32| (index == fluid_prop).then(|| water_bytes.clone())),
        );
        let read = MachineReadout::from_values(
            &values,
            [
                RecipeError::NOT_ENOUGH_ENERGY,
                RecipeError::NOT_ENOUGH_INPUT,
                RecipeError::NOT_ENOUGH_SECONDARY_INPUT,
                RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
            ],
        );
        let fluid_in = tracked_tank(&values, 0, 10_000, TankKind::Fluid);
        let chem_in = tracked_tank(&values, 0, 10_000, TankKind::Chemical);
        let chem_out = tracked_tank(&values, 1, 10_000, TankKind::Chemical);

        let mut screen = crate::testkit::screen_for("mekanism:chemical_washer");
        crate::chemical::chemical_washer(&mut screen, &read, &chem_in, &fluid_in, &chem_out);

        // Snapshot with tank warning lit: warning backdrop appears on the fluid gauge
        // (`GuiGauge.java:113-117`; the right-half `WARNING_TEXTURE` stripe is only drawn when
        // a contents sprite fills >98% of the gauge).
        let mut lit = SnapshotDraw::default();
        screen.render(&mut lit, [0, 0], 0.0);
        assert!(
            lit.sprites.iter().any(|(name, dst, _)| {
                name == "mekanism:warning_background" && *dst == [8.0, 14.0, 16.0, 58.0]
            }),
            "expected warning backdrop on fluid gauge [8, 14, 16, 58], got: {:?}",
            lit.sprites
        );

        // Fluid gauge tooltip contains the registry-resolved water label.
        let fluid_gauge = screen
            .root_mut()
            .state_mut()
            .children_mut()
            .iter_mut()
            .find(|child| {
                child.element_type() == "gauge"
                    && child.rect() == mekanism_gui::geometry::Rect::new(7, 13, 18, 60)
            })
            .expect("fluid gauge at (7, 13)");
        fluid_gauge.update_tooltip([10, 20]);
        let tooltip_debug = format!("{:?}", fluid_gauge.state().tooltip);
        assert!(
            tooltip_debug.contains("block.minecraft.water"),
            "fluid gauge tooltip must resolve water via fluid registry: {tooltip_debug}"
        );

        // Snapshot with tank warning cleared: neither warning sprite is drawn.
        warn_flag.store(0, Ordering::Relaxed);
        let mut clear = SnapshotDraw::default();
        screen.render(&mut clear, [0, 0], 0.0);
        assert!(
            !clear.sprites.iter().any(|(name, _, _)| {
                name == "mekanism:warning_background" || name == "mekanism:warning"
            }),
            "warning sprites must disappear once the tracked error slot clears"
        );
    }
}
