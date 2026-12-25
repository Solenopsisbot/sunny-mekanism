// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Data map types, holder-set mergers/removers, and chemical attribute data maps
//! (`mekanism.api.datamaps`).

use crate::heat::tag_as_f64;
use crate::registries;
use crate::serialization_constants;
use mod_api::{DamageTypeKey, DataMap, DataMapError, Host, Registrar, Tag, data_map_value};
use serde::{Deserialize, Serialize};
use std::any::TypeId;
use std::fmt;
use std::sync::{OnceLock, RwLock};

/// Canonical Mekanism data map identifiers (`IMekanismDataMapTypes` / `MekanismDataMapTypes`).
pub mod ids {
    /// `minecraft:damage_type` data map for MekaSuit damage absorption ratios.
    pub const MEKA_SUIT_ABSORPTION: &str = "mekanism:mekasuit_absorption";
    /// `minecraft:item` data map for supported MekaSuit/Meka-Tool modules.
    pub const SUPPORTED_MODULES: &str = "mekanism:supported_modules";
    /// `mekanism:chemical` data map for fuel burn rate and energy density.
    pub const CHEMICAL_FUEL: &str = "mekanism:chemical_attribute_fuel";
    /// `mekanism:chemical` data map for radioactivity (Sv/h).
    pub const CHEMICAL_RADIOACTIVITY: &str = "mekanism:chemical_attribute_radioactivity";
    /// `mekanism:chemical` data map for cooled coolant properties.
    pub const COOLED_CHEMICAL_COOLANT: &str = "mekanism:chemical_attribute_cooled_coolant";
    /// `mekanism:chemical` data map for heated coolant properties.
    pub const HEATED_CHEMICAL_COOLANT: &str = "mekanism:chemical_attribute_heated_coolant";
}

/// Target registry ID for [`MekaSuitAbsorption`] (`Registries.DAMAGE_TYPE`).
pub const DAMAGE_TYPE_REGISTRY: &str = "minecraft:damage_type";

/// Error constructing or validating a Mekanism data map value.
#[derive(Clone, Debug, PartialEq)]
pub enum DataMapValueError {
    /// Damage absorption ratio was outside `[0.0, 1.0]`.
    InvalidAbsorption(f32),
    /// Fuel `maxBurnPerTick` was `< 1`.
    InvalidMaxBurnPerTick(i32),
    /// Fuel `energyPerTick` was `< 1`.
    InvalidFuelEnergy(i32),
    /// Radioactivity was `<= baseline`.
    InvalidRadioactivity(f64),
    /// Coolant target chemical was `mekanism:empty`.
    EmptyCoolantVariant,
    /// Coolant thermal enthalpy was `<= 0.0`.
    InvalidThermalEnthalpy(f64),
    /// Coolant conductivity was outside `(0.0, 1.0]`.
    InvalidConductivity(f64),
    /// Heated coolant temperature was outside `(0.0, 1_000_000.0]`.
    InvalidCoolantTemperature(f64),
    /// Duplicate chemical attribute data map type registered.
    DuplicateAttributeType(String),
}

impl fmt::Display for DataMapValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidAbsorption(_) => {
                f.write_str("Damage absorption ratio must be between zero and one inclusive")
            }
            Self::InvalidMaxBurnPerTick(v) => write!(
                f,
                "Fuel attributes must be able to burn at least 1 per tick. maxBurnPerTick: {v}"
            ),
            Self::InvalidFuelEnergy(_) => f.write_str(
                "Fuel attributes must have a per tick energy density greater than zero!",
            ),
            Self::InvalidRadioactivity(v) => write!(
                f,
                "Radiation attribute should only be used when there actually is radiation! Radioactivity: {v}"
            ),
            Self::EmptyCoolantVariant => {
                f.write_str("Coolants can not be made that point to the empty chemical")
            }
            Self::InvalidThermalEnthalpy(v) => write!(
                f,
                "Coolant attributes must have a thermal enthalpy greater than zero! Thermal Enthalpy: {v}"
            ),
            Self::InvalidConductivity(v) => write!(
                f,
                "Coolant attributes must have a conductivity greater than zero and at most one! Conductivity: {v}"
            ),
            Self::InvalidCoolantTemperature(v) => write!(
                f,
                "Coolant attributes must have a temperature greater than zero and at most {}! Temperature: {v}",
                chemical::attribute::HeatedCoolant::MAX_COOLANT_TEMP
            ),
            Self::DuplicateAttributeType(id) => {
                write!(f, "Duplicate chemical attribute type registered: {id}")
            }
        }
    }
}

impl std::error::Error for DataMapValueError {}

/// Damage type data map controlling the ratio of damage the MekaSuit absorbs
/// (`mekanism.api.datamaps.MekaSuitAbsorption`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MekaSuitAbsorption {
    absorption: f32,
}

impl MekaSuitAbsorption {
    /// Canonical data map ID (`mekanism:mekasuit_absorption`).
    pub const ID: &'static str = ids::MEKA_SUIT_ABSORPTION;

    /// Creates a validated absorption entry (`0.0..=1.0`).
    pub fn new(absorption: f32) -> Result<Self, DataMapValueError> {
        if !(0.0..=1.0).contains(&absorption) {
            return Err(DataMapValueError::InvalidAbsorption(absorption));
        }
        Ok(Self { absorption })
    }

    /// Returns the damage absorption ratio (`0.0..=1.0`).
    pub const fn absorption(self) -> f32 {
        self.absorption
    }

    /// Encodes as `{ "absorption": <float> }`.
    pub fn to_tag(self) -> Tag {
        Tag::compound([(
            serialization_constants::ABSORPTION,
            Tag::Float(self.absorption.to_bits()),
        )])
    }

    /// Decodes from either `{ "absorption": <number> }` or a bare `<number>`
    /// (matching `MekaSuitAbsorption.CODEC`).
    pub fn from_tag(tag: &Tag) -> Option<Self> {
        let raw = match tag {
            Tag::Compound(_) => tag_as_f64(tag.get(serialization_constants::ABSORPTION)?)?,
            other => tag_as_f64(other)?,
        };
        Self::new(raw as f32).ok()
    }

    /// Reads the server's loaded absorption for a registered damage type.
    pub fn get(host: &dyn Host, damage_type: DamageTypeKey) -> Result<Option<Self>, DataMapError> {
        damage_type.data(host, &MekaSuitAbsorptionMap)
    }
}

/// Server-only damage-type data map from `MekanismDataMapTypes.MEKA_SUIT_ABSORPTION`.
pub struct MekaSuitAbsorptionMap;

impl DataMap for MekaSuitAbsorptionMap {
    type Entry = DamageTypeKey;
    type Value = MekaSuitAbsorption;

    fn id(&self) -> &str {
        MekaSuitAbsorption::ID
    }
    fn decode(&self, tag: &Tag) -> Option<Self::Value> {
        MekaSuitAbsorption::from_tag(tag)
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawAbsorption {
    Object {
        #[serde(rename = "absorption")]
        absorption: f32,
    },
    Scalar(f32),
}

impl Serialize for MekaSuitAbsorption {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(1))?;
        map.serialize_entry(serialization_constants::ABSORPTION, &self.absorption)?;
        map.end()
    }
}

impl<'de> Deserialize<'de> for MekaSuitAbsorption {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = RawAbsorption::deserialize(deserializer)?;
        let val = match raw {
            RawAbsorption::Object { absorption } | RawAbsorption::Scalar(absorption) => absorption,
        };
        Self::new(val).map_err(serde::de::Error::custom)
    }
}

/// Holder-set data map merger and partial remover (`mekanism.api.datamaps.holderset`).
pub mod holderset {
    use super::ids;
    use mod_api::{DataMap, DataMapSync, Identifier, ItemKey, JavaString, Tag};

    /// Decoded representation of a NeoForge `HolderSet` value stored inside a Sunrise data map
    /// (such as `mekanism:supported_modules`).
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum HolderSetSpec {
        /// Direct deduplicated list of canonical entry identifiers (e.g. `["mekanism:energy_unit"]`).
        Direct(Vec<String>),
        /// Tag reference (without leading `#`, e.g. `"mekanism:some_tag"`).
        Tag(String),
        /// Union of nested holder sets (`neoforge:or`).
        Or(Vec<HolderSetSpec>),
        /// Difference of holder sets (`base` minus `subtracted`, for partial removal over tags).
        Difference {
            base: Box<HolderSetSpec>,
            subtracted: Box<HolderSetSpec>,
        },
    }

    impl HolderSetSpec {
        /// Returns `true` if this holder set contains only concrete entry IDs and can be merged
        /// immediately without resolving tags (`HolderSet#isImmediatelyResolvable`).
        pub fn is_immediately_resolvable(&self) -> bool {
            matches!(self, Self::Direct(_))
        }

        /// Parses a Sunrise NBT [`Tag`] produced from data-map JSON into a [`HolderSetSpec`].
        pub fn from_tag(tag: &Tag) -> Option<Self> {
            match tag {
                Tag::String(s) => {
                    let raw = s.to_string_lossy();
                    if let Some(tag_id) = raw.strip_prefix('#') {
                        let id = Identifier::parse(tag_id).ok()?;
                        Some(Self::Tag(id.to_string()))
                    } else {
                        let id = Identifier::parse(&raw).ok()?;
                        Some(Self::Direct(vec![id.to_string()]))
                    }
                }
                Tag::List(items) => {
                    let mut ids = Vec::with_capacity(items.len());
                    for item in items {
                        let Tag::String(s) = item else {
                            return None;
                        };
                        let raw = s.to_string_lossy();
                        if raw.starts_with('#') {
                            return None;
                        }
                        let id = Identifier::parse(&raw).ok()?.to_string();
                        if !ids.contains(&id) {
                            ids.push(id);
                        }
                    }
                    Some(Self::Direct(ids))
                }
                Tag::Compound(_) => {
                    let ty = match tag.get("type")? {
                        Tag::String(s) => s.to_string_lossy(),
                        _ => return None,
                    };
                    match ty.as_str() {
                        "neoforge:or" => {
                            let Tag::List(values) = tag.get("values")? else {
                                return None;
                            };
                            let mut parts = Vec::with_capacity(values.len());
                            for v in values {
                                parts.push(Self::from_tag(v)?);
                            }
                            Some(Self::Or(parts))
                        }
                        "neoforge:difference" => {
                            let base = Self::from_tag(tag.get("base")?)?;
                            let subtracted = Self::from_tag(tag.get("subtracted")?)?;
                            Some(Self::Difference {
                                base: Box::new(base),
                                subtracted: Box::new(subtracted),
                            })
                        }
                        _ => None,
                    }
                }
                _ => None,
            }
        }

        /// Encodes this [`HolderSetSpec`] back into a canonical NBT [`Tag`].
        pub fn to_tag(&self) -> Tag {
            match self {
                Self::Direct(ids) => Tag::List(
                    ids.iter()
                        .map(|id| Tag::String(JavaString::from(id.as_str())))
                        .collect(),
                ),
                Self::Tag(tag_id) => Tag::String(JavaString::from(format!("#{tag_id}").as_str())),
                Self::Or(parts) => Tag::compound([
                    ("type", Tag::String(JavaString::from("neoforge:or"))),
                    (
                        "values",
                        Tag::List(parts.iter().map(Self::to_tag).collect()),
                    ),
                ]),
                Self::Difference { base, subtracted } => Tag::compound([
                    ("type", Tag::String(JavaString::from("neoforge:difference"))),
                    ("base", base.to_tag()),
                    ("subtracted", subtracted.to_tag()),
                ]),
            }
        }

        /// Tests whether `entry_id` matches this holder set, using `in_tag(entry_id, tag_id)` to
        /// evaluate tag references.
        pub fn contains(&self, entry_id: &str, in_tag: &mut dyn FnMut(&str, &str) -> bool) -> bool {
            match self {
                Self::Direct(ids) => ids.iter().any(|id| id == entry_id),
                Self::Tag(tag_id) => in_tag(entry_id, tag_id),
                Self::Or(parts) => parts.iter().any(|p| p.contains(entry_id, in_tag)),
                Self::Difference { base, subtracted } => {
                    base.contains(entry_id, in_tag) && !subtracted.contains(entry_id, in_tag)
                }
            }
        }

        /// Resolves the value in the module registry after tags are bound. A union is a set:
        /// an explicit module that also occurs in a tag contributes one member.
        pub fn members(
            &self,
            tag_members: &mut impl FnMut(&Identifier) -> Option<Vec<Identifier>>,
        ) -> Option<std::collections::BTreeSet<Identifier>> {
            match self {
                Self::Direct(ids) => ids.iter().map(|raw| Identifier::parse(raw).ok()).collect(),
                Self::Tag(tag) => Some(
                    tag_members(&Identifier::parse(tag).ok()?)?
                        .into_iter()
                        .collect(),
                ),
                Self::Or(sets) => {
                    let mut members = std::collections::BTreeSet::new();
                    for set in sets {
                        members.extend(set.members(tag_members)?);
                    }
                    Some(members)
                }
                Self::Difference { base, subtracted } => {
                    let mut members = base.members(tag_members)?;
                    let remove = subtracted.members(tag_members)?;
                    members.retain(|id| !remove.contains(id));
                    Some(members)
                }
            }
        }

        /// Merges two holder sets (`DataMapHolderSetMerger#merge`).
        pub fn merge(first: Self, second: Self) -> Self {
            match (first, second) {
                (Self::Direct(mut a), Self::Direct(b)) => {
                    for id in b {
                        if !a.contains(&id) {
                            a.push(id);
                        }
                    }
                    Self::Direct(a)
                }
                (first, second) => {
                    let mut parts = Vec::new();
                    Self::push_flattened(&mut parts, first);
                    Self::push_flattened(&mut parts, second);
                    Self::Or(parts)
                }
            }
        }

        fn push_flattened(out: &mut Vec<Self>, set: Self) {
            match set {
                Self::Or(components) => out.extend(components),
                other => out.push(other),
            }
        }
    }

    /// Merges two NBT holder-set tags (`DataMapHolderSetMerger#merge`).
    pub fn merge_holder_set_tags(existing: &Tag, incoming: &Tag) -> Result<Tag, String> {
        let first = HolderSetSpec::from_tag(existing)
            .ok_or_else(|| "invalid existing holder set tag".to_owned())?;
        let second = HolderSetSpec::from_tag(incoming)
            .ok_or_else(|| "invalid incoming holder set tag".to_owned())?;
        Ok(HolderSetSpec::merge(first, second).to_tag())
    }

    /// Partially removes `remover` from `existing` (`DataMapHolderSetRemover#remove`).
    ///
    /// Java iterates the *resolved* value: every holder in `existing` that `remover` contains is
    /// dropped, and an empty result removes the entry (`Optional.empty()`). Resolution reads the
    /// load's tags, which [`DataMapContext`](mod_api::DataMapContext) lends here. A value this
    /// load cannot resolve — a `#tag` with no members, or an `OrHolderSet` a pack wrote out — is
    /// refused before anything replaces the prior value, because a removal the port cannot
    /// evaluate must not be stored as if it had been applied.
    pub fn remove_holder_set_tags(
        context: &dyn mod_api::DataMapContext,
        existing: &Tag,
        remover: &Tag,
    ) -> Result<Option<Tag>, String> {
        let base = HolderSetSpec::from_tag(existing)
            .ok_or_else(|| format!("invalid existing holder set tag: {existing:?}"))?;
        let to_remove = HolderSetSpec::from_tag(remover)
            .ok_or_else(|| format!("invalid remover holder set tag: {remover:?}"))?;
        // The map keys are items, but both holder sets contain ModuleData entries.
        let modules =
            Identifier::parse(crate::registries::keys::MODULES).expect("module registry id");
        let Some(base_ids) = context.holder_set(&modules, existing) else {
            return Err(format!(
                "partial removal needs a holder set this load can resolve, and {base:?} is not"
            ));
        };
        let Some(remove_ids) = context.holder_set(&modules, remover) else {
            return Err(format!(
                "partial removal needs a remover this load can resolve, and {to_remove:?} is not"
            ));
        };
        let remaining: Vec<String> = base_ids
            .into_iter()
            .filter(|id| !remove_ids.contains(id))
            .map(|id| id.to_string())
            .collect();
        Ok((!remaining.is_empty()).then(|| HolderSetSpec::Direct(remaining).to_tag()))
    }

    /// Typed Sunrise [`DataMap`] for `mekanism:supported_modules` on `minecraft:item`
    /// (`IMekanismDataMapTypes#supportedModules`).
    #[derive(Clone, Copy, Debug, Default)]
    pub struct SupportedModulesDataMap;

    impl SupportedModulesDataMap {
        /// Canonical data map ID (`mekanism:supported_modules`).
        pub const ID: &'static str = ids::SUPPORTED_MODULES;
    }

    impl DataMap for SupportedModulesDataMap {
        type Entry = ItemKey;
        type Value = HolderSetSpec;

        fn id(&self) -> &str {
            Self::ID
        }

        fn decode(&self, value: &Tag) -> Option<Self::Value> {
            HolderSetSpec::from_tag(value)
        }

        fn sync(&self) -> DataMapSync {
            DataMapSync::Required
        }

        fn merge(
            &self,
            _context: &dyn mod_api::DataMapContext,
            _entry: &Identifier,
            existing: &Tag,
            incoming: &Tag,
        ) -> Result<Tag, String> {
            merge_holder_set_tags(existing, incoming)
        }

        fn remove_partial(
            &self,
            context: &dyn mod_api::DataMapContext,
            _entry: &Identifier,
            existing: &Tag,
            remover: &Tag,
        ) -> Result<Option<Tag>, String> {
            remove_holder_set_tags(context, existing, remover)
        }
    }
}

/// Chemical attribute data maps (`mekanism.api.datamaps.chemical.attribute`).
pub mod chemical {
    /// Chemical attribute trait, built-in attributes, and attribute registration event.
    pub mod attribute {
        use super::super::{DataMapValueError, ids};
        use crate::chemical;
        use crate::heat::tag_as_f64;
        use crate::math::{clamp_to_long, multiply_clamped_i32};
        use crate::registries;
        use crate::serialization_constants;
        use crate::tags;
        use crate::text::{ApiLang, EnumColor, LangEntry, TextArg, TooltipHelper};
        use mod_api::{
            DataMapError, DataMapSync, Host, Identifier, JavaString, RawDataMap, Tag, Text,
            data_map_value,
        };
        use serde::{Deserialize, Serialize};
        use std::any::{Any, TypeId};

        pub use crate::radiation::{
            BASELINE_RADIATION, is_radiation_enabled, set_radiation_enabled,
        };

        /// Tooltip display flags mirroring Minecraft/NeoForge's `TooltipFlag`.
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub struct TooltipFlags {
            /// Advanced tooltips enabled (F3+H; `TooltipFlag#isAdvanced`).
            pub advanced: bool,
            /// Creative inventory tab tooltip (`TooltipFlag#isCreative`).
            pub creative: bool,
            /// Shift key currently held (`TooltipFlag#hasShiftDown`).
            pub shift_down: bool,
        }

        /// Context supplied to [`ChemicalAttribute::collect_tooltips`].
        pub struct ChemicalTooltipContext<'a> {
            /// Active host for tag/data-map lookups.
            pub host: &'a dyn Host,
            /// Formatter for energy, fluid, temperature, radioactivity, and percentages.
            pub helper: &'a dyn TooltipHelper,
            /// Active tooltip verbosity flags.
            pub flags: TooltipFlags,
        }

        /// Marker/behaviour trait for a chemical attribute data map value
        /// (`mekanism.api.datamaps.chemical.attribute.IChemicalAttribute`).
        pub trait ChemicalAttribute: Any + Send + Sync {
            /// Returns `true` if containers reject chemicals carrying this attribute unless their
            /// [`ChemicalAttributeValidator`](crate::chemical::ChemicalAttributeValidator)
            /// explicitly allows it (`IChemicalAttribute#needsValidation`).
            fn needs_validation(&self) -> bool {
                false
            }

            /// Appends tooltip lines describing this attribute (`IChemicalAttribute#collectTooltips`).
            fn collect_tooltips(
                &self,
                _chemical_id: &Identifier,
                _ctx: &ChemicalTooltipContext<'_>,
                _tooltips: &mut Vec<Text>,
            ) {
            }

            /// Upcasts this attribute to [`Any`] for concrete-type checks in attribute validators.
            fn as_any(&self) -> &dyn Any;
        }

        /// Chemical fuel attribute (`mekanism.api.datamaps.chemical.attribute.ChemicalFuel`).
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct ChemicalFuel {
            max_burn_per_tick: i32,
            energy_per_tick: i32,
        }

        impl ChemicalFuel {
            /// Canonical data map ID (`mekanism:chemical_attribute_fuel`).
            pub const ID: &'static str = ids::CHEMICAL_FUEL;

            /// Creates a validated fuel attribute (`max_burn_per_tick >= 1`, `energy_per_tick >= 1`).
            pub fn new(
                max_burn_per_tick: i32,
                energy_per_tick: i32,
            ) -> Result<Self, DataMapValueError> {
                if max_burn_per_tick < 1 {
                    return Err(DataMapValueError::InvalidMaxBurnPerTick(max_burn_per_tick));
                }
                if energy_per_tick < 1 {
                    return Err(DataMapValueError::InvalidFuelEnergy(energy_per_tick));
                }
                Ok(Self {
                    max_burn_per_tick,
                    energy_per_tick,
                })
            }

            /// Maximum mB burnt per tick when full (`maxBurnPerTick`).
            pub const fn max_burn_per_tick(self) -> i32 {
                self.max_burn_per_tick
            }

            /// Energy produced per tick from 1 mB of fuel (`energyPerTick`).
            pub const fn energy_per_tick(self) -> i32 {
                self.energy_per_tick
            }

            /// Energy density in 1 mB of fuel (`ChemicalFuel#energyDensity`).
            pub const fn energy_density(self) -> i32 {
                self.energy_per_tick
            }

            /// Maximum energy produced per tick (`maxBurnPerTick * energyPerTick`, clamped to `i32::MAX`).
            pub const fn max_energy_per_tick(self) -> i32 {
                multiply_clamped_i32(self.max_burn_per_tick, self.energy_per_tick)
            }

            /// Encodes as `{ "maxBurnPerTick": <int>, "energy": <int> }`.
            pub fn to_tag(self) -> Tag {
                Tag::compound([
                    (
                        serialization_constants::MAX_BURN_RATE,
                        Tag::Int(self.max_burn_per_tick),
                    ),
                    (
                        serialization_constants::ENERGY,
                        Tag::Int(self.energy_per_tick),
                    ),
                ])
            }

            /// Decodes from `{ "maxBurnPerTick": <int>, "energy": <int> }`.
            pub fn from_tag(tag: &Tag) -> Option<Self> {
                let Tag::Compound(_) = tag else {
                    return None;
                };
                let max_burn = tag_as_i32(tag.get(serialization_constants::MAX_BURN_RATE)?)?;
                let energy = tag_as_i32(tag.get(serialization_constants::ENERGY)?)?;
                Self::new(max_burn, energy).ok()
            }

            /// Builds the Sunrise [`RawDataMap`] descriptor (synced `Required` on `mekanism:chemical`).
            pub fn raw_data_map() -> RawDataMap {
                RawDataMap::new(registries::keys::CHEMICAL, Self::ID).sync(DataMapSync::Required)
            }

            /// Looks up fuel data for `chemical_id` on `host`.
            pub fn get(host: &dyn Host, chemical_id: &str) -> Result<Option<Self>, DataMapError> {
                match data_map_value(host, registries::keys::CHEMICAL, chemical_id, Self::ID)? {
                    Some(tag) => Self::from_tag(tag)
                        .map(Some)
                        .ok_or(DataMapError::Undecodable),
                    None => Ok(None),
                }
            }
        }

        impl ChemicalAttribute for ChemicalFuel {
            fn collect_tooltips(
                &self,
                _chemical_id: &Identifier,
                ctx: &ChemicalTooltipContext<'_>,
                tooltips: &mut Vec<Text>,
            ) {
                tooltips.push(
                    ApiLang::ChemicalAttributeFuelMaxBurn.translate_colored_args(
                        EnumColor::Gray,
                        &[
                            TextArg::EnumColor(EnumColor::Indigo),
                            TextArg::from(
                                ctx.helper
                                    .get_fluid_display(i64::from(self.max_burn_per_tick), true),
                            ),
                        ],
                    ),
                );
                tooltips.push(
                    ApiLang::ChemicalAttributeFuelEnergyDensity.translate_colored_args(
                        EnumColor::Gray,
                        &[
                            TextArg::EnumColor(EnumColor::Indigo),
                            TextArg::from(ctx.helper.get_energy_per_mb_display_short(
                                i64::from(self.energy_density()),
                                ctx.flags.shift_down,
                            )),
                        ],
                    ),
                );
                tooltips.push(
                    ApiLang::ChemicalAttributeFuelEnergyMaxTotal.translate_colored_args(
                        EnumColor::Gray,
                        &[
                            TextArg::EnumColor(EnumColor::Indigo),
                            TextArg::from(ctx.helper.get_energy_display(
                                i64::from(self.max_energy_per_tick()),
                                true,
                                ctx.flags.shift_down,
                            )),
                        ],
                    ),
                );
            }

            fn as_any(&self) -> &dyn Any {
                self
            }
        }

        #[derive(Serialize, Deserialize)]
        struct RawChemicalFuel {
            #[serde(rename = "maxBurnPerTick")]
            max_burn_per_tick: i32,
            #[serde(rename = "energy")]
            energy_per_tick: i32,
        }

        impl Serialize for ChemicalFuel {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                RawChemicalFuel {
                    max_burn_per_tick: self.max_burn_per_tick,
                    energy_per_tick: self.energy_per_tick,
                }
                .serialize(serializer)
            }
        }

        impl<'de> Deserialize<'de> for ChemicalFuel {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let raw = RawChemicalFuel::deserialize(deserializer)?;
                Self::new(raw.max_burn_per_tick, raw.energy_per_tick)
                    .map_err(serde::de::Error::custom)
            }
        }

        /// Chemical radioactivity attribute in Sv/h
        /// (`mekanism.api.datamaps.chemical.attribute.ChemicalRadioactivity`).
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct ChemicalRadioactivity {
            radioactivity: f64,
        }

        impl ChemicalRadioactivity {
            /// Canonical data map ID (`mekanism:chemical_attribute_radioactivity`).
            pub const ID: &'static str = ids::CHEMICAL_RADIOACTIVITY;

            /// Creates a validated radioactivity attribute (`radioactivity > BASELINE_RADIATION`).
            pub fn new(radioactivity: f64) -> Result<Self, DataMapValueError> {
                if !radioactivity.is_finite() || radioactivity <= BASELINE_RADIATION {
                    return Err(DataMapValueError::InvalidRadioactivity(radioactivity));
                }
                Ok(Self { radioactivity })
            }

            /// Radioactivity in Sv/h.
            pub const fn radioactivity(self) -> f64 {
                self.radioactivity
            }

            /// Encodes as `{ "radioactivity": <double> }`.
            pub fn to_tag(self) -> Tag {
                Tag::compound([(
                    serialization_constants::RADIOACTIVITY,
                    Tag::Double(self.radioactivity.to_bits()),
                )])
            }

            /// Encodes in compressed scalar network form (`RADIOACTIVITY_CODEC`).
            pub fn to_network_tag(self) -> Tag {
                Tag::Double(self.radioactivity.to_bits())
            }

            /// Decodes from either `{ "radioactivity": <double> }` or a bare `<double>`.
            pub fn from_tag(tag: &Tag) -> Option<Self> {
                let raw = match tag {
                    Tag::Compound(_) => {
                        tag_as_f64(tag.get(serialization_constants::RADIOACTIVITY)?)?
                    }
                    other => tag_as_f64(other)?,
                };
                Self::new(raw).ok()
            }

            /// Builds the Sunrise [`RawDataMap`] descriptor (synced `Required` with compressed
            /// scalar `network_value` projection, matching `MekanismDataMapTypes.java:46-47`).
            pub fn raw_data_map() -> RawDataMap {
                RawDataMap::new(registries::keys::CHEMICAL, Self::ID)
                    .sync(DataMapSync::Required)
                    .network_value(|tag| Self::from_tag(tag).map(Self::to_network_tag))
            }

            /// Looks up radioactivity data for `chemical_id` on `host`.
            pub fn get(host: &dyn Host, chemical_id: &str) -> Result<Option<Self>, DataMapError> {
                match data_map_value(host, registries::keys::CHEMICAL, chemical_id, Self::ID)? {
                    Some(tag) => Self::from_tag(tag)
                        .map(Some)
                        .ok_or(DataMapError::Undecodable),
                    None => Ok(None),
                }
            }
        }

        impl ChemicalAttribute for ChemicalRadioactivity {
            fn needs_validation(&self) -> bool {
                is_radiation_enabled()
            }

            fn collect_tooltips(
                &self,
                chemical_id: &Identifier,
                ctx: &ChemicalTooltipContext<'_>,
                tooltips: &mut Vec<Text>,
            ) {
                if !self.needs_validation() {
                    return;
                }
                tooltips.push(
                    ApiLang::ChemicalAttributeRadiation.translate_colored_args(
                        EnumColor::Gray,
                        &[
                            TextArg::EnumColor(EnumColor::Indigo),
                            TextArg::from(
                                ctx.helper
                                    .get_radioactivity_display_short(self.radioactivity),
                            ),
                        ],
                    ),
                );
                let id_str = chemical_id.to_string();
                let is_decay_immune = ctx
                    .host
                    .registry_entry(registries::keys::CHEMICAL, &id_str)
                    .and_then(|entry| {
                        ctx.host.registry_entry_in_tag(
                            &entry,
                            tags::chemicals::WASTE_BARREL_DECAY_BLACKLIST.id(),
                        )
                    })
                    .unwrap_or(false);
                if is_decay_immune {
                    tooltips.push(ApiLang::DecayImmune.translate_colored(EnumColor::Aqua));
                }
            }

            fn as_any(&self) -> &dyn Any {
                self
            }
        }

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum RawRadioactivity {
            Object {
                #[serde(rename = "radioactivity")]
                radioactivity: f64,
            },
            Scalar(f64),
        }

        impl Serialize for ChemicalRadioactivity {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                use serde::ser::SerializeMap;
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry(serialization_constants::RADIOACTIVITY, &self.radioactivity)?;
                map.end()
            }
        }

        impl<'de> Deserialize<'de> for ChemicalRadioactivity {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let raw = RawRadioactivity::deserialize(deserializer)?;
                let val = match raw {
                    RawRadioactivity::Object { radioactivity }
                    | RawRadioactivity::Scalar(radioactivity) => radioactivity,
                };
                Self::new(val).map_err(serde::de::Error::custom)
            }
        }

        /// Shared coolant attribute contract (`mekanism.api.datamaps.chemical.attribute.IChemicalCoolant`).
        pub trait ChemicalCoolant: ChemicalAttribute {
            /// Energy one mB of this chemical can store (`> 0.0`).
            fn thermal_enthalpy(&self) -> f64;

            /// Proportion of heat transferred per tick (`(0.0, 1.0]`).
            fn conductivity(&self) -> f64;

            /// Target chemical ID after undergoing temperature change (`!= mekanism:empty`).
            fn other_variant(&self) -> &Identifier;

            /// Appends the shared coolant efficiency and thermal enthalpy tooltips.
            fn collect_coolant_tooltips(
                &self,
                ctx: &ChemicalTooltipContext<'_>,
                tooltips: &mut Vec<Text>,
            ) {
                tooltips.push(
                    ApiLang::ChemicalAttributeCoolantEfficiency.translate_colored_args(
                        EnumColor::Gray,
                        &[
                            TextArg::EnumColor(EnumColor::Indigo),
                            TextArg::from(ctx.helper.get_percent(self.conductivity())),
                        ],
                    ),
                );
                tooltips.push(
                    ApiLang::ChemicalAttributeCoolantEnthalpy.translate_colored_args(
                        EnumColor::Gray,
                        &[
                            TextArg::EnumColor(EnumColor::Indigo),
                            TextArg::from(ctx.helper.get_energy_per_mb_display_short(
                                clamp_to_long(self.thermal_enthalpy()),
                                ctx.flags.shift_down,
                            )),
                        ],
                    ),
                );
            }
        }

        /// Validates shared coolant parameters (`IChemicalCoolant#validateCoolantParams`).
        pub fn validate_coolant_params(
            other_variant: &Identifier,
            thermal_enthalpy: f64,
            conductivity: f64,
        ) -> Result<(), DataMapValueError> {
            if other_variant.as_str() == chemical::ids::EMPTY {
                return Err(DataMapValueError::EmptyCoolantVariant);
            }
            if !thermal_enthalpy.is_finite() || thermal_enthalpy <= 0.0 {
                return Err(DataMapValueError::InvalidThermalEnthalpy(thermal_enthalpy));
            }
            if !conductivity.is_finite() || conductivity <= 0.0 || conductivity > 1.0 {
                return Err(DataMapValueError::InvalidConductivity(conductivity));
            }
            Ok(())
        }

        /// Cooled coolant attribute (`mekanism.api.datamaps.chemical.attribute.CooledCoolant`).
        #[derive(Clone, Debug, PartialEq)]
        pub struct CooledCoolant {
            other_variant: Identifier,
            thermal_enthalpy: f64,
            conductivity: f64,
        }

        impl CooledCoolant {
            /// Canonical data map ID (`mekanism:chemical_attribute_cooled_coolant`).
            pub const ID: &'static str = ids::COOLED_CHEMICAL_COOLANT;
            /// Default conductivity when omitted from JSON (`1.0`).
            pub const DEFAULT_CONDUCTIVITY: f64 = 1.0;

            /// Creates a validated [`CooledCoolant`].
            pub fn new(
                hot_variant: Identifier,
                thermal_enthalpy: f64,
                conductivity: f64,
            ) -> Result<Self, DataMapValueError> {
                validate_coolant_params(&hot_variant, thermal_enthalpy, conductivity)?;
                Ok(Self {
                    other_variant: hot_variant,
                    thermal_enthalpy,
                    conductivity,
                })
            }

            /// Encodes as `{ "hot_variant": ..., "thermal_enthalpy": ..., "conductivity": ... }`.
            pub fn to_tag(&self) -> Tag {
                Tag::compound([
                    (
                        serialization_constants::HOT_VARIANT,
                        Tag::String(JavaString::from(self.other_variant.as_str())),
                    ),
                    (
                        serialization_constants::THERMAL_ENTHALPY,
                        Tag::Double(self.thermal_enthalpy.to_bits()),
                    ),
                    (
                        serialization_constants::CONDUCTIVITY,
                        Tag::Double(self.conductivity.to_bits()),
                    ),
                ])
            }

            /// Decodes from NBT tag (defaulting `conductivity` to `1.0`).
            pub fn from_tag(tag: &Tag) -> Option<Self> {
                let Tag::Compound(_) = tag else {
                    return None;
                };
                let hot_variant = match tag.get(serialization_constants::HOT_VARIANT)? {
                    Tag::String(s) => Identifier::parse(&s.to_string_lossy()).ok()?,
                    _ => return None,
                };
                let thermal_enthalpy =
                    tag_as_f64(tag.get(serialization_constants::THERMAL_ENTHALPY)?)?;
                let conductivity = match tag.get(serialization_constants::CONDUCTIVITY) {
                    Some(v) => tag_as_f64(v)?,
                    None => Self::DEFAULT_CONDUCTIVITY,
                };
                Self::new(hot_variant, thermal_enthalpy, conductivity).ok()
            }

            /// Builds the Sunrise [`RawDataMap`] descriptor (synced `Required` on `mekanism:chemical`).
            pub fn raw_data_map() -> RawDataMap {
                RawDataMap::new(registries::keys::CHEMICAL, Self::ID).sync(DataMapSync::Required)
            }

            /// Looks up cooled coolant data for `chemical_id` on `host`.
            pub fn get(host: &dyn Host, chemical_id: &str) -> Result<Option<Self>, DataMapError> {
                match data_map_value(host, registries::keys::CHEMICAL, chemical_id, Self::ID)? {
                    Some(tag) => Self::from_tag(tag)
                        .map(Some)
                        .ok_or(DataMapError::Undecodable),
                    None => Ok(None),
                }
            }
        }

        impl ChemicalAttribute for CooledCoolant {
            fn collect_tooltips(
                &self,
                _chemical_id: &Identifier,
                ctx: &ChemicalTooltipContext<'_>,
                tooltips: &mut Vec<Text>,
            ) {
                self.collect_coolant_tooltips(ctx, tooltips);
            }

            fn as_any(&self) -> &dyn Any {
                self
            }
        }

        impl ChemicalCoolant for CooledCoolant {
            fn thermal_enthalpy(&self) -> f64 {
                self.thermal_enthalpy
            }

            fn conductivity(&self) -> f64 {
                self.conductivity
            }

            fn other_variant(&self) -> &Identifier {
                &self.other_variant
            }
        }

        #[derive(Serialize, Deserialize)]
        struct RawCooledCoolant {
            #[serde(rename = "hot_variant")]
            hot_variant: String,
            #[serde(rename = "thermal_enthalpy")]
            thermal_enthalpy: f64,
            #[serde(default = "default_cooled_conductivity", rename = "conductivity")]
            conductivity: f64,
        }

        fn default_cooled_conductivity() -> f64 {
            CooledCoolant::DEFAULT_CONDUCTIVITY
        }

        impl Serialize for CooledCoolant {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                RawCooledCoolant {
                    hot_variant: self.other_variant.to_string(),
                    thermal_enthalpy: self.thermal_enthalpy,
                    conductivity: self.conductivity,
                }
                .serialize(serializer)
            }
        }

        impl<'de> Deserialize<'de> for CooledCoolant {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let raw = RawCooledCoolant::deserialize(deserializer)?;
                let id = Identifier::parse(&raw.hot_variant)
                    .map_err(|_| serde::de::Error::custom("invalid hot_variant identifier"))?;
                Self::new(id, raw.thermal_enthalpy, raw.conductivity)
                    .map_err(serde::de::Error::custom)
            }
        }

        /// Heated coolant attribute (`mekanism.api.datamaps.chemical.attribute.HeatedCoolant`).
        #[derive(Clone, Debug, PartialEq)]
        pub struct HeatedCoolant {
            other_variant: Identifier,
            thermal_enthalpy: f64,
            conductivity: f64,
            temperature: f64,
        }

        impl HeatedCoolant {
            /// Canonical data map ID (`mekanism:chemical_attribute_heated_coolant`).
            pub const ID: &'static str = ids::HEATED_CHEMICAL_COOLANT;
            /// Default cooling efficiency (`0.4`).
            pub const BASE_COOLING_EFFICIENCY: f64 = 0.4;
            /// Default heated coolant temperature (`100_000.0`).
            pub const BASE_COOLANT_TEMP: f64 = 100_000.0;
            /// Maximum permitted heated coolant temperature (`1_000_000.0`).
            pub const MAX_COOLANT_TEMP: f64 = 1_000_000.0;

            /// Creates a validated [`HeatedCoolant`] with explicit `conductivity` and `temperature`.
            pub fn new(
                cool_variant: Identifier,
                thermal_enthalpy: f64,
                conductivity: f64,
                temperature: f64,
            ) -> Result<Self, DataMapValueError> {
                validate_coolant_params(&cool_variant, thermal_enthalpy, conductivity)?;
                if !temperature.is_finite()
                    || temperature <= 0.0
                    || temperature > Self::MAX_COOLANT_TEMP
                {
                    return Err(DataMapValueError::InvalidCoolantTemperature(temperature));
                }
                Ok(Self {
                    other_variant: cool_variant,
                    thermal_enthalpy,
                    conductivity,
                    temperature,
                })
            }

            /// Creates a [`HeatedCoolant`] with default conductivity (`0.4`) and temperature (`100_000.0`).
            pub fn with_defaults(
                cool_variant: Identifier,
                thermal_enthalpy: f64,
            ) -> Result<Self, DataMapValueError> {
                Self::new(
                    cool_variant,
                    thermal_enthalpy,
                    Self::BASE_COOLING_EFFICIENCY,
                    Self::BASE_COOLANT_TEMP,
                )
            }

            /// Temperature of the heated coolant (`(0.0, 1_000_000.0]`).
            pub const fn temperature(&self) -> f64 {
                self.temperature
            }

            /// Encodes as `{ "cool_variant": ..., "thermal_enthalpy": ..., "conductivity": ..., "temperature": ... }`.
            pub fn to_tag(&self) -> Tag {
                Tag::compound([
                    (
                        serialization_constants::COOL_VARIANT,
                        Tag::String(JavaString::from(self.other_variant.as_str())),
                    ),
                    (
                        serialization_constants::THERMAL_ENTHALPY,
                        Tag::Double(self.thermal_enthalpy.to_bits()),
                    ),
                    (
                        serialization_constants::CONDUCTIVITY,
                        Tag::Double(self.conductivity.to_bits()),
                    ),
                    (
                        serialization_constants::TEMPERATURE,
                        Tag::Double(self.temperature.to_bits()),
                    ),
                ])
            }

            /// Decodes from NBT tag (defaulting `conductivity` to `0.4` and `temperature` to `100_000.0`).
            pub fn from_tag(tag: &Tag) -> Option<Self> {
                let Tag::Compound(_) = tag else {
                    return None;
                };
                let cool_variant = match tag.get(serialization_constants::COOL_VARIANT)? {
                    Tag::String(s) => Identifier::parse(&s.to_string_lossy()).ok()?,
                    _ => return None,
                };
                let thermal_enthalpy =
                    tag_as_f64(tag.get(serialization_constants::THERMAL_ENTHALPY)?)?;
                let conductivity = match tag.get(serialization_constants::CONDUCTIVITY) {
                    Some(v) => tag_as_f64(v)?,
                    None => Self::BASE_COOLING_EFFICIENCY,
                };
                let temperature = match tag.get(serialization_constants::TEMPERATURE) {
                    Some(v) => tag_as_f64(v)?,
                    None => Self::BASE_COOLANT_TEMP,
                };
                Self::new(cool_variant, thermal_enthalpy, conductivity, temperature).ok()
            }

            /// Builds the Sunrise [`RawDataMap`] descriptor (synced `Required` on `mekanism:chemical`).
            pub fn raw_data_map() -> RawDataMap {
                RawDataMap::new(registries::keys::CHEMICAL, Self::ID).sync(DataMapSync::Required)
            }

            /// Looks up heated coolant data for `chemical_id` on `host`.
            pub fn get(host: &dyn Host, chemical_id: &str) -> Result<Option<Self>, DataMapError> {
                match data_map_value(host, registries::keys::CHEMICAL, chemical_id, Self::ID)? {
                    Some(tag) => Self::from_tag(tag)
                        .map(Some)
                        .ok_or(DataMapError::Undecodable),
                    None => Ok(None),
                }
            }
        }

        impl ChemicalAttribute for HeatedCoolant {
            fn collect_tooltips(
                &self,
                _chemical_id: &Identifier,
                ctx: &ChemicalTooltipContext<'_>,
                tooltips: &mut Vec<Text>,
            ) {
                self.collect_coolant_tooltips(ctx, tooltips);
                tooltips.push(
                    ApiLang::ChemicalAttributeCoolantTemperature.translate_colored_args(
                        EnumColor::Gray,
                        &[
                            TextArg::EnumColor(EnumColor::Indigo),
                            TextArg::from(
                                ctx.helper.get_temperature_display_short(self.temperature),
                            ),
                        ],
                    ),
                );
            }

            fn as_any(&self) -> &dyn Any {
                self
            }
        }

        impl ChemicalCoolant for HeatedCoolant {
            fn thermal_enthalpy(&self) -> f64 {
                self.thermal_enthalpy
            }

            fn conductivity(&self) -> f64 {
                self.conductivity
            }

            fn other_variant(&self) -> &Identifier {
                &self.other_variant
            }
        }

        #[derive(Serialize, Deserialize)]
        struct RawHeatedCoolant {
            #[serde(rename = "cool_variant")]
            cool_variant: String,
            #[serde(rename = "thermal_enthalpy")]
            thermal_enthalpy: f64,
            #[serde(default = "default_heated_conductivity", rename = "conductivity")]
            conductivity: f64,
            #[serde(default = "default_heated_temperature", rename = "temperature")]
            temperature: f64,
        }

        fn default_heated_conductivity() -> f64 {
            HeatedCoolant::BASE_COOLING_EFFICIENCY
        }

        fn default_heated_temperature() -> f64 {
            HeatedCoolant::BASE_COOLANT_TEMP
        }

        impl Serialize for HeatedCoolant {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                RawHeatedCoolant {
                    cool_variant: self.other_variant.to_string(),
                    thermal_enthalpy: self.thermal_enthalpy,
                    conductivity: self.conductivity,
                    temperature: self.temperature,
                }
                .serialize(serializer)
            }
        }

        impl<'de> Deserialize<'de> for HeatedCoolant {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let raw = RawHeatedCoolant::deserialize(deserializer)?;
                let id = Identifier::parse(&raw.cool_variant)
                    .map_err(|_| serde::de::Error::custom("invalid cool_variant identifier"))?;
                Self::new(id, raw.thermal_enthalpy, raw.conductivity, raw.temperature)
                    .map_err(serde::de::Error::custom)
            }
        }

        /// Descriptor of one registered chemical attribute data map.
        #[derive(Clone)]
        pub struct ChemicalAttributeDescriptor {
            /// Canonical namespaced data map ID on `mekanism:chemical`.
            pub map_id: &'static str,
            /// Concrete Rust `TypeId` of the attribute type.
            pub type_id: TypeId,
            /// Decoder turning raw NBT data map values into boxed [`ChemicalAttribute`] objects.
            pub decode: fn(&Tag) -> Option<Box<dyn ChemicalAttribute>>,
        }

        impl ChemicalAttributeDescriptor {
            /// Builds a descriptor for attribute type `A` at `map_id`.
            pub fn new<A: ChemicalAttribute>(
                map_id: &'static str,
                decode: fn(&Tag) -> Option<Box<dyn ChemicalAttribute>>,
            ) -> Self {
                Self {
                    map_id,
                    type_id: TypeId::of::<A>(),
                    decode,
                }
            }
        }

        /// Event allowing addon mods to register custom chemical attribute data maps
        /// (`mekanism.api.datamaps.chemical.attribute.ChemicalAttributeTypeRegistrationEvent`).
        #[derive(mod_api::Event)]
        #[event(id = "mekanism:chemical_attribute_type_registration")]
        #[non_exhaustive]
        pub struct ChemicalAttributeTypeRegistrationEvent {
            attribute_types: Vec<ChemicalAttributeDescriptor>,
        }

        impl ChemicalAttributeTypeRegistrationEvent {
            /// Creates a registration event pre-populated with existing descriptors.
            pub fn new(attribute_types: Vec<ChemicalAttributeDescriptor>) -> Self {
                Self { attribute_types }
            }

            /// Registers a new chemical attribute type, rejecting duplicate map IDs.
            pub fn register(
                &mut self,
                descriptor: ChemicalAttributeDescriptor,
            ) -> Result<(), DataMapValueError> {
                if self
                    .attribute_types
                    .iter()
                    .any(|existing| existing.map_id == descriptor.map_id)
                {
                    return Err(DataMapValueError::DuplicateAttributeType(
                        descriptor.map_id.to_owned(),
                    ));
                }
                self.attribute_types.push(descriptor);
                Ok(())
            }

            /// Returns the accumulated attribute descriptors.
            pub fn attribute_types(&self) -> &[ChemicalAttributeDescriptor] {
                &self.attribute_types
            }

            /// Consumes the event and returns the registered descriptors.
            pub fn into_attribute_types(self) -> Vec<ChemicalAttributeDescriptor> {
                self.attribute_types
            }
        }

        fn tag_as_i32(tag: &Tag) -> Option<i32> {
            match tag {
                Tag::Int(n) => Some(*n),
                Tag::Long(n) => i32::try_from(*n).ok(),
                Tag::Short(n) => Some(i32::from(*n)),
                Tag::Byte(n) => Some(i32::from(*n)),
                _ => None,
            }
        }
    }
}

use chemical::attribute::{
    ChemicalAttribute, ChemicalAttributeDescriptor, ChemicalFuel, ChemicalRadioactivity,
    CooledCoolant, HeatedCoolant,
};

fn builtin_chemical_attribute_descriptors() -> Vec<ChemicalAttributeDescriptor> {
    vec![
        ChemicalAttributeDescriptor::new::<ChemicalFuel>(ChemicalFuel::ID, |tag| {
            ChemicalFuel::from_tag(tag).map(|v| Box::new(v) as Box<dyn ChemicalAttribute>)
        }),
        ChemicalAttributeDescriptor::new::<ChemicalRadioactivity>(
            ChemicalRadioactivity::ID,
            |tag| {
                ChemicalRadioactivity::from_tag(tag)
                    .map(|v| Box::new(v) as Box<dyn ChemicalAttribute>)
            },
        ),
        ChemicalAttributeDescriptor::new::<CooledCoolant>(CooledCoolant::ID, |tag| {
            CooledCoolant::from_tag(tag).map(|v| Box::new(v) as Box<dyn ChemicalAttribute>)
        }),
        ChemicalAttributeDescriptor::new::<HeatedCoolant>(HeatedCoolant::ID, |tag| {
            HeatedCoolant::from_tag(tag).map(|v| Box::new(v) as Box<dyn ChemicalAttribute>)
        }),
    ]
}

fn attribute_store() -> &'static RwLock<Vec<ChemicalAttributeDescriptor>> {
    static STORE: OnceLock<RwLock<Vec<ChemicalAttributeDescriptor>>> = OnceLock::new();
    STORE.get_or_init(|| RwLock::new(builtin_chemical_attribute_descriptors()))
}

/// Returns a snapshot of all registered chemical attribute data map descriptors
/// (`IMekanismDataMapTypes#chemicalAttributeTypes`).
pub fn chemical_attribute_types() -> Vec<ChemicalAttributeDescriptor> {
    attribute_store()
        .read()
        .expect("chemical attribute registry poisoned")
        .clone()
}

/// Registers an additional chemical attribute data map descriptor, rejecting duplicate map IDs.
pub fn register_chemical_attribute_type(
    descriptor: ChemicalAttributeDescriptor,
) -> Result<(), DataMapValueError> {
    let mut guard = attribute_store()
        .write()
        .expect("chemical attribute registry poisoned");
    if guard.iter().any(|d| d.map_id == descriptor.map_id) {
        return Err(DataMapValueError::DuplicateAttributeType(
            descriptor.map_id.to_owned(),
        ));
    }
    guard.push(descriptor);
    Ok(())
}

/// Looks up all decoded [`ChemicalAttribute`] values attached to `chemical_id` on `host`.
pub fn chemical_attributes_for(
    host: &dyn Host,
    chemical_id: &str,
) -> Vec<(TypeId, Box<dyn ChemicalAttribute>)> {
    let mut out = Vec::new();
    for desc in chemical_attribute_types() {
        if let Ok(Some(tag)) =
            data_map_value(host, registries::keys::CHEMICAL, chemical_id, desc.map_id)
            && let Some(attr) = (desc.decode)(tag)
        {
            out.push((desc.type_id, attr));
        }
    }
    out
}

/// Registers all six built-in Mekanism data maps on Sunrise's [`Registrar`]
/// (`MekanismDataMapTypes.REGISTER`).
pub fn register_mekanism_data_maps(r: &mut dyn Registrar) {
    r.register_data_map(MekaSuitAbsorptionMap);
    r.register_data_map(holderset::SupportedModulesDataMap);
    r.register_data_map_by_name(ChemicalFuel::raw_data_map());
    r.register_data_map_by_name(ChemicalRadioactivity::raw_data_map());
    r.register_data_map_by_name(CooledCoolant::raw_data_map());
    r.register_data_map_by_name(HeatedCoolant::raw_data_map());
}

#[cfg(test)]
mod tests {
    use super::chemical::attribute::*;
    use super::holderset::*;
    use super::*;
    use mod_api::{Identifier, JavaString};

    #[test]
    fn mekasuit_absorption_accepts_object_and_scalar_and_validates_bounds() {
        let obj: MekaSuitAbsorption = serde_json::from_str(r#"{"absorption": 0.75}"#).unwrap();
        assert_eq!(obj.absorption(), 0.75);
        let scalar: MekaSuitAbsorption = serde_json::from_str("1.0").unwrap();
        assert_eq!(scalar.absorption(), 1.0);
        assert!(MekaSuitAbsorption::new(-0.01).is_err());
        assert!(MekaSuitAbsorption::new(1.01).is_err());
        assert_eq!(MekaSuitAbsorption::from_tag(&obj.to_tag()), Some(obj));
        assert_eq!(
            MekaSuitAbsorption::from_tag(&Tag::Double(0.5_f64.to_bits())),
            Some(MekaSuitAbsorption::new(0.5).unwrap())
        );
    }

    #[test]
    fn typed_absorption_reads_the_damage_type_map() {
        // Generated data_maps/damage_type/mekasuit_absorption.json:6–8.
        let mut host = mod_api::testing::FakeHost::new();
        host.data_maps.set(
            "minecraft:damage_type",
            "mekanism:mekasuit_absorption",
            &[(
                "minecraft:sonic_boom",
                Tag::compound([("absorption", Tag::Double(0.75_f64.to_bits()))]),
            )],
        );
        let values: Vec<_> = MekaSuitAbsorptionMap
            .entries(&host)
            .unwrap()
            .map(|(id, absorption)| (id, absorption.unwrap().absorption()))
            .collect();
        assert_eq!(values, [("minecraft:sonic_boom", 0.75)]);
    }

    /// The tags one load resolves, for [`mod_api::DataMapContext`]'s removal reads.
    struct TagSets(
        Identifier,
        std::collections::HashMap<String, Vec<&'static str>>,
    );

    impl mod_api::DataMapContext for TagSets {
        fn registry(&self) -> &Identifier {
            &self.0
        }
        fn contains_entry(&self, registry: &Identifier, entry: &Identifier) -> bool {
            match registry.as_str() {
                "minecraft:item" => entry.as_str() == "minecraft:netherite_helmet",
                crate::registries::keys::MODULES => matches!(
                    entry.as_str(),
                    "mekanism:energy_unit" | "mekanism:laser_dissipation_unit"
                ),
                _ => false,
            }
        }
        fn tag_members(&self, registry: &Identifier, tag: &Identifier) -> Option<Vec<Identifier>> {
            if registry.as_str() != crate::registries::keys::MODULES {
                return None;
            }
            self.1.get(tag.as_str()).map(|ids| {
                ids.iter()
                    .map(|id| Identifier::parse(id).expect("fixture tag member"))
                    .collect()
            })
        }
    }

    #[test]
    fn holder_set_merger_and_remover_match_supported_modules() {
        let single = Tag::String(JavaString::from("mekanism:energy_unit"));
        let list = Tag::List(vec![
            Tag::String(JavaString::from("mekanism:laser_dissipation_unit")),
            Tag::String(JavaString::from("mekanism:energy_unit")),
        ]);
        let merged = merge_holder_set_tags(&single, &list).unwrap();
        assert_eq!(
            HolderSetSpec::from_tag(&merged),
            Some(HolderSetSpec::Direct(vec![
                "mekanism:energy_unit".into(),
                "mekanism:laser_dissipation_unit".into(),
            ]))
        );

        let context = TagSets(
            Identifier::parse("minecraft:item").unwrap(),
            std::collections::HashMap::from([(
                "mekanism:custom_modules".to_owned(),
                vec!["mekanism:energy_unit", "mekanism:laser_dissipation_unit"],
            )]),
        );
        let removed = remove_holder_set_tags(&context, &merged, &single)
            .unwrap()
            .unwrap();
        assert_eq!(
            HolderSetSpec::from_tag(&removed),
            Some(HolderSetSpec::Direct(vec![
                "mekanism:laser_dissipation_unit".into(),
            ]))
        );

        // Removing the last entry yields None (entry removed completely).
        let last = Tag::String(JavaString::from("mekanism:laser_dissipation_unit"));
        assert_eq!(
            remove_holder_set_tags(&context, &removed, &last).unwrap(),
            None
        );

        // DataMapHolderSetRemover.java:31–39 iterates the resolved value: a tag-backed set
        // yields its members, so removing one member leaves the others.
        let over_tag = Tag::String("#mekanism:custom_modules".into());
        let trimmed = remove_holder_set_tags(&context, &over_tag, &single)
            .unwrap()
            .unwrap();
        assert_eq!(
            HolderSetSpec::from_tag(&trimmed),
            Some(HolderSetSpec::Direct(vec![
                "mekanism:laser_dissipation_unit".into(),
            ]))
        );
        // The typed map goes through the same context-read removal.
        assert_eq!(
            SupportedModulesDataMap
                .remove_partial(
                    &context,
                    &Identifier::parse("minecraft:netherite_helmet").unwrap(),
                    &over_tag,
                    &single,
                )
                .unwrap(),
            Some(trimmed)
        );

        // A valid item key cannot stand in for an unregistered module.
        let item = Tag::String("minecraft:netherite_helmet".into());
        assert!(remove_holder_set_tags(&context, &merged, &item).is_err());
        assert!(remove_holder_set_tags(&context, &item, &single).is_err());

        // A tag this load cannot resolve is refused before the prior value is replaced.
        let absent = Tag::String("#addon:absent".into());
        let error = remove_holder_set_tags(&context, &absent, &single).unwrap_err();
        assert!(error.contains("addon:absent"), "{error}");
        // A list holding a tag is not a direct holder set, so it is refused as malformed.
        assert!(remove_holder_set_tags(&context, &Tag::List(vec![absent]), &single).is_err());

        // Merging a tag with a direct set produces neoforge:or and flattens nested Ors.
        let tag_ref = Tag::String(JavaString::from("#mekanism:custom_modules"));
        let or_merged = merge_holder_set_tags(&tag_ref, &single).unwrap();
        let or_twice = merge_holder_set_tags(&or_merged, &last).unwrap();
        let parsed = HolderSetSpec::from_tag(&or_twice).unwrap();
        assert!(matches!(parsed, HolderSetSpec::Or(ref parts) if parts.len() == 3));
    }

    #[test]
    fn supported_module_union_resolves_tag_and_explicit_duplicate_once() {
        // DataMapHolderSetMerger.java:31–40 and ModuleHelper.java:147–153.
        let tag = Tag::String("#addon:units".into());
        let unit = Tag::String("mekanism:energy_unit".into());
        let union = merge_holder_set_tags(&tag, &unit).unwrap();
        let energy = Identifier::parse("mekanism:energy_unit").unwrap();
        let members = HolderSetSpec::from_tag(&union)
            .unwrap()
            .members(&mut |tag| {
                assert_eq!(tag.as_str(), "addon:units");
                Some(vec![energy.clone()])
            })
            .unwrap();
        assert_eq!(members.into_iter().collect::<Vec<_>>(), [energy]);
    }

    #[test]
    fn chemical_attributes_decode_mekanism_generated_json_and_validate() {
        // Fuel from chemical_attribute_fuel.json (ethene)
        let fuel: ChemicalFuel =
            serde_json::from_str(r#"{"energy": 8, "maxBurnPerTick": 10}"#).unwrap();
        assert_eq!(fuel.energy_density(), 8);
        assert_eq!(fuel.max_burn_per_tick(), 10);
        assert_eq!(fuel.max_energy_per_tick(), 80);
        assert_eq!(ChemicalFuel::from_tag(&fuel.to_tag()), Some(fuel));
        assert!(ChemicalFuel::new(0, 8).is_err());
        assert!(ChemicalFuel::new(10, 0).is_err());

        // Radioactivity from chemical_attribute_radioactivity.json (plutonium)
        let rad: ChemicalRadioactivity =
            serde_json::from_str(r#"{"radioactivity": 0.02}"#).unwrap();
        assert_eq!(rad.radioactivity(), 0.02);
        let rad_scalar: ChemicalRadioactivity = serde_json::from_str("0.05").unwrap();
        assert_eq!(rad_scalar.radioactivity(), 0.05);
        assert_eq!(
            ChemicalRadioactivity::from_tag(&rad.to_network_tag()),
            Some(rad)
        );
        assert!(ChemicalRadioactivity::new(BASELINE_RADIATION).is_err());

        // Cooled coolant from chemical_attribute_cooled_coolant.json (sodium)
        let cooled: CooledCoolant = serde_json::from_str(
            r#"{"hot_variant": "mekanism:superheated_sodium", "thermal_enthalpy": 5.0}"#,
        )
        .unwrap();
        assert_eq!(
            cooled.other_variant().as_str(),
            "mekanism:superheated_sodium"
        );
        assert_eq!(cooled.thermal_enthalpy(), 5.0);
        assert_eq!(cooled.conductivity(), 1.0);
        assert_eq!(CooledCoolant::from_tag(&cooled.to_tag()), Some(cooled));
        assert!(
            CooledCoolant::new(Identifier::parse("mekanism:empty").unwrap(), 5.0, 1.0).is_err()
        );

        // Heated coolant from chemical_attribute_heated_coolant.json (superheated_sodium)
        let heated: HeatedCoolant =
            serde_json::from_str(r#"{"cool_variant": "mekanism:sodium", "thermal_enthalpy": 5.0}"#)
                .unwrap();
        assert_eq!(heated.other_variant().as_str(), "mekanism:sodium");
        assert_eq!(
            heated.conductivity(),
            HeatedCoolant::BASE_COOLING_EFFICIENCY
        );
        assert_eq!(heated.temperature(), HeatedCoolant::BASE_COOLANT_TEMP);
        assert_eq!(HeatedCoolant::from_tag(&heated.to_tag()), Some(heated));
        assert!(
            HeatedCoolant::new(
                Identifier::parse("mekanism:sodium").unwrap(),
                5.0,
                0.4,
                1_000_001.0
            )
            .is_err()
        );
    }

    #[test]
    fn attribute_registration_event_rejects_duplicates() {
        let mut event =
            ChemicalAttributeTypeRegistrationEvent::new(builtin_chemical_attribute_descriptors());
        assert_eq!(event.attribute_types().len(), 4);
        let dup = ChemicalAttributeDescriptor::new::<ChemicalFuel>(ChemicalFuel::ID, |_| None);
        assert!(event.register(dup).is_err());
    }
}
