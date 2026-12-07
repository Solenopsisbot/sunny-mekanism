// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The screens in `client/gui`'s root: the panel each one opens and the lines it draws.
//!
//! Every machine screen is its [`crate::screen::Blueprint`] plus the elements it adds, and those
//! elements are the content packages' (E3 machines, E9 multiblocks, D2 gauges, D3 buttons and
//! slots, D5 the machine screens themselves). What belongs to this package is the frame: the size
//! of each screen, how far its title and inventory labels move from the default, whether it lays
//! its own slots out, which tabs it always has ([`crate::tile`]) and which of its own
//! ([`root_tabs`]).
//!
//! [`open_root_screen`] is the join: it makes the screen, adds the standard tabs and the root
//! screen's own, and then hands it to the package that owns the screen's elements.
//!
//! Sizes and offsets are Mekanism's, from each screen's constructor:
//!
//! ```text
//! GuiPersonalStorageTile   DEFAULT_IMAGE_HEIGHT + 56
//! GuiTeleporter            DEFAULT_IMAGE_HEIGHT + 74, titleLabelY -= 2, inventoryLabelY += 1
//! GuiThermoelectricBoiler  DEFAULT_IMAGE_WIDTH + 42, inventoryLabelX += 21, inventoryLabelY += 2
//! ```

use crate::screen::Blueprint;
use crate::screen::registry::ScreenKind;

/// Vanilla's container panel width (`AbstractContainerScreen.DEFAULT_IMAGE_WIDTH`).
pub const DEFAULT_IMAGE_WIDTH: i32 = 176;
/// Vanilla's container panel height (`DEFAULT_IMAGE_HEIGHT`).
pub const DEFAULT_IMAGE_HEIGHT: i32 = 166;

/// One root screen's frame: its panel, its labels and whether it lays its own slots out
/// (`dynamicSlots`).
///
/// A screen that lays its slots out itself (`dynamicSlots`) adds a slot element per menu slot from
/// the machine's side configuration, so its [`Blueprint::slots`] stays empty and the game draws
/// the menu's slots from the layout alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenFrameSpec {
    /// The panel's width (`imageWidth`).
    pub width: i32,
    /// The panel's height (`imageHeight`).
    pub height: i32,
    /// How far the title moves from `[8, 6]` (`titleLabelX`/`titleLabelY`'s adjustments).
    pub title_label_offset: [i32; 2],
    /// How far the inventory label moves from `[8, height - 94]`.
    pub inventory_label_offset: [i32; 2],
    /// Whether the screen lays its own slots out (`dynamicSlots = true`).
    pub dynamic_slots: bool,
    /// Whether the menu shows the player's inventory; a multiblock's stats screen shows none
    /// (`EmptyTileContainer`).
    pub empty: bool,
}

impl ScreenFrameSpec {
    /// A vanilla-sized screen with no offsets and no own slots.
    pub const fn standard() -> Self {
        Self {
            width: DEFAULT_IMAGE_WIDTH,
            height: DEFAULT_IMAGE_HEIGHT,
            title_label_offset: [0, 0],
            inventory_label_offset: [0, 0],
            dynamic_slots: false,
            empty: false,
        }
    }

    /// A screen of a taller or wider panel (`super(container, inv, title, width, height)`).
    pub const fn sized(width: i32, height: i32) -> Self {
        Self {
            width,
            height,
            title_label_offset: [0, 0],
            inventory_label_offset: [0, 0],
            dynamic_slots: false,
            empty: false,
        }
    }

    /// With no player inventory shown (`EmptyTileContainer`).
    pub const fn empty(mut self) -> Self {
        self.empty = true;
        self
    }

    /// With the screen laying its own slots out (`dynamicSlots = true`).
    pub const fn dynamic(mut self) -> Self {
        self.dynamic_slots = true;
        self
    }

    /// With the title moved by `offset` (`titleLabelX/Y` adjustments).
    pub const fn title_at(mut self, offset: [i32; 2]) -> Self {
        self.title_label_offset = offset;
        self
    }

    /// With the inventory label moved by `offset` (`inventoryLabelX/Y` adjustments).
    pub const fn inventory_at(mut self, offset: [i32; 2]) -> Self {
        self.inventory_label_offset = offset;
        self
    }

    /// The panel's blueprint: the two labels at their places, the player inventory where every
    /// machine menu puts it (`MekanismContainer.BASE_Y_OFFSET`), and no slots of its own.
    pub fn blueprint(&self) -> Blueprint {
        // The default inventory label is measured from the panel's own height
        // (`inventoryLabelY = imageHeight - 94`), so it is computed here and not taken from a
        // vanilla-sized blueprint.
        let mut blueprint = Blueprint::new(self.width, self.height);
        blueprint.inventory = Some([8, 84]);
        blueprint.dynamic_slots = self.dynamic_slots;
        if self.empty {
            blueprint.inventory = None;
            blueprint.draw_inventory = false;
        }
        blueprint.title_label = [
            blueprint.title_label[0] + self.title_label_offset[0],
            blueprint.title_label[1] + self.title_label_offset[1],
        ];
        blueprint.inventory_label = [
            blueprint.inventory_label[0] + self.inventory_label_offset[0],
            blueprint.inventory_label[1] + self.inventory_label_offset[1],
        ];
        blueprint
    }
}

/// The root screens, by their menu type's name (`mekanism:<block name>`).
///
/// Each is the frame the screen opens with, plus the tabs its Java constructor adds beyond the
/// standard ones ([`root_tabs`]). Machine-specific elements (gauges, bars, inner screens, slots,
/// buttons) are added by the screen body passed to [`open_root_screen`].
pub const ROOT_SCREENS: [(&str, ScreenFrameSpec); 21] = [
    // `GuiPersonalStorageTile`: `DEFAULT_IMAGE_HEIGHT + 56`, `dynamicSlots = true`.
    (
        "personal_chest",
        ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH, DEFAULT_IMAGE_HEIGHT + 56).dynamic(),
    ),
    // `GuiLaserTractorBeam`: `dynamicSlots = true`.
    ("laser_tractor_beam", ScreenFrameSpec::standard().dynamic()),
    // `GuiEnergyCube`: `dynamicSlots = true`; its security tab is 28 pixels up for the armour
    // holder (`SECURITY_TAB_Y_ARMOR`).
    ("energy_cube", ScreenFrameSpec::standard().dynamic()),
    // `GuiFluidTank`: `dynamicSlots = true`.
    ("fluid_tank", ScreenFrameSpec::standard().dynamic()),
    // `GuiChemicalTank`: `dynamicSlots = true`, its inventory label ends at 85.
    ("chemical_tank", ScreenFrameSpec::standard().dynamic()),
    // `GuiDynamicTank`: `dynamicSlots = true`, `inventoryLabelY += 2`.
    (
        "dynamic_tank",
        ScreenFrameSpec::standard().dynamic().inventory_at([0, 2]),
    ),
    // `GuiTeleporter`: 74 taller, `titleLabelY -= 2`, `inventoryLabelY += 1`, `dynamicSlots`.
    (
        "teleporter",
        ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH, DEFAULT_IMAGE_HEIGHT + 74)
            .dynamic()
            .title_at([0, -2])
            .inventory_at([0, 1]),
    ),
    // `GuiQuantumEntangloporter`: the same frame as the teleporter.
    (
        "quantum_entangloporter",
        ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH, DEFAULT_IMAGE_HEIGHT + 74)
            .dynamic()
            .title_at([0, -2])
            .inventory_at([0, 1]),
    ),
    // `GuiSPS`: 16 taller, `inventoryLabelY += 2`, `dynamicSlots`.
    (
        "sps_casing",
        ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH, DEFAULT_IMAGE_HEIGHT + 16)
            .dynamic()
            .inventory_at([0, 2]),
    ),
    // `GuiModificationStation`: 64 taller, `inventoryLabelY += 2`, `dynamicSlots`.
    (
        "modification_station",
        ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH, DEFAULT_IMAGE_HEIGHT + 64)
            .dynamic()
            .inventory_at([0, 2]),
    ),
    // `GuiInductionMatrix`: `inventoryLabelY += 2`, `dynamicSlots`.
    (
        "induction_casing",
        ScreenFrameSpec::standard().dynamic().inventory_at([0, 2]),
    ),
    // `GuiMatrixStats`: `titleLabelY -= 1`, empty container (no player inventory).
    (
        "induction_port",
        ScreenFrameSpec::standard().title_at([0, -1]).empty(),
    ),
    // `GuiThermoelectricBoiler`: 42 wider, `inventoryLabelX += 21`, `inventoryLabelY += 2`,
    // `titleLabelY -= 1`, `dynamicSlots`.
    (
        "boiler_casing",
        ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH + 42, DEFAULT_IMAGE_HEIGHT)
            .dynamic()
            .title_at([0, -1])
            .inventory_at([21, 2]),
    ),
    // `GuiBoilerStats`: the standard frame, empty container.
    ("boiler_valve", ScreenFrameSpec::standard().empty()),
    // `GuiThermalEvaporationController`: 20 wider, `inventoryLabelX += 10`,
    // `inventoryLabelY += 2`, `dynamicSlots`.
    (
        "thermal_evaporation_controller",
        ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH + 20, DEFAULT_IMAGE_HEIGHT)
            .dynamic()
            .inventory_at([10, 2]),
    ),
    // `GuiDimensionalStabilizer`: `inventoryLabelY += 2`, `dynamicSlots`.
    (
        "dimensional_stabilizer",
        ScreenFrameSpec::standard().dynamic().inventory_at([0, 2]),
    ),
    // `GuiFilterHolder`: 100 wider and 88 taller, `inventoryLabelX += 50`, `dynamicSlots`.
    (
        "filter_holder",
        ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH + 100, DEFAULT_IMAGE_HEIGHT + 88)
            .dynamic()
            .inventory_at([50, 0]),
    ),
    // `GuiLogisticalSorter`: the standard frame, no own slots.
    ("logistical_sorter", ScreenFrameSpec::standard()),
    // `GuiLaserAmplifier`: `dynamicSlots`.
    ("laser_amplifier", ScreenFrameSpec::standard().dynamic()),
    // `GuiSecurityDesk`: 64 taller, `titleLabelY -= 2`, `dynamicSlots`.
    (
        "security_desk",
        ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH, DEFAULT_IMAGE_HEIGHT + 64)
            .dynamic()
            .title_at([0, -2]),
    ),
    // `GuiModuleTweaker`: 90 wider and 20 taller, no own slots.
    (
        "module_tweaker",
        ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH + 90, DEFAULT_IMAGE_HEIGHT + 20),
    ),
];

/// The declared screen for `menu` (`mekanism:<name>`), as a [`ScreenKind`] the catalog registers.
pub fn root_screen(menu: &str) -> Option<ScreenKind> {
    let name = menu.strip_prefix("mekanism:")?;
    ROOT_SCREENS
        .iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(candidate, spec)| ScreenKind::new(format!("mekanism:{candidate}"), spec.blueprint()))
}

/// A tab a root screen adds beyond the standard machine tabs (`Gui*`'s `addGuiElements`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootTab {
    /// `GuiEnergyTab`: the machine's energy and rate, on the left at y 137.
    Energy,
    /// `GuiHeatTab`: the machine's temperature, on the left at y 109.
    Heat,
    /// `GuiContainerEditModeTab`: a tank's fill/empty mode, on the left at y 138.
    ContainerEditMode,
    /// `GuiVisualsTab`: whether a multiblock draws its visualisation, a local toggle
    /// (`toggleClientRendering`).
    Visuals,
    /// `GuiAmplifierTab`: the laser amplifier's redstone output mode, on the right at y 109.
    Amplifier,
    /// `GuiMatrixTab` on an induction matrix: the multiblock's main tab, which package E9 draws.
    MultiblockMain,
    /// `GuiMatrixTab` (or `GuiBoilerTab`) on a multiblock's own block: the stats tab.
    MultiblockStats,
}

impl RootTab {
    /// The tab kind this declaration names, or `None` for the multiblock tabs, which are package
    /// E9's elements rather than a [`TabKind`](mekanism_gui::tab::TabKind).
    pub const fn kind(self) -> Option<mekanism_gui::tab::TabKind> {
        use mekanism_gui::tab::TabKind;
        match self {
            Self::Energy => Some(TabKind::Energy),
            Self::Heat => Some(TabKind::Heat),
            Self::ContainerEditMode => Some(TabKind::ContainerEditMode),
            Self::Visuals => Some(TabKind::Visuals),
            Self::Amplifier => Some(TabKind::Amplifier),
            Self::MultiblockMain | Self::MultiblockStats => None,
        }
    }
}

/// The tabs each root screen adds beyond the standard ones, from its constructor's
/// `addGuiElements` in `client/gui`'s root.
///
/// The multiblock blocks' `Gui*Tab` elements are package E9's, so they are declared here and not
/// built: [`RootTab::kind`] answers `None` for them.
pub fn root_tabs(menu: &str) -> &'static [RootTab] {
    let name = match menu.strip_prefix("mekanism:") {
        Some(name) => name,
        None => return &[],
    };
    match name.as_bytes() {
        // `GuiEnergyCube`: `GuiEnergyTab`, and its security tab 28 pixels up for the armour holder.
        b"energy_cube" => &[RootTab::Energy],
        // `GuiFluidTank`: the container edit mode tab.
        b"fluid_tank" => &[RootTab::ContainerEditMode],
        // `GuiDynamicTank`: the container edit mode tab.
        b"dynamic_tank" => &[RootTab::ContainerEditMode],
        // `GuiQuantumEntangloporter`: its energy and heat tabs.
        b"quantum_entangloporter" => &[RootTab::Energy, RootTab::Heat],
        // `GuiModificationStation`: the energy tab.
        b"modification_station" => &[RootTab::Energy],
        // `GuiInductionMatrix`: the matrix's stats tab and its energy tab.
        b"induction_casing" => &[RootTab::MultiblockStats, RootTab::Energy],
        // `GuiMatrixStats`: the matrix's main tab and its energy tab.
        b"induction_port" => &[RootTab::MultiblockMain, RootTab::Energy],
        // `GuiThermoelectricBoiler`: the boiler's stats tab and its heat tab.
        b"boiler_casing" => &[RootTab::MultiblockStats, RootTab::Heat],
        // `GuiBoilerStats`: the boiler's main tab and its heat tab.
        b"boiler_valve" => &[RootTab::MultiblockMain, RootTab::Heat],
        // `GuiThermalEvaporationController`: the heat tab.
        b"thermal_evaporation_controller" => &[RootTab::Heat],
        // `GuiDimensionalStabilizer`: the visuals and energy tabs.
        b"dimensional_stabilizer" => &[RootTab::Visuals, RootTab::Energy],
        // `GuiLaserAmplifier`: the energy tab and the amplifier's own mode tab.
        b"laser_amplifier" => &[RootTab::Energy, RootTab::Amplifier],
        _ => &[],
    }
}

/// Where a root screen's security tab goes: 34 for every screen, or 6 for the energy cube, whose
/// armour holder takes the tab's usual place (`GuiEnergyCube.java:31-34`,
/// `SECURITY_TAB_Y_ARMOR`).
pub fn root_security_y(menu: &str) -> i32 {
    match menu {
        "mekanism:energy_cube" => crate::tile::SECURITY_TAB_Y_ARMOR,
        _ => crate::tile::SECURITY_TAB_Y,
    }
}

/// A tab's tooltip lines, read each frame (`GuiEnergyTab`/`GuiHeatTab`'s `IBarInfoHandler`).
pub type TabLines = std::sync::Arc<dyn Fn() -> Vec<mod_api::Text> + Send + Sync>;

/// The state a root screen's standard tabs and its own need (`GuiMekanismTile` and
/// `GuiConfigurableTile`'s answers).
pub struct FrameTabs<'a> {
    /// The machine's block position, which the tabs' interactions are sent to.
    pub pos: mod_api::BlockPos,
    /// Which of the standard tabs the machine has.
    pub tabs: &'a crate::tile::TileTabs,
    /// The redstone control answer, for a machine with the redstone tab.
    pub redstone: Option<crate::tile::RedstoneTabState>,
    /// The security answer, for a machine with the security tab.
    pub security: Option<std::sync::Arc<dyn crate::tile::SecurityTabState>>,
    /// The two configuration windows' initial state.
    pub config: Option<crate::tile::ConfigTabs>,
    /// The energy tab's lines, read each frame (`GuiEnergyTab`'s `IBarInfoHandler`).
    pub energy: Option<TabLines>,
    /// The heat tab's lines, read each frame (`GuiHeatTab`'s `IBarInfoHandler`).
    pub heat: Option<TabLines>,
}

/// Builds one of the root screens: its frame, the standard tabs every machine has, the tabs its own
/// class adds and then the elements the package that owns them supplies
/// (`MekanismScreen::new` → `addGenericTabs` → `addGuiElements` → the body).
///
/// Returns `None` for a name that is not a root screen.
pub fn open_root_screen(
    menu: &str,
    frame: mekanism_gui::screen::ScreenFrame,
    title: mod_api::Text,
    inventory: mod_api::Text,
    tabs: &FrameTabs<'_>,
    body: impl FnOnce(&mut crate::screen::MekanismScreen),
) -> Option<crate::screen::MekanismScreen> {
    let kind = root_screen(menu)?;
    let mut tabs_state = *tabs.tabs;
    tabs_state = tabs_state.with_security_y(root_security_y(menu));
    let mut screen = crate::screen::MekanismScreen::new(frame, kind.blueprint, title, inventory);
    crate::tile::add_standard_tabs(
        &mut screen,
        tabs.pos,
        &tabs_state,
        tabs.redstone,
        tabs.security.clone(),
        tabs.config,
    );
    for tab in root_tabs(menu) {
        match tab {
            RootTab::Energy => {
                if let Some(lines) = tabs.energy.clone() {
                    let mut energy =
                        mekanism_gui::tab::Tab::left(mekanism_gui::tab::TabKind::Energy);
                    energy = energy.tooltip(move || mekanism_gui::geometry::Tooltip::new(lines()));
                    screen.add_element(Box::new(energy));
                }
            }
            RootTab::Heat => {
                if let Some(lines) = tabs.heat.clone() {
                    screen.add_element(Box::new(mekanism_gui::tab::Tab::heat(move || lines())));
                }
            }
            RootTab::ContainerEditMode => {
                screen.add_element(Box::new(
                    mekanism_gui::tab::Tab::left(mekanism_gui::tab::TabKind::ContainerEditMode)
                        .sends(
                            tabs.pos,
                            mekanism_network::to_server::gui::GuiInteraction::NextMode,
                            Some(mekanism_network::to_server::gui::GuiInteraction::PreviousMode),
                        ),
                ));
            }
            RootTab::Amplifier => {
                screen.add_element(Box::new(
                    mekanism_gui::tab::Tab::right(
                        mekanism_gui::tab::TabKind::Amplifier,
                        frame.image_width,
                    )
                    .sends(
                        tabs.pos,
                        mekanism_network::to_server::gui::GuiInteraction::NextMode,
                        Some(mekanism_network::to_server::gui::GuiInteraction::PreviousMode),
                    ),
                ));
            }
            // `GuiVisualsTab` toggles the client's own rendering and the multiblock tabs are E9's:
            // neither has a tab element to add here.
            RootTab::Visuals | RootTab::MultiblockMain | RootTab::MultiblockStats => {}
        }
    }
    body(&mut screen);
    Some(screen)
}

/// Warning kinds accepted by [`crate::screen::MekanismScreen::track_warning`].
pub use mekanism_inventory::warning::WarningType;

/// Adds a [`mekanism_gui::tab::Tab::warnings`] (`GuiWarningTab`, `GuiWarningTab.java:24-44`)
/// reading `screen.warnings_shared()` on the panel's left (`left = true`, `x = -26`) or right
/// (`left = false`, `x = image_width`) edge at `y = 109`.
pub fn add_warning_tab(screen: &mut crate::screen::MekanismScreen, left: bool) {
    let warnings = screen.warnings_shared();
    let image_width = screen.frame().image_width;
    screen.add_element(Box::new(mekanism_gui::tab::Tab::warnings(
        warnings,
        left,
        image_width,
    )));
}

/// One row of a filter list, as the manager that owns the filters answers it
/// (`MovableFilterButton`'s view of a `FilterManager`).
///
/// A row's text and stacks come from the caller ([`FilterListSource::row`]): naming an item, a mod
/// or a tag needs a host, and the element framework draws without one.
#[derive(Clone, Debug)]
pub struct FilterRowData {
    /// The filter's identity, which rebuilds the row's stack display when it changes
    /// (`filter != prevFilter`).
    pub id: u64,
    /// Whether the filter takes part in matching (`isEnabled`).
    pub enabled: bool,
    /// Whether the filter names anything to match (`hasFilter`).
    pub has_filter: bool,
    /// Which filter interface it implements, which tints the row
    /// (`MovableFilterButton.drawBackground`).
    pub family: mekanism_gui::button::FilterFamily,
    /// The line the row scrolls beside the slot (`getHoverName`, the tag name, the mod id).
    pub descriptor: Option<mod_api::Text>,
    /// The row's second, 0.7-scaled line, if it has one.
    pub secondary: Option<mod_api::Text>,
    /// The stacks the row's display cycles (`asSlotDisplay(...).resolveForStacks`).
    pub stacks: Vec<mod_api::ItemStack>,
}

impl FilterRowData {
    /// The row as package D3's filter button draws it.
    pub fn row(&self) -> mekanism_gui::button::FilterRow {
        mekanism_gui::button::FilterRow {
            id: self.id,
            enabled: self.enabled,
            family: self.family,
            has_filter: self.has_filter,
            descriptor: self.descriptor.clone(),
            secondary: self.secondary.clone(),
            stacks: self.stacks.clone(),
        }
    }
}

/// What a filter list reads: its manager's count and rows, and what a row's press opens
/// (`FilterManager`, `SortableFilterManager`).
pub trait FilterListSource: Send + Sync {
    /// How many filters the block has (`filterManager.count`).
    fn filter_count(&self) -> i32;
    /// The row at `index` in the whole list, or `None` past the end (`getFilter`).
    fn row(&self, index: usize) -> Option<FilterRowData>;
    /// Opens the chooser for the filter at `index` (`GuiFilterHolder.onClick`).
    fn open_filter(&self, index: usize);
}

/// A filter list's geometry: the two holders, the scroll bar and the rows.
///
/// `GuiFilterHolder` and `GuiQIOFilterHandler` are the same list at different sizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilterListGeometry {
    /// The list's holder (`GuiElementHolder`).
    pub holder: mekanism_gui::geometry::Rect,
    /// The new-filter button's own holder, when the screen has one.
    pub button_holder: Option<mekanism_gui::geometry::Rect>,
    /// The scroll bar, which is as tall as the list.
    pub scroll_bar: mekanism_gui::geometry::Rect,
    /// How many rows a page holds (`FILTER_COUNT`).
    pub rows: i32,
    /// How far apart the rows start (`29`, or `22` for the QIO handler).
    pub row_spacing: i32,
}

impl FilterListGeometry {
    /// `GuiFilterHolder`: an 85 by 140 inner screen, the list at `(95, 17)` 158 by 118, its button's
    /// holder at `(95, 135)` 158 by 22, the bar at `(253, 17)` and four 29-pixel rows from
    /// `(96, 18)`.
    pub const FILTER_HOLDER: Self = Self {
        holder: mekanism_gui::geometry::Rect::new(95, 17, 158, 118),
        button_holder: Some(mekanism_gui::geometry::Rect::new(95, 135, 158, 22)),
        scroll_bar: mekanism_gui::geometry::Rect::new(253, 17, 14, 140),
        rows: 4,
        row_spacing: 29,
    };

    /// `GuiQIOFilterHandler`: the list at `(9, 30)` 204 by 68, its button's holder at `(9, 98)`,
    /// the bar at `(213, 30)` 90 tall and three 22-pixel rows from `(10, 31)`.
    pub const QIO_HANDLER: Self = Self {
        holder: mekanism_gui::geometry::Rect::new(9, 30, 204, 68),
        button_holder: Some(mekanism_gui::geometry::Rect::new(9, 98, 204, 22)),
        scroll_bar: mekanism_gui::geometry::Rect::new(213, 30, 14, 90),
        rows: 3,
        row_spacing: 22,
    };

    /// Row `index`'s rectangle: the holder's left edge plus one, `row_spacing` down from the
    /// holder's top plus one (`new MovableFilterButton(this, 96, 18 + i * 29, …)`).
    pub fn row(&self, index: i32) -> mekanism_gui::geometry::Rect {
        mekanism_gui::geometry::Rect::new(
            self.holder.x + 1,
            self.holder.y + 1 + index * self.row_spacing,
            self.holder.width - 2,
            self.row_spacing,
        )
    }

    /// The new-filter button inside its holder (`(10, 99)` 202 by 20 in the QIO handler).
    pub fn new_filter_button(&self) -> Option<mekanism_gui::geometry::Rect> {
        self.button_holder.map(|holder| {
            mekanism_gui::geometry::Rect::new(
                holder.x + 1,
                holder.y + 1,
                holder.width - 2,
                holder.height - 2,
            )
        })
    }
}

/// The first visible row, `((count - page) + 0.5) * scroll` truncated and clamped to
/// `0..=(count - page)`, or zero while the list fits (`GuiScrollableElement.getCurrentSelection`,
/// `GuiScrollableElement.java:86-88,104-106`).
pub fn filter_row_selection(
    persistence: &mekanism_gui::scroll::ScrollPersistence,
    count: i32,
    page: i32,
) -> i32 {
    if count <= page {
        return 0;
    }
    let max_offset = count - page;
    let scroll = persistence.scroll().clamp(0.0, 1.0);
    (((f64::from(max_offset) + 0.5) * scroll) as i32).clamp(0, max_offset)
}

/// How many rows of `page` a list of `count` filters shows from `selection`
/// (`FilterButton.getFilter`'s `index + selection < count` visibility).
pub fn visible_filter_rows(count: i32, selection: i32, page: i32) -> i32 {
    (count - selection).clamp(0, page)
}

/// `MOVE_FILTER_TO_TOP`/`MOVE_FILTER_UP` from the second row on (`if (index > 0)`), which is the
/// up arrow's press.
pub fn filter_move_up(
    index: usize,
    count: usize,
    shift: bool,
) -> Option<mekanism_network::to_server::gui::GuiInteraction> {
    use mekanism_network::to_server::gui::GuiInteraction;
    if count == 0 || index == 0 {
        return None;
    }
    Some(if shift {
        GuiInteraction::MoveFilterToTop
    } else {
        GuiInteraction::MoveFilterUp
    })
}

/// `MOVE_FILTER_TO_BOTTOM`/`MOVE_FILTER_DOWN` while a later filter exists
/// (`if (index < filterManager.count() - 1)`).
pub fn filter_move_down(
    index: usize,
    count: usize,
    shift: bool,
) -> Option<mekanism_network::to_server::gui::GuiInteraction> {
    use mekanism_network::to_server::gui::GuiInteraction;
    if count == 0 || index + 1 >= count {
        return None;
    }
    Some(if shift {
        GuiInteraction::MoveFilterToBottom
    } else {
        GuiInteraction::MoveFilterDown
    })
}

/// Adds a filter list to `screen`: its scroll bar and its rows, each reading the bar's selection
/// (`GuiFilterHolder.addGuiElements`, `GuiQIOFilterHandler.addGuiElements`).
///
/// A row's content is `source`'s; its three presses are Java's: the row opens its filter, the two
/// arrows ask the server to move it, and the radio asks it to switch on or off. The caller adds the
/// list's holders, its button and whatever its left screen draws.
///
/// Returns the scroll state, which survives a rebuild.
pub fn add_filter_list(
    screen: &mut crate::screen::MekanismScreen,
    pos: mod_api::BlockPos,
    geometry: FilterListGeometry,
    source: std::sync::Arc<dyn FilterListSource>,
) -> mekanism_gui::scroll::ScrollPersistence {
    use mekanism_gui::element::shared;
    use mekanism_network::to_server::gui::GuiInteraction;
    let persistence = mekanism_gui::scroll::ScrollPersistence::new();
    let page = geometry.rows;
    let bar_source = std::sync::Arc::clone(&source);
    screen.add_element(Box::new(mekanism_gui::scroll::ScrollBar::with_persistence(
        geometry.scroll_bar.x,
        geometry.scroll_bar.y,
        geometry.scroll_bar.height,
        move || bar_source.filter_count(),
        move || page,
        persistence.clone(),
    )));
    let first_index = {
        let persistence = persistence.clone();
        let source = std::sync::Arc::clone(&source);
        shared(move || filter_row_selection(&persistence, source.filter_count(), page) as usize)
    };
    let total = {
        let source = std::sync::Arc::clone(&source);
        shared(move || source.filter_count().max(0) as usize)
    };
    for index in 0..geometry.rows as usize {
        let row_source = {
            let source = std::sync::Arc::clone(&source);
            let first_index = first_index.clone();
            mekanism_gui::button::shared(move || {
                let actual = first_index() + index;
                source.row(actual).map(|row| row.row())
            })
        };
        let open = std::sync::Arc::clone(&source);
        let on_press: mekanism_gui::button::FilterRowPress = Box::new(move |_host, _id, actual| {
            open.open_filter(actual);
            true
        });
        let on_toggle = move |host: &mut dyn mod_api::ClientHost, actual: usize| {
            send_filter_interaction(host, pos, GuiInteraction::ToggleFilterState, actual)
        };
        let up_count = total.clone();
        let on_up = move |host: &mut dyn mod_api::ClientHost, actual: usize, shift: bool| {
            match filter_move_up(actual, up_count(), shift) {
                Some(interaction) => send_filter_interaction(host, pos, interaction, actual),
                None => false,
            }
        };
        let down_count = total.clone();
        let on_down = move |host: &mut dyn mod_api::ClientHost, actual: usize, shift: bool| {
            match filter_move_down(actual, down_count(), shift) {
                Some(interaction) => send_filter_interaction(host, pos, interaction, actual),
                None => false,
            }
        };
        screen.add_element(Box::new(mekanism_gui::button::MovableFilterButton::new(
            geometry.row(index as i32),
            index,
            first_index.clone(),
            row_source,
            total.clone(),
            on_press,
            on_toggle,
            on_up,
            on_down,
        )));
    }
    persistence
}

/// A row's index as the interaction carries it (`PacketGuiInteract`'s `extra`).
fn send_filter_interaction(
    host: &mut dyn mod_api::ClientHost,
    pos: mod_api::BlockPos,
    interaction: mekanism_network::to_server::gui::GuiInteraction,
    index: usize,
) -> bool {
    let Ok(index) = i32::try_from(index) else {
        log::error!("cannot send filter index {index} as a Java int");
        return false;
    };
    mekanism_gui::packets::send_gui_interaction(host, pos, interaction, index)
}

/// Every root screen's kind, for a [`crate::screen::registry::ScreenCatalog`].
pub fn root_screens() -> Vec<ScreenKind> {
    ROOT_SCREENS
        .iter()
        .map(|(name, spec)| ScreenKind::new(format!("mekanism:{name}"), spec.blueprint()))
        .collect()
}

/// One shipped root menu screen (`MekanismContainerTypes` + `ClientRegistration`), pairing its
/// shipped menu JSON name (`mekanism:<menu>`) with its [`ROOT_SCREENS`] frame, container player
/// inventory offset, and optional armor sidebar `(armor_x, armor_y, offhand_offset)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShippedRootMenu {
    /// Shipped menu JSON stem (`mekanism:<menu>`).
    pub menu: &'static str,
    /// Frame entry name in [`ROOT_SCREENS`].
    pub root_spec: &'static str,
    /// Container player inventory offset (`MekanismContainerTypes.java`'s `.offset(x, y)`).
    pub inventory_offset: [i32; 2],
    /// Optional armor sidebar `(x, y, offhand_offset)` (`ContainerTypeDeferredRegister.armorSideBar`).
    pub armor_sidebar: Option<(i32, i32, i32)>,
}

impl ShippedRootMenu {
    const fn new(
        menu: &'static str,
        root_spec: &'static str,
        inventory_offset: [i32; 2],
        armor_sidebar: Option<(i32, i32, i32)>,
    ) -> Self {
        Self {
            menu,
            root_spec,
            inventory_offset,
            armor_sidebar,
        }
    }
}

/// The 18 shipped root menu screens not owned by `mekanism-machine-screens` or
/// `mekanism-feature-screens`: 13 direct [`ROOT_SCREENS`] matches plus 5 container-type aliases
/// (`MekanismContainerTypes.java:116-168`, `ClientRegistration.java:449-504`).
pub const SHIPPED_ROOT_MENUS: [ShippedRootMenu; 18] = [
    // Direct matches (13):
    // MekanismContainerTypes.java:157: armorSideBar() -> (-20, 67, 0)
    ShippedRootMenu::new("chemical_tank", "chemical_tank", [0, 0], Some((-20, 67, 0))),
    // MekanismContainerTypes.java:153: standard offset
    ShippedRootMenu::new(
        "dimensional_stabilizer",
        "dimensional_stabilizer",
        [0, 0],
        None,
    ),
    // MekanismContainerTypes.java:116: armorSideBar() -> (-20, 67, 0)
    ShippedRootMenu::new("dynamic_tank", "dynamic_tank", [0, 0], Some((-20, 67, 0))),
    // MekanismContainerTypes.java:159: armorSideBar(180, 41, 0)
    ShippedRootMenu::new("energy_cube", "energy_cube", [0, 0], Some((180, 41, 0))),
    // MekanismContainerTypes.java:158: armorSideBar() -> (-20, 67, 0)
    ShippedRootMenu::new("fluid_tank", "fluid_tank", [0, 0], Some((-20, 67, 0))),
    // MekanismContainerTypes.java:124: standard offset
    ShippedRootMenu::new("laser_amplifier", "laser_amplifier", [0, 0], None),
    // MekanismContainerTypes.java:125: standard offset
    ShippedRootMenu::new("laser_tractor_beam", "laser_tractor_beam", [0, 0], None),
    // MekanismContainerTypes.java:136: offset(0, 64).armorSideBar(8, 8, 8)
    ShippedRootMenu::new(
        "modification_station",
        "modification_station",
        [0, 64],
        Some((8, 8, 8)),
    ),
    // MekanismContainerTypes.java:132: offset(0, 74)
    ShippedRootMenu::new(
        "quantum_entangloporter",
        "quantum_entangloporter",
        [0, 74],
        None,
    ),
    // MekanismContainerTypes.java:135: offset(0, 64)
    ShippedRootMenu::new("security_desk", "security_desk", [0, 64], None),
    // MekanismContainerTypes.java:152: offset(0, 16)
    ShippedRootMenu::new("sps_casing", "sps_casing", [0, 16], None),
    // MekanismContainerTypes.java:141: offset(0, 74)
    ShippedRootMenu::new("teleporter", "teleporter", [0, 74], None),
    // MekanismContainerTypes.java:142: offset(10, 0)
    ShippedRootMenu::new(
        "thermal_evaporation_controller",
        "thermal_evaporation_controller",
        [10, 0],
        None,
    ),
    // Container-type aliases (5):
    // MekanismContainerTypes.java:164: personal_storage_block -> GuiPersonalStorageTile, offset(0, 56)
    ShippedRootMenu::new("personal_storage_block", "personal_chest", [0, 56], None),
    // MekanismContainerTypes.java:160: induction_matrix -> GuiInductionMatrix, armorSideBar(-20, 41, 0)
    ShippedRootMenu::new(
        "induction_matrix",
        "induction_casing",
        [0, 0],
        Some((-20, 41, 0)),
    ),
    // MekanismContainerTypes.java:168: matrix_stats -> GuiMatrixStats (EmptyTileContainer)
    ShippedRootMenu::new("matrix_stats", "induction_port", [0, 0], None),
    // MekanismContainerTypes.java:161: thermoelectric_boiler -> GuiThermoelectricBoiler, offset(21, 0)
    ShippedRootMenu::new("thermoelectric_boiler", "boiler_casing", [21, 0], None),
    // MekanismContainerTypes.java:167: boiler_stats -> GuiBoilerStats (EmptyTileContainer)
    ShippedRootMenu::new("boiler_stats", "boiler_valve", [0, 0], None),
];

/// Builds the [`ScreenKind`] for every shipped root menu in [`SHIPPED_ROOT_MENUS`], applying its
/// Java container player-inventory offset and armor sidebar geometry.
pub fn shipped_root_screens() -> Vec<ScreenKind> {
    SHIPPED_ROOT_MENUS
        .iter()
        .map(|entry| {
            let (_, spec) = ROOT_SCREENS
                .iter()
                .find(|(candidate, _)| *candidate == entry.root_spec)
                .unwrap_or_else(|| {
                    panic!(
                        "shipped root menu `{}` references unknown ROOT_SCREENS entry `{}`",
                        entry.menu, entry.root_spec
                    )
                });
            let mut blueprint = spec.blueprint();
            if !spec.empty {
                blueprint.inventory = Some([
                    8 + entry.inventory_offset[0],
                    84 + entry.inventory_offset[1],
                ]);
            }
            if let Some((x, y, offhand_offset)) = entry.armor_sidebar {
                blueprint.armor = Some([x, y]);
                blueprint.offhand = Some([x, y + 4 * 18 + offhand_offset]);
            }
            ScreenKind::new(format!("mekanism:{}", entry.menu), blueprint)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_gui::screen::ScreenFrame;

    #[test]
    fn a_root_screens_frame_declares_no_slots_of_its_own() {
        // Where a machine's slots go is the machine content package's declaration (its inventory
        // slots carry their own GUI positions), so this package declares only the frame.
        for (name, spec) in ROOT_SCREENS {
            assert!(
                spec.blueprint().slots.is_empty(),
                "{name} declares slots the content packages must place"
            );
            assert_eq!(spec.blueprint().width, spec.width);
            assert_eq!(spec.blueprint().height, spec.height);
        }
    }

    #[test]
    fn the_labels_are_where_each_screens_constructor_put_them() {
        // `GuiThermoelectricBoiler`: `DEFAULT_IMAGE_WIDTH + 42`, `inventoryLabelX += 21`,
        // `inventoryLabelY += 2`, `titleLabelY -= 1`.
        let boiler = ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH + 42, DEFAULT_IMAGE_HEIGHT)
            .dynamic()
            .title_at([0, -1])
            .inventory_at([21, 2])
            .blueprint();
        assert_eq!(boiler.width, 218);
        assert_eq!(boiler.title_label, [8, 5]);
        // `imageHeight - 94 + 2` = 74.
        assert_eq!(boiler.inventory_label, [29, 74]);
        // `GuiTeleporter`: `titleLabelY -= 2`, `inventoryLabelY += 1`.
        let teleporter = ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH, DEFAULT_IMAGE_HEIGHT + 74)
            .title_at([0, -2])
            .inventory_at([0, 1])
            .blueprint();
        assert_eq!(teleporter.height, 240);
        assert_eq!(teleporter.title_label, [8, 4]);
        // `240 - 94 + 1` = 147.
        assert_eq!(teleporter.inventory_label, [8, 147]);
    }

    #[test]
    fn every_root_screen_is_reachable_by_its_menu_name() {
        let chest = root_screen("mekanism:personal_chest").expect("personal storage");
        assert_eq!(chest.menu, "mekanism:personal_chest");
        assert!(chest.blueprint.dynamic_slots);
        assert!(chest.blueprint.slots.is_empty());
        assert!(root_screen("mekanism:unknown_machine").is_none());
        // A name without the namespace is not a menu type.
        assert!(root_screen("energy_cube").is_none());
        assert_eq!(root_screens().len(), ROOT_SCREENS.len());
    }

    #[test]
    fn the_root_screens_declare_the_tabs_their_constructors_add() {
        // Each root screen's `addGuiElements`, in order.
        assert_eq!(root_tabs("mekanism:energy_cube"), [RootTab::Energy]);
        assert_eq!(
            root_tabs("mekanism:fluid_tank"),
            [RootTab::ContainerEditMode]
        );
        assert_eq!(
            root_tabs("mekanism:dynamic_tank"),
            [RootTab::ContainerEditMode]
        );
        assert_eq!(
            root_tabs("mekanism:quantum_entangloporter"),
            [RootTab::Energy, RootTab::Heat]
        );
        assert_eq!(
            root_tabs("mekanism:induction_casing"),
            [RootTab::MultiblockStats, RootTab::Energy]
        );
        assert_eq!(
            root_tabs("mekanism:boiler_valve"),
            [RootTab::MultiblockMain, RootTab::Heat]
        );
        assert_eq!(
            root_tabs("mekanism:laser_amplifier"),
            [RootTab::Energy, RootTab::Amplifier]
        );
        // A screen whose elements are all the base's declares none, and neither does a name that
        // is not a root screen.
        assert!(root_tabs("mekanism:teleporter").is_empty());
        assert!(root_tabs("energy_cube").is_empty());
        // `GuiEnergyCube`'s security tab clears its armour holder.
        assert_eq!(root_security_y("mekanism:energy_cube"), 6);
        assert_eq!(root_security_y("mekanism:fluid_tank"), 34);
        // The multiblock tabs are E9's: only the five plain kinds are this package's.
        assert_eq!(RootTab::MultiblockMain.kind(), None);
        assert_eq!(RootTab::MultiblockStats.kind(), None);
        assert_eq!(
            RootTab::ContainerEditMode.kind(),
            Some(mekanism_gui::tab::TabKind::ContainerEditMode)
        );
    }

    #[test]
    fn a_root_screen_opens_with_its_frame_its_standard_tabs_and_then_its_own_elements() {
        // `GuiEnergyCube.addGuiElements`: `super.addGuiElements()` adds the upgrade and security
        // tabs (`dynamicSlots`, a 176 by 166 panel), and then the energy tab; the screen's own
        // elements come after all of them.
        let frame = ScreenFrame::new(0, 0, 176, 166, 320, 240, 0);
        let tabs = crate::tile::TileTabs::of(mekanism_tile::TileFacts {
            has_security: true,
            supports_upgrades: true,
            ..mekanism_tile::TileFacts::default()
        });
        let tabs_state = FrameTabs {
            pos: mod_api::BlockPos::default(),
            tabs: &tabs,
            redstone: None,
            security: None,
            config: None,
            energy: Some(std::sync::Arc::new(Vec::new)),
            heat: None,
        };
        let mut built = false;
        let screen = open_root_screen(
            "mekanism:energy_cube",
            frame,
            mod_api::Text::literal("Energy Cube"),
            mod_api::Text::literal("Inventory"),
            &tabs_state,
            |screen| {
                built = true;
                assert_eq!(screen.frame().image_width, 176);
            },
        )
        .expect("the energy cube is a root screen");
        assert!(built, "the package's elements are added");
        assert_eq!(screen.blueprint().width, 176);
        // The upgrade tab and the energy tab: the security tab is the caller's answer
        // (`security: None` here) and the screen declares no elements of its own.
        use mekanism_gui::element::Element;
        assert_eq!(screen.root().state().children().len(), 2);
        // A name that is not a root screen opens nothing at all.
        assert!(
            open_root_screen(
                "mekanism:not_a_block",
                frame,
                mod_api::Text::literal(""),
                mod_api::Text::literal(""),
                &tabs_state,
                |_| {}
            )
            .is_none()
        );
    }

    #[test]
    fn filter_row_selection_respects_first_and_last_scroll_bounds() {
        // `GuiScrollableElement.java:86-88,104-106`:
        // `getElements() = count - page`, `getCurrentSelection() = (int) ((getElements() + 0.5) * scroll)`.
        let persistence = mekanism_gui::scroll::ScrollPersistence::new();
        // When `count <= page`, selection is always 0 regardless of scroll.
        persistence.set_scroll(1.0);
        assert_eq!(filter_row_selection(&persistence, 0, 4), 0);
        assert_eq!(filter_row_selection(&persistence, 4, 4), 0);

        // With 10 rows and a 4-row viewport (`max_offset = 6`):
        persistence.set_scroll(0.0);
        assert_eq!(filter_row_selection(&persistence, 10, 4), 0);
        assert_eq!(visible_filter_rows(10, 0, 4), 4);

        persistence.set_scroll(0.5);
        // `((6 + 0.5) * 0.5) as i32 == 3`
        assert_eq!(filter_row_selection(&persistence, 10, 4), 3);

        persistence.set_scroll(1.0);
        // Bottom of scroll shows the last 4 rows: indices 6, 7, 8, 9 (never past `count - page`).
        let at_bottom = filter_row_selection(&persistence, 10, 4);
        assert_eq!(at_bottom, 6);
        assert_eq!(visible_filter_rows(10, at_bottom, 4), 4);
        assert_eq!(at_bottom + visible_filter_rows(10, at_bottom, 4) - 1, 9);

        // Out-of-range scroll values clamp to `[0, count - page]`.
        persistence.set_scroll(-0.5);
        assert_eq!(filter_row_selection(&persistence, 10, 4), 0);
        persistence.set_scroll(2.0);
        assert_eq!(filter_row_selection(&persistence, 10, 4), 6);

        // First/last row boundary checks for move arrows (`GuiFilterHolder.java:50-58`).
        assert_eq!(filter_move_up(0, 10, false), None);
        assert_eq!(filter_move_up(0, 10, true), None);
        assert!(filter_move_up(1, 10, false).is_some());
        assert_eq!(filter_move_down(9, 10, false), None);
        assert_eq!(filter_move_down(9, 10, true), None);
        assert!(filter_move_down(8, 10, false).is_some());
    }

    #[test]
    fn open_root_screen_heat_tab_steps_unit_and_warning_tab_tracks_warnings() {
        use mekanism_api::TemperatureUnit;
        use mekanism_gui::element::{Element, LEFT_BUTTON};
        use mekanism_inventory::WarningType;
        use std::sync::atomic::{AtomicBool, Ordering};

        struct TempReset(TemperatureUnit);
        impl Drop for TempReset {
            fn drop(&mut self) {
                mekanism_config::MekanismConfig::local()
                    .temp_unit
                    .set(self.0);
            }
        }
        let prev_unit = mekanism_config::MekanismConfig::local().temp_unit.get();
        let _reset = TempReset(prev_unit);
        mekanism_config::MekanismConfig::local()
            .temp_unit
            .set(TemperatureUnit::Kelvin);

        let frame = ScreenFrame::new(0, 0, 176, 240, 320, 260, 0);
        let tabs = crate::tile::TileTabs::of(mekanism_tile::TileFacts::default());
        let tabs_state = FrameTabs {
            pos: mod_api::BlockPos::default(),
            tabs: &tabs,
            redstone: None,
            security: None,
            config: None,
            energy: Some(std::sync::Arc::new(Vec::new)),
            heat: Some(std::sync::Arc::new(|| {
                vec![mod_api::Text::literal("Transfer: 100 J")]
            })),
        };
        let mut screen = open_root_screen(
            "mekanism:quantum_entangloporter",
            frame,
            mod_api::Text::literal("Quantum Entangloporter"),
            mod_api::Text::literal("Inventory"),
            &tabs_state,
            |screen| {
                add_warning_tab(screen, false);
            },
        )
        .expect("quantum entangloporter is a root screen");

        // Heat tab is at (-26, 109, 26, 26); clicking it cycles Kelvin -> Celsius (`GuiHeatTab.java:53-68`).
        let mut host = mod_api::testing::FakeHost::new();
        assert!(screen.mouse_clicked(&mut host, [-12, 120], LEFT_BUTTON, 0, false));
        assert_eq!(
            mekanism_config::MekanismConfig::local().temp_unit.get(),
            TemperatureUnit::Celsius
        );

        // Warning tab sits on the right edge (176, 109, 26, 26) and flips visibility on `tick()`.
        let warned = std::sync::Arc::new(AtomicBool::new(false));
        let warned_src = std::sync::Arc::clone(&warned);
        let _ = screen.track_warning(
            WarningType::NotEnoughEnergy,
            std::sync::Arc::new(move || warned_src.load(Ordering::Relaxed)),
        );
        screen.tick();
        let warning_visible = |s: &crate::screen::MekanismScreen| {
            s.root()
                .state()
                .children()
                .iter()
                .find(|c| c.rect() == mekanism_gui::geometry::Rect::new(176, 109, 26, 26))
                .expect("right-side warning tab")
                .state()
                .visible
        };
        assert!(!warning_visible(&screen));
        warned.store(true, Ordering::Relaxed);
        screen.tick();
        assert!(warning_visible(&screen));
    }
}
