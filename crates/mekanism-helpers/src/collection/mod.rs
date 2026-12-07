// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism-specific collection types (`mekanism.common.lib.collection`).
//!
//! Pure Java collection wrappers with standard Rust equivalents (`EmptySequencedMap`,
//! `FilterTransformIterator`, `CustomObjectToObjectArrayMap`) are mapped to `BTreeMap`,
//! `Iterator::filter_map`, and `Vec<(K, V)>` / `HashMap` respectively.

pub mod bi_long_multimap;
pub mod bi_multimap;
pub mod hash_list;
pub mod indexed_cuboid_map;
pub mod long_multimap;
pub mod lru;

pub use bi_long_multimap::BiLongMultimap;
pub use bi_multimap::BiMultimap;
pub use hash_list::HashList;
pub use indexed_cuboid_map::{
    CuboidTrackError, IndexedCuboidMap, chunk_range_closed, packed_block_to_chunk,
};
pub use long_multimap::LongMultimap;
pub use lru::Lru;
