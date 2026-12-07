// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The side tabs: `TabType`, `GuiTabElementType`, the inset-element frame they share with every
//! other tab-like control, and the tab kinds this package ships (`element/tab`, 1,096 Java lines
//! minus `tab/window`, which package D3b takes).
//!
//! A tab is an inset element: a 26-wide strip that sticks out of the container panel's left
//! (`x = -26`) or right (`x = imageWidth`) edge, with an 18-pixel-tall icon inside a one-pixel
//! border, and a coloured stripe on the side that faces the panel
//! (`GuiInsetElement.java:24-96`). [`InsetGeometry`] is that border arithmetic on its own, so
//! gauges and bars (package D2) and buttons (D3) can use it too.
//!
//! The tab kinds here are the ones whose behaviour is this package's:
//!
//! - [`TabKind::ConfigType`]: one of a side configuration window's transmission tabs, which
//!   switches the window's type (`GuiConfigTypeTab.java`);
//! - [`TabKind::RedstoneControl`]: which redstone mode a machine follows, stepping up on a left
//!   click and down on a right one (`GuiRedstoneControlTab.java`);
//! - [`TabKind::Energy`]: the machine's energy use and need (`GuiEnergyTab.java:12-66`);
//! - [`TabKind::Security`]: the security mode, stepping on a left or right click
//!   (`GuiSecurityTab.java`);
//! - and the plain tabs whose whole action is a GUI interaction: sorting, visuals, the QIO
//!   frequency, the container edit mode, the laser amplifier and experience collection.
//!
//! Two of the kinds are not inset elements: [`TabKind::Heat`] and [`TabKind::Warning`] are plain
//! 26 by 26 sprites `GuiTexturedElement`s at y 109 (`GuiHeatTab.java:35-38`,
//! `GuiWarningTab.java:28-31`), so they have no stripe and no button art, they are hovered over
//! their whole box, and [`Tab::heat`] / [`Tab::warnings`] give them their Java behaviour.
//!
//! What a tab *does* is a closure: the machine a tab belongs to is the screen's, so a screen
//! wires `Tab::on_click` to the interaction it means, and package C5's payload token carries it
//! ([`crate::packets::send_gui_interaction`]).

use crate::element::{
    ClickCallback, ClickEvent, DrawCtx, Element, ElementState, InputCtx, LEFT_BUTTON, RIGHT_BUTTON,
    SpriteSource, TooltipSource,
};
use crate::geometry::{Rect, Tooltip};
use crate::lang;
use crate::packets;
use mekanism_api::TemperatureUnit;
use mekanism_api::text::{EnumColor, LangEntry};
use mekanism_inventory::warning::WarningTrackerApi;
use mod_api::{BlockPos, ClientHost, Text};
use std::sync::Arc;

pub mod window;

/// The colours the tabs paint their stripe with (`SpecialColors.GUI_OBJECTS`).
///
/// The defaults match `SpecialColors.java:15-45` in exact atlas registration order (`0..30`).
/// Resource-pack reloads call [`reload_object_colors`], [`reload_object_colors_from_rgba`] or
/// [`reload_from_host`] to update the live palette; every [`Tab`] and [`SideHolder`] reads its
/// current tint from here each frame.
pub mod colors {
    use std::sync::atomic::{AtomicU32, Ordering};

    /// `ColorAtlas.ATLAS_SIZE`: a colormap is sixteen pixels square (`ColorAtlas.java:19`).
    pub const ATLAS_SIZE: usize = 16;
    /// The colormap sprite name for `SpecialColors.GUI_OBJECTS` (`textures/colormap/gui_objects.png`).
    pub const GUI_OBJECTS_SPRITE: &str = "mekanism:colormap/gui_objects";

    /// `SpecialColors.TAB_ENERGY_CONFIG`.
    pub const TAB_ENERGY_CONFIG: u32 = 0xFF59_C15F;
    /// `SpecialColors.TAB_FLUID_CONFIG`.
    pub const TAB_FLUID_CONFIG: u32 = 0xFF36_6BD0;
    /// `SpecialColors.TAB_CHEMICAL_CONFIG`.
    pub const TAB_CHEMICAL_CONFIG: u32 = 0xFFFF_DD4F;
    /// `SpecialColors.TAB_ITEM_CONFIG`.
    pub const TAB_ITEM_CONFIG: u32 = 0xFFCF_CFCF;
    /// `SpecialColors.TAB_HEAT_CONFIG`.
    pub const TAB_HEAT_CONFIG: u32 = 0xFFFF_A160;
    /// `SpecialColors.TAB_REDSTONE_CONTROL`.
    pub const TAB_REDSTONE_CONTROL: u32 = 0xFFC9_071F;
    /// `SpecialColors.TAB_SECURITY`.
    pub const TAB_SECURITY: u32 = 0xFFFF_A160;
    /// `SpecialColors.TAB_CONTAINER_EDIT_MODE`.
    pub const TAB_CONTAINER_EDIT_MODE: u32 = 0xFF36_6BD0;
    /// `SpecialColors.TAB_XP_CONTAINMENT`.
    pub const TAB_XP_CONTAINMENT: u32 = 0xFF80_FF20;
    /// `SpecialColors.TAB_LASER_AMPLIFIER` and every other entry registered with no colour,
    /// which falls back to white.
    pub const TAB_DEFAULT: u32 = 0xFFFF_FFFF;

    /// Every entry in `SpecialColors.GUI_OBJECTS`, in exact Java registration order
    /// (`SpecialColors.java:15-45`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub enum ObjectColor {
        /// `TAB_ENERGY_CONFIG` (index 0).
        TabEnergyConfig = 0,
        /// `TAB_FLUID_CONFIG` (index 1).
        TabFluidConfig = 1,
        /// `TAB_CHEMICAL_CONFIG` (index 2).
        TabChemicalConfig = 2,
        /// `TAB_ITEM_CONFIG` (index 3).
        TabItemConfig = 3,
        /// `TAB_HEAT_CONFIG` (index 4).
        TabHeatConfig = 4,
        /// `TAB_REDSTONE_CONTROL` (index 5).
        TabRedstoneControl = 5,
        /// `TAB_SECURITY` (index 6).
        TabSecurity = 6,
        /// `TAB_CONTAINER_EDIT_MODE` (index 7).
        TabContainerEditMode = 7,
        /// `TAB_UPGRADE` (index 8).
        TabUpgrade = 8,
        /// `TAB_CONFIGURATION` (index 9).
        TabConfiguration = 9,
        /// `TAB_TRANSPORTER` (index 10).
        TabTransporter = 10,
        /// `TAB_VISUALS` (index 11).
        TabVisuals = 11,
        /// `TAB_ROBIT_MENU` (index 12).
        TabRobitMenu = 12,
        /// `TAB_FACTORY_SORT` (index 13).
        TabFactorySort = 13,
        /// `TAB_QIO_FREQUENCY` (index 14).
        TabQioFrequency = 14,
        /// `TAB_RESIZE_CONTROLS` (index 15).
        TabResizeControls = 15,
        /// `TAB_LASER_AMPLIFIER` (index 16).
        TabLaserAmplifier = 16,
        /// `TAB_CHEMICAL_WASHER` (index 17).
        TabChemicalWasher = 17,
        /// `TAB_MULTIBLOCK_MAIN` (index 18).
        TabMultiblockMain = 18,
        /// `TAB_MULTIBLOCK_STATS` (index 19).
        TabMultiblockStats = 19,
        /// `TAB_CRAFTING_WINDOW` (index 20).
        TabCraftingWindow = 20,
        /// `TAB_ARMOR_SLOTS` (index 21).
        TabArmorSlots = 21,
        /// `TAB_TARGET_DIRECTION` (index 22).
        TabTargetDirection = 22,
        /// `TAB_JEI_REJECTS_TARGET` (index 23).
        TabJeiRejectsTarget = 23,
        /// `GRAPH_GRAPHED_VALUE` (index 24).
        GraphGraphedValue = 24,
        /// `GRAPH_HOVERED_VALUE` (index 25).
        GraphHoveredValue = 25,
        /// `GRAPH_INTEGRAL` (index 26).
        GraphIntegral = 26,
        /// `GRAPH_HOVERED_COLUMN` (index 27).
        GraphHoveredColumn = 27,
        /// `TAB_RECIPE_BOOK` (index 28).
        TabRecipeBook = 28,
        /// `TAB_XP_CONTAINMENT` (index 29).
        TabXpContainment = 29,
    }

    impl ObjectColor {
        /// This entry's index in `SpecialColors.GUI_OBJECTS`.
        pub const fn index(self) -> usize {
            self as usize
        }

        /// The baseline ARGB colour before any resource-pack override.
        pub const fn default_argb(self) -> u32 {
            OBJECT_DEFAULTS[self.index()]
        }
    }

    /// Baseline ARGB colours for every `SpecialColors.GUI_OBJECTS` entry (`SpecialColors.java:15-45`).
    pub const OBJECT_DEFAULTS: [u32; 30] = [
        TAB_ENERGY_CONFIG,       // 0: TAB_ENERGY_CONFIG
        TAB_FLUID_CONFIG,        // 1: TAB_FLUID_CONFIG
        TAB_CHEMICAL_CONFIG,     // 2: TAB_CHEMICAL_CONFIG
        TAB_ITEM_CONFIG,         // 3: TAB_ITEM_CONFIG
        TAB_HEAT_CONFIG,         // 4: TAB_HEAT_CONFIG
        TAB_REDSTONE_CONTROL,    // 5: TAB_REDSTONE_CONTROL
        TAB_SECURITY,            // 6: TAB_SECURITY
        TAB_CONTAINER_EDIT_MODE, // 7: TAB_CONTAINER_EDIT_MODE
        TAB_DEFAULT,             // 8: TAB_UPGRADE
        TAB_DEFAULT,             // 9: TAB_CONFIGURATION
        TAB_DEFAULT,             // 10: TAB_TRANSPORTER
        TAB_DEFAULT,             // 11: TAB_VISUALS
        TAB_DEFAULT,             // 12: TAB_ROBIT_MENU
        TAB_DEFAULT,             // 13: TAB_FACTORY_SORT
        TAB_DEFAULT,             // 14: TAB_QIO_FREQUENCY
        TAB_DEFAULT,             // 15: TAB_RESIZE_CONTROLS
        TAB_DEFAULT,             // 16: TAB_LASER_AMPLIFIER
        TAB_DEFAULT,             // 17: TAB_CHEMICAL_WASHER
        TAB_DEFAULT,             // 18: TAB_MULTIBLOCK_MAIN
        TAB_DEFAULT,             // 19: TAB_MULTIBLOCK_STATS
        TAB_DEFAULT,             // 20: TAB_CRAFTING_WINDOW
        TAB_DEFAULT,             // 21: TAB_ARMOR_SLOTS
        TAB_DEFAULT,             // 22: TAB_TARGET_DIRECTION
        TAB_DEFAULT,             // 23: TAB_JEI_REJECTS_TARGET
        0xFF28_FF74,             // 24: GRAPH_GRAPHED_VALUE
        0xFFAD_DCFF,             // 25: GRAPH_HOVERED_VALUE
        0xFF24_AF5A,             // 26: GRAPH_INTEGRAL
        0xFF6D_B8FB,             // 27: GRAPH_HOVERED_COLUMN
        TAB_DEFAULT,             // 28: TAB_RECIPE_BOOK
        TAB_XP_CONTAINMENT,      // 29: TAB_XP_CONTAINMENT
    ];

    static LIVE_OBJECT_COLORS: [AtomicU32; 30] = [
        AtomicU32::new(OBJECT_DEFAULTS[0]),
        AtomicU32::new(OBJECT_DEFAULTS[1]),
        AtomicU32::new(OBJECT_DEFAULTS[2]),
        AtomicU32::new(OBJECT_DEFAULTS[3]),
        AtomicU32::new(OBJECT_DEFAULTS[4]),
        AtomicU32::new(OBJECT_DEFAULTS[5]),
        AtomicU32::new(OBJECT_DEFAULTS[6]),
        AtomicU32::new(OBJECT_DEFAULTS[7]),
        AtomicU32::new(OBJECT_DEFAULTS[8]),
        AtomicU32::new(OBJECT_DEFAULTS[9]),
        AtomicU32::new(OBJECT_DEFAULTS[10]),
        AtomicU32::new(OBJECT_DEFAULTS[11]),
        AtomicU32::new(OBJECT_DEFAULTS[12]),
        AtomicU32::new(OBJECT_DEFAULTS[13]),
        AtomicU32::new(OBJECT_DEFAULTS[14]),
        AtomicU32::new(OBJECT_DEFAULTS[15]),
        AtomicU32::new(OBJECT_DEFAULTS[16]),
        AtomicU32::new(OBJECT_DEFAULTS[17]),
        AtomicU32::new(OBJECT_DEFAULTS[18]),
        AtomicU32::new(OBJECT_DEFAULTS[19]),
        AtomicU32::new(OBJECT_DEFAULTS[20]),
        AtomicU32::new(OBJECT_DEFAULTS[21]),
        AtomicU32::new(OBJECT_DEFAULTS[22]),
        AtomicU32::new(OBJECT_DEFAULTS[23]),
        AtomicU32::new(OBJECT_DEFAULTS[24]),
        AtomicU32::new(OBJECT_DEFAULTS[25]),
        AtomicU32::new(OBJECT_DEFAULTS[26]),
        AtomicU32::new(OBJECT_DEFAULTS[27]),
        AtomicU32::new(OBJECT_DEFAULTS[28]),
        AtomicU32::new(OBJECT_DEFAULTS[29]),
    ];

    /// The current ARGB colour of `entry` (`ColorRegistryObject.argb()`).
    pub fn object_color(entry: ObjectColor) -> u32 {
        LIVE_OBJECT_COLORS[entry.index()].load(Ordering::Relaxed)
    }

    /// Replaces the live `GUI_OBJECTS` palette from decoded row-major ARGB pixels
    /// (`ColorAtlas.parse`, `ColorAtlas.java:39-48`).
    ///
    /// Returns `false` without changing any entry when `argb` has fewer than 30 pixels.
    /// A fully transparent pixel (`alpha == 0`) falls back to the entry's baseline default.
    pub fn reload_object_colors(argb: &[u32]) -> bool {
        if argb.len() < OBJECT_DEFAULTS.len() {
            log::error!(
                "Failed to parse 'gui_objects' color atlas: expected at least {} pixels, got {}",
                OBJECT_DEFAULTS.len(),
                argb.len()
            );
            return false;
        }
        for (index, slot) in LIVE_OBJECT_COLORS.iter().enumerate() {
            let pixel = argb[index];
            let resolved = if (pixel >> 24) == 0 {
                OBJECT_DEFAULTS[index]
            } else {
                pixel
            };
            slot.store(resolved, Ordering::Relaxed);
        }
        true
    }

    /// Replaces the live `GUI_OBJECTS` palette from RGBA8 image bytes (`AtlasSpritePixels`,
    /// sampling `(i % 16, i / 16)` as `ColorAtlas.loadColorAtlas` does, `ColorAtlas.java:63-73`).
    pub fn reload_object_colors_from_rgba(width: u32, height: u32, rgba: &[u8]) -> bool {
        let width = width as usize;
        let height = height as usize;
        let expected_len = width.saturating_mul(height).saturating_mul(4);
        if width < ATLAS_SIZE || height < 2 || rgba.len() < expected_len {
            log::error!(
                "Failed to parse 'gui_objects' RGBA color atlas ({width}x{height}, {} bytes)",
                rgba.len()
            );
            return false;
        }
        let mut argb = [0u32; OBJECT_DEFAULTS.len()];
        for (index, out) in argb.iter_mut().enumerate() {
            let x = index % ATLAS_SIZE;
            let y = index / ATLAS_SIZE;
            let offset = (y * width + x) * 4;
            let [r, g, b, a] = [
                rgba[offset],
                rgba[offset + 1],
                rgba[offset + 2],
                rgba[offset + 3],
            ];
            *out = (u32::from(a) << 24) | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
        }
        reload_object_colors(&argb)
    }

    /// Reloads `GUI_OBJECTS` from the published client reload host's `mekanism:colormap/gui_objects`
    /// sprite pixels (`RenderAssets::atlas_sprite_pixels`).
    pub fn reload_from_host(
        host: &dyn mod_api::ClientReloadHost,
    ) -> Result<bool, mod_api::AtlasSpriteError> {
        let sprites = host.texture_sprites(&[GUI_OBJECTS_SPRITE]);
        let Some(sprite) = sprites.first().copied().flatten() else {
            return Err(mod_api::AtlasSpriteError::NoSuchSprite);
        };
        let pixels = host.render_assets().atlas_sprite_pixels(sprite)?;
        Ok(reload_object_colors_from_rgba(
            pixels.width,
            pixels.height,
            &pixels.rgba,
        ))
    }

    /// Restores every `GUI_OBJECTS` entry to its Java baseline default (`SpecialColors.java:15-45`).
    pub fn reset_object_colors() {
        for (index, slot) in LIVE_OBJECT_COLORS.iter().enumerate() {
            slot.store(OBJECT_DEFAULTS[index], Ordering::Relaxed);
        }
    }
}

/// The border arithmetic of an inset element (`GuiInsetElement.java:24-96`).
///
/// The element is `height` tall and 26 wide; the icon sits `border` pixels in on each side and
/// one pixel towards the panel on the facing edge, so a left tab's icon starts one pixel further
/// right than a right tab's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InsetGeometry {
    /// The element's rectangle, relative to the panel.
    pub rect: Rect,
    /// The icon's width and height.
    pub inner: i32,
}

impl InsetGeometry {
    /// The geometry of a `26`-wide, `height`-tall inset element at `(x, y)` with an `inner`
    /// pixel icon.
    pub fn new(x: i32, y: i32, height: i32, inner: i32, _left: bool) -> Self {
        Self {
            rect: Rect::new(x, y, 26, height),
            inner,
        }
    }

    /// The border between the element's edge and its icon, `(width - inner) / 2`
    /// (`GuiInsetElement.java:31`).
    pub const fn border(&self) -> i32 {
        (self.rect.width - self.inner) / 2
    }

    /// The icon's rectangle (`getButtonX`/`getButtonY`/width/height) for a tab on `left` or on
    /// the panel's right edge.
    pub fn icon_rect(&self, left: bool) -> Rect {
        let border = self.border();
        Rect::new(
            self.rect.x + border + if left { 1 } else { -1 },
            self.rect.y + border,
            self.inner,
            self.inner,
        )
    }

    /// Whether `(x, y)` in panel coordinates is on the icon (`GuiInsetElement.isMouseOver`).
    pub fn icon_contains(&self, left: bool, x: i32, y: i32) -> bool {
        self.icon_rect(left).contains(x, y)
    }
}

/// What a tab is, which decides its icon, its stripe colour, its tooltip and its default place
/// (`TabType` and the twelve `Gui*Tab` classes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabKind {
    /// A side configuration window's transmission tab (`GuiConfigTypeTab`).
    ConfigType(mekanism_components::TransmissionType),
    /// A machine's redstone control (`GuiRedstoneControlTab`).
    RedstoneControl,
    /// A machine's energy use and need (`GuiEnergyTab`).
    Energy,
    /// A block's, item's or entity's security mode (`GuiSecurityTab`).
    Security,
    /// A factory's auto-sort (`GuiSortingTab`).
    Sorting,
    /// Whether a multiblock draws its visualisation (`GuiVisualsTab`).
    Visuals,
    /// A QIO frequency selection (`GuiQIOFrequencyTab`).
    QioFrequency,
    /// A fluid container's edit mode (`GuiContainerEditModeTab`).
    ContainerEditMode,
    /// A laser amplifier's redstone output mode (`GuiAmplifierTab`).
    Amplifier,
    /// Collecting a machine's or entity's contained experience (`GuiXpContainmentTab`).
    XpContainment,
    /// A machine's or generator's heat, with the client's temperature unit
    /// (`GuiHeatTab`).
    Heat,
    /// The warnings a machine's slots report, shown while there is one (`GuiWarningTab`).
    Warning,
}

impl TabKind {
    /// The tab's default icon sprite (`TabType.getResource` / the class's constant).
    ///
    /// A heat tab's icon follows the client's temperature unit, so it is
    /// [`heat_tab_sprite`] rather than a constant; [`Tab::current_sprite`] reads it each frame.
    pub const fn sprite(self) -> &'static str {
        match self {
            Self::ConfigType(mekanism_components::TransmissionType::Energy) => {
                "mekanism:transmission/energy"
            }
            Self::ConfigType(mekanism_components::TransmissionType::Fluid) => {
                "mekanism:transmission/fluids"
            }
            Self::ConfigType(mekanism_components::TransmissionType::Chemical) => {
                "mekanism:transmission/chemicals"
            }
            Self::ConfigType(mekanism_components::TransmissionType::Item) => {
                "mekanism:transmission/items"
            }
            Self::ConfigType(mekanism_components::TransmissionType::Heat) => {
                "mekanism:transmission/heat"
            }
            Self::RedstoneControl => "mekanism:redstone_control/disabled",
            Self::Energy => "mekanism:tab/energy_info",
            Self::Security => "mekanism:security/public",
            Self::Sorting => "mekanism:button/sorting",
            Self::Visuals => "mekanism:button/visuals",
            Self::QioFrequency => "mekanism:button/frequency",
            Self::ContainerEditMode => "mekanism:container_edit_mode/both",
            Self::Amplifier => "mekanism:amplifier/off",
            Self::XpContainment => "mekanism:tab/xp_containment",
            Self::Heat => "mekanism:tab/heat_info_k",
            Self::Warning => "mekanism:tab/warning_info_left",
        }
    }

    /// The `SpecialColors.GUI_OBJECTS` atlas entry this tab kind reads (`getTabColor`),
    /// or `None` for non-inset tabs (`Heat`, `Warning`) and `Energy`.
    pub const fn object_color(self) -> Option<colors::ObjectColor> {
        use colors::ObjectColor;
        match self {
            Self::ConfigType(mekanism_components::TransmissionType::Energy) => {
                Some(ObjectColor::TabEnergyConfig)
            }
            Self::ConfigType(mekanism_components::TransmissionType::Fluid) => {
                Some(ObjectColor::TabFluidConfig)
            }
            Self::ConfigType(mekanism_components::TransmissionType::Chemical) => {
                Some(ObjectColor::TabChemicalConfig)
            }
            Self::ConfigType(mekanism_components::TransmissionType::Item) => {
                Some(ObjectColor::TabItemConfig)
            }
            Self::ConfigType(mekanism_components::TransmissionType::Heat) => {
                Some(ObjectColor::TabHeatConfig)
            }
            Self::RedstoneControl => Some(ObjectColor::TabRedstoneControl),
            Self::Security => Some(ObjectColor::TabSecurity),
            Self::Sorting => Some(ObjectColor::TabFactorySort),
            Self::Visuals => Some(ObjectColor::TabVisuals),
            Self::QioFrequency => Some(ObjectColor::TabQioFrequency),
            Self::ContainerEditMode => Some(ObjectColor::TabContainerEditMode),
            Self::Amplifier => Some(ObjectColor::TabLaserAmplifier),
            Self::XpContainment => Some(ObjectColor::TabXpContainment),
            Self::Energy | Self::Heat | Self::Warning => None,
        }
    }

    /// The baseline stripe colour (`SpecialColors` default).
    pub const fn color(self) -> u32 {
        match self.object_color() {
            Some(entry) => entry.default_argb(),
            None => colors::TAB_DEFAULT,
        }
    }

    /// The live stripe colour, reflecting any resource-pack override reloaded into
    /// [`colors`] (`ColorRegistryObject.argb()`).
    pub fn current_color(self) -> u32 {
        match self.object_color() {
            Some(entry) => colors::object_color(entry),
            None => colors::TAB_DEFAULT,
        }
    }

    /// The tooltip's language key, when the tab's text does not depend on the machine's state.
    pub fn description_key(self) -> Option<&'static str> {
        match self {
            Self::ConfigType(transmission) => Some(crate::window::transmission_key(transmission)),
            Self::RedstoneControl => Some(lang::REDSTONE_CONTROL_DISABLED),
            Self::Sorting => Some(lang::AUTO_SORT),
            Self::QioFrequency => Some(lang::SET_FREQUENCY),
            Self::XpContainment => Some(lang::XP_CONTAINMENT_TAB),
            Self::Security => Some(lang::SECURITY),
            Self::Energy
            | Self::Visuals
            | Self::ContainerEditMode
            | Self::Amplifier
            | Self::Heat
            | Self::Warning => None,
        }
    }

    /// The tab's default y (`TabType.getYPos`, 6) and its default size: the transmission tabs and
    /// the security tab are 26 by 18, the energy tab 26 by 26 at y 137 (`GuiEnergyTab.java:36`),
    /// and the heat and warning tabs 26 by 26 at y 109 (`GuiHeatTab.java:36`,
    /// `GuiWarningTab.java:29`).
    pub const fn default_size(self) -> (i32, i32, i32) {
        match self {
            Self::Energy => (137, 26, 26),
            Self::Heat | Self::Warning => (109, 26, 26),
            Self::Security => (34, 26, 18),
            Self::RedstoneControl => (137, 26, 18),
            Self::ContainerEditMode => (138, 26, 18),
            Self::Amplifier => (109, 26, 18),
            Self::Sorting => (62, 35, 18),
            _ => (6, 26, 18),
        }
    }

    /// Whether the tab is a `GuiInsetElement` with the holder strip, the button art and the icon
    /// inside a border, as the twelve `Gui*Tab` classes are, rather than a plain
    /// `GuiTexturedElement` drawn whole over its box.
    ///
    /// `GuiHeatTab` and `GuiWarningTab` extend `GuiTexturedElement` themselves, so they have no
    /// stripe and no button art: the sprite *is* the 26 by 26 element
    /// (`GuiHeatTab.java:26`, `GuiWarningTab.java:18`).
    pub const fn is_inset(self) -> bool {
        !matches!(self, Self::Heat | Self::Warning)
    }
}

/// `GuiHeatTab.getResource`: the heat tab's icon for the client's temperature unit
/// (`GuiHeatTab.java:51-54`), `tab/heat_info_<unit>`.
pub const fn heat_tab_sprite(unit: TemperatureUnit) -> &'static str {
    match unit {
        TemperatureUnit::Kelvin => "mekanism:tab/heat_info_k",
        TemperatureUnit::Celsius => "mekanism:tab/heat_info_c",
        TemperatureUnit::Rankine => "mekanism:tab/heat_info_r",
        TemperatureUnit::Fahrenheit => "mekanism:tab/heat_info_f",
        TemperatureUnit::Ambient => "mekanism:tab/heat_info_stp",
    }
}

/// The temperature unit a step in `step`'s direction lands on: `IIncrementalEnum.getNext` for
/// `true` and `getPrevious` for `false`, wrapping through the five units
/// (`GuiHeatTab.updateTemperatureUnit`, `GuiHeatTab.java:71-78`).
pub const fn stepped_temperature_unit(unit: TemperatureUnit, forward: bool) -> TemperatureUnit {
    let count = TemperatureUnit::ALL.len();
    let ordinal = unit as usize;
    let next = if forward {
        (ordinal + 1) % count
    } else {
        (ordinal + count - 1) % count
    };
    TemperatureUnit::ALL[next]
}

/// Steps the client's temperature unit and saves `local.toml`, as a heat tab's press does
/// (`GuiHeatTab.updateTemperatureUnit`, `GuiHeatTab.java:71-78`).
pub fn step_temperature_unit(forward: bool) {
    let config = mekanism_config::MekanismConfig::local();
    let current = config.temp_unit.get();
    let updated = stepped_temperature_unit(current, forward);
    if current == updated {
        return;
    }
    config.temp_unit.set(updated);
    if let Err(error) = mekanism_config::MekanismConfigFile::save(config) {
        log::warn!("could not save local.toml after changing the temperature unit: {error}");
    }
}

/// A side tab.
pub struct Tab {
    state: ElementState,
    kind: TabKind,
    left: bool,
    sprite: &'static str,
    /// Optional `SpecialColors.GUI_OBJECTS` entry overriding `kind.object_color()`
    /// (for window-creator and multiblock tabs that share an inset frame with distinct colours).
    color_slot: Option<colors::ObjectColor>,
    /// A state-dependent overlay sprite, such as the redstone control's mode icon.
    overlay: Option<SpriteSource>,
    /// A state-dependent tooltip, which replaces the fixed description key.
    tooltip: Option<TooltipSource>,
    /// The press action; the screen closes over the machine it belongs to.
    action: Option<ClickCallback>,
    /// Whether the tab is shown this frame, re-read every tick (`GuiWarningTab.updateVisibility`).
    visible_when: Option<Box<dyn Fn() -> bool + Send>>,
}

impl Tab {
    /// A left tab of `kind` at its default place inside the panel (`x = -26`, `y` from the kind).
    pub fn left(kind: TabKind) -> Self {
        let (y, width, height) = kind.default_size();
        Self::at(kind, -26, y, width, height, true)
    }

    /// A right tab of `kind` at its default place on the panel's right edge.
    pub fn right(kind: TabKind, image_width: i32) -> Self {
        let (y, width, height) = kind.default_size();
        Self::at(kind, image_width, y, width, height, false)
    }

    /// A tab of `kind` at an explicit place, `left` telling which edge it sticks out of.
    pub fn at(kind: TabKind, x: i32, y: i32, width: i32, height: i32, left: bool) -> Self {
        let mut state = ElementState::new(Rect::new(x, y, width, height));
        state.click_sound = Some(crate::element::UI_BUTTON_CLICK);
        state.active = true;
        Self {
            state,
            kind,
            left,
            sprite: kind.sprite(),
            color_slot: None,
            overlay: None,
            tooltip: None,
            action: None,
            visible_when: None,
        }
    }

    /// Reads this tab's holder tint from `entry` in `SpecialColors.GUI_OBJECTS` (`getTabColor`).
    pub const fn with_color(mut self, entry: colors::ObjectColor) -> Self {
        self.color_slot = Some(entry);
        self
    }

    /// The live ARGB colour this tab's holder strip is tinted with (`getTabColor`).
    pub fn current_color(&self) -> u32 {
        match self.color_slot {
            Some(entry) => colors::object_color(entry),
            None => self.kind.current_color(),
        }
    }

    /// The tab's kind.
    pub const fn kind(&self) -> TabKind {
        self.kind
    }

    /// Whether the tab sticks out of the panel's left edge.
    pub const fn is_left(&self) -> bool {
        self.left
    }

    /// Replaces the icon sprite while `sprite` says so (`getOverlay`).
    pub fn overlay(mut self, sprite: impl Fn() -> &'static str + Send + 'static) -> Self {
        self.overlay = Some(Box::new(sprite));
        self
    }

    /// Replaces the tooltip with one computed each frame (`updateTooltip`).
    pub fn tooltip(mut self, tooltip: impl Fn() -> Tooltip + Send + 'static) -> Self {
        self.tooltip = Some(Box::new(tooltip));
        self
    }

    /// The press action (`onClick`); returning `true` consumes the press.
    pub fn on_click(
        mut self,
        action: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
    ) -> Self {
        self.action = Some(Box::new(action));
        self
    }

    /// Shows the tab only while `visible` says so, re-read every tick (`GuiWarningTab`'s
    /// `updateVisibility`, `GuiWarningTab.java:34-43`).
    pub fn visible_when(mut self, visible: impl Fn() -> bool + Send + 'static) -> Self {
        self.state.visible = visible();
        self.visible_when = Some(Box::new(visible));
        self
    }

    /// A heat tab (`GuiHeatTab`): its tooltip is `info`'s lines plus the name of the client's
    /// temperature unit, and a press steps that unit — forward on a left click, back on a right
    /// one — and saves the local config (`GuiHeatTab.java:35-78`).
    pub fn heat(info: impl Fn() -> Vec<Text> + Send + 'static) -> Self {
        Self::left(TabKind::Heat)
            .tooltip(move || {
                let mut lines: Vec<Text> = info();
                let unit = mekanism_config::MekanismConfig::local().temp_unit.get();
                lines.push(
                    mekanism_api::lang::MekanismLang::Unit
                        .translate_args(&[unit.full_translated_name().into()]),
                );
                Tooltip::new(lines)
            })
            .on_click(|_host, click| {
                if click.button == LEFT_BUTTON {
                    step_temperature_unit(true);
                    true
                } else if click.button == RIGHT_BUTTON {
                    step_temperature_unit(false);
                    true
                } else {
                    false
                }
            })
    }

    /// A warning tab (`GuiWarningTab`): shown exactly while `tracker` reports a warning, with
    /// `MekanismLang.ISSUES` in yellow above the tracker's own lines
    /// (`GuiWarningTab.java:28-56`).
    ///
    /// `left` picks the sprite and the edge: a tab that appears beside a heat tab moves to the
    /// panel's right edge (`addWarningTab`'s `new GuiWarningTab(this, tracker, false)`).
    pub fn warnings(
        tracker: Arc<dyn WarningTrackerApi + Send + Sync>,
        left: bool,
        image_width: i32,
    ) -> Self {
        let shown = Arc::clone(&tracker);
        let mut tab = if left {
            Self::left(TabKind::Warning)
        } else {
            Self::right(TabKind::Warning, image_width)
        };
        tab.sprite = if left {
            "mekanism:tab/warning_info_left"
        } else {
            "mekanism:tab/warning_info_right"
        };
        tab.visible_when(move || shown.has_warning())
            .tooltip(move || {
                let mut lines = vec![
                    mekanism_api::lang::MekanismLang::Issues.translate_colored(EnumColor::Yellow),
                ];
                lines.extend(tracker.warnings());
                Tooltip::new(lines)
            })
    }

    /// Makes the tab send `interaction` to the block at `pos` on a left click and
    /// `right_interaction` on a right one, which is what the machine tabs do
    /// (`GuiRedstoneControlTab.java:48-52`, `GuiAmplifierTab.java:45-48`).
    pub fn sends(
        self,
        pos: BlockPos,
        interaction: mekanism_network::to_server::gui::GuiInteraction,
        right_interaction: Option<mekanism_network::to_server::gui::GuiInteraction>,
    ) -> Self {
        self.on_click(move |host, click| {
            let chosen = if click.button == RIGHT_BUTTON {
                right_interaction.or(Some(interaction))
            } else if click.button == LEFT_BUTTON {
                Some(interaction)
            } else {
                None
            };
            match chosen {
                Some(chosen) => packets::send_gui_interaction(host, pos, chosen, 0),
                None => false,
            }
        })
    }

    /// The icon sprite for this frame: the overlay when it has one, else the kind's icon.
    ///
    /// A heat tab's icon follows the client's temperature unit, which a press changes, so it is
    /// read here rather than fixed at construction (`GuiHeatTab.getResource`).
    fn current_sprite(&self) -> &'static str {
        let base = if self.kind == TabKind::Heat {
            heat_tab_sprite(mekanism_config::MekanismConfig::local().temp_unit.get())
        } else {
            self.sprite
        };
        match self.overlay.as_ref() {
            Some(overlay) => {
                let sprite = overlay();
                if sprite.is_empty() { base } else { sprite }
            }
            None => base,
        }
    }

    /// The rectangle a press has to be inside: the icon for an inset element
    /// (`GuiInsetElement.getButtonX`), the whole 26 by 26 sprite for a textured one
    /// (`GuiHeatTab`/`GuiWarningTab`, which are `GuiTexturedElement`s).
    fn press_rect(&self) -> Rect {
        if self.kind.is_inset() {
            self.inset().icon_rect(self.left)
        } else {
            self.state.rect
        }
    }

    /// The inset geometry of a tab.
    fn inset(&self) -> InsetGeometry {
        InsetGeometry::new(
            self.state.rect.x,
            self.state.rect.y,
            self.state.rect.height,
            self.state.rect.width.min(self.state.rect.height),
            self.left,
        )
    }
}

impl Element for Tab {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "tab"
    }

    /// The icon's rectangle, not the whole strip (`GuiInsetElement.getButtonX`).
    fn button_x(&self) -> i32 {
        self.press_rect().x
    }

    fn button_y(&self) -> i32 {
        self.press_rect().y
    }

    fn button_width(&self) -> i32 {
        self.press_rect().width
    }

    fn button_height(&self) -> i32 {
        self.press_rect().height
    }

    /// An inset element is hovered exactly on its icon, not anywhere in its strip
    /// (`GuiInsetElement.isMouseOver`, `GuiInsetElement.java:42-48`); a textured one over its whole
    /// box.
    fn hit_test_panel(&self, local: [i32; 2]) -> bool {
        self.state.active && self.state.visible && self.press_rect().contains(local[0], local[1])
    }

    /// Re-reads a warning tab's visibility, beside the framework's child tick
    /// (`GuiWarningTab.tick`, `GuiWarningTab.java:38-44`).
    fn tick(&mut self) {
        if let Some(visible) = &self.visible_when {
            self.state.visible = visible();
        }
        let count = self.state.children().len();
        for index in 0..count {
            self.state_mut().children_mut()[index].tick();
        }
    }

    /// The tab's art, in `GuiInsetElement.drawBackground`'s order: the tinted holder strip
    /// (`GuiSideHolder.draw`, tinted by `getTabColor`), the button art over the icon's square,
    /// then the icon itself (`GuiInsetElement.java:86-95`).
    ///
    /// A textured tab (`GuiHeatTab`, `GuiWarningTab`) is one sprite over its whole box
    /// (`GuiTexturedElement.drawBackground`).
    fn draw_background(&mut self, ctx: &mut DrawCtx<'_>) {
        if !self.kind.is_inset() {
            let rect = self.state.rect.to_f32();
            ctx.draw.sprite_whole(self.current_sprite(), rect, None);
            return;
        }
        let rect = self.state.rect;
        let holder = if self.left {
            "mekanism:holder_left"
        } else {
            "mekanism:holder_right"
        };
        ctx.draw.sprite_whole(
            holder,
            [
                rect.x as f32,
                rect.y as f32,
                rect.width as f32,
                rect.height as f32,
            ],
            Some(self.current_color()),
        );
        let icon = self.inset().icon_rect(self.left);
        let hovered = ctx.windows_allow() && self.hit_test_panel(ctx.mouse);
        if let Some(sprite) = crate::element::ButtonBackground::Default
            .variant(self.state.active, hovered || self.is_focused())
        {
            ctx.draw.sprite_whole(
                &sprite,
                [
                    icon.x as f32,
                    icon.y as f32,
                    icon.width as f32,
                    icon.height as f32,
                ],
                None,
            );
        }
        ctx.draw.sprite_whole(
            self.current_sprite(),
            [
                icon.x as f32,
                icon.y as f32,
                icon.width as f32,
                icon.height as f32,
            ],
            None,
        );
    }

    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        let _ = ctx;
    }

    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        if let Some(tooltip) = self.tooltip.as_ref() {
            self.state.tooltip = Some(tooltip());
        } else if let Some(key) = self.kind.description_key() {
            self.state.tooltip = Some(Tooltip::line(Text::translate(key, Vec::new())));
        }
    }

    /// A tab takes the left button, and the right one when it has a right-click action
    /// (`isValidClickButton`).
    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        if self.action.is_some() {
            click.is_left_or_right()
        } else {
            click.is_left()
        }
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        if let Some(action) = self.action.as_mut() {
            // The tab owns this click even when the action changes nothing.
            action(ctx.host, click);
        }
    }
}

/// A tinted side-holder panel sticking out of the container's left or right edge
/// (`GuiSideHolder`, `GuiSideHolder.java:11-68`).
///
/// Unlike a clickable [`Tab`], a side holder is inactive (`active = false`) and holds slots or
/// widgets (such as the Chemical Washer's left fluid-input holder or armor slots). When
/// `slot_holder` is `true`, it draws during `render_widget` so it paints behind container slots;
/// otherwise it draws during `draw_background` (`GuiSideHolder.java:45-59`). Its tint is read live
/// from [`colors::object_color`] so resource-pack `SpecialColors` reloads recolour it immediately.
pub struct SideHolder {
    state: ElementState,
    left: bool,
    slot_holder: bool,
    color: colors::ObjectColor,
}

impl SideHolder {
    /// Creates a `26`-wide side holder at `(x, y)` with `height`, tinted by `color`
    /// (`GuiSideHolder.create`, `GuiSideHolder.java:17-40`).
    pub fn new(
        x: i32,
        y: i32,
        height: i32,
        left: bool,
        slot_holder: bool,
        color: colors::ObjectColor,
    ) -> Self {
        let mut state = ElementState::new(Rect::new(x, y, 26, height));
        state.active = false;
        Self {
            state,
            left,
            slot_holder,
            color,
        }
    }

    /// `GuiSideHolder.armorHolder` (`GuiSideHolder.java:13-15`): `(-26, 62, 26, 98)`, left,
    /// slot holder, tinted with `SpecialColors.TAB_ARMOR_SLOTS`.
    pub fn armor_holder() -> Self {
        Self::new(-26, 62, 98, true, true, colors::ObjectColor::TabArmorSlots)
    }

    /// Whether this holder sits on the panel's left edge.
    pub const fn is_left(&self) -> bool {
        self.left
    }

    /// Whether this holder draws behind slots in `render_widget` rather than `draw_background`.
    pub const fn is_slot_holder(&self) -> bool {
        self.slot_holder
    }

    /// The `SpecialColors.GUI_OBJECTS` entry this holder reads.
    pub const fn color_slot(&self) -> colors::ObjectColor {
        self.color
    }

    /// The holder's current ARGB tint (`getTabColor`, `GuiSideHolder.java:20-22`).
    pub fn current_color(&self) -> u32 {
        colors::object_color(self.color)
    }

    /// The sprite drawn for this side (`GuiSideHolder.getResource`, `GuiSideHolder.java:61-63`).
    pub const fn sprite(&self) -> &'static str {
        if self.left {
            "mekanism:holder_left"
        } else {
            "mekanism:holder_right"
        }
    }

    fn draw_holder(&self, ctx: &mut DrawCtx<'_>) {
        ctx.draw.sprite_whole(
            self.sprite(),
            self.state.rect.to_f32(),
            Some(self.current_color()),
        );
    }
}

impl Element for SideHolder {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "side_holder"
    }

    fn draw_background(&mut self, ctx: &mut DrawCtx<'_>) {
        if !self.slot_holder {
            self.draw_holder(ctx);
        }
    }

    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        if self.slot_holder {
            self.draw_holder(ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::ScreenFrame;
    use mod_api::{DrawContext, TextFormError};
    use std::sync::Mutex;

    static COLOR_TEST_LOCK: Mutex<()> = Mutex::new(());

    struct ColorResetGuard(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

    impl ColorResetGuard {
        fn acquire() -> Self {
            let guard = COLOR_TEST_LOCK
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            colors::reset_object_colors();
            Self(guard)
        }
    }

    impl Drop for ColorResetGuard {
        fn drop(&mut self) {
            colors::reset_object_colors();
        }
    }

    #[derive(Default)]
    struct SpriteRecorder {
        sprites: Vec<(String, [f32; 4], Option<u32>)>,
    }

    impl DrawContext for SpriteRecorder {
        fn fill(&mut self, _rect: [f32; 4], _argb: u32) {}

        fn sprite_whole(&mut self, name: &str, dst: [f32; 4], tint: Option<u32>) -> bool {
            self.sprites.push((name.to_owned(), dst, tint));
            true
        }

        fn text_with_font(
            &mut self,
            _font: &mod_api::Identifier,
            _text: &Text,
            _at: [f32; 2],
            _argb: u32,
            _shadow: bool,
        ) -> Result<f32, TextFormError> {
            Ok(0.0)
        }

        fn text_width_styled(&self, _text: &Text) -> f32 {
            0.0
        }

        fn gui_tooltip(&mut self, _lines: &[Text], _at: [f32; 2]) -> Result<(), TextFormError> {
            Ok(())
        }
    }

    struct AtlasAssets {
        sprite: mod_api::SpriteRef,
        pixels: mod_api::AtlasSpritePixels,
    }

    impl mod_api::RenderAssets for AtlasAssets {
        fn model(&self, _: &mod_api::Identifier) -> Result<mod_api::ModelRef, mod_api::ModelError> {
            Err(mod_api::ModelError::UnknownModel)
        }
        fn render_pipeline(
            &self,
            _: &mod_api::Identifier,
        ) -> Result<mod_api::RenderPipelineRef, mod_api::RenderPipelineError> {
            Err(mod_api::RenderPipelineError::Unknown)
        }
        fn render_type(
            &self,
            _: &mod_api::Identifier,
        ) -> Result<mod_api::RenderTypeRef, mod_api::RenderTypeError> {
            Err(mod_api::RenderTypeError::Unknown)
        }
        fn entity_solid(
            &self,
            _: &mod_api::Identifier,
        ) -> Result<mod_api::RenderTypeRef, mod_api::RenderTypeError> {
            Err(mod_api::RenderTypeError::Unknown)
        }
        fn entity_cutout(
            &self,
            _: &mod_api::Identifier,
        ) -> Result<mod_api::RenderTypeRef, mod_api::RenderTypeError> {
            Err(mod_api::RenderTypeError::Unknown)
        }
        fn entity_translucent(
            &self,
            _: &mod_api::Identifier,
        ) -> Result<mod_api::RenderTypeRef, mod_api::RenderTypeError> {
            Err(mod_api::RenderTypeError::Unknown)
        }
        fn compute_pipeline(
            &self,
            _: &mod_api::Identifier,
        ) -> Result<mod_api::ComputePipelineRef, mod_api::ComputePipelineError> {
            Err(mod_api::ComputePipelineError::Unknown)
        }
        fn pipeline_modifier(
            &self,
            _: &mod_api::Identifier,
        ) -> Result<mod_api::PipelineModifierRef, mod_api::RenderPipelineError> {
            Err(mod_api::RenderPipelineError::Unknown)
        }
        fn animation(&self, _: &mod_api::Identifier) -> Option<mod_api::AnimationHolder> {
            None
        }
        fn block_state_model(
            &self,
            _: mod_api::BlockState,
        ) -> Result<mod_api::ModelRef, mod_api::ModelError> {
            Err(mod_api::ModelError::UnknownModel)
        }
        fn block_state_models(
            &self,
            _: mod_api::BlockState,
        ) -> Result<mod_api::BakedModelKeys<'_>, mod_api::ModelError> {
            Err(mod_api::ModelError::UnknownModel)
        }
        fn baked_model(
            &self,
            _: mod_api::BakedModelKey,
        ) -> Result<mod_api::BakedModelView<'_>, mod_api::ModelError> {
            Err(mod_api::ModelError::UnknownModel)
        }
        fn atlas_sprite_pixels(
            &self,
            sprite: mod_api::SpriteRef,
        ) -> Result<mod_api::AtlasSpritePixels, mod_api::AtlasSpriteError> {
            if sprite == self.sprite {
                Ok(self.pixels.clone())
            } else {
                Err(mod_api::AtlasSpriteError::NoSuchSprite)
            }
        }
        fn shader_pack_block_id(&self, _: mod_api::BlockState) -> Option<i32> {
            None
        }
        fn pipeline_pack_bound(&self, _: mod_api::RenderPipelineRef) -> bool {
            false
        }
    }

    struct FakeReloadHost {
        assets: Option<AtlasAssets>,
    }

    impl mod_api::Host for FakeReloadHost {}
    mod_api::impl_host_areas!(FakeReloadHost);
    impl mod_api::ReloadContext for FakeReloadHost {}
    impl mod_api::prelude::ItemParticlesClientHost for FakeReloadHost {}
    impl mod_api::InstanceGroupContext for FakeReloadHost {}
    impl mod_api::ClientReloadHost for FakeReloadHost {
        fn render_assets(&self) -> &dyn mod_api::RenderAssets {
            match self.assets.as_ref() {
                Some(assets) => assets,
                None => panic!("render_assets only called when sprite exists"),
            }
        }

        fn texture_sprites(&self, textures: &[&str]) -> Vec<Option<mod_api::SpriteRef>> {
            textures
                .iter()
                .map(|name| {
                    self.assets
                        .as_ref()
                        .filter(|_| *name == colors::GUI_OBJECTS_SPRITE)
                        .map(|assets| assets.sprite)
                })
                .collect()
        }
    }

    #[test]
    fn an_inset_icon_is_centred_with_the_panel_facing_pixel() {
        // `GuiTabElementType`: 26 by 18 at (-26, y), 18-pixel icon, left side.
        let geometry = InsetGeometry::new(-26, 6, 18, 18, true);
        assert_eq!(geometry.border(), 4);
        assert_eq!(geometry.icon_rect(true), Rect::new(-21, 10, 18, 18));
        // A right-side tab mirrors the one pixel offset: 176 + 4 - 1.
        let right = InsetGeometry::new(176, 6, 18, 18, false);
        assert_eq!(right.icon_rect(false), Rect::new(179, 10, 18, 18));
        // Only the icon is hovered, not the whole 26-wide strip.
        assert!(!geometry.icon_contains(true, -26, 10));
        assert!(geometry.icon_contains(true, -21, 10));
    }

    #[test]
    fn the_tab_kinds_keep_mekanisms_colours_and_icons() {
        assert_eq!(
            TabKind::ConfigType(mekanism_components::TransmissionType::Energy).color(),
            0xFF59C15F
        );
        assert_eq!(
            TabKind::ConfigType(mekanism_components::TransmissionType::Fluid).sprite(),
            "mekanism:transmission/fluids"
        );
        assert_eq!(TabKind::RedstoneControl.color(), 0xFFC9071F);
        // The energy tab is 26 by 26 at y 137; the others are 26 by 18.
        assert_eq!(TabKind::Energy.default_size(), (137, 26, 26));
        assert_eq!(TabKind::Security.default_size(), (34, 26, 18));
        assert_eq!(TabKind::Sorting.default_size(), (62, 35, 18));
    }

    #[test]
    fn the_heat_and_warning_tabs_are_textured_elements_at_their_java_places() {
        // `GuiHeatTab.java:36` and `GuiWarningTab.java:29`: 26 by 26 at (-26, 109), or at the
        // panel's right edge for a warning tab that has to clear the heat tab.
        assert_eq!(TabKind::Heat.default_size(), (109, 26, 26));
        assert_eq!(TabKind::Warning.default_size(), (109, 26, 26));
        assert_eq!(
            Tab::heat(Vec::new).state().rect,
            Rect::new(-26, 109, 26, 26)
        );
        let right = Tab::warnings(warned(false), false, 176);
        assert_eq!(right.state().rect, Rect::new(176, 109, 26, 26));
        // Neither is an inset element: the whole box is the sprite and the hit test.
        assert!(!TabKind::Heat.is_inset());
        assert!(!TabKind::Warning.is_inset());
        assert!(TabKind::Energy.is_inset());
        assert_eq!(
            Tab::heat(Vec::new).current_sprite(),
            "mekanism:tab/heat_info_k"
        );
        assert_eq!(right.current_sprite(), "mekanism:tab/warning_info_right");
        // `GuiInsetElement.isMouseOver` vs `GuiTexturedElement.isMouseOver`: the heat tab is
        // hovered in the corner of its box, where an inset tab's icon is not.
        let heat = Tab::heat(Vec::new);
        assert!(heat.hit_test_panel([-26, 109]));
        assert!(!Tab::left(TabKind::Security).hit_test_panel([-26, 34]));
    }

    #[test]
    fn a_warning_tab_is_shown_only_while_its_tracker_has_one() {
        // `GuiWarningTab.updateVisibility`: `visible = warningTracker.hasWarning()`, in the
        // constructor and every tick.
        let quiet = Tab::warnings(warned(false), true, 176);
        assert!(!quiet.state().visible);
        let loud = Tab::warnings(warned(true), true, 176);
        assert!(loud.state().visible);
        // A warning that appears or clears between ticks moves the tab with the tick.
        let flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let tracker: Arc<dyn WarningTrackerApi + Send + Sync> = Arc::new(Warned(Arc::clone(&flag)));
        let mut tab = Tab::warnings(Arc::clone(&tracker), true, 176);
        assert!(!tab.state().visible);
        flag.store(true, std::sync::atomic::Ordering::Relaxed);
        tab.tick();
        assert!(tab.state().visible);
        flag.store(false, std::sync::atomic::Ordering::Relaxed);
        tab.tick();
        assert!(!tab.state().visible);
    }

    #[test]
    fn a_heat_tab_steps_the_temperature_unit_in_incremental_enum_order() {
        // `GuiHeatTab.updateTemperatureUnit` with `IIncrementalEnum.getNext`/`getPrevious` over
        // `TemperatureUnit.Kelvin, Celsius, Rankine, Fahrenheit, Ambient`
        // (`UnitDisplayUtils.java`, the declaration order).
        assert_eq!(
            stepped_temperature_unit(TemperatureUnit::Kelvin, true),
            TemperatureUnit::Celsius
        );
        assert_eq!(
            stepped_temperature_unit(TemperatureUnit::Ambient, true),
            TemperatureUnit::Kelvin
        );
        assert_eq!(
            stepped_temperature_unit(TemperatureUnit::Kelvin, false),
            TemperatureUnit::Ambient
        );
        assert_eq!(
            stepped_temperature_unit(TemperatureUnit::Celsius, false),
            TemperatureUnit::Kelvin
        );
        // `getResource` names one icon per unit.
        assert_eq!(
            heat_tab_sprite(TemperatureUnit::Fahrenheit),
            "mekanism:tab/heat_info_f"
        );
        assert_eq!(
            heat_tab_sprite(TemperatureUnit::Ambient),
            "mekanism:tab/heat_info_stp"
        );
    }

    /// A warning tracker whose single condition `Warned`'s flag decides.
    fn warned(warning: bool) -> Arc<dyn WarningTrackerApi + Send + Sync> {
        Arc::new(Warned(Arc::new(std::sync::atomic::AtomicBool::new(
            warning,
        ))))
    }

    struct Warned(Arc<std::sync::atomic::AtomicBool>);

    impl WarningTrackerApi for Warned {
        fn track_warning(
            &self,
            _warning_type: mekanism_inventory::WarningType,
            supplier: mekanism_inventory::WarningSupplier,
        ) -> mekanism_inventory::WarningSupplier {
            supplier
        }

        fn has_warning(&self) -> bool {
            self.0.load(std::sync::atomic::Ordering::Relaxed)
        }

        fn warnings(&self) -> Vec<Text> {
            if self.has_warning() {
                vec![Text::literal("not enough energy")]
            } else {
                Vec::new()
            }
        }

        fn clear_tracked_warnings(&self) {}
    }

    #[test]
    fn a_tab_steps_its_interaction_with_the_clicked_button() {
        use mekanism_network::to_server::gui::GuiInteraction;
        let mut sent = Vec::new();
        let mut tab = Tab::left(TabKind::RedstoneControl);
        tab.action = Some(Box::new(move |_host, click| {
            sent.push(click.button);
            true
        }));
        let _ = (
            GuiInteraction::NextRedstoneControl,
            GuiInteraction::PreviousRedstoneControl,
        );
        assert!(tab.is_valid_click_button(&ClickEvent::at_panel(0, 0, LEFT_BUTTON)));
        assert!(tab.is_valid_click_button(&ClickEvent::at_panel(0, 0, RIGHT_BUTTON)));
        assert!(!tab.is_valid_click_button(&ClickEvent::at_panel(0, 0, 2)));
    }

    #[test]
    fn special_colors_reload_from_host_updates_tab_and_side_holder_tints() {
        let _guard = ColorResetGuard::acquire();

        // Build a 16x2 RGBA colormap atlas matching `ColorAtlas.ATLAS_SIZE` (ColorAtlas.java:19).
        // Index 5 = TAB_REDSTONE_CONTROL -> (5, 0) = #FF112233
        // Index 17 = TAB_CHEMICAL_WASHER -> (1, 1) = #FF44AA88
        // Index 6 = TAB_SECURITY -> transparent (0,0,0,0), must fall back to default 0xFFFFA160.
        let mut rgba = vec![0u8; 16 * 2 * 4];
        let set_rgba = |buf: &mut [u8], index: usize, r: u8, g: u8, b: u8, a: u8| {
            let x = index % colors::ATLAS_SIZE;
            let y = index / colors::ATLAS_SIZE;
            let off = (y * colors::ATLAS_SIZE + x) * 4;
            buf[off..off + 4].copy_from_slice(&[r, g, b, a]);
        };
        set_rgba(
            &mut rgba,
            colors::ObjectColor::TabRedstoneControl.index(),
            0x11,
            0x22,
            0x33,
            0xFF,
        );
        set_rgba(
            &mut rgba,
            colors::ObjectColor::TabChemicalWasher.index(),
            0x44,
            0xAA,
            0x88,
            0xFF,
        );

        let sprite = mod_api::SpriteRef {
            array: 0,
            layer: 7,
            animated: false,
            cutout: false,
        };
        let reload_host = FakeReloadHost {
            assets: Some(AtlasAssets {
                sprite,
                pixels: mod_api::__private::built::atlas_sprite_pixels(16, 2, rgba),
            }),
        };

        assert_eq!(colors::reload_from_host(&reload_host), Ok(true));
        assert_eq!(
            colors::object_color(colors::ObjectColor::TabRedstoneControl),
            0xFF11_2233
        );
        assert_eq!(
            colors::object_color(colors::ObjectColor::TabChemicalWasher),
            0xFF44_AA88
        );
        // Transparent pixel falls back to `SpecialColors.TAB_SECURITY` (SpecialColors.java:21).
        assert_eq!(
            colors::object_color(colors::ObjectColor::TabSecurity),
            colors::TAB_SECURITY
        );

        // Both Tab and SideHolder read the reloaded live tint when drawing.
        let mut tab = Tab::left(TabKind::RedstoneControl);
        let mut holder = SideHolder::new(
            -26,
            66,
            57,
            true,
            true,
            colors::ObjectColor::TabChemicalWasher,
        );
        let frame = ScreenFrame::new(0, 0, 176, 166, 320, 240, 0);
        let mut rec = SpriteRecorder::default();
        {
            let mut ctx = DrawCtx {
                host: None,
                draw: &mut rec,
                frame,
                mouse: [0, 0],
                partial: 0.0,
                above_items: true,
                hovered: false,
                window_hovering: None,
                window_scope: None,
                window_pinned: false,
            };
            tab.draw_background(&mut ctx);
            holder.draw_background(&mut ctx);
            holder.render_widget(&mut ctx);
        }
        assert_eq!(
            rec.sprites[0],
            (
                "mekanism:holder_left".to_owned(),
                [-26.0, 137.0, 26.0, 18.0],
                Some(0xFF11_2233)
            )
        );
        // `slot_holder = true`: SideHolder draws only in `render_widget`, not `draw_background`.
        let washer_draws: Vec<_> = rec
            .sprites
            .iter()
            .filter(|(_, dst, _)| *dst == [-26.0, 66.0, 26.0, 57.0])
            .collect();
        assert_eq!(
            washer_draws,
            vec![&(
                "mekanism:holder_left".to_owned(),
                [-26.0, 66.0, 26.0, 57.0],
                Some(0xFF44_AA88)
            )]
        );
    }

    #[test]
    fn special_colors_rejects_short_atlas_and_missing_sprite() {
        let _guard = ColorResetGuard::acquire();
        // Fewer than 30 entries leaves existing colors unchanged (`ColorAtlas.java:39-48`).
        assert!(!colors::reload_object_colors(&[0xFF12_3456; 10]));
        assert_eq!(
            colors::object_color(colors::ObjectColor::TabEnergyConfig),
            colors::TAB_ENERGY_CONFIG
        );
        assert!(!colors::reload_object_colors_from_rgba(
            8,
            2,
            &[0xFF; 8 * 2 * 4]
        ));

        let empty_host = FakeReloadHost { assets: None };
        assert_eq!(
            colors::reload_from_host(&empty_host),
            Err(mod_api::AtlasSpriteError::NoSuchSprite)
        );
    }

    #[test]
    fn non_slot_side_holder_draws_in_background_and_is_inactive() {
        let _guard = ColorResetGuard::acquire();
        let mut holder =
            SideHolder::new(176, 10, 40, false, false, colors::ObjectColor::TabVisuals);
        assert!(!holder.state().active);
        assert_eq!(holder.element_type(), "side_holder");
        let frame = ScreenFrame::new(0, 0, 176, 166, 320, 240, 0);
        let mut bg = SpriteRecorder::default();
        {
            let mut ctx = DrawCtx {
                host: None,
                draw: &mut bg,
                frame,
                mouse: [0, 0],
                partial: 0.0,
                above_items: true,
                hovered: false,
                window_hovering: None,
                window_scope: None,
                window_pinned: false,
            };
            holder.draw_background(&mut ctx);
        }
        assert_eq!(bg.sprites.len(), 1);
        assert_eq!(bg.sprites[0].0, "mekanism:holder_right");
        assert_eq!(bg.sprites[0].2, Some(colors::TAB_DEFAULT));

        let mut fg = SpriteRecorder::default();
        {
            let mut ctx = DrawCtx {
                host: None,
                draw: &mut fg,
                frame,
                mouse: [0, 0],
                partial: 0.0,
                above_items: true,
                hovered: false,
                window_hovering: None,
                window_scope: None,
                window_pinned: false,
            };
            holder.render_widget(&mut ctx);
        }
        assert!(fg.sprites.is_empty());
    }
}
