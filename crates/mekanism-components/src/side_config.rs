// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Machine-component item attachments (`mekanism.common.component.component.*`):
//! - [`AttachedSideConfig`] & [`LightConfigInfo`] (`mekanism:side_config`)
//! - [`AttachedEjector`] (`mekanism:ejector`)
//! - [`UpgradeAware`] & [`UpgradeAmount`] (`mekanism:upgrades`)

use crate::nbt_codec::{
    HostComponentCodec, bool_tag, decode_or_empty_large_stack, encode_optional_large_stack,
    tag_as_bool, tag_as_i32,
};
use mekanism_api::incremental_enum::IncrementalEnum;
use mekanism_api::inventory::ItemResourceCodec;
use mekanism_api::relative_side::RelativeSide;
use mekanism_api::resource::LargeResourceStack;
use mekanism_api::serialization_constants;
use mekanism_api::text::EnumColor;
use mod_api::{Component, Compound, Host, Identifier, ItemResource, ItemStack, JavaString, Tag};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Transmission categories carried by side configurations and transmitters
/// (`mekanism.common.lib.transmitter.TransmissionType`).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, mod_api::Wire,
)]
#[repr(u8)]
pub enum TransmissionType {
    #[serde(rename = "energy")]
    Energy = 0,
    #[serde(rename = "fluids")]
    Fluid = 1,
    #[serde(rename = "chemicals")]
    Chemical = 2,
    #[serde(rename = "items")]
    Item = 3,
    #[serde(rename = "heat")]
    Heat = 4,
}

impl TransmissionType {
    /// All five transmission types in ordinal order.
    pub const ALL: [Self; 5] = [
        Self::Energy,
        Self::Fluid,
        Self::Chemical,
        Self::Item,
        Self::Heat,
    ];

    /// Zero-based ordinal matching `TransmissionType#ordinal()`.
    pub const fn ordinal(self) -> usize {
        self as usize
    }

    /// Wrapping index lookup (`ByIdMap.OutOfBoundsStrategy.WRAP`).
    pub const fn by_id(index: i32) -> Self {
        Self::ALL[index.rem_euclid(Self::ALL.len() as i32) as usize]
    }

    /// Exact serialized name matching `TransmissionType#getSerializedName()` (`getTransmission()`).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Energy => "energy",
            Self::Fluid => "fluids",
            Self::Chemical => "chemicals",
            Self::Item => "items",
            Self::Heat => "heat",
        }
    }

    /// Parses from exact Mekanism serialized name (`energy`, `fluids`, `chemicals`, `items`, `heat`).
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        match name {
            "energy" => Some(Self::Energy),
            "fluids" => Some(Self::Fluid),
            "chemicals" => Some(Self::Chemical),
            "items" => Some(Self::Item),
            "heat" => Some(Self::Heat),
            _ => None,
        }
    }

    /// Network name matching `TransmissionType#getName()`.
    pub const fn network_name(self) -> &'static str {
        match self {
            Self::Energy => "EnergyNetwork",
            Self::Fluid => "FluidNetwork",
            Self::Chemical => "ChemicalNetwork",
            Self::Item => "InventoryNetwork",
            Self::Heat => "HeatNetwork",
        }
    }
}

/// Side configuration mode for a block face (`mekanism.common.tile.component.config.DataType`).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, mod_api::Wire,
)]
#[repr(u8)]
pub enum DataType {
    #[serde(rename = "none")]
    None = 0,
    #[serde(rename = "input")]
    Input = 1,
    #[serde(rename = "input_1")]
    Input1 = 2,
    #[serde(rename = "input_2")]
    Input2 = 3,
    #[serde(rename = "output")]
    Output = 4,
    #[serde(rename = "output_1")]
    Output1 = 5,
    #[serde(rename = "output_2")]
    Output2 = 6,
    #[serde(rename = "input_output")]
    InputOutput = 7,
    #[serde(rename = "energy")]
    Energy = 8,
    #[serde(rename = "extra")]
    Extra = 9,
}

impl DataType {
    /// All ten data types in ordinal order.
    pub const ALL: [Self; 10] = [
        Self::None,
        Self::Input,
        Self::Input1,
        Self::Input2,
        Self::Output,
        Self::Output1,
        Self::Output2,
        Self::InputOutput,
        Self::Energy,
        Self::Extra,
    ];

    /// Zero-based ordinal matching `DataType#ordinal()`.
    pub const fn ordinal(self) -> usize {
        self as usize
    }

    /// Clamped/zero-fallback lookup (`ByIdMap.OutOfBoundsStrategy.ZERO`).
    pub const fn by_id(index: usize) -> Self {
        if index < Self::ALL.len() {
            Self::ALL[index]
        } else {
            Self::None
        }
    }

    /// Exact serialized name matching `DataType#getSerializedName()`.
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Input => "input",
            Self::Input1 => "input_1",
            Self::Input2 => "input_2",
            Self::Output => "output",
            Self::Output1 => "output_1",
            Self::Output2 => "output_2",
            Self::InputOutput => "input_output",
            Self::Energy => "energy",
            Self::Extra => "extra",
        }
    }

    /// Parses from exact Mekanism serialized name.
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        match name {
            "none" => Some(Self::None),
            "input" => Some(Self::Input),
            "input_1" => Some(Self::Input1),
            "input_2" => Some(Self::Input2),
            "output" => Some(Self::Output),
            "output_1" => Some(Self::Output1),
            "output_2" => Some(Self::Output2),
            "input_output" => Some(Self::InputOutput),
            "energy" => Some(Self::Energy),
            "extra" => Some(Self::Extra),
            _ => None,
        }
    }

    /// Display color for this side mode (`DataType#getColor()`).
    pub const fn color(self) -> EnumColor {
        match self {
            Self::None => EnumColor::Gray,
            Self::Input | Self::Input1 => EnumColor::DarkRed,
            Self::Input2 => EnumColor::Orange,
            Self::Output | Self::Output1 => EnumColor::DarkBlue,
            Self::Output2 => EnumColor::DarkAqua,
            Self::InputOutput => EnumColor::Purple,
            Self::Energy => EnumColor::DarkGreen,
            Self::Extra => EnumColor::Yellow,
        }
    }

    /// Returns `true` if this side mode allows outputting (`DataType#canOutput()`).
    pub const fn can_output(self) -> bool {
        matches!(
            self,
            Self::Output | Self::InputOutput | Self::Output1 | Self::Output2
        )
    }
}

impl IncrementalEnum for DataType {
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

impl DataType {
    /// The `MekanismLang.SIDE_DATA_*` entry this mode is named by, which Java's enum carries as its
    /// constructor's `langEntry` (`DataType.java:22-31`).
    pub const fn lang_entry(self) -> mekanism_api::lang::MekanismLang {
        use mekanism_api::lang::MekanismLang;
        match self {
            Self::None => MekanismLang::SideDataNone,
            Self::Input => MekanismLang::SideDataInput,
            Self::Input1 => MekanismLang::SideDataInput1,
            Self::Input2 => MekanismLang::SideDataInput2,
            Self::Output => MekanismLang::SideDataOutput,
            Self::Output1 => MekanismLang::SideDataOutput1,
            Self::Output2 => MekanismLang::SideDataOutput2,
            Self::InputOutput => MekanismLang::SideDataInputOutput,
            Self::Energy => MekanismLang::SideDataEnergy,
            Self::Extra => MekanismLang::SideDataExtra,
        }
    }
}

/// `DataType.getTranslationKey`: the entry's own key, so a tooltip can name a side's data type
/// through the same `HasTranslationKey` every other `ILangEntry` carrier uses.
impl mekanism_api::text::HasTranslationKey for DataType {
    fn translation_key(&self) -> &str {
        self.lang_entry().key()
    }
}

/// Read-only view of a transmission type's side configuration
/// (`mekanism.common.tile.component.config.IPersistentConfigInfo`).
pub trait PersistentConfigInfo {
    /// Returns the configured [`DataType`] for `side`, defaulting to [`DataType::None`].
    fn data_type(&self, side: RelativeSide) -> DataType;

    /// Returns whether auto-eject is enabled for this transmission type.
    fn is_ejecting(&self) -> bool;
}

/// Compact, immutable per-transmission-type side config stored inside [`AttachedSideConfig`]
/// (`AttachedSideConfig.LightConfigInfo`).
///
/// Note: `RelativeSide` doesn't implement `Ord` in `mekanism-api`, so we store entries keyed by
/// `RelativeSide` ordinal (`[Option<DataType>; 6]`) or serialize in canonical `RelativeSide::ALL`
/// order, ensuring deterministic saves and exact equality.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LightConfigInfo {
    side_config: [Option<DataType>; 6],
    is_ejecting: bool,
}

impl LightConfigInfo {
    /// Creates a [`LightConfigInfo`] from a map of sides to data types.
    ///
    /// Pass `filter_none = true` when capturing from a live tile so [`DataType::None`] entries are
    /// omitted and do not produce redundant component patches (matching `AttachedSideConfig.create`).
    pub fn from_iter(
        entries: impl IntoIterator<Item = (RelativeSide, DataType)>,
        is_ejecting: bool,
        filter_none: bool,
    ) -> Self {
        let mut side_config = [None; 6];
        for (side, ty) in entries {
            if filter_none && ty == DataType::None {
                continue;
            }
            side_config[side.ordinal()] = Some(ty);
        }
        Self {
            side_config,
            is_ejecting,
        }
    }

    /// Creates a standard config with all sides set to [`DataType::Input`] except optional
    /// distinct `output`, `extra`, and `energy` overrides (`LightConfigInfo.create`).
    ///
    /// # Panics
    /// Panics if two non-`None` override sides are identical, matching upstream's
    /// `IllegalArgumentException`.
    pub fn create(
        output: Option<RelativeSide>,
        extra: Option<RelativeSide>,
        energy: Option<RelativeSide>,
        ejecting: bool,
    ) -> Self {
        let mut side_config = [Some(DataType::Input); 6];
        if let Some(out) = output {
            assert!(
                output != extra && output != energy,
                "Duplicate sides specified for different data types"
            );
            side_config[out.ordinal()] = Some(DataType::Output);
        }
        if let Some(ex) = extra {
            assert!(
                extra != energy,
                "Duplicate sides specified for different data types"
            );
            side_config[ex.ordinal()] = Some(DataType::Extra);
        }
        if let Some(en) = energy {
            side_config[en.ordinal()] = Some(DataType::Energy);
        }
        Self {
            side_config,
            is_ejecting: ejecting,
        }
    }

    /// Returns a copy of this config with `sides` removed (`LightConfigInfo.without`).
    pub fn without(mut self, sides: &[RelativeSide]) -> Self {
        for side in sides {
            self.side_config[side.ordinal()] = None;
        }
        self
    }

    /// Returns `true` if no sides are explicitly mapped.
    pub fn is_empty(&self) -> bool {
        self.side_config.iter().all(Option::is_none)
    }

    /// Iterates over explicitly stored `(RelativeSide, DataType)` entries in ordinal order.
    pub fn entries(&self) -> impl Iterator<Item = (RelativeSide, DataType)> + '_ {
        RelativeSide::ALL
            .into_iter()
            .filter_map(|side| self.side_config[side.ordinal()].map(|ty| (side, ty)))
    }

    /// Preset `LightConfigInfo.MACHINE`.
    pub fn machine() -> Self {
        Self::create(
            Some(RelativeSide::Right),
            None,
            Some(RelativeSide::Back),
            false,
        )
    }

    /// Preset `LightConfigInfo.EXTRA_MACHINE`.
    pub fn extra_machine() -> Self {
        Self::create(
            Some(RelativeSide::Right),
            Some(RelativeSide::Bottom),
            Some(RelativeSide::Back),
            false,
        )
    }

    /// Preset `LightConfigInfo.INPUT_ONLY`.
    pub fn input_only() -> Self {
        Self::create(None, None, None, false)
    }

    /// Preset `LightConfigInfo.OUT_NO_EJECT`.
    pub fn out_no_eject() -> Self {
        Self::create(Some(RelativeSide::Right), None, None, false)
    }

    /// Preset `LightConfigInfo.OUT_EJECT`.
    pub fn out_eject() -> Self {
        Self::create(Some(RelativeSide::Right), None, None, true)
    }

    /// Preset `LightConfigInfo.OUT_EJECT_LEFT`.
    pub fn out_eject_left() -> Self {
        Self::create(Some(RelativeSide::Left), None, None, true)
    }

    /// Preset `LightConfigInfo.FRONT_OUT_NO_EJECT`.
    pub fn front_out_no_eject() -> Self {
        Self::create(Some(RelativeSide::Front), None, None, false)
    }

    /// Preset `LightConfigInfo.FRONT_OUT_EJECT`.
    pub fn front_out_eject() -> Self {
        Self::create(Some(RelativeSide::Front), None, None, true)
    }

    /// Preset `LightConfigInfo.RIGHT_OUTPUT`.
    pub fn right_output() -> Self {
        Self::from_iter([(RelativeSide::Right, DataType::Output)], true, false)
    }

    /// Preset `LightConfigInfo.FRONT_OUT_EJECT_NO_TOP`.
    pub fn front_out_eject_no_top() -> Self {
        Self::front_out_eject().without(&[RelativeSide::Top])
    }

    /// Preset `LightConfigInfo.INPUT_ONLY_NO_TOP`.
    pub fn input_only_no_top() -> Self {
        Self::input_only().without(&[RelativeSide::Top])
    }

    /// Preset `LightConfigInfo.INPUT_OUT_ALL`.
    pub fn input_out_all() -> Self {
        Self {
            side_config: [Some(DataType::InputOutput); 6],
            is_ejecting: false,
        }
    }

    /// Preset `LightConfigInfo.TWO_OUTPUT`.
    pub fn two_output() -> Self {
        Self::from_iter(
            [
                (RelativeSide::Left, DataType::Output1),
                (RelativeSide::Right, DataType::Output2),
            ],
            true,
            false,
        )
    }

    /// Preset `LightConfigInfo.TWO_OUTPUT_ITEM`.
    pub fn two_output_item() -> Self {
        Self::from_iter(
            [
                (RelativeSide::Front, DataType::Input),
                (RelativeSide::Left, DataType::Output1),
                (RelativeSide::Right, DataType::Output2),
                (RelativeSide::Back, DataType::Energy),
            ],
            false,
            false,
        )
    }

    /// Preset `LightConfigInfo.TWO_INPUT_AND_OUT`.
    pub fn two_input_and_out() -> Self {
        Self::from_iter(
            [
                (RelativeSide::Left, DataType::Input1),
                (RelativeSide::Right, DataType::Input2),
                (RelativeSide::Front, DataType::Output),
            ],
            true,
            false,
        )
    }

    /// Preset `LightConfigInfo.TWO_INPUT_ITEM`.
    pub fn two_input_item() -> Self {
        Self::from_iter(
            [
                (RelativeSide::Left, DataType::Input1),
                (RelativeSide::Right, DataType::Input2),
                (RelativeSide::Front, DataType::Output),
                (RelativeSide::Back, DataType::Energy),
            ],
            false,
            false,
        )
    }

    /// Encodes as `{ "side": { "<side>": "<data_type>", ... }, "eject": <bool> }`
    /// (omitting `"eject"` when `false`, matching `Codec.BOOL.optionalFieldOf("eject", false)`).
    pub fn to_tag(&self) -> Tag {
        let mut sides = Compound::new();
        for (side, ty) in self.entries() {
            sides.insert(
                JavaString::from(side.serialized_name()),
                Tag::String(JavaString::from(ty.serialized_name())),
            );
        }
        let mut out = Compound::new();
        out.insert(
            JavaString::from(serialization_constants::SIDE),
            Tag::Compound(sides),
        );
        if self.is_ejecting {
            out.insert(
                JavaString::from(serialization_constants::EJECT),
                bool_tag(true),
            );
        }
        Tag::Compound(out)
    }

    /// Decodes from `{ "side": { ... }, "eject"?: <bool> }`.
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        let Tag::Compound(sides) = map.get(&JavaString::from(serialization_constants::SIDE))?
        else {
            return None;
        };
        let mut side_config = [None; 6];
        for (k, v) in sides.iter() {
            let side = RelativeSide::from_serialized_name(&k.to_string_lossy())?;
            let Tag::String(ty_str) = v else {
                return None;
            };
            let ty = DataType::from_serialized_name(&ty_str.to_string_lossy())?;
            side_config[side.ordinal()] = Some(ty);
        }
        let is_ejecting = match map.get(&JavaString::from(serialization_constants::EJECT)) {
            Some(v) => tag_as_bool(v)?,
            None => false,
        };
        Some(Self {
            side_config,
            is_ejecting,
        })
    }
}

impl PersistentConfigInfo for LightConfigInfo {
    fn data_type(&self, side: RelativeSide) -> DataType {
        self.side_config[side.ordinal()].unwrap_or(DataType::None)
    }

    fn is_ejecting(&self) -> bool {
        self.is_ejecting
    }
}

#[derive(Serialize, Deserialize)]
struct LightConfigInfoSerde {
    side: BTreeMap<String, DataType>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    eject: bool,
}

impl Serialize for LightConfigInfo {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut side = BTreeMap::new();
        for (s, ty) in self.entries() {
            side.insert(s.serialized_name().to_owned(), ty);
        }
        LightConfigInfoSerde {
            side,
            eject: self.is_ejecting,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for LightConfigInfo {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = LightConfigInfoSerde::deserialize(deserializer)?;
        let mut side_config = [None; 6];
        for (k, ty) in raw.side {
            let side = RelativeSide::from_serialized_name(&k)
                .ok_or_else(|| serde::de::Error::custom(format!("unknown RelativeSide: {k:?}")))?;
            side_config[side.ordinal()] = Some(ty);
        }
        Ok(Self {
            side_config,
            is_ejecting: raw.eject,
        })
    }
}

/// Side configuration attached to a machine item (`mekanism:side_config`,
/// `mekanism.common.component.component.AttachedSideConfig`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachedSideConfig {
    pub config: BTreeMap<TransmissionType, LightConfigInfo>,
}

impl AttachedSideConfig {
    /// Creates an [`AttachedSideConfig`] from an explicit map.
    pub fn new(config: BTreeMap<TransmissionType, LightConfigInfo>) -> Self {
        Self { config }
    }

    /// Creates an [`AttachedSideConfig`] from an iterator of `(TransmissionType, LightConfigInfo)`.
    pub fn from_entries(
        entries: impl IntoIterator<Item = (TransmissionType, LightConfigInfo)>,
    ) -> Self {
        Self {
            config: entries.into_iter().collect(),
        }
    }

    /// Builds an [`AttachedSideConfig`] from live tile config info, stripping [`DataType::None`]
    /// entries so unmodified defaults do not create unnecessary component patches
    /// (`AttachedSideConfig.create`).
    pub fn create_filtering_none<'a>(
        configs: impl IntoIterator<Item = (TransmissionType, &'a dyn PersistentConfigInfo)>,
    ) -> Self {
        let mut config = BTreeMap::new();
        for (transmission, info) in configs {
            let light = LightConfigInfo::from_iter(
                RelativeSide::ALL
                    .into_iter()
                    .map(|side| (side, info.data_type(side))),
                info.is_ejecting(),
                true,
            );
            config.insert(transmission, light);
        }
        Self { config }
    }

    /// Returns the stored side configuration for `transmission_type`, if present.
    pub fn config(&self, transmission_type: TransmissionType) -> Option<&LightConfigInfo> {
        self.config.get(&transmission_type)
    }

    /// Reads the effective side configuration for `transmission_type` from `stack`, falling back
    /// to `fallback` (`AttachedSideConfig.getStoredConfigInfo`).
    pub fn stored_config_info(
        stack: &ItemStack,
        fallback: &Self,
        transmission_type: TransmissionType,
    ) -> Option<LightConfigInfo> {
        if let Some(existing) = stack.get(&AttachedSideConfigComponent) {
            existing.config.get(&transmission_type).cloned()
        } else {
            fallback.config.get(&transmission_type).cloned()
        }
    }

    /// Encodes as `{ "config": { "<transmission>": { "side": {...}, "eject"?: true } } }`.
    pub fn to_tag(&self) -> Tag {
        let mut cfg = Compound::new();
        for (transmission, info) in &self.config {
            cfg.insert(
                JavaString::from(transmission.serialized_name()),
                info.to_tag(),
            );
        }
        Tag::compound([(serialization_constants::CONFIG, Tag::Compound(cfg))])
    }

    /// Decodes from `{ "config": { ... } }`.
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        let Tag::Compound(cfg) = map.get(&JavaString::from(serialization_constants::CONFIG))?
        else {
            return None;
        };
        let mut config = BTreeMap::new();
        for (k, v) in cfg.iter() {
            let transmission = TransmissionType::from_serialized_name(&k.to_string_lossy())?;
            let info = LightConfigInfo::from_tag(v)?;
            config.insert(transmission, info);
        }
        Some(Self { config })
    }

    // --- All 19 machine presets from AttachedSideConfig.java ---

    pub fn electric_machine() -> Self {
        Self::from_entries([
            (TransmissionType::Item, LightConfigInfo::machine()),
            (TransmissionType::Energy, LightConfigInfo::input_only()),
        ])
    }

    pub fn extra_machine() -> Self {
        Self::from_entries([
            (TransmissionType::Item, LightConfigInfo::extra_machine()),
            (TransmissionType::Energy, LightConfigInfo::input_only()),
        ])
    }

    pub fn advanced_machine() -> Self {
        Self::from_entries([
            (TransmissionType::Item, LightConfigInfo::extra_machine()),
            (TransmissionType::Chemical, LightConfigInfo::out_no_eject()),
            (TransmissionType::Energy, LightConfigInfo::input_only()),
        ])
    }

    pub fn advanced_machine_input_only() -> Self {
        Self::from_entries([
            (TransmissionType::Item, LightConfigInfo::extra_machine()),
            (TransmissionType::Chemical, LightConfigInfo::input_only()),
            (TransmissionType::Energy, LightConfigInfo::input_only()),
        ])
    }

    pub fn chemical_tank() -> Self {
        Self::from_entries([
            (
                TransmissionType::Item,
                LightConfigInfo::front_out_no_eject(),
            ),
            (
                TransmissionType::Chemical,
                LightConfigInfo::front_out_eject(),
            ),
        ])
    }

    pub fn entangloporter() -> Self {
        Self::from_entries([
            (
                TransmissionType::Item,
                LightConfigInfo::front_out_no_eject(),
            ),
            (
                TransmissionType::Fluid,
                LightConfigInfo::front_out_no_eject(),
            ),
            (
                TransmissionType::Chemical,
                LightConfigInfo::front_out_no_eject(),
            ),
            (
                TransmissionType::Energy,
                LightConfigInfo::front_out_no_eject(),
            ),
            (TransmissionType::Heat, LightConfigInfo::input_out_all()),
        ])
    }

    pub fn crystallizer() -> Self {
        Self::from_entries([
            (TransmissionType::Item, LightConfigInfo::machine()),
            (TransmissionType::Chemical, LightConfigInfo::input_only()),
            (TransmissionType::Energy, LightConfigInfo::input_only()),
        ])
    }

    pub fn dissolution() -> Self {
        Self::from_entries([
            (TransmissionType::Item, LightConfigInfo::extra_machine()),
            (TransmissionType::Chemical, LightConfigInfo::out_eject()),
            (TransmissionType::Energy, LightConfigInfo::input_only()),
        ])
    }

    pub fn chemical_infusing() -> Self {
        Self::from_entries([
            (TransmissionType::Item, LightConfigInfo::two_input_item()),
            (
                TransmissionType::Chemical,
                LightConfigInfo::two_input_and_out(),
            ),
            (TransmissionType::Energy, LightConfigInfo::input_only()),
        ])
    }

    pub fn pigment_mixer() -> Self {
        Self::from_entries([
            (TransmissionType::Item, LightConfigInfo::two_input_item()),
            (
                TransmissionType::Chemical,
                LightConfigInfo::two_input_and_out(),
            ),
            (
                TransmissionType::Energy,
                LightConfigInfo::input_only_no_top(),
            ),
        ])
    }

    pub fn chemical_out_machine() -> Self {
        Self::from_entries([
            (TransmissionType::Item, LightConfigInfo::machine()),
            (TransmissionType::Chemical, LightConfigInfo::right_output()),
            (TransmissionType::Energy, LightConfigInfo::input_only()),
        ])
    }

    pub fn painting() -> Self {
        Self::from_entries([
            (TransmissionType::Item, LightConfigInfo::extra_machine()),
            (TransmissionType::Chemical, LightConfigInfo::input_only()),
            (TransmissionType::Energy, LightConfigInfo::input_only()),
        ])
    }

    pub fn washer() -> Self {
        Self::from_entries([
            (TransmissionType::Item, LightConfigInfo::machine()),
            (TransmissionType::Chemical, LightConfigInfo::out_eject()),
            (TransmissionType::Fluid, LightConfigInfo::input_only()),
            (TransmissionType::Energy, LightConfigInfo::input_only()),
        ])
    }

    pub fn separator() -> Self {
        Self::from_entries([
            (TransmissionType::Item, LightConfigInfo::two_output_item()),
            (TransmissionType::Chemical, LightConfigInfo::two_output()),
            (TransmissionType::Fluid, LightConfigInfo::input_only()),
            (TransmissionType::Energy, LightConfigInfo::input_only()),
        ])
    }

    pub fn centrifuge() -> Self {
        Self::from_entries([
            (
                TransmissionType::Item,
                LightConfigInfo::machine().without(&[RelativeSide::Top]),
            ),
            (
                TransmissionType::Chemical,
                LightConfigInfo::front_out_eject_no_top(),
            ),
            (
                TransmissionType::Energy,
                LightConfigInfo::input_only().without(&[RelativeSide::Top]),
            ),
        ])
    }

    pub fn sna() -> Self {
        Self::from_entries([
            (
                TransmissionType::Item,
                LightConfigInfo::out_no_eject().without(&[RelativeSide::Top]),
            ),
            (
                TransmissionType::Chemical,
                LightConfigInfo::front_out_eject_no_top(),
            ),
        ])
    }

    pub fn liquifier() -> Self {
        Self::from_entries([
            (TransmissionType::Item, LightConfigInfo::machine()),
            (TransmissionType::Fluid, LightConfigInfo::right_output()),
            (TransmissionType::Energy, LightConfigInfo::input_only()),
        ])
    }

    pub fn reaction() -> Self {
        Self::from_entries([
            (TransmissionType::Item, LightConfigInfo::machine()),
            (TransmissionType::Fluid, LightConfigInfo::input_only()),
            (TransmissionType::Chemical, LightConfigInfo::out_eject()),
            (TransmissionType::Energy, LightConfigInfo::input_only()),
        ])
    }

    pub fn rotary() -> Self {
        Self::from_entries([
            (TransmissionType::Item, LightConfigInfo::machine()),
            (
                TransmissionType::Chemical,
                LightConfigInfo::out_eject_left(),
            ),
            (TransmissionType::Fluid, LightConfigInfo::out_eject()),
            (TransmissionType::Energy, LightConfigInfo::input_only()),
        ])
    }
}

/// Typed [`mod_api::Component`] descriptor for `mekanism:side_config`.
#[derive(Clone, Copy, Debug, Default)]
pub struct AttachedSideConfigComponent;

impl Component for AttachedSideConfigComponent {
    type Value = AttachedSideConfig;

    fn id(&self) -> &str {
        "mekanism:side_config"
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        AttachedSideConfig::from_tag(value)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        value.to_tag()
    }
}

/// Ejector color & strict-input settings attached to a machine item (`mekanism:ejector`,
/// `mekanism.common.component.component.AttachedEjector`).
///
/// Preserves Mekanism's exact serialized field names:
/// - `"input_color"`: 6-element list where absent color is `{}` and present is `"<color>"`
///   (`ExtraCodecs.optionalEmptyMap(EnumColor.CODEC)`).
/// - `"strict_input"`: boolean.
/// - `"types"`: optional `"<color>"` for `output_color` (`SerializationConstants.TYPES` in upstream).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AttachedEjector {
    pub input_colors: [Option<EnumColor>; 6],
    pub strict_input: bool,
    pub output_color: Option<EnumColor>,
}

impl Default for AttachedEjector {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl AttachedEjector {
    /// Default ejector state: no colors, `strict_input = false`.
    pub const DEFAULT: Self = Self {
        input_colors: [None; 6],
        strict_input: false,
        output_color: None,
    };

    /// Creates an [`AttachedEjector`], returning [`Self::DEFAULT`] when all fields match default
    /// (`AttachedEjector.create`).
    pub fn create(
        input_colors: [Option<EnumColor>; 6],
        strict_input: bool,
        output_color: Option<EnumColor>,
    ) -> Self {
        Self {
            input_colors,
            strict_input,
            output_color,
        }
    }

    /// Creates from a slice, returning an error if `input_colors.len() != 6`.
    pub fn from_slice(
        input_colors: &[Option<EnumColor>],
        strict_input: bool,
        output_color: Option<EnumColor>,
    ) -> Result<Self, &'static str> {
        let arr: [Option<EnumColor>; 6] = input_colors
            .try_into()
            .map_err(|_| "Expected there to be an input color for each side")?;
        Ok(Self::create(arr, strict_input, output_color))
    }

    /// Encodes into Mekanism's exact NBT representation.
    pub fn to_tag(&self) -> Tag {
        let inputs = self
            .input_colors
            .iter()
            .map(|opt| match opt {
                Some(color) => Tag::String(JavaString::from(color.registry_prefix())),
                None => Tag::Compound(Compound::new()),
            })
            .collect();
        let mut map = Compound::new();
        map.insert(
            JavaString::from(serialization_constants::INPUT_COLOR),
            Tag::List(inputs),
        );
        map.insert(
            JavaString::from(serialization_constants::STRICT_INPUT),
            bool_tag(self.strict_input),
        );
        if let Some(output) = self.output_color {
            map.insert(
                JavaString::from(serialization_constants::TYPES),
                Tag::String(JavaString::from(output.registry_prefix())),
            );
        }
        Tag::Compound(map)
    }

    /// Decodes from Mekanism's exact NBT representation.
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        let Tag::List(inputs) = map.get(&JavaString::from(serialization_constants::INPUT_COLOR))?
        else {
            return None;
        };
        if inputs.len() != RelativeSide::ALL.len() {
            return None;
        }
        let mut input_colors = [None; 6];
        for (slot, item) in input_colors.iter_mut().zip(inputs.iter()) {
            *slot = match item {
                Tag::Compound(c) if c.is_empty() => None,
                Tag::String(s) => Some(EnumColor::from_serialized_name(&s.to_string_lossy())?),
                _ => return None,
            };
        }
        let strict_input =
            tag_as_bool(map.get(&JavaString::from(serialization_constants::STRICT_INPUT))?)?;
        let output_color = match map.get(&JavaString::from(serialization_constants::TYPES)) {
            None => None,
            Some(Tag::String(s)) => Some(EnumColor::from_serialized_name(&s.to_string_lossy())?),
            _ => return None,
        };
        Some(Self {
            input_colors,
            strict_input,
            output_color,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum OptionalEmptyMapColor {
    Color(EnumColor),
    Empty(BTreeMap<String, serde_json::Value>),
}

#[derive(Serialize, Deserialize)]
struct AttachedEjectorSerde {
    input_color: Vec<OptionalEmptyMapColor>,
    strict_input: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    types: Option<EnumColor>,
}

impl Serialize for AttachedEjector {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let input_color = self
            .input_colors
            .iter()
            .map(|c| match c {
                Some(color) => OptionalEmptyMapColor::Color(*color),
                None => OptionalEmptyMapColor::Empty(BTreeMap::new()),
            })
            .collect();
        AttachedEjectorSerde {
            input_color,
            strict_input: self.strict_input,
            types: self.output_color,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for AttachedEjector {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = AttachedEjectorSerde::deserialize(deserializer)?;
        if raw.input_color.len() != 6 {
            return Err(serde::de::Error::custom(
                "Expected there to be an input color for each side",
            ));
        }
        let mut input_colors = [None; 6];
        for (slot, entry) in input_colors.iter_mut().zip(raw.input_color) {
            *slot = match entry {
                OptionalEmptyMapColor::Color(c) => Some(c),
                OptionalEmptyMapColor::Empty(map) if map.is_empty() => None,
                OptionalEmptyMapColor::Empty(_) => {
                    return Err(serde::de::Error::custom(
                        "expected empty map or EnumColor string in input_color",
                    ));
                }
            };
        }
        Ok(Self {
            input_colors,
            strict_input: raw.strict_input,
            output_color: raw.types,
        })
    }
}

/// Typed [`mod_api::Component`] descriptor for `mekanism:ejector`.
#[derive(Clone, Copy, Debug, Default)]
pub struct AttachedEjectorComponent;

impl Component for AttachedEjectorComponent {
    type Value = AttachedEjector;

    fn id(&self) -> &str {
        "mekanism:ejector"
    }

    fn decode(&self, value: &Tag) -> Option<Self::Value> {
        AttachedEjector::from_tag(value)
    }

    fn encode(&self, value: Self::Value) -> Tag {
        value.to_tag()
    }
}

/// Installed count and maximum count for one upgrade type (`UpgradeAware.UpgradeAmount`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct UpgradeAmount {
    pub stored: u32,
    pub max: u32,
}

impl UpgradeAmount {
    /// Empty upgrade amount (`0 / 0`).
    pub const EMPTY: Self = Self { stored: 0, max: 0 };

    /// Creates a new [`UpgradeAmount`].
    pub const fn new(stored: u32, max: u32) -> Self {
        Self { stored, max }
    }

    /// Returns `stored / max`, or `0.0` if `max == 0` (`UpgradeAmount#fraction()`).
    pub fn fraction(self) -> f64 {
        if self.max == 0 {
            0.0
        } else {
            f64::from(self.stored) / f64::from(self.max)
        }
    }
}

/// Installed upgrades plus upgrade-slot input/output contents attached to a machine item
/// (`mekanism:upgrades`, `mekanism.common.component.component.UpgradeAware`).
///
/// Serialized format:
/// `{ "upgrades": { "<upgrade_id>": <positive_int> }, "input": <orEmptyStack>, "output": <orEmptyStack> }`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpgradeAware {
    pub upgrades: BTreeMap<Identifier, u32>,
    pub input_slot: LargeResourceStack<ItemResource>,
    pub output_slot: LargeResourceStack<ItemResource>,
}

impl Default for UpgradeAware {
    fn default() -> Self {
        Self::empty()
    }
}

impl UpgradeAware {
    /// Empty upgrade component (`UpgradeAware.EMPTY`).
    pub fn empty() -> Self {
        Self {
            upgrades: BTreeMap::new(),
            input_slot: LargeResourceStack::empty(),
            output_slot: LargeResourceStack::empty(),
        }
    }

    /// Creates a new [`UpgradeAware`]. Zero-count upgrade entries are discarded.
    pub fn new(
        upgrades: BTreeMap<Identifier, u32>,
        input_slot: LargeResourceStack<ItemResource>,
        output_slot: LargeResourceStack<ItemResource>,
    ) -> Self {
        Self {
            upgrades: upgrades.into_iter().filter(|&(_, c)| c > 0).collect(),
            input_slot,
            output_slot,
        }
    }

    /// Returns the stored upgrade count paired with `max` (`UpgradeAware#getUpgradeCount`).
    pub fn upgrade_count(&self, upgrade_id: &str, max: u32) -> UpgradeAmount {
        let Ok(id) = Identifier::parse(upgrade_id) else {
            return UpgradeAmount::EMPTY;
        };
        match self.upgrades.get(&id).copied() {
            Some(stored) => UpgradeAmount::new(stored, max),
            None => UpgradeAmount::EMPTY,
        }
    }

    /// Returns `[input_slot, output_slot]` (`UpgradeAware#slotContents()`).
    pub fn slot_contents(&self) -> [&LargeResourceStack<ItemResource>; 2] {
        [&self.input_slot, &self.output_slot]
    }

    /// Decodes only the `"upgrades"` map from NBT without requiring a `&dyn Host`, matching
    /// `UpgradeAware.UPGRADES_CODEC`'s `promotePartial` behavior (skips invalid keys or `<= 0`
    /// counts rather than failing the whole map).
    pub fn decode_upgrades_map(tag: &Tag) -> Option<BTreeMap<Identifier, u32>> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        let mut upgrades = BTreeMap::new();
        for (k, v) in map.iter() {
            let key_str = k.to_string_lossy();
            let Ok(id) = Identifier::parse(&key_str) else {
                log::error!("Failed to load stored upgrade key {key_str:?}");
                continue;
            };
            match tag_as_i32(v) {
                Some(count) if count > 0 => {
                    upgrades.insert(id, count as u32);
                }
                _ => {
                    log::error!("Failed to load stored upgrade count for {key_str}: {v:?}");
                }
            }
        }
        Some(upgrades)
    }

    /// Encodes the `"upgrades"` map into NBT.
    pub fn encode_upgrades_map(upgrades: &BTreeMap<Identifier, u32>) -> Tag {
        let mut map = Compound::new();
        for (id, &count) in upgrades {
            if count > 0 {
                map.insert(
                    JavaString::from(id.to_string().as_str()),
                    Tag::Int(count.min(i32::MAX as u32) as i32),
                );
            }
        }
        Tag::Compound(map)
    }
}

impl fmt::Display for UpgradeAmount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.stored, self.max)
    }
}

/// Host-aware codec for `mekanism:upgrades` ([`UpgradeAware`]).
#[derive(Clone, Copy, Debug, Default)]
pub struct UpgradeAwareCodec;

impl HostComponentCodec for UpgradeAwareCodec {
    type Value = UpgradeAware;

    fn id(&self) -> &'static str {
        "mekanism:upgrades"
    }

    fn encode(&self, host: &dyn Host, value: &Self::Value) -> Option<Tag> {
        let input = encode_optional_large_stack(host, &ItemResourceCodec, &value.input_slot)?;
        let output = encode_optional_large_stack(host, &ItemResourceCodec, &value.output_slot)?;
        Some(Tag::compound([
            (
                serialization_constants::UPGRADES,
                UpgradeAware::encode_upgrades_map(&value.upgrades),
            ),
            (serialization_constants::INPUT, input),
            (serialization_constants::OUTPUT, output),
        ]))
    }

    fn decode(&self, host: &dyn Host, tag: &Tag) -> Option<Self::Value> {
        let Tag::Compound(map) = tag else {
            return None;
        };
        let upgrades = map
            .get(&JavaString::from(serialization_constants::UPGRADES))
            .and_then(UpgradeAware::decode_upgrades_map)?;
        let input_slot = map
            .get(&JavaString::from(serialization_constants::INPUT))
            .map(|t| decode_or_empty_large_stack(host, &ItemResourceCodec, t))?;
        let output_slot = map
            .get(&JavaString::from(serialization_constants::OUTPUT))
            .map(|t| decode_or_empty_large_stack(host, &ItemResourceCodec, t))?;
        Some(UpgradeAware::new(upgrades, input_slot, output_slot))
    }
}
