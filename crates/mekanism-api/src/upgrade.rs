// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Datapack-driven machine upgrades (`mekanism.api.upgrade`).

use crate::DynamicItemHelper;
use crate::color_map::SupportsColorMap;
use crate::serialization_constants;
use crate::text::{EnumColor, HasTextComponent, TextColor, translate};
use mod_api::text::{TextContent, TextStyle};
use mod_api::{
    DatapackEntry, DatapackField, DatapackFieldKind, DatapackRegistrationError,
    DatapackRegistrySync, DatapackValue, Identifier, Registrar, Text,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fmt;

/// Declares the synced registry defined by `Upgrade.DIRECT_CODEC`.
pub fn declare_upgrade_datapack_registry(
    r: &mut dyn Registrar,
) -> Result<(), DatapackRegistrationError> {
    use serialization_constants::{COLOR, DESCRIPTION, DISPLAY_NAME, MAX};
    r.declare_datapack_registry(
        crate::registries::keys::UPGRADES,
        DatapackRegistrySync::Required,
        vec![
            DatapackField::required(DISPLAY_NAME, DatapackFieldKind::TextComponent),
            DatapackField::required(DESCRIPTION, DatapackFieldKind::TextComponent),
            DatapackField::required(COLOR, DatapackFieldKind::Text { max_len: u32::MAX }),
            DatapackField::with_default(
                MAX,
                DatapackFieldKind::Int {
                    min: 1,
                    max: i64::from(i32::MAX),
                },
                DatapackValue::Int(1),
            ),
        ],
    )
}

/// Built-in Mekanism upgrade identifiers (`mekanism.api.upgrade.UpgradeIds`).
pub mod ids {
    pub const ANCHOR: &str = "mekanism:anchor";
    pub const CHEMICAL: &str = "mekanism:chemical";
    pub const ENERGY: &str = "mekanism:energy";
    pub const FILTER: &str = "mekanism:filter";
    pub const MUFFLING: &str = "mekanism:muffling";
    pub const SPEED: &str = "mekanism:speed";
    pub const STONE_GENERATOR: &str = "mekanism:stone_generator";
    pub const XP_CONTAINMENT: &str = "mekanism:xp_containment";

    /// All eight built-in upgrade identifiers.
    pub const ALL: [&str; 8] = [
        ANCHOR,
        CHEMICAL,
        ENERGY,
        FILTER,
        MUFFLING,
        SPEED,
        STONE_GENERATOR,
        XP_CONTAINMENT,
    ];
}

/// The members of an upgrade support tag
/// (`data/mekanism/tags/mekanism/upgrade/upgrade_support/*.json`).
///
/// Mekanism resolves a machine's support tag through `Holder#is(TagKey<Upgrade>)` over its own
/// datapack registry, and Sunrise has no registry-tag lookup (`docs/gaps/port-c4.md`), so the
/// eleven tags Mekanism ships are compiled in. Each row is the tag file's `values`, with a `#`
/// reference resolved into the referencing list's order: `default_machine` is `simple_machine`'s
/// two members followed by its own two, exactly as the file's list reads.
///
/// The eleven are the tags `mekanism-blocks`' `upgrade_tags` and `UPGRADE_TAGS_DIGITAL_MINER`
/// declare; `tag` is the tag without its `#` prefix, as `AttributeUpgradeSupport` stores it.
/// `None` for a tag this table does not carry (a pack may ship its own), so a caller keeps its
/// current behaviour.
pub fn tag_members(tag: &str) -> Option<&'static [&'static str]> {
    /// `simple_machine.json`: energy and speed.
    static SIMPLE_MACHINE: [&str; 2] = [ids::ENERGY, ids::SPEED];
    /// `default_machine.json`: `#simple_machine`, muffling, xp_containment.
    static DEFAULT_MACHINE: [&str; 4] =
        [ids::ENERGY, ids::SPEED, ids::MUFFLING, ids::XP_CONTAINMENT];
    /// `default_advanced_machine.json`: `#default_machine`, chemical.
    static DEFAULT_ADVANCED_MACHINE: [&str; 5] = [
        ids::ENERGY,
        ids::SPEED,
        ids::MUFFLING,
        ids::XP_CONTAINMENT,
        ids::CHEMICAL,
    ];
    /// `digital_miner.json`: `#simple_machine`, anchor, stone_generator, xp_containment.
    static DIGITAL_MINER: [&str; 5] = [
        ids::ENERGY,
        ids::SPEED,
        ids::ANCHOR,
        ids::STONE_GENERATOR,
        ids::XP_CONTAINMENT,
    ];
    /// `electric_pump.json`: `#simple_machine` and filter.
    static ELECTRIC_PUMP: [&str; 3] = [ids::ENERGY, ids::SPEED, ids::FILTER];
    /// `dimensional_stabilizer.json`: energy alone.
    static DIMENSIONAL_STABILIZER: [&str; 1] = [ids::ENERGY];
    /// `nucleosynthesizer.json`: muffling and xp_containment.
    static NUCLEOSYNTHESIZER: [&str; 2] = [ids::MUFFLING, ids::XP_CONTAINMENT];
    /// `muffling_only.json`: muffling alone.
    static MUFFLING_ONLY: [&str; 1] = [ids::MUFFLING];
    /// `anchor_only.json`: anchor alone.
    static ANCHOR_ONLY: [&str; 1] = [ids::ANCHOR];
    /// `xp_containment_only.json`: xp_containment alone.
    static XP_CONTAINMENT_ONLY: [&str; 1] = [ids::XP_CONTAINMENT];
    /// `qio_filter_handler.json`: speed alone.
    static QIO_FILTER_HANDLER: [&str; 1] = [ids::SPEED];

    match tag {
        "mekanism:upgrade_support/simple_machine" => Some(&SIMPLE_MACHINE),
        "mekanism:upgrade_support/default_machine" => Some(&DEFAULT_MACHINE),
        "mekanism:upgrade_support/default_advanced_machine" => Some(&DEFAULT_ADVANCED_MACHINE),
        "mekanism:upgrade_support/digital_miner" => Some(&DIGITAL_MINER),
        "mekanism:upgrade_support/electric_pump" => Some(&ELECTRIC_PUMP),
        "mekanism:upgrade_support/dimensional_stabilizer" => Some(&DIMENSIONAL_STABILIZER),
        "mekanism:upgrade_support/nucleosynthesizer" => Some(&NUCLEOSYNTHESIZER),
        "mekanism:upgrade_support/muffling_only" => Some(&MUFFLING_ONLY),
        "mekanism:upgrade_support/anchor_only" => Some(&ANCHOR_ONLY),
        "mekanism:upgrade_support/xp_containment_only" => Some(&XP_CONTAINMENT_ONLY),
        "mekanism:upgrade_support/qio_filter_handler" => Some(&QIO_FILTER_HANDLER),
        _ => None,
    }
}

/// Upgrade display color: either a Mekanism [`EnumColor`] or an explicit [`TextColor`]
/// (ports `Either<EnumColor, TextColor>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UpgradeColor {
    Enum(EnumColor),
    Custom(TextColor),
}

impl UpgradeColor {
    /// Returns the [`TextColor`] for this upgrade.
    pub fn text_color(self) -> TextColor {
        match self {
            Self::Enum(c) => c.text_color(),
            Self::Custom(c) => c,
        }
    }

    /// Returns the opaque ARGB representation (`0xFFRRGGBB`) for this upgrade.
    pub fn argb(self) -> u32 {
        match self {
            Self::Enum(c) => c.packed_color(),
            Self::Custom(c) => c.opaque_argb(),
        }
    }

    /// Parses a string matching `Codec.either(EnumColor.CODEC, TextColor.CODEC)`.
    pub fn parse(raw: &str) -> Option<Self> {
        if let Some(c) = EnumColor::from_serialized_name(raw) {
            return Some(Self::Enum(c));
        }
        TextColor::parse(raw).map(Self::Custom)
    }
}

impl Serialize for UpgradeColor {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Enum(c) => c.serialize(serializer),
            Self::Custom(c) => c.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for UpgradeColor {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::parse(&s)
            .ok_or_else(|| serde::de::Error::custom(format!("invalid upgrade color: {s:?}")))
    }
}

/// Error constructing or decoding an [`Upgrade`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpgradeError {
    /// The level could not read its upgrade registry.
    Registry(mod_api::DatapackReadError),
    /// `max` was `0` (must be `>= 1`).
    NonPositiveMax,
    /// Required JSON field missing or malformed.
    InvalidJson(String),
}

impl fmt::Display for UpgradeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonPositiveMax => {
                f.write_str("Maximum number of upgrades must be a positive integer")
            }
            Self::InvalidJson(msg) => f.write_str(msg),
            Self::Registry(error) => write!(f, "Cannot read upgrade registry: {error:?}"),
        }
    }
}

impl std::error::Error for UpgradeError {}

/// Datapack-defined machine upgrade (`mekanism.api.upgrade.Upgrade`).
#[derive(Clone, Debug, PartialEq)]
pub struct Upgrade {
    display_name: Text,
    description: Text,
    color: UpgradeColor,
    max: u32,
}

impl Upgrade {
    /// Looks up an upgrade in this level's current datapack generation.
    pub fn read(
        host: &dyn mod_api::Host,
        level: mod_api::LevelRef,
        id: &Identifier,
    ) -> Result<Option<Self>, UpgradeError> {
        let mut upgrade = None;
        match level.datapack_read(
            host,
            crate::registries::keys::UPGRADES,
            id.as_str(),
            &mut |entry| {
                upgrade = Some(Self::from_datapack_entry(entry));
            },
        ) {
            Ok(()) => upgrade.transpose(),
            Err(mod_api::DatapackReadError::MissingEntry) => Ok(None),
            Err(error) => Err(UpgradeError::Registry(error)),
        }
    }

    /// Reads the loaded registry value, preserving the engine-decoded components and their styles.
    pub fn from_datapack_entry(entry: &DatapackEntry) -> Result<Self, UpgradeError> {
        use serialization_constants::{COLOR, DESCRIPTION, DISPLAY_NAME, MAX};
        let text = |name| {
            entry
                .get(name)
                .and_then(DatapackValue::as_text_component)
                .cloned()
                .ok_or_else(|| UpgradeError::InvalidJson(format!("invalid {name} component")))
        };
        let color = entry
            .get(COLOR)
            .and_then(DatapackValue::as_text)
            .and_then(UpgradeColor::parse)
            .ok_or_else(|| UpgradeError::InvalidJson("invalid upgrade color".into()))?;
        let max = entry
            .get(MAX)
            .and_then(DatapackValue::as_int)
            .and_then(|n| i32::try_from(n).ok())
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(UpgradeError::NonPositiveMax)?;
        Self::new(text(DISPLAY_NAME)?, text(DESCRIPTION)?, color, max)
    }

    /// Creates an upgrade, validating that `max >= 1`.
    pub fn new(
        display_name: Text,
        description: Text,
        color: UpgradeColor,
        max: u32,
    ) -> Result<Self, UpgradeError> {
        if max == 0 {
            return Err(UpgradeError::NonPositiveMax);
        }
        Ok(Self {
            display_name,
            description,
            color,
            max,
        })
    }

    /// Creates an upgrade from translation keys with `max` stack count.
    pub fn from_keys(
        name_translation_key: &str,
        description_translation_key: &str,
        color: UpgradeColor,
        max: u32,
    ) -> Result<Self, UpgradeError> {
        Self::new(
            translate(name_translation_key),
            translate(description_translation_key),
            color,
            max,
        )
    }

    /// Creates an upgrade for `id` using Mekanism's default translation keys
    /// (`upgrade.<ns>.<path>` and `upgrade.<ns>.<path>.description`).
    pub fn create(id: &Identifier, color: UpgradeColor, max: u32) -> Result<Self, UpgradeError> {
        Self::from_keys(
            &Self::default_translation_key(id),
            &Self::default_description_key(id),
            color,
            max,
        )
    }

    /// Default display name translation key (`upgrade.<ns>.<path>`).
    pub fn default_translation_key(id: &Identifier) -> String {
        format!("upgrade.{}.{}", id.namespace(), id.path())
    }

    /// Default description translation key (`upgrade.<ns>.<path>.description`).
    pub fn default_description_key(id: &Identifier) -> String {
        format!("upgrade.{}.{}.description", id.namespace(), id.path())
    }

    /// Translated display name component.
    pub fn display_name(&self) -> &Text {
        &self.display_name
    }

    /// Translated description component.
    pub fn description(&self) -> &Text {
        &self.description
    }

    /// Raw [`UpgradeColor`].
    pub fn color(&self) -> UpgradeColor {
        self.color
    }

    /// Maximum number of this upgrade installable in one machine (`>= 1`).
    pub fn max(&self) -> u32 {
        self.max
    }

    /// Text color for rendering upgrade info.
    pub fn text_color(&self) -> TextColor {
        self.color.text_color()
    }

    /// Opaque ARGB color representation (`0xFFRRGGBB`).
    pub fn argb(&self) -> u32 {
        self.color.argb()
    }

    /// Returns `true` if more than one of this upgrade can be installed in the same machine.
    pub fn supports_multiple(&self) -> bool {
        self.max > 1
    }

    /// Decodes an [`Upgrade`] from Mekanism's datapack JSON format (`Upgrade.DIRECT_CODEC`).
    ///
    /// Expected JSON fields: `display_name`, `description` (Minecraft text components), `color`
    /// (`EnumColor` prefix or `TextColor`), and optional positive `max` (defaults to `1`).
    pub fn from_json(value: &Value) -> Result<Self, UpgradeError> {
        let obj = value
            .as_object()
            .ok_or_else(|| UpgradeError::InvalidJson("upgrade must be a JSON object".to_owned()))?;
        let display_name = decode_text_json(
            obj.get(serialization_constants::DISPLAY_NAME)
                .ok_or_else(|| UpgradeError::InvalidJson("missing display_name".to_owned()))?,
        )?;
        let description = decode_text_json(
            obj.get(serialization_constants::DESCRIPTION)
                .ok_or_else(|| UpgradeError::InvalidJson("missing description".to_owned()))?,
        )?;
        let color_str = obj
            .get(serialization_constants::COLOR)
            .and_then(Value::as_str)
            .ok_or_else(|| UpgradeError::InvalidJson("missing or non-string color".to_owned()))?;
        let color = UpgradeColor::parse(color_str)
            .ok_or_else(|| UpgradeError::InvalidJson(format!("invalid color: {color_str:?}")))?;
        let max = match obj.get(serialization_constants::MAX) {
            None => 1,
            Some(v) => {
                let raw = v.as_i64().ok_or_else(|| {
                    UpgradeError::InvalidJson("max must be an integer".to_owned())
                })?;
                if raw <= 0 || raw > i64::from(i32::MAX) {
                    return Err(UpgradeError::NonPositiveMax);
                }
                raw as u32
            }
        };
        Self::new(display_name, description, color, max)
    }

    /// Encodes this [`Upgrade`] to Mekanism's datapack JSON format (`Upgrade.DIRECT_CODEC`).
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            serialization_constants::DISPLAY_NAME.to_owned(),
            encode_text_json(&self.display_name),
        );
        map.insert(
            serialization_constants::DESCRIPTION.to_owned(),
            encode_text_json(&self.description),
        );
        map.insert(
            serialization_constants::COLOR.to_owned(),
            Value::String(match self.color {
                UpgradeColor::Enum(c) => c.registry_prefix().to_owned(),
                UpgradeColor::Custom(c) => c.to_hex_string(),
            }),
        );
        map.insert(
            serialization_constants::MAX.to_owned(),
            Value::from(self.max),
        );
        Value::Object(map)
    }
}

impl HasTextComponent for Upgrade {
    fn text_component(&self) -> Text {
        self.display_name.clone()
    }
}

/// Helper trait for creating upgrade item stacks/resources (`mekanism.api.upgrade.IUpgradeHelper`).
pub trait UpgradeHelper: DynamicItemHelper<Entry = Identifier> {}

/// Decodes a subset of Minecraft `ComponentSerialization.CODEC` JSON into `mod_api::Text`
/// (string literal, array of components, or object with `text`/`translate`/`fallback`/`with`/`extra`/style).
fn decode_text_json(value: &Value) -> Result<Text, UpgradeError> {
    match value {
        Value::String(s) => Ok(Text::literal(s)),
        Value::Array(items) => {
            let mut iter = items.iter();
            let Some(first) = iter.next() else {
                return Err(UpgradeError::InvalidJson(
                    "empty text component array".to_owned(),
                ));
            };
            let mut root = decode_text_json(first)?;
            for item in iter {
                root = root.append(decode_text_json(item)?);
            }
            Ok(root)
        }
        Value::Object(obj) => {
            let mut text = if let Some(key) = obj.get("translate").and_then(Value::as_str) {
                let args = match obj.get("with") {
                    Some(Value::Array(arr)) => arr
                        .iter()
                        .map(decode_text_json)
                        .collect::<Result<Vec<_>, _>>()?,
                    Some(_) => {
                        return Err(UpgradeError::InvalidJson(
                            "text 'with' must be an array".to_owned(),
                        ));
                    }
                    None => Vec::new(),
                };
                if let Some(fb) = obj.get("fallback").and_then(Value::as_str) {
                    Text::translate_with_fallback(key, fb, args)
                } else {
                    Text::translate(key, args)
                }
            } else if let Some(lit) = obj.get("text").and_then(Value::as_str) {
                Text::literal(lit)
            } else {
                return Err(UpgradeError::InvalidJson(format!(
                    "unsupported text component JSON: {value}"
                )));
            };

            let mut style = TextStyle::default();
            if let Some(c) = obj.get("color").and_then(Value::as_str) {
                style.color = Some(c.to_owned());
            }
            if let Some(b) = obj.get("bold").and_then(Value::as_bool) {
                style.bold = Some(b);
            }
            if let Some(b) = obj.get("italic").and_then(Value::as_bool) {
                style.italic = Some(b);
            }
            if let Some(b) = obj.get("underlined").and_then(Value::as_bool) {
                style.underlined = Some(b);
            }
            if let Some(b) = obj.get("strikethrough").and_then(Value::as_bool) {
                style.strikethrough = Some(b);
            }
            if let Some(b) = obj.get("obfuscated").and_then(Value::as_bool) {
                style.obfuscated = Some(b);
            }
            text = text.with_style(style);

            if let Some(Value::Array(extra)) = obj.get("extra") {
                for child in extra {
                    text = text.append(decode_text_json(child)?);
                }
            }
            Ok(text)
        }
        _ => Err(UpgradeError::InvalidJson(format!(
            "invalid text component JSON: {value}"
        ))),
    }
}

fn encode_text_json(text: &Text) -> Value {
    let mut map = Map::new();
    match &text.content {
        TextContent::Literal(s) => {
            map.insert("text".to_owned(), Value::String(s.clone()));
        }
        TextContent::Translatable {
            key,
            fallback,
            arguments,
        } => {
            map.insert("translate".to_owned(), Value::String(key.clone()));
            if let Some(fb) = fallback {
                map.insert("fallback".to_owned(), Value::String(fb.clone()));
            }
            if !arguments.is_empty() {
                map.insert(
                    "with".to_owned(),
                    Value::Array(arguments.iter().map(encode_text_json).collect()),
                );
            }
        }
        other => {
            map.insert("text".to_owned(), Value::String(format!("{other:?}")));
        }
    }
    if let Some(c) = &text.style.color {
        map.insert("color".to_owned(), Value::String(c.clone()));
    }
    if let Some(b) = text.style.bold {
        map.insert("bold".to_owned(), Value::Bool(b));
    }
    if let Some(b) = text.style.italic {
        map.insert("italic".to_owned(), Value::Bool(b));
    }
    if let Some(b) = text.style.underlined {
        map.insert("underlined".to_owned(), Value::Bool(b));
    }
    if let Some(b) = text.style.strikethrough {
        map.insert("strikethrough".to_owned(), Value::Bool(b));
    }
    if let Some(b) = text.style.obfuscated {
        map.insert("obfuscated".to_owned(), Value::Bool(b));
    }
    if !text.children.is_empty() {
        map.insert(
            "extra".to_owned(),
            Value::Array(text.children.iter().map(encode_text_json).collect()),
        );
    }
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn decodes_all_eight_mekanism_upgrade_json_specs() {
        // Exact data from src/datagen/generated/mekanism/data/mekanism/mekanism/upgrade/*.json
        let specs = [
            (ids::ANCHOR, "green", EnumColor::DarkGreen, 1),
            (ids::CHEMICAL, "yellow", EnumColor::Yellow, 8),
            (ids::ENERGY, "lime", EnumColor::BrightGreen, 8),
            (ids::FILTER, "cyan", EnumColor::DarkAqua, 1),
            (ids::MUFFLING, "light_blue", EnumColor::Indigo, 1),
            (ids::SPEED, "red", EnumColor::Red, 8),
            (ids::STONE_GENERATOR, "orange", EnumColor::Orange, 1),
            (ids::XP_CONTAINMENT, "lime", EnumColor::BrightGreen, 1),
        ];

        for (raw_id, color_name, expected_color, expected_max) in specs {
            let id = Identifier::parse(raw_id).unwrap();
            let name_key = Upgrade::default_translation_key(&id);
            let desc_key = Upgrade::default_description_key(&id);
            let payload = json!({
                "color": color_name,
                "description": { "translate": desc_key },
                "display_name": { "translate": name_key },
                "max": expected_max,
            });
            let upgrade = Upgrade::from_json(&payload).unwrap();
            assert_eq!(upgrade.color(), UpgradeColor::Enum(expected_color));
            assert_eq!(upgrade.max(), expected_max);
            assert_eq!(upgrade.supports_multiple(), expected_max > 1);
            assert_eq!(
                upgrade,
                Upgrade::create(&id, UpgradeColor::Enum(expected_color), expected_max).unwrap()
            );
            // Round-trip through JSON
            let roundtrip = Upgrade::from_json(&upgrade.to_json()).unwrap();
            assert_eq!(roundtrip, upgrade);
        }
    }

    #[test]
    fn loaded_upgrade_keeps_pack_components_and_limit() {
        // Upgrade.java:38–43 reads both components and the positive max from the pack.
        // The shipped speed.json uses upgrade.mekanism.speed and max 8.
        let name = Text::translate("pack.speed", vec![Text::literal("III")]);
        let desc = Text::translate_with_fallback("pack.speed.description", "Overdrive", vec![]);
        let entry = DatapackEntry {
            values: vec![
                (
                    "display_name".into(),
                    DatapackValue::text_component(name.clone()),
                ),
                (
                    "description".into(),
                    DatapackValue::text_component(desc.clone()),
                ),
                ("color".into(), DatapackValue::Text("cyan".into())),
                ("max".into(), DatapackValue::Int(3)),
            ],
        };
        let upgrade = Upgrade::from_datapack_entry(&entry).unwrap();
        assert_eq!(upgrade.display_name(), &name);
        assert_eq!(upgrade.description(), &desc);
        assert_eq!(upgrade.max(), 3);
        assert_eq!(upgrade.color(), UpgradeColor::Enum(EnumColor::DarkAqua));
    }

    #[test]
    fn rejects_zero_max_and_defaults_missing_max_to_one() {
        let id = Identifier::parse(ids::SPEED).unwrap();
        assert_eq!(
            Upgrade::create(&id, UpgradeColor::Enum(EnumColor::Red), 0),
            Err(UpgradeError::NonPositiveMax)
        );
        let custom = Upgrade::from_json(&json!({
            "color": "#123456",
            "display_name": "Custom",
            "description": "Custom desc",
        }))
        .unwrap();
        assert_eq!(custom.max(), 1);
        assert_eq!(
            custom.color(),
            UpgradeColor::Custom(TextColor::from_rgb(0x123456))
        );
        assert_eq!(custom.argb(), 0xFF12_3456);
    }

    /// Every compiled-in support tag is its tag file's `values`, with a `#` reference resolved
    /// into the referencing list.
    ///
    /// Expected values are
    /// `src/datagen/generated/mekanism/data/mekanism/tags/mekanism/upgrade/upgrade_support/*.json`;
    /// each assertion names the file(s) it copies.
    #[test]
    fn every_support_tag_is_its_files_values() {
        // `simple_machine.json`: `["mekanism:energy", "mekanism:speed"]`.
        assert_eq!(
            tag_members("mekanism:upgrade_support/simple_machine"),
            Some(&[ids::ENERGY, ids::SPEED] as &[&str])
        );
        // `default_machine.json`: `["#mekanism:upgrade_support/simple_machine",
        // "mekanism:muffling", "mekanism:xp_containment"]`, the reference resolved from
        // `simple_machine.json`.
        assert_eq!(
            tag_members("mekanism:upgrade_support/default_machine"),
            Some(&[ids::ENERGY, ids::SPEED, ids::MUFFLING, ids::XP_CONTAINMENT] as &[&str])
        );
        // `default_advanced_machine.json`: `["#mekanism:upgrade_support/default_machine",
        // "mekanism:chemical"]`, the reference resolved from `default_machine.json`.
        assert_eq!(
            tag_members("mekanism:upgrade_support/default_advanced_machine"),
            Some(&[
                ids::ENERGY,
                ids::SPEED,
                ids::MUFFLING,
                ids::XP_CONTAINMENT,
                ids::CHEMICAL,
            ] as &[&str])
        );
        // `digital_miner.json`: `["#mekanism:upgrade_support/simple_machine", "mekanism:anchor",
        // "mekanism:stone_generator", "mekanism:xp_containment"]`.
        assert_eq!(
            tag_members("mekanism:upgrade_support/digital_miner"),
            Some(&[
                ids::ENERGY,
                ids::SPEED,
                ids::ANCHOR,
                ids::STONE_GENERATOR,
                ids::XP_CONTAINMENT,
            ] as &[&str])
        );
        // `electric_pump.json`: `["#mekanism:upgrade_support/simple_machine", "mekanism:filter"]`.
        assert_eq!(
            tag_members("mekanism:upgrade_support/electric_pump"),
            Some(&[ids::ENERGY, ids::SPEED, ids::FILTER] as &[&str])
        );
        // `dimensional_stabilizer.json`: `["mekanism:energy"]`.
        assert_eq!(
            tag_members("mekanism:upgrade_support/dimensional_stabilizer"),
            Some(&[ids::ENERGY] as &[&str])
        );
        // `nucleosynthesizer.json`: `["mekanism:muffling", "mekanism:xp_containment"]`.
        assert_eq!(
            tag_members("mekanism:upgrade_support/nucleosynthesizer"),
            Some(&[ids::MUFFLING, ids::XP_CONTAINMENT] as &[&str])
        );
        // `muffling_only.json`: `["mekanism:muffling"]`.
        assert_eq!(
            tag_members("mekanism:upgrade_support/muffling_only"),
            Some(&[ids::MUFFLING] as &[&str])
        );
        // `anchor_only.json`: `["mekanism:anchor"]`.
        assert_eq!(
            tag_members("mekanism:upgrade_support/anchor_only"),
            Some(&[ids::ANCHOR] as &[&str])
        );
        // `xp_containment_only.json`: `["mekanism:xp_containment"]`.
        assert_eq!(
            tag_members("mekanism:upgrade_support/xp_containment_only"),
            Some(&[ids::XP_CONTAINMENT] as &[&str])
        );
        // `qio_filter_handler.json`: `["mekanism:speed"]`.
        assert_eq!(
            tag_members("mekanism:upgrade_support/qio_filter_handler"),
            Some(&[ids::SPEED] as &[&str])
        );
    }

    /// A tag the table does not carry is a pack's own: the caller keeps its behaviour instead of
    /// guessing members (`HolderGetter` in Java would have resolved it).
    #[test]
    fn an_unknown_support_tag_has_no_members() {
        assert_eq!(tag_members("mekanism:upgrade_support/a_packs_own"), None);
        assert_eq!(tag_members(""), None);
        // The tag is stored without a `#`; the tag-file form is not a row.
        assert_eq!(
            tag_members("#mekanism:upgrade_support/simple_machine"),
            None
        );
    }
}
