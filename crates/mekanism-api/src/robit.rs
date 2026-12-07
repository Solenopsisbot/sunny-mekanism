// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Robit entity interface, datapack-backed Robit skins, and skin codecs (`mekanism.api.robit`).

use crate::registries;
use crate::security::SecurityObject;
use crate::serialization_constants;
use crate::text::translate;
use mod_api::{
    DatapackEntry, DatapackField, DatapackFieldKind, DatapackRegistrationError,
    DatapackRegistrySync, GlobalPos, Host, Identifier, PlayerRef, Registrar, RegistryKey,
    ServerHost, Text,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::any::Any;
use std::fmt;

/// Static custom registry key for [`RobitSkinSerializer`] (`mekanism:robit_skin_serializer`).
pub const ROBIT_SKIN_SERIALIZERS: RegistryKey<RobitSkinSerializer> =
    RegistryKey::new(registries::keys::ROBIT_SKIN_SERIALIZERS);

/// Canonical serializer ID for [`BasicRobitSkin`] (`mekanism:basic`).
pub const BASIC_SERIALIZER_ID: &str = "mekanism:basic";

/// Canonical serializer ID for [`AdvancementBasedRobitSkin`] (`mekanism:advancement_based`).
pub const ADVANCEMENT_BASED_SERIALIZER_ID: &str = "mekanism:advancement_based";

/// Default base Robit skin ID (`MekanismRobitSkins.BASE`, `mekanism:robit`).
pub const BASE_SKIN_ID: &str = "mekanism:robit";

/// Texture atlas identifier used for Robit skin textures (`RobitSkin.java:51`).
pub const ROBIT_ATLAS_ID: &str = "mekanism:entity/robit";

/// Canonical data component ID for a Robit item's custom name (`MekanismDataComponents.ROBIT_NAME`).
pub const ROBIT_NAME_COMPONENT_ID: &str = "mekanism:robit_name";

/// Canonical data component ID for a Robit item's skin key (`MekanismDataComponents.ROBIT_SKIN`).
pub const ROBIT_SKIN_COMPONENT_ID: &str = "mekanism:robit_skin";

/// Errors returned while constructing or decoding a [`RobitSkin`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RobitSkinError {
    /// Skin declared zero textures (at least one texture is required).
    EmptyTextures,
    /// JSON or datapack entry failed decoding.
    InvalidData(String),
}

impl fmt::Display for RobitSkinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyTextures => f.write_str("There must be at least one texture specified."),
            Self::InvalidData(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for RobitSkinError {}

/// Returns the canonical translation key for a [`RobitSkin`] ID (`robit_skin.<ns>.<path>`,
/// matching `RobitSkin#getTranslationKey`).
pub fn translation_key(skin_id: &Identifier) -> String {
    format!("robit_skin.{}.{}", skin_id.namespace(), skin_id.path())
}

/// Returns the translated display name for a [`RobitSkin`] ID (`RobitSkin#getTranslatedName`).
pub fn translated_name(skin_id: &Identifier) -> Text {
    translate(&translation_key(skin_id))
}

/// Datapack-defined Robit skin descriptor (`mekanism.api.robit.RobitSkin`).
pub trait RobitSkin: Send + Sync {
    /// Serializer identifier registered in [`ROBIT_SKIN_SERIALIZERS`].
    fn serializer_id(&self) -> Identifier;

    /// Custom model location relative to `models/` (e.g. `mekanism:robit/robit_allay`), or `None`
    /// to use the default Robit model.
    fn custom_model(&self) -> Option<&Identifier> {
        None
    }

    /// Non-empty ordered list of textures cycled every 3 ticks while moving.
    fn textures(&self) -> &[Identifier];

    /// Checks on the server whether `player` has unlocked this skin (`RobitSkin#isUnlocked`).
    ///
    /// Client code does not validate skin unlocks; taking `&dyn ServerHost` enforces the server-side
    /// contract at compile time.
    fn is_unlocked(&self, _host: &dyn ServerHost, _player: PlayerRef) -> bool {
        true
    }

    /// Upcasts to [`Any`] for downcasting to concrete skin types.
    fn as_any(&self) -> &dyn Any;
}

/// Robit skin that is always unlocked (`mekanism.api.robit.BasicRobitSkin`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BasicRobitSkin {
    textures: Vec<Identifier>,
    custom_model: Option<Identifier>,
}

impl BasicRobitSkin {
    /// Creates a [`BasicRobitSkin`] with at least one texture and an optional custom model.
    pub fn new(
        textures: Vec<Identifier>,
        custom_model: Option<Identifier>,
    ) -> Result<Self, RobitSkinError> {
        if textures.is_empty() {
            return Err(RobitSkinError::EmptyTextures);
        }
        Ok(Self {
            textures,
            custom_model,
        })
    }

    /// Creates a [`BasicRobitSkin`] using the default Robit model.
    pub fn with_textures(textures: Vec<Identifier>) -> Result<Self, RobitSkinError> {
        Self::new(textures, None)
    }
}

impl RobitSkin for BasicRobitSkin {
    fn serializer_id(&self) -> Identifier {
        Identifier::parse(BASIC_SERIALIZER_ID).expect("basic robit skin serializer id is valid")
    }

    fn custom_model(&self) -> Option<&Identifier> {
        self.custom_model.as_ref()
    }

    fn textures(&self) -> &[Identifier] {
        &self.textures
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[derive(Serialize, Deserialize)]
struct RawBasicRobitSkin {
    #[serde(rename = "textures")]
    textures: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "custom_model"
    )]
    custom_model: Option<String>,
}

impl Serialize for BasicRobitSkin {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        RawBasicRobitSkin {
            textures: self.textures.iter().map(ToString::to_string).collect(),
            custom_model: self.custom_model.as_ref().map(ToString::to_string),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for BasicRobitSkin {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = RawBasicRobitSkin::deserialize(deserializer)?;
        let textures = parse_id_list(&raw.textures).map_err(serde::de::Error::custom)?;
        let custom_model =
            parse_opt_id(raw.custom_model.as_deref()).map_err(serde::de::Error::custom)?;
        Self::new(textures, custom_model).map_err(serde::de::Error::custom)
    }
}

/// Robit skin requiring a specific Minecraft advancement to unlock
/// (`mekanism.api.robit.AdvancementBasedRobitSkin`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdvancementBasedRobitSkin {
    textures: Vec<Identifier>,
    custom_model: Option<Identifier>,
    advancement: Identifier,
}

impl AdvancementBasedRobitSkin {
    /// Creates an [`AdvancementBasedRobitSkin`] with at least one texture, optional custom model,
    /// and required advancement ID.
    pub fn new(
        textures: Vec<Identifier>,
        custom_model: Option<Identifier>,
        advancement: Identifier,
    ) -> Result<Self, RobitSkinError> {
        if textures.is_empty() {
            return Err(RobitSkinError::EmptyTextures);
        }
        Ok(Self {
            textures,
            custom_model,
            advancement,
        })
    }

    /// Creates an [`AdvancementBasedRobitSkin`] using the default Robit model.
    pub fn with_textures(
        textures: Vec<Identifier>,
        advancement: Identifier,
    ) -> Result<Self, RobitSkinError> {
        Self::new(textures, None, advancement)
    }

    /// Identifier of the advancement required to unlock this skin.
    pub fn advancement(&self) -> &Identifier {
        &self.advancement
    }
}

impl RobitSkin for AdvancementBasedRobitSkin {
    fn serializer_id(&self) -> Identifier {
        Identifier::parse(ADVANCEMENT_BASED_SERIALIZER_ID)
            .expect("advancement_based robit skin serializer id is valid")
    }

    fn custom_model(&self) -> Option<&Identifier> {
        self.custom_model.as_ref()
    }

    fn textures(&self) -> &[Identifier] {
        &self.textures
    }

    fn is_unlocked(&self, host: &dyn ServerHost, player: PlayerRef) -> bool {
        player
            .advancement_progress(host, &self.advancement)
            .is_some_and(|progress| progress.done)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[derive(Serialize, Deserialize)]
struct RawAdvancementRobitSkin {
    #[serde(rename = "textures")]
    textures: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "custom_model"
    )]
    custom_model: Option<String>,
    #[serde(rename = "advancement")]
    advancement: String,
}

impl Serialize for AdvancementBasedRobitSkin {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        RawAdvancementRobitSkin {
            textures: self.textures.iter().map(ToString::to_string).collect(),
            custom_model: self.custom_model.as_ref().map(ToString::to_string),
            advancement: self.advancement.to_string(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for AdvancementBasedRobitSkin {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = RawAdvancementRobitSkin::deserialize(deserializer)?;
        let textures = parse_id_list(&raw.textures).map_err(serde::de::Error::custom)?;
        let custom_model =
            parse_opt_id(raw.custom_model.as_deref()).map_err(serde::de::Error::custom)?;
        let advancement = Identifier::parse(&raw.advancement)
            .map_err(|_| serde::de::Error::custom("invalid advancement identifier"))?;
        Self::new(textures, custom_model, advancement).map_err(serde::de::Error::custom)
    }
}

/// Decoder/encoder pair registered in [`ROBIT_SKIN_SERIALIZERS`]
/// (`mekanism.api.robit.RobitSkinSerializationHelper`).
#[derive(Clone, Copy)]
pub struct RobitSkinSerializer {
    /// Decodes a [`RobitSkin`] from a JSON object.
    pub decode: fn(&Value) -> Result<Box<dyn RobitSkin>, RobitSkinError>,
    /// Encodes a [`RobitSkin`] for disk/datapack JSON serialization.
    pub encode: fn(&dyn RobitSkin) -> Value,
    /// Encodes a [`RobitSkin`] for network sync (stripping server-only unlock conditions by default).
    pub encode_network: fn(&dyn RobitSkin) -> Value,
}

impl RobitSkinSerializer {
    /// Creates a serializer using [`encode_network_robit_skin_json`] over the network.
    pub const fn new(
        decode: fn(&Value) -> Result<Box<dyn RobitSkin>, RobitSkinError>,
        encode: fn(&dyn RobitSkin) -> Value,
    ) -> Self {
        Self {
            decode,
            encode,
            encode_network: encode_network_robit_skin_json,
        }
    }

    /// Built-in serializer for `mekanism:basic` (`MekanismRobitSkins.BASIC_SERIALIZER`).
    pub const fn basic() -> Self {
        Self::new(
            |v| decode_basic_robit_skin_json(v).map(|s| Box::new(s) as Box<dyn RobitSkin>),
            encode_basic_robit_skin_json,
        )
    }

    /// Built-in serializer for `mekanism:advancement_based`
    /// (`MekanismRobitSkins.ADVANCEMENT_BASED_SERIALIZER`).
    pub const fn advancement_based() -> Self {
        Self::new(
            |v| decode_advancement_robit_skin_json(v).map(|s| Box::new(s) as Box<dyn RobitSkin>),
            encode_advancement_robit_skin_json,
        )
    }
}

/// Encodes any [`RobitSkin`] into network sync form (`RobitSkinSerializationHelper.NETWORK_CODEC`:
/// only `"textures"` and optional `"custom_model"`, omitting server-only unlock conditions).
pub fn encode_network_robit_skin_json(skin: &dyn RobitSkin) -> Value {
    let mut map = Map::new();
    map.insert(
        serialization_constants::TEXTURES.to_owned(),
        Value::Array(
            skin.textures()
                .iter()
                .map(|id| Value::String(id.to_string()))
                .collect(),
        ),
    );
    if let Some(model) = skin.custom_model() {
        map.insert(
            serialization_constants::CUSTOM_MODEL.to_owned(),
            Value::String(model.to_string()),
        );
    }
    Value::Object(map)
}

/// Encodes a [`BasicRobitSkin`] (or any [`RobitSkin`] as `mekanism:basic`) with its `"type"` tag.
pub fn encode_basic_robit_skin_json(skin: &dyn RobitSkin) -> Value {
    let Value::Object(mut map) = encode_network_robit_skin_json(skin) else {
        unreachable!("network robit skin JSON is always an object");
    };
    map.insert(
        serialization_constants::TYPE.to_owned(),
        Value::String(BASIC_SERIALIZER_ID.to_owned()),
    );
    Value::Object(map)
}

/// Encodes an [`AdvancementBasedRobitSkin`] with its `"type"` and `"advancement"` fields.
pub fn encode_advancement_robit_skin_json(skin: &dyn RobitSkin) -> Value {
    let Value::Object(mut map) = encode_network_robit_skin_json(skin) else {
        unreachable!("network robit skin JSON is always an object");
    };
    map.insert(
        serialization_constants::TYPE.to_owned(),
        Value::String(ADVANCEMENT_BASED_SERIALIZER_ID.to_owned()),
    );
    if let Some(adv) = skin.as_any().downcast_ref::<AdvancementBasedRobitSkin>() {
        map.insert(
            serialization_constants::ADVANCEMENT.to_owned(),
            Value::String(adv.advancement().to_string()),
        );
    }
    Value::Object(map)
}

/// Decodes a [`BasicRobitSkin`] from JSON matching `RobitSkinSerializationHelper.NETWORK_CODEC`.
pub fn decode_basic_robit_skin_json(value: &Value) -> Result<BasicRobitSkin, RobitSkinError> {
    let obj = value
        .as_object()
        .ok_or_else(|| RobitSkinError::InvalidData("expected robit skin JSON object".into()))?;
    let textures = parse_json_textures(obj)?;
    let custom_model = parse_json_custom_model(obj)?;
    BasicRobitSkin::new(textures, custom_model)
}

/// Decodes an [`AdvancementBasedRobitSkin`] from JSON matching
/// `RobitSkinSerializationHelper.ADVANCEMENT_BASED_ROBIT_SKIN_CODEC`.
pub fn decode_advancement_robit_skin_json(
    value: &Value,
) -> Result<AdvancementBasedRobitSkin, RobitSkinError> {
    let obj = value
        .as_object()
        .ok_or_else(|| RobitSkinError::InvalidData("expected robit skin JSON object".into()))?;
    let textures = parse_json_textures(obj)?;
    let custom_model = parse_json_custom_model(obj)?;
    let adv_str = obj
        .get(serialization_constants::ADVANCEMENT)
        .and_then(Value::as_str)
        .ok_or_else(|| RobitSkinError::InvalidData("missing advancement field".into()))?;
    let advancement = Identifier::parse(adv_str)
        .map_err(|_| RobitSkinError::InvalidData(format!("invalid advancement: {adv_str}")))?;
    AdvancementBasedRobitSkin::new(textures, custom_model, advancement)
}

/// Dispatches a carried Robit skin JSON object on `"type"` (`mekanism:basic` or
/// `mekanism:advancement_based`), matching `RobitSkinSerializationHelper.DIRECT_CODEC`.
pub fn decode_robit_skin_json(value: &Value) -> Result<Box<dyn RobitSkin>, RobitSkinError> {
    decode_skin_with(value, |id| match id {
        BASIC_SERIALIZER_ID => Some(RobitSkinSerializer::basic()),
        ADVANCEMENT_BASED_SERIALIZER_ID => Some(RobitSkinSerializer::advancement_based()),
        _ => None,
    })
}

fn decode_skin_with(
    value: &Value,
    lookup: impl FnOnce(&str) -> Option<RobitSkinSerializer>,
) -> Result<Box<dyn RobitSkin>, RobitSkinError> {
    let raw = value
        .get(serialization_constants::TYPE)
        .and_then(Value::as_str)
        .ok_or_else(|| RobitSkinError::InvalidData("missing robit skin type".into()))?;
    let id = Identifier::parse(raw)
        .map_err(|_| RobitSkinError::InvalidData(format!("invalid robit skin type: {raw}")))?;
    let serializer = lookup(id.as_str()).ok_or_else(|| {
        RobitSkinError::InvalidData(format!("unknown robit skin serializer: {id}"))
    })?;
    (serializer.decode)(value)
}

/// Returns the Sunrise datapack registry field schema for `mekanism:robit_skin`.
///
/// Covers Mekanism's built-in `mekanism:basic` and `mekanism:advancement_based` skin schemas so
/// all carried `data/mekanism/mekanism/robit_skin/*.json` files load unchanged. See
/// `docs/gaps/port-a2.md` / `docs/gaps/port-a3.md` regarding extensible top-level dispatch for
/// third-party `RobitSkinSerializer` types.
pub fn robit_skin_datapack_fields() -> Vec<DatapackField> {
    vec![
        DatapackField::required(serialization_constants::TYPE, DatapackFieldKind::Identifier),
        DatapackField::required(
            serialization_constants::TEXTURES,
            DatapackFieldKind::List {
                of: Box::new(DatapackFieldKind::Identifier),
                min_len: 1,
                max_len: None,
            },
        ),
        DatapackField::optional(
            serialization_constants::CUSTOM_MODEL,
            DatapackFieldKind::Identifier,
        ),
        DatapackField::optional(
            serialization_constants::ADVANCEMENT,
            DatapackFieldKind::Identifier,
        ),
    ]
}

/// Declares the `mekanism:robit_skin` synced datapack registry on Sunrise's [`Registrar`].
pub fn declare_robit_skin_datapack_registry(
    r: &mut dyn Registrar,
) -> Result<(), DatapackRegistrationError> {
    r.declare_datapack_registry(
        registries::keys::ROBIT_SKINS,
        DatapackRegistrySync::Required,
        robit_skin_datapack_fields(),
    )
}

/// Reads a skin from the current serializer registry, including dependent mods' registrations.
pub fn decode_registered_robit_skin(
    host: &dyn Host,
    entry: &DatapackEntry,
) -> Result<Box<dyn RobitSkin>, RobitSkinError> {
    let json = registries::serializer_input(entry).map_err(RobitSkinError::InvalidData)?;
    use mod_api::HostRegistries;
    decode_skin_with(&json, |id| {
        host.registry(ROBIT_SKIN_SERIALIZERS)?
            .by_id(id)
            .map(|(_, serializer)| *serializer)
    })
}

/// Decodes a built-in skin in code without a host.
pub fn decode_robit_skin_datapack_entry(
    entry: &DatapackEntry,
) -> Result<Box<dyn RobitSkin>, RobitSkinError> {
    decode_robit_skin_json(
        &registries::serializer_input(entry).map_err(RobitSkinError::InvalidData)?,
    )
}

/// Entity interface implemented by Mekanism's Robit (`mekanism.api.robit.IRobit`).
pub trait Robit: SecurityObject {
    /// Returns the identifier of the [`RobitSkin`] this Robit currently wears.
    fn skin_id(&self, host: &dyn Host) -> Identifier;

    /// Attempts to change this Robit's skin on the server, checking security clearance and
    /// [`RobitSkin::is_unlocked`] when `player` is `Some`.
    fn set_skin(
        &self,
        host: &mut dyn ServerHost,
        skin: Identifier,
        player: Option<PlayerRef>,
    ) -> bool;

    /// Returns the global position of the chargepad this Robit considers its home, if set.
    fn home(&self, host: &dyn Host) -> Option<GlobalPos>;
}

fn parse_id_list(raw: &[String]) -> Result<Vec<Identifier>, RobitSkinError> {
    raw.iter()
        .map(|s| {
            Identifier::parse(s)
                .map_err(|_| RobitSkinError::InvalidData(format!("invalid identifier: {s}")))
        })
        .collect()
}

fn parse_opt_id(raw: Option<&str>) -> Result<Option<Identifier>, RobitSkinError> {
    match raw {
        Some(s) => Identifier::parse(s)
            .map(Some)
            .map_err(|_| RobitSkinError::InvalidData(format!("invalid identifier: {s}"))),
        None => Ok(None),
    }
}

fn parse_json_textures(obj: &Map<String, Value>) -> Result<Vec<Identifier>, RobitSkinError> {
    let arr = obj
        .get(serialization_constants::TEXTURES)
        .and_then(Value::as_array)
        .ok_or_else(|| RobitSkinError::InvalidData("missing textures array".into()))?;
    let mut textures = Vec::with_capacity(arr.len());
    for item in arr {
        let s = item
            .as_str()
            .ok_or_else(|| RobitSkinError::InvalidData("texture entry must be a string".into()))?;
        textures.push(
            Identifier::parse(s)
                .map_err(|_| RobitSkinError::InvalidData(format!("invalid texture: {s}")))?,
        );
    }
    Ok(textures)
}

fn parse_json_custom_model(obj: &Map<String, Value>) -> Result<Option<Identifier>, RobitSkinError> {
    match obj.get(serialization_constants::CUSTOM_MODEL) {
        Some(v) => {
            let s = v.as_str().ok_or_else(|| {
                RobitSkinError::InvalidData("custom_model must be a string".into())
            })?;
            Identifier::parse(s)
                .map(Some)
                .map_err(|_| RobitSkinError::InvalidData(format!("invalid custom_model: {s}")))
        }
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carried_basic_and_advancement_robit_skin_jsons_roundtrip() {
        let robit_json: Value = serde_json::from_str(
            r#"{
              "type": "mekanism:basic",
              "textures": ["mekanism:robit", "mekanism:robit2"]
            }"#,
        )
        .unwrap();
        let basic = decode_robit_skin_json(&robit_json).unwrap();
        assert_eq!(basic.serializer_id().as_str(), BASIC_SERIALIZER_ID);
        assert_eq!(basic.textures().len(), 2);
        assert_eq!(basic.textures()[0].as_str(), "mekanism:robit");
        assert_eq!(basic.textures()[1].as_str(), "mekanism:robit2");
        assert!(basic.custom_model().is_none());
        assert_eq!(encode_basic_robit_skin_json(basic.as_ref()), robit_json);

        let allay_json: Value = serde_json::from_str(
            r#"{
              "type": "mekanism:advancement_based",
              "advancement": "minecraft:husbandry/allay_deliver_item_to_player",
              "custom_model": "mekanism:robit/robit_allay",
              "textures": ["mekanism:allay", "mekanism:allay2"]
            }"#,
        )
        .unwrap();
        let allay = decode_robit_skin_json(&allay_json).unwrap();
        assert_eq!(
            allay.serializer_id().as_str(),
            ADVANCEMENT_BASED_SERIALIZER_ID
        );
        assert_eq!(
            allay.custom_model().map(Identifier::as_str),
            Some("mekanism:robit/robit_allay")
        );
        let downcast = allay
            .as_any()
            .downcast_ref::<AdvancementBasedRobitSkin>()
            .unwrap();
        assert_eq!(
            downcast.advancement().as_str(),
            "minecraft:husbandry/allay_deliver_item_to_player"
        );
        assert_eq!(
            encode_advancement_robit_skin_json(allay.as_ref()),
            allay_json
        );

        // Network encoding strips server-only advancement field while keeping textures and custom_model.
        let net = encode_network_robit_skin_json(allay.as_ref());
        assert!(net.get(serialization_constants::ADVANCEMENT).is_none());
        assert_eq!(
            net.get(serialization_constants::CUSTOM_MODEL)
                .and_then(Value::as_str),
            Some("mekanism:robit/robit_allay")
        );
        let net_decoded = decode_basic_robit_skin_json(&net).unwrap();
        assert_eq!(net_decoded.textures(), allay.textures());
        assert_eq!(net_decoded.custom_model(), allay.custom_model());
    }

    #[test]
    fn empty_textures_rejected_and_translation_keys_match_mekanism() {
        assert_eq!(
            BasicRobitSkin::with_textures(Vec::new()),
            Err(RobitSkinError::EmptyTextures)
        );
        assert_eq!(
            AdvancementBasedRobitSkin::with_textures(
                Vec::new(),
                Identifier::parse("minecraft:story/root").unwrap()
            ),
            Err(RobitSkinError::EmptyTextures)
        );

        let base_id = Identifier::parse(BASE_SKIN_ID).unwrap();
        assert_eq!(translation_key(&base_id), "robit_skin.mekanism.robit");
        assert_eq!(
            translated_name(&base_id),
            Text::translate("robit_skin.mekanism.robit", Vec::new())
        );

        let allay_id = Identifier::parse("mekanism:allay").unwrap();
        assert_eq!(translation_key(&allay_id), "robit_skin.mekanism.allay");
        assert_eq!(
            ROBIT_SKIN_SERIALIZERS.id(),
            "mekanism:robit_skin_serializer"
        );
        assert_eq!(ROBIT_ATLAS_ID, "mekanism:entity/robit");
        assert_eq!(ROBIT_NAME_COMPONENT_ID, "mekanism:robit_name");
        assert_eq!(ROBIT_SKIN_COMPONENT_ID, "mekanism:robit_skin");
    }

    #[test]
    fn loaded_addon_skin_selects_its_own_decoder() {
        // RobitSkinSerializationHelper.java:25 dispatches by the registered codec.
        let registry = mod_api::DatapackRegistryDeclaration {
            key: registries::keys::ROBIT_SKINS.into(),
            mod_id: "mekanism".into(),
            fields: robit_skin_datapack_fields(),
            sync: DatapackRegistrySync::Required,
        };
        let entry = registry
            .decode_entry(r#"{"type":"addon:luminous","textures":["addon:idle"]}"#)
            .unwrap();
        let codec = RobitSkinSerializer::new(
            |json| {
                let mut textures = parse_json_textures(json.as_object().unwrap())?;
                textures.push(Identifier::parse("addon:glow").unwrap());
                Ok(Box::new(BasicRobitSkin::with_textures(textures)?))
            },
            encode_network_robit_skin_json,
        );
        let codecs = std::collections::HashMap::from([("addon:luminous", codec)]);
        let skin = decode_skin_with(&registries::serializer_input(&entry).unwrap(), |id| {
            codecs.get(id).copied()
        })
        .unwrap();
        assert_eq!(
            skin.textures()
                .iter()
                .map(Identifier::as_str)
                .collect::<Vec<_>>(),
            ["addon:idle", "addon:glow"]
        );
    }
}
