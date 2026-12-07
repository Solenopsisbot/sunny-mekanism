// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Config-facing domain enums and metadata types referenced by Mekanism's configs.
//!
//! Because Cargo crates cannot form circular dependencies, the lightweight enum and data
//! declarations used by `ClientConfig`, `LocalConfig`, and `WorldConfig` live here so later
//! packages (A6, A7, B9, E20) can reuse the exact same types without duplication.

use crate::translation::{ConfigTranslation, IConfigTranslation};
use mekanism_api::text::HasTranslationKey;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Trait implemented by enum types stored in TOML configs (`ModConfigSpec.Builder.defineEnum`).
///
/// NeoForge's `EnumGetMethod.NAME_IGNORECASE` parses enum names case-insensitively and writes the
/// canonical Java enum constant name (typically `UPPER_SNAKE_CASE`).
pub trait ConfigEnum: Copy + Eq + fmt::Debug + Send + Sync + 'static {
    /// All variants in declaration order.
    fn variants() -> &'static [Self];

    /// Canonical TOML string (matching the Java enum constant name).
    fn config_name(self) -> &'static str;

    /// Parses a TOML string case-insensitively against [`ConfigEnum::config_name`].
    fn parse_config_name(raw: &str) -> Option<Self> {
        Self::variants()
            .iter()
            .copied()
            .find(|v| v.config_name().eq_ignore_ascii_case(raw))
    }

    /// Comma-separated list of allowed names for TOML comments.
    fn allowed_values_comment() -> String {
        Self::variants()
            .iter()
            .map(|v| v.config_name())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Formats snake_case or space-separated words into Title Case (`TextUtils.formatAndCapitalize`).
pub fn format_and_capitalize(s: &str) -> String {
    let mut is_first = true;
    let mut ret = String::with_capacity(s.len());
    for c in s.chars() {
        if c == '_' || c == ' ' {
            is_first = true;
            ret.push(' ');
        } else if is_first {
            for upper in c.to_uppercase() {
                ret.push(upper);
            }
            is_first = false;
        } else {
            ret.push(c);
        }
    }
    ret
}

/// Sorting strategy in a QIO Dashboard (`QIOItemViewerContainer.ListSortType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ListSortType {
    Name,
    Size,
    Mod,
    RegistryName,
}

impl ListSortType {
    /// All variants in declaration order.
    pub const ALL: [Self; 4] = [Self::Name, Self::Size, Self::Mod, Self::RegistryName];

    /// Whether sorting inspects item counts (`ListSortType#usesCount`).
    pub const fn uses_count(self) -> bool {
        matches!(self, Self::Size | Self::RegistryName)
    }

    /// Tooltip translation key (`MekanismLang.LIST_SORT_*_DESC`).
    pub const fn tooltip_translation_key(self) -> &'static str {
        match self {
            Self::Name => "qio.mekanism.sort_name_desc",
            Self::Size => "qio.mekanism.sort_count_desc",
            Self::Mod => "qio.mekanism.sort_mod_desc",
            Self::RegistryName => "qio.mekanism.sort_registry_name.desc",
        }
    }
}

impl HasTranslationKey for ListSortType {
    fn translation_key(&self) -> &str {
        match self {
            Self::Name => "qio.mekanism.sort_name",
            Self::Size => "qio.mekanism.sort_count",
            Self::Mod => "qio.mekanism.sort_mod",
            Self::RegistryName => "qio.mekanism.sort_registry_name",
        }
    }
}

impl ConfigEnum for ListSortType {
    fn variants() -> &'static [Self] {
        &Self::ALL
    }

    fn config_name(self) -> &'static str {
        match self {
            Self::Name => "NAME",
            Self::Size => "SIZE",
            Self::Mod => "MOD",
            Self::RegistryName => "REGISTRY_NAME",
        }
    }
}

/// Sorting direction in a QIO Dashboard (`QIOItemViewerContainer.SortDirection`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SortDirection {
    Ascending,
    Descending,
}

impl SortDirection {
    /// All variants in declaration order.
    pub const ALL: [Self; 2] = [Self::Ascending, Self::Descending];

    /// Whether this direction is ascending (`SortDirection#isAscending`).
    pub const fn is_ascending(self) -> bool {
        matches!(self, Self::Ascending)
    }

    /// Tooltip translation key (`MekanismLang.LIST_SORT_*_DESC`).
    pub const fn tooltip_translation_key(self) -> &'static str {
        match self {
            Self::Ascending => "qio.mekanism.sort_ascending_desc",
            Self::Descending => "qio.mekanism.sort_descending_desc",
        }
    }
}

impl HasTranslationKey for SortDirection {
    fn translation_key(&self) -> &str {
        match self {
            Self::Ascending => "qio.mekanism.sort_ascending",
            Self::Descending => "qio.mekanism.sort_descending",
        }
    }
}

impl ConfigEnum for SortDirection {
    fn variants() -> &'static [Self] {
        &Self::ALL
    }

    fn config_name(self) -> &'static str {
        match self {
            Self::Ascending => "ASCENDING",
            Self::Descending => "DESCENDING",
        }
    }
}

/// Number of QIO crafting windows (`IQIOCraftingWindowHolder.MAX_CRAFTING_WINDOWS`).
pub const MAX_CRAFTING_WINDOWS: u8 = 3;

/// QIO Dashboard slot grid bounds (`QIOItemViewerContainer.SLOTS_*`).
pub const QIO_SLOTS_X_MIN: i32 = 8;
pub const QIO_SLOTS_X_MAX: i32 = 16;
pub const QIO_SLOTS_Y_MIN: i32 = 2;
pub const QIO_SLOTS_Y_MAX: i32 = 48;

/// Persisted GUI popup window types (`SelectedWindowData.WindowType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WindowType {
    Color,
    Confirmation,
    Crafting,
    MekaSuitHelmet,
    RecipeBook,
    Rename,
    SkinSelect,
    SideConfig,
    TransporterConfig,
    Upgrade,
    Unspecified,
}

impl WindowType {
    /// All variants in declaration order (`WindowType.VALUES`).
    pub const ALL: [Self; 11] = [
        Self::Color,
        Self::Confirmation,
        Self::Crafting,
        Self::MekaSuitHelmet,
        Self::RecipeBook,
        Self::Rename,
        Self::SkinSelect,
        Self::SideConfig,
        Self::TransporterConfig,
        Self::Upgrade,
        Self::Unspecified,
    ];

    /// Base lowercase save path name (`None` for [`WindowType::Unspecified`]).
    pub const fn base_save_name(self) -> Option<&'static str> {
        match self {
            Self::Color => Some("color"),
            Self::Confirmation => Some("confirmation"),
            Self::Crafting => Some("crafting"),
            Self::MekaSuitHelmet => Some("mekasuit_helmet"),
            Self::RecipeBook => Some("recipe_book"),
            Self::Rename => Some("rename"),
            Self::SkinSelect => Some("skin_select"),
            Self::SideConfig => Some("side_config"),
            Self::TransporterConfig => Some("transporter_config"),
            Self::Upgrade => Some("upgrade"),
            Self::Unspecified => None,
        }
    }

    /// Whether this window type stores a `pinned` flag (`WindowType#canPin`).
    pub const fn can_pin(self) -> bool {
        matches!(
            self,
            Self::Crafting | Self::SideConfig | Self::TransporterConfig | Self::Upgrade
        )
    }

    /// Number of indexed save slots (`WindowType.maxData`).
    pub const fn max_data(self) -> u8 {
        match self {
            Self::Crafting => MAX_CRAFTING_WINDOWS,
            _ => 1,
        }
    }

    /// Returns whether `extra_data` is valid for this window type.
    pub const fn is_valid(self, extra_data: u8) -> bool {
        extra_data < self.max_data()
    }

    /// Returns the save path key for `(self, extra_data)` (`WindowType#getSaveName`).
    pub fn save_name(self, extra_data: u8) -> Option<String> {
        let base = self.base_save_name()?;
        if self.max_data() == 1 {
            Some(base.to_owned())
        } else {
            Some(format!("{base}{extra_data}"))
        }
    }

    /// Generates all [`WindowConfigSaveData`] entries for this window type (`WindowType#getSavePaths`).
    pub fn save_paths(self) -> Vec<WindowConfigSaveData> {
        let Some(base) = self.base_save_name() else {
            return Vec::new();
        };
        let size = self.max_data();
        let can_pin = self.can_pin();
        (0..size)
            .map(|i| WindowConfigSaveData::create(base, i, size, can_pin))
            .collect()
    }
}

/// Config section metadata for one persisted window position (`SelectedWindowData.WindowType.ConfigSaveData`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowConfigSaveData {
    pub save_path: String,
    pub translation: ConfigTranslation,
}

impl WindowConfigSaveData {
    fn create(base_path: &str, index: u8, size: u8, can_pin: bool) -> Self {
        let save_name = format_and_capitalize(base_path);
        let mut save_path = base_path.to_owned();
        let mut title = format!("{save_name} Window Position");
        let mut tooltip =
            format!("The last position the {save_name} window was in when it was closed");
        if size > 1 {
            save_path.push_str(&index.to_string());
            title.push(' ');
            title.push_str(&(index + 1).to_string());
        }
        if can_pin {
            tooltip.push_str(", and whether it was pinned");
        }
        tooltip.push('.');
        let translation = ConfigTranslation::with_button(
            format!("configuration.mekanism.client.last_window_positions.{save_path}"),
            title,
            tooltip,
            format!("Edit {save_name} Position"),
        );
        Self {
            save_path,
            translation,
        }
    }
}

impl HasTranslationKey for WindowConfigSaveData {
    fn translation_key(&self) -> &str {
        self.translation.translation_key()
    }
}

impl IConfigTranslation for WindowConfigSaveData {
    fn title(&self) -> &str {
        self.translation.title()
    }

    fn tooltip(&self) -> &str {
        self.translation.tooltip()
    }

    fn button(&self) -> Option<&str> {
        self.translation.button()
    }
}

/// Snapshot of a window's last saved position (`SelectedWindowData.WindowPosition`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowPosition {
    pub x: i32,
    pub y: i32,
    pub pinned: bool,
}

impl Default for WindowPosition {
    fn default() -> Self {
        Self {
            x: i32::MAX,
            y: i32::MAX,
            pinned: false,
        }
    }
}

/// Distribution shape for ore height generation (`mekanism.common.world.height.HeightShape`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HeightShape {
    Trapezoid,
    Uniform,
}

impl HeightShape {
    /// All variants in declaration order.
    pub const ALL: [Self; 2] = [Self::Trapezoid, Self::Uniform];
}

impl HasTranslationKey for HeightShape {
    fn translation_key(&self) -> &str {
        match self {
            Self::Trapezoid => "height_shape.mekanism.trapezoid",
            // Preserves upstream Mekanism's exact key in MekanismLang.HEIGHT_SHAPE_UNIFORM (en_us.json).
            Self::Uniform => "height_shape.mekanism.above_bottom",
        }
    }
}

impl ConfigEnum for HeightShape {
    fn variants() -> &'static [Self] {
        &Self::ALL
    }

    fn config_name(self) -> &'static str {
        match self {
            Self::Trapezoid => "TRAPEZOID",
            Self::Uniform => "UNIFORM",
        }
    }
}

/// Vertical anchor calculation mode (`mekanism.common.world.height.AnchorType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AnchorType {
    Absolute,
    AboveBottom,
    BelowTop,
}

impl AnchorType {
    /// All variants in declaration order.
    pub const ALL: [Self; 3] = [Self::Absolute, Self::AboveBottom, Self::BelowTop];

    /// Resolves the Y coordinate given world `min_gen_y` and `gen_depth` (`AnchorType#resolveY`).
    pub const fn resolve_y(self, min_gen_y: i32, gen_depth: i32, value: i32) -> i32 {
        match self {
            Self::Absolute => value,
            Self::AboveBottom => min_gen_y + value,
            Self::BelowTop => gen_depth - 1 + min_gen_y - value,
        }
    }
}

impl HasTranslationKey for AnchorType {
    fn translation_key(&self) -> &str {
        match self {
            Self::Absolute => "anchor_type.mekanism.absolute",
            Self::AboveBottom => "anchor_type.mekanism.above_bottom",
            Self::BelowTop => "anchor_type.mekanism.below_top",
        }
    }
}

impl ConfigEnum for AnchorType {
    fn variants() -> &'static [Self] {
        &Self::ALL
    }

    fn config_name(self) -> &'static str {
        match self {
            Self::Absolute => "ABSOLUTE",
            Self::AboveBottom => "ABOVE_BOTTOM",
            Self::BelowTop => "BELOW_TOP",
        }
    }
}

/// Static default anchor for an ore vein (`mekanism.common.resource.ore.OreAnchor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OreAnchor {
    pub anchor_type: AnchorType,
    pub value: i32,
}

impl OreAnchor {
    pub const fn absolute(value: i32) -> Self {
        Self {
            anchor_type: AnchorType::Absolute,
            value,
        }
    }

    pub const fn above_bottom(value: i32) -> Self {
        Self {
            anchor_type: AnchorType::AboveBottom,
            value,
        }
    }

    pub const fn below_top(value: i32) -> Self {
        Self {
            anchor_type: AnchorType::BelowTop,
            value,
        }
    }
}

/// Static default ore vein configuration (`mekanism.common.resource.ore.BaseOreConfig`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BaseOreConfig {
    pub name: &'static str,
    pub per_chunk: i32,
    pub discard_chance_on_air_exposure: f32,
    pub max_vein_size: i32,
    pub shape: HeightShape,
    pub min: OreAnchor,
    pub max: OreAnchor,
    pub plateau: i32,
}

impl BaseOreConfig {
    pub const fn new(
        name: &'static str,
        per_chunk: i32,
        discard_chance_on_air_exposure: f32,
        max_vein_size: i32,
        shape: HeightShape,
        min: OreAnchor,
        max: OreAnchor,
    ) -> Self {
        Self::with_plateau(
            name,
            per_chunk,
            discard_chance_on_air_exposure,
            max_vein_size,
            shape,
            min,
            max,
            0,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub const fn with_plateau(
        name: &'static str,
        per_chunk: i32,
        discard_chance_on_air_exposure: f32,
        max_vein_size: i32,
        shape: HeightShape,
        min: OreAnchor,
        max: OreAnchor,
        plateau: i32,
    ) -> Self {
        assert!(
            plateau == 0 || matches!(shape, HeightShape::Trapezoid),
            "Plateau is only supported by trapezoid shape"
        );
        Self {
            name,
            per_chunk,
            discard_chance_on_air_exposure,
            max_vein_size,
            shape,
            min,
            max,
            plateau,
        }
    }
}

/// The five Mekanism ore families configured in `WorldConfig` (`mekanism.common.resource.ore.OreType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OreKind {
    Tin,
    Osmium,
    Uranium,
    Fluorite,
    Lead,
}

const TIN_VEINS: [BaseOreConfig; 2] = [
    BaseOreConfig::new(
        "small",
        14,
        0.0,
        4,
        HeightShape::Trapezoid,
        OreAnchor::absolute(-20),
        OreAnchor::absolute(94),
    ),
    BaseOreConfig::new(
        "large",
        12,
        0.0,
        9,
        HeightShape::Trapezoid,
        OreAnchor::absolute(-32),
        OreAnchor::absolute(72),
    ),
];

const OSMIUM_VEINS: [BaseOreConfig; 3] = [
    BaseOreConfig::with_plateau(
        "upper",
        65,
        0.0,
        7,
        HeightShape::Trapezoid,
        OreAnchor::absolute(72),
        OreAnchor::below_top(-24),
        8,
    ),
    BaseOreConfig::new(
        "middle",
        6,
        0.0,
        9,
        HeightShape::Trapezoid,
        OreAnchor::absolute(-32),
        OreAnchor::absolute(56),
    ),
    BaseOreConfig::new(
        "small",
        8,
        0.0,
        4,
        HeightShape::Uniform,
        OreAnchor::above_bottom(0),
        OreAnchor::absolute(64),
    ),
];

const URANIUM_VEINS: [BaseOreConfig; 2] = [
    BaseOreConfig::new(
        "small",
        4,
        0.0,
        4,
        HeightShape::Trapezoid,
        OreAnchor::above_bottom(0),
        OreAnchor::absolute(8),
    ),
    BaseOreConfig::with_plateau(
        "buried",
        7,
        0.75,
        9,
        HeightShape::Trapezoid,
        OreAnchor::above_bottom(-24),
        OreAnchor::above_bottom(56),
        16,
    ),
];

const FLUORITE_VEINS: [BaseOreConfig; 2] = [
    BaseOreConfig::new(
        "normal",
        5,
        0.0,
        5,
        HeightShape::Uniform,
        OreAnchor::above_bottom(0),
        OreAnchor::absolute(23),
    ),
    BaseOreConfig::new(
        "buried",
        3,
        1.0,
        13,
        HeightShape::Trapezoid,
        OreAnchor::above_bottom(0),
        OreAnchor::absolute(4),
    ),
];

const LEAD_VEINS: [BaseOreConfig; 1] = [BaseOreConfig::new(
    "normal",
    8,
    0.25,
    9,
    HeightShape::Trapezoid,
    OreAnchor::above_bottom(-24),
    OreAnchor::absolute(64),
)];

impl OreKind {
    /// All five ores in `OreType.VALUES` order.
    pub const ALL: [Self; 5] = [
        Self::Tin,
        Self::Osmium,
        Self::Uranium,
        Self::Fluorite,
        Self::Lead,
    ];

    /// Registry suffix / TOML section name (`OreType#getSerializedName`).
    pub const fn registry_suffix(self) -> &'static str {
        match self {
            Self::Tin => "tin",
            Self::Osmium => "osmium",
            Self::Uranium => "uranium",
            Self::Fluorite => "fluorite",
            Self::Lead => "lead",
        }
    }

    /// Default vein configurations (`OreType#getBaseConfigs`).
    pub const fn base_configs(self) -> &'static [BaseOreConfig] {
        match self {
            Self::Tin => &TIN_VEINS,
            Self::Osmium => &OSMIUM_VEINS,
            Self::Uranium => &URANIUM_VEINS,
            Self::Fluorite => &FLUORITE_VEINS,
            Self::Lead => &LEAD_VEINS,
        }
    }
}

/// Identifies one vein entry of an [`OreKind`] (`OreType.OreVeinType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OreVeinType {
    pub ore: OreKind,
    pub index: usize,
}

impl OreVeinType {
    pub const fn new(ore: OreKind, index: usize) -> Self {
        Self { ore, index }
    }
}

/// `LocalConfig.tempUnit`'s values (`UnitDisplayUtils.TemperatureUnit`); the type itself lives in
/// `mekanism-api` so heat displays and the config name one enum.
impl ConfigEnum for mekanism_api::TemperatureUnit {
    fn variants() -> &'static [Self] {
        &Self::ALL
    }

    fn config_name(self) -> &'static str {
        match self {
            Self::Kelvin => "KELVIN",
            Self::Celsius => "CELSIUS",
            Self::Rankine => "RANKINE",
            Self::Fahrenheit => "FAHRENHEIT",
            Self::Ambient => "AMBIENT",
        }
    }
}
