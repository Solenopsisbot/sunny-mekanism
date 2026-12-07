// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `BlockPos.CODEC` on `NbtOps`, the one implementation the multiblock framework's save format and
//! the radiation save formats share.
//!
//! `BlockPos.CODEC` is `Codec.INT_STREAM` (`BlockPos.class`'s static initialiser): its write goes
//! through `DynamicOps.createIntList`, which `NbtOps.createIntList` turns into an `IntArrayTag`, and
//! its read goes through `NbtOps.getIntStream`, which takes an int array, a list of numbers or a
//! long array. The compound branch is not vanilla's: it reads the `{x, y, z}` form older Mekanism
//! data wrote, so a world saved by the Java mod still loads.

use mod_api::{BlockPos, Compound, JavaString, Tag};

/// A `BlockPos` as `BlockPos.CODEC` writes it on `NbtOps`: an int array of `[x, y, z]`.
pub fn block_pos_tag(pos: BlockPos) -> Tag {
    Tag::IntArray(vec![pos.x, pos.y, pos.z])
}

/// A [`block_pos_tag`]: an int array, a list of three numbers, a long array of three, or the older
/// `{x, y, z}` compound.
pub fn read_block_pos(tag: &Tag) -> Option<BlockPos> {
    let [x, y, z] = match tag {
        Tag::IntArray(values) => <[i32; 3]>::try_from(values.as_slice()).ok()?,
        Tag::List(values) => {
            if values.len() != 3 {
                return None;
            }
            let mut out = [0i32; 3];
            for (slot, value) in out.iter_mut().zip(values) {
                *slot = tag_as_i32(value)?;
            }
            out
        }
        // `Codec.INT_STREAM` also accepts a long array through `getIntStream`'s number widening,
        // which Java's `Util.fixedSize` then checks to be exactly three ints.
        Tag::LongArray(values) => {
            if values.len() != 3 {
                return None;
            }
            let mut out = [0i32; 3];
            for (slot, value) in out.iter_mut().zip(values) {
                *slot = i32::try_from(*value).ok()?;
            }
            out
        }
        Tag::Compound(compound) => read_compound(compound),
        _ => return None,
    };
    Some(BlockPos::new(x, y, z))
}

/// The `{x, y, z}` form: a missing or non-int coordinate reads as `0`.
fn read_compound(compound: &Compound) -> [i32; 3] {
    let int = |key: &str| match compound.get(&JavaString::from(key)) {
        Some(Tag::Int(value)) => *value,
        _ => 0,
    };
    [int("x"), int("y"), int("z")]
}

/// `NbtOps.getNumberValue` followed by Java's `Number.intValue`, which the list branch needs.
fn tag_as_i32(tag: &Tag) -> Option<i32> {
    Some(match tag {
        Tag::Byte(value) => i32::from(*value),
        Tag::Short(value) => i32::from(*value),
        Tag::Int(value) => *value,
        Tag::Long(value) => *value as i32,
        Tag::Float(value) => f32::from_bits(*value) as i32,
        Tag::Double(value) => f64::from_bits(*value) as i32,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_position_writes_as_block_pos_codec_does() {
        // `NbtOps.createIntList` writes `Codec.INT_STREAM` as an `IntArrayTag`.
        assert_eq!(
            block_pos_tag(BlockPos::new(1, -2, 3)),
            Tag::IntArray(vec![1, -2, 3])
        );
        let pos = BlockPos::new(1, -2, 3);
        assert_eq!(read_block_pos(&block_pos_tag(pos)), Some(pos));
    }

    #[test]
    fn the_readers_forms_read_and_the_bad_ones_do_not() {
        assert_eq!(
            read_block_pos(&Tag::List(vec![Tag::Int(-1), Tag::Byte(2), Tag::Long(3)])),
            Some(BlockPos::new(-1, 2, 3))
        );
        assert_eq!(
            read_block_pos(&Tag::LongArray(vec![4, 5, 6])),
            Some(BlockPos::new(4, 5, 6))
        );
        let mut compound = Compound::new();
        compound.insert(JavaString::from("x"), Tag::Int(7));
        compound.insert(JavaString::from("z"), Tag::Int(9));
        assert_eq!(
            read_block_pos(&Tag::Compound(compound)),
            Some(BlockPos::new(7, 0, 9))
        );
        assert_eq!(read_block_pos(&Tag::IntArray(vec![1, 2])), None);
        assert_eq!(read_block_pos(&Tag::LongArray(vec![1, 2, 3, 4])), None);
        assert_eq!(
            read_block_pos(&Tag::String(JavaString::from("1 2 3"))),
            None
        );
    }
}
