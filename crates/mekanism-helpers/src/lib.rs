// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism `common/lib` general helpers ported to Sunrise's native mod API (`mod_api`).
//!
//! Covers package A5 of the Mekanism → Sunrise port: root helpers (`color`, `version`, `wildcard`,
//! `sided_block_pos`, `xp_containment`), `chunkloading`, `codec`, `collection`, `effect`, `math`
//! (including `math::voxel`), `radial`, and `transaction`.

pub mod block_pos;
pub mod chunkloading;
pub mod codec;
pub mod collection;
pub mod color;
pub mod effect;
pub mod math;
pub mod radial;
pub mod sided_block_pos;
pub mod transaction;
pub mod version;
pub mod wildcard;
pub mod xp_containment;

pub use color::{Color, ColorFunction};
pub use sided_block_pos::{SidedBlockPos, side_difference, side_difference_pos};
pub use version::Version;
pub use wildcard::WildcardMatcher;
pub use xp_containment::SupportsXpContainment;
