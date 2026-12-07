// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Text formatting, translation keys, [`EnumColor`], [`EnumColorCollection`], and tooltip helpers.

use crate::color_map::{SupportsColorMap, pack_opaque_argb, unpack_rgb};
use crate::incremental_enum::IncrementalEnum;
use mod_api::text::{TextClick, TextHover, TextStyle};
use mod_api::{Direction, Text};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering};

/// Translation entries declared in Mekanism's API (`mekanism.api.text.APILang`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ApiLang {
    // Boolean
    TrueLower,
    FalseLower,
    // Directions
    Down,
    Up,
    North,
    South,
    West,
    East,
    // Relative Sides
    Front,
    Left,
    Right,
    Back,
    Top,
    Bottom,
    // Chemical Attributes
    ChemicalAttributeRadiation,
    ChemicalAttributeCoolantEfficiency,
    ChemicalAttributeCoolantEnthalpy,
    ChemicalAttributeCoolantTemperature,
    ChemicalAttributeFuelMaxBurn,
    ChemicalAttributeFuelEnergyDensity,
    ChemicalAttributeFuelEnergyMaxTotal,
    // Security
    Public,
    Trusted,
    Private,
    // Tooltip
    DecayImmune,
}

impl ApiLang {
    /// Exact Minecraft language key (`{type}.mekanism.{path}`).
    pub const fn key(self) -> &'static str {
        match self {
            Self::TrueLower => "gui.mekanism.true_lower",
            Self::FalseLower => "gui.mekanism.false_lower",
            Self::Down => "direction.mekanism.down",
            Self::Up => "direction.mekanism.up",
            Self::North => "direction.mekanism.north",
            Self::South => "direction.mekanism.south",
            Self::West => "direction.mekanism.west",
            Self::East => "direction.mekanism.east",
            Self::Front => "side.mekanism.front",
            Self::Left => "side.mekanism.left",
            Self::Right => "side.mekanism.right",
            Self::Back => "side.mekanism.back",
            Self::Top => "side.mekanism.top",
            Self::Bottom => "side.mekanism.bottom",
            Self::ChemicalAttributeRadiation => "chemical.mekanism.attribute.radiation",
            Self::ChemicalAttributeCoolantEfficiency => {
                "chemical.mekanism.attribute.coolant.efficiency"
            }
            Self::ChemicalAttributeCoolantEnthalpy => {
                "chemical.mekanism.attribute.coolant.heat_capacity"
            }
            Self::ChemicalAttributeCoolantTemperature => {
                "chemical.mekanism.attribute.coolant.temperature"
            }
            Self::ChemicalAttributeFuelMaxBurn => "chemical.mekanism.attribute.fuel.max_burn",
            Self::ChemicalAttributeFuelEnergyDensity => {
                "chemical.mekanism.attribute.fuel.energy_density"
            }
            Self::ChemicalAttributeFuelEnergyMaxTotal => {
                "chemical.mekanism.attribute.fuel.energy_max_total"
            }
            Self::Public => "security.mekanism.public",
            Self::Trusted => "security.mekanism.trusted",
            Self::Private => "security.mekanism.private",
            Self::DecayImmune => "tooltip.mekanism.decay_immune",
        }
    }

    /// Returns the [`ApiLang`] entry corresponding to a world [`Direction`].
    pub const fn from_direction(direction: Direction) -> Self {
        match direction {
            Direction::Down => Self::Down,
            Direction::Up => Self::Up,
            Direction::North => Self::North,
            Direction::South => Self::South,
            Direction::West => Self::West,
            Direction::East => Self::East,
        }
    }
}

impl HasTranslationKey for ApiLang {
    fn translation_key(&self) -> &str {
        self.key()
    }
}

impl LangEntry for ApiLang {}

/// 24-bit RGB text color matching Minecraft's `TextColor` (`#RRGGBB` or named legacy color).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, mod_api::Wire)]
pub struct TextColor {
    rgb: u32,
}

impl TextColor {
    /// Creates a [`TextColor`] from a packed RGB or ARGB value (only the lower 24 bits are kept).
    pub const fn from_rgb(rgb: u32) -> Self {
        Self {
            rgb: rgb & 0x00FF_FFFF,
        }
    }

    /// Returns the 24-bit RGB value (`0x00RRGGBB`).
    pub const fn value(self) -> u32 {
        self.rgb
    }

    /// Returns the opaque packed ARGB value (`0xFFRRGGBB`).
    pub const fn opaque_argb(self) -> u32 {
        0xFF00_0000 | self.rgb
    }

    /// Formats as `#RRGGBB` for [`TextStyle::color`].
    pub fn to_hex_string(self) -> String {
        format!("#{:06X}", self.rgb)
    }

    /// Parses `#RRGGBB` or one of the 16 vanilla named chat colors (matching `TextColor.parseColor`).
    pub fn parse(input: &str) -> Option<Self> {
        if let Some(hex) = input.strip_prefix('#') {
            if hex.len() != 6 {
                return None;
            }
            let rgb = u32::from_str_radix(hex, 16).ok()?;
            return Some(Self::from_rgb(rgb));
        }
        ChatFormatting::from_name(input)
            .and_then(ChatFormatting::rgb)
            .map(Self::from_rgb)
    }
}

impl fmt::Display for TextColor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:06X}", self.rgb)
    }
}

impl Serialize for TextColor {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex_string())
    }
}

impl<'de> Deserialize<'de> for TextColor {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("invalid TextColor: {s:?}")))
    }
}

/// Vanilla `ChatFormatting` values for [`build`] and [`smart_translate`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChatFormatting {
    Black,
    DarkBlue,
    DarkGreen,
    DarkAqua,
    DarkRed,
    DarkPurple,
    Gold,
    Gray,
    DarkGray,
    Blue,
    Green,
    Aqua,
    Red,
    LightPurple,
    Yellow,
    White,
    Obfuscated,
    Bold,
    Strikethrough,
    Underline,
    Italic,
    Reset,
}

impl ChatFormatting {
    /// Lowercase vanilla name (e.g. `"dark_red"`, `"bold"`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Black => "black",
            Self::DarkBlue => "dark_blue",
            Self::DarkGreen => "dark_green",
            Self::DarkAqua => "dark_aqua",
            Self::DarkRed => "dark_red",
            Self::DarkPurple => "dark_purple",
            Self::Gold => "gold",
            Self::Gray => "gray",
            Self::DarkGray => "dark_gray",
            Self::Blue => "blue",
            Self::Green => "green",
            Self::Aqua => "aqua",
            Self::Red => "red",
            Self::LightPurple => "light_purple",
            Self::Yellow => "yellow",
            Self::White => "white",
            Self::Obfuscated => "obfuscated",
            Self::Bold => "bold",
            Self::Strikethrough => "strikethrough",
            Self::Underline => "underline",
            Self::Italic => "italic",
            Self::Reset => "reset",
        }
    }

    /// Parses a vanilla `ChatFormatting` name (case-insensitive).
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "black" => Some(Self::Black),
            "dark_blue" => Some(Self::DarkBlue),
            "dark_green" => Some(Self::DarkGreen),
            "dark_aqua" => Some(Self::DarkAqua),
            "dark_red" => Some(Self::DarkRed),
            "dark_purple" => Some(Self::DarkPurple),
            "gold" => Some(Self::Gold),
            "gray" => Some(Self::Gray),
            "dark_gray" => Some(Self::DarkGray),
            "blue" => Some(Self::Blue),
            "green" => Some(Self::Green),
            "aqua" => Some(Self::Aqua),
            "red" => Some(Self::Red),
            "light_purple" => Some(Self::LightPurple),
            "yellow" => Some(Self::Yellow),
            "white" => Some(Self::White),
            "obfuscated" => Some(Self::Obfuscated),
            "bold" => Some(Self::Bold),
            "strikethrough" => Some(Self::Strikethrough),
            "underline" => Some(Self::Underline),
            "italic" => Some(Self::Italic),
            "reset" => Some(Self::Reset),
            _ => None,
        }
    }

    /// Returns the 24-bit RGB color for color variants, or `None` for decorations/`Reset`.
    pub const fn rgb(self) -> Option<u32> {
        match self {
            Self::Black => Some(0x000000),
            Self::DarkBlue => Some(0x0000AA),
            Self::DarkGreen => Some(0x00AA00),
            Self::DarkAqua => Some(0x00AAAA),
            Self::DarkRed => Some(0xAA0000),
            Self::DarkPurple => Some(0xAA00AA),
            Self::Gold => Some(0xFFAA00),
            Self::Gray => Some(0xAAAAAA),
            Self::DarkGray => Some(0x555555),
            Self::Blue => Some(0x5555FF),
            Self::Green => Some(0x55FF55),
            Self::Aqua => Some(0x55FFFF),
            Self::Red => Some(0xFF5555),
            Self::LightPurple => Some(0xFF55FF),
            Self::Yellow => Some(0xFFFF55),
            Self::White => Some(0xFFFFFF),
            Self::Obfuscated
            | Self::Bold
            | Self::Strikethrough
            | Self::Underline
            | Self::Italic
            | Self::Reset => None,
        }
    }

    /// Applies this formatting to `style`, matching vanilla `Style#applyFormat`.
    pub fn apply_to(self, style: &mut TextStyle) {
        match self {
            Self::Obfuscated => style.obfuscated = Some(true),
            Self::Bold => style.bold = Some(true),
            Self::Strikethrough => style.strikethrough = Some(true),
            Self::Underline => style.underlined = Some(true),
            Self::Italic => style.italic = Some(true),
            Self::Reset => *style = TextStyle::default(),
            color => {
                style.color = Some(color.name().to_owned());
            }
        }
    }
}

/// Vanilla's 16 `DyeColor` entries, with exact serialized names and `MapColor.id` values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, mod_api::Wire)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum DyeColor {
    White = 0,
    Orange = 1,
    Magenta = 2,
    LightBlue = 3,
    Yellow = 4,
    Lime = 5,
    Pink = 6,
    Gray = 7,
    LightGray = 8,
    Cyan = 9,
    Purple = 10,
    Blue = 11,
    Brown = 12,
    Green = 13,
    Red = 14,
    Black = 15,
}

impl DyeColor {
    /// All 16 vanilla dye colors in ordinal order.
    pub const ALL: [Self; 16] = [
        Self::White,
        Self::Orange,
        Self::Magenta,
        Self::LightBlue,
        Self::Yellow,
        Self::Lime,
        Self::Pink,
        Self::Gray,
        Self::LightGray,
        Self::Cyan,
        Self::Purple,
        Self::Blue,
        Self::Brown,
        Self::Green,
        Self::Red,
        Self::Black,
    ];

    /// Serialized vanilla dye color name (`DyeColor#getName()`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::White => "white",
            Self::Orange => "orange",
            Self::Magenta => "magenta",
            Self::LightBlue => "light_blue",
            Self::Yellow => "yellow",
            Self::Lime => "lime",
            Self::Pink => "pink",
            Self::Gray => "gray",
            Self::LightGray => "light_gray",
            Self::Cyan => "cyan",
            Self::Purple => "purple",
            Self::Blue => "blue",
            Self::Brown => "brown",
            Self::Green => "green",
            Self::Red => "red",
            Self::Black => "black",
        }
    }

    /// Corresponding vanilla `MapColor.id` (`0..=61`).
    pub const fn map_color_id(self) -> u8 {
        match self {
            Self::White => 8,      // MapColor.SNOW
            Self::Orange => 15,    // MapColor.COLOR_ORANGE
            Self::Magenta => 16,   // MapColor.COLOR_MAGENTA
            Self::LightBlue => 17, // MapColor.COLOR_LIGHT_BLUE
            Self::Yellow => 18,    // MapColor.COLOR_YELLOW
            Self::Lime => 19,      // MapColor.COLOR_LIGHT_GREEN
            Self::Pink => 20,      // MapColor.COLOR_PINK
            Self::Gray => 21,      // MapColor.COLOR_GRAY
            Self::LightGray => 22, // MapColor.COLOR_LIGHT_GRAY
            Self::Cyan => 23,      // MapColor.COLOR_CYAN
            Self::Purple => 24,    // MapColor.COLOR_PURPLE
            Self::Blue => 25,      // MapColor.COLOR_BLUE
            Self::Brown => 26,     // MapColor.COLOR_BROWN
            Self::Green => 27,     // MapColor.COLOR_GREEN
            Self::Red => 28,       // MapColor.COLOR_RED
            Self::Black => 29,     // MapColor.COLOR_BLACK
        }
    }
}

/// Default RGB values for [`EnumColor`] in ordinal order.
const DEFAULT_ENUM_COLOR_RGB: [u32; 18] = [
    0x404040, // BLACK
    0x366BD0, // DARK_BLUE
    0x59C15F, // DARK_GREEN
    0x00F3D0, // DARK_AQUA
    0xC9071F, // DARK_RED
    0xA460D9, // PURPLE
    0xFFA160, // ORANGE
    0xCFCFCF, // GRAY
    0x7A7A7A, // DARK_GRAY
    0x559EFF, // INDIGO
    0x75FF89, // BRIGHT_GREEN
    0x30FFF9, // AQUA
    0xFF383C, // RED
    0xD55ECB, // PINK
    0xFFDD4F, // YELLOW
    0xFFFFFF, // WHITE
    0xA17649, // BROWN
    0xFFBCC4, // BRIGHT_PINK
];

/// Lock-free runtime palette table updated by [`SupportsColorMap::set_color_from_atlas`].
static ENUM_COLOR_ATLAS: [AtomicU32; 18] = [
    AtomicU32::new(0xFF00_0000 | DEFAULT_ENUM_COLOR_RGB[0]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_ENUM_COLOR_RGB[1]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_ENUM_COLOR_RGB[2]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_ENUM_COLOR_RGB[3]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_ENUM_COLOR_RGB[4]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_ENUM_COLOR_RGB[5]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_ENUM_COLOR_RGB[6]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_ENUM_COLOR_RGB[7]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_ENUM_COLOR_RGB[8]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_ENUM_COLOR_RGB[9]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_ENUM_COLOR_RGB[10]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_ENUM_COLOR_RGB[11]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_ENUM_COLOR_RGB[12]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_ENUM_COLOR_RGB[13]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_ENUM_COLOR_RGB[14]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_ENUM_COLOR_RGB[15]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_ENUM_COLOR_RGB[16]),
    AtomicU32::new(0xFF00_0000 | DEFAULT_ENUM_COLOR_RGB[17]),
];

/// Mekanism's 18-color enum for GUI text, dyes, transporters, and pigments (`mekanism.api.text.EnumColor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, mod_api::Wire)]
#[repr(u8)]
pub enum EnumColor {
    Black = 0,
    DarkBlue = 1,
    DarkGreen = 2,
    DarkAqua = 3,
    DarkRed = 4,
    Purple = 5,
    Orange = 6,
    Gray = 7,
    DarkGray = 8,
    Indigo = 9,
    BrightGreen = 10,
    Aqua = 11,
    Red = 12,
    Pink = 13,
    Yellow = 14,
    White = 15,
    Brown = 16,
    BrightPink = 17,
}

impl EnumColor {
    /// All 18 colors in ordinal order (`EnumColor.VALUES`).
    pub const ALL: [Self; 18] = [
        Self::Black,
        Self::DarkBlue,
        Self::DarkGreen,
        Self::DarkAqua,
        Self::DarkRed,
        Self::Purple,
        Self::Orange,
        Self::Gray,
        Self::DarkGray,
        Self::Indigo,
        Self::BrightGreen,
        Self::Aqua,
        Self::Red,
        Self::Pink,
        Self::Yellow,
        Self::White,
        Self::Brown,
        Self::BrightPink,
    ];

    /// Looks up a color by ordinal, defaulting to [`EnumColor::Black`] when out of bounds
    /// (`ByIdMap.OutOfBoundsStrategy.ZERO`).
    pub const fn by_id(index: usize) -> Self {
        if index < Self::ALL.len() {
            Self::ALL[index]
        } else {
            Self::Black
        }
    }

    /// Prefix used in registry names and JSON serialization (`EnumColor#getRegistryPrefix()`).
    pub const fn registry_prefix(self) -> &'static str {
        match self {
            Self::Black => "black",
            Self::DarkBlue => "blue",
            Self::DarkGreen => "green",
            Self::DarkAqua => "cyan",
            Self::DarkRed => "dark_red",
            Self::Purple => "purple",
            Self::Orange => "orange",
            Self::Gray => "light_gray",
            Self::DarkGray => "gray",
            Self::Indigo => "light_blue",
            Self::BrightGreen => "lime",
            Self::Aqua => "aqua",
            Self::Red => "red",
            Self::Pink => "magenta",
            Self::Yellow => "yellow",
            Self::White => "white",
            Self::Brown => "brown",
            Self::BrightPink => "pink",
        }
    }

    /// Parses an [`EnumColor`] from its serialized registry prefix.
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        match name {
            "black" => Some(Self::Black),
            "blue" => Some(Self::DarkBlue),
            "green" => Some(Self::DarkGreen),
            "cyan" => Some(Self::DarkAqua),
            "dark_red" => Some(Self::DarkRed),
            "purple" => Some(Self::Purple),
            "orange" => Some(Self::Orange),
            "light_gray" => Some(Self::Gray),
            "gray" => Some(Self::DarkGray),
            "light_blue" => Some(Self::Indigo),
            "lime" => Some(Self::BrightGreen),
            "aqua" => Some(Self::Aqua),
            "red" => Some(Self::Red),
            "magenta" => Some(Self::Pink),
            "yellow" => Some(Self::Yellow),
            "white" => Some(Self::White),
            "brown" => Some(Self::Brown),
            "pink" => Some(Self::BrightPink),
            _ => None,
        }
    }

    /// English display name (`EnumColor#getEnglishName()`).
    pub const fn english_name(self) -> &'static str {
        match self {
            Self::Black => "Black",
            Self::DarkBlue => "Blue",
            Self::DarkGreen => "Green",
            Self::DarkAqua => "Cyan",
            Self::DarkRed => "Dark Red",
            Self::Purple => "Purple",
            Self::Orange => "Orange",
            Self::Gray => "Light Gray",
            Self::DarkGray => "Gray",
            Self::Indigo => "Light Blue",
            Self::BrightGreen => "Lime",
            Self::Aqua => "Aqua",
            Self::Red => "Red",
            Self::Pink => "Magenta",
            Self::Yellow => "Yellow",
            Self::White => "White",
            Self::Brown => "Brown",
            Self::BrightPink => "Pink",
        }
    }

    /// Exact language key (`color.mekanism.<registry_prefix>`).
    pub const fn color_translation_key(self) -> &'static str {
        match self {
            Self::Black => "color.mekanism.black",
            Self::DarkBlue => "color.mekanism.blue",
            Self::DarkGreen => "color.mekanism.green",
            Self::DarkAqua => "color.mekanism.cyan",
            Self::DarkRed => "color.mekanism.dark_red",
            Self::Purple => "color.mekanism.purple",
            Self::Orange => "color.mekanism.orange",
            Self::Gray => "color.mekanism.light_gray",
            Self::DarkGray => "color.mekanism.gray",
            Self::Indigo => "color.mekanism.light_blue",
            Self::BrightGreen => "color.mekanism.lime",
            Self::Aqua => "color.mekanism.aqua",
            Self::Red => "color.mekanism.red",
            Self::Pink => "color.mekanism.magenta",
            Self::Yellow => "color.mekanism.yellow",
            Self::White => "color.mekanism.white",
            Self::Brown => "color.mekanism.brown",
            Self::BrightPink => "color.mekanism.pink",
        }
    }

    /// Corresponding vanilla [`DyeColor`], or `None` for `DarkRed` and `Aqua`.
    pub const fn dye_color(self) -> Option<DyeColor> {
        match self {
            Self::Black => Some(DyeColor::Black),
            Self::DarkBlue => Some(DyeColor::Blue),
            Self::DarkGreen => Some(DyeColor::Green),
            Self::DarkAqua => Some(DyeColor::Cyan),
            Self::DarkRed => None,
            Self::Purple => Some(DyeColor::Purple),
            Self::Orange => Some(DyeColor::Orange),
            Self::Gray => Some(DyeColor::LightGray),
            Self::DarkGray => Some(DyeColor::Gray),
            Self::Indigo => Some(DyeColor::LightBlue),
            Self::BrightGreen => Some(DyeColor::Lime),
            Self::Aqua => None,
            Self::Red => Some(DyeColor::Red),
            Self::Pink => Some(DyeColor::Magenta),
            Self::Yellow => Some(DyeColor::Yellow),
            Self::White => Some(DyeColor::White),
            Self::Brown => Some(DyeColor::Brown),
            Self::BrightPink => Some(DyeColor::Pink),
        }
    }

    /// Corresponding vanilla `MapColor.id` (`0..=61`).
    pub const fn map_color_id(self) -> u8 {
        match self.dye_color() {
            Some(dye) => dye.map_color_id(),
            None => match self {
                Self::DarkRed => 35, // MapColor.NETHER
                Self::Aqua => 17,    // MapColor.COLOR_LIGHT_BLUE
                _ => unreachable!(),
            },
        }
    }

    /// Default RGB hex value before any resource-pack atlas override.
    pub const fn default_rgb(self) -> u32 {
        DEFAULT_ENUM_COLOR_RGB[self as usize]
    }

    /// Resets all [`EnumColor`] entries back to their default RGB values.
    pub fn reset_atlas_colors() {
        for (slot, rgb) in ENUM_COLOR_ATLAS.iter().zip(DEFAULT_ENUM_COLOR_RGB) {
            slot.store(0xFF00_0000 | rgb, Ordering::Relaxed);
        }
    }

    /// Returns the uncolored translated name of this color (`EnumColor#getName()`).
    pub fn name(self) -> Text {
        translate(self.color_translation_key())
    }

    /// Returns the translated name styled with this color (`EnumColor#getColoredName()`).
    pub fn colored_name(self) -> Text {
        build(&[TextArg::EnumColor(self), TextArg::from(self.name())])
    }
}

impl IncrementalEnum for EnumColor {
    fn value_count() -> usize {
        Self::ALL.len()
    }

    fn by_index(index: usize) -> Self {
        Self::by_id(index)
    }

    fn ordinal(self) -> usize {
        self as usize
    }
}

impl SupportsColorMap for EnumColor {
    fn rgb_code(&self) -> [u8; 3] {
        unpack_rgb(self.packed_color())
    }

    fn packed_color(&self) -> u32 {
        ENUM_COLOR_ATLAS[*self as usize].load(Ordering::Relaxed)
    }

    fn text_color(&self) -> TextColor {
        TextColor::from_rgb(self.packed_color())
    }

    fn set_color_from_atlas(&self, rgb: [u8; 3]) {
        ENUM_COLOR_ATLAS[*self as usize]
            .store(pack_opaque_argb(rgb[0], rgb[1], rgb[2]), Ordering::Relaxed);
    }
}

impl HasTranslationKey for EnumColor {
    fn translation_key(&self) -> &str {
        self.color_translation_key()
    }
}

impl Serialize for EnumColor {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.registry_prefix())
    }
}

impl<'de> Deserialize<'de> for EnumColor {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::from_serialized_name(&s)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown EnumColor: {s:?}")))
    }
}

/// 18-element collection indexed by [`EnumColor`] (and the 16 vanilla [`DyeColor`]s),
/// matching `mekanism.api.text.EnumColorCollection`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnumColorCollection<T> {
    pub white: T,
    pub orange: T,
    /// Corresponds to vanilla `DyeColor::Magenta`.
    pub pink: T,
    /// Corresponds to vanilla `DyeColor::LightBlue`.
    pub indigo: T,
    pub yellow: T,
    /// Corresponds to vanilla `DyeColor::Lime`.
    pub bright_green: T,
    /// Corresponds to vanilla `DyeColor::Pink`.
    pub bright_pink: T,
    /// Corresponds to vanilla `DyeColor::Gray`.
    pub dark_gray: T,
    /// Corresponds to vanilla `DyeColor::LightGray`.
    pub gray: T,
    /// Corresponds to vanilla `DyeColor::Cyan`.
    pub dark_aqua: T,
    pub purple: T,
    /// Corresponds to vanilla `DyeColor::Blue`.
    pub dark_blue: T,
    pub brown: T,
    /// Corresponds to vanilla `DyeColor::Green`.
    pub dark_green: T,
    pub red: T,
    pub black: T,
    pub dark_red: T,
    pub aqua: T,
}

impl EnumColorCollection<EnumColor> {
    /// Collection holding every [`EnumColor`] in its matching slot.
    pub const VALUES: Self = Self {
        white: EnumColor::White,
        orange: EnumColor::Orange,
        pink: EnumColor::Pink,
        indigo: EnumColor::Indigo,
        yellow: EnumColor::Yellow,
        bright_green: EnumColor::BrightGreen,
        bright_pink: EnumColor::BrightPink,
        dark_gray: EnumColor::DarkGray,
        gray: EnumColor::Gray,
        dark_aqua: EnumColor::DarkAqua,
        purple: EnumColor::Purple,
        dark_blue: EnumColor::DarkBlue,
        brown: EnumColor::Brown,
        dark_green: EnumColor::DarkGreen,
        red: EnumColor::Red,
        black: EnumColor::Black,
        dark_red: EnumColor::DarkRed,
        aqua: EnumColor::Aqua,
    };
}

impl EnumColorCollection<&'static str> {
    /// Collection holding every color's registry prefix (`EnumColorCollection.NAMES`).
    pub const NAMES: Self = Self {
        white: EnumColor::White.registry_prefix(),
        orange: EnumColor::Orange.registry_prefix(),
        pink: EnumColor::Pink.registry_prefix(),
        indigo: EnumColor::Indigo.registry_prefix(),
        yellow: EnumColor::Yellow.registry_prefix(),
        bright_green: EnumColor::BrightGreen.registry_prefix(),
        bright_pink: EnumColor::BrightPink.registry_prefix(),
        dark_gray: EnumColor::DarkGray.registry_prefix(),
        gray: EnumColor::Gray.registry_prefix(),
        dark_aqua: EnumColor::DarkAqua.registry_prefix(),
        purple: EnumColor::Purple.registry_prefix(),
        dark_blue: EnumColor::DarkBlue.registry_prefix(),
        brown: EnumColor::Brown.registry_prefix(),
        dark_green: EnumColor::DarkGreen.registry_prefix(),
        red: EnumColor::Red.registry_prefix(),
        black: EnumColor::Black.registry_prefix(),
        dark_red: EnumColor::DarkRed.registry_prefix(),
        aqua: EnumColor::Aqua.registry_prefix(),
    };
}

impl<T: Clone> EnumColorCollection<T> {
    /// Fills all 18 slots with clones of `value`.
    pub fn create(value: T) -> Self {
        Self {
            white: value.clone(),
            orange: value.clone(),
            pink: value.clone(),
            indigo: value.clone(),
            yellow: value.clone(),
            bright_green: value.clone(),
            bright_pink: value.clone(),
            dark_gray: value.clone(),
            gray: value.clone(),
            dark_aqua: value.clone(),
            purple: value.clone(),
            dark_blue: value.clone(),
            brown: value.clone(),
            dark_green: value.clone(),
            red: value.clone(),
            black: value.clone(),
            dark_red: value.clone(),
            aqua: value,
        }
    }
}

impl<T> EnumColorCollection<T> {
    /// Prefixes every ID string with `<registry_prefix>_`.
    pub fn prefix_with_color<S: AsRef<str>>(
        ids: &EnumColorCollection<S>,
    ) -> EnumColorCollection<String> {
        EnumColorCollection::zip_map_ref(&EnumColorCollection::NAMES, ids, |color, id| {
            format!("{color}_{}", id.as_ref())
        })
    }

    /// Returns all 18 entries as a fixed-order array of references.
    pub fn as_array(&self) -> [&T; 18] {
        [
            &self.white,
            &self.orange,
            &self.pink,
            &self.indigo,
            &self.yellow,
            &self.bright_green,
            &self.bright_pink,
            &self.dark_gray,
            &self.gray,
            &self.dark_aqua,
            &self.purple,
            &self.dark_blue,
            &self.brown,
            &self.dark_green,
            &self.red,
            &self.black,
            &self.dark_red,
            &self.aqua,
        ]
    }

    /// Returns all 18 entries as a `Vec` in collection order.
    pub fn as_list(&self) -> Vec<&T> {
        self.as_array().into_iter().collect()
    }

    /// Calls `f` for each of the 18 entries in collection order.
    pub fn for_each(&self, mut f: impl FnMut(&T)) {
        for item in self.as_array() {
            f(item);
        }
    }

    /// Looks up the entry for `color`.
    pub fn pick(&self, color: EnumColor) -> &T {
        match color {
            EnumColor::White => &self.white,
            EnumColor::Orange => &self.orange,
            EnumColor::Pink => &self.pink,
            EnumColor::Indigo => &self.indigo,
            EnumColor::Yellow => &self.yellow,
            EnumColor::BrightGreen => &self.bright_green,
            EnumColor::BrightPink => &self.bright_pink,
            EnumColor::DarkGray => &self.dark_gray,
            EnumColor::Gray => &self.gray,
            EnumColor::DarkAqua => &self.dark_aqua,
            EnumColor::Purple => &self.purple,
            EnumColor::DarkBlue => &self.dark_blue,
            EnumColor::Brown => &self.brown,
            EnumColor::DarkGreen => &self.dark_green,
            EnumColor::Red => &self.red,
            EnumColor::Black => &self.black,
            EnumColor::DarkRed => &self.dark_red,
            EnumColor::Aqua => &self.aqua,
        }
    }

    /// Looks up the entry for a vanilla [`DyeColor`].
    pub fn pick_dye(&self, color: DyeColor) -> &T {
        match color {
            DyeColor::White => &self.white,
            DyeColor::Orange => &self.orange,
            DyeColor::Magenta => &self.pink,
            DyeColor::LightBlue => &self.indigo,
            DyeColor::Yellow => &self.yellow,
            DyeColor::Lime => &self.bright_green,
            DyeColor::Pink => &self.bright_pink,
            DyeColor::Gray => &self.dark_gray,
            DyeColor::LightGray => &self.gray,
            DyeColor::Cyan => &self.dark_aqua,
            DyeColor::Purple => &self.purple,
            DyeColor::Blue => &self.dark_blue,
            DyeColor::Brown => &self.brown,
            DyeColor::Green => &self.dark_green,
            DyeColor::Red => &self.red,
            DyeColor::Black => &self.black,
        }
    }

    /// Maps every entry by value.
    pub fn map<U>(self, mut f: impl FnMut(T) -> U) -> EnumColorCollection<U> {
        EnumColorCollection {
            white: f(self.white),
            orange: f(self.orange),
            pink: f(self.pink),
            indigo: f(self.indigo),
            yellow: f(self.yellow),
            bright_green: f(self.bright_green),
            bright_pink: f(self.bright_pink),
            dark_gray: f(self.dark_gray),
            gray: f(self.gray),
            dark_aqua: f(self.dark_aqua),
            purple: f(self.purple),
            dark_blue: f(self.dark_blue),
            brown: f(self.brown),
            dark_green: f(self.dark_green),
            red: f(self.red),
            black: f(self.black),
            dark_red: f(self.dark_red),
            aqua: f(self.aqua),
        }
    }

    /// Maps every entry by reference.
    pub fn map_ref<U>(&self, mut f: impl FnMut(&T) -> U) -> EnumColorCollection<U> {
        EnumColorCollection {
            white: f(&self.white),
            orange: f(&self.orange),
            pink: f(&self.pink),
            indigo: f(&self.indigo),
            yellow: f(&self.yellow),
            bright_green: f(&self.bright_green),
            bright_pink: f(&self.bright_pink),
            dark_gray: f(&self.dark_gray),
            gray: f(&self.gray),
            dark_aqua: f(&self.dark_aqua),
            purple: f(&self.purple),
            dark_blue: f(&self.dark_blue),
            brown: f(&self.brown),
            dark_green: f(&self.dark_green),
            red: f(&self.red),
            black: f(&self.black),
            dark_red: f(&self.dark_red),
            aqua: f(&self.aqua),
        }
    }

    /// Invokes `consumer` with corresponding entries from `first` and `second`.
    pub fn zip_apply<U>(
        first: &EnumColorCollection<T>,
        second: &EnumColorCollection<U>,
        mut consumer: impl FnMut(&T, &U),
    ) {
        consumer(&first.white, &second.white);
        consumer(&first.orange, &second.orange);
        consumer(&first.pink, &second.pink);
        consumer(&first.indigo, &second.indigo);
        consumer(&first.yellow, &second.yellow);
        consumer(&first.bright_green, &second.bright_green);
        consumer(&first.bright_pink, &second.bright_pink);
        consumer(&first.dark_gray, &second.dark_gray);
        consumer(&first.gray, &second.gray);
        consumer(&first.dark_aqua, &second.dark_aqua);
        consumer(&first.purple, &second.purple);
        consumer(&first.dark_blue, &second.dark_blue);
        consumer(&first.brown, &second.brown);
        consumer(&first.dark_green, &second.dark_green);
        consumer(&first.red, &second.red);
        consumer(&first.black, &second.black);
        consumer(&first.dark_red, &second.dark_red);
        consumer(&first.aqua, &second.aqua);
    }

    /// Combines corresponding entries from `first` and `second` by reference.
    pub fn zip_map_ref<U, R>(
        first: &EnumColorCollection<T>,
        second: &EnumColorCollection<U>,
        mut op: impl FnMut(&T, &U) -> R,
    ) -> EnumColorCollection<R> {
        EnumColorCollection {
            white: op(&first.white, &second.white),
            orange: op(&first.orange, &second.orange),
            pink: op(&first.pink, &second.pink),
            indigo: op(&first.indigo, &second.indigo),
            yellow: op(&first.yellow, &second.yellow),
            bright_green: op(&first.bright_green, &second.bright_green),
            bright_pink: op(&first.bright_pink, &second.bright_pink),
            dark_gray: op(&first.dark_gray, &second.dark_gray),
            gray: op(&first.gray, &second.gray),
            dark_aqua: op(&first.dark_aqua, &second.dark_aqua),
            purple: op(&first.purple, &second.purple),
            dark_blue: op(&first.dark_blue, &second.dark_blue),
            brown: op(&first.brown, &second.brown),
            dark_green: op(&first.dark_green, &second.dark_green),
            red: op(&first.red, &second.red),
            black: op(&first.black, &second.black),
            dark_red: op(&first.dark_red, &second.dark_red),
            aqua: op(&first.aqua, &second.aqua),
        }
    }
}

/// Trait for objects providing a translation key (`IHasTranslationKey`).
pub trait HasTranslationKey {
    /// Returns the translation key for this object.
    fn translation_key(&self) -> &str;

    /// Returns a translatable [`Text`] component for this object's key.
    fn translated_name(&self) -> Text {
        translate(self.translation_key())
    }
}

/// Trait for objects providing a [`Text`] component (`IHasTextComponent`).
pub trait HasTextComponent {
    /// Returns the [`Text`] component representing this object.
    fn text_component(&self) -> Text;
}

/// Helper trait for creating formatted translations (`ILangEntry`).
pub trait LangEntry: HasTranslationKey {
    /// Translates this entry without arguments.
    fn translate(&self) -> Text {
        translate(self.translation_key())
    }

    /// Translates this entry using [`smart_translate`].
    fn translate_args(&self, args: &[TextArg]) -> Text {
        smart_translate(self.translation_key(), args)
    }

    /// Translates this entry colored with `color`.
    fn translate_colored(&self, color: EnumColor) -> Text {
        self.translate_text_color(color.text_color())
    }

    /// Translates this entry with arguments, colored with `color`.
    fn translate_colored_args(&self, color: EnumColor, args: &[TextArg]) -> Text {
        self.translate_text_color_args(color.text_color(), args)
    }

    /// Translates this entry colored with `color`.
    fn translate_text_color(&self, color: TextColor) -> Text {
        build(&[TextArg::TextColor(color), TextArg::from(self.translate())])
    }

    /// Translates this entry with arguments, colored with `color`.
    fn translate_text_color_args(&self, color: TextColor, args: &[TextArg]) -> Text {
        build(&[
            TextArg::TextColor(color),
            TextArg::from(self.translate_args(args)),
        ])
    }
}

/// Formatting helpers for API-defined tooltips (`ITooltipHelper`).
pub trait TooltipHelper: Send + Sync {
    fn get_energy_per_mb_display_short(&self, energy: i64, full_energy_display: bool) -> Text;
    fn get_radioactivity_display_short(&self, radioactivity: f64) -> Text;
    fn get_temperature_display_short(&self, temperature: f64) -> Text;
    fn get_formatted_number(&self, number: i64) -> String;
    fn get_percent(&self, ratio: f64) -> Text;
    fn get_energy_display(&self, energy: i64, per_tick: bool, full_energy_display: bool) -> Text;
    fn get_fluid_display(&self, mb: i64, per_tick: bool) -> Text;
}

/// Typed argument for [`build`] and [`smart_translate`] (replaces Java's `Object...` varargs).
#[derive(Clone, Debug, PartialEq)]
pub enum TextArg {
    /// Represents a Java `null` argument (skipped in [`build`], literal `"null"` in [`smart_translate`]).
    Null,
    /// Applies an [`EnumColor`] style (or renders its name in [`smart_translate`] if color is already set or trailing).
    EnumColor(EnumColor),
    /// Applies a [`TextColor`] style.
    TextColor(TextColor),
    /// Applies a [`ChatFormatting`] style.
    Formatting(ChatFormatting),
    /// Applies a [`TextClick`] event.
    Click(TextClick),
    /// Applies a [`TextHover`] event.
    Hover(TextHover),
    /// Pre-built [`Text`] component.
    Text(Box<Text>),
    /// Translation key (equivalent to `IHasTranslationKey`).
    TranslationKey(String),
    /// Translates a [`Direction`] via [`ApiLang`].
    Direction(Direction),
    /// Translates a `bool` via [`ApiLang::TrueLower`] / [`ApiLang::FalseLower`].
    Bool(bool),
    /// Plain string (cleaned of non-breaking spaces).
    Str(String),
}

impl From<EnumColor> for TextArg {
    fn from(value: EnumColor) -> Self {
        Self::EnumColor(value)
    }
}

impl From<TextColor> for TextArg {
    fn from(value: TextColor) -> Self {
        Self::TextColor(value)
    }
}

impl From<ChatFormatting> for TextArg {
    fn from(value: ChatFormatting) -> Self {
        Self::Formatting(value)
    }
}

impl From<TextClick> for TextArg {
    fn from(value: TextClick) -> Self {
        Self::Click(value)
    }
}

impl From<TextHover> for TextArg {
    fn from(value: TextHover) -> Self {
        Self::Hover(value)
    }
}

impl From<Text> for TextArg {
    fn from(value: Text) -> Self {
        Self::Text(Box::new(value))
    }
}

impl From<ApiLang> for TextArg {
    fn from(value: ApiLang) -> Self {
        Self::TranslationKey(value.key().to_owned())
    }
}

impl From<Direction> for TextArg {
    fn from(value: Direction) -> Self {
        Self::Direction(value)
    }
}

impl From<bool> for TextArg {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<&str> for TextArg {
    fn from(value: &str) -> Self {
        Self::Str(value.to_owned())
    }
}

impl From<String> for TextArg {
    fn from(value: String) -> Self {
        Self::Str(value)
    }
}

impl From<i32> for TextArg {
    fn from(value: i32) -> Self {
        Self::Str(value.to_string())
    }
}

impl From<i64> for TextArg {
    fn from(value: i64) -> Self {
        Self::Str(value.to_string())
    }
}

impl From<u32> for TextArg {
    fn from(value: u32) -> Self {
        Self::Str(value.to_string())
    }
}

impl From<u64> for TextArg {
    fn from(value: u64) -> Self {
        Self::Str(value.to_string())
    }
}

impl From<usize> for TextArg {
    fn from(value: usize) -> Self {
        Self::Str(value.to_string())
    }
}

impl From<f64> for TextArg {
    fn from(value: f64) -> Self {
        Self::Str(value.to_string())
    }
}

impl<T: Into<TextArg>> From<Option<T>> for TextArg {
    fn from(value: Option<T>) -> Self {
        match value {
            Some(v) => v.into(),
            None => Self::Null,
        }
    }
}

/// Replaces non-breaking spaces (`\u{00A0}`) and narrow non-breaking spaces (`\u{202F}`) with ASCII space.
pub fn clean_string(input: &str) -> String {
    input.replace(['\u{00A0}', '\u{202F}'], " ")
}

/// Builds a literal [`Text`] component after cleaning non-breaking spaces (`TextComponentUtil.getString`).
pub fn get_string(input: &str) -> Text {
    if input.is_empty() {
        Text::literal("")
    } else {
        Text::literal(clean_string(input))
    }
}

/// Applies an RGB color to a [`Text`] component (`TextComponentUtil.color`).
pub fn color(mut component: Text, rgb: u32) -> Text {
    component.style.color = Some(TextColor::from_rgb(rgb).to_hex_string());
    component
}

/// Creates a translatable [`Text`] component with no arguments (`TextComponentUtil.translate`).
pub fn translate(key: &str) -> Text {
    Text::translate(key, Vec::new())
}

/// Creates a translatable [`Text`] component with pre-built [`Text`] arguments.
pub fn translate_args(key: &str, args: Vec<Text>) -> Text {
    Text::translate(key, args)
}

fn is_style_empty(style: &TextStyle) -> bool {
    style.color.is_none()
        && style.shadow_color.is_none()
        && style.bold.is_none()
        && style.italic.is_none()
        && style.underlined.is_none()
        && style.strikethrough.is_none()
        && style.obfuscated.is_none()
        && style.click.is_none()
        && style.hover.is_none()
        && style.insertion.is_none()
        && style.font.is_none()
}

fn has_style_type(style: &TextStyle, formatting: ChatFormatting) -> bool {
    match formatting {
        ChatFormatting::Obfuscated => style.obfuscated.unwrap_or(false),
        ChatFormatting::Bold => style.bold.unwrap_or(false),
        ChatFormatting::Strikethrough => style.strikethrough.unwrap_or(false),
        ChatFormatting::Underline => style.underlined.unwrap_or(false),
        ChatFormatting::Italic => style.italic.unwrap_or(false),
        ChatFormatting::Reset => is_style_empty(style),
        _ => style.color.is_some(),
    }
}

fn translated_bool(b: bool) -> Text {
    (if b {
        ApiLang::TrueLower
    } else {
        ApiLang::FalseLower
    })
    .translate()
}

fn translated_direction(dir: Direction) -> Text {
    ApiLang::from_direction(dir).translate()
}

/// Builds a [`Text`] component by combining styled parts (`TextComponentUtil.build`).
///
/// Style arguments (`EnumColor`, `TextColor`, `Formatting`, `Click`, `Hover`) accumulate and apply
/// to the next content argument, then reset. `Null` arguments and trailing styles are ignored.
pub fn build(parts: &[TextArg]) -> Text {
    let mut result: Option<Text> = None;
    let mut cached_style = TextStyle::default();

    for part in parts {
        let current = match part {
            TextArg::Null => continue,
            TextArg::EnumColor(c) => {
                cached_style.color = Some(c.text_color().to_hex_string());
                continue;
            }
            TextArg::TextColor(c) => {
                cached_style.color = Some(c.to_hex_string());
                continue;
            }
            TextArg::Formatting(fmt) => {
                fmt.apply_to(&mut cached_style);
                continue;
            }
            TextArg::Click(click) => {
                cached_style.click = Some(click.clone());
                continue;
            }
            TextArg::Hover(hover) => {
                cached_style.hover = Some(hover.clone());
                continue;
            }
            TextArg::Text(t) => t.as_ref().clone(),
            TextArg::TranslationKey(k) => translate(k),
            TextArg::Direction(d) => translated_direction(*d),
            TextArg::Bool(b) => translated_bool(*b),
            TextArg::Str(s) => get_string(s),
        };

        let styled = if !is_style_empty(&cached_style) {
            let style = std::mem::take(&mut cached_style);
            current.with_style(style)
        } else {
            current
        };

        result = Some(match result {
            None => styled,
            Some(acc) => acc.append(styled),
        });
    }

    result.unwrap_or_else(|| Text::literal(""))
}

/// Smarter translation helper that handles inline styling, `EnumColor` names, directions,
/// booleans, and non-breaking space cleanup (`TextComponentUtil.smartTranslate`).
pub fn smart_translate(key: &str, parts: &[TextArg]) -> Text {
    if parts.is_empty() {
        return translate(key);
    }

    let mut args = Vec::with_capacity(parts.len());
    let mut cached_style = TextStyle::default();

    for part in parts {
        let current = match part {
            TextArg::Null => {
                args.push(get_string("null"));
                cached_style = TextStyle::default();
                continue;
            }
            TextArg::Text(t) => t.as_ref().clone(),
            TextArg::EnumColor(c) if cached_style.color.is_none() => {
                cached_style.color = Some(c.text_color().to_hex_string());
                continue;
            }
            TextArg::EnumColor(c) => {
                // Color already set in cached style: emit the EnumColor's translated name.
                c.name()
            }
            TextArg::TranslationKey(k) => translate(k),
            TextArg::Direction(d) => translated_direction(*d),
            TextArg::Bool(b) => translated_bool(*b),
            TextArg::TextColor(c) if cached_style.color.is_none() => {
                cached_style.color = Some(c.to_hex_string());
                continue;
            }
            TextArg::TextColor(c) => get_string(&c.to_hex_string()),
            TextArg::Formatting(fmt) if !has_style_type(&cached_style, *fmt) => {
                fmt.apply_to(&mut cached_style);
                continue;
            }
            TextArg::Formatting(fmt) => get_string(fmt.name()),
            TextArg::Click(click) if cached_style.click.is_none() => {
                cached_style.click = Some(click.clone());
                continue;
            }
            TextArg::Click(click) => get_string(&format!("{click:?}")),
            TextArg::Hover(hover) if cached_style.hover.is_none() => {
                cached_style.hover = Some(hover.clone());
                continue;
            }
            TextArg::Hover(hover) => get_string(&format!("{hover:?}")),
            TextArg::Str(s) => get_string(s),
        };

        if !is_style_empty(&cached_style) {
            let style = std::mem::take(&mut cached_style);
            args.push(current.with_style(style));
        } else {
            args.push(current);
        }
    }

    if !is_style_empty(&cached_style)
        && let Some(last) = parts.last()
    {
        match last {
            TextArg::Null => args.push(get_string("null")),
            TextArg::EnumColor(c) => args.push(c.name()),
            TextArg::TextColor(c) => args.push(get_string(&c.to_hex_string())),
            TextArg::Formatting(fmt) => args.push(get_string(fmt.name())),
            TextArg::Text(t) => args.push(t.as_ref().clone()),
            TextArg::Str(s) => args.push(get_string(s)),
            TextArg::TranslationKey(k) => args.push(translate(k)),
            TextArg::Direction(d) => args.push(translated_direction(*d)),
            TextArg::Bool(b) => args.push(translated_bool(*b)),
            TextArg::Click(click) => args.push(get_string(&format!("{click:?}"))),
            TextArg::Hover(hover) => args.push(get_string(&format!("{hover:?}"))),
        }
    }

    translate_args(key, args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::text::TextContent;

    #[test]
    fn enum_color_values_and_serialization() {
        EnumColor::reset_atlas_colors();
        assert_eq!(EnumColor::ALL.len(), 18);
        assert_eq!(EnumColor::Black.packed_color(), 0xFF40_4040);
        assert_eq!(EnumColor::DarkBlue.registry_prefix(), "blue");
        assert_eq!(EnumColor::DarkBlue.english_name(), "Blue");
        assert_eq!(EnumColor::DarkBlue.translation_key(), "color.mekanism.blue");
        assert_eq!(EnumColor::DarkBlue.dye_color(), Some(DyeColor::Blue));
        assert_eq!(EnumColor::DarkBlue.map_color_id(), 25);

        assert_eq!(EnumColor::DarkRed.dye_color(), None);
        assert_eq!(EnumColor::DarkRed.map_color_id(), 35);
        assert_eq!(EnumColor::Aqua.dye_color(), None);
        assert_eq!(EnumColor::Aqua.map_color_id(), 17);

        // Out-of-bounds falls back to index 0 (Black)
        assert_eq!(EnumColor::by_id(99), EnumColor::Black);
        assert_eq!(EnumColor::BrightPink.next(), EnumColor::Black);
        assert_eq!(EnumColor::Black.previous(), EnumColor::BrightPink);

        for c in EnumColor::ALL {
            let json = serde_json::to_string(&c).unwrap();
            assert_eq!(json, format!("\"{}\"", c.registry_prefix()));
            let roundtrip: EnumColor = serde_json::from_str(&json).unwrap();
            assert_eq!(roundtrip, c);
        }
    }

    #[test]
    fn enum_color_collection_dye_mapping_and_prefixing() {
        let values = EnumColorCollection::VALUES;
        assert_eq!(*values.pick_dye(DyeColor::Magenta), EnumColor::Pink);
        assert_eq!(*values.pick_dye(DyeColor::LightBlue), EnumColor::Indigo);
        assert_eq!(*values.pick_dye(DyeColor::Lime), EnumColor::BrightGreen);
        assert_eq!(*values.pick_dye(DyeColor::Pink), EnumColor::BrightPink);
        assert_eq!(*values.pick_dye(DyeColor::Gray), EnumColor::DarkGray);
        assert_eq!(*values.pick_dye(DyeColor::LightGray), EnumColor::Gray);
        assert_eq!(*values.pick_dye(DyeColor::Cyan), EnumColor::DarkAqua);
        assert_eq!(*values.pick_dye(DyeColor::Blue), EnumColor::DarkBlue);
        assert_eq!(*values.pick_dye(DyeColor::Green), EnumColor::DarkGreen);

        let suffixed = EnumColorCollection::<&str>::prefix_with_color(
            &EnumColorCollection::create("plastic_block"),
        );
        assert_eq!(suffixed.pink, "magenta_plastic_block");
        assert_eq!(suffixed.aqua, "aqua_plastic_block");
        assert_eq!(suffixed.as_list().len(), 18);
    }

    #[test]
    fn text_component_util_build_and_smart_translate() {
        EnumColor::reset_atlas_colors();
        assert_eq!(clean_string("1\u{00A0}000\u{202F}FE"), "1 000 FE");

        let built = build(&[
            TextArg::EnumColor(EnumColor::Red),
            TextArg::from("hello"),
            TextArg::Null,
            TextArg::from(" world"),
            TextArg::EnumColor(EnumColor::White), // trailing style ignored
        ]);
        assert_eq!(built.content, TextContent::Literal("hello".to_owned()));
        assert_eq!(built.style.color.as_deref(), Some("#FF383C"));
        assert_eq!(built.children.len(), 1);
        assert_eq!(
            built.children[0].content,
            TextContent::Literal(" world".to_owned())
        );
        assert_eq!(built.children[0].style.color, None);

        // Two consecutive EnumColors in smart_translate: first colors the second's translated name.
        let smart = smart_translate(
            "test.key",
            &[
                TextArg::EnumColor(EnumColor::Yellow),
                TextArg::EnumColor(EnumColor::DarkBlue),
                TextArg::Direction(Direction::North),
                TextArg::Bool(true),
            ],
        );
        match &smart.content {
            TextContent::Translatable { key, arguments, .. } => {
                assert_eq!(key.as_str(), "test.key");
                assert_eq!(arguments.len(), 3);
                assert_eq!(arguments[0].style.color.as_deref(), Some("#FFDD4F"));
                assert_eq!(
                    arguments[0].content,
                    TextContent::Translatable {
                        key: "color.mekanism.blue".to_owned(),
                        fallback: None,
                        arguments: Vec::new(),
                    }
                );
                assert_eq!(
                    arguments[1].content,
                    TextContent::Translatable {
                        key: "direction.mekanism.north".to_owned(),
                        fallback: None,
                        arguments: Vec::new(),
                    }
                );
                assert_eq!(
                    arguments[2].content,
                    TextContent::Translatable {
                        key: "gui.mekanism.true_lower".to_owned(),
                        fallback: None,
                        arguments: Vec::new(),
                    }
                );
            }
            other => panic!("expected Translatable, got {other:?}"),
        }
    }

    #[test]
    fn text_color_parses_hex_and_named() {
        assert_eq!(
            TextColor::parse("#5FFFB8"),
            Some(TextColor::from_rgb(0x5FFFB8))
        );
        assert_eq!(
            TextColor::parse("dark_red"),
            Some(TextColor::from_rgb(0xAA0000))
        );
        assert_eq!(TextColor::parse("bold"), None);
        assert_eq!(TextColor::parse("#12345"), None);
    }
}
