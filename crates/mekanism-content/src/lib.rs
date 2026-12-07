// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism filters and dynamic-tank contents ported to Sunrise's native mod API (`mod_api`).
//!
//! Covers package E21 of the Mekanism → Sunrise port:
//! - [`filter`]: `common/content/filter` — [`FilterType`], the [`Filter`] interface, [`BaseFilter`],
//!   [`FilterManager`], [`SortableFilterManager`] and the ten concrete filter kinds
//!   (`filter::{miner,sorter,qio,oredictionificator}`)
//! - [`tank`]: `common/content/tank` — the dynamic tank's stored-substance logic
//!   ([`TankContents`]), its capacity rule, edit mode, gauge scale and save format
//!
//! NeoForge's `ValueInput`/`ValueOutput` become [`Compound`](mod_api::Compound) helpers: [`filter`]
//! keeps Mekanism's NBT keys and list layout, [`SaveMarker`] replaces `markForSave`, and B8's
//! `FinderLookup`/the miner's own lookup stand in for the `registryAccess` a filter used to cache.
//!
//! `content/tank`'s `TankValidator` and `TankCache`'s merge/apply/sync hooks live in package E9,
//! which owns `lib/multiblock`'s `MultiblockData`/`MultiblockCache`; see `PORTING.md`.

pub mod filter;
pub mod tank;

#[cfg(test)]
mod tests;

pub use filter::miner::{MinerFilter, MinerItemStackFilter, MinerModIdFilter, MinerTagFilter};
pub use filter::oredictionificator::OredictionificatorItemFilter;
pub use filter::qio::{QioFilter, QioItemStackFilter, QioModIdFilter, QioTagFilter};
pub use filter::sorter::{SorterFilter, SorterItemStackFilter, SorterModIdFilter, SorterTagFilter};
pub use filter::{
    BaseFilter, Filter, FilterClass, FilterKind, FilterManager, FilterType, MinerFilterLookup,
    SaveMarker, SortableFilterManager,
};
pub use tank::{
    DEFAULT_EDIT_MODE, TankContents, TankKind, edit_mode_from_name, edit_mode_name, next_edit_mode,
    previous_edit_mode, redstone_level,
};
