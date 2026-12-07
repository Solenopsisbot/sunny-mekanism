// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Immutable module configuration values, codecs, and mode icons (`mekanism.api.gear.config`).

use crate::serialization_constants;
use crate::text::HasTextComponent;
use mod_api::{Identifier, JavaString, Tag};
use serde_json::{Map, Value};
use std::any::Any;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

/// Config name for whether a module is enabled (`ModuleConfig.ENABLED_KEY`).
pub const ENABLED_KEY: &str = "mekanism:enabled";

/// Config name for whether a module handles mode changes (`ModuleConfig.HANDLES_MODE_CHANGE_KEY`).
pub const HANDLES_MODE_CHANGE_KEY: &str = "mekanism:handle_mode_change";

/// Config name for whether a module renders on the HUD (`ModuleConfig.RENDER_HUD_KEY`).
pub const RENDER_HUD_KEY: &str = "mekanism:render_hud";

/// Parses [`ENABLED_KEY`] into an [`Identifier`].
pub fn enabled_key() -> Identifier {
    Identifier::parse(ENABLED_KEY).expect("enabled config key must be a valid Identifier")
}

/// Parses [`HANDLES_MODE_CHANGE_KEY`] into an [`Identifier`].
pub fn handles_mode_change_key() -> Identifier {
    Identifier::parse(HANDLES_MODE_CHANGE_KEY)
        .expect("handle_mode_change config key must be a valid Identifier")
}

/// Parses [`RENDER_HUD_KEY`] into an [`Identifier`].
pub fn render_hud_key() -> Identifier {
    Identifier::parse(RENDER_HUD_KEY).expect("render_hud config key must be a valid Identifier")
}

/// Option displayed with a 16×16 mode icon in the Module Tweaker (`mekanism.api.gear.config.IHasModeIcon`).
pub trait HasModeIcon: HasTextComponent {
    /// Asset identifier of the mode icon sprite.
    fn mode_icon(&self) -> Identifier;
}

/// Errors produced when validating or (de)serializing module configs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModuleConfigError {
    /// `selectable_count` was zero.
    ZeroSelectableCount,
    /// `selectable_count` exceeded the enum's variant count.
    SelectableCountExceedsTotal { selectable: usize, total: usize },
    /// Enum value or index was outside `0..selectable_count`.
    ValueOutOfRange { index: usize, selectable: usize },
    /// Duplicate config option name within a module's config list.
    DuplicateConfigName(Identifier),
    /// Installed count was outside the module declaration's supported range.
    InvalidInstallCount { installed: u32, maximum: usize },
    /// A behaviour requested a config absent from its declaration or installed data.
    MissingConfig(Identifier),
    /// Encoded list length did not match codec list length.
    ConfigLengthMismatch { expected: usize, actual: usize },
    /// Config runtime type did not match the expected codec.
    TypeMismatch { expected: &'static str },
    /// Missing or malformed JSON/NBT config payload.
    InvalidData(String),
}

impl fmt::Display for ModuleConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroSelectableCount => f.write_str(
                "Invalid selectableCount, there must be at least one element that is selectable.",
            ),
            Self::SelectableCountExceedsTotal { selectable, total } => write!(
                f,
                "Selectable count ({selectable}) is larger than the number of elements ({total})"
            ),
            Self::ValueOutOfRange { index, selectable } => write!(
                f,
                "Invalid value index {index}, it is out of range of the {selectable} selectable values."
            ),
            Self::InvalidInstallCount { installed, maximum } => {
                write!(f, "Installed count {installed} is outside 1..={maximum}")
            }
            Self::MissingConfig(name) => write!(f, "Missing required module config {name}"),
            Self::DuplicateConfigName(name) => write!(f, "Duplicate module config name {name}"),
            Self::ConfigLengthMismatch { expected, actual } => write!(
                f,
                "List length: {actual}, does not match the number of codecs we have: {expected}"
            ),
            Self::TypeMismatch { expected } => {
                write!(f, "Expected module config of type {expected}")
            }
            Self::InvalidData(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for ModuleConfigError {}

/// Object-safe base trait for immutable module config options (`mekanism.api.gear.config.ModuleConfig`).
pub trait AnyModuleConfig: Any + Send + Sync {
    /// Unique namespaced name of this config option.
    fn name(&self) -> &Identifier;

    /// Returns `true` if this config is conditionally disabled and should be hidden in the Module Tweaker.
    fn is_config_disabled(&self) -> bool {
        false
    }

    /// Upcasts to [`Any`] for typed downcasting.
    fn as_any(&self) -> &dyn Any;

    /// Clones this config into a boxed trait object.
    fn clone_box(&self) -> Box<dyn AnyModuleConfig>;

    /// Dynamic equality check matching Java's `ModuleConfig#equals`.
    fn eq_any(&self, other: &dyn AnyModuleConfig) -> bool;

    /// Encodes this config as `{ "name": "<id>", "value": ... }` JSON.
    fn to_json(&self) -> Value;

    /// Encodes this config as `{ name: "<id>", value: ... }` NBT compound tag.
    fn to_tag(&self) -> Tag;

    /// Decodes a config value from its own stream form (`ModuleConfig#namedStreamCodec`).
    ///
    /// Java's codec takes the config's name as an argument and never sends it
    /// (`PacketUpdateModuleSettings.java:64-82`), so `bytes` is the value alone and the rebuilt
    /// config takes this config's name and bounds. A config type without a named stream codec
    /// refuses the bytes rather than guessing a shape.
    fn decode_named(&self, _bytes: &[u8]) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError> {
        Err(ModuleConfigError::InvalidData(String::from(
            "no named stream codec",
        )))
    }
}

impl Clone for Box<dyn AnyModuleConfig> {
    fn clone(&self) -> Self {
        self.clone_box()
    }
}

impl PartialEq for dyn AnyModuleConfig {
    fn eq(&self, other: &Self) -> bool {
        self.eq_any(other)
    }
}

impl fmt::Debug for dyn AnyModuleConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModuleConfig")
            .field("name", self.name())
            .field("disabled", &self.is_config_disabled())
            .field("json", &self.to_json())
            .finish()
    }
}

/// Typed extension of [`AnyModuleConfig`] providing typed value read and immutable replacement.
pub trait ModuleConfig: AnyModuleConfig {
    /// Underlying value type stored in this config option.
    type Data;

    /// Returns the stored value.
    fn get(&self) -> Self::Data;

    /// Returns a new immutable config holding `value`, validating range/domain constraints.
    fn with(&self, value: Self::Data) -> Result<Self, ModuleConfigError>
    where
        Self: Sized;
}

/// Codec bridging a concrete [`AnyModuleConfig`] type with JSON and NBT serialization.
pub trait ModuleConfigCodec: Send + Sync {
    /// Encodes `config` into JSON.
    fn encode_json(&self, config: &dyn AnyModuleConfig) -> Result<Value, ModuleConfigError>;

    /// Decodes a config from JSON.
    fn decode_json(&self, value: &Value) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError>;

    /// Encodes `config` into an NBT [`Tag`].
    fn encode_tag(&self, config: &dyn AnyModuleConfig) -> Result<Tag, ModuleConfigError>;

    /// Decodes a config from an NBT [`Tag`].
    fn decode_tag(&self, tag: &Tag) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError>;
}

/// Immutable boolean module config (`mekanism.api.gear.config.ModuleBooleanConfig`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleBooleanConfig {
    name: Identifier,
    value: bool,
}

impl Hash for ModuleBooleanConfig {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.name.as_str().hash(state);
        self.value.hash(state);
    }
}

impl ModuleBooleanConfig {
    /// Creates a new boolean module config with `name` and `value`.
    pub fn create(name: Identifier, value: bool) -> Self {
        Self { name, value }
    }

    /// Returns the config's unique identifier.
    pub fn name(&self) -> &Identifier {
        &self.name
    }

    /// Returns the stored boolean value.
    pub const fn get(&self) -> bool {
        self.value
    }

    /// Returns a config with `value` (reusing the same fields when unchanged).
    pub fn with(&self, value: bool) -> Self {
        Self {
            name: self.name.clone(),
            value,
        }
    }

    /// Decodes from `{ "name": "<id>", "value": <bool> }` JSON.
    pub fn from_json(value: &Value) -> Result<Self, ModuleConfigError> {
        let obj = value
            .as_object()
            .ok_or_else(|| ModuleConfigError::InvalidData("expected config JSON object".into()))?;
        let name = decode_json_name(obj)?;
        let val = obj
            .get(serialization_constants::VALUE)
            .and_then(Value::as_bool)
            .ok_or_else(|| ModuleConfigError::InvalidData("missing boolean config value".into()))?;
        Ok(Self::create(name, val))
    }

    /// Decodes from `{ name: "<id>", value: <byte/bool> }` NBT tag.
    pub fn from_tag(tag: &Tag) -> Result<Self, ModuleConfigError> {
        let name = decode_tag_name(tag)?;
        let val = match tag.get(serialization_constants::VALUE) {
            Some(Tag::Byte(b)) => *b != 0,
            Some(Tag::Int(i)) => *i != 0,
            _ => {
                return Err(ModuleConfigError::InvalidData(
                    "missing boolean config value tag".into(),
                ));
            }
        };
        Ok(Self::create(name, val))
    }
}

impl AnyModuleConfig for ModuleBooleanConfig {
    fn name(&self) -> &Identifier {
        &self.name
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn clone_box(&self) -> Box<dyn AnyModuleConfig> {
        Box::new(self.clone())
    }

    fn eq_any(&self, other: &dyn AnyModuleConfig) -> bool {
        other
            .as_any()
            .downcast_ref::<Self>()
            .is_some_and(|o| o == self)
    }

    fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            serialization_constants::NAME.to_owned(),
            Value::String(self.name.to_string()),
        );
        map.insert(
            serialization_constants::VALUE.to_owned(),
            Value::Bool(self.value),
        );
        Value::Object(map)
    }

    fn to_tag(&self) -> Tag {
        Tag::compound([
            (
                serialization_constants::NAME,
                Tag::String(JavaString::from(self.name.as_str())),
            ),
            (
                serialization_constants::VALUE,
                Tag::Byte(if self.value { 1 } else { 0 }),
            ),
        ])
    }

    /// `ModuleBooleanConfig.java:44-47`: `namedStreamCodec` is `ByteBufCodecs.BOOL`, one byte.
    fn decode_named(&self, bytes: &[u8]) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError> {
        let mut reader = StreamReader::new(bytes);
        let value = reader.read_bool()?;
        Ok(Box::new(Self::create(self.name.clone(), value)))
    }
}

impl ModuleConfig for ModuleBooleanConfig {
    type Data = bool;

    fn get(&self) -> bool {
        self.value
    }

    fn with(&self, value: bool) -> Result<Self, ModuleConfigError> {
        Ok(Self::with(self, value))
    }
}

/// Codec for [`ModuleBooleanConfig`] (`ModuleBooleanConfig.CODEC`).
#[derive(Clone, Copy, Debug, Default)]
pub struct BooleanConfigCodec;

impl ModuleConfigCodec for BooleanConfigCodec {
    fn encode_json(&self, config: &dyn AnyModuleConfig) -> Result<Value, ModuleConfigError> {
        let cfg = config
            .as_any()
            .downcast_ref::<ModuleBooleanConfig>()
            .ok_or(ModuleConfigError::TypeMismatch {
                expected: "ModuleBooleanConfig",
            })?;
        Ok(cfg.to_json())
    }

    fn decode_json(&self, value: &Value) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError> {
        ModuleBooleanConfig::from_json(value).map(|c| Box::new(c) as Box<dyn AnyModuleConfig>)
    }

    fn encode_tag(&self, config: &dyn AnyModuleConfig) -> Result<Tag, ModuleConfigError> {
        let cfg = config
            .as_any()
            .downcast_ref::<ModuleBooleanConfig>()
            .ok_or(ModuleConfigError::TypeMismatch {
                expected: "ModuleBooleanConfig",
            })?;
        Ok(cfg.to_tag())
    }

    fn decode_tag(&self, tag: &Tag) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError> {
        ModuleBooleanConfig::from_tag(tag).map(|c| Box::new(c) as Box<dyn AnyModuleConfig>)
    }
}

/// Immutable ARGB/RGB color module config (`mekanism.api.gear.config.ModuleColorConfig`).
///
/// When `supports_alpha` is `false`, the alpha byte is locked to `0xFF` (`ARGB.opaque`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleColorConfig {
    name: Identifier,
    supports_alpha: bool,
    value: u32,
}

impl Hash for ModuleColorConfig {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.name.as_str().hash(state);
        self.supports_alpha.hash(state);
        self.value.hash(state);
    }
}

impl ModuleColorConfig {
    /// Default white color (`CommonColors.WHITE = 0xFFFFFFFF`).
    pub const WHITE: u32 = 0xFFFF_FFFF;

    /// Creates an ARGB color config defaulting to [`Self::WHITE`].
    pub fn argb_default(name: Identifier) -> Self {
        Self::argb(name, Self::WHITE)
    }

    /// Creates an ARGB color config supporting alpha.
    pub fn argb(name: Identifier, default_color: u32) -> Self {
        Self {
            name,
            supports_alpha: true,
            value: default_color,
        }
    }

    /// Creates an RGB color config (alpha locked to `0xFF`) defaulting to [`Self::WHITE`].
    pub fn rgb_default(name: Identifier) -> Self {
        Self::rgb(name, Self::WHITE)
    }

    /// Creates an RGB color config with alpha locked to `0xFF` (`ARGB.opaque`).
    pub fn rgb(name: Identifier, default_color: u32) -> Self {
        Self {
            name,
            supports_alpha: false,
            value: opaque(default_color),
        }
    }

    /// Returns the config's unique identifier.
    pub fn name(&self) -> &Identifier {
        &self.name
    }

    /// Returns `true` if alpha values are preserved rather than locked to `0xFF`.
    pub const fn supports_alpha(&self) -> bool {
        self.supports_alpha
    }

    /// Returns the stored packed ARGB color (`0xAARRGGBB`; alpha is `0xFF` when `!supports_alpha`).
    pub const fn get(&self) -> u32 {
        self.value
    }

    /// Returns the lower 24-bit RGB value (`value & 0x00FF_FFFF`, used by `RGB_STREAM_CODEC`).
    pub const fn rgb_value(&self) -> u32 {
        self.value & 0x00FF_FFFF
    }

    /// Returns a new color config with `value` sanitized for [`Self::supports_alpha`].
    pub fn with(&self, value: u32) -> Self {
        let sanitized = if self.supports_alpha {
            value
        } else {
            opaque(value)
        };
        Self {
            name: self.name.clone(),
            supports_alpha: self.supports_alpha,
            value: sanitized,
        }
    }

    /// Decodes an ARGB or RGB color config from JSON (accepting packed int, `#AARRGGBB`/`#RRGGBB`
    /// hex strings, or float channel arrays matching `ExtraCodecs.{ARGB,RGB}_COLOR_CODEC`).
    pub fn from_json(value: &Value, supports_alpha: bool) -> Result<Self, ModuleConfigError> {
        let obj = value
            .as_object()
            .ok_or_else(|| ModuleConfigError::InvalidData("expected config JSON object".into()))?;
        let name = decode_json_name(obj)?;
        let raw = obj
            .get(serialization_constants::VALUE)
            .ok_or_else(|| ModuleConfigError::InvalidData("missing color config value".into()))?;
        let color = decode_json_color(raw, supports_alpha)?;
        Ok(if supports_alpha {
            Self::argb(name, color)
        } else {
            Self::rgb(name, color)
        })
    }

    /// Decodes an ARGB or RGB color config from an NBT compound tag.
    pub fn from_tag(tag: &Tag, supports_alpha: bool) -> Result<Self, ModuleConfigError> {
        let name = decode_tag_name(tag)?;
        let color = match tag.get(serialization_constants::VALUE) {
            Some(Tag::Int(i)) => *i as u32,
            Some(Tag::String(s)) => parse_hex_color(&s.to_string_lossy(), supports_alpha)?,
            _ => {
                return Err(ModuleConfigError::InvalidData(
                    "missing color config value tag".into(),
                ));
            }
        };
        Ok(if supports_alpha {
            Self::argb(name, color)
        } else {
            Self::rgb(name, color)
        })
    }
}

impl AnyModuleConfig for ModuleColorConfig {
    fn name(&self) -> &Identifier {
        &self.name
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn clone_box(&self) -> Box<dyn AnyModuleConfig> {
        Box::new(self.clone())
    }

    fn eq_any(&self, other: &dyn AnyModuleConfig) -> bool {
        other
            .as_any()
            .downcast_ref::<Self>()
            .is_some_and(|o| o == self)
    }

    fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            serialization_constants::NAME.to_owned(),
            Value::String(self.name.to_string()),
        );
        // ExtraCodecs.ARGB_COLOR_CODEC / RGB_COLOR_CODEC serialize as signed 32-bit ints
        let encoded_int = if self.supports_alpha {
            self.value as i32
        } else {
            self.rgb_value() as i32
        };
        map.insert(
            serialization_constants::VALUE.to_owned(),
            Value::from(encoded_int),
        );
        Value::Object(map)
    }

    fn to_tag(&self) -> Tag {
        let encoded_int = if self.supports_alpha {
            self.value as i32
        } else {
            self.rgb_value() as i32
        };
        Tag::compound([
            (
                serialization_constants::NAME,
                Tag::String(JavaString::from(self.name.as_str())),
            ),
            (serialization_constants::VALUE, Tag::Int(encoded_int)),
        ])
    }

    /// `ModuleColorConfig.java:95-105`: an `INT` (four big-endian bytes) when the config keeps
    /// alpha, else a `VAR_INT` of the colour without it, which `rgb` makes opaque again.
    fn decode_named(&self, bytes: &[u8]) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError> {
        let mut reader = StreamReader::new(bytes);
        let value = if self.supports_alpha {
            reader.read_int()? as u32
        } else {
            reader.read_var_int()? as u32
        };
        Ok(Box::new(if self.supports_alpha {
            Self::argb(self.name.clone(), value)
        } else {
            Self::rgb(self.name.clone(), value)
        }))
    }
}

impl ModuleConfig for ModuleColorConfig {
    type Data = u32;

    fn get(&self) -> u32 {
        self.value
    }

    fn with(&self, value: u32) -> Result<Self, ModuleConfigError> {
        Ok(Self::with(self, value))
    }
}

/// Codec for [`ModuleColorConfig`] (`ModuleColorConfig.ARGB_CODEC` / `RGB_CODEC`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorConfigCodec {
    supports_alpha: bool,
}

impl ColorConfigCodec {
    /// Codec preserving all 32 ARGB bits (`ModuleColorConfig.ARGB_CODEC`).
    pub const fn argb() -> Self {
        Self {
            supports_alpha: true,
        }
    }

    /// Codec locking alpha to `0xFF` (`ModuleColorConfig.RGB_CODEC`).
    pub const fn rgb() -> Self {
        Self {
            supports_alpha: false,
        }
    }
}

impl ModuleConfigCodec for ColorConfigCodec {
    fn encode_json(&self, config: &dyn AnyModuleConfig) -> Result<Value, ModuleConfigError> {
        let cfg = config.as_any().downcast_ref::<ModuleColorConfig>().ok_or(
            ModuleConfigError::TypeMismatch {
                expected: "ModuleColorConfig",
            },
        )?;
        Ok(cfg.to_json())
    }

    fn decode_json(&self, value: &Value) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError> {
        ModuleColorConfig::from_json(value, self.supports_alpha)
            .map(|c| Box::new(c) as Box<dyn AnyModuleConfig>)
    }

    fn encode_tag(&self, config: &dyn AnyModuleConfig) -> Result<Tag, ModuleConfigError> {
        let cfg = config.as_any().downcast_ref::<ModuleColorConfig>().ok_or(
            ModuleConfigError::TypeMismatch {
                expected: "ModuleColorConfig",
            },
        )?;
        Ok(cfg.to_tag())
    }

    fn decode_tag(&self, tag: &Tag) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError> {
        ModuleColorConfig::from_tag(tag, self.supports_alpha)
            .map(|c| Box::new(c) as Box<dyn AnyModuleConfig>)
    }
}

/// Enum value trait required by [`ModuleEnumConfig`] (replacing Java's `Enum<T> & IHasTextComponent`).
pub trait ModuleEnumValue:
    Copy + Clone + Eq + std::hash::Hash + HasTextComponent + Send + Sync + 'static
{
    /// Ordered slice of all variants in declaration order (`Enum#getEnumConstants`).
    fn all_values() -> &'static [Self];

    /// Zero-based ordinal matching position in [`Self::all_values`].
    fn ordinal(self) -> usize;

    /// Canonical serialized name (`StringRepresentable#getSerializedName`).
    fn serialized_name(self) -> &'static str;

    /// Parses a variant from its serialized name.
    fn from_serialized_name(name: &str) -> Option<Self>;

    /// Looks up a variant by zero-based ordinal.
    fn by_ordinal(ordinal: usize) -> Option<Self> {
        Self::all_values().get(ordinal).copied()
    }
}

/// Immutable enum-based module config with an optional upper bound on selectable variants
/// (`mekanism.api.gear.config.ModuleEnumConfig`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleEnumConfig<T: ModuleEnumValue> {
    name: Identifier,
    value: T,
    selectable_count: usize,
}

impl<T: ModuleEnumValue> Hash for ModuleEnumConfig<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.name.as_str().hash(state);
        self.value.hash(state);
        self.selectable_count.hash(state);
    }
}

impl<T: ModuleEnumValue> ModuleEnumConfig<T> {
    /// Creates an unbounded enum module config where all variants of `T` are selectable.
    pub fn create(name: Identifier, value: T) -> Self {
        let total = T::all_values().len();
        debug_assert!(total > 0, "ModuleEnumValue must have at least one variant");
        Self {
            name,
            value,
            selectable_count: total,
        }
    }

    /// Creates a bounded enum module config restricting selectable values to the first
    /// `selectable_count` variants (`ModuleEnumConfig#createBounded`).
    pub fn create_bounded(
        name: Identifier,
        value: T,
        selectable_count: usize,
    ) -> Result<Self, ModuleConfigError> {
        let total = T::all_values().len();
        validate_selectable_count(selectable_count, total)?;
        if value.ordinal() >= selectable_count {
            return Err(ModuleConfigError::ValueOutOfRange {
                index: value.ordinal(),
                selectable: selectable_count,
            });
        }
        Ok(Self {
            name,
            value,
            selectable_count,
        })
    }

    /// Returns the config's unique identifier.
    pub fn name(&self) -> &Identifier {
        &self.name
    }

    /// Returns the currently selected enum value.
    pub const fn get(&self) -> T {
        self.value
    }

    /// Returns the slice of enum variants selectable by this config
    /// (`ModuleEnumConfig#getEnumConstants`).
    pub fn enum_constants(&self) -> &'static [T] {
        &T::all_values()[..self.selectable_count]
    }

    /// Number of selectable variants in this config.
    pub const fn selectable_count(&self) -> usize {
        self.selectable_count
    }

    /// Returns a new immutable config selecting `value`, preserving [`Self::selectable_count`].
    pub fn with(&self, value: T) -> Result<Self, ModuleConfigError> {
        if value.ordinal() >= self.selectable_count {
            return Err(ModuleConfigError::ValueOutOfRange {
                index: value.ordinal(),
                selectable: self.selectable_count,
            });
        }
        Ok(Self {
            name: self.name.clone(),
            value,
            selectable_count: self.selectable_count,
        })
    }

    /// Returns a new immutable config selecting the `index`-th enum constant, preserving
    /// [`Self::selectable_count`] (`ModuleEnumConfig#with(int)`).
    pub fn with_index(&self, index: usize) -> Result<Self, ModuleConfigError> {
        let Some(&value) = self.enum_constants().get(index) else {
            return Err(ModuleConfigError::ValueOutOfRange {
                index,
                selectable: self.selectable_count,
            });
        };
        Ok(Self {
            name: self.name.clone(),
            value,
            selectable_count: self.selectable_count,
        })
    }

    /// Decodes from `{ "name": "<id>", "value": "<serialized_name>" }` JSON, enforcing
    /// `selectable_count`.
    pub fn from_json(value: &Value, selectable_count: usize) -> Result<Self, ModuleConfigError> {
        let obj = value
            .as_object()
            .ok_or_else(|| ModuleConfigError::InvalidData("expected config JSON object".into()))?;
        let name = decode_json_name(obj)?;
        let raw = obj
            .get(serialization_constants::VALUE)
            .and_then(Value::as_str)
            .ok_or_else(|| ModuleConfigError::InvalidData("missing enum config value".into()))?;
        let parsed = T::from_serialized_name(raw)
            .ok_or_else(|| ModuleConfigError::InvalidData(format!("unknown enum value: {raw}")))?;
        Self::create_bounded(name, parsed, selectable_count)
    }

    /// Decodes from `{ name: "<id>", value: "<serialized_name>" }` NBT tag, enforcing
    /// `selectable_count`.
    pub fn from_tag(tag: &Tag, selectable_count: usize) -> Result<Self, ModuleConfigError> {
        let name = decode_tag_name(tag)?;
        let raw = match tag.get(serialization_constants::VALUE) {
            Some(Tag::String(s)) => s.to_string_lossy(),
            _ => {
                return Err(ModuleConfigError::InvalidData(
                    "missing enum config value tag".into(),
                ));
            }
        };
        let parsed = T::from_serialized_name(&raw)
            .ok_or_else(|| ModuleConfigError::InvalidData(format!("unknown enum value: {raw}")))?;
        Self::create_bounded(name, parsed, selectable_count)
    }
}

impl<T: ModuleEnumValue> AnyModuleConfig for ModuleEnumConfig<T> {
    fn name(&self) -> &Identifier {
        &self.name
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn clone_box(&self) -> Box<dyn AnyModuleConfig> {
        Box::new(self.clone())
    }

    fn eq_any(&self, other: &dyn AnyModuleConfig) -> bool {
        other
            .as_any()
            .downcast_ref::<Self>()
            .is_some_and(|o| o == self)
    }

    fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            serialization_constants::NAME.to_owned(),
            Value::String(self.name.to_string()),
        );
        map.insert(
            serialization_constants::VALUE.to_owned(),
            Value::String(self.value.serialized_name().to_owned()),
        );
        Value::Object(map)
    }

    fn to_tag(&self) -> Tag {
        Tag::compound([
            (
                serialization_constants::NAME,
                Tag::String(JavaString::from(self.name.as_str())),
            ),
            (
                serialization_constants::VALUE,
                Tag::String(JavaString::from(self.value.serialized_name())),
            ),
        ])
    }

    /// `ModuleEnumConfig.java:154-160`: `NeoForgeStreamCodecs.enumCodec` writes the ordinal as a
    /// `VAR_INT` and indexes the constant array with it, so an ordinal past this config's
    /// selectable constants is out of range.
    fn decode_named(&self, bytes: &[u8]) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError> {
        let mut reader = StreamReader::new(bytes);
        let ordinal = reader.read_var_int()?;
        let index = usize::try_from(ordinal).map_err(|_| {
            ModuleConfigError::InvalidData(format!("negative enum ordinal {ordinal}"))
        })?;
        let config = self.with_index(index)?;
        Ok(Box::new(config))
    }
}

impl<T: ModuleEnumValue> ModuleConfig for ModuleEnumConfig<T> {
    type Data = T;

    fn get(&self) -> T {
        self.value
    }

    fn with(&self, value: T) -> Result<Self, ModuleConfigError> {
        Self::with(self, value)
    }
}

/// Codec for [`ModuleEnumConfig<T>`] (`ModuleEnumConfig#codec`).
#[derive(Debug)]
pub struct EnumConfigCodec<T: ModuleEnumValue> {
    selectable_count: usize,
    _marker: PhantomData<fn() -> T>,
}

impl<T: ModuleEnumValue> Clone for EnumConfigCodec<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: ModuleEnumValue> Copy for EnumConfigCodec<T> {}

impl<T: ModuleEnumValue> EnumConfigCodec<T> {
    /// Creates an unbounded enum config codec accepting all variants of `T`.
    pub fn unbounded() -> Self {
        Self {
            selectable_count: T::all_values().len(),
            _marker: PhantomData,
        }
    }

    /// Creates a bounded enum config codec restricting values to `0..selectable_count`.
    pub fn bounded(selectable_count: usize) -> Result<Self, ModuleConfigError> {
        validate_selectable_count(selectable_count, T::all_values().len())?;
        Ok(Self {
            selectable_count,
            _marker: PhantomData,
        })
    }
}

impl<T: ModuleEnumValue> ModuleConfigCodec for EnumConfigCodec<T> {
    fn encode_json(&self, config: &dyn AnyModuleConfig) -> Result<Value, ModuleConfigError> {
        let cfg = config
            .as_any()
            .downcast_ref::<ModuleEnumConfig<T>>()
            .ok_or(ModuleConfigError::TypeMismatch {
                expected: "ModuleEnumConfig",
            })?;
        Ok(cfg.to_json())
    }

    fn decode_json(&self, value: &Value) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError> {
        ModuleEnumConfig::<T>::from_json(value, self.selectable_count)
            .map(|c| Box::new(c) as Box<dyn AnyModuleConfig>)
    }

    fn encode_tag(&self, config: &dyn AnyModuleConfig) -> Result<Tag, ModuleConfigError> {
        let cfg = config
            .as_any()
            .downcast_ref::<ModuleEnumConfig<T>>()
            .ok_or(ModuleConfigError::TypeMismatch {
                expected: "ModuleEnumConfig",
            })?;
        Ok(cfg.to_tag())
    }

    fn decode_tag(&self, tag: &Tag) -> Result<Box<dyn AnyModuleConfig>, ModuleConfigError> {
        ModuleEnumConfig::<T>::from_tag(tag, self.selectable_count)
            .map(|c| Box::new(c) as Box<dyn AnyModuleConfig>)
    }
}

const fn opaque(color: u32) -> u32 {
    color | 0xFF00_0000
}

/// Minecraft's network byte shapes for one config value: a boolean byte, a `VAR_INT` and a
/// big-endian `INT` (`ByteBufCodecs`, which the `Module*Config#namedStreamCodec`s use).
///
/// `mod_api::wire::Reader` is the API's own format, little-endian and fixed-width, so it cannot
/// read the bytes Java writes here.
struct StreamReader<'a> {
    bytes: &'a [u8],
    cursor: usize,
}

impl<'a> StreamReader<'a> {
    const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, cursor: 0 }
    }

    /// One byte, or an error when the value is shorter than its codec needs.
    fn read_byte(&mut self) -> Result<u8, ModuleConfigError> {
        let byte = self.bytes.get(self.cursor).copied().ok_or_else(|| {
            ModuleConfigError::InvalidData(format!(
                "config value ended after {} bytes",
                self.cursor
            ))
        })?;
        self.cursor += 1;
        Ok(byte)
    }

    /// `ByteBufCodecs.BOOL`: one byte, zero is false (`ByteBuf#readBoolean`).
    fn read_bool(&mut self) -> Result<bool, ModuleConfigError> {
        Ok(self.read_byte()? != 0)
    }

    /// `ByteBufCodecs.VAR_INT`: Minecraft's `VarInt#read`, seven bits per byte and at most five.
    fn read_var_int(&mut self) -> Result<i32, ModuleConfigError> {
        let mut value: i32 = 0;
        for shift in 0..5 {
            let byte = self.read_byte()?;
            value |= i32::from(byte & 0x7F) << (shift * 7);
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(ModuleConfigError::InvalidData(String::from(
            "VarInt too big",
        )))
    }

    /// `ByteBufCodecs.INT`: four bytes, big-endian (`ByteBuf#readInt`).
    fn read_int(&mut self) -> Result<i32, ModuleConfigError> {
        let mut bytes = [0u8; 4];
        for byte in &mut bytes {
            *byte = self.read_byte()?;
        }
        Ok(i32::from_be_bytes(bytes))
    }
}

fn validate_selectable_count(
    selectable_count: usize,
    total: usize,
) -> Result<(), ModuleConfigError> {
    if selectable_count == 0 {
        return Err(ModuleConfigError::ZeroSelectableCount);
    }
    if selectable_count > total {
        return Err(ModuleConfigError::SelectableCountExceedsTotal {
            selectable: selectable_count,
            total,
        });
    }
    Ok(())
}

fn decode_json_name(obj: &Map<String, Value>) -> Result<Identifier, ModuleConfigError> {
    let raw = obj
        .get(serialization_constants::NAME)
        .and_then(Value::as_str)
        .ok_or_else(|| ModuleConfigError::InvalidData("missing config name".into()))?;
    Identifier::parse(raw)
        .map_err(|_| ModuleConfigError::InvalidData(format!("invalid config name: {raw}")))
}

fn decode_tag_name(tag: &Tag) -> Result<Identifier, ModuleConfigError> {
    let raw = match tag.get(serialization_constants::NAME) {
        Some(Tag::String(s)) => s.to_string_lossy(),
        _ => {
            return Err(ModuleConfigError::InvalidData(
                "missing config name tag".into(),
            ));
        }
    };
    Identifier::parse(&raw)
        .map_err(|_| ModuleConfigError::InvalidData(format!("invalid config name: {raw}")))
}

fn decode_json_color(value: &Value, supports_alpha: bool) -> Result<u32, ModuleConfigError> {
    if let Some(n) = value.as_i64() {
        return Ok(n as u32);
    }
    if let Some(s) = value.as_str() {
        return parse_hex_color(s, supports_alpha);
    }
    if let Some(arr) = value.as_array() {
        let expected_len = if supports_alpha { 4 } else { 3 };
        if arr.len() != expected_len {
            return Err(ModuleConfigError::InvalidData(format!(
                "expected {expected_len} color components, got {}",
                arr.len()
            )));
        }
        let chan = |idx: usize| -> Result<u32, ModuleConfigError> {
            let f = arr[idx].as_f64().ok_or_else(|| {
                ModuleConfigError::InvalidData("color array element must be numeric".into())
            })?;
            Ok((f.clamp(0.0, 1.0) * 255.0).round() as u32)
        };
        let r = chan(0)?;
        let g = chan(1)?;
        let b = chan(2)?;
        let a = if supports_alpha { chan(3)? } else { 0xFF };
        return Ok((a << 24) | (r << 16) | (g << 8) | b);
    }
    Err(ModuleConfigError::InvalidData("invalid color value".into()))
}

fn parse_hex_color(raw: &str, supports_alpha: bool) -> Result<u32, ModuleConfigError> {
    let hex = raw.strip_prefix('#').unwrap_or(raw);
    let parsed = u32::from_str_radix(hex, 16)
        .map_err(|_| ModuleConfigError::InvalidData(format!("invalid hex color: {raw}")))?;
    match hex.len() {
        8 if supports_alpha => Ok(parsed),
        6 => Ok(opaque(parsed)),
        8 => Ok(opaque(parsed)),
        _ => Err(ModuleConfigError::InvalidData(format!(
            "invalid hex color length: {raw}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::Text;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    #[repr(usize)]
    enum SpeedMode {
        Off = 0,
        Low = 1,
        Normal = 2,
        Fast = 3,
    }

    impl HasTextComponent for SpeedMode {
        fn text_component(&self) -> Text {
            Text::literal(self.serialized_name())
        }
    }

    impl ModuleEnumValue for SpeedMode {
        fn all_values() -> &'static [Self] {
            &[Self::Off, Self::Low, Self::Normal, Self::Fast]
        }

        fn ordinal(self) -> usize {
            self as usize
        }

        fn serialized_name(self) -> &'static str {
            match self {
                Self::Off => "off",
                Self::Low => "low",
                Self::Normal => "normal",
                Self::Fast => "fast",
            }
        }

        fn from_serialized_name(name: &str) -> Option<Self> {
            match name {
                "off" => Some(Self::Off),
                "low" => Some(Self::Low),
                "normal" => Some(Self::Normal),
                "fast" => Some(Self::Fast),
                _ => None,
            }
        }
    }

    #[test]
    fn canonical_config_keys_match_mekanism() {
        assert_eq!(enabled_key().as_str(), "mekanism:enabled");
        assert_eq!(
            handles_mode_change_key().as_str(),
            "mekanism:handle_mode_change"
        );
        assert_eq!(render_hud_key().as_str(), "mekanism:render_hud");
    }

    #[test]
    fn boolean_config_roundtrips_json_and_tag() {
        let cfg = ModuleBooleanConfig::create(enabled_key(), true);
        let toggled = cfg.with(false);
        assert!(cfg.get());
        assert!(!toggled.get());
        assert_ne!(cfg, toggled);

        let json = toggled.to_json();
        assert_eq!(
            json,
            serde_json::json!({ "name": "mekanism:enabled", "value": false })
        );
        assert_eq!(ModuleBooleanConfig::from_json(&json).unwrap(), toggled);

        let tag = toggled.to_tag();
        assert_eq!(ModuleBooleanConfig::from_tag(&tag).unwrap(), toggled);
    }

    #[test]
    fn color_config_enforces_alpha_rules_and_roundtrips() {
        let key = Identifier::parse("mekanism:color").unwrap();
        let argb = ModuleColorConfig::argb(key.clone(), 0x8011_2233);
        assert!(argb.supports_alpha());
        assert_eq!(argb.get(), 0x8011_2233);
        assert_eq!(argb.rgb_value(), 0x0011_2233);

        let rgb = ModuleColorConfig::rgb(key.clone(), 0x8011_2233);
        assert!(!rgb.supports_alpha());
        assert_eq!(rgb.get(), 0xFF11_2233);
        assert_eq!(rgb.with(0x0044_5566).get(), 0xFF44_5566);

        let argb_json = argb.to_json();
        assert_eq!(
            ModuleColorConfig::from_json(&argb_json, true).unwrap(),
            argb
        );
        let rgb_json = rgb.to_json();
        assert_eq!(ModuleColorConfig::from_json(&rgb_json, false).unwrap(), rgb);
        assert_eq!(
            ModuleColorConfig::from_tag(&argb.to_tag(), true).unwrap(),
            argb
        );
        assert_eq!(
            ModuleColorConfig::from_tag(&rgb.to_tag(), false).unwrap(),
            rgb
        );

        let hex_json = serde_json::json!({ "name": "mekanism:color", "value": "#80112233" });
        assert_eq!(ModuleColorConfig::from_json(&hex_json, true).unwrap(), argb);
    }

    #[test]
    fn enum_config_enforces_bounds_and_preserves_selectable_count() {
        let key = Identifier::parse("mekanism:speed").unwrap();
        assert_eq!(
            ModuleEnumConfig::create_bounded(key.clone(), SpeedMode::Off, 0),
            Err(ModuleConfigError::ZeroSelectableCount)
        );
        assert!(matches!(
            ModuleEnumConfig::create_bounded(key.clone(), SpeedMode::Off, 5),
            Err(ModuleConfigError::SelectableCountExceedsTotal {
                selectable: 5,
                total: 4
            })
        ));
        assert!(matches!(
            ModuleEnumConfig::create_bounded(key.clone(), SpeedMode::Fast, 2),
            Err(ModuleConfigError::ValueOutOfRange {
                index: 3,
                selectable: 2
            })
        ));

        let bounded = ModuleEnumConfig::create_bounded(key.clone(), SpeedMode::Off, 2).unwrap();
        assert_eq!(bounded.enum_constants(), &[SpeedMode::Off, SpeedMode::Low]);
        let next = bounded.with(SpeedMode::Low).unwrap();
        assert_eq!(next.get(), SpeedMode::Low);
        assert_eq!(next.selectable_count(), 2);
        assert!(next.with(SpeedMode::Normal).is_err());
        assert_eq!(next.with_index(0).unwrap().get(), SpeedMode::Off);
        assert!(next.with_index(2).is_err());

        let codec = EnumConfigCodec::<SpeedMode>::bounded(2).unwrap();
        let json = codec.encode_json(&next).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "name": "mekanism:speed", "value": "low" })
        );
        let decoded = codec.decode_json(&json).unwrap();
        assert_eq!(decoded.as_ref(), &next as &dyn AnyModuleConfig);

        let oob_json = serde_json::json!({ "name": "mekanism:speed", "value": "fast" });
        assert!(codec.decode_json(&oob_json).is_err());
    }

    #[test]
    fn a_boolean_configs_wire_value_is_one_byte() {
        // `ModuleBooleanConfig.java:44-47`: `namedStreamCodec` is `ByteBufCodecs.BOOL`, whose
        // `ByteBuf#readBoolean` is one byte, zero false and anything else true.
        let config = ModuleBooleanConfig::create(enabled_key(), false);
        let decoded = config.decode_named(&[1]).expect("one is true");
        assert_eq!(
            decoded.as_ref(),
            &ModuleBooleanConfig::create(enabled_key(), true) as &dyn AnyModuleConfig,
            "the value decodes under the config's own name, which the packet never sends"
        );
        let decoded = config.decode_named(&[0]).expect("zero is false");
        assert_eq!(
            decoded.as_ref(),
            &ModuleBooleanConfig::create(enabled_key(), false) as &dyn AnyModuleConfig
        );
    }

    #[test]
    fn an_enum_configs_wire_value_is_a_varint_ordinal_into_its_constants() {
        // `ModuleEnumConfig.java:154-160`: `NeoForgeStreamCodecs.enumCodec` sends the ordinal as a
        // `VAR_INT` and reads it back out of the constant array.
        let key = Identifier::parse("mekanism:speed").expect("a valid id");
        let bounded = ModuleEnumConfig::create_bounded(key.clone(), SpeedMode::Off, 3)
            .expect("three selectable constants");
        let decoded = bounded.decode_named(&[2]).expect("the third constant");
        assert_eq!(
            decoded.as_ref(),
            &ModuleEnumConfig::create_bounded(key.clone(), SpeedMode::Normal, 3).expect("valid")
                as &dyn AnyModuleConfig
        );
        assert_eq!(
            bounded.decode_named(&[3]).err(),
            Some(ModuleConfigError::ValueOutOfRange {
                index: 3,
                selectable: 3
            }),
            "the array has three entries, so ordinal three is past its end"
        );
        assert_eq!(
            bounded.decode_named(&[0xFF, 0x01]).err(),
            Some(ModuleConfigError::ValueOutOfRange {
                index: 255,
                selectable: 3
            }),
            "a two-byte varint is the same ordinal read with its continuation bit"
        );
    }

    #[test]
    fn a_color_configs_wire_value_is_an_int_with_alpha_or_a_varint_without() {
        // `ModuleColorConfig.java:95-105`: an alpha colour travels as `ByteBufCodecs.INT` (four
        // big-endian bytes, because the alpha data is part of the value), an opaque one as a
        // `VAR_INT` of `get() & 0x00FFFFFF`, which the rgb constructor makes opaque again.
        let key = Identifier::parse("mekanism:color").expect("a valid id");
        let argb = ModuleColorConfig::argb(key.clone(), ModuleColorConfig::WHITE);
        let decoded = argb
            .decode_named(&[0xFF, 0x10, 0x20, 0x30])
            .expect("four bytes");
        let color = decoded
            .as_any()
            .downcast_ref::<ModuleColorConfig>()
            .expect("a colour config");
        assert_eq!(color.get(), 0xFF10_2030);
        assert!(color.supports_alpha());
        assert_eq!(color.name(), &key);

        let rgb = ModuleColorConfig::rgb(key.clone(), ModuleColorConfig::WHITE);
        // Java's `VarInt` writes seven bits per byte: `0x00FFFFFF` is
        // `FF FF FF 07` (0x7F, 0x7F << 7, 0x7F << 14, 0x07 << 21).
        let decoded = rgb
            .decode_named(&[0xFF, 0xFF, 0xFF, 0x07])
            .expect("the varint 0x00FFFFFF");
        let color = decoded
            .as_any()
            .downcast_ref::<ModuleColorConfig>()
            .expect("a colour config");
        assert_eq!(color.get(), 0xFFFF_FFFF, "ARGB.opaque locks the alpha");
        assert!(!color.supports_alpha());
    }

    #[test]
    fn a_truncated_wire_value_is_an_error_and_never_a_panic() {
        // Every named codec reads a fixed prefix, so a value shorter than it is the decoder's
        // error (`ByteBuf`'s `IndexOutOfBoundsException`), not a panic here.
        let boolean = ModuleBooleanConfig::create(enabled_key(), false);
        assert!(boolean.decode_named(&[]).is_err());

        let key = Identifier::parse("mekanism:speed").expect("a valid id");
        let bounded = ModuleEnumConfig::create_bounded(key.clone(), SpeedMode::Off, 3)
            .expect("three selectable constants");
        assert!(bounded.decode_named(&[]).is_err());
        assert!(
            bounded.decode_named(&[0x80]).is_err(),
            "a varint whose continuation bit is set needs another byte"
        );

        let argb = ModuleColorConfig::argb(key.clone(), ModuleColorConfig::WHITE);
        assert!(argb.decode_named(&[0x00, 0x00, 0x00]).is_err());
        let rgb = ModuleColorConfig::rgb(key, ModuleColorConfig::WHITE);
        assert!(rgb.decode_named(&[0x80]).is_err());
    }
}
