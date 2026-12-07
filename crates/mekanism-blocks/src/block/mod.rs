// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The concrete Mekanism blocks that are not machines (`mekanism.common.block` root,
//! `mekanism.common.block.basic`).
//!
//! Each Java class is a declaration plus the part methods it overrode; the parts here are the
//! ones whose behaviour is the block's own. Anything that needs the block entity lives in the
//! [`TileBehaviour`](crate::tile::TileBehaviour) seam and is a later package's work.

pub mod energy_cube;
pub mod industrial_alarm;
pub mod ore;
