// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The comparator (`TileEntityMekanism`'s `IComparatorSupport` half).
//!
//! A machine's comparator output is its inventory's fill, read the way vanilla's
//! `AbstractContainerMenu.getRedstoneSignalFromContainer` reads a container. Java recomputes it
//! only when something marked the tile dirty, and tells the comparators only when the number
//! actually changed — a machine that ticks every tick must not wake its neighbourhood every tick.

use mekanism_components::containers::container_type::lerp_discrete;

/// Vanilla's `Redstone.SIGNAL_MAX`.
pub const SIGNAL_MAX: i32 = 15;
/// Vanilla's `Redstone.SIGNAL_NONE`.
pub const SIGNAL_NONE: i32 = 0;

/// `currentRedstoneLevel` and `updateComparators`.
///
/// Whether the tile answers comparators at all is its block type's `AttributeComparator`, which the
/// caller passes in (`TileFacts::supports_comparator`), as `supportsComparator()` reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ComparatorState {
    current_level: i32,
    update: bool,
}

impl ComparatorState {
    /// The state of a tile that has not read a level yet.
    pub const fn new() -> Self {
        Self {
            current_level: SIGNAL_NONE,
            update: false,
        }
    }

    /// The level a comparator last saw (`getCurrentRedstoneLevel`).
    pub const fn current_level(&self) -> i32 {
        self.current_level
    }

    /// Restores `currentRedstoneLevel` from a save.
    pub(crate) fn set_current_level(&mut self, level: i32) {
        self.current_level = level;
    }

    /// `markDirtyComparator`: only a tile that supports comparators schedules a re-read.
    pub fn mark_dirty(&mut self, supports_comparator: bool) {
        if supports_comparator {
            self.update = true;
        }
    }

    /// Whether a re-read is pending.
    pub const fn update_pending(&self) -> bool {
        self.update
    }

    /// `tickServer`'s comparator block: reads the level when one is pending and reports whether the
    /// comparators must be told.
    ///
    /// `state_is_air` is Java's `!state.isAir()` guard; `level` is the tile's own
    /// `getRedstoneLevel()`.
    pub fn tick(
        &mut self,
        supports_comparator: bool,
        state_is_air: bool,
        level: impl FnOnce() -> i32,
    ) -> bool {
        if !supports_comparator || !self.update || state_is_air {
            return false;
        }
        let new_level = level();
        let changed = new_level != self.current_level;
        if changed {
            self.current_level = new_level;
        }
        self.update = false;
        changed
    }
}

/// `ContainerType.ITEM.getRedstoneSignalFromContainers`: the average fill of the containers with a
/// capacity, each clamped to full, spread over 0..=15.
///
/// `fills` is `(capacity, amount)` per container. A container with no capacity is skipped; when no
/// container has any, the signal is none.
pub fn signal_from_fills(fills: &[(i64, i64)]) -> i32 {
    let mut proportion = 0.0_f32;
    let mut sample_count = 0_i32;
    for &(capacity, amount) in fills {
        if capacity > 0 {
            if amount > 0 {
                // Clamp to 1 so an overfilled slot cannot push the signal past 15.
                proportion += ((amount as f32) / (capacity as f32)).min(1.0);
            }
            sample_count += 1;
        }
    }
    if sample_count == 0 {
        return SIGNAL_NONE;
    }
    proportion /= sample_count as f32;
    lerp_discrete(proportion, SIGNAL_NONE, SIGNAL_MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vanilla's fill-to-signal table, from `AbstractContainerMenu.getRedstoneSignalFromContainer`
    /// and `Mth.lerpDiscrete`: empty is 0, the first item is 1, full is 15, and a partial fill
    /// scales.
    #[test]
    fn the_signal_matches_vanilla_s_fill_rule() {
        assert_eq!(signal_from_fills(&[(64, 0)]), 0);
        assert_eq!(signal_from_fills(&[(64, 1)]), 1);
        assert_eq!(signal_from_fills(&[(64, 64)]), 15);
        // Half full: 0.5 * (15 - 1) = 7, plus 1 because the proportion is positive.
        assert_eq!(signal_from_fills(&[(64, 32)]), 8);
        // An overfilled container is clamped to full.
        assert_eq!(signal_from_fills(&[(64, 128)]), 15);
        // A container with no capacity is ignored, not counted as empty.
        assert_eq!(signal_from_fills(&[(0, 0), (64, 64)]), 15);
        // Two containers: the mean of their proportions.
        assert_eq!(signal_from_fills(&[(64, 64), (64, 0)]), 8);
        // Nothing with a capacity at all: no signal.
        assert_eq!(signal_from_fills(&[(0, 5)]), 0);
        assert_eq!(signal_from_fills(&[]), 0);
    }

    /// The tile recomputes only when a change marked it dirty, and reports only a changed level.
    #[test]
    fn comparators_are_told_only_when_the_level_changes() {
        let mut state = ComparatorState::default();
        assert!(!state.tick(true, false, || 5), "nothing was marked dirty");
        state.mark_dirty(true);
        assert!(state.update_pending());
        assert!(state.tick(true, false, || 5));
        assert_eq!(state.current_level(), 5);
        assert!(!state.update_pending());
        // Another mark with the same level: no notice.
        state.mark_dirty(true);
        assert!(!state.tick(true, false, || 5));
        // Air is not read and the pending flag stays set: Java clears `updateComparators` only
        // inside the `supportsComparator() && updateComparators && !state.isAir()` guard.
        state.mark_dirty(true);
        assert!(!state.tick(true, true, || 9));
        assert_eq!(state.current_level(), 5);
        assert!(state.update_pending());
        // The next non-air tick reads and clears it.
        assert!(state.tick(true, false, || 9));
        assert_eq!(state.current_level(), 9);
        assert!(!state.update_pending());
    }

    /// A tile whose block type has no `AttributeComparator` never marks and never reports.
    #[test]
    fn a_tile_without_comparator_support_does_nothing() {
        let mut state = ComparatorState::default();
        state.mark_dirty(false);
        assert!(!state.update_pending());
        assert!(!state.tick(false, false, || 15));
        assert_eq!(state.current_level(), 0);
    }
}
