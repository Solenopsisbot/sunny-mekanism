// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Worldgen & retrogen configuration (`mekanism.common.config.WorldConfig`, `Mekanism/world.toml`).

use crate::spec::{BuiltConfigSpec, ConfigSpecBuilder, MekanismConfigFile, MekanismConfigType};
use crate::translation::{
    IConfigTranslation, MekanismConfigTranslations as T, OreConfigTranslations,
    OreVeinConfigTranslations,
};
use crate::types::{AnchorType, BaseOreConfig, HeightShape, OreAnchor, OreKind, OreVeinType};
use crate::value::{CachedBooleanValue, CachedEnumValue, CachedFloatValue, CachedIntValue};
use std::collections::HashMap;
use std::fmt;

const ANCHOR_EXTRA_COMMENTS: [&str; 3] = [
    "Absolute (y = value)",
    "Above Bottom (y = minY + value)",
    "Below Top (y = depth - 1 + minY - value)",
];

/// Configurable vertical anchor (`mekanism.common.world.height.ConfigurableVerticalAnchor`).
#[derive(Clone, Debug)]
pub struct ConfigurableVerticalAnchor {
    pub anchor_type: CachedEnumValue<AnchorType>,
    pub value: CachedIntValue,
}

impl ConfigurableVerticalAnchor {
    fn create(
        builder: &mut ConfigSpecBuilder,
        path: &str,
        translation: &dyn IConfigTranslation,
        default_anchor: OreAnchor,
        min_anchor: Option<&ConfigurableVerticalAnchor>,
    ) -> Self {
        builder.push(translation, path);
        let anchor_type = builder.extra_comments(&ANCHOR_EXTRA_COMMENTS).define_enum(
            &T::WorldAnchorType,
            "type",
            default_anchor.anchor_type,
        );
        let value = if let Some(min) = min_anchor {
            let min_type = min.anchor_type.clone();
            let min_val = min.value.clone();
            let this_type = anchor_type.clone();
            builder.define_int_validated(
                &T::WorldAnchorValue,
                "value",
                default_anchor.value,
                move |v| {
                    min_type.get_or_default() != this_type.get_or_default()
                        || v >= min_val.get_or_default()
                },
            )
        } else {
            builder.define_int(&T::WorldAnchorValue, "value", default_anchor.value)
        };
        builder.pop();
        Self { anchor_type, value }
    }

    /// Resolves the Y coordinate given world `min_gen_y` and `gen_depth`.
    pub fn resolve_y(&self, min_gen_y: i32, gen_depth: i32) -> i32 {
        self.anchor_type
            .get()
            .resolve_y(min_gen_y, gen_depth, self.value.get())
    }
}

impl fmt::Display for ConfigurableVerticalAnchor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = self.value.get();
        match self.anchor_type.get() {
            AnchorType::Absolute => write!(f, "{value} absolute"),
            AnchorType::AboveBottom => write!(f, "{value} above bottom"),
            AnchorType::BelowTop => write!(f, "{value} below top"),
        }
    }
}

/// Configurable height range for one ore vein (`mekanism.common.world.height.ConfigurableHeightRange`).
#[derive(Clone, Debug)]
pub struct ConfigurableHeightRange {
    pub shape: CachedEnumValue<HeightShape>,
    pub min_inclusive: ConfigurableVerticalAnchor,
    pub max_inclusive: ConfigurableVerticalAnchor,
    pub plateau: CachedIntValue,
}

impl ConfigurableHeightRange {
    fn create(
        builder: &mut ConfigSpecBuilder,
        translations: &OreVeinConfigTranslations,
        base_config: &BaseOreConfig,
    ) -> Self {
        let shape =
            builder.define_enum(&translations.distribution_shape, "shape", base_config.shape);
        let shape_ref = shape.clone();
        let plateau = builder.define_int_validated(
            &T::WorldHeightRangePlateau,
            "plateau",
            base_config.plateau,
            move |value| {
                if value == 0 {
                    true
                } else {
                    value > 0 && shape_ref.get_or_default() == HeightShape::Trapezoid
                }
            },
        );
        let min_inclusive = ConfigurableVerticalAnchor::create(
            builder,
            "minInclusive",
            &translations.min_inclusive,
            base_config.min,
            None,
        );
        let max_inclusive = ConfigurableVerticalAnchor::create(
            builder,
            "maxInclusive",
            &translations.max_inclusive,
            base_config.max,
            Some(&min_inclusive),
        );
        Self {
            shape,
            min_inclusive,
            max_inclusive,
            plateau,
        }
    }
}

/// Configuration for a single vein of an ore (`WorldConfig.OreVeinConfig`).
#[derive(Clone, Debug)]
pub struct OreVeinConfig {
    ore_should_generate: CachedBooleanValue,
    pub vein_should_generate: CachedBooleanValue,
    pub per_chunk: CachedIntValue,
    pub max_vein_size: CachedIntValue,
    pub discard_chance_on_air_exposure: CachedFloatValue,
    pub range: ConfigurableHeightRange,
}

impl OreVeinConfig {
    /// Returns whether this vein should generate (requires both ore-level and vein-level flags).
    pub fn should_generate(&self) -> bool {
        self.ore_should_generate.get() && self.vein_should_generate.get()
    }
}

/// Per-ore section configuration (`WorldConfig.OreConfig`).
#[derive(Clone, Debug)]
pub struct OreConfig {
    pub should_generate: CachedBooleanValue,
    pub vein_configs: Vec<OreVeinConfig>,
}

impl OreConfig {
    fn create(builder: &mut ConfigSpecBuilder, ore_kind: OreKind) -> Self {
        let ore = ore_kind.registry_suffix();
        let translations = OreConfigTranslations::create(ore);
        builder.push(&translations.top_level, ore);
        let should_generate =
            builder.define_bool(&translations.should_generate, "shouldGenerate", true);

        let mut vein_configs = Vec::with_capacity(ore_kind.base_configs().len());
        for base_config in ore_kind.base_configs() {
            let vein_translations = OreVeinConfigTranslations::create(ore, base_config.name);
            builder.push(&vein_translations.top_level, base_config.name);
            let vein_should_generate =
                builder.define_bool(&vein_translations.should_generate, "shouldGenerate", true);
            let per_chunk = builder.define_int_in_range(
                &vein_translations.per_chunk,
                "perChunk",
                base_config.per_chunk,
                1,
                256,
            );
            let max_vein_size = builder.define_int_in_range(
                &vein_translations.max_vein_size,
                "maxVeinSize",
                base_config.max_vein_size,
                1,
                64,
            );
            let discard_chance_on_air_exposure = builder.define_float_in_range(
                &vein_translations.discard_chance_on_air_exposure,
                "discardChanceOnAirExposure",
                f64::from(base_config.discard_chance_on_air_exposure),
                0.0,
                1.0,
            );
            let range = ConfigurableHeightRange::create(builder, &vein_translations, base_config);
            vein_configs.push(OreVeinConfig {
                ore_should_generate: should_generate.clone(),
                vein_should_generate,
                per_chunk,
                max_vein_size,
                discard_chance_on_air_exposure,
                range,
            });
            builder.pop();
        }
        builder.pop();

        Self {
            should_generate,
            vein_configs,
        }
    }
}

/// Salt worldgen configuration (`WorldConfig.SaltConfig`).
#[derive(Clone, Debug)]
pub struct SaltConfig {
    pub should_generate: CachedBooleanValue,
    pub per_chunk: CachedIntValue,
    pub min_radius: CachedIntValue,
    pub max_radius: CachedIntValue,
    pub half_height: CachedIntValue,
}

impl SaltConfig {
    fn create(
        builder: &mut ConfigSpecBuilder,
        per_chunk: i32,
        base_radius: i32,
        spread: i32,
        y_size: i32,
    ) -> Self {
        builder.push(&T::WorldSalt, "salt");
        let should_generate =
            builder.define_bool(&T::WorldSaltShouldGenerate, "shouldGenerate", true);
        let per_chunk =
            builder.define_int_in_range(&T::WorldSaltPerChunk, "perChunk", per_chunk, 1, 256);
        let min_radius =
            builder.define_int_in_range(&T::WorldSaltRadiusMin, "minRadius", base_radius, 0, 8);
        let min_ref = min_radius.clone();
        let max_radius = builder.define_int_validated(
            &T::WorldSaltRadiusMax,
            "maxRadius",
            spread,
            move |value| (0..=8).contains(&value) && value >= min_ref.get_or_default(),
        );
        let half_height =
            builder.define_int_in_range(&T::WorldSaltHalfHeight, "halfHeight", y_size, 0, 4);
        builder.pop();
        Self {
            should_generate,
            per_chunk,
            min_radius,
            max_radius,
            half_height,
        }
    }
}

/// Server-synced world generation and retrogen configuration (`Mekanism/world.toml`).
pub struct WorldConfig {
    spec: BuiltConfigSpec,

    pub enable_regeneration: CachedBooleanValue,
    pub user_gen_version: CachedIntValue,
    pub retrogen_respect_available_time: CachedBooleanValue,

    ores: HashMap<OreKind, OreConfig>,
    pub salt: SaltConfig,
}

impl Default for WorldConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl WorldConfig {
    /// Builds a fresh `WorldConfig` with all Mekanism defaults.
    pub fn new() -> Self {
        let mut builder = ConfigSpecBuilder::new();

        let enable_regeneration =
            builder.define_bool(&T::WorldRetrogen, "enableRegeneration", false);
        let user_gen_version = builder.define_int_in_range(
            &T::WorldWorldVersion,
            "userWorldGenVersion",
            0,
            0,
            i32::MAX,
        );
        let retrogen_respect_available_time = builder.define_bool(
            &T::WorldRetrogenRespectAvailableTime,
            "retrogenRespectAvailableTime",
            true,
        );

        let mut ores = HashMap::with_capacity(OreKind::ALL.len());
        for ore in OreKind::ALL {
            ores.insert(ore, OreConfig::create(&mut builder, ore));
        }
        let salt = SaltConfig::create(&mut builder, 2, 2, 3, 1);

        Self {
            spec: builder.build(),
            enable_regeneration,
            user_gen_version,
            retrogen_respect_available_time,
            ores,
            salt,
        }
    }

    /// Returns the full [`OreConfig`] for `ore`.
    pub fn ore_config(&self, ore: OreKind) -> &OreConfig {
        &self.ores[&ore]
    }

    /// Returns the [`OreVeinConfig`] for `vein_type` (`WorldConfig#getVeinConfig`).
    pub fn vein_config(&self, vein_type: OreVeinType) -> Option<&OreVeinConfig> {
        self.ores
            .get(&vein_type.ore)
            .and_then(|ore| ore.vein_configs.get(vein_type.index))
    }
}

impl MekanismConfigFile for WorldConfig {
    fn file_name(&self) -> &'static str {
        "world"
    }

    fn translation(&self) -> &'static str {
        "World Config"
    }

    fn config_type(&self) -> MekanismConfigType {
        MekanismConfigType::Synced
    }

    fn spec(&self) -> &BuiltConfigSpec {
        &self.spec
    }
}
