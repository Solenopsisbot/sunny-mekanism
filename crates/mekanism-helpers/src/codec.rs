// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Bounded-length sequence serialization helpers replacing Mojang DFU's
//! `mekanism.common.lib.codec.SequencedCollectionCodec`.
//!
//! Rust's `serde` already serializes any ordered collection (`Vec`, `VecDeque`, slices, etc.)
//! directly as a JSON/Wire sequence; these helpers preserve Mekanism's `[min_size, max_size]`
//! bounds checks and exact error messages.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// Error returned when a serialized/deserialized sequence violates `[min_size, max_size]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundedSeqError {
    TooShort {
        size: usize,
        min_size: usize,
        max_size: usize,
    },
    TooLong {
        size: usize,
        min_size: usize,
        max_size: usize,
    },
}

impl fmt::Display for BoundedSeqError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::TooShort {
                size,
                min_size,
                max_size,
            } => write!(
                f,
                "List is too short: {size}, expected range [{min_size}-{max_size}]"
            ),
            Self::TooLong {
                size,
                min_size,
                max_size,
            } => write!(
                f,
                "List is too long: {size}, expected range [{min_size}-{max_size}]"
            ),
        }
    }
}

impl std::error::Error for BoundedSeqError {}

/// Validates `size` against `[min_size, max_size]` (`SequencedCollectionCodec`).
pub const fn validate_seq_len(
    size: usize,
    min_size: usize,
    max_size: usize,
) -> Result<(), BoundedSeqError> {
    if size < min_size {
        Err(BoundedSeqError::TooShort {
            size,
            min_size,
            max_size,
        })
    } else if size > max_size {
        Err(BoundedSeqError::TooLong {
            size,
            min_size,
            max_size,
        })
    } else {
        Ok(())
    }
}

/// Serializes an ordered slice after enforcing `[min_size, max_size]`.
pub fn serialize_bounded_seq<T: Serialize, S: Serializer>(
    items: &[T],
    min_size: usize,
    max_size: usize,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    validate_seq_len(items.len(), min_size, max_size).map_err(serde::ser::Error::custom)?;
    items.serialize(serializer)
}

/// Deserializes a `Vec<T>` and enforces `[min_size, max_size]`.
pub fn deserialize_bounded_vec<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    min_size: usize,
    max_size: usize,
    deserializer: D,
) -> Result<Vec<T>, D::Error> {
    let items = Vec::<T>::deserialize(deserializer)?;
    validate_seq_len(items.len(), min_size, max_size).map_err(serde::de::Error::custom)?;
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_seq_validation_messages_match_mekanism() {
        assert_eq!(validate_seq_len(2, 1, 3), Ok(()));
        assert_eq!(
            validate_seq_len(0, 1, 3).unwrap_err().to_string(),
            "List is too short: 0, expected range [1-3]"
        );
        assert_eq!(
            validate_seq_len(4, 1, 3).unwrap_err().to_string(),
            "List is too long: 4, expected range [1-3]"
        );

        let mut buf = Vec::new();
        let mut ser = serde_json::Serializer::new(&mut buf);
        serialize_bounded_seq(&[1, 2], 1, 3, &mut ser).unwrap();
        let mut de = serde_json::Deserializer::from_slice(&buf);
        let back: Vec<i32> = deserialize_bounded_vec(1, 3, &mut de).unwrap();
        assert_eq!(back, vec![1, 2]);

        let mut de_too_long = serde_json::Deserializer::from_str("[1, 2, 3, 4]");
        let err = deserialize_bounded_vec::<i32, _>(1, 3, &mut de_too_long).unwrap_err();
        assert!(err.to_string().contains("List is too long: 4"));
    }
}
