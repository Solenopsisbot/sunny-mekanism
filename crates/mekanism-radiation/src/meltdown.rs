// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A meltdown burning its way out of a broken fission reactor
//! (`mekanism.common.lib.radiation.Meltdown`, `MeltdownLevelData`, `VoxelCuboid`'s saved form).

use crate::nbt::{
    block_pos_tag, bool_tag, double_tag, int_tag, non_negative_int, read_block_pos, tag_as_bool,
    tag_as_f64,
};
use mekanism_api::serialization_constants::{
    AGE, CHANCE, EXPLODED, INVENTORY_ID, MAGNITUDE, MAX, MIN, RADIUS, VALUE,
};
use mod_api::{
    BlockPos, Compound, ExplosionInteraction, ExplosionSettings, JavaString, LegacyRandomSource,
    LevelRef, ServerHost, Tag,
};

/// Half a second of ticks, one of the two divisors of a meltdown's explosion chance
/// (`MekanismUtils.TICKS_PER_HALF_SECOND`).
pub const TICKS_PER_HALF_SECOND: i32 = 10;

/// How long a meltdown keeps going, in ticks (`Meltdown.DURATION`: five seconds).
pub const MELTDOWN_DURATION: i32 = 5 * 20;

/// An inclusive box of blocks, as a meltdown's multiblock saves it
/// (`mekanism.common.lib.math.voxel.VoxelCuboid`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoxelCuboid {
    min: BlockPos,
    max: BlockPos,
}

impl VoxelCuboid {
    /// A box from `min` to `max`, both inclusive (`new VoxelCuboid(BlockPos, BlockPos)`).
    pub const fn new(min: BlockPos, max: BlockPos) -> Self {
        Self { min, max }
    }

    /// The lowest corner (`VoxelCuboid#getMinPos`).
    pub const fn min_pos(&self) -> BlockPos {
        self.min
    }

    /// The highest corner (`VoxelCuboid#getMaxPos`).
    pub const fn max_pos(&self) -> BlockPos {
        self.max
    }

    /// Size along X (`VoxelCuboid#length`).
    pub const fn length(&self) -> i32 {
        self.max.x - self.min.x + 1
    }

    /// Size along Z (`VoxelCuboid#width`).
    pub const fn width(&self) -> i32 {
        self.max.z - self.min.z + 1
    }

    /// Size along Y (`VoxelCuboid#height`).
    pub const fn height(&self) -> i32 {
        self.max.y - self.min.y + 1
    }

    /// Whether `pos` is in the box.
    pub const fn contains(&self, pos: BlockPos) -> bool {
        pos.x >= self.min.x
            && pos.x <= self.max.x
            && pos.y >= self.min.y
            && pos.y <= self.max.y
            && pos.z >= self.min.z
            && pos.z <= self.max.z
    }

    /// Whether `pos` is on the box's surface (`CuboidRelative.WALLS`).
    pub const fn is_wall(&self, pos: BlockPos) -> bool {
        self.contains(pos)
            && (pos.x == self.min.x
                || pos.x == self.max.x
                || pos.y == self.min.y
                || pos.y == self.max.y
                || pos.z == self.min.z
                || pos.z == self.max.z)
    }

    /// The point of the box's surface closest to `centre` on each axis
    /// (`Meltdown.MeltdownExplosion#getCloserWall`): a blast is always guaranteed to blow one wall
    /// block out of the multiblock.
    pub fn closer_wall(&self, centre: [f64; 3]) -> BlockPos {
        let pick = |value: f64, min: i32, max: i32| {
            if (value - f64::from(min)).abs() <= (f64::from(max) - value).abs() {
                min
            } else {
                max
            }
        };
        BlockPos::new(
            pick(centre[0], self.min.x, self.max.x),
            pick(centre[1], self.min.y, self.max.y),
            pick(centre[2], self.min.z, self.max.z),
        )
    }

    /// `VoxelCuboid.MAP_CODEC`'s value: `{min: [x, y, z], max: [x, y, z]}`.
    pub fn encode(&self) -> [(String, Tag); 2] {
        [
            (MIN.to_owned(), block_pos_tag(self.min)),
            (MAX.to_owned(), block_pos_tag(self.max)),
        ]
    }

    /// Reads [`Self::encode`]'s value.
    pub fn decode(compound: &Compound) -> Option<Self> {
        let min = read_block_pos(compound.get(&JavaString::from(MIN))?)?;
        let max = read_block_pos(compound.get(&JavaString::from(MAX))?)?;
        Some(Self::new(min, max))
    }
}

/// A meltdown in progress (`mekanism.common.lib.radiation.Meltdown`).
///
/// The bounds, magnitude, chance and radius are the multiblock's; the age and wall flag are what
/// the save keeps so a restart continues instead of restarting the blast.
#[derive(Clone, Debug, PartialEq)]
pub struct Meltdown {
    bounds: VoxelCuboid,
    magnitude: f64,
    chance: f64,
    radius: f32,
    multiblock_id: u128,
    ticks_existed: i32,
    wall_exploded: bool,
}

impl Meltdown {
    /// A meltdown that has just started (`new Meltdown(cuboid, magnitude, chance, radius, id)`).
    pub fn new(
        bounds: VoxelCuboid,
        magnitude: f64,
        chance: f64,
        radius: f32,
        multiblock_id: u128,
    ) -> Self {
        Self {
            bounds,
            magnitude,
            chance,
            radius,
            multiblock_id,
            ticks_existed: 0,
            wall_exploded: false,
        }
    }

    /// The multiblock this meltdown is burning out of.
    pub const fn bounds(&self) -> VoxelCuboid {
        self.bounds
    }

    /// The multiblock's reactor magnitude (`Meltdown#magnitude`), which scales the blast chance.
    pub const fn magnitude(&self) -> f64 {
        self.magnitude
    }

    /// The multiblock's chances of exploding each half second (`Meltdown#chance`).
    pub const fn chance(&self) -> f64 {
        self.chance
    }

    /// Each blast's radius (`Meltdown#radius`).
    pub const fn radius(&self) -> f32 {
        self.radius
    }

    /// The multiblock that caused this meltdown (`Meltdown#multiblockID`).
    pub const fn multiblock_id(&self) -> u128 {
        self.multiblock_id
    }

    /// How long this meltdown has burned (`Meltdown#ticksExisted`).
    pub const fn ticks_existed(&self) -> i32 {
        self.ticks_existed
    }

    /// Whether a wall block has been blown out yet, so the next blast must take one
    /// (`Meltdown#damageCalculator.wallExploded`).
    pub const fn wall_exploded(&self) -> bool {
        self.wall_exploded
    }

    /// Marks a wall block as blown, for a multiblock package that blasts one itself.
    pub const fn set_wall_exploded(&mut self) {
        self.wall_exploded = true;
    }

    /// One tick of the meltdown, answering whether it is over (`Meltdown#update`).
    ///
    /// Every tenth tick one explosion is rolled, at a random block of the multiblock, and
    /// [`self`](Self) is done once a corner's chunk is unloaded or five seconds have passed.
    pub fn update(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        rand: &mut impl MeltdownRandom,
        explode: impl FnOnce(&mut dyn ServerHost, LevelRef, [f64; 3], f32, bool),
    ) -> bool {
        self.ticks_existed = self.ticks_existed.wrapping_add(1);
        let [min, max] = [self.bounds.min, self.bounds.max];
        let burst = rand.next_int().wrapping_rem(TICKS_PER_HALF_SECOND) == 0
            && rand.next_double() < self.magnitude * self.chance;
        if burst {
            let x = rand.next_int_between_inclusive(min.x, max.x);
            let y = rand.next_int_between_inclusive(min.y, max.y);
            let z = rand.next_int_between_inclusive(min.z, max.z);
            let centre = [f64::from(x) + 0.5, f64::from(y) + 0.5, f64::from(z) + 0.5];
            explode(host, level, centre, self.radius, true);
        }

        if !level.is_loaded(host, [min.x, min.y, min.z])
            || !level.is_loaded(host, [max.x, max.y, max.z])
        {
            return true;
        }
        self.ticks_existed >= MELTDOWN_DURATION
    }

    /// `Meltdown.CODEC`'s value.
    pub fn encode(&self) -> Tag {
        let mut entries: Vec<(JavaString, Tag)> = self
            .bounds
            .encode()
            .into_iter()
            .map(|(key, tag)| (JavaString::from(key.as_str()), tag))
            .collect();
        entries.push((JavaString::from(MAGNITUDE), double_tag(self.magnitude)));
        entries.push((JavaString::from(CHANCE), double_tag(self.chance)));
        entries.push((JavaString::from(RADIUS), Tag::Float(self.radius.to_bits())));
        entries.push((JavaString::from(INVENTORY_ID), uuid_tag(self.multiblock_id)));
        entries.push((JavaString::from(AGE), int_tag(self.ticks_existed)));
        entries.push((JavaString::from(EXPLODED), bool_tag(self.wall_exploded)));
        Tag::Compound(Compound::from_iter(entries))
    }

    /// Reads [`Self::encode`]'s value.
    pub fn decode(tag: &Tag) -> Option<Self> {
        let Tag::Compound(compound) = tag else {
            return None;
        };
        Some(Self {
            bounds: VoxelCuboid::decode(compound)?,
            magnitude: tag_as_f64(compound.get(&JavaString::from(MAGNITUDE))?)?,
            chance: tag_as_f64(compound.get(&JavaString::from(CHANCE))?)?,
            radius: match compound.get(&JavaString::from(RADIUS))? {
                Tag::Float(bits) => f32::from_bits(*bits),
                other => tag_as_f64(other)? as f32,
            },
            multiblock_id: read_uuid(compound.get(&JavaString::from(INVENTORY_ID))?)?,
            ticks_existed: non_negative_int(compound.get(&JavaString::from(AGE))?)?,
            wall_exploded: match compound.get(&JavaString::from(EXPLODED)) {
                Some(tag) => tag_as_bool(tag)?,
                None => false,
            },
        })
    }
}

/// `UUIDUtil.CODEC`: four ints, most significant first.
pub fn uuid_tag(uuid: u128) -> Tag {
    let hi = (uuid >> 64) as u64;
    let lo = uuid as u64;
    Tag::IntArray(vec![
        (hi >> 32) as i32,
        hi as i32,
        (lo >> 32) as i32,
        lo as i32,
    ])
}

/// Reads [`uuid_tag`]'s value.
pub fn read_uuid(tag: &Tag) -> Option<u128> {
    let Tag::IntArray(values) = tag else {
        return None;
    };
    let &[a, b, c, d] = values.as_slice() else {
        return None;
    };
    let hi = ((a as u32 as u64) << 32) | (b as u32 as u64);
    let lo = ((c as u32 as u64) << 32) | (d as u32 as u64);
    Some((u128::from(hi) << 64) | u128::from(lo))
}

/// The draws a meltdown makes, so a test can drive it without a world.
pub trait MeltdownRandom {
    /// `RandomSource#nextInt()`.
    fn next_int(&mut self) -> i32;
    /// `RandomSource#nextDouble()`.
    fn next_double(&mut self) -> f64;
    /// `Mth.nextInt(random, min, max)`.
    fn next_int_between_inclusive(&mut self, min: i32, max: i32) -> i32;
}

impl MeltdownRandom for LegacyRandomSource {
    fn next_int(&mut self) -> i32 {
        mod_api::RandomSource::next_int(self)
    }

    fn next_double(&mut self) -> f64 {
        mod_api::RandomSource::next_double(self)
    }

    fn next_int_between_inclusive(&mut self, min: i32, max: i32) -> i32 {
        mod_api::RandomSource::next_int_between_inclusive(self, min, max)
    }
}

/// The meltdowns a level is running (`mekanism.common.lib.radiation.MeltdownLevelData`).
#[derive(Clone, Debug, Default)]
pub struct MeltdownLevelData {
    meltdowns: Vec<Meltdown>,
}

impl MeltdownLevelData {
    /// An empty set of meltdowns.
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a meltdown (`MeltdownLevelData#createMeltdown`).
    pub fn create_meltdown(&mut self, meltdown: Meltdown) {
        self.meltdowns.push(meltdown);
    }

    /// The meltdowns running now.
    pub fn meltdowns(&self) -> &[Meltdown] {
        &self.meltdowns
    }

    /// Whether no meltdown is running.
    pub fn is_empty(&self) -> bool {
        self.meltdowns.is_empty()
    }

    /// Ticks every meltdown, dropping the finished ones (`MeltdownLevelData#tick`).
    pub fn tick(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        rand: &mut impl MeltdownRandom,
    ) {
        if self.meltdowns.is_empty() {
            return;
        }
        let mut index = 0;
        while index < self.meltdowns.len() {
            let finished = self.meltdowns[index].update(host, level, rand, explode_once);
            if finished {
                self.meltdowns.remove(index);
            } else {
                index += 1;
            }
        }
    }

    /// `MeltdownLevelData#serialize`: a `value` list of meltdowns, written only when one runs.
    pub fn encode(&self) -> Option<Compound> {
        if self.meltdowns.is_empty() {
            return None;
        }
        Some(Compound::from([(
            JavaString::from(VALUE),
            Tag::List(self.meltdowns.iter().map(Meltdown::encode).collect()),
        )]))
    }

    /// `MeltdownLevelData#deserialize`.
    pub fn decode(compound: &Compound) -> Self {
        let mut data = Self::new();
        for tag in crate::nbt::read_list(compound, VALUE) {
            if let Some(meltdown) = Meltdown::decode(tag) {
                data.create_meltdown(meltdown);
            }
        }
        data
    }
}

/// The explosion a meltdown's tick asks for: vanilla's blast with the default calculator.
///
/// Mekanism restricts the blast to the multiblock's own blocks and guarantees one wall goes; the
/// API's `ExplosionCalculator` cannot express that yet, so the blast is a plain one and the
/// remainder is recorded in `docs/gaps/port-b4.md`.
pub fn explode_once(
    host: &mut dyn ServerHost,
    level: LevelRef,
    centre: [f64; 3],
    radius: f32,
    fire: bool,
) {
    if let Err(error) = level.explode(
        host,
        None,
        centre,
        radius,
        fire,
        ExplosionInteraction::Block,
        ExplosionSettings::default(),
    ) {
        log::error!("meltdown explosion at {centre:?}: {error:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cuboid_knows_its_walls_and_its_closest_corner() {
        let cuboid = VoxelCuboid::new(BlockPos::new(0, 0, 0), BlockPos::new(4, 3, 9));
        assert_eq!(
            (cuboid.length(), cuboid.height(), cuboid.width()),
            (5, 4, 10)
        );
        assert!(cuboid.contains(BlockPos::new(2, 1, 4)));
        assert!(cuboid.is_wall(BlockPos::new(0, 1, 4)));
        assert!(cuboid.is_wall(BlockPos::new(2, 3, 4)));
        assert!(!cuboid.is_wall(BlockPos::new(2, 1, 4)));
        assert!(!cuboid.contains(BlockPos::new(5, 1, 4)));
        // The blast at the centre picks the corner it is nearest on each axis; a tie takes the
        // low one.
        assert_eq!(cuboid.closer_wall([2.0, 1.5, 4.0]), BlockPos::new(0, 0, 0));
        assert_eq!(cuboid.closer_wall([4.2, 2.9, 9.1]), BlockPos::new(4, 3, 9));
    }

    #[test]
    fn a_meltdown_saves_every_field_mekanism_writes() {
        let meltdown = Meltdown::new(
            VoxelCuboid::new(BlockPos::new(-1, 60, 4), BlockPos::new(6, 66, 11)),
            1.5,
            0.25,
            4.5,
            0x1234_5678_9abc_def0_1122_3344_5566_7788,
        );
        let encoded = meltdown.encode();
        let decoded = Meltdown::decode(&encoded).expect("round trip");
        assert_eq!(decoded, meltdown);
        let Tag::Compound(compound) = &encoded else {
            panic!("a meltdown encodes as a compound");
        };
        // The flattened `VoxelCuboid.MAP_CODEC` puts `min` and `max` beside the rest.
        assert!(compound.get(&JavaString::from("min")).is_some());
        assert!(compound.get(&JavaString::from("max")).is_some());
        assert!(compound.get(&JavaString::from("magnitude")).is_some());
        assert!(compound.get(&JavaString::from("chance")).is_some());
        assert!(compound.get(&JavaString::from("radius")).is_some());
        assert!(compound.get(&JavaString::from("inventory_id")).is_some());
        assert!(compound.get(&JavaString::from("age")).is_some());
        // Meltdown.java:49-50 requires a nonnegative age and validates a supplied wall flag.
        for (field, value) in [(AGE, Tag::Int(-1)), (EXPLODED, Tag::String("bad".into()))] {
            let mut invalid = compound.clone();
            invalid.insert(field.into(), value);
            assert!(Meltdown::decode(&Tag::Compound(invalid)).is_none());
        }
        assert!(compound.get(&JavaString::from("exploded")).is_some());
    }

    #[test]
    fn uuids_round_trip_through_four_ints() {
        let uuid = 0xffff_0000_1111_2222_3333_4444_5555_6666;
        assert_eq!(read_uuid(&uuid_tag(uuid)), Some(uuid));
        assert_eq!(uuid_tag(0), Tag::IntArray(vec![0, 0, 0, 0]));
    }

    #[test]
    fn the_meltdown_list_saves_under_the_value_key() {
        let mut data = MeltdownLevelData::new();
        assert_eq!(data.encode(), None);
        data.create_meltdown(Meltdown::new(
            VoxelCuboid::new(BlockPos::new(0, 0, 0), BlockPos::new(0, 0, 0)),
            1.0,
            1.0,
            1.0,
            7,
        ));
        let compound = data.encode().expect("one meltdown saves");
        let loaded = MeltdownLevelData::decode(&compound);
        assert_eq!(loaded.meltdowns().len(), 1);
        assert_eq!(loaded.meltdowns()[0].multiblock_id(), 7);
    }
}
