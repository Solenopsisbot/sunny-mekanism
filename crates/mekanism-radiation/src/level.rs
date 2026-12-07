// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A point radiation source and the per-level table of them
//! (`mekanism.common.lib.radiation.RadiationSource`, `RadiationLevelData`,
//! `LevelAndMaxMagnitude`).

use crate::nbt::{block_pos_tag, double_tag, read_block_pos, tag_as_f64};
use crate::util::compute_exposure;
use mekanism_api::radiation::{BASELINE_RADIATION, MIN_RADIATION_MAGNITUDE, RadiationSource};
use mekanism_api::serialization_constants::{POS, RADIATION};
use mekanism_config::MekanismConfig;
use mekanism_helpers::collection::IndexedCuboidMap;
use mod_api::{BlockPos, ChunkPos, Compound, JavaString, Tag};

/// Where a source is anchored in a chunk index
/// (`RadiationLevelData.MAX_BLOCK_RANGE`: `chunkCheckRadius * 16`).
pub fn configured_block_range() -> i32 {
    MekanismConfig::general().radiation_chunk_check_radius.get() * 16
}

/// A point of the level that emits radiation, in Sv/h (`RadiationSource`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RadiationSourceData {
    position: BlockPos,
    /// In Sv/h.
    magnitude: f64,
}

impl RadiationSourceData {
    /// A source at `position` emitting `magnitude` Sv/h (`new RadiationSource(BlockPos, double)`).
    pub const fn new(position: BlockPos, magnitude: f64) -> Self {
        Self {
            position,
            magnitude,
        }
    }

    /// Block position of this source (`RadiationSource#getPosition`).
    pub const fn position(&self) -> BlockPos {
        self.position
    }

    /// Radiation level in Sv/h (`RadiationSource#getMagnitude`).
    pub const fn magnitude(&self) -> f64 {
        self.magnitude
    }

    /// Adds `magnitude` Sv/h to this source (`RadiationSource#radiate`).
    pub fn radiate(&mut self, magnitude: f64) {
        self.magnitude += magnitude;
    }

    /// One decay step with the configured rate and threshold
    /// (`RadiationSource#decay`); `true` once the source is faint enough to drop.
    pub fn decay_step(&mut self) -> bool {
        self.decay_with(
            MekanismConfig::general().radiation_source_decay_rate.get(),
            MIN_RADIATION_MAGNITUDE,
        )
    }

    /// [`Self::decay_step`] against explicit constants, so a test need not touch the config.
    pub fn decay_with(&mut self, decay_rate: f64, min_magnitude: f64) -> bool {
        self.magnitude *= decay_rate;
        self.magnitude < min_magnitude
    }

    /// `RadiationSource.CODEC`'s value: `{pos: [x, y, z], radiation: <double>}`.
    pub fn encode(&self) -> Tag {
        Tag::compound([
            (POS, block_pos_tag(self.position)),
            (RADIATION, double_tag(self.magnitude)),
        ])
    }

    /// Reads [`Self::encode`]'s value.
    pub fn decode(tag: &Tag) -> Option<Self> {
        let position = read_block_pos(tag.get(POS)?)?;
        let magnitude = tag_as_f64(tag.get(RADIATION)?)?;
        Some(Self::new(position, magnitude))
    }
}

impl RadiationSource for RadiationSourceData {
    fn position(&self) -> BlockPos {
        self.position
    }

    fn magnitude(&self) -> f64 {
        self.magnitude
    }

    fn radiate(&mut self, magnitude: f64) {
        RadiationSourceData::radiate(self, magnitude);
    }

    fn decay(&mut self) -> bool {
        self.decay_step()
    }
}

/// The ambient level and the strongest source covering a position
/// (`mekanism.common.lib.radiation.LevelAndMaxMagnitude`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelAndMaxMagnitude {
    /// Ambient radiation in Sv/h, baseline included.
    pub level: f64,
    /// The strongest single source's magnitude covering the position, Sv/h.
    pub max_magnitude: f64,
}

impl LevelAndMaxMagnitude {
    /// The world's baseline, what an empty level reads (`LevelAndMaxMagnitude.BASELINE`).
    pub const BASELINE: Self = Self {
        level: BASELINE_RADIATION,
        max_magnitude: BASELINE_RADIATION,
    };
}

/// A level's radiation sources and what they add up to at a position
/// (`mekanism.common.lib.radiation.RadiationLevelData`).
#[derive(Clone, Debug, Default)]
pub struct LevelRadiationData {
    sources: IndexedCuboidMap<RadiationSourceData>,
}

impl LevelRadiationData {
    /// An empty table (`new RadiationLevelData`).
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the table holds no sources (`RadiationLevelData#isEmpty`).
    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    /// The ambient level and strongest magnitude at `pos` (`getRadiationLevelAndMaxMagnitude`).
    pub fn level_and_max_magnitude(&self, pos: BlockPos) -> LevelAndMaxMagnitude {
        if self.is_empty() {
            return LevelAndMaxMagnitude::BASELINE;
        }
        let mut level = BASELINE_RADIATION;
        let mut max_magnitude = level;
        for source in self.sources.find(pos) {
            level += compute_exposure(source, pos);
            max_magnitude = max_magnitude.max(source.magnitude());
        }
        if level <= LevelAndMaxMagnitude::BASELINE.level
            && max_magnitude <= LevelAndMaxMagnitude::BASELINE.max_magnitude
        {
            return LevelAndMaxMagnitude::BASELINE;
        }
        LevelAndMaxMagnitude {
            level,
            max_magnitude,
        }
    }

    /// Adds `magnitude` Sv/h at `pos`, joining an existing source there
    /// (`RadiationLevelData#radiate`); `block_range` is how far the source covers.
    ///
    /// `block_range` is [`configured_block_range`] in the game and an explicit value in tests.
    pub fn radiate(&mut self, pos: BlockPos, magnitude: f64, block_range: i32) {
        match self.sources.find_first_at(pos) {
            Some(source) => {
                let mut updated = *source;
                updated.radiate(magnitude);
                self.add_new(updated, pos, block_range);
            }
            None => self.add_new(RadiationSourceData::new(pos, magnitude), pos, block_range),
        }
    }

    fn add_new(&mut self, source: RadiationSourceData, centre: BlockPos, block_range: i32) {
        if self.sources.track(source, centre, block_range).is_err() {
            // `IndexedCuboidMap::track` centres the box on the value's own position, so this
            // cannot happen; a source that somehow failed to index is dropped rather than kept
            // half-tracked.
            debug_assert!(false, "a box centred on its own position always tracks");
        }
    }

    /// Drops every source centred in chunk `(chunk_x, chunk_z)`, answering whether one went
    /// (`RadiationLevelData#removeRadiationSources`).
    pub fn remove_radiation_sources(&mut self, chunk_x: i32, chunk_z: i32) -> bool {
        if self.is_empty() {
            return false;
        }
        let to_remove: Vec<RadiationSourceData> = self
            .sources
            .all_centered_in_chunk(ChunkPos::new(chunk_x, chunk_z))
            .copied()
            .collect();
        for source in &to_remove {
            self.sources.remove(source);
        }
        !to_remove.is_empty()
    }

    /// Drops the source at `pos`, answering whether one was there
    /// (`RadiationLevelData#removeRadiationSource`).
    pub fn remove_radiation_source(&mut self, pos: BlockPos) -> bool {
        self.sources.remove_at(pos)
    }

    /// One decay step for every source, dropping the faint ones (`RadiationLevelData#decay`).
    ///
    /// `IndexedCuboidMap` lends no mutable iteration, so the table is rebuilt from the decayed
    /// survivors: one allocation pass over the sources a level has, on each decay tick (once a
    /// second at most), which is the price of keeping the credited order `removeIf` has in Java
    /// without changing the helpers crate.
    pub fn decay(&mut self) {
        if self.is_empty() {
            return;
        }
        let block_range = configured_block_range();
        let mut survivors = Vec::new();
        for source in self.sources.values() {
            let mut decayed = *source;
            if !decayed.decay_step() {
                survivors.push(decayed);
            }
        }
        self.sources.clear();
        for source in survivors {
            let centre = source.position();
            self.add_new(source, centre, block_range);
        }
    }

    /// Drops every source (`RadiationLevelData#clearAll`).
    pub fn clear(&mut self) {
        self.sources.clear();
    }

    /// Every source centred in chunk `(chunk_x, chunk_z)`
    /// (`RadiationLevelData#getSources`).
    pub fn sources_in_chunk(&self, chunk_x: i32, chunk_z: i32) -> Vec<RadiationSourceData> {
        self.sources
            .all_centered_in_chunk(ChunkPos::new(chunk_x, chunk_z))
            .copied()
            .collect()
    }

    /// Every source in the table, in no particular order.
    pub fn sources(&self) -> impl Iterator<Item = &RadiationSourceData> {
        self.sources.values()
    }

    /// `RadiationLevelData#serialize`: `{radiation: [{pos, radiation}, ...]}`, written only when
    /// the table has a source.
    pub fn encode(&self) -> Option<Compound> {
        if self.is_empty() {
            return None;
        }
        let list = self
            .sources
            .values()
            .map(RadiationSourceData::encode)
            .collect::<Vec<_>>();
        Some(Compound::from([(
            JavaString::from(RADIATION),
            Tag::List(list),
        )]))
    }

    /// `RadiationLevelData#deserialize`, reading the sources back into a fresh table.
    pub fn decode(compound: &Compound, block_range: i32) -> Self {
        let mut data = Self::new();
        for entry in crate::nbt::read_list(compound, RADIATION) {
            if let Some(source) = RadiationSourceData::decode(entry) {
                let centre = source.position();
                data.add_new(source, centre, block_range);
            }
        }
        data
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 0.9995;

    fn near(actual: f64, expected: f64) {
        assert_eq!(actual, expected, "{actual} != {expected}");
    }

    #[test]
    fn a_source_decays_by_the_configured_rate_and_drops_below_the_minimum() {
        let mut source = RadiationSourceData::new(BlockPos::new(1, 2, 3), 1.0);
        // One step multiplies by 0.9995 (general.radiation.decay_rate.source's default).
        assert!(!source.decay_with(RATE, MIN_RADIATION_MAGNITUDE));
        near(source.magnitude(), 0.9995);
        assert!(!source.decay_with(RATE, MIN_RADIATION_MAGNITUDE));
        near(source.magnitude(), 0.9995 * 0.9995);

        // 1 Sv/h needs 23,021 multiplications to reach 10 uSv/h: the smallest k with
        // 0.9995^k < 1e-5, so 23,020 steps report "still radiating" and the next one drops it.
        let expected_multiplications = (MIN_RADIATION_MAGNITUDE.ln() / RATE.ln()).ceil() as u64;
        assert_eq!(expected_multiplications, 23_021);
        let mut source = RadiationSourceData::new(BlockPos::new(0, 0, 0), 1.0);
        let mut kept = 0;
        while !source.decay_with(RATE, MIN_RADIATION_MAGNITUDE) {
            kept += 1;
        }
        assert_eq!(kept, expected_multiplications - 1);
        assert!(source.magnitude() < MIN_RADIATION_MAGNITUDE);
        assert!(source.magnitude() >= MIN_RADIATION_MAGNITUDE * RATE);
    }

    #[test]
    fn a_source_saves_as_mekanisms_pair_of_fields() {
        let source = RadiationSourceData::new(BlockPos::new(-7, 64, 300), 0.25);
        let encoded = source.encode();
        let Tag::Compound(compound) = &encoded else {
            panic!("a source encodes as a compound");
        };
        assert_eq!(
            compound.get(&JavaString::from(POS)),
            Some(&Tag::IntArray(vec![-7, 64, 300]))
        );
        assert_eq!(
            compound.get(&JavaString::from(RADIATION)),
            Some(&Tag::Double(0.25f64.to_bits()))
        );
        assert_eq!(RadiationSourceData::decode(&encoded), Some(source));
    }

    #[test]
    fn radiating_at_the_same_position_joins_the_existing_source() {
        let mut data = LevelRadiationData::new();
        let pos = BlockPos::new(4, 70, 4);
        data.radiate(pos, 0.5, 80);
        data.radiate(pos, 0.25, 80);
        assert_eq!(data.sources().count(), 1, "one source, not two");
        near(data.sources().next().unwrap().magnitude(), 0.75);
        assert!(data.remove_radiation_source(pos));
        assert!(data.is_empty());
        assert!(!data.remove_radiation_source(pos));
    }

    #[test]
    fn exposure_falls_off_with_the_square_of_the_distance() {
        let mut data = LevelRadiationData::new();
        let origin = BlockPos::new(0, 64, 0);
        data.radiate(origin, 100.0, 80);
        // `Math.max(1, distSqr)`: at the source itself the divisor is 1, so 100 Sv/h.
        near(
            data.level_and_max_magnitude(origin).level,
            100.0 + BASELINE_RADIATION,
        );
        // Two blocks away: 100 / 4.
        near(
            data.level_and_max_magnitude(origin.offset(2, 0, 0)).level,
            25.0 + BASELINE_RADIATION,
        );
        // Three by four: 25 blocks squared, 100 / 25.
        near(
            data.level_and_max_magnitude(origin.offset(3, 4, 0)).level,
            4.0 + BASELINE_RADIATION,
        );
        let at_four = data.level_and_max_magnitude(origin.offset(4, 0, 0));
        near(at_four.level, 6.25 + BASELINE_RADIATION);
        near(at_four.max_magnitude, 100.0);
        assert_eq!(
            data.level_and_max_magnitude(origin.offset(81, 0, 0)),
            LevelAndMaxMagnitude::BASELINE,
            "a source covers chunkCheckRadius * 16 blocks"
        );
    }

    #[test]
    fn the_strongest_source_wins_the_max_magnitude() {
        let mut data = LevelRadiationData::new();
        let at = BlockPos::new(0, 64, 0);
        // Two sources one block either side of `at`: 25 Sv/h and 9 Sv/h at distance 1 each.
        data.radiate(BlockPos::new(-1, 64, 0), 25.0, 80);
        data.radiate(BlockPos::new(1, 64, 0), 9.0, 80);
        let read = data.level_and_max_magnitude(at);
        // The maximum is order-free, so it is the one exact reading of a table with two sources.
        near(read.max_magnitude, 25.0);
        // The level is the baseline plus both exposures. Their sum order is the table's own hash
        // order — arbitrary, and one bit apart between orders — so this reads as a range, exactly
        // as Mekanism's own `HashMap`-backed `IndexedCuboidMap` sums it.
        let excess = read.level - 34.0;
        assert!(
            excess > 0.0 && excess < 2.0 * BASELINE_RADIATION,
            "both sources add their Sv/h on top of the baseline, got {excess}"
        );
    }

    #[test]
    fn an_empty_table_reads_the_baseline_and_saves_nothing() {
        let data = LevelRadiationData::new();
        assert_eq!(
            data.level_and_max_magnitude(BlockPos::new(0, 0, 0)),
            LevelAndMaxMagnitude::BASELINE
        );
        assert_eq!(data.encode(), None);
    }

    #[test]
    fn sources_save_and_load_as_a_list_under_the_radiation_key() {
        let mut data = LevelRadiationData::new();
        let near_source = BlockPos::new(1, 70, 2);
        let far_source = BlockPos::new(-40, 70, 5);
        data.radiate(near_source, 0.5, 80);
        data.radiate(far_source, 2.0, 80);
        let compound = data.encode().expect("a non-empty table saves");
        assert_eq!(crate::nbt::read_list(&compound, RADIATION).len(), 2);

        let mut loaded = LevelRadiationData::decode(&compound, 80);
        // A round trip keeps every source's position and magnitude. The table's iteration order
        // is its own (a hash map's), so compare sorted, not in visit order.
        let mut saved: Vec<(BlockPos, f64)> = loaded
            .sources()
            .map(|source| (source.position(), source.magnitude()))
            .collect();
        saved.sort_by_key(|(pos, _)| (pos.x, pos.y, pos.z));
        assert_eq!(saved, vec![(far_source, 2.0), (near_source, 0.5)]);

        // With one source left, the level at its own block is the baseline plus that source's
        // magnitude and nothing else: `level = baseline; level += magnitude`, in that order.
        assert!(
            loaded.remove_radiation_sources(far_source.x >> 4, far_source.z >> 4),
            "the far source is centred in its own chunk"
        );
        assert_eq!(loaded.sources().count(), 1);
        near(
            loaded.level_and_max_magnitude(near_source).level,
            BASELINE_RADIATION + 0.5,
        );
    }

    #[test]
    fn removal_by_chunk_only_takes_sources_centred_there() {
        let mut data = LevelRadiationData::new();
        let in_chunk = BlockPos::new(17, 64, 33); // chunk (1, 2)
        let other_chunk = BlockPos::new(35, 64, 33); // chunk (2, 2)
        data.radiate(in_chunk, 1.0, 80);
        data.radiate(other_chunk, 1.0, 80);
        assert_eq!(
            data.sources_in_chunk(1, 2),
            vec![RadiationSourceData::new(in_chunk, 1.0)]
        );
        assert!(data.remove_radiation_sources(1, 2));
        assert_eq!(data.sources().count(), 1);
        assert!(!data.remove_radiation_sources(1, 2));
        assert_eq!(data.sources_in_chunk(2, 2).len(), 1);
    }

    #[test]
    fn a_decay_step_drops_only_the_sources_under_the_floor() {
        let mut data = LevelRadiationData::new();
        data.radiate(BlockPos::new(0, 64, 0), 1.0, 80);
        // Just over the 10 uSv/h floor: one step of 0.9995 leaves 9.999e-6, under it.
        data.radiate(BlockPos::new(8, 64, 8), 0.000_010_004, 80);
        data.decay();
        assert_eq!(data.sources().count(), 1, "the faint source dropped");
        near(data.sources().next().unwrap().magnitude(), 0.9995);
    }
}
