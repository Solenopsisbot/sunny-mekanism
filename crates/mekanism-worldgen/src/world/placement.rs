// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism:disableable` (`mekanism.common.world.DisableableFeaturePlacement`): Mekanism's
//! placement filter that drops a placed feature when its config switch is off.
//!
//! Every one of Mekanism's 22 placed features starts with this modifier, with `retro_gen` false for
//! the one the biomes get and true for its `_retrogen` twin:
//!
//! ```json
//! { "type": "mekanism:disableable", "ore_type": { "type": "osmium", "index": 0 }, "retro_gen": false }
//! ```
//!
//! This is vanilla's `PlacementFilter`: it passes the origin on, or nothing, and draws no random. The
//! config it reads is live, as Mekanism's `BooleanSupplier` is: a `/reload` or a config edit changes
//! the next placement.

use crate::resource::ore::{OreCodecError, vein_from_tag};
use mekanism_config::value::CachedBooleanValue;
use mekanism_config::{OreVeinConfig, OreVeinType, WorldConfig};
use mod_api::{
    FeatureError, PlacementModifier, PlacementModifierContext, PlacementModifierDecodeContext,
    PlacementModifierType, RandomSource, Tag,
};
use std::fmt;
use std::sync::Arc;

/// Why a `mekanism:disableable` entry did not decode (`DisableableFeaturePlacement.CODEC`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlacementError {
    /// The entry's `ore_type` field is wrong (`OreVeinType.CODEC` failure).
    Ore(OreCodecError),
    /// The entry has no `retro_gen` boolean (`Codec.BOOL.fieldOf(RETRO_GEN)`, a required field).
    MissingRetroGen,
    /// The vein has no configured entry (`WorldConfig#getVeinConfig` returning null).
    UnknownVein,
}

impl fmt::Display for PlacementError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ore(error) => fmt::Display::fmt(error, f),
            Self::MissingRetroGen => f.write_str("missing retro_gen"),
            Self::UnknownVein => f.write_str("no configured vein"),
        }
    }
}

impl std::error::Error for PlacementError {}

/// Which config switch a `mekanism:disableable` reads (`DisableableFeaturePlacement`'s
/// `enabledSupplier`): an ore vein's, or the salt's.
#[derive(Clone, Debug)]
enum EnabledConfig {
    Vein(Box<OreVeinConfig>),
    Salt(CachedBooleanValue),
}

impl EnabledConfig {
    fn get(&self) -> bool {
        match self {
            Self::Vein(config) => config.should_generate(),
            Self::Salt(value) => value.get(),
        }
    }
}

/// `mekanism:disableable`: place only while the feature's config switch is on, and a retrogen copy
/// only while retrogen is on (`mekanism.common.world.DisableableFeaturePlacement`).
#[derive(Clone, Debug)]
pub struct DisableableFeaturePlacement {
    ore_vein: Option<OreVeinType>,
    enabled: EnabledConfig,
    retrogen: bool,
    enable_regeneration: CachedBooleanValue,
}

impl DisableableFeaturePlacement {
    /// The filter for an ore vein's placed feature (`new DisableableFeaturePlacement(type, ...)`).
    pub fn for_vein(
        vein: OreVeinType,
        world: &WorldConfig,
        retrogen: bool,
    ) -> Result<Self, PlacementError> {
        let config = world.vein_config(vein).ok_or(PlacementError::UnknownVein)?;
        Ok(Self {
            ore_vein: Some(vein),
            enabled: EnabledConfig::Vein(Box::new(config.clone())),
            retrogen,
            enable_regeneration: world.enable_regeneration.clone(),
        })
    }

    /// The filter for the salt feature (`new DisableableFeaturePlacement(null, salt.shouldGenerate, ...)`).
    pub fn for_salt(world: &WorldConfig, retrogen: bool) -> Self {
        Self {
            ore_vein: None,
            enabled: EnabledConfig::Salt(world.salt.should_generate.clone()),
            retrogen,
            enable_regeneration: world.enable_regeneration.clone(),
        }
    }

    /// The vein this filter belongs to; `None` for the salt.
    pub fn ore_vein(&self) -> Option<OreVeinType> {
        self.ore_vein
    }

    /// Whether the placed feature is retrogen-only (`retro_gen`).
    pub fn retrogen(&self) -> bool {
        self.retrogen
    }

    /// `PlacementFilter#shouldPlace`: the vein's switch is on and, for a retrogen copy, retrogen is
    /// enabled too.
    pub fn should_place(&self) -> bool {
        self.enabled.get() && (!self.retrogen || self.enable_regeneration.get())
    }

    /// Decodes a placement entry (`DisableableFeaturePlacement.CODEC`): the optional `ore_type` (the
    /// salt's when absent) and the required `retro_gen`.
    pub fn from_tag(tag: &Tag, world: &WorldConfig) -> Result<Self, PlacementError> {
        let retrogen = match tag.get("retro_gen") {
            Some(Tag::Byte(flag)) => *flag != 0,
            _ => return Err(PlacementError::MissingRetroGen),
        };
        match tag.get("ore_type") {
            Some(ore_type) => {
                let vein = vein_from_tag(ore_type).map_err(PlacementError::Ore)?;
                Self::for_vein(vein, world, retrogen)
            }
            None => Ok(Self::for_salt(world, retrogen)),
        }
    }
}

impl PlacementModifier for DisableableFeaturePlacement {
    /// `PlacementFilter#modify`: pass the origin on when [`should_place`](Self::should_place), and
    /// nothing at all otherwise.
    fn modify(
        &self,
        _context: &mut dyn PlacementModifierContext,
        _random: &mut dyn RandomSource,
        origin: [i32; 3],
        output: &mut dyn FnMut([i32; 3]) -> Result<(), FeatureError>,
    ) -> Result<(), FeatureError> {
        if self.should_place() {
            output(origin)?;
        }
        Ok(())
    }
}

/// The codec of `mekanism:disableable` (`MekanismPlacementModifiers.DISABLEABLE`).
pub struct DisableableFeaturePlacementType {
    world: Arc<WorldConfig>,
}

impl DisableableFeaturePlacementType {
    /// The codec reading `world`'s switches.
    pub fn new(world: Arc<WorldConfig>) -> Self {
        Self { world }
    }
}

impl std::fmt::Debug for DisableableFeaturePlacementType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DisableableFeaturePlacementType")
            .finish_non_exhaustive()
    }
}

impl PlacementModifierType for DisableableFeaturePlacementType {
    fn decode(
        &self,
        _context: &dyn PlacementModifierDecodeContext,
        config: &Tag,
    ) -> Result<Arc<dyn PlacementModifier>, FeatureError> {
        let placement = DisableableFeaturePlacement::from_tag(config, &self.world)
            .map_err(|error| FeatureError::new(std::io::Error::other(error.to_string())))?;
        Ok(Arc::new(placement))
    }
}

/// Registers Mekanism's placement modifier types: `mekanism:disableable`
/// (`MekanismPlacementModifiers.PLACEMENT_MODIFIERS`). A mod registers this from
/// [`Hooks::register`](mod_api::Hooks::register).
pub fn register_placement_modifiers(
    registrar: &mut dyn mod_api::Registrar,
    world: Arc<WorldConfig>,
) {
    registrar.register_placement_modifier_type(
        "disableable",
        DisableableFeaturePlacementType::new(world),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_config::OreKind;
    use mod_api::testing::with_mods;
    use mod_api::{
        BiomeKey, BlockKey, BlockMetadata, BlockState, HeightmapType, Hooks, ModEntry,
        PlacementModifierRef, Registrar, RegistrationContext,
    };

    /// A placement context that answers nothing: `disableable` only asks the config.
    #[derive(Default)]
    struct QuietContext;

    impl PlacementModifierContext for QuietContext {
        fn metadata(&self) -> &dyn BlockMetadata {
            unimplemented!("disableable reads no block metadata")
        }
        fn state(&self, _block: BlockKey) -> BlockState {
            unimplemented!("disableable resolves no states")
        }
        fn state_with(&self, _block: BlockKey, _properties: &[(&str, &str)]) -> BlockState {
            unimplemented!("disableable resolves no states")
        }
        fn is_air(&self, _state: BlockState) -> bool {
            unimplemented!("disableable reads no blocks")
        }
        fn world_seed(&mut self) -> Option<i64> {
            None
        }
        fn min_y(&mut self) -> Option<i32> {
            None
        }
        fn max_y(&mut self) -> Option<i32> {
            None
        }
        fn sea_level(&mut self) -> Option<i32> {
            None
        }
        fn block(&mut self, _pos: [i32; 3]) -> Option<BlockState> {
            None
        }
        fn block_in_tag(&mut self, _pos: [i32; 3], _tag: &str) -> Option<bool> {
            None
        }
        fn height(&mut self, _kind: HeightmapType, _x: i32, _z: i32) -> Option<i32> {
            None
        }
        fn biome(&mut self, _pos: [i32; 3]) -> Option<BiomeKey> {
            None
        }
        fn apply_modifier(
            &mut self,
            _modifier: &PlacementModifierRef,
            _random: &mut dyn RandomSource,
            _origin: [i32; 3],
            _output: &mut dyn FnMut([i32; 3]) -> Result<(), FeatureError>,
        ) -> Result<(), FeatureError> {
            unimplemented!("disableable applies no nested modifier")
        }
    }

    fn osmium_upper() -> OreVeinType {
        crate::resource::ore::OreType::Osmium.vein(0).unwrap()
    }

    /// The placement entry of `placed_feature/ore_osmium_upper.json`, as the game hands it to a
    /// codec: the JSON converted to NBT, where a boolean is a byte.
    fn osmium_upper_entry(retrogen: bool) -> Tag {
        let mut entry = mod_api::Compound::new();
        entry.insert(
            mod_api::JavaString::from("type"),
            Tag::String(mod_api::JavaString::from("mekanism:disableable")),
        );
        entry.insert(
            mod_api::JavaString::from("ore_type"),
            crate::resource::ore::vein_to_tag(osmium_upper()),
        );
        entry.insert(
            mod_api::JavaString::from("retro_gen"),
            Tag::Byte(if retrogen { 1 } else { 0 }),
        );
        Tag::Compound(entry)
    }

    /// `placed_feature/salt.json`: no `ore_type`, so the salt's switch.
    fn salt_entry(retrogen: bool) -> Tag {
        let mut entry = mod_api::Compound::new();
        entry.insert(
            mod_api::JavaString::from("type"),
            Tag::String(mod_api::JavaString::from("mekanism:disableable")),
        );
        entry.insert(
            mod_api::JavaString::from("retro_gen"),
            Tag::Byte(if retrogen { 1 } else { 0 }),
        );
        Tag::Compound(entry)
    }

    #[test]
    fn an_enabled_vein_passes_the_origin_on() {
        let world = WorldConfig::new();
        let placement = DisableableFeaturePlacement::from_tag(&osmium_upper_entry(false), &world)
            .expect("the shipped osmium entry decodes");
        assert_eq!(placement.ore_vein(), Some(osmium_upper()));
        assert!(!placement.retrogen());
        assert!(placement.should_place());

        let mut context = QuietContext;
        let mut random = mod_api::LegacyRandomSource::new(1);
        let mut positions = Vec::new();
        placement
            .modify(&mut context, &mut random, [16, 96, -32], &mut |pos| {
                positions.push(pos);
                Ok(())
            })
            .unwrap();
        assert_eq!(positions, [[16, 96, -32]]);
        // A placement filter draws nothing: the stream is where it was.
        let mut virgin = mod_api::LegacyRandomSource::new(1);
        assert_eq!(random.next_long(), virgin.next_long());
    }

    #[test]
    fn the_ore_and_vein_switches_both_have_to_be_on() {
        let world = WorldConfig::new();
        let placement =
            DisableableFeaturePlacement::for_vein(osmium_upper(), &world, false).unwrap();
        assert!(placement.should_place());

        // The ore's own switch, then the vein's.
        world.ore_config(OreKind::Osmium).should_generate.set(false);
        assert!(!placement.should_place());
        world.ore_config(OreKind::Osmium).should_generate.set(true);
        world
            .vein_config(osmium_upper())
            .unwrap()
            .vein_should_generate
            .set(false);
        assert!(!placement.should_place());
    }

    #[test]
    fn a_retrogen_copy_needs_regeneration_enabled() {
        let world = WorldConfig::new();
        let placement = DisableableFeaturePlacement::from_tag(&osmium_upper_entry(true), &world)
            .expect("the shipped retrogen entry decodes");
        assert!(placement.retrogen());
        assert!(!placement.should_place());

        let mut context = QuietContext;
        let mut random = mod_api::LegacyRandomSource::new(1);
        let mut positions = Vec::new();
        placement
            .modify(&mut context, &mut random, [0, 0, 0], &mut |pos| {
                positions.push(pos);
                Ok(())
            })
            .unwrap();
        assert!(positions.is_empty());

        world.enable_regeneration.set(true);
        assert!(placement.should_place());
    }

    #[test]
    fn the_salt_reads_the_salt_switch() {
        let world = WorldConfig::new();
        let placement = DisableableFeaturePlacement::from_tag(&salt_entry(false), &world).unwrap();
        assert_eq!(placement.ore_vein(), None);
        assert!(placement.should_place());
        world.salt.should_generate.set(false);
        assert!(!placement.should_place());

        // The salt's retrogen twin is in the same file group.
        let retrogen = DisableableFeaturePlacement::from_tag(&salt_entry(true), &world).unwrap();
        assert!(retrogen.retrogen());
        assert!(!retrogen.should_place(), "regeneration is off by default");
    }

    #[test]
    fn a_bad_entry_is_refused() {
        let world = WorldConfig::new();
        let mut missing = mod_api::Compound::new();
        missing.insert(
            mod_api::JavaString::from("type"),
            Tag::String(mod_api::JavaString::from("mekanism:disableable")),
        );
        assert_eq!(
            DisableableFeaturePlacement::from_tag(&Tag::Compound(missing), &world).map(|_| ()),
            Err(PlacementError::MissingRetroGen)
        );

        let mut unknown = mod_api::Compound::new();
        unknown.insert(mod_api::JavaString::from("retro_gen"), Tag::Byte(0));
        let mut ore_type = mod_api::Compound::new();
        ore_type.insert(
            mod_api::JavaString::from("type"),
            Tag::String(mod_api::JavaString::from("silver")),
        );
        ore_type.insert(mod_api::JavaString::from("index"), Tag::Int(0));
        unknown.insert(
            mod_api::JavaString::from("ore_type"),
            Tag::Compound(ore_type),
        );
        assert_eq!(
            DisableableFeaturePlacement::from_tag(&Tag::Compound(unknown), &world).map(|_| ()),
            Err(PlacementError::Ore(OreCodecError::UnknownOre(
                "silver".into()
            )))
        );
    }

    /// `MekanismPlacementModifiers.PLACEMENT_MODIFIERS`: `mekanism:disableable`, registered by the
    /// mod's `register` and installed by the game's parts installation.
    #[test]
    fn registration_adds_the_disableable_type() {
        struct PlacementMod;
        #[mod_api::__subscriptions]
        impl Hooks for PlacementMod {
            fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
                register_placement_modifiers(r, Arc::new(WorldConfig::new()));
            }
        }
        let mods: mod_api::Mods = vec![ModEntry::new("mekanism", Box::new(PlacementMod))].into();
        mod_api::__private::with_test_package_inventory(
            vec![mod_api::PackageInfo::new(
                "mekanism".into(),
                "10.8.0".into(),
                mod_api::PackageKind::Code,
                mod_api::Side::Both,
                vec!["mekanism".into()],
                vec![],
            )],
            || {
                with_mods(mods.clone(), || {
                    mod_api::__private::part_tests::install_parts_fixture(&mods)
                        .expect("mekanism:disableable registers without refusal");
                    let types = mod_api::__private::placement_modifier_type_declarations();
                    assert_eq!(
                        types.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(),
                        ["mekanism:disableable"]
                    );
                });
            },
        );
    }
}
