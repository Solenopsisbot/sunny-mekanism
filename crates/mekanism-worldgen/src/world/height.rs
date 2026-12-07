// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's config-driven height provider (`mekanism.common.world.height.ConfigurableHeightProvider`),
//! the `height_range` provider its ore placed features use.
//!

use crate::resource::ore::{OreCodecError, vein_from_json};
use mekanism_config::{ConfigurableHeightRange, HeightShape, OreVeinType, WorldConfig};
use mod_api::RandomSource;
use std::collections::HashSet;
use std::fmt;
use std::sync::Mutex;

/// Why reading a `mekanism:configurable` height provider failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeightProviderError {
    /// The entry's `type` is not `mekanism:configurable` (`ConfigurableHeightProvider.CODEC`'s
    /// dispatch).
    WrongType,
    /// The entry's `ore_type` field is wrong (`OreVeinType.CODEC` failure).
    Ore(OreCodecError),
    /// The ore vein has no configured height range (`WorldConfig#getVeinConfig` returning null).
    UnknownVein,
}

impl fmt::Display for HeightProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongType => f.write_str("not a mekanism:configurable height provider"),
            Self::Ore(error) => fmt::Display::fmt(error, f),
            Self::UnknownVein => f.write_str("no configured vein"),
        }
    }
}

impl std::error::Error for HeightProviderError {}

/// A vein's configured height range as vanilla's `HeightProvider`
/// (`mekanism.common.world.height.ConfigurableHeightProvider`).
#[derive(Debug)]
pub struct ConfigurableHeightProvider {
    ore_vein: OreVeinType,
    range: ConfigurableHeightRange,
    /// The ranges already reported empty, so a broken config logs once per range as Mekanism's
    /// `LongOpenHashSet` does (`ConfigurableHeightProvider#warnedFor`).
    warned: Mutex<HashSet<(i32, i32)>>,
}

impl ConfigurableHeightProvider {
    /// The provider for `vein`, reading its configured range (`MekanismConfig.world.getVeinConfig`).
    pub fn for_vein(vein: OreVeinType, world: &WorldConfig) -> Result<Self, HeightProviderError> {
        let config = world
            .vein_config(vein)
            .ok_or(HeightProviderError::UnknownVein)?;
        Ok(Self {
            ore_vein: vein,
            range: config.range.clone(),
            warned: Mutex::new(HashSet::new()),
        })
    }

    /// The provider over an explicit range, as `ConfigurableHeightProvider.of` takes one.
    pub fn with_range(vein: OreVeinType, range: ConfigurableHeightRange) -> Self {
        Self {
            ore_vein: vein,
            range,
            warned: Mutex::new(HashSet::new()),
        }
    }

    /// The vein this provider belongs to (`ConfigurableHeightProvider`'s `oreVeinType`).
    pub fn ore_vein(&self) -> OreVeinType {
        self.ore_vein
    }

    /// The lowest Y of the range (`ConfigurableHeightRange#minInclusive().resolveY`).
    pub fn min_inclusive(&self, min_gen_y: i32, gen_depth: i32) -> i32 {
        self.range.min_inclusive.resolve_y(min_gen_y, gen_depth)
    }

    /// The highest Y of the range (`ConfigurableHeightRange#maxInclusive().resolveY`).
    pub fn max_inclusive(&self, min_gen_y: i32, gen_depth: i32) -> i32 {
        self.range.max_inclusive.resolve_y(min_gen_y, gen_depth)
    }

    /// The range's shape (`ConfigurableHeightRange#shape`).
    pub fn shape(&self) -> HeightShape {
        self.range.shape.get_or_default()
    }

    /// `HeightProvider#sample`: the vein's Y in the given generation context, in Mekanism's draw
    /// order. An empty (inverted) range logs once and answers its minimum, drawing nothing.
    pub fn sample(&self, random: &mut dyn RandomSource, min_gen_y: i32, gen_depth: i32) -> i32 {
        let min = self.min_inclusive(min_gen_y, gen_depth);
        let max = self.max_inclusive(min_gen_y, gen_depth);
        if min > max {
            let mut warned = self
                .warned
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if warned.insert((min, max)) {
                log::warn!("Empty height range: {self}");
            }
            return min;
        }
        match self.shape() {
            HeightShape::Trapezoid => self.sample_trapezoid(random, min, max),
            HeightShape::Uniform => random.next_int_between_inclusive(min, max),
        }
    }

    /// A draw biased towards both ends of the range, with `plateau` blocks of even chance in the
    /// middle (`ConfigurableHeightProvider#sampleTrapezoid`).
    fn sample_trapezoid(&self, random: &mut dyn RandomSource, min: i32, max: i32) -> i32 {
        let plateau = self.range.plateau.get_or_default();
        let span = max - min;
        if plateau >= span {
            return random.next_int_between_inclusive(min, max);
        }
        let middle = (span - plateau) / 2;
        min + random.next_int_between_inclusive(0, span - middle)
            + random.next_int_between_inclusive(0, middle)
    }

    /// Reads `{"type": "mekanism:configurable", "ore_type": {...}}` from a placed feature's
    /// `height_range` (`ConfigurableHeightProvider.CODEC`).
    pub fn from_json(
        value: &serde_json::Value,
        world: &WorldConfig,
    ) -> Result<Self, HeightProviderError> {
        let ty = value
            .get("type")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        if ty != "mekanism:configurable" {
            return Err(HeightProviderError::WrongType);
        }
        let ore_type = value
            .get("ore_type")
            .ok_or(HeightProviderError::Ore(OreCodecError::MissingOre))?;
        let vein = vein_from_json(ore_type).map_err(HeightProviderError::Ore)?;
        Self::for_vein(vein, world)
    }
}

impl fmt::Display for ConfigurableHeightProvider {
    /// `ConfigurableHeightProvider#toString`: the vein's name, shape and range, as the empty-range
    /// warning prints it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = crate::resource::ore::vein_name(self.ore_vein);
        match self.shape() {
            HeightShape::Trapezoid => {
                let plateau = self.range.plateau.get_or_default();
                if plateau == 0 {
                    write!(
                        f,
                        "{name} triangle [{}-{}]",
                        self.range.min_inclusive, self.range.max_inclusive
                    )
                } else {
                    write!(
                        f,
                        "{name} trapezoid({plateau}) in [{}-{}]",
                        self.range.min_inclusive, self.range.max_inclusive
                    )
                }
            }
            HeightShape::Uniform => write!(
                f,
                "{name} uniform [{}-{}]",
                self.range.min_inclusive, self.range.max_inclusive
            ),
        }
    }
}

pub(crate) struct HeightType(pub std::sync::Arc<WorldConfig>);

impl mod_api::HeightProviderType for HeightType {
    fn decode(
        &self,
        _: &dyn mod_api::HeightProviderDecodeContext,
        config: &mod_api::Tag,
    ) -> Result<std::sync::Arc<dyn mod_api::HeightProvider>, mod_api::FeatureError> {
        let tag = config
            .get("ore_type")
            .ok_or_else(|| mod_api::FeatureError::new(OreCodecError::MissingOre))?;
        let vein = crate::resource::ore::vein_from_tag(tag).map_err(mod_api::FeatureError::new)?;
        let provider = ConfigurableHeightProvider::for_vein(vein, &self.0)
            .map_err(mod_api::FeatureError::new)?;
        Ok(std::sync::Arc::new(provider))
    }
}
impl mod_api::HeightProvider for ConfigurableHeightProvider {
    fn sample(
        &self,
        random: &mut dyn RandomSource,
        context: mod_api::WorldGenerationContext,
    ) -> i32 {
        self.sample(random, context.min_y, context.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource::ore::OreType;
    use mekanism_config::OreKind;
    use mod_api::LegacyRandomSource;

    /// The generation context of the overworld the shipped data is generated for:
    /// `minGenY` -64, `genDepth` 384, so the top of the world is Y 319.
    const MIN_Y: i32 = -64;
    const DEPTH: i32 = 384;

    fn provider(ore: OreType, index: usize, world: &WorldConfig) -> ConfigurableHeightProvider {
        ConfigurableHeightProvider::for_vein(ore.vein(index).unwrap(), world).unwrap()
    }

    /// 20 draws of `ore_osmium_upper` from `java.util.Random(12345)`, computed by an independent
    /// implementation of Java's `Random.nextInt` and Mekanism's `sampleTrapezoid` (min 72, max
    /// `depth - 1 + minY - value` = 343, plateau 8, so 131 wide on one side and 140 on the other).
    #[test]
    fn a_trapezoid_vein_draws_mekanisms_two_wide_then_narrow_steps() {
        let world = WorldConfig::new();
        let provider = provider(OreType::Osmium, 0, &world);
        assert_eq!(provider.min_inclusive(MIN_Y, DEPTH), 72);
        assert_eq!(provider.max_inclusive(MIN_Y, DEPTH), 343);
        assert_eq!(provider.shape(), HeightShape::Trapezoid);

        let mut random = LegacyRandomSource::new(12345);
        let expected = [233, 288, 185, 103, 97, 200, 200, 120, 171, 266];
        let actual: Vec<i32> = (0..expected.len())
            .map(|_| provider.sample(&mut random, MIN_Y, DEPTH))
            .collect();
        assert_eq!(actual, expected);
    }

    /// 10 draws of the uniform `ore_osmium_small` (above bottom 0 to absolute 64) from
    /// `java.util.Random(12345)`.
    #[test]
    fn a_uniform_vein_draws_once_per_sample() {
        let world = WorldConfig::new();
        let provider = provider(OreType::Osmium, 2, &world);
        assert_eq!(provider.shape(), HeightShape::Uniform);
        assert_eq!(provider.min_inclusive(MIN_Y, DEPTH), -64);
        assert_eq!(provider.max_inclusive(MIN_Y, DEPTH), 64);

        let mut random = LegacyRandomSource::new(12345);
        let expected = [-39, -33, 38, -31, -54, 57, -15, 8, -21, -22];
        let actual: Vec<i32> = (0..expected.len())
            .map(|_| provider.sample(&mut random, MIN_Y, DEPTH))
            .collect();
        assert_eq!(actual, expected);
    }

    /// `ore_uranium_buried`: above bottom -24 to above bottom 56, plateau 16,
    /// from `java.util.Random(999)`.
    #[test]
    fn a_plateau_vein_is_level_in_the_middle() {
        let world = WorldConfig::new();
        let provider = provider(OreType::Uranium, 1, &world);
        assert_eq!(provider.min_inclusive(MIN_Y, DEPTH), -88);
        assert_eq!(provider.max_inclusive(MIN_Y, DEPTH), -8);
        let mut random = LegacyRandomSource::new(999);
        let expected = [-21, -31, -51, -31, -30, -42, -45, -67, -34, -73];
        let actual: Vec<i32> = (0..expected.len())
            .map(|_| provider.sample(&mut random, MIN_Y, DEPTH))
            .collect();
        assert_eq!(actual, expected);
    }

    /// A plateau at least as wide as the range is a uniform draw (`sampleTrapezoid`'s first branch),
    /// from `java.util.Random(424242)` over 0..=20.
    #[test]
    fn a_plateau_wider_than_the_range_draws_uniformly() {
        let world = WorldConfig::new();
        let provider = provider(OreType::Lead, 0, &world);
        // Push the range tight and the plateau past it through the config, as a pack could.
        let range = &world
            .vein_config(OreType::Lead.vein(0).unwrap())
            .unwrap()
            .range;
        range
            .min_inclusive
            .anchor_type
            .set(mekanism_config::AnchorType::Absolute);
        range.min_inclusive.value.set(0);
        range
            .max_inclusive
            .anchor_type
            .set(mekanism_config::AnchorType::Absolute);
        range.max_inclusive.value.set(20);
        range.plateau.set(40);
        let mut random = LegacyRandomSource::new(424242);
        let expected = [20, 13, 19, 9, 10, 3, 7, 16, 13, 17];
        let actual: Vec<i32> = (0..expected.len())
            .map(|_| provider.sample(&mut random, MIN_Y, DEPTH))
            .collect();
        assert_eq!(actual, expected);
    }

    /// An inverted range answers its minimum without drawing, as Mekanism's does.
    #[test]
    fn an_empty_range_answers_its_minimum_and_draws_nothing() {
        let world = WorldConfig::new();
        let provider = provider(OreType::Lead, 0, &world);
        let range = &world
            .vein_config(OreType::Lead.vein(0).unwrap())
            .unwrap()
            .range;
        range.min_inclusive.value.set(40);
        range
            .min_inclusive
            .anchor_type
            .set(mekanism_config::AnchorType::Absolute);
        range
            .max_inclusive
            .anchor_type
            .set(mekanism_config::AnchorType::Absolute);
        range.max_inclusive.value.set(30);
        assert_eq!(provider.min_inclusive(MIN_Y, DEPTH), 40);
        assert_eq!(provider.max_inclusive(MIN_Y, DEPTH), 30);

        let mut random = LegacyRandomSource::new(5);
        assert_eq!(provider.sample(&mut random, MIN_Y, DEPTH), 40);
        assert_eq!(provider.sample(&mut random, MIN_Y, DEPTH), 40);
        let mut virgin = LegacyRandomSource::new(5);
        assert_eq!(random.next_long(), virgin.next_long());
        // `ConfigurableHeightProvider#toString` prints a zero plateau as `triangle [min-max]`.
        assert_eq!(
            format!("{provider}"),
            "ore_lead_normal triangle [40 absolute-30 absolute]"
        );
    }

    #[test]
    fn the_provider_decodes_the_placed_features_json() {
        let world = WorldConfig::new();
        // data/mekanism/worldgen/placed_feature/ore_osmium_middle.json:21
        let json: serde_json::Value = serde_json::from_str(
            r#"{"type": "mekanism:configurable", "ore_type": {"type": "osmium", "index": 1}}"#,
        )
        .unwrap();
        let provider = ConfigurableHeightProvider::from_json(&json, &world).unwrap();
        assert_eq!(provider.ore_vein(), OreVeinType::new(OreKind::Osmium, 1));
        assert_eq!(
            format!("{provider}"),
            "ore_osmium_middle triangle [-32 absolute-56 absolute]"
        );

        assert_eq!(
            ConfigurableHeightProvider::from_json(
                &serde_json::json!({"type": "minecraft:uniform"}),
                &world
            )
            .map(|_| ()),
            Err(HeightProviderError::WrongType)
        );
        assert_eq!(
            ConfigurableHeightProvider::from_json(
                &serde_json::json!({"type": "mekanism:configurable"}),
                &world
            )
            .map(|_| ()),
            Err(HeightProviderError::Ore(OreCodecError::MissingOre))
        );
    }
}
