// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The small NBT readers and writers the radiation save formats need.
//!
//! Every reader is DynamicOps' own conversion, so a value written by Mekanism's Java codecs reads
//! back here and vice versa: numbers go through `NbtOps.getNumberValue`, a block position is
//! `BlockPos.CODEC`'s three-int stream, and a boolean is `ByteTag` 1/0.

use mod_api::{Compound, JavaString, Tag};

/// `NbtOps.getNumberValue` followed by Java's `Number.doubleValue`.
pub fn tag_as_f64(tag: &Tag) -> Option<f64> {
    Some(match tag {
        Tag::Byte(value) => f64::from(*value),
        Tag::Short(value) => f64::from(*value),
        Tag::Int(value) => f64::from(*value),
        Tag::Long(value) => *value as f64,
        Tag::Float(value) => f64::from(f32::from_bits(*value)),
        Tag::Double(value) => f64::from_bits(*value),
        _ => return None,
    })
}

/// `ExtraCodecs.NON_NEGATIVE_INT`'s field, read as `NbtOps.getNumberValue`.
pub fn non_negative_int(tag: &Tag) -> Option<i32> {
    // Codec.INT uses Number.intValue before checking the allowed range.
    let value = match *tag {
        Tag::Byte(n) => i32::from(n),
        Tag::Short(n) => i32::from(n),
        Tag::Int(n) => n,
        Tag::Long(n) => n as i32,
        Tag::Float(n) => f32::from_bits(n) as i32,
        Tag::Double(n) => f64::from_bits(n) as i32,
        _ => return None,
    };
    (value >= 0).then_some(value)
}

/// `Codec.BOOL` on NbtOps: a `ByteTag` other than 0.
pub fn tag_as_bool(tag: &Tag) -> Option<bool> {
    match tag {
        Tag::Byte(value) => Some(*value != 0),
        _ => None,
    }
}

/// `Codec.BOOL` on NbtOps: a `ByteTag`.
pub fn bool_tag(value: bool) -> Tag {
    Tag::Byte(i8::from(value))
}

/// `Codec.DOUBLE` on NbtOps.
pub fn double_tag(value: f64) -> Tag {
    Tag::Double(value.to_bits())
}

/// `Codec.INT` on NbtOps.
pub fn int_tag(value: i32) -> Tag {
    Tag::Int(value)
}

/// `BlockPos.CODEC` on `NbtOps`, shared with the multiblock framework's save format
/// ([`mekanism_helpers::block_pos`]).
pub use mekanism_helpers::block_pos::{block_pos_tag, read_block_pos};

/// A compound's key as the API's Java string type.
pub fn key(name: &'static str) -> JavaString {
    JavaString::from(name)
}

/// Reads a list of tags from `compound[key]`, accepting a missing key as empty
/// (`ValueInput.listOrEmpty`).
pub fn read_list<'a>(compound: &'a Compound, name: &'static str) -> &'a [Tag] {
    match compound.get(&key(name)) {
        Some(Tag::List(values)) => values,
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::BlockPos;

    #[test]
    fn numbers_read_as_nbt_ops_number_values() {
        assert_eq!(tag_as_f64(&Tag::Byte(3)), Some(3.0));
        assert_eq!(tag_as_f64(&Tag::Short(-2)), Some(-2.0));
        assert_eq!(tag_as_f64(&Tag::Int(7)), Some(7.0));
        assert_eq!(tag_as_f64(&Tag::Long(1_000_000_000_000)), Some(1e12));
        assert_eq!(tag_as_f64(&double_tag(0.000_010)), Some(0.000_010));
        assert_eq!(tag_as_f64(&Tag::Float(0.5f32.to_bits())), Some(0.5));
        assert_eq!(tag_as_f64(&Tag::String(JavaString::from("x"))), None);
        assert_eq!(non_negative_int(&Tag::Int(-1)), None);
        assert_eq!(non_negative_int(&Tag::Long(42)), Some(42));
    }

    #[test]
    fn block_positions_read_from_an_int_array_or_a_number_list() {
        let pos = BlockPos::new(-30_000_000, 64, 12);
        let encoded = block_pos_tag(pos);
        assert_eq!(encoded, Tag::IntArray(vec![-30_000_000, 64, 12]));
        assert_eq!(read_block_pos(&encoded), Some(pos));
        assert_eq!(
            read_block_pos(&Tag::List(vec![Tag::Int(-1), Tag::Byte(2), Tag::Long(3)])),
            Some(BlockPos::new(-1, 2, 3))
        );
        assert_eq!(
            read_block_pos(&Tag::IntArray(vec![1, 2])),
            None,
            "INT_STREAM requires exactly three ints"
        );
        assert_eq!(
            read_block_pos(&Tag::String(JavaString::from("1 2 3"))),
            None
        );
    }

    #[test]
    fn a_missing_list_reads_as_empty() {
        let compound = Compound::default();
        assert!(read_list(&compound, "radiation").is_empty());
        let compound = Tag::compound([("radiation", Tag::List(vec![int_tag(1)]))]);
        let Tag::Compound(compound) = compound else {
            unreachable!()
        };
        assert_eq!(read_list(&compound, "radiation"), &[int_tag(1)]);
    }
}
