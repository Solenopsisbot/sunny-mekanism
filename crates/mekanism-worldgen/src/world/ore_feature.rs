// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's ore feature (`mekanism.common.world.ResizableOreFeature`), a copy of vanilla's
//! `OreFeature` whose vein size and air-exposure discard chance come from Mekanism's config.
//!
//! The shipped data places this feature with `mekanism:disableable`, `minecraft:count` (a
//! `mekanism:configurable_constant`), `minecraft:in_square`, `minecraft:height_range` (a
//! `mekanism:configurable` provider) and `minecraft:biome`, and the feature reads its `targets`,
//! `ore_type` and `retro_gen` from the configured feature:
//!
//! ```json
//! { "type": "mekanism:ore", "ore_type": { "type": "osmium", "index": 0 }, "targets": [ … ] }
//! ```
//!
use crate::resource::ore::{OreCodecError, vein_from_fields};
use mekanism_config::value::{CachedFloatValue, CachedIntValue};
use mekanism_config::{OreVeinType, WorldConfig};
use mod_api::{
    BlockState, BlockUpdateFlags, FeatureContext, FeatureError, FeatureType, HeightmapType,
    RandomSource, java_math, mth,
};
use mod_api::{DatapackEntry, DatapackField, DatapackFieldKind, DatapackValue, RuleTestValue};
use std::fmt;
use std::sync::Arc;

/// A decoded replacement state and its load-owned rule, in datapack order.
#[derive(Clone, Copy, Debug)]
pub struct OreTarget {
    pub state: BlockState,
    pub rule: RuleTestValue,
}

/// Why a `mekanism:ore` configured feature did not decode (`ResizableOreFeature.CODEC`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OreFeatureConfigError {
    /// The entry's `ore_type` is wrong or out of range.
    Ore(OreCodecError),
    /// The entry has no `targets` list, or one of its entries did not resolve.
    Targets(String),
    /// The vein has no configured entry.
    UnknownVein,
}

impl fmt::Display for OreFeatureConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ore(error) => fmt::Display::fmt(error, f),
            Self::Targets(reason) => write!(f, "targets: {reason}"),
            Self::UnknownVein => f.write_str("no configured vein"),
        }
    }
}

impl std::error::Error for OreFeatureConfigError {}

/// A `mekanism:ore` configured feature: the states it writes, the vein whose configured size and air
/// tolerance it uses, and whether it is the retrogen copy (`ResizableOreFeature.CODEC`).
#[derive(Clone, Debug)]
pub struct OreFeatureConfig {
    pub targets: Vec<OreTarget>,
    pub ore_vein: OreVeinType,
    pub retrogen: bool,
}

pub(crate) fn ore_schema() -> Vec<DatapackField> {
    use DatapackFieldKind as Kind;
    vec![
        DatapackField::required(
            "targets",
            Kind::List {
                of: Box::new(Kind::Record {
                    fields: vec![
                        DatapackField::required("target", Kind::RuleTest),
                        DatapackField::required("state", Kind::BlockState),
                    ],
                }),
                min_len: 0,
                max_len: None,
            },
        ),
        DatapackField::required(
            "ore_type",
            Kind::Record {
                fields: vec![
                    DatapackField::required("type", Kind::Text { max_len: u32::MAX }),
                    DatapackField::required(
                        "index",
                        Kind::Int {
                            min: 0,
                            max: i64::from(i32::MAX),
                        },
                    ),
                ],
            },
        ),
        DatapackField::with_default("retro_gen", Kind::Bool, DatapackValue::Bool(false)),
    ]
}

impl OreFeatureConfig {
    fn from_entry(entry: &DatapackEntry) -> Result<Self, OreFeatureConfigError> {
        let ore = entry
            .get("ore_type")
            .ok_or(OreFeatureConfigError::Ore(OreCodecError::MissingOre))?;
        let ore_vein = vein_from_fields(
            ore.get("type").and_then(DatapackValue::as_text),
            ore.get("index").and_then(DatapackValue::as_int),
        )
        .map_err(OreFeatureConfigError::Ore)?;
        let entries = entry
            .get("targets")
            .and_then(DatapackValue::as_list)
            .ok_or_else(|| OreFeatureConfigError::Targets("missing targets".into()))?;
        let targets = entries
            .iter()
            .map(|target| {
                let state = target
                    .get("state")
                    .and_then(DatapackValue::as_block_state)
                    .ok_or_else(|| {
                        OreFeatureConfigError::Targets("missing replacement state".into())
                    })?;
                let rule = target
                    .get("target")
                    .and_then(DatapackValue::as_rule_test)
                    .ok_or_else(|| OreFeatureConfigError::Targets("missing rule".into()))?;
                Ok(OreTarget { state, rule })
            })
            .collect::<Result<_, OreFeatureConfigError>>()?;
        Ok(Self {
            targets,
            ore_vein,
            retrogen: entry
                .get("retro_gen")
                .and_then(DatapackValue::as_bool)
                .unwrap_or(false),
        })
    }
}

pub(crate) struct OreTypeRegistration(pub Arc<WorldConfig>);

impl FeatureType for OreTypeRegistration {
    fn place(
        &self,
        context: &mut dyn FeatureContext,
        origin: [i32; 3],
    ) -> Result<bool, FeatureError> {
        let vein = OreFeatureConfig::from_entry(context.config())
            .and_then(|config| ResizableOreFeature::new(config, &self.0))
            .map_err(FeatureError::new)?;
        vein.place(context, origin)
    }
}

/// `mekanism:ore`: vanilla's `OreFeature` with Mekanism's configured size and air-exposure chance
/// (`mekanism.common.world.ResizableOreFeature`).
#[derive(Debug)]
pub struct ResizableOreFeature {
    targets: Vec<OreTarget>,
    size: CachedIntValue,
    discard_chance_on_air_exposure: CachedFloatValue,
    retrogen: bool,
}

impl ResizableOreFeature {
    /// The feature for `config`, reading its vein's `maxVeinSize` and `discardChanceOnAirExposure`
    /// (`ResizableOreFeature.CODEC`'s `MekanismConfig.world.getVeinConfig` step).
    pub fn new(
        config: OreFeatureConfig,
        world: &WorldConfig,
    ) -> Result<Self, OreFeatureConfigError> {
        let vein = world
            .vein_config(config.ore_vein)
            .ok_or(OreFeatureConfigError::UnknownVein)?;
        Ok(Self {
            targets: config.targets,
            size: vein.max_vein_size.clone(),
            discard_chance_on_air_exposure: vein.discard_chance_on_air_exposure.clone(),
            retrogen: config.retrogen,
        })
    }

    /// The vein's configured size (`ResizableOreFeature#size`).
    pub fn size(&self) -> i32 {
        self.size.get_or_default()
    }

    /// The vein's configured air-exposure discard chance (`ResizableOreFeature#discardChanceOnAirExposure`).
    pub fn discard_chance_on_air_exposure(&self) -> f32 {
        self.discard_chance_on_air_exposure.get_or_default()
    }

    /// Whether this is the retrogen copy (`ResizableOreFeature`'s `retrogen`).
    pub fn retrogen(&self) -> bool {
        self.retrogen
    }

    /// `OCEAN_FLOOR` for a retrogen copy, `OCEAN_FLOOR_WG` otherwise: the chunks of a retrogen copy
    /// are already generated (`ResizableOreFeature#getHeightmapType`).
    pub fn heightmap_type(&self) -> HeightmapType {
        if self.retrogen {
            HeightmapType::OceanFloor
        } else {
            HeightmapType::OceanFloorWg
        }
    }

    /// Vanilla's `Feature#shouldSkipAirCheck`: whether a vein block next to air is kept anyway.
    /// A chance of 0 keeps it and draws nothing; a chance of 1 discards it and draws nothing;
    /// otherwise one float decides.
    fn should_skip_air_check(&self, random: &mut dyn RandomSource) -> bool {
        skip_air_check(random, self.discard_chance_on_air_exposure())
    }

    /// Whether `target` may write over the block at `pos` (`ResizableOreFeature#canPlaceOre`): the
    /// target's predicate has to accept the block, and a block exposed to air is discarded unless
    /// [`should_skip_air_check`](Self::should_skip_air_check) says to keep it.
    fn can_place_ore(
        &self,
        context: &mut dyn FeatureContext,
        target: &OreTarget,
        pos: [i32; 3],
    ) -> bool {
        if context.rule_test(target.rule, pos) != Some(true) {
            return false;
        }
        if self.should_skip_air_check(context.random()) {
            return true;
        }
        !is_adjacent_to_air(context, pos)
    }
}

/// Vanilla's `Feature#shouldSkipAirCheck(RandomSource, float)`.
fn skip_air_check(random: &mut dyn RandomSource, discard_chance_on_air_exposure: f32) -> bool {
    if discard_chance_on_air_exposure <= 0.0 {
        true
    } else if discard_chance_on_air_exposure >= 1.0 {
        false
    } else {
        random.next_float() >= discard_chance_on_air_exposure
    }
}

/// Vanilla's `Feature#isAdjacentToAir(Function<BlockPos, BlockState>, BlockPos)`. A position the
/// level cannot read is not air, as a generation region answers a resident block.
fn is_adjacent_to_air(context: &mut dyn FeatureContext, [x, y, z]: [i32; 3]) -> bool {
    const NEIGHBOURS: [[i32; 3]; 6] = [
        [0, -1, 0],
        [0, 1, 0],
        [0, 0, -1],
        [0, 0, 1],
        [-1, 0, 0],
        [1, 0, 0],
    ];
    NEIGHBOURS.into_iter().any(|offset| {
        context
            .block([x + offset[0], y + offset[1], z + offset[2]])
            .is_some_and(|state| context.is_air(state))
    })
}

/// `Mth.lerp(delta, start, end)`: `start + delta * (end - start)`.
fn lerp(delta: f32, start: f64, end: f64) -> f64 {
    start + f64::from(delta) * (end - start)
}

/// `Mth.floor(double)`: Java's `(int) value`, stepped down when the value fell below it.
fn mth_floor(value: f64) -> i32 {
    let i = value as i32;
    if value < f64::from(i) { i - 1 } else { i }
}

/// `Mth.ceil(float)`: Java's `(int) value`, stepped up when the value rose above it.
fn mth_ceil(value: f32) -> i32 {
    let i = value as i32;
    if value > i as f32 { i + 1 } else { i }
}

#[cfg(test)]
pub(crate) mod test_region {
    //! A feature context over no blocks: reads answer nothing and writes are refused, so a test
    //! can watch a feature's flow and its draws without the game's block registry.

    use mod_api::{
        BiomeKey, BlockKey, BlockMetadata, BlockState, BlockUpdateFlags, DatapackEntry,
        FeatureContext, LegacyRandomSource, RandomSource,
    };

    /// A generation region with no readable blocks and no write admission.
    pub(crate) struct QuietRegion {
        pub(crate) random: LegacyRandomSource,
        /// The height every column answers.
        pub(crate) column_height: Option<i32>,
        /// Whether the region admits writes (`FeatureContext::ensure_can_write`).
        pub(crate) writable: bool,
        /// Every position a write was attempted at.
        pub(crate) writes: Vec<([i32; 3], BlockState)>,
    }

    impl QuietRegion {
        pub(crate) fn new(seed: i64) -> Self {
            Self {
                random: LegacyRandomSource::new(seed),
                column_height: Some(64),
                writable: true,
                writes: Vec::new(),
            }
        }
    }

    impl FeatureContext for QuietRegion {
        fn metadata(&self) -> &dyn BlockMetadata {
            unimplemented!("a feature test resolves no states")
        }
        fn config(&self) -> &DatapackEntry {
            unimplemented!("a feature test has no configured entry")
        }
        fn int_provider(&mut self, _provider: mod_api::IntProviderValue) -> Option<i32> {
            unimplemented!("a feature test samples no config provider")
        }
        fn rule_test(&mut self, _rule: mod_api::RuleTestValue, _pos: [i32; 3]) -> Option<bool> {
            unimplemented!("a feature test tests no config rule")
        }
        fn random(&mut self) -> &mut dyn RandomSource {
            &mut self.random
        }
        fn min_y(&mut self) -> Option<i32> {
            Some(-64)
        }
        fn max_y(&mut self) -> Option<i32> {
            Some(319)
        }
        fn seed(&mut self) -> Option<i64> {
            Some(0)
        }
        fn dimension(&mut self) -> Option<&str> {
            Some("minecraft:overworld")
        }
        fn state(&self, _block: BlockKey) -> BlockState {
            unimplemented!("a feature test resolves no states")
        }
        fn state_with(&self, _block: BlockKey, _properties: &[(&str, &str)]) -> BlockState {
            unimplemented!("a feature test resolves no states")
        }
        fn is_air(&self, _state: BlockState) -> bool {
            false
        }
        fn block(&mut self, _pos: [i32; 3]) -> Option<BlockState> {
            None
        }
        fn block_in_tag(&mut self, _pos: [i32; 3], _tag: mod_api::TagKey) -> Option<bool> {
            None
        }
        fn biome(&mut self, _pos: [i32; 3]) -> Option<BiomeKey> {
            None
        }
        fn ensure_can_write(&mut self, _pos: [i32; 3]) -> bool {
            self.writable
        }
        fn set_block(
            &mut self,
            pos: [i32; 3],
            state: BlockState,
            _flags: BlockUpdateFlags,
        ) -> bool {
            self.writes.push((pos, state));
            true
        }
        fn height(&mut self, _kind: mod_api::HeightmapType, _x: i32, _z: i32) -> Option<i32> {
            self.column_height
        }
        fn block_entity(&mut self, _pos: [i32; 3], _nbt: mod_api::Compound) -> bool {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_region::QuietRegion;
    use super::*;
    use crate::resource::ore::OreType;
    use mod_api::{LegacyRandomSource, RandomSource};

    fn osmium_upper() -> OreVeinType {
        OreType::Osmium.vein(0).expect("osmium has an upper vein")
    }

    fn feature(world: &WorldConfig) -> ResizableOreFeature {
        ResizableOreFeature::new(
            OreFeatureConfig {
                targets: Vec::new(),
                ore_vein: osmium_upper(),
                retrogen: false,
            },
            world,
        )
        .expect("the vein is configured")
    }

    #[test]
    fn decoded_osmium_indices_select_the_matching_vein() {
        // OreType.java:20-23 and ConfigurableHeightProvider.java:42-65.
        let world = WorldConfig::new();
        for (index, count, size, plateau) in [(0, 65, 7, 8), (1, 6, 9, 0), (2, 8, 4, 0)] {
            let entry = DatapackEntry {
                values: vec![
                    (
                        "ore_type".into(),
                        DatapackValue::Record(vec![
                            ("type".into(), DatapackValue::Text("osmium".into())),
                            ("index".into(), DatapackValue::Int(index)),
                        ]),
                    ),
                    ("targets".into(), DatapackValue::List(vec![])),
                ],
            };
            let config = OreFeatureConfig::from_entry(&entry).unwrap();
            let vein = config.ore_vein;
            assert!(!config.retrogen);
            assert_eq!(
                ResizableOreFeature::new(config, &world).unwrap().size(),
                size
            );
            assert_eq!(
                crate::ConfigurableConstantInt::for_vein(vein, &world)
                    .unwrap()
                    .value(),
                count
            );
            assert_eq!(
                world
                    .vein_config(vein)
                    .unwrap()
                    .range
                    .plateau
                    .get_or_default(),
                plateau
            );
        }
    }

    /// `Feature#shouldSkipAirCheck`: 0 always keeps the vein block, 1 always discards it, and both
    /// draw nothing; anything between draws one float. `java.util.Random(42).nextFloat()` is
    /// 0.72756368.
    #[test]
    fn the_air_check_draws_one_float_only_between_the_extremes() {
        let mut random = LegacyRandomSource::new(42);
        assert!(skip_air_check(&mut random, 0.0));
        assert!(!skip_air_check(&mut random, 1.0));
        // The two extremes made no draw, so the first draw is still Java's 0.72756368.
        assert_eq!(random.next_float(), 0.727_563_7_f32);

        let mut random = LegacyRandomSource::new(42);
        assert!(
            skip_air_check(&mut random, 0.5),
            "0.7275 >= 0.5 keeps the block"
        );
        assert!(
            !skip_air_check(&mut random, 0.8),
            "0.0547 < 0.8 discards it"
        );
        assert!(skip_air_check(&mut random, 0.5), "0.6832 >= 0.5 keeps it");
    }

    /// The feature is vanilla's: only `OCEAN_FLOOR` for the retrogen copy, `OCEAN_FLOOR_WG`
    /// otherwise.
    #[test]
    fn the_heightmap_follows_the_retrogen_flag() {
        let world = WorldConfig::new();
        let mut config = OreFeatureConfig {
            targets: Vec::new(),
            ore_vein: osmium_upper(),
            retrogen: false,
        };
        let normal = ResizableOreFeature::new(config.clone(), &world).unwrap();
        assert_eq!(normal.heightmap_type(), HeightmapType::OceanFloorWg);
        config.retrogen = true;
        let retrogen = ResizableOreFeature::new(config, &world).unwrap();
        assert_eq!(retrogen.heightmap_type(), HeightmapType::OceanFloor);
        assert!(retrogen.retrogen());
        // The size and air chance are the vein's configured ones.
        assert_eq!(normal.size(), 7);
        assert_eq!(normal.discard_chance_on_air_exposure(), 0.0);
        let buried = OreType::Uranium.vein(1).unwrap();
        let uranium = ResizableOreFeature::new(
            OreFeatureConfig {
                targets: Vec::new(),
                ore_vein: buried,
                retrogen: false,
            },
            &world,
        )
        .unwrap();
        assert_eq!(uranium.size(), 9);
        assert_eq!(uranium.discard_chance_on_air_exposure(), 0.75);
    }

    /// A column the vein could not reach stops the placement after the direction and the two end
    /// points are drawn, as vanilla's first height probe does.
    #[test]
    fn a_column_below_the_vein_draws_only_the_three_opening_draws() {
        let world = WorldConfig::new();
        let feature = feature(&world);
        let mut region = QuietRegion::new(12345);
        region.column_height = Some(i32::MIN);
        assert!(!feature.place(&mut region, [16, 64, -16]).unwrap());
        assert!(region.writes.is_empty());

        // The same three draws, in the same order, leave the stream where the feature left it.
        let mut chain = LegacyRandomSource::new(12345);
        chain.next_float();
        chain.next_int_bound(3);
        chain.next_int_bound(3);
        assert_eq!(region.random.next_long(), chain.next_long());
    }

    #[test]
    fn an_unavailable_heightmap_refuses_placement() {
        // ResizableOreFeature.place requires the real column height before placing any ore.
        let world = WorldConfig::new();
        let mut region = QuietRegion::new(12345);
        region.column_height = None;
        assert!(feature(&world).place(&mut region, [16, 64, -16]).is_err());
        assert!(region.writes.is_empty());
    }

    /// With a column in reach the vein builds its segments, `size` doubles, and places nothing
    /// because the region answers no blocks.
    #[test]
    fn a_reachable_column_draws_a_double_per_segment() {
        let world = WorldConfig::new();
        let feature = feature(&world);
        let mut region = QuietRegion::new(12345);
        assert!(!feature.place(&mut region, [16, 64, -16]).unwrap());
        assert!(region.writes.is_empty());

        let mut chain = LegacyRandomSource::new(12345);
        chain.next_float();
        chain.next_int_bound(3);
        chain.next_int_bound(3);
        for _ in 0..feature.size() {
            chain.next_double();
        }
        assert_eq!(region.random.next_long(), chain.next_long());
    }

    /// A vein of one block is one segment and cannot branch: a second placement from the same seed
    /// draws the same stream, and the read order is the same for both.
    #[test]
    fn placement_is_deterministic_for_a_seed() {
        let world = WorldConfig::new();
        let feature = feature(&world);
        let mut first = QuietRegion::new(7);
        let mut second = QuietRegion::new(7);
        assert!(!feature.place(&mut first, [0, 0, 0]).unwrap());
        assert!(!feature.place(&mut second, [0, 0, 0]).unwrap());
        assert_eq!(first.random.next_long(), second.random.next_long());
    }
}

impl FeatureType for ResizableOreFeature {
    /// Vanilla's `OreFeature#place` as Mekanism copies it: draw the vein's direction and its two end
    /// points, find a column the vein could occupy, then place its segments
    /// (`ResizableOreFeature#place`).
    fn place(
        &self,
        context: &mut dyn FeatureContext,
        origin: [i32; 3],
    ) -> Result<bool, FeatureError> {
        let size = self.size();
        if size <= 0 {
            return Ok(false);
        }
        let [ox, oy, oz] = origin;
        let dir = context.random().next_float() * std::f32::consts::PI;
        let spread_xy = size as f32 / 8.0;
        let max_radius = mth_ceil((size as f32 / 16.0 * 2.0 + 1.0) / 2.0);
        let sin = java_math::sin(f64::from(dir));
        let cos = java_math::cos(f64::from(dir));
        let spread = f64::from(spread_xy);
        let x0 = f64::from(ox) + sin * spread;
        let x1 = f64::from(ox) - sin * spread;
        let z0 = f64::from(oz) + cos * spread;
        let z1 = f64::from(oz) - cos * spread;
        let spread_y = 2;
        let y0 = f64::from(oy + context.random().next_int_bound(3) - spread_y);
        let y1 = f64::from(oy + context.random().next_int_bound(3) - spread_y);
        let reach = mth_ceil(spread_xy);
        let x_start = ox - reach - max_radius;
        let y_start = oy - spread_y - max_radius;
        let z_start = oz - reach - max_radius;
        let size_xz = 2 * (reach + max_radius);
        let size_y = spread_y * (spread_y + max_radius);
        let heightmap = self.heightmap_type();

        for x_probe in x_start..=x_start + size_xz {
            for z_probe in z_start..=z_start + size_xz {
                let column = context.height(heightmap, x_probe, z_probe).ok_or_else(|| {
                    FeatureError::new(std::io::Error::other(format!(
                        "missing ore heightmap column at {x_probe}, {z_probe}"
                    )))
                })?;
                if y_start <= column {
                    return self.do_place(
                        context, size, x0, x1, z0, z1, y0, y1, x_start, y_start, z_start, size_xz,
                        size_y,
                    );
                }
            }
        }
        Ok(false)
    }
}

#[allow(clippy::too_many_arguments)]
impl ResizableOreFeature {
    /// Vanilla's `OreFeature#doPlace` as Mekanism copies it: the vein's segments, the one that
    /// swallows another kept, then each kept segment's ball of blocks
    /// (`ResizableOreFeature#doPlace`).
    fn do_place(
        &self,
        context: &mut dyn FeatureContext,
        size: i32,
        x0: f64,
        x1: f64,
        z0: f64,
        z1: f64,
        y0: f64,
        y1: f64,
        x_start: i32,
        y_start: i32,
        z_start: i32,
        size_xz: i32,
        size_y: i32,
    ) -> Result<bool, FeatureError> {
        let mut data = vec![0.0f64; size as usize * 4];
        for i in 0..size {
            let step = i as f32 / size as f32;
            let xx = lerp(step, x0, x1);
            let yy = lerp(step, y0, y1);
            let zz = lerp(step, z0, z1);
            let ss = context.random().next_double() * f64::from(size) / 16.0;
            // `Mth.sin(Mth.PI * step)` is vanilla's quantized float sine.
            let mth_sin = mth::sin(f64::from(std::f32::consts::PI * step));
            let radius = (f64::from(mth_sin + 1.0) * ss + 1.0) / 2.0;
            let base = i as usize * 4;
            data[base] = xx;
            data[base + 1] = yy;
            data[base + 2] = zz;
            data[base + 3] = radius;
        }

        // A segment whose ball swallows another's leaves that other one out, as vanilla prunes them.
        for i in 0..size.saturating_sub(1) {
            let i4 = i as usize * 4;
            if data[i4 + 3] > 0.0 {
                for j in (i + 1)..size {
                    let j4 = j as usize * 4;
                    if data[j4 + 3] > 0.0 {
                        let dx = data[i4] - data[j4];
                        let dy = data[i4 + 1] - data[j4 + 1];
                        let dz = data[i4 + 2] - data[j4 + 2];
                        let dr = data[i4 + 3] - data[j4 + 3];
                        if dr * dr > dx * dx + dy * dy + dz * dz {
                            if dr > 0.0 {
                                data[j4 + 3] = -1.0;
                            } else {
                                data[i4 + 3] = -1.0;
                            }
                        }
                    }
                }
            }
        }

        let total = (size_xz as i64) * (size_y as i64) * (size_xz as i64);
        let mut tested = vec![false; total.max(0) as usize];
        let (min_y, max_y) = (context.min_y(), context.max_y());
        let mut placed = 0;

        for i in 0..size as usize {
            let radius = data[i * 4 + 3];
            if radius < 0.0 {
                continue;
            }
            let xx = data[i * 4];
            let yy = data[i * 4 + 1];
            let zz = data[i * 4 + 2];
            let x_min = mth_floor(xx - radius).max(x_start);
            let y_min = mth_floor(yy - radius).max(y_start);
            let z_min = mth_floor(zz - radius).max(z_start);
            let x_max = mth_floor(xx + radius).max(x_min);
            let y_max = mth_floor(yy + radius).max(y_min);
            let z_max = mth_floor(zz + radius).max(z_min);

            for x in x_min..=x_max {
                let xd = (f64::from(x) + 0.5 - xx) / radius;
                if xd * xd >= 1.0 {
                    continue;
                }
                for y in y_min..=y_max {
                    let yd = (f64::from(y) + 0.5 - yy) / radius;
                    if xd * xd + yd * yd >= 1.0 {
                        continue;
                    }
                    if min_y.is_some_and(|min| y < min) || max_y.is_some_and(|max| y > max) {
                        continue;
                    }
                    for z in z_min..=z_max {
                        let zd = (f64::from(z) + 0.5 - zz) / radius;
                        if xd * xd + yd * yd + zd * zd >= 1.0 {
                            continue;
                        }
                        let index = (x - x_start) as i64
                            + (y - y_start) as i64 * i64::from(size_xz)
                            + (z - z_start) as i64 * i64::from(size_xz) * i64::from(size_y);
                        if index < 0 || index >= total {
                            continue;
                        }
                        let index = index as usize;
                        if tested[index] {
                            continue;
                        }
                        tested[index] = true;
                        let pos = [x, y, z];
                        if !context.ensure_can_write(pos) {
                            continue;
                        }
                        for target in &self.targets {
                            if self.can_place_ore(context, target, pos) {
                                context.set_block(pos, target.state, BlockUpdateFlags::NONE);
                                placed += 1;
                                break;
                            }
                        }
                    }
                }
            }
        }
        Ok(placed > 0)
    }
}
