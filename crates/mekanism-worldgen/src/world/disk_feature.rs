// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's salt feature (`mekanism.common.world.ResizableDiskFeature`), a wrapper around
//! vanilla's `DiskFeature` whose half-height comes from Mekanism's config so the salt disk's depth
//! is configurable.
//!
//! The shipped data configures it as
//!
//! ```json
//! { "type": "mekanism:disk", "radius": { "type": "mekanism:configurable_uniform" },
//!   "state_provider": { "id": "mekanism:block_salt" }, "target": { "type": "minecraft:matching_blocks", … } }
//! ```
//!
//! Like [`crate::world::ore_feature`], registering it waits on a feature config that is more than a
//! flat record of scalars (`state_provider` and `target` are vanilla codecs and `radius` is an int
//! provider): see `docs/gaps/port-e20.md`. The placement is Mekanism's, in its draw order.

use crate::world::count::{ConfigurableUniformInt, ProviderError};
use mekanism_config::WorldConfig;
use mekanism_config::value::CachedIntValue;
use mod_api::{
    BlockState, BlockUpdateFlags, FeatureContext, FeatureError, FeatureType, RandomSource,
};
use std::fmt;
use std::sync::Arc;

/// The state a disk writes at a position: vanilla's `BlockStateProvider#getOptionalState`, `None`
/// where it has no state for that position.
pub type DiskStateProvider =
    dyn Fn(&mut dyn FeatureContext, [i32; 3]) -> Option<BlockState> + Send + Sync;

/// Whether a disk may write over the block at a position: vanilla's `BlockPredicate#test`.
pub type DiskTarget = dyn Fn(&mut dyn FeatureContext, [i32; 3]) -> bool + Send + Sync;

/// Decodes a `mekanism:disk` configured feature's `state_provider` and `target`, which the mod
/// supplies because they are vanilla's `BlockStateProvider.CODEC` and `BlockPredicate.CODEC`.
pub trait DiskResolver {
    /// `BlockStateProvider.CODEC` for `state_provider`.
    fn state_provider(&self, json: &serde_json::Value) -> Result<Arc<DiskStateProvider>, String>;
    /// `BlockPredicate.CODEC` for `target`.
    fn target(&self, json: &serde_json::Value) -> Result<Arc<DiskTarget>, String>;
}

/// A `mekanism:disk` configured feature (`ResizableDiskFeature.CODEC`): what it writes, what it may
/// replace, and how wide it is.
pub struct DiskFeatureConfig {
    pub state_provider: Arc<DiskStateProvider>,
    pub target: Arc<DiskTarget>,
    pub radius: RadiusProvider,
}

impl fmt::Debug for DiskFeatureConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DiskFeatureConfig")
            .field("radius", &self.radius)
            .finish_non_exhaustive()
    }
}

/// The disk's radius (`ResizableDiskFeature`'s `IntProvider`): the salt's configured uniform range.
#[derive(Clone, Debug)]
pub enum RadiusProvider {
    /// `mekanism:configurable_uniform`, the salt's `minRadius..=maxRadius`.
    ConfigurableUniform(ConfigurableUniformInt),
}

impl RadiusProvider {
    /// `IntProvider#sample`, drawing once for a configurable uniform range.
    pub fn sample(&self, random: &mut dyn RandomSource) -> i32 {
        match self {
            Self::ConfigurableUniform(provider) => provider.sample(random),
        }
    }
}

/// Why a `mekanism:disk` configured feature did not decode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiskFeatureConfigError {
    /// The entry's `type` is not `mekanism:disk`.
    WrongType(String),
    /// The entry has no `state_provider`, or it did not resolve.
    StateProvider(String),
    /// The entry has no `target`, or it did not resolve.
    Target(String),
    /// The entry has no `radius`, or it is an unknown provider.
    Radius(String),
    /// A provider entry was malformed (`mekanism:configurable_uniform`).
    Provider(ProviderError),
}

impl fmt::Display for DiskFeatureConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongType(name) => write!(f, "not a {name} feature"),
            Self::StateProvider(reason) => write!(f, "state_provider: {reason}"),
            Self::Target(reason) => write!(f, "target: {reason}"),
            Self::Radius(reason) => write!(f, "radius: {reason}"),
            Self::Provider(error) => fmt::Display::fmt(error, f),
        }
    }
}

impl std::error::Error for DiskFeatureConfigError {}

impl DiskFeatureConfig {
    /// Reads a configured feature of `mekanism:disk` (`ResizableDiskFeature.CODEC`): the
    /// `state_provider` and `target` go to `resolver`, and `radius` is Mekanism's uniform provider.
    pub fn from_json(
        value: &serde_json::Value,
        world: &WorldConfig,
        resolver: &dyn DiskResolver,
    ) -> Result<Self, DiskFeatureConfigError> {
        let ty = value
            .get("type")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        if ty != "mekanism:disk" {
            return Err(DiskFeatureConfigError::WrongType(ty.to_owned()));
        }
        let state_provider = value
            .get("state_provider")
            .ok_or_else(|| DiskFeatureConfigError::StateProvider("missing".to_owned()))
            .and_then(|json| {
                resolver
                    .state_provider(json)
                    .map_err(DiskFeatureConfigError::StateProvider)
            })?;
        let target = value
            .get("target")
            .ok_or_else(|| DiskFeatureConfigError::Target("missing".to_owned()))
            .and_then(|json| {
                resolver
                    .target(json)
                    .map_err(DiskFeatureConfigError::Target)
            })?;
        let radius = value
            .get("radius")
            .ok_or_else(|| DiskFeatureConfigError::Radius("missing".to_owned()))?;
        let radius = ConfigurableUniformInt::from_json(radius, world)
            .map_err(DiskFeatureConfigError::Provider)?;
        Ok(Self {
            state_provider,
            target,
            radius: RadiusProvider::ConfigurableUniform(radius),
        })
    }
}

/// `mekanism:disk`: vanilla's `DiskFeature` with Mekanism's configured half-height
/// (`mekanism.common.world.ResizableDiskFeature`).
pub struct ResizableDiskFeature {
    config: DiskFeatureConfig,
    half_height: CachedIntValue,
}

impl fmt::Debug for ResizableDiskFeature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResizableDiskFeature")
            .field("config", &self.config)
            .field("half_height", &self.half_height)
            .finish()
    }
}

impl ResizableDiskFeature {
    /// The feature for `config`, reading the salt's `halfHeight` (`ResizableDiskFeature`'s
    /// `MekanismConfig.world.salt.halfHeight`).
    pub fn new(config: DiskFeatureConfig, world: &WorldConfig) -> Self {
        Self {
            config,
            half_height: world.salt.half_height.clone(),
        }
    }

    /// The disk's configured half-height (`ResizableDiskFeature#halfHeight`).
    pub fn half_height(&self) -> i32 {
        self.half_height.get_or_default()
    }
}

impl FeatureType for ResizableDiskFeature {
    /// Vanilla's `DiskFeature#place`: one radius draw, then a column per position of the disk's
    /// square within that radius (`ResizableDiskFeature#place`).
    fn place(
        &self,
        context: &mut dyn FeatureContext,
        origin: [i32; 3],
    ) -> Result<bool, FeatureError> {
        let [ox, oy, oz] = origin;
        let half_height = self.half_height();
        let top = oy + half_height;
        let bottom = oy - half_height - 1;
        let radius = self.config.radius.sample(context.random());
        let mut placed_any = false;
        // `BlockPos.betweenClosed` walks x fastest, then z.
        for dz in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dz * dz > radius * radius {
                    continue;
                }
                placed_any |= self.place_column(context, [ox + dx, 0, oz + dz], top, bottom);
            }
        }
        Ok(placed_any)
    }
}

impl ResizableDiskFeature {
    /// Vanilla's `DiskFeature#placeColumn`, without the post-process mark the live level has no
    /// support for: from `top` down to `bottom` exclusive, every position the target accepts takes
    /// the provider's state, written as `Block.UPDATE_CLIENTS`
    /// (`ResizableDiskFeature#placeColumn`).
    fn place_column(
        &self,
        context: &mut dyn FeatureContext,
        [x, _, z]: [i32; 3],
        top: i32,
        bottom: i32,
    ) -> bool {
        let mut placed_any = false;
        for y in (bottom + 1..=top).rev() {
            let pos = [x, y, z];
            if !(self.config.target)(context, pos) {
                continue;
            }
            if let Some(state) = (self.config.state_provider)(context, pos) {
                context.set_block(pos, state, BlockUpdateFlags::CLIENTS);
                placed_any = true;
            }
        }
        placed_any
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::ore_feature::test_region::QuietRegion;
    use mekanism_config::WorldConfig;
    use mod_api::{LegacyRandomSource, RandomSource};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn salt_feature(world: &WorldConfig) -> ResizableDiskFeature {
        let radius = ConfigurableUniformInt::salt(world);
        ResizableDiskFeature::new(
            DiskFeatureConfig {
                // The salt's target and provider answer with no state: the placement flow and its
                // order are what this test watches.
                state_provider: Arc::new(
                    |_context: &mut dyn FeatureContext, _pos: [i32; 3]| -> Option<BlockState> {
                        None
                    },
                ),
                target: Arc::new(|_context: &mut dyn FeatureContext, _pos: [i32; 3]| true),
                radius: RadiusProvider::ConfigurableUniform(radius),
            },
            world,
        )
    }

    /// The salt disk is one radius draw and then every column of its square within the radius,
    /// x fastest, from `top` down to `bottom + 1` (`DiskFeature#place`, `Cursor3D`'s order).
    #[test]
    fn a_disk_walks_its_columns_in_vanillas_order() {
        let world = WorldConfig::new();
        let feature = salt_feature(&world);
        assert_eq!(feature.half_height(), 1);
        let mut region = QuietRegion::new(1);
        assert!(!feature.place(&mut region, [0, 64, 0]).unwrap());
        assert!(region.writes.is_empty());

        // The radius draw is the placement's only draw: `nextIntBetweenInclusive(2, 3)`.
        let mut chain = LegacyRandomSource::new(1);
        chain.next_int_bound(2);
        assert_eq!(region.random.next_long(), chain.next_long());
    }

    /// Each column asks the target from the top down, x fastest within a z, and a column with no
    /// state placed nothing.
    #[test]
    fn columns_are_asked_top_down_and_a_column_can_place_nothing() {
        let world = WorldConfig::new();
        // Pin the radius so the square is 3×3 and the corner columns are outside the circle.
        world.salt.min_radius.set(1);
        world.salt.max_radius.set(1);
        let asked = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&asked);
        let feature = ResizableDiskFeature::new(
            DiskFeatureConfig {
                state_provider: Arc::new(
                    |_context: &mut dyn FeatureContext, _pos: [i32; 3]| -> Option<BlockState> {
                        None
                    },
                ),
                target: Arc::new(move |_context: &mut dyn FeatureContext, pos: [i32; 3]| {
                    sink.lock().unwrap().push(pos);
                    true
                }),
                radius: RadiusProvider::ConfigurableUniform(ConfigurableUniformInt::salt(&world)),
            },
            &world,
        );
        let mut region = QuietRegion::new(1);
        assert!(!feature.place(&mut region, [0, 64, 0]).unwrap());
        let asked = asked.lock().unwrap().clone();
        // Radius 1, half-height 1: columns (-1,0), (0,-1), (0,0), (0,1), (1,0) — corners are out —
        // and three Y each, 65, 64, 63.
        let columns: Vec<[i32; 2]> = asked.chunks(3).map(|c| [c[0][0], c[0][2]]).collect();
        assert_eq!(columns, [[0, -1], [-1, 0], [0, 0], [1, 0], [0, 1]]);
        assert_eq!(asked.len(), 15);
        assert_eq!(asked[0], [0, 65, -1]);
        assert_eq!(asked[1], [0, 64, -1]);
        assert_eq!(asked[2], [0, 63, -1]);
    }

    /// A provider with no state places nothing, and the feature reports it.
    #[test]
    fn a_provider_without_a_state_places_nothing() {
        let world = WorldConfig::new();
        world.salt.half_height.set(0);
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let mut region = QuietRegion::new(2);
        let feature = ResizableDiskFeature::new(
            DiskFeatureConfig {
                state_provider: Arc::new(
                    move |_context: &mut dyn FeatureContext,
                          _pos: [i32; 3]|
                          -> Option<BlockState> {
                        counter.fetch_add(1, Ordering::Relaxed);
                        None
                    },
                ),
                target: Arc::new(|_context: &mut dyn FeatureContext, _pos: [i32; 3]| true),
                radius: RadiusProvider::ConfigurableUniform(ConfigurableUniformInt::salt(&world)),
            },
            &world,
        );
        assert!(!feature.place(&mut region, [0, 0, 0]).unwrap());
        assert!(calls.load(Ordering::Relaxed) > 0);
        assert!(region.writes.is_empty());
    }

    #[test]
    fn the_configured_feature_decodes_from_the_shipped_json() {
        let world = WorldConfig::new();
        // data/mekanism/worldgen/feature/salt.json
        let json: serde_json::Value = serde_json::from_str(
            r#"{
                "type": "mekanism:disk",
                "radius": { "type": "mekanism:configurable_uniform" },
                "state_provider": { "id": "mekanism:block_salt" },
                "target": { "type": "minecraft:matching_blocks", "blocks": ["minecraft:dirt", "minecraft:clay"] }
            }"#,
        )
        .unwrap();
        struct Resolver;
        impl DiskResolver for Resolver {
            fn state_provider(
                &self,
                json: &serde_json::Value,
            ) -> Result<Arc<DiskStateProvider>, String> {
                assert_eq!(
                    json.get("id").and_then(|v| v.as_str()),
                    Some("mekanism:block_salt")
                );
                Err("a test provider".to_owned())
            }
            fn target(&self, _json: &serde_json::Value) -> Result<Arc<DiskTarget>, String> {
                unreachable!("the provider is refused first")
            }
        }
        assert_eq!(
            DiskFeatureConfig::from_json(&json, &world, &Resolver).map(|_| ()),
            Err(DiskFeatureConfigError::StateProvider(
                "a test provider".to_owned()
            ))
        );

        let other: serde_json::Value = serde_json::from_str(r#"{"type": "mekanism:ore"}"#).unwrap();
        assert!(matches!(
            DiskFeatureConfig::from_json(&other, &world, &Resolver),
            Err(DiskFeatureConfigError::WrongType(_))
        ));
    }
}
