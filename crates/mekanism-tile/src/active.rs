// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The active state (`TileEntityMekanism`'s `ITileActive` half).
//!
//! A machine that is running shows it in its block state's `active` property, which also changes
//! the light it emits. Switching on is immediate; switching off waits
//! `general.blockDeactivationDelay` ticks (60 by default), so a machine that runs for one tick in
//! every three does not flicker. The delay is reset on every switch-off and is not saved beyond
//! `update_delay` in the tile's NBT.
//!
//! Java's `setActive` writes the block state itself, because the tile has its level. The port's
//! recipe cache callbacks have no host, so [`Active::request`] only records the flag, remembers
//! the write Java made at once and answers it for a caller that holds the level (the industrial
//! alarm); a tile ticked through `tick::run` lets [`Active::settle`] apply that write in the same
//! tick, right after the machine's `onUpdateServer`.

/// `MekanismConfig.general.blockDeactivationDelay`'s default, `3 * SharedConstants.TICKS_PER_SECOND`.
pub const DEFAULT_BLOCK_DEACTIVATION_DELAY: i32 = 60;

/// What the caller must do to the block state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveUpdate {
    /// Nothing changed.
    None,
    /// Write the block state's `active` property with this value
    /// (`level.setBlockAndUpdate(pos, AttributeStateActive.setActive(state, value))`).
    Write(bool),
}

/// A tile's active flag and its deactivation delay (`currentActive`, `updateDelay`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Active {
    current: bool,
    update_delay: i32,
    /// `setActive` wrote the block state on its last call, and [`Active::settle`] has not
    /// applied that write yet.
    pending: bool,
}

impl Active {
    /// An inactive tile with no pending delay.
    pub const fn new() -> Self {
        Self {
            current: false,
            update_delay: 0,
            pending: false,
        }
    }

    /// The stored flag (`currentActive`), which is the *server's* value; a client reads the block
    /// state instead (`getClientActive`).
    pub const fn current(&self) -> bool {
        self.current
    }

    /// The ticks left before the block state is allowed to show the tile as inactive
    /// (`updateDelay`).
    pub const fn update_delay(&self) -> i32 {
        self.update_delay
    }

    /// Restores `currentActive` from a save.
    pub(crate) fn set_current(&mut self, current: bool) {
        self.current = current;
    }

    /// Restores `updateDelay` from a save.
    pub(crate) fn set_update_delay(&mut self, delay: i32) {
        self.update_delay = delay;
    }

    /// `TileEntityMekanism.setActive`: record the machine's running state.
    ///
    /// A tile that is not activatable, or has no `AttributeStateActive`, changes nothing: Java
    /// assigns `currentActive` only inside the attribute check. `delay` is the configured
    /// `blockDeactivationDelay`.
    ///
    /// The answer is the write Java makes at once, when the block state disagrees with the flag:
    /// [`ActiveUpdate::Write`] on a turn-on, and on a turn-off with no delay pending
    /// (`TileEntityMekanism.java:1409-1418`). A caller that holds the level applies it; a tile
    /// ticked through `tick::run` drops it, because [`Active::settle`] applies it the same tick.
    pub fn request(
        &mut self,
        active: bool,
        is_activatable: bool,
        has_active_state: bool,
        delay: i32,
    ) -> ActiveUpdate {
        if !is_activatable || active == self.current || !has_active_state {
            return ActiveUpdate::None;
        }
        self.current = active;
        let update = if active {
            // Always turn on instantly.
            ActiveUpdate::Write(true)
        } else if self.update_delay == 0 {
            // No delay is pending: the state shows the change now, and the delay is armed below.
            ActiveUpdate::Write(false)
        } else {
            // A delay is pending: the countdown writes the state when it runs out.
            ActiveUpdate::None
        };
        self.pending = matches!(update, ActiveUpdate::Write(_));
        if !active {
            self.update_delay = delay;
        }
        update
    }

    /// The write the tick applies for the `setActive` its machine just made, to a block state
    /// that says `client_active` ([`TileEntityMekanism.getClientActive`]): the one `request`
    /// answered, which a turn-on makes even while a delay is pending (`:1409-1411`), and none
    /// when the state already agrees with the flag. A state that disagrees with no delay pending
    /// is brought in line, as the countdown's last tick does (`:628-633`).
    pub fn settle(&mut self, client_active: bool) -> ActiveUpdate {
        let owed = self.pending || self.update_delay == 0;
        self.pending = false;
        if owed && client_active != self.current {
            ActiveUpdate::Write(self.current)
        } else {
            ActiveUpdate::None
        }
    }

    /// The deactivation delay's tick (`tickServer`'s `updateDelay` block): count down, and on the
    /// tick it reaches zero write the state if it still disagrees with the flag.
    pub fn tick(&mut self, is_activatable: bool, client_active: bool) -> ActiveUpdate {
        if !is_activatable || self.update_delay <= 0 {
            return ActiveUpdate::None;
        }
        self.update_delay -= 1;
        if self.update_delay == 0 && client_active != self.current {
            return ActiveUpdate::Write(self.current);
        }
        ActiveUpdate::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `TileEntityMekanism.setActive`: the first switch-off writes the state at once and starts the
    /// deactivation delay; a switch-off while that delay runs waits for it and the countdown writes.
    #[test]
    fn a_switch_off_writes_at_once_and_a_second_one_waits() {
        let mut active = Active::new();
        assert_eq!(
            active.request(true, true, true, DEFAULT_BLOCK_DEACTIVATION_DELAY),
            ActiveUpdate::Write(true)
        );
        assert!(active.current());
        // The block state now says active. With no delay pending, going idle shows at once and the
        // delay starts (`if (updateDelay == 0) setBlockAndUpdate(..); updateDelay = delay;`).
        assert_eq!(
            active.request(false, true, true, DEFAULT_BLOCK_DEACTIVATION_DELAY),
            ActiveUpdate::Write(false)
        );
        assert!(!active.current());
        assert_eq!(active.update_delay(), 60);
        // The machine turns back on instantly, and the delay keeps running.
        assert_eq!(
            active.request(true, true, true, DEFAULT_BLOCK_DEACTIVATION_DELAY),
            ActiveUpdate::Write(true)
        );
        assert_eq!(active.update_delay(), 60);
        // A switch-off now waits: the block state keeps showing the machine as active.
        assert_eq!(
            active.request(false, true, true, DEFAULT_BLOCK_DEACTIVATION_DELAY),
            ActiveUpdate::None
        );
        assert_eq!(active.update_delay(), 60);
        // Fifty-nine ticks of nothing, then the write on the sixtieth.
        for _ in 0..59 {
            assert_eq!(active.tick(true, true), ActiveUpdate::None);
        }
        assert_eq!(active.update_delay(), 1);
        assert_eq!(active.tick(true, true), ActiveUpdate::Write(false));
        assert_eq!(active.update_delay(), 0);
        // Nothing left to do.
        assert_eq!(active.tick(true, false), ActiveUpdate::None);
        assert_eq!(active.settle(false), ActiveUpdate::None);
    }

    /// A switch-off with no delay pending answers the write at once and restarts the delay, so a
    /// machine that flickers does not turn its light off.
    #[test]
    fn a_switch_off_with_no_pending_delay_writes_at_once() {
        let mut active = Active::new();
        active.request(true, true, true, 60);
        assert_eq!(
            active.request(false, true, true, 0),
            ActiveUpdate::Write(false),
            "a zero delay writes at once"
        );
        assert_eq!(active.update_delay(), 0);
    }

    /// The delay counts down even while the block state already agrees: the write is skipped.
    #[test]
    fn a_matching_state_needs_no_write() {
        let mut active = Active::new();
        active.request(true, true, true, 60);
        active.request(false, true, true, 60);
        for _ in 0..60 {
            assert_eq!(active.tick(true, false), ActiveUpdate::None);
        }
        assert_eq!(active.update_delay(), 0);
    }

    /// `settle` is the write a machine's tick applies after its own update: the block state's
    /// property follows the flag in the same tick, with no delay pending.
    #[test]
    fn settle_writes_the_flag_the_block_state_lacks() {
        let mut active = Active::new();
        active.request(true, true, true, 60);
        // The request answered the write; a settle after it finds the state caught up.
        assert_eq!(active.settle(false), ActiveUpdate::Write(true));
        assert_eq!(active.settle(true), ActiveUpdate::None);
        // A state that disagrees with the flag and no delay pending is brought in line.
        assert_eq!(active.settle(false), ActiveUpdate::Write(true));
    }

    /// `setActive` writes the block state at once on a turn-off with no delay pending and arms
    /// the delay after (`TileEntityMekanism.java:1413-1418`), and at once on a turn-on, even
    /// while a delay is pending (`:1409-1411`). A switch-off that waits leaves the state alone
    /// until the countdown writes (`:628-633`). The tick's settle applies each write on the tick
    /// of its request, and writes nothing when the state already agrees.
    #[test]
    fn the_tick_writes_what_set_active_wrote_at_once() {
        let mut active = Active::new();
        active.request(true, true, true, DEFAULT_BLOCK_DEACTIVATION_DELAY);
        assert_eq!(active.settle(false), ActiveUpdate::Write(true));
        // On, with no delay pending: the first switch-off shows on this tick, then arms 60.
        assert!(active.current());
        assert_eq!(active.update_delay(), 0);
        active.request(false, true, true, DEFAULT_BLOCK_DEACTIVATION_DELAY);
        assert_eq!(active.settle(true), ActiveUpdate::Write(false));
        assert_eq!(active.update_delay(), DEFAULT_BLOCK_DEACTIVATION_DELAY);
        // A turn-on during that delay is instant, and the delay keeps running.
        active.request(true, true, true, DEFAULT_BLOCK_DEACTIVATION_DELAY);
        assert_eq!(active.settle(false), ActiveUpdate::Write(true));
        assert_eq!(active.update_delay(), DEFAULT_BLOCK_DEACTIVATION_DELAY);
        // A state that already agrees gets no second write.
        active.request(false, true, true, DEFAULT_BLOCK_DEACTIVATION_DELAY);
        assert_eq!(
            active.settle(true),
            ActiveUpdate::None,
            "the delay is pending"
        );
        active.request(true, true, true, DEFAULT_BLOCK_DEACTIVATION_DELAY);
        assert_eq!(
            active.settle(true),
            ActiveUpdate::None,
            "the state is already on"
        );
        // A switch-off while the delay runs waits for the countdown's last tick.
        active.request(false, true, true, DEFAULT_BLOCK_DEACTIVATION_DELAY);
        assert_eq!(active.settle(true), ActiveUpdate::None);
        for _ in 0..59 {
            assert_eq!(active.tick(true, true), ActiveUpdate::None);
        }
        assert_eq!(active.tick(true, true), ActiveUpdate::Write(false));
    }

    /// A tile that cannot be activated, or has no `active` property, changes nothing.
    #[test]
    fn an_inactive_capable_tile_does_nothing() {
        let mut active = Active::new();
        assert_eq!(active.request(true, false, true, 60), ActiveUpdate::None);
        assert!(!active.current());
        // A sound-only tile (activatable, no state attribute) keeps the flag as it was.
        assert_eq!(active.request(true, true, false, 60), ActiveUpdate::None);
        assert!(!active.current());
        assert_eq!(active.tick(false, true), ActiveUpdate::None);
    }
}
