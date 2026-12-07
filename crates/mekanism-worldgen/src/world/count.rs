// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's config-driven int providers (`mekanism.common.world.ConfigurableConstantInt` and
//! `ConfigurableUniformInt`), which its placed features use for `count` and for the salt's radius.
//!

use crate::resource::ore::{OreCodecError, vein_from_json};
use mekanism_config::value::CachedIntValue;
use mekanism_config::{OreVeinType, WorldConfig};
use mod_api::RandomSource;

/// Why decoding a `mekanism:configurable_constant` or `mekanism:configurable_uniform` entry failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderError {
    /// The entry's `type` is not this provider's (`ConfigurableConstantInt.CODEC`'s dispatch).
    WrongType(String),
    /// The entry's `ore_type` field is wrong (`OreVeinType.CODEC` failure).
    Ore(OreCodecError),
    /// A configured value has no entry: the ore vein index is past the ore's count
    /// (`WorldConfig#getVeinConfig` returning null in Mekanism would throw here).
    UnknownVein,
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongType(name) => write!(f, "not a {name} provider"),
            Self::Ore(error) => std::fmt::Display::fmt(error, f),
            Self::UnknownVein => f.write_str("no configured vein"),
        }
    }
}

impl std::error::Error for ProviderError {}

/// `mekanism:configurable_constant`: the ore vein's configured `perChunk`, or the salt's, as a
/// constant (`mekanism.common.world.ConfigurableConstantInt`).
///
/// Like vanilla's `ConstantInt`, sampling draws nothing: it answers the configured value.
#[derive(Clone, Debug)]
pub struct ConfigurableConstantInt {
    ore_vein: Option<OreVeinType>,
    value: CachedIntValue,
}

impl ConfigurableConstantInt {
    /// A constant over `value` for `ore_vein`, or for the salt when `ore_vein` is `None`
    /// (`ConfigurableConstantInt.OreVeinType`, `Optional` in the codec).
    pub fn new(ore_vein: Option<OreVeinType>, value: CachedIntValue) -> Self {
        Self { ore_vein, value }
    }

    /// The constant for `vein`, reading the vein's `perChunk` (`MekanismConfig.world.getVeinConfig`).
    pub fn for_vein(vein: OreVeinType, world: &WorldConfig) -> Result<Self, ProviderError> {
        let config = world.vein_config(vein).ok_or(ProviderError::UnknownVein)?;
        Ok(Self::new(Some(vein), config.per_chunk.clone()))
    }

    /// The constant for the salt feature (`MekanismConfig.world.salt.perChunk`).
    pub fn for_salt(world: &WorldConfig) -> Self {
        Self::new(None, world.salt.per_chunk.clone())
    }

    /// The vein this constant belongs to; `None` for the salt (`ConfigurableConstantInt`'s
    /// `oreVeinType`).
    pub fn ore_vein(&self) -> Option<OreVeinType> {
        self.ore_vein
    }

    /// The configured value, defaulted before the config loads, as Mekanism's `getOrDefault` is
    /// (`IntProvider` range validation reads it too, which is why it is not the loaded value).
    pub fn value(&self) -> i32 {
        self.value.get_or_default()
    }

    /// `IntProvider#sample`: the configured value, with no draw.
    pub fn sample(&self, _random: &mut dyn RandomSource) -> i32 {
        self.value()
    }

    /// `IntProvider#minInclusive`: the configured value.
    pub fn min_inclusive(&self) -> i32 {
        self.value()
    }

    /// `IntProvider#maxInclusive`: the configured value.
    pub fn max_inclusive(&self) -> i32 {
        self.value()
    }

    /// Reads `{"type": "mekanism:configurable_constant", "ore_type": {...}}` from a placed feature's
    /// `count` (`ConfigurableConstantInt.CODEC`). The `ore_type` field is optional: without it the
    /// provider is the salt's.
    pub fn from_json(
        value: &serde_json::Value,
        world: &WorldConfig,
    ) -> Result<Self, ProviderError> {
        expect_type(value, "mekanism:configurable_constant")?;
        match value.get("ore_type") {
            Some(ore_type) => {
                let vein = vein_from_json(ore_type).map_err(ProviderError::Ore)?;
                Self::for_vein(vein, world)
            }
            None => Ok(Self::for_salt(world)),
        }
    }
}

/// `mekanism:configurable_uniform`: a uniform draw over the salt's configured radius
/// (`mekanism.common.world.ConfigurableUniformInt`).
#[derive(Clone, Debug)]
pub struct ConfigurableUniformInt {
    min: CachedIntValue,
    max: CachedIntValue,
}

impl ConfigurableUniformInt {
    /// The salt's radius provider (`ConfigurableUniformInt.SALT`).
    pub fn salt(world: &WorldConfig) -> Self {
        Self {
            min: world.salt.min_radius.clone(),
            max: world.salt.max_radius.clone(),
        }
    }

    /// `IntProvider#minInclusive`: the salt's configured minimum radius.
    pub fn min_inclusive(&self) -> i32 {
        self.min.get_or_default()
    }

    /// `IntProvider#maxInclusive`: the salt's configured maximum radius.
    pub fn max_inclusive(&self) -> i32 {
        self.max.get_or_default()
    }

    /// `IntProvider#sample`: one draw over the configured range, as
    /// `random.nextIntBetweenInclusive(min, max)`.
    pub fn sample(&self, random: &mut dyn RandomSource) -> i32 {
        random.next_int_between_inclusive(self.min_inclusive(), self.max_inclusive())
    }

    /// Reads `{"type": "mekanism:configurable_uniform"}` from the salt's radius
    /// (`ConfigurableUniformInt.CODEC` is `MapCodec.unit(SALT)`, so it takes no fields).
    pub fn from_json(
        value: &serde_json::Value,
        world: &WorldConfig,
    ) -> Result<Self, ProviderError> {
        expect_type(value, "mekanism:configurable_uniform")?;
        Ok(Self::salt(world))
    }
}

/// Checks a provider entry's dispatch `type`.
fn expect_type(value: &serde_json::Value, expected: &str) -> Result<(), ProviderError> {
    let actual = value
        .get("type")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    if actual == expected {
        Ok(())
    } else {
        Err(ProviderError::WrongType(expected.to_owned()))
    }
}

pub(crate) struct ConstantType(pub std::sync::Arc<WorldConfig>);
pub(crate) struct UniformType(pub std::sync::Arc<WorldConfig>);

impl mod_api::IntProviderType for ConstantType {
    fn decode(
        &self,
        _: &dyn mod_api::IntProviderDecodeContext,
        config: &mod_api::Tag,
    ) -> Result<std::sync::Arc<dyn mod_api::IntProvider>, mod_api::FeatureError> {
        let provider = if let Some(tag) = config.get("ore_type") {
            let vein =
                crate::resource::ore::vein_from_tag(tag).map_err(mod_api::FeatureError::new)?;
            ConfigurableConstantInt::for_vein(vein, &self.0).map_err(mod_api::FeatureError::new)?
        } else {
            ConfigurableConstantInt::for_salt(&self.0)
        };
        Ok(std::sync::Arc::new(provider))
    }
}
impl mod_api::IntProviderType for UniformType {
    fn decode(
        &self,
        _: &dyn mod_api::IntProviderDecodeContext,
        _: &mod_api::Tag,
    ) -> Result<std::sync::Arc<dyn mod_api::IntProvider>, mod_api::FeatureError> {
        Ok(std::sync::Arc::new(ConfigurableUniformInt::salt(&self.0)))
    }
}
impl mod_api::IntProvider for ConfigurableConstantInt {
    fn sample(&self, random: &mut dyn RandomSource) -> i32 {
        self.sample(random)
    }
    fn bounds(&self) -> [i32; 2] {
        [self.value(); 2]
    }
}
impl mod_api::IntProvider for ConfigurableUniformInt {
    fn sample(&self, random: &mut dyn RandomSource) -> i32 {
        self.sample(random)
    }
    fn bounds(&self) -> [i32; 2] {
        [self.min_inclusive(), self.max_inclusive()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resource::ore::OreType;
    use mekanism_config::OreKind;
    use mod_api::LegacyRandomSource;

    fn osmium_upper() -> OreVeinType {
        OreType::Osmium.vein(0).expect("osmium has an upper vein")
    }

    #[test]
    fn a_configurable_constant_reads_the_configured_count_without_drawing() {
        let world = WorldConfig::new();
        let vein = osmium_upper();
        let provider = ConfigurableConstantInt::for_vein(vein, &world).unwrap();
        assert_eq!(provider.value(), 65);
        assert_eq!(provider.min_inclusive(), 65);
        assert_eq!(provider.max_inclusive(), 65);

        // `ore_osmium_upper` has 65 per chunk in the shipped JSON's config table.
        let mut random = LegacyRandomSource::new(7);
        assert_eq!(provider.sample(&mut random), 65);
        // Sampling drew nothing: the next draw is the stream's first.
        let mut virgin = LegacyRandomSource::new(7);
        assert_eq!(random.next_long(), virgin.next_long());

        // The configured value is live, as Mekanism's CachedIntValue is.
        world.vein_config(vein).unwrap().per_chunk.set(3);
        assert_eq!(provider.sample(&mut random), 3);
    }

    #[test]
    fn the_salt_constant_is_the_configured_per_chunk() {
        let world = WorldConfig::new();
        let provider = ConfigurableConstantInt::for_salt(&world);
        assert_eq!(provider.ore_vein(), None);
        assert_eq!(provider.value(), 2);
        world.salt.per_chunk.set(9);
        assert_eq!(provider.value(), 9);
    }

    #[test]
    fn the_salt_radius_draws_one_next_int_between_the_configured_bounds() {
        let world = WorldConfig::new();
        let provider = ConfigurableUniformInt::salt(&world);
        assert_eq!((provider.min_inclusive(), provider.max_inclusive()), (2, 3));

        // nextIntBetweenInclusive(2, 3) is nextInt(2) + 2, the first draw of a fresh stream.
        let mut random = LegacyRandomSource::new(11);
        let mut chain = LegacyRandomSource::new(11);
        let expected = chain.next_int_bound(2) + 2;
        assert_eq!(provider.sample(&mut random), expected);
        assert_eq!(random.next_long(), chain.next_long());

        world.salt.min_radius.set(1);
        world.salt.max_radius.set(8);
        assert_eq!((provider.min_inclusive(), provider.max_inclusive()), (1, 8));
        let sampled = provider.sample(&mut random);
        assert!((1..=8).contains(&sampled), "{sampled}");
    }

    #[test]
    fn providers_decode_the_placed_features_json() {
        let world = WorldConfig::new();
        // data/mekanism/worldgen/placed_feature/ore_osmium_upper.json:15
        let count: serde_json::Value = serde_json::from_str(
            r#"{"type": "mekanism:configurable_constant", "ore_type": {"type": "osmium", "index": 0}}"#,
        )
        .unwrap();
        assert_eq!(
            ConfigurableConstantInt::from_json(&count, &world)
                .unwrap()
                .value(),
            65
        );

        // data/mekanism/worldgen/placed_feature/salt.json:11: no ore_type, so the salt's count.
        let salt: serde_json::Value =
            serde_json::from_str(r#"{"type": "mekanism:configurable_constant"}"#).unwrap();
        assert_eq!(
            ConfigurableConstantInt::from_json(&salt, &world)
                .unwrap()
                .value(),
            2
        );

        // data/mekanism/worldgen/feature/salt.json:3
        let radius_json: serde_json::Value =
            serde_json::from_str(r#"{"type": "mekanism:configurable_uniform"}"#).unwrap();
        let radius = ConfigurableUniformInt::from_json(&radius_json, &world).unwrap();
        assert_eq!((radius.min_inclusive(), radius.max_inclusive()), (2, 3));

        // A provider entry of another type is refused.
        assert_eq!(
            ConfigurableUniformInt::from_json(&count, &world).map(|_| ()),
            Err(ProviderError::WrongType(
                "mekanism:configurable_uniform".to_owned()
            ))
        );
        assert_eq!(
            ConfigurableConstantInt::from_json(&radius_json, &world).map(|_| ()),
            Err(ProviderError::WrongType(
                "mekanism:configurable_constant".to_owned()
            ))
        );
    }

    #[test]
    fn an_out_of_range_vein_is_refused() {
        let world = WorldConfig::new();
        let vein = OreVeinType::new(OreKind::Lead, 1);
        assert_eq!(
            ConfigurableConstantInt::for_vein(vein, &world).map(|_| ()),
            Err(ProviderError::UnknownVein)
        );
    }
}
