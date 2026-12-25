// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Chemical datapack registry schema, resources, stacks, templates, tanks, attribute validation,
//! and tooltip events (`mekanism.api.chemical`).

use crate::datamaps;
use crate::datamaps::chemical::attribute::{
    ChemicalAttribute, ChemicalFuel, ChemicalRadioactivity, ChemicalTooltipContext, CooledCoolant,
    HeatedCoolant, TooltipFlags,
};
use crate::functions::{internal_only, not_external};
use crate::preconditions::{PreconditionError, check_non_negative_i64};
use crate::registries;
use crate::resource::{
    BasicResourceContainer, LargeResourceStack, MekanismResourceHandler, ResourceContainer,
    ResourceTagCodec, TransferError,
};
use crate::serialization_constants;
use crate::text::{ChatFormatting, HasTranslationKey, TextArg, build, translate};
use crate::transaction::RateLimitTracker;
use crate::{AutomationType, ContentsListener};
use mod_api::{
    CapabilityKey, DatapackEntry, DatapackField, DatapackFieldKind, DatapackRegistrationError,
    DatapackRegistrySync, Host, Identifier, InvalidTransactionContext, ItemCapabilityKey,
    JavaString, PlayerRef, Registrar, RegistryKey, ResourceHandler, ServerHost, Tag, Text,
    TransactionContext, data_map_value,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::any::TypeId;
use std::collections::HashSet;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Block capability key for chemical handlers (`mekanism:chemicals`).
pub const CHEMICALS: CapabilityKey<dyn ResourceHandler<ChemicalResource>> =
    CapabilityKey::new("mekanism:chemicals");

/// Item capability key for chemical handlers (`mekanism:item_chemicals`).
pub const ITEM_CHEMICALS: ItemCapabilityKey<dyn ResourceHandler<ChemicalResource>> =
    ItemCapabilityKey::new("mekanism:item_chemicals");

/// Static custom registry key for [`ChemicalSerializer`] (`mekanism:chemical_serializer`).
pub const CHEMICAL_SERIALIZERS: RegistryKey<ChemicalSerializer> =
    RegistryKey::new(registries::keys::CHEMICAL_SERIALIZERS);

/// Canonical serializer ID for [`BasicChemical`] (`mekanism:basic`).
pub const BASIC_SERIALIZER_ID: &str = "mekanism:basic";
/// Canonical serializer ID for Mekanism's `EnumColorPigment` (`mekanism:enum_color_pigment`).
pub const ENUM_COLOR_PIGMENT_SERIALIZER_ID: &str = "mekanism:enum_color_pigment";

/// Standard bucket volume in mB (`FluidType.BUCKET_VOLUME = 1000`), used as the default amount
/// for [`ChemicalStackTemplate`] string shorthand.
pub const BUCKET_VOLUME: i32 = 1_000;

/// Maximum light level emitted by a chemical (`Level.MAX_BRIGHTNESS = 15`).
pub const MAX_LIGHT_LEVEL: u8 = 15;

/// Pair of clean and dirty slurry chemical identifiers (`mekanism.api.chemical.CleanDirtySlurryId`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CleanDirtySlurryId {
    /// Clean slurry chemical ID (`mekanism:clean_<metal>`).
    pub clean: &'static str,
    /// Dirty slurry chemical ID (`mekanism:dirty_<metal>`).
    pub dirty: &'static str,
}

impl CleanDirtySlurryId {
    /// Creates a new clean/dirty slurry pair.
    pub const fn new(clean: &'static str, dirty: &'static str) -> Self {
        Self { clean, dirty }
    }

    /// Parses [`Self::clean`] into a validated [`Identifier`].
    pub fn clean_id(self) -> Identifier {
        Identifier::parse(self.clean).expect("clean slurry id must be valid")
    }

    /// Parses [`Self::dirty`] into a validated [`Identifier`].
    pub fn dirty_id(self) -> Identifier {
        Identifier::parse(self.dirty).expect("dirty slurry id must be valid")
    }
}

/// Canonical chemical identifiers defined in `mekanism.api.chemical.ChemicalIds`.
pub mod ids {
    use super::CleanDirtySlurryId;
    use crate::text::EnumColorCollection;
    use mod_api::Identifier;

    /// Empty chemical sentinel (`mekanism:empty`).
    pub const EMPTY: &str = "mekanism:empty";

    // Infuse Types
    pub const BIO: &str = "mekanism:bio";
    pub const FUNGI: &str = "mekanism:fungi";
    pub const TIN: &str = "mekanism:tin";
    pub const GOLD: &str = "mekanism:gold";
    pub const REFINED_OBSIDIAN: &str = "mekanism:refined_obsidian";
    pub const DIAMOND: &str = "mekanism:diamond";
    pub const REDSTONE: &str = "mekanism:redstone";
    pub const CARBON: &str = "mekanism:carbon";

    // Chemicals
    pub const HYDROGEN: &str = "mekanism:hydrogen";
    pub const OXYGEN: &str = "mekanism:oxygen";
    pub const STEAM: &str = "mekanism:steam";
    pub const WATER_VAPOR: &str = "mekanism:water_vapor";
    pub const CHLORINE: &str = "mekanism:chlorine";
    pub const SULFUR_DIOXIDE: &str = "mekanism:sulfur_dioxide";
    pub const SULFUR_TRIOXIDE: &str = "mekanism:sulfur_trioxide";
    pub const SULFURIC_ACID: &str = "mekanism:sulfuric_acid";
    pub const HYDROGEN_CHLORIDE: &str = "mekanism:hydrogen_chloride";
    pub const HYDROFLUORIC_ACID: &str = "mekanism:hydrofluoric_acid";
    pub const URANIUM_OXIDE: &str = "mekanism:uranium_oxide";
    pub const URANIUM_HEXAFLUORIDE: &str = "mekanism:uranium_hexafluoride";
    pub const ETHENE: &str = "mekanism:ethene";
    pub const SODIUM: &str = "mekanism:sodium";
    pub const SUPERHEATED_SODIUM: &str = "mekanism:superheated_sodium";
    pub const BRINE: &str = "mekanism:brine";
    pub const LITHIUM: &str = "mekanism:lithium";
    pub const OSMIUM: &str = "mekanism:osmium";
    pub const FISSILE_FUEL: &str = "mekanism:fissile_fuel";
    pub const NUCLEAR_WASTE: &str = "mekanism:nuclear_waste";
    pub const SPENT_NUCLEAR_WASTE: &str = "mekanism:spent_nuclear_waste";
    pub const PLUTONIUM: &str = "mekanism:plutonium";
    pub const POLONIUM: &str = "mekanism:polonium";
    pub const ANTIMATTER: &str = "mekanism:antimatter";

    // Slurries
    pub const IRON_SLURRY: CleanDirtySlurryId =
        CleanDirtySlurryId::new("mekanism:clean_iron", "mekanism:dirty_iron");
    pub const GOLD_SLURRY: CleanDirtySlurryId =
        CleanDirtySlurryId::new("mekanism:clean_gold", "mekanism:dirty_gold");
    pub const OSMIUM_SLURRY: CleanDirtySlurryId =
        CleanDirtySlurryId::new("mekanism:clean_osmium", "mekanism:dirty_osmium");
    pub const COPPER_SLURRY: CleanDirtySlurryId =
        CleanDirtySlurryId::new("mekanism:clean_copper", "mekanism:dirty_copper");
    pub const TIN_SLURRY: CleanDirtySlurryId =
        CleanDirtySlurryId::new("mekanism:clean_tin", "mekanism:dirty_tin");
    pub const LEAD_SLURRY: CleanDirtySlurryId =
        CleanDirtySlurryId::new("mekanism:clean_lead", "mekanism:dirty_lead");
    pub const URANIUM_SLURRY: CleanDirtySlurryId =
        CleanDirtySlurryId::new("mekanism:clean_uranium", "mekanism:dirty_uranium");

    // Mekanism Generators
    pub const DEUTERIUM: &str = "mekanismgenerators:deuterium";
    pub const TRITIUM: &str = "mekanismgenerators:tritium";
    pub const FUSION_FUEL: &str = "mekanismgenerators:fusion_fuel";

    /// Returns the 18 simple pigment chemical IDs (`ChemicalIds.SIMPLE_PIGMENTS`).
    pub fn simple_pigments() -> EnumColorCollection<Identifier> {
        EnumColorCollection::VALUES.map(|color| {
            Identifier::from_parts(crate::MEKANISM_MODID, color.registry_prefix())
                .expect("pigment chemical id must be valid")
        })
    }
}

/// Error validating or decoding a [`Chemical`], [`BasicChemical`], or [`ChemicalStackTemplate`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChemicalError {
    /// Tint or color representation lacked a non-zero alpha channel (`ARGB.alpha(color) == 0`).
    MissingAlpha(u32),
    /// Light level exceeded `15` (`Level.MAX_BRIGHTNESS`).
    InvalidLightLevel(u8),
    /// Chemical or stack template was empty where non-empty was required.
    EmptyChemical,
    /// JSON or datapack entry failed decoding.
    InvalidData(String),
}

impl fmt::Display for ChemicalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingAlpha(_) => f.write_str("Chemical tint should include alpha."),
            Self::InvalidLightLevel(_) => {
                write!(f, "Light level must be between 0 and {MAX_LIGHT_LEVEL}")
            }
            Self::EmptyChemical => f.write_str("Chemical must be non-empty"),
            Self::InvalidData(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for ChemicalError {}

/// Datapack-defined chemical descriptor (`mekanism.api.chemical.Chemical`).
pub trait Chemical: Send + Sync {
    /// Serializer identifier registered in [`CHEMICAL_SERIALIZERS`].
    fn serializer_id(&self) -> Identifier;

    /// Block-atlas icon texture identifier (`mek_liquid/...` or `mek_chemical/...`).
    fn icon(&self) -> &Identifier;

    /// ARGB tint color (`0xAARRGGBB`).
    fn tint(&self) -> u32;

    /// Light level emitted by this chemical (`0..=15`, default `0`).
    fn light_level(&self) -> u8 {
        0
    }

    /// ARGB color used for durability bars and gauges (defaults to [`Self::tint`]).
    fn color_representation(&self) -> u32 {
        self.tint()
    }
}

/// Returns the translation key for a chemical (`Chemical.getTranslationKey`), matching vanilla's
/// `Util.makeDescriptionId("chemical", key)`.
pub fn translation_key(id: Option<&Identifier>) -> String {
    match id {
        Some(id) => format!("chemical.{}.{}", id.namespace(), id.path()),
        None => "chemical.unregistered_sadface".to_owned(),
    }
}

/// Returns a translated [`Text`] component for a chemical (`Chemical.getTranslatedName`).
pub fn translated_name(id: &Identifier) -> Text {
    translate(&translation_key(Some(id)))
}

/// Parses an `#AARRGGBB` (or `#RRGGBB` opaque) color string matching vanilla's
/// `ExtraCodecs.STRING_ARGB_COLOR`.
pub fn parse_argb_hex(raw: &str) -> Option<u32> {
    let hex = raw.strip_prefix('#')?;
    match hex.len() {
        8 => u32::from_str_radix(hex, 16).ok(),
        6 => u32::from_str_radix(hex, 16)
            .ok()
            .map(|rgb| 0xFF00_0000 | rgb),
        _ => None,
    }
}

/// Formats an ARGB integer as lowercase `#aarrggbb` matching Mekanism's generated chemical JSONs.
pub fn format_argb_hex(argb: u32) -> String {
    format!("#{argb:08x}")
}

/// Simple chemical implementation (`mekanism.api.chemical.BasicChemical`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BasicChemical {
    icon: Identifier,
    tint: u32,
    color_representation: u32,
    light_level: u8,
}

impl BasicChemical {
    /// Default chemical icon (`mekanism:mek_liquid/liquid`).
    pub const BASE_ICON: &'static str = "mekanism:mek_liquid/liquid";
    /// Default clean slurry icon (`mekanism:mek_chemical/slurry/clean`).
    pub const CLEAN_SLURRY_ICON: &'static str = "mekanism:mek_chemical/slurry/clean";
    /// Default dirty slurry icon (`mekanism:mek_chemical/slurry/dirty`).
    pub const DIRTY_SLURRY_ICON: &'static str = "mekanism:mek_chemical/slurry/dirty";
    /// Default infuse type icon (`mekanism:mek_chemical/infuse_type/base`).
    pub const INFUSE_TYPE_ICON: &'static str = "mekanism:mek_chemical/infuse_type/base";
    /// Default pigment icon (`mekanism:mek_chemical/pigment/base`).
    pub const PIGMENT_ICON: &'static str = "mekanism:mek_chemical/pigment/base";

    /// Creates a validated [`BasicChemical`]. Rejects zero alpha and `light_level > 15`.
    pub fn new(
        icon: Identifier,
        tint: u32,
        color_representation: u32,
        light_level: u8,
    ) -> Result<Self, ChemicalError> {
        validate_light_level(light_level)?;
        let tint = validate_color_strict(tint)?;
        let color_representation = validate_color_strict(color_representation)?;
        Ok(Self {
            icon,
            tint,
            color_representation,
            light_level,
        })
    }

    /// Creates a [`BasicChemical`] from loaded pack data, promoting zero-alpha colors to opaque
    /// `0xFF000000 | color` (matching `BasicChemical`'s production fallback).
    pub fn from_loaded(
        icon: Identifier,
        tint: u32,
        color_representation: u32,
        light_level: u8,
    ) -> Result<Self, ChemicalError> {
        validate_light_level(light_level)?;
        let tint = if (tint >> 24) == 0 {
            0xFF00_0000 | tint
        } else {
            tint
        };
        let color_representation = if (color_representation >> 24) == 0 {
            0xFF00_0000 | color_representation
        } else {
            color_representation
        };
        Ok(Self {
            icon,
            tint,
            color_representation,
            light_level,
        })
    }

    /// Builder using the default liquid chemical texture.
    pub fn builder() -> BasicChemicalBuilder {
        Self::builder_with_icon(Identifier::parse(Self::BASE_ICON).unwrap())
    }

    /// Builder using the default clean slurry texture.
    pub fn clean_slurry() -> BasicChemicalBuilder {
        Self::builder_with_icon(Identifier::parse(Self::CLEAN_SLURRY_ICON).unwrap())
    }

    /// Builder using the default dirty slurry texture.
    pub fn dirty_slurry() -> BasicChemicalBuilder {
        Self::builder_with_icon(Identifier::parse(Self::DIRTY_SLURRY_ICON).unwrap())
    }

    /// Builder using the default infuse type texture.
    pub fn infuse_type() -> BasicChemicalBuilder {
        Self::builder_with_icon(Identifier::parse(Self::INFUSE_TYPE_ICON).unwrap())
    }

    /// Builder using the default pigment texture.
    pub fn pigment() -> BasicChemicalBuilder {
        Self::builder_with_icon(Identifier::parse(Self::PIGMENT_ICON).unwrap())
    }

    /// Builder using a custom icon texture.
    pub fn builder_with_icon(icon: Identifier) -> BasicChemicalBuilder {
        BasicChemicalBuilder {
            icon,
            tint: 0xFFFF_FFFF,
            color_representation: 0xFFFF_FFFF,
            light_level: 0,
        }
    }

    /// Encodes this chemical using `ChemicalSerializationHelper.DEFAULT_NETWORK_CODEC` fields.
    pub fn to_json(&self) -> Value {
        encode_default_chemical_json(self)
    }

    /// Decodes a [`BasicChemical`] from a JSON object (matching `DEFAULT_NETWORK_CODEC`).
    pub fn from_json(value: &Value) -> Result<Self, ChemicalError> {
        decode_basic_chemical_json(value)
    }
}

impl Chemical for BasicChemical {
    fn serializer_id(&self) -> Identifier {
        Identifier::parse(BASIC_SERIALIZER_ID).expect("basic chemical serializer id is valid")
    }

    fn icon(&self) -> &Identifier {
        &self.icon
    }

    fn tint(&self) -> u32 {
        self.tint
    }

    fn light_level(&self) -> u8 {
        self.light_level
    }

    fn color_representation(&self) -> u32 {
        self.color_representation
    }
}

/// Builder for [`BasicChemical`] (`BasicChemical.Builder`).
#[derive(Clone, Debug)]
pub struct BasicChemicalBuilder {
    icon: Identifier,
    tint: u32,
    color_representation: u32,
    light_level: u8,
}

impl BasicChemicalBuilder {
    /// Sets both tint and color representation (`Builder#tint`).
    pub fn tint(mut self, tint: u32) -> Result<Self, ChemicalError> {
        let tint = validate_color_strict(tint)?;
        self.tint = tint;
        self.color_representation = tint;
        Ok(self)
    }

    /// Overrides the color representation independently of tint (`Builder#colorRepresentation`).
    pub fn color_representation(mut self, color: u32) -> Result<Self, ChemicalError> {
        self.color_representation = validate_color_strict(color)?;
        Ok(self)
    }

    /// Sets the light level (`0..=15`, `Builder#lightLevel`).
    pub fn light_level(mut self, light_level: u8) -> Result<Self, ChemicalError> {
        validate_light_level(light_level)?;
        self.light_level = light_level;
        Ok(self)
    }

    /// Finalizes the [`BasicChemical`].
    pub fn build(self) -> BasicChemical {
        BasicChemical {
            icon: self.icon,
            tint: self.tint,
            color_representation: self.color_representation,
            light_level: self.light_level,
        }
    }
}

fn validate_color_strict(color: u32) -> Result<u32, ChemicalError> {
    if (color >> 24) == 0 {
        return Err(ChemicalError::MissingAlpha(color));
    }
    Ok(color)
}

fn validate_light_level(light_level: u8) -> Result<(), ChemicalError> {
    if light_level > MAX_LIGHT_LEVEL {
        return Err(ChemicalError::InvalidLightLevel(light_level));
    }
    Ok(())
}

/// Decoder/encoder pair registered in [`CHEMICAL_SERIALIZERS`]
/// (`mekanism.api.chemical.ChemicalSerializer`).
pub struct ChemicalSerializer {
    /// Decodes a chemical from a JSON object (minus/with `"type"`).
    pub decode: fn(&Value) -> Result<Box<dyn Chemical>, ChemicalError>,
    /// Encodes a chemical to JSON for disk/data pack serialization.
    pub encode: fn(&dyn Chemical) -> Value,
    /// Encodes a chemical for network sync (defaults to [`encode_default_chemical_json`]).
    pub encode_network: fn(&dyn Chemical) -> Value,
}

impl ChemicalSerializer {
    /// Built-in map codec for the basic chemical.
    pub const fn basic() -> Self {
        Self::default_network(
            |value| Ok(Box::new(decode_basic_chemical_json(value)?)),
            encode_default_chemical_json,
        )
    }

    /// Creates a serializer using `DEFAULT_NETWORK_CODEC` over the network
    /// (`ChemicalSerializer#defaultNetwork`).
    pub const fn default_network(
        decode: fn(&Value) -> Result<Box<dyn Chemical>, ChemicalError>,
        encode: fn(&dyn Chemical) -> Value,
    ) -> Self {
        Self {
            decode,
            encode,
            encode_network: encode_default_chemical_json,
        }
    }

    /// Creates a serializer using the same encoding on disk and over the network
    /// (`ChemicalSerializer#both`).
    pub const fn both(
        decode: fn(&Value) -> Result<Box<dyn Chemical>, ChemicalError>,
        encode: fn(&dyn Chemical) -> Value,
    ) -> Self {
        Self {
            decode,
            encode,
            encode_network: encode,
        }
    }
}

/// Encodes any [`Chemical`] using `ChemicalSerializationHelper.DEFAULT_NETWORK_CODEC` fields.
pub fn encode_default_chemical_json(chemical: &dyn Chemical) -> Value {
    let mut map = Map::new();
    map.insert(
        serialization_constants::TYPE.to_owned(),
        Value::String(chemical.serializer_id().to_string()),
    );
    map.insert(
        serialization_constants::ICON.to_owned(),
        Value::String(chemical.icon().to_string()),
    );
    map.insert(
        serialization_constants::TINT.to_owned(),
        Value::String(format_argb_hex(chemical.tint())),
    );
    if chemical.color_representation() != chemical.tint() {
        map.insert(
            serialization_constants::COLOR_REPRESENTATION.to_owned(),
            Value::String(format_argb_hex(chemical.color_representation())),
        );
    }
    if chemical.light_level() != 0 {
        map.insert(
            serialization_constants::LIGHT_LEVEL.to_owned(),
            Value::from(chemical.light_level()),
        );
    }
    Value::Object(map)
}

/// Decodes a [`BasicChemical`] from JSON matching `ChemicalSerializationHelper.DEFAULT_NETWORK_CODEC`.
pub fn decode_basic_chemical_json(value: &Value) -> Result<BasicChemical, ChemicalError> {
    let obj = value
        .as_object()
        .ok_or_else(|| ChemicalError::InvalidData("expected chemical JSON object".into()))?;
    let icon_str = obj
        .get(serialization_constants::ICON)
        .and_then(Value::as_str)
        .ok_or_else(|| ChemicalError::InvalidData("missing chemical icon".into()))?;
    let icon = Identifier::parse(icon_str)
        .map_err(|_| ChemicalError::InvalidData(format!("invalid chemical icon: {icon_str}")))?;
    let tint = parse_json_argb(
        obj.get(serialization_constants::TINT)
            .ok_or_else(|| ChemicalError::InvalidData("missing chemical tint".into()))?,
    )?;
    let color_rep = match obj.get(serialization_constants::COLOR_REPRESENTATION) {
        Some(v) => parse_json_argb(v)?,
        None => tint,
    };
    let light_level = match obj.get(serialization_constants::LIGHT_LEVEL) {
        Some(v) => {
            let n = v
                .as_u64()
                .ok_or_else(|| ChemicalError::InvalidData("invalid light_level".into()))?;
            u8::try_from(n).map_err(|_| ChemicalError::InvalidLightLevel(u8::MAX))?
        }
        None => 0,
    };
    BasicChemical::from_loaded(icon, tint, color_rep, light_level)
}

fn parse_json_argb(value: &Value) -> Result<u32, ChemicalError> {
    if let Some(s) = value.as_str() {
        return parse_argb_hex(s)
            .ok_or_else(|| ChemicalError::InvalidData(format!("invalid ARGB color: {s}")));
    }
    if let Some(n) = value.as_i64() {
        return Ok(n as u32);
    }
    Err(ChemicalError::InvalidData(
        "expected ARGB string or integer".into(),
    ))
}

/// Returns the Sunrise datapack registry field schema for `mekanism:chemical`.
///
/// Covers the union of Mekanism's carried chemical JSON fields (`mekanism:basic` and
/// `mekanism:enum_color_pigment`) so all carried datapack JSON files load through Sunrise's
/// datapack registry loader. See `docs/gaps/port-a2.md` regarding extensible top-level dispatch
/// for third-party `ChemicalSerializer` types.
pub fn chemical_datapack_fields() -> Vec<DatapackField> {
    vec![
        DatapackField::required(serialization_constants::TYPE, DatapackFieldKind::Identifier),
        DatapackField::optional(serialization_constants::ICON, DatapackFieldKind::Identifier),
        DatapackField::optional(
            serialization_constants::TINT,
            DatapackFieldKind::Text { max_len: 16 },
        ),
        DatapackField::optional(
            serialization_constants::COLOR_REPRESENTATION,
            DatapackFieldKind::Text { max_len: 16 },
        ),
        DatapackField::optional(
            serialization_constants::LIGHT_LEVEL,
            DatapackFieldKind::Int {
                min: 0,
                max: i64::from(MAX_LIGHT_LEVEL),
            },
        ),
        DatapackField::optional(
            serialization_constants::COLOR,
            DatapackFieldKind::Text { max_len: 32 },
        ),
    ]
}

/// Declares the `mekanism:chemical` synced datapack registry on Sunrise's [`Registrar`].
pub fn declare_chemical_datapack_registry(
    r: &mut dyn Registrar,
) -> Result<(), DatapackRegistrationError> {
    r.declare_datapack_registry(
        registries::keys::CHEMICAL,
        DatapackRegistrySync::Required,
        chemical_datapack_fields(),
    )
}

/// Decodes a loaded chemical using the serializer named by its `type`, including addon codecs.
pub fn decode_chemical_datapack_entry(
    host: &dyn Host,
    entry: &DatapackEntry,
) -> Result<Box<dyn Chemical>, ChemicalError> {
    let json = registries::serializer_input(entry).map_err(ChemicalError::InvalidData)?;
    let serializer = registries::serializer(host, CHEMICAL_SERIALIZERS, &json)
        .map_err(ChemicalError::InvalidData)?;
    (serializer.decode)(&json)
}

/// Shared interface for objects referencing a chemical (`mekanism.api.chemical.ChemicalInstance`).
pub trait ChemicalInstance: HasTranslationKey {
    /// JSON/NBT field name for chemical ID (`"id"`, `ChemicalInstance.FIELD_ID`).
    const FIELD_ID: &'static str = serialization_constants::ID;

    /// Returns the chemical's canonical registry [`Identifier`].
    fn chemical_id(&self) -> &Identifier;

    /// Returns `true` if this references [`ids::EMPTY`].
    fn is_empty_chemical(&self) -> bool {
        self.chemical_id().as_str() == ids::EMPTY
    }

    /// Looks up a raw NBT data map value on `mekanism:chemical` for this chemical.
    fn raw_data<'h>(&self, host: &'h dyn Host, map_id: &str) -> Option<&'h Tag> {
        if self.is_empty_chemical() {
            return None;
        }
        data_map_value(
            host,
            registries::keys::CHEMICAL,
            self.chemical_id().as_str(),
            map_id,
        )
        .inspect_err(|error| {
            log::error!(
                "Cannot read chemical data map {map_id} for {}: {error:?}",
                self.chemical_id()
            )
        })
        .ok()
        .flatten()
    }

    /// Returns `true` if this chemical carries a [`ChemicalRadioactivity`] attribute.
    fn is_radioactive(&self, host: &dyn Host) -> bool {
        self.radioactivity_attribute(host).is_some()
    }

    /// Returns radioactivity in Sv/h, or `0.0` if not radioactive.
    fn radioactivity(&self, host: &dyn Host) -> f64 {
        self.radioactivity_attribute(host)
            .map_or(0.0, ChemicalRadioactivity::radioactivity)
    }

    /// Returns fuel energy density per mB, or `0` if not a fuel.
    fn fuel_energy_density(&self, host: &dyn Host) -> i32 {
        self.fuel(host).map_or(0, ChemicalFuel::energy_density)
    }

    /// Returns the [`ChemicalRadioactivity`] attribute, if present.
    fn radioactivity_attribute(&self, host: &dyn Host) -> Option<ChemicalRadioactivity> {
        if self.is_empty_chemical() {
            return None;
        }
        ChemicalRadioactivity::get(host, self.chemical_id().as_str())
            .inspect_err(|error| {
                log::error!(
                    "Cannot read ChemicalRadioactivity for {}: {error:?}",
                    self.chemical_id()
                )
            })
            .ok()
            .flatten()
    }

    /// Returns the [`ChemicalFuel`] attribute, if present.
    fn fuel(&self, host: &dyn Host) -> Option<ChemicalFuel> {
        if self.is_empty_chemical() {
            return None;
        }
        ChemicalFuel::get(host, self.chemical_id().as_str())
            .inspect_err(|error| {
                log::error!(
                    "Cannot read ChemicalFuel for {}: {error:?}",
                    self.chemical_id()
                )
            })
            .ok()
            .flatten()
    }

    /// Returns the [`CooledCoolant`] attribute, if present.
    fn cooled_coolant(&self, host: &dyn Host) -> Option<CooledCoolant> {
        if self.is_empty_chemical() {
            return None;
        }
        CooledCoolant::get(host, self.chemical_id().as_str())
            .inspect_err(|error| {
                log::error!(
                    "Cannot read CooledCoolant for {}: {error:?}",
                    self.chemical_id()
                )
            })
            .ok()
            .flatten()
    }

    /// Returns the [`HeatedCoolant`] attribute, if present.
    fn heated_coolant(&self, host: &dyn Host) -> Option<HeatedCoolant> {
        if self.is_empty_chemical() {
            return None;
        }
        HeatedCoolant::get(host, self.chemical_id().as_str())
            .inspect_err(|error| {
                log::error!(
                    "Cannot read HeatedCoolant for {}: {error:?}",
                    self.chemical_id()
                )
            })
            .ok()
            .flatten()
    }
}

/// [`ChemicalInstance`] carrying an integer amount (`mekanism.api.chemical.SizedChemicalInstance`).
pub trait SizedChemicalInstance: ChemicalInstance {
    /// JSON/NBT field name for stack amount (`"amount"`, `SizedChemicalInstance.FIELD_AMOUNT`).
    const FIELD_AMOUNT: &'static str = serialization_constants::AMOUNT;

    /// Returns the amount (`0` when empty).
    fn amount(&self) -> i32;
}

/// Non-empty chemical transfer resource (`mekanism.api.chemical.ChemicalResource`), parallel to
/// [`mod_api::ItemResource`] and [`mod_api::FluidResource`].
///
/// Emptiness is represented by `Option<ChemicalResource>` in [`ResourceHandler<ChemicalResource>`]
/// and [`LargeResourceStack<ChemicalResource>`].
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, mod_api::Wire)]
pub struct ChemicalResource {
    id: Identifier,
}

impl Hash for ChemicalResource {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.namespace().hash(state);
        self.id.path().hash(state);
    }
}

impl ChemicalResource {
    /// Wraps `id` as a non-empty [`ChemicalResource`], returning `None` if `id` is `mekanism:empty`.
    pub fn of(id: Identifier) -> Option<Self> {
        if id.as_str() == ids::EMPTY {
            None
        } else {
            Some(Self { id })
        }
    }

    /// Parses a chemical ID string, returning `None` if invalid or `mekanism:empty`.
    pub fn parse(raw: &str) -> Option<Self> {
        let id = Identifier::parse(raw).ok()?;
        Self::of(id)
    }

    /// Extracts the resource from a [`ChemicalStack`], returning `None` if empty.
    pub fn from_stack(stack: &ChemicalStack) -> Option<Self> {
        if stack.is_empty() {
            None
        } else {
            Self::of(stack.chemical_id().clone())
        }
    }

    /// Extracts the resource from a non-empty [`ChemicalStackTemplate`].
    pub fn from_template(template: &ChemicalStackTemplate) -> Self {
        Self {
            id: template.chemical.clone(),
        }
    }

    /// Returns the chemical's registry [`Identifier`].
    pub const fn id(&self) -> &Identifier {
        &self.id
    }

    /// Builds a [`ChemicalStack`] with `amount` (`>= 0`, `ChemicalResource#toStack`).
    pub fn to_stack(&self, amount: i32) -> Result<ChemicalStack, PreconditionError> {
        check_non_negative_i64(i64::from(amount))?;
        if amount == 0 {
            Ok(ChemicalStack::empty())
        } else {
            Ok(ChemicalStack::new(self.id.clone(), amount))
        }
    }

    /// Returns `true` if `stack` holds this chemical.
    pub fn matches_stack(&self, stack: &ChemicalStack) -> bool {
        !stack.is_empty() && stack.chemical_id() == &self.id
    }

    /// Returns `true` if `template` holds this chemical.
    pub fn matches_template(&self, template: Option<&ChemicalStackTemplate>) -> bool {
        template.is_some_and(|t| t.chemical == self.id)
    }
}

impl fmt::Display for ChemicalResource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.id.fmt(f)
    }
}

impl HasTranslationKey for ChemicalResource {
    fn translation_key(&self) -> &str {
        // Note: HasTranslationKey returns &str; use `translated_name` or `chemical::translation_key`
        // for owned `chemical.<ns>.<path>` strings.
        self.id.as_str()
    }

    fn translated_name(&self) -> Text {
        translated_name(&self.id)
    }
}

impl ChemicalInstance for ChemicalResource {
    fn chemical_id(&self) -> &Identifier {
        &self.id
    }
}

impl Serialize for ChemicalResource {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.id.as_str().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ChemicalResource {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        let id = Identifier::parse(&raw)
            .map_err(|_| serde::de::Error::custom(format!("invalid chemical id: {raw}")))?;
        Self::of(id)
            .ok_or_else(|| serde::de::Error::custom(format!("Chemical must not be {}", ids::EMPTY)))
    }
}

/// NBT tag codec for [`ChemicalResource`] (`LargeResourceStack.CHEMICAL_HELPER`).
#[derive(Clone, Copy, Debug, Default)]
pub struct ChemicalResourceCodec;

impl ResourceTagCodec<ChemicalResource> for ChemicalResourceCodec {
    fn encode_resource(&self, _host: &dyn Host, resource: &ChemicalResource) -> Option<Tag> {
        Some(Tag::String(JavaString::from(resource.id.as_str())))
    }

    fn decode_resource(&self, _host: &dyn Host, tag: &Tag) -> Option<ChemicalResource> {
        let Tag::String(s) = tag else {
            return None;
        };
        ChemicalResource::parse(&s.to_string_lossy())
    }
}

/// Mutable chemical stack with integer amount (`mekanism.api.chemical.ChemicalStack`).
#[derive(Clone, Debug, mod_api::Wire)]
pub struct ChemicalStack {
    chemical: Identifier,
    amount: i32,
}

impl Default for ChemicalStack {
    fn default() -> Self {
        Self::empty()
    }
}

impl ChemicalStack {
    /// Returns an empty [`ChemicalStack`] (`mekanism:empty`, `0`).
    pub fn empty() -> Self {
        Self {
            chemical: Identifier::parse(ids::EMPTY).expect("empty chemical id is valid"),
            amount: 0,
        }
    }

    /// Creates a [`ChemicalStack`] from `chemical` and `amount` (`<= 0` or `mekanism:empty` is
    /// treated as empty).
    pub fn new(chemical: Identifier, amount: i32) -> Self {
        if amount <= 0 || chemical.as_str() == ids::EMPTY {
            Self::empty()
        } else {
            Self { chemical, amount }
        }
    }

    /// Returns `true` if this stack is empty (`chemical == mekanism:empty` or `amount <= 0`).
    pub fn is_empty(&self) -> bool {
        self.amount <= 0 || self.chemical.as_str() == ids::EMPTY
    }

    /// Sets this stack's amount (`ChemicalStack#setAmount`).
    pub fn set_amount(&mut self, amount: i32) {
        self.amount = amount;
    }

    /// Caps this stack's amount at `limit` (`ChemicalStack#limitSize`).
    pub fn limit_size(&mut self, limit: i32) {
        if !self.is_empty() && self.amount() > limit {
            self.set_amount(limit);
        }
    }

    /// Grows this stack's amount by `delta` (`ChemicalStack#grow`).
    pub fn grow(&mut self, delta: i32) {
        self.amount = self.amount.wrapping_add(delta);
    }

    /// Shrinks this stack's amount by `delta` (`ChemicalStack#shrink`).
    pub fn shrink(&mut self, delta: i32) {
        self.amount = self.amount.wrapping_sub(delta);
    }

    /// Returns a copy with `amount` (`ChemicalStack#copyWithAmount`).
    pub fn copy_with_amount(&self, amount: i32) -> Self {
        if self.is_empty() || amount <= 0 {
            Self::empty()
        } else {
            Self::new(self.chemical.clone(), amount)
        }
    }

    /// Splits off up to `amount` from this stack (`ChemicalStack#split`).
    pub fn split(&mut self, amount: i32) -> Self {
        let taken = amount.min(self.amount());
        let split = self.copy_with_amount(taken);
        self.shrink(taken);
        split
    }

    /// Copies this stack and clears its amount to `0` (`ChemicalStack#copyAndClear`).
    pub fn copy_and_clear(&mut self) -> Self {
        if self.is_empty() {
            return Self::empty();
        }
        let copy = self.clone();
        self.set_amount(0);
        copy
    }

    /// Returns `true` if both stacks have the same chemical identity (ignoring amount).
    pub fn is_same_chemical(first: &Self, second: &Self) -> bool {
        if first.is_empty() {
            second.is_empty()
        } else if second.is_empty() {
            false
        } else {
            first.chemical == second.chemical
        }
    }

    /// Builds GUI tooltip lines (`ChemicalStack#getTooltipLines`), including attribute lines,
    /// an optional [`ChemicalTooltipEvent`] listener hook, and advanced registry name.
    pub fn tooltip_lines(
        &self,
        ctx: &ChemicalTooltipContext<'_>,
        player: Option<PlayerRef>,
        post_event: Option<&mut dyn FnMut(&mut ChemicalTooltipEvent)>,
    ) -> Vec<Text> {
        let mut lines = vec![translated_name(self.chemical_id())];
        if !self.is_empty() {
            let id = self.chemical_id();
            for (_type_id, attr) in datamaps::chemical_attributes_for(ctx.host, id.as_str()) {
                attr.collect_tooltips(id, ctx, &mut lines);
            }
            if let Some(post) = post_event {
                let mut event = ChemicalTooltipEvent::new(self.clone(), player, lines, ctx.flags);
                post(&mut event);
                lines = event.tooltip;
            }
        }
        if ctx.flags.advanced {
            lines.push(build(&[
                TextArg::Formatting(ChatFormatting::DarkGray),
                TextArg::Str(self.chemical_id().to_string()),
            ]));
        }
        lines
    }

    /// Encodes as `{ "id": "<chemical>", "amount": <int> }`, or `{}` when empty
    /// (`ChemicalStack.OPTIONAL_CODEC`).
    pub fn to_optional_json(&self) -> Value {
        if self.is_empty() {
            return Value::Object(Map::new());
        }
        let mut map = Map::new();
        map.insert(
            Self::FIELD_ID.to_owned(),
            Value::String(self.chemical.to_string()),
        );
        map.insert(Self::FIELD_AMOUNT.to_owned(), Value::from(self.amount()));
        Value::Object(map)
    }

    /// Decodes from `{}` (empty) or `{ "id": "<chemical>", "amount": <positive int> }`
    /// (`ChemicalStack.OPTIONAL_CODEC`).
    pub fn from_optional_json(value: &Value) -> Result<Self, ChemicalError> {
        let obj = value.as_object().ok_or_else(|| {
            ChemicalError::InvalidData("expected ChemicalStack JSON object".into())
        })?;
        if obj.is_empty() {
            return Ok(Self::empty());
        }
        Self::from_json(value)
    }

    /// Decodes a non-empty stack from `{ "id": "<chemical>", "amount": <positive int> }`
    /// (`ChemicalStack.CODEC`).
    pub fn from_json(value: &Value) -> Result<Self, ChemicalError> {
        let obj = value.as_object().ok_or_else(|| {
            ChemicalError::InvalidData("expected ChemicalStack JSON object".into())
        })?;
        Self::from_fields(
            obj.get(Self::FIELD_ID).and_then(Value::as_str),
            obj.get(Self::FIELD_AMOUNT).and_then(Value::as_i64),
        )
    }

    fn from_fields(id: Option<&str>, amount: Option<i64>) -> Result<Self, ChemicalError> {
        let id_str =
            id.ok_or_else(|| ChemicalError::InvalidData("missing chemical stack id".into()))?;
        let id = Identifier::parse(id_str)
            .map_err(|_| ChemicalError::InvalidData(format!("invalid chemical id: {id_str}")))?;
        if id.as_str() == ids::EMPTY {
            return Err(ChemicalError::EmptyChemical);
        }
        let amount = amount
            .and_then(|v| i32::try_from(v).ok())
            .filter(|&v| v > 0)
            .ok_or_else(|| {
                ChemicalError::InvalidData("chemical stack amount must be positive".into())
            })?;
        Ok(Self::new(id, amount))
    }

    /// Decodes a stack with a fixed amount from `{ "id": "<chemical>" }`
    /// (`ChemicalStack.fixedAmountCodec`).
    pub fn from_fixed_amount_json(value: &Value, amount: i32) -> Result<Self, ChemicalError> {
        if amount <= 0 {
            return Err(ChemicalError::EmptyChemical);
        }
        let obj = value.as_object().ok_or_else(|| {
            ChemicalError::InvalidData("expected ChemicalStack JSON object".into())
        })?;
        let id_str = obj
            .get(Self::FIELD_ID)
            .and_then(Value::as_str)
            .ok_or_else(|| ChemicalError::InvalidData("missing chemical stack id".into()))?;
        let id = Identifier::parse(id_str)
            .map_err(|_| ChemicalError::InvalidData(format!("invalid chemical id: {id_str}")))?;
        if id.as_str() == ids::EMPTY {
            return Err(ChemicalError::EmptyChemical);
        }
        Ok(Self::new(id, amount))
    }
}

impl PartialEq for ChemicalStack {
    fn eq(&self, other: &Self) -> bool {
        self.amount() == other.amount() && Self::is_same_chemical(self, other)
    }
}

impl Eq for ChemicalStack {}

impl Hash for ChemicalStack {
    fn hash<H: Hasher>(&self, state: &mut H) {
        if self.is_empty() {
            0_i32.hash(state);
        } else {
            self.chemical.namespace().hash(state);
            self.chemical.path().hash(state);
            self.amount.hash(state);
        }
    }
}

impl fmt::Display for ChemicalStack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.amount(), self.chemical_id())
    }
}

impl HasTranslationKey for ChemicalStack {
    fn translation_key(&self) -> &str {
        self.chemical_id().as_str()
    }

    fn translated_name(&self) -> Text {
        translated_name(self.chemical_id())
    }
}

impl ChemicalInstance for ChemicalStack {
    fn chemical_id(&self) -> &Identifier {
        &self.chemical
    }
}

impl SizedChemicalInstance for ChemicalStack {
    fn amount(&self) -> i32 {
        if self.is_empty() { 0 } else { self.amount }
    }
}

/// Immutable non-empty template for creating [`ChemicalStack`]s
/// (`mekanism.api.chemical.ChemicalStackTemplate`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct ChemicalStackTemplate {
    chemical: Identifier,
    amount: i32,
}

impl Hash for ChemicalStackTemplate {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.chemical.namespace().hash(state);
        self.chemical.path().hash(state);
        self.amount.hash(state);
    }
}

impl ChemicalStackTemplate {
    /// Creates a validated non-empty template (`amount >= 1` and `chemical != mekanism:empty`).
    pub fn new(chemical: Identifier, amount: i32) -> Result<Self, ChemicalError> {
        if amount <= 0 || chemical.as_str() == ids::EMPTY {
            return Err(ChemicalError::EmptyChemical);
        }
        Ok(Self { chemical, amount })
    }

    /// Creates a template from a non-empty [`ChemicalStack`] (`fromNonEmptyStack`).
    pub fn from_non_empty_stack(stack: &ChemicalStack) -> Result<Self, ChemicalError> {
        if stack.is_empty() {
            return Err(ChemicalError::EmptyChemical);
        }
        Self::new(stack.chemical_id().clone(), stack.amount())
    }

    /// Returns a copy with `amount` (`>= 1`).
    pub fn with_amount(&self, amount: i32) -> Result<Self, ChemicalError> {
        if self.amount == amount {
            return Ok(self.clone());
        }
        Self::new(self.chemical.clone(), amount)
    }

    /// Instantiates a [`ChemicalStack`] from this template (`ChemicalStackTemplate#create`).
    pub fn create(&self) -> ChemicalStack {
        ChemicalStack::new(self.chemical.clone(), self.amount)
    }

    /// Decodes from either `{ "id": "...", "amount": n }` or bare string `"<id>"` (defaulting to
    /// [`BUCKET_VOLUME`] = `1000`, matching `ChemicalStackTemplate.CODEC`).
    pub fn from_json(value: &mod_api::serde_json::Value) -> Result<Self, ChemicalError> {
        // Recipes use the SDK's JSON type. Save data uses our own Serde build.
        if let Some(s) = value.as_str() {
            return Self::from_id(s);
        }
        let obj = value.as_object().ok_or_else(|| {
            ChemicalError::InvalidData("expected ChemicalStack JSON object".into())
        })?;
        let stack = ChemicalStack::from_fields(
            obj.get(Self::FIELD_ID).and_then(|value| value.as_str()),
            obj.get(Self::FIELD_AMOUNT).and_then(|value| value.as_i64()),
        )?;
        Self::from_non_empty_stack(&stack)
    }

    fn from_id(s: &str) -> Result<Self, ChemicalError> {
        let id = Identifier::parse(s)
            .map_err(|_| ChemicalError::InvalidData(format!("invalid chemical id: {s}")))?;
        Self::new(id, BUCKET_VOLUME)
    }

    /// Decodes with a fixed amount from `{ "id": "<chemical>" }` (`fixedAmountCodec`).
    pub fn from_fixed_amount_json(value: &Value, amount: i32) -> Result<Self, ChemicalError> {
        let stack = ChemicalStack::from_fixed_amount_json(value, amount)?;
        Self::from_non_empty_stack(&stack)
    }
}

impl HasTranslationKey for ChemicalStackTemplate {
    fn translation_key(&self) -> &str {
        self.chemical.as_str()
    }

    fn translated_name(&self) -> Text {
        translated_name(&self.chemical)
    }
}

impl ChemicalInstance for ChemicalStackTemplate {
    fn chemical_id(&self) -> &Identifier {
        &self.chemical
    }
}

impl SizedChemicalInstance for ChemicalStackTemplate {
    fn amount(&self) -> i32 {
        self.amount
    }
}

impl Serialize for ChemicalStackTemplate {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(2))?;
        map.serialize_entry(Self::FIELD_ID, self.chemical.as_str())?;
        map.serialize_entry(Self::FIELD_AMOUNT, &self.amount)?;
        map.end()
    }
}

impl<'de> Deserialize<'de> for ChemicalStackTemplate {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        match value.as_str() {
            Some(id) => Self::from_id(id),
            None => ChemicalStack::from_json(&value)
                .and_then(|stack| Self::from_non_empty_stack(&stack)),
        }
        .map_err(serde::de::Error::custom)
    }
}

/// Fired when gathering tooltip lines for a [`ChemicalStack`]
/// (`mekanism.api.chemical.ChemicalTooltipEvent`).
#[derive(mod_api::Event)]
#[event(id = "mekanism:chemical_tooltip")]
#[non_exhaustive]
pub struct ChemicalTooltipEvent {
    /// Chemical stack whose tooltip is being built.
    pub chemical_stack: ChemicalStack,
    /// Viewing player, or `None` when gathering tooltips during startup/search-tree population.
    pub player: Option<PlayerRef>,
    /// Mutable tooltip lines.
    pub tooltip: Vec<Text>,
    /// Tooltip display flags (advanced / creative / shift).
    pub flags: TooltipFlags,
}

impl ChemicalTooltipEvent {
    /// Creates a new [`ChemicalTooltipEvent`].
    pub fn new(
        chemical_stack: ChemicalStack,
        player: Option<PlayerRef>,
        tooltip: Vec<Text>,
        flags: TooltipFlags,
    ) -> Self {
        Self {
            chemical_stack,
            player,
            tooltip,
            flags,
        }
    }
}

/// Validates whether a chemical's data-map attributes are acceptable for a tank
/// (`mekanism.api.chemical.ChemicalAttributeValidator`).
pub trait ChemicalAttributeValidator: Send + Sync {
    /// Returns `true` if `attribute` is accepted by this validator.
    fn validate(&self, attribute: &dyn ChemicalAttribute) -> bool;

    /// Checks every registered chemical attribute attached to `resource` on `host`
    /// (`ChemicalAttributeValidator#process`).
    fn process(&self, host: &dyn Host, resource: &ChemicalResource) -> bool {
        for (_type_id, attr) in datamaps::chemical_attributes_for(host, resource.id().as_str()) {
            if !self.validate(attr.as_ref()) {
                return false;
            }
        }
        true
    }
}

/// Default validator accepting only attributes where `needs_validation() == false`
/// (`ChemicalAttributeValidator.DEFAULT`).
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultAttributeValidator;

impl ChemicalAttributeValidator for DefaultAttributeValidator {
    fn validate(&self, attribute: &dyn ChemicalAttribute) -> bool {
        !attribute.needs_validation()
    }
}

/// Permissive validator accepting every chemical regardless of attributes
/// (`ChemicalAttributeValidator.ALWAYS_ALLOW`).
#[derive(Clone, Copy, Debug, Default)]
pub struct AlwaysAllowAttributeValidator;

impl ChemicalAttributeValidator for AlwaysAllowAttributeValidator {
    fn validate(&self, _attribute: &dyn ChemicalAttribute) -> bool {
        true
    }

    fn process(&self, _host: &dyn Host, _resource: &ChemicalResource) -> bool {
        true
    }
}

/// Attribute validator allowing an explicit set of concrete attribute [`TypeId`]s
/// (`ChemicalAttributeValidator.SimpleAttributeValidator`).
#[derive(Clone, Debug)]
pub struct SimpleAttributeValidator {
    valid_types: HashSet<TypeId>,
    allow_no_validation: bool,
}

impl SimpleAttributeValidator {
    /// Accepts attributes that do not need validation plus any type in `valid_types`
    /// (`ChemicalAttributeValidator.create`).
    pub fn create(valid_types: impl IntoIterator<Item = TypeId>) -> Self {
        Self {
            valid_types: valid_types.into_iter().collect(),
            allow_no_validation: true,
        }
    }

    /// Accepts only attributes whose concrete [`TypeId`] is in `valid_types`
    /// (`ChemicalAttributeValidator.createStrict`).
    pub fn create_strict(valid_types: impl IntoIterator<Item = TypeId>) -> Self {
        Self {
            valid_types: valid_types.into_iter().collect(),
            allow_no_validation: false,
        }
    }
}

impl ChemicalAttributeValidator for SimpleAttributeValidator {
    fn validate(&self, attribute: &dyn ChemicalAttribute) -> bool {
        (self.allow_no_validation && !attribute.needs_validation())
            || self.valid_types.contains(&attribute.as_any().type_id())
    }
}

/// Resource container storing [`ChemicalResource`]s (`mekanism.api.chemical.IChemicalTank`).
pub trait ChemicalTank: ResourceContainer<ChemicalResource> {
    /// Returns the attribute validator governing this tank (defaults to
    /// [`DefaultAttributeValidator`]).
    fn attribute_validator(&self) -> &dyn ChemicalAttributeValidator {
        &DefaultAttributeValidator
    }
}

/// Multi-tank chemical handler (`IMekanismResourceHandler<ChemicalResource, IChemicalTank>`).
pub trait MekanismChemicalHandler: MekanismResourceHandler<ChemicalResource> {}

impl<T: MekanismResourceHandler<ChemicalResource>> MekanismChemicalHandler for T {}

/// Standard transactional chemical tank (`mekanism.api.chemical.BasicChemicalTank`).
pub struct BasicChemicalTank {
    inner: Arc<BasicResourceContainer<ChemicalResource>>,
    attribute_validator: Arc<dyn ChemicalAttributeValidator>,
}

impl BasicChemicalTank {
    /// Creates a tank with default attribute validation (`BasicChemicalTank.create(capacity, listener)`).
    pub fn create(
        capacity: i64,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        Self::create_with_validator(capacity, None, listener)
    }

    /// Creates a tank with an optional custom [`ChemicalAttributeValidator`].
    pub fn create_with_validator(
        capacity: i64,
        attribute_validator: Option<Arc<dyn ChemicalAttributeValidator>>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        Self::create_full(
            capacity,
            |_, _| true,
            |_, _| true,
            |_, _| true,
            None,
            None,
            attribute_validator,
            listener,
        )
    }

    /// Creates a tank accepting chemicals with any attributes (`BasicChemicalTank.createAllValid`).
    pub fn create_all_valid(
        capacity: i64,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        Self::create_with_validator(
            capacity,
            Some(Arc::new(AlwaysAllowAttributeValidator)),
            listener,
        )
    }

    /// Creates a tank with a chemical validator predicate and default attribute validation.
    pub fn create_filtered(
        capacity: i64,
        validator: impl Fn(&dyn Host, &ChemicalResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        Self::create_full(
            capacity,
            |_, _| true,
            |_, _| true,
            validator,
            None,
            None,
            None,
            listener,
        )
    }

    /// Creates an input tank (blocks external extraction; `BasicChemicalTank.input`).
    pub fn input(
        capacity: i64,
        validator: impl Fn(&dyn Host, &ChemicalResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        Self::input_with_insert(capacity, |_, _| true, validator, listener)
    }

    /// Creates an input tank with custom insertion predicate (blocks external extraction).
    pub fn input_with_insert(
        capacity: i64,
        can_insert: impl Fn(&ChemicalResource, AutomationType) -> bool + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &ChemicalResource) -> bool + Send + Sync + 'static,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        Self::create_full(
            capacity,
            not_external,
            can_insert,
            validator,
            None,
            None,
            None,
            listener,
        )
    }

    /// Creates an output tank (internal insertion only, all attributes allowed;
    /// `BasicChemicalTank.output`).
    pub fn output(
        capacity: i64,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        Self::create_full(
            capacity,
            |_, _| true,
            internal_only,
            |_, _| true,
            None,
            None,
            Some(Arc::new(AlwaysAllowAttributeValidator)),
            listener,
        )
    }

    /// Full constructor matching the 8-argument `BasicChemicalTank.create` factory.
    #[allow(clippy::too_many_arguments)]
    pub fn create_full(
        capacity: i64,
        can_extract: impl Fn(&ChemicalResource, AutomationType) -> bool + Send + Sync + 'static,
        can_insert: impl Fn(&ChemicalResource, AutomationType) -> bool + Send + Sync + 'static,
        validator: impl Fn(&dyn Host, &ChemicalResource) -> bool + Send + Sync + 'static,
        insertion_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        extraction_rate_limiter: Option<Box<dyn RateLimitTracker>>,
        attribute_validator: Option<Arc<dyn ChemicalAttributeValidator>>,
        listener: Option<Arc<dyn ContentsListener>>,
    ) -> Result<Self, PreconditionError> {
        let attr_validator: Arc<dyn ChemicalAttributeValidator> =
            attribute_validator.unwrap_or_else(|| Arc::new(DefaultAttributeValidator));
        let attr_for_check = Arc::clone(&attr_validator);
        let combined_validator = move |host: &dyn Host, res: &ChemicalResource| {
            attr_for_check.process(host, res) && validator(host, res)
        };
        let inner = BasicResourceContainer::new(
            capacity,
            can_extract,
            can_insert,
            combined_validator,
            insertion_rate_limiter,
            extraction_rate_limiter,
            listener,
        )?;
        Ok(Self {
            inner,
            attribute_validator: attr_validator,
        })
    }

    /// Returns the underlying [`BasicResourceContainer`].
    pub fn inner(&self) -> &Arc<BasicResourceContainer<ChemicalResource>> {
        &self.inner
    }
}

impl ResourceContainer<ChemicalResource> for BasicChemicalTank {
    fn as_stack(&self) -> LargeResourceStack<ChemicalResource> {
        self.inner.as_stack()
    }

    fn insert(
        &self,
        resource: &ChemicalResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.inner
            .insert(resource, amount, host, tx, automation_type)
    }

    fn extract(
        &self,
        resource: &ChemicalResource,
        amount: i32,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Result<i32, TransferError> {
        self.inner
            .extract(resource, amount, host, tx, automation_type)
    }

    fn capacity_as_long(&self, host: &dyn Host, resource: Option<&ChemicalResource>) -> i64 {
        self.inner.capacity_as_long(host, resource)
    }

    fn is_valid(&self, host: &dyn Host, resource: &ChemicalResource) -> bool {
        self.inner.is_valid(host, resource)
    }

    fn is_current_valid_for_extraction(&self, automation_type: AutomationType) -> bool {
        self.inner.is_current_valid_for_extraction(automation_type)
    }

    fn is_valid_for_insertion(
        &self,
        host: &dyn Host,
        resource: &ChemicalResource,
        automation_type: AutomationType,
    ) -> bool {
        self.inner
            .is_valid_for_insertion(host, resource, automation_type)
    }

    fn set_contents(
        &self,
        contents: LargeResourceStack<ChemicalResource>,
        tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), InvalidTransactionContext> {
        self.inner.set_contents(contents, tx)
    }
}

impl ChemicalTank for BasicChemicalTank {
    fn attribute_validator(&self) -> &dyn ChemicalAttributeValidator {
        self.attribute_validator.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::testing::FakeHost;
    use mod_api::{Compound, HostTransaction};

    #[test]
    fn chemical_ids_and_slurries_match_mekanism_10_8() {
        assert_eq!(ids::EMPTY, "mekanism:empty");
        assert_eq!(ids::HYDROGEN, "mekanism:hydrogen");
        assert_eq!(ids::DEUTERIUM, "mekanismgenerators:deuterium");
        assert_eq!(ids::IRON_SLURRY.clean, "mekanism:clean_iron");
        assert_eq!(ids::IRON_SLURRY.dirty, "mekanism:dirty_iron");
        assert_eq!(ids::simple_pigments().red.as_str(), "mekanism:red");
        assert_eq!(ids::simple_pigments().dark_blue.as_str(), "mekanism:blue");
        assert_eq!(
            translation_key(Some(&Identifier::parse(ids::HYDROGEN).unwrap())),
            "chemical.mekanism.hydrogen"
        );
        assert_eq!(translation_key(None), "chemical.unregistered_sadface");
    }

    #[test]
    fn basic_chemical_builder_and_json_roundtrip() {
        let chem = BasicChemical::builder().tint(0xFFFF_FFFF).unwrap().build();
        assert_eq!(chem.icon().as_str(), "mekanism:mek_liquid/liquid");
        assert_eq!(chem.tint(), 0xFFFF_FFFF);
        assert_eq!(chem.color_representation(), 0xFFFF_FFFF);
        assert_eq!(chem.light_level(), 0);

        let hydrogen_json: Value = serde_json::from_str(
            r##"{"type": "mekanism:basic", "icon": "mekanism:mek_liquid/liquid", "tint": "#ffffffff"}"##,
        )
        .unwrap();
        assert_eq!(BasicChemical::from_json(&hydrogen_json).unwrap(), chem);

        // Zero alpha rejected by strict builder.
        assert!(BasicChemical::builder().tint(0x00FF_0000).is_err());
        assert!(BasicChemical::builder().light_level(16).is_err());
    }

    #[test]
    fn chemical_stack_and_template_operations() {
        let h2 = Identifier::parse(ids::HYDROGEN).unwrap();
        assert!(ChemicalResource::of(Identifier::parse(ids::EMPTY).unwrap()).is_none());
        let h2_res = ChemicalResource::of(h2.clone()).unwrap();

        let mut stack = h2_res.to_stack(500).unwrap();
        assert!(!stack.is_empty());
        assert_eq!(stack.amount(), 500);
        let part = stack.split(200);
        assert_eq!(part.amount(), 200);
        assert_eq!(stack.amount(), 300);
        assert!(ChemicalStack::is_same_chemical(&stack, &part));

        // Shorthand template string defaults to 1000 mB (BUCKET_VOLUME).
        let shorthand: ChemicalStackTemplate =
            serde_json::from_str(r#""mekanism:hydrogen""#).unwrap();
        assert_eq!(shorthand.amount(), BUCKET_VOLUME);
        assert_eq!(shorthand.create(), ChemicalStack::new(h2.clone(), 1_000));

        // Optional stack JSON: {} <-> empty.
        assert_eq!(
            ChemicalStack::from_optional_json(&serde_json::json!({})).unwrap(),
            ChemicalStack::empty()
        );
        assert_eq!(
            ChemicalStack::empty().to_optional_json(),
            serde_json::json!({})
        );

        // Rejects empty chemical in strict template.
        assert!(ChemicalStackTemplate::new(Identifier::parse(ids::EMPTY).unwrap(), 100).is_err());
    }

    #[test]
    fn attribute_validator_rejects_radioactive_in_default_tank() {
        let _guard = crate::radiation::RADIATION_ENABLED_TEST_LOCK
            .lock()
            .unwrap();
        let mut data_host = FakeHost::new();
        data_host.data_maps.set(
            registries::keys::CHEMICAL,
            ChemicalRadioactivity::ID,
            &[(ids::PLUTONIUM, Tag::Double(0.02_f64.to_bits()))],
        );
        let plut = ChemicalResource::parse(ids::PLUTONIUM).unwrap();
        let h2 = ChemicalResource::parse(ids::HYDROGEN).unwrap();

        assert!(plut.is_radioactive(&data_host));
        assert!(!h2.is_radioactive(&data_host));

        let default_tank = BasicChemicalTank::create(10_000, None).unwrap();
        assert!(!default_tank.is_valid(&data_host, &plut));
        assert!(default_tank.is_valid(&data_host, &h2));

        let input_tank = BasicChemicalTank::input(10_000, |_, _| true, None).unwrap();
        assert!(!input_tank.is_valid(&data_host, &plut));
        assert!(input_tank.is_valid(&data_host, &h2));
        input_tank
            .set_contents(LargeResourceStack::of(h2.clone(), 50).unwrap(), None)
            .unwrap();
        assert!(!input_tank.is_current_valid_for_extraction(AutomationType::External));
        assert!(input_tank.is_current_valid_for_extraction(AutomationType::Internal));

        let all_valid_tank = BasicChemicalTank::create_all_valid(10_000, None).unwrap();
        assert!(all_valid_tank.is_valid(&data_host, &plut));

        let rad_only =
            SimpleAttributeValidator::create_strict([TypeId::of::<ChemicalRadioactivity>()]);
        assert!(rad_only.process(&data_host, &plut));
    }

    #[test]
    fn output_and_input_chemical_tanks_enforce_automation_rules() {
        let output = BasicChemicalTank::output(1_000, None).unwrap();
        let input = BasicChemicalTank::input(1_000, |_, _| true, None).unwrap();
        let h2 = ChemicalResource::parse(ids::HYDROGEN).unwrap();

        let mut host = FakeHost::new();
        host.transaction(|host, tx| -> Result<(), ()> {
            // Output blocks external insert, allows internal insert + external extract.
            assert_eq!(
                output
                    .insert(&h2, 100, host, tx, AutomationType::External)
                    .unwrap(),
                0
            );
            assert_eq!(
                output
                    .insert(&h2, 100, host, tx, AutomationType::Internal)
                    .unwrap(),
                100
            );
            assert_eq!(
                output
                    .extract(&h2, 40, host, tx, AutomationType::External)
                    .unwrap(),
                40
            );

            // Input allows external insert, blocks external extract, allows internal extract.
            assert_eq!(
                input
                    .insert(&h2, 100, host, tx, AutomationType::External)
                    .unwrap(),
                100
            );
            assert_eq!(
                input
                    .extract(&h2, 40, host, tx, AutomationType::External)
                    .unwrap(),
                0
            );
            assert_eq!(
                input
                    .extract(&h2, 40, host, tx, AutomationType::Internal)
                    .unwrap(),
                40
            );
            Ok(())
        })
        .unwrap();

        assert_eq!(output.amount_as_long(), 60);
        assert_eq!(input.amount_as_long(), 60);
    }

    #[test]
    fn chemical_resource_codec_roundtrips_large_stack_nbt() {
        let host = FakeHost::new();
        let h2 = ChemicalResource::parse(ids::HYDROGEN).unwrap();
        let stack = LargeResourceStack::of(h2, 12_345_678_901).unwrap();
        let mut tag = Compound::new();
        ChemicalResourceCodec.store_non_empty(
            &host,
            &mut tag,
            serialization_constants::STORED,
            &stack,
        );
        let loaded =
            ChemicalResourceCodec.read_or_empty(&host, &tag, serialization_constants::STORED);
        assert_eq!(loaded, stack);
    }
}
