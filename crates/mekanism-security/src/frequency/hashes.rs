// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Java hash functions Mekanism's frequency equality and dirty-checking depend on.
//!
//! `Frequency#hashCode` and `SecurityFrequency#getSyncHash` decide whether a frequency has to be
//! re-synced, so the port reproduces `String#hashCode`, `UUID#hashCode` and `List#hashCode`
//! exactly instead of using Rust's `Hasher`: a hash that differs would re-sync on every tick.

use mekanism_components::nbt_codec::uuid_to_msb_lsb;

/// `String#hashCode`: `h = 31 * h + c` over the UTF-16 code units, as a wrapping 32-bit signed
/// value.
pub fn java_string_hash(value: &str) -> i32 {
    let mut hash: i32 = 0;
    for unit in value.encode_utf16() {
        hash = hash.wrapping_mul(31).wrapping_add(i32::from(unit));
    }
    hash
}

/// `UUID#hashCode`: `(int) (hilo >> 32) ^ (int) hilo` of `mostSigBits ^ leastSigBits`.
pub fn java_uuid_hash(uuid: u128) -> i32 {
    let (most, least) = uuid_to_msb_lsb(uuid);
    let hilo = most ^ least;
    ((hilo >> 32) as i32) ^ (hilo as i32)
}

/// `List#hashCode` over already-hashed elements: `31 * h + element`, starting at 1.
pub fn java_list_hash<I: IntoIterator<Item = i32>>(elements: I) -> i32 {
    let mut hash: i32 = 1;
    for element in elements {
        hash = hash.wrapping_mul(31).wrapping_add(element);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_hashes_match_javas_string_hash_code() {
        // 96354 is Java's well-known "abc".hashCode(); the rest were computed with the JDK's
        // String.hashCode formula outside this crate.
        assert_eq!(java_string_hash("abc"), 96_354);
        assert_eq!(java_string_hash(""), 0);
        assert_eq!(java_string_hash("Security"), 1_013_767_008);
        assert_eq!(java_string_hash("storage"), -1_884_274_053);
        assert_eq!(java_string_hash("teleporter"), -1_484_004_072);
        assert_eq!(java_string_hash("qio"), 111_959);
    }

    #[test]
    fn uuid_hashes_xor_the_two_halves() {
        // Java computes this for the same values (msb ^ lsb folded to 32 bits).
        assert_eq!(java_uuid_hash(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef), 0);
        assert_eq!(java_uuid_hash(0x0000_0000_0000_0000_0000_0000_0000_0001), 1);
        assert_eq!(
            java_uuid_hash(0x0123_4567_89ab_cdef_0011_2233_4455_6677),
            -858_993_460
        );
        assert_eq!(
            java_uuid_hash(0xdead_beef_cafe_babe_0000_0000_0000_0001),
            340_984_912
        );
    }

    #[test]
    fn list_hash_starts_at_one() {
        assert_eq!(java_list_hash(std::iter::empty()), 1);
        assert_eq!(
            java_list_hash([java_string_hash("Alice"), java_string_hash("Bob")]),
            1_963_929_334
        );
    }
}
