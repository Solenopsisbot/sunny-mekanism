// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's ore types (`mekanism.common.resource.ore`).
//!
//! The vein geometry itself (per-chunk counts, vein sizes, height ranges) is Mekanism's config
//! default table, which the config crate already carries: [`mekanism_config::OreKind::base_configs`].
//! This module is the ore type on top of it: which resource an ore makes, the experience its
//! smelting gives, and the names its worldgen entries take (`ore_osmium_upper`,
//! `ore_osmium_upper_retrogen`), so Mekanism's data files keep their ids.

use crate::resource::{IResource, MiscResource, PrimaryResource};
use mekanism_config::{BaseOreConfig, OreKind, OreVeinType};
use mod_api::{JavaString, Tag};
use std::fmt;

/// The resource an ore makes (`OreType`'s `resource`): a primary metal or a miscellaneous
/// material.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OreResource {
    Primary(PrimaryResource),
    Misc(MiscResource),
}

impl OreResource {
    /// The resource's registry suffix (`IResource#getRegistrySuffix`).
    pub fn registry_suffix(self) -> &'static str {
        match self {
            Self::Primary(resource) => <PrimaryResource as IResource>::registry_suffix(&resource),
            Self::Misc(resource) => <MiscResource as IResource>::registry_suffix(&resource),
        }
    }
}

/// One of Mekanism's five ores (`mekanism.common.resource.ore.OreType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OreType {
    Tin,
    Osmium,
    Uranium,
    Fluorite,
    Lead,
}

impl OreType {
    /// All five ores in `OreType.VALUES` order.
    pub const ALL: [Self; 5] = [
        Self::Tin,
        Self::Osmium,
        Self::Uranium,
        Self::Fluorite,
        Self::Lead,
    ];

    /// The config table this ore's defaults live in.
    pub const fn kind(self) -> OreKind {
        match self {
            Self::Tin => OreKind::Tin,
            Self::Osmium => OreKind::Osmium,
            Self::Uranium => OreKind::Uranium,
            Self::Fluorite => OreKind::Fluorite,
            Self::Lead => OreKind::Lead,
        }
    }

    /// The ore for a config table entry.
    pub const fn from_kind(kind: OreKind) -> Self {
        match kind {
            OreKind::Tin => Self::Tin,
            OreKind::Osmium => Self::Osmium,
            OreKind::Uranium => Self::Uranium,
            OreKind::Fluorite => Self::Fluorite,
            OreKind::Lead => Self::Lead,
        }
    }

    /// The resource the ore makes (`OreType#getResource`).
    pub const fn resource(self) -> OreResource {
        match self {
            Self::Tin => OreResource::Primary(PrimaryResource::Tin),
            Self::Osmium => OreResource::Primary(PrimaryResource::Osmium),
            Self::Uranium => OreResource::Primary(PrimaryResource::Uranium),
            Self::Lead => OreResource::Primary(PrimaryResource::Lead),
            Self::Fluorite => OreResource::Misc(MiscResource::Fluorite),
        }
    }

    /// The ore's registry name and TOML section (`OreType#getSerializedName`).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Tin => "tin",
            Self::Osmium => "osmium",
            Self::Uranium => "uranium",
            Self::Fluorite => "fluorite",
            Self::Lead => "lead",
        }
    }

    /// The lowest mining experience the ore's item gives (`OreType#getMinExp`); only fluorite has
    /// one.
    pub const fn min_exp(self) -> i32 {
        match self {
            Self::Fluorite => 1,
            _ => 0,
        }
    }

    /// The highest mining experience the ore's item gives (`OreType#getMaxExp`).
    pub const fn max_exp(self) -> i32 {
        match self {
            Self::Fluorite => 4,
            _ => 0,
        }
    }

    /// The experience smelting the ore's item gives (`OreType#getSmeltingXp`).
    pub const fn smelting_xp(self) -> f32 {
        match self {
            Self::Tin | Self::Osmium | Self::Fluorite => 0.7,
            Self::Uranium => 1.25,
            Self::Lead => 1.0,
        }
    }

    /// Whether the ore is a metal (`OreType#isMetal`): everything but fluorite.
    pub const fn is_metal(self) -> bool {
        !matches!(self, Self::Fluorite)
    }

    /// The ore's default vein configurations (`OreType#getBaseConfigs`).
    pub const fn base_configs(self) -> &'static [BaseOreConfig] {
        self.kind().base_configs()
    }

    /// The ore a resource has, if any (`OreType#get`).
    pub fn for_resource(resource: OreResource) -> Option<Self> {
        Self::ALL.into_iter().find(|ore| ore.resource() == resource)
    }

    /// The ore's vein entries in the order used by its biome modifier.
    pub fn veins(self) -> impl Iterator<Item = OreVeinType> {
        (0..self.base_configs().len()).map(move |index| OreVeinType::new(self.kind(), index))
    }

    /// The vein entry at `index`, checked against the ore's vein count
    /// (`OreType.OreVeinType`'s constructor throws for an index out of range).
    pub fn vein(self, index: usize) -> Option<OreVeinType> {
        (index < self.base_configs().len()).then_some(OreVeinType::new(self.kind(), index))
    }
}

/// What reading an `ore_type` entry from a data file can go wrong
/// (`OreType.CODEC` and `OreVeinType.CODEC` failures).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OreCodecError {
    /// The `type` field named no ore: `{"type": "silver", "index": 0}`.
    UnknownOre(String),
    /// The entry carried no `type` field.
    MissingOre,
    /// The vein index is at or past the ore's vein count: `IndexOutOfBoundsException` in Mekanism.
    IndexOutOfRange { ore: OreType, index: i64 },
    /// The entry carried no `index` field.
    MissingIndex,
}

impl fmt::Display for OreCodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownOre(name) => write!(f, "unknown ore type {name:?}"),
            Self::MissingOre => f.write_str("missing ore type"),
            Self::IndexOutOfRange { ore, index } => write!(
                f,
                "vein index {index} out of range for {} ({} veins)",
                ore.serialized_name(),
                ore.base_configs().len()
            ),
            Self::MissingIndex => f.write_str("missing vein index"),
        }
    }
}

impl std::error::Error for OreCodecError {}

/// The ore a serialized name names (`OreType.CODEC`, `StringRepresentable.fromEnum`).
pub fn ore_by_name(name: &str) -> Option<OreType> {
    OreType::ALL
        .into_iter()
        .find(|ore| ore.serialized_name() == name)
}

/// Reads an `ore_type` object's fields, the shape both `ConfigurableConstantInt.CODEC` and
/// `ResizableOreFeature.CODEC` take: `{"type": "osmium", "index": 0}`.
pub fn vein_from_fields(
    type_name: Option<&str>,
    index: Option<i64>,
) -> Result<OreVeinType, OreCodecError> {
    let ore = type_name
        .ok_or(OreCodecError::MissingOre)
        .and_then(|name| {
            ore_by_name(name).ok_or_else(|| OreCodecError::UnknownOre(name.to_owned()))
        })?;
    let index = index.ok_or(OreCodecError::MissingIndex)?;
    let veins = ore.base_configs().len();
    if index < 0 || index as u128 >= veins as u128 {
        return Err(OreCodecError::IndexOutOfRange { ore, index });
    }
    Ok(OreVeinType::new(ore.kind(), index as usize))
}

/// Reads an `ore_type` object out of a configured feature's or a placement modifier's JSON
/// (`OreVeinType.CODEC`).
pub fn vein_from_json(value: &serde_json::Value) -> Result<OreVeinType, OreCodecError> {
    let object = value.as_object().ok_or(OreCodecError::MissingOre)?;
    let type_name = object.get("type").and_then(serde_json::Value::as_str);
    let index = object.get("index").and_then(serde_json::Value::as_i64);
    vein_from_fields(type_name, index)
}

/// Reads an `ore_type` compound out of an NBT-converted placement entry (`OreVeinType.CODEC`).
pub fn vein_from_tag(tag: &Tag) -> Result<OreVeinType, OreCodecError> {
    let type_name = match tag.get("type") {
        Some(Tag::String(name)) => Some(name.to_string_lossy()),
        _ => None,
    };
    // `Codec.INT.fieldOf("index")` (`OreType.java:103`) reads any NBT number: vanilla's
    // `NbtOps.createNumeric` stores a JSON integer in the smallest type that holds it, so an
    // engine-converted entry carries `index: 0` as a byte.
    let index = match tag.get("index") {
        Some(Tag::Byte(index)) => Some(i64::from(*index)),
        Some(Tag::Short(index)) => Some(i64::from(*index)),
        Some(Tag::Int(index)) => Some(i64::from(*index)),
        Some(Tag::Long(index)) => Some(*index),
        _ => None,
    };
    vein_from_fields(type_name.as_deref(), index)
}

/// An `ore_type` object as Mekanism's data files write it, for a vein's JSON in a test or a
/// generated entry.
pub fn vein_to_tag(vein: OreVeinType) -> Tag {
    let mut compound = mod_api::Compound::new();
    compound.insert(
        JavaString::from("type"),
        Tag::String(JavaString::from(
            OreType::from_kind(vein.ore).serialized_name(),
        )),
    );
    compound.insert(
        JavaString::from("index"),
        Tag::Int(vein.index.min(i32::MAX as usize) as i32),
    );
    Tag::Compound(compound)
}

/// What a vein is called in the worldgen registry (`OreVeinType#name`): `ore_osmium_upper`.
pub fn vein_name(vein: OreVeinType) -> String {
    format!(
        "ore_{}_{}",
        OreType::from_kind(vein.ore).serialized_name(),
        vein_base_config(vein).name
    )
}

/// The vein's retrogen placed feature id (`GenHandler.MekFeature.create`, `withSuffix("_retrogen")`):
/// `ore_osmium_upper_retrogen`.
pub fn retrogen_name(vein: OreVeinType) -> String {
    format!("{}_retrogen", vein_name(vein))
}

/// The vein's default configuration (`OreType#getBaseConfigs().get(index)`).
pub fn vein_base_config(vein: OreVeinType) -> BaseOreConfig {
    OreType::from_kind(vein.ore).base_configs()[vein.index]
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_config::HeightShape;

    /// The ore table from `OreType.java:22-45`, read one column at a time.
    #[test]
    fn ore_types_carry_mekanisms_resource_exp_and_metal_flag() {
        let expected: [(OreType, &str, OreResource, f32, i32, i32, bool); 5] = [
            (
                OreType::Tin,
                "tin",
                OreResource::Primary(PrimaryResource::Tin),
                0.7,
                0,
                0,
                true,
            ),
            (
                OreType::Osmium,
                "osmium",
                OreResource::Primary(PrimaryResource::Osmium),
                0.7,
                0,
                0,
                true,
            ),
            (
                OreType::Uranium,
                "uranium",
                OreResource::Primary(PrimaryResource::Uranium),
                1.25,
                0,
                0,
                true,
            ),
            (
                OreType::Fluorite,
                "fluorite",
                OreResource::Misc(MiscResource::Fluorite),
                0.7,
                1,
                4,
                false,
            ),
            (
                OreType::Lead,
                "lead",
                OreResource::Primary(PrimaryResource::Lead),
                1.0,
                0,
                0,
                true,
            ),
        ];
        for (ore, name, resource, xp, min, max, metal) in expected {
            assert_eq!(ore.serialized_name(), name);
            assert_eq!(ore.resource(), resource);
            assert_eq!(ore.smelting_xp(), xp, "{name}");
            assert_eq!(ore.min_exp(), min, "{name}");
            assert_eq!(ore.max_exp(), max, "{name}");
            assert_eq!(ore.is_metal(), metal, "{name}");
            assert_eq!(ore.resource().registry_suffix(), name);
        }
        assert_eq!(
            OreType::for_resource(OreResource::Misc(MiscResource::Fluorite)),
            Some(OreType::Fluorite)
        );
        assert_eq!(
            OreType::for_resource(OreResource::Primary(PrimaryResource::Copper)),
            None
        );
    }

    /// The vein counts and geometry come from the config table; the names come from `OreType.java`
    /// and the generated files under `data/mekanism/worldgen/`.
    #[test]
    fn veins_are_named_and_bounded_as_the_generated_files_are() {
        assert_eq!(
            OreType::ALL.map(|ore| ore.base_configs().len()),
            [2, 3, 2, 2, 1]
        );
        let upper = OreType::Osmium.vein(0).expect("osmium has an upper vein");
        assert_eq!(vein_name(upper), "ore_osmium_upper");
        assert_eq!(retrogen_name(upper), "ore_osmium_upper_retrogen");
        assert_eq!(vein_base_config(upper).name, "upper");
        assert_eq!(vein_base_config(upper).per_chunk, 65);
        assert_eq!(vein_base_config(upper).max_vein_size, 7);
        assert_eq!(vein_base_config(upper).plateau, 8);
        assert_eq!(vein_base_config(upper).shape, HeightShape::Trapezoid);

        let middle = OreType::Osmium.vein(1).expect("osmium has a middle vein");
        assert_eq!(vein_name(middle), "ore_osmium_middle");
        assert_eq!(vein_base_config(middle).per_chunk, 6);

        let small = OreType::Osmium.vein(2).expect("osmium has a small vein");
        assert_eq!(vein_name(small), "ore_osmium_small");
        assert_eq!(vein_base_config(small).shape, HeightShape::Uniform);

        let normal = OreType::Lead.vein(0).expect("lead has one vein");
        assert_eq!(vein_name(normal), "ore_lead_normal");
        assert_eq!(
            vein_base_config(normal).discard_chance_on_air_exposure,
            0.25
        );

        // A vein index out of range is refused, as Mekanism's constructor throws.
        assert_eq!(OreType::Lead.vein(1), None);
        assert_eq!(OreType::Lead.vein(usize::MAX), None);
    }

    /// MekanismDatapackRegistries.java:86–110 uses the same config entry for each pair.
    /// The names, attempts and sizes are from OreType.java:16–34.
    #[test]
    fn ore_pairs_share_their_live_vein_switches_and_defaults() {
        use crate::{ConfigurableConstantInt, DisableableFeaturePlacement};
        use mekanism_config::WorldConfig;

        let world = WorldConfig::new();
        for (kind, index, name, attempts, size) in [
            ("tin", 0, "ore_tin_small", 14, 4),
            ("tin", 1, "ore_tin_large", 12, 9),
            ("osmium", 0, "ore_osmium_upper", 65, 7),
            ("osmium", 1, "ore_osmium_middle", 6, 9),
            ("osmium", 2, "ore_osmium_small", 8, 4),
            ("uranium", 0, "ore_uranium_small", 4, 4),
            ("uranium", 1, "ore_uranium_buried", 7, 9),
            ("fluorite", 0, "ore_fluorite_normal", 5, 5),
            ("fluorite", 1, "ore_fluorite_buried", 3, 13),
            ("lead", 0, "ore_lead_normal", 8, 9),
        ] {
            let vein = vein_from_fields(Some(kind), Some(index)).unwrap();
            assert_eq!(vein_name(vein), name);
            assert_eq!(retrogen_name(vein), format!("{name}_retrogen"));
            let cfg = world.vein_config(vein).unwrap();
            assert_eq!(
                ConfigurableConstantInt::for_vein(vein, &world)
                    .unwrap()
                    .value(),
                attempts
            );
            assert_eq!(cfg.max_vein_size.get(), size);
            let base = DisableableFeaturePlacement::for_vein(vein, &world, false).unwrap();
            let twin = DisableableFeaturePlacement::for_vein(vein, &world, true).unwrap();
            world.enable_regeneration.set(false);
            assert!(base.should_place() && !twin.should_place());
            world.enable_regeneration.set(true);
            assert!(base.should_place() && twin.should_place());
            for switch in [
                &world.ore_config(vein.ore).should_generate,
                &cfg.vein_should_generate,
            ] {
                switch.set(false);
                assert!(!base.should_place() && !twin.should_place());
                switch.set(true);
            }
        }
    }

    /// The `ore_type` objects exactly as the shipped JSON writes them.
    /// A placement modifier's entry reaches the port as the engine's NBT form of its JSON
    /// (`sunrise_core::json_nbt::json_to_tag`, vanilla's `NbtOps`): every osmium vein index
    /// (`OreType.java:20-23`: 0, 1, 2) arrives as a byte, and must still name its vein.
    #[test]
    fn an_engine_converted_ore_type_keeps_its_vein_index() {
        for (index, name) in [
            (0, "ore_osmium_upper"),
            (1, "ore_osmium_middle"),
            (2, "ore_osmium_small"),
        ] {
            let mut ore_type = mod_api::Compound::new();
            ore_type.insert(
                mod_api::JavaString::from("type"),
                Tag::String("osmium".into()),
            );
            ore_type.insert(mod_api::JavaString::from("index"), Tag::Byte(index));
            let vein = vein_from_tag(&Tag::Compound(ore_type)).expect("the index is a number");
            assert_eq!(vein_name(vein), name);
        }
        let mut no_index = mod_api::Compound::new();
        no_index.insert(
            mod_api::JavaString::from("type"),
            Tag::String("osmium".into()),
        );
        assert!(matches!(
            vein_from_tag(&Tag::Compound(no_index)),
            Err(OreCodecError::MissingIndex)
        ));
    }

    #[test]
    fn ore_type_entries_decode_from_json_and_nbt() {
        let cases = [
            (
                r#"{"type": "osmium", "index": 0}"#,
                OreVeinType::new(OreKind::Osmium, 0),
            ),
            (
                r#"{"type": "osmium", "index": 2}"#,
                OreVeinType::new(OreKind::Osmium, 2),
            ),
            (
                r#"{"type": "fluorite", "index": 1}"#,
                OreVeinType::new(OreKind::Fluorite, 1),
            ),
        ];
        for (json, expected) in cases {
            let value: serde_json::Value = serde_json::from_str(json).unwrap();
            let vein = vein_from_json(&value).unwrap();
            assert_eq!(vein, expected);
            assert_eq!(vein_from_tag(&vein_to_tag(vein)).unwrap(), expected);
        }

        let missing_index: serde_json::Value =
            serde_json::from_str(r#"{"type": "osmium"}"#).unwrap();
        assert_eq!(
            vein_from_json(&missing_index),
            Err(OreCodecError::MissingIndex)
        );
        let unknown: serde_json::Value =
            serde_json::from_str(r#"{"type": "silver", "index": 0}"#).unwrap();
        assert_eq!(
            vein_from_json(&unknown),
            Err(OreCodecError::UnknownOre("silver".into()))
        );
        let past: serde_json::Value =
            serde_json::from_str(r#"{"type": "lead", "index": 1}"#).unwrap();
        assert_eq!(
            vein_from_json(&past),
            Err(OreCodecError::IndexOutOfRange {
                ore: OreType::Lead,
                index: 1
            })
        );
        let negative: serde_json::Value =
            serde_json::from_str(r#"{"type": "lead", "index": -1}"#).unwrap();
        assert_eq!(
            vein_from_json(&negative),
            Err(OreCodecError::IndexOutOfRange {
                ore: OreType::Lead,
                index: -1
            })
        );
        assert_eq!(
            vein_from_json(&serde_json::json!("osmium")),
            Err(OreCodecError::MissingOre)
        );
    }
}
