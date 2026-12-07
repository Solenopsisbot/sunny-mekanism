// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Redstone control: `RedstoneControl` and `TileEntityMekanism`'s `ITileRedstone` half.
//!
//! A machine's redstone mode decides whether it may run at all: `DISABLED` ignores redstone,
//! `HIGH` runs while it is powered, `LOW` runs while it is not, and `PULSE` runs only on the tick
//! the signal arrives. `TileEntityMekanism` keeps three fields for it — the current power, the
//! power of the previous tick, and the mode — and the port keeps the same three in
//! [`RedstoneState`].

use mekanism_api::incremental_enum::IncrementalEnum;

/// A machine's redstone mode (`IRedstoneControl.RedstoneControl`).
///
/// The declaration order is the serialized one: `DISABLED`, `HIGH`, `LOW`, `PULSE` — the ordinals
/// the `ByIdMap` and the old enum `ordinal()` stream codec used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RedstoneControl {
    /// Redstone is ignored (`disabled`).
    #[default]
    Disabled,
    /// Runs while powered (`high`).
    High,
    /// Runs while not powered (`low`).
    Low,
    /// Runs on the rising edge only (`pulse`).
    Pulse,
}

impl RedstoneControl {
    /// Every mode, in declaration order (`VALUES`).
    pub const ALL: [Self; 4] = [Self::Disabled, Self::High, Self::Low, Self::Pulse];

    /// The mode's serialized name (`getSerializedName`, the lower-cased constant name).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::High => "high",
            Self::Low => "low",
            Self::Pulse => "pulse",
        }
    }

    /// The mode a saved name names (`StringRepresentable.fromEnum`); `None` for anything else,
    /// which is what the codec refuses.
    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.serialized_name() == name)
    }

    /// The mode's translation key (`MekanismLang.REDSTONE_CONTROL_*`).
    pub const fn translation_key(self) -> &'static str {
        match self {
            Self::Disabled => "redstone_control.mekanism.disabled",
            Self::High => "redstone_control.mekanism.high",
            Self::Low => "redstone_control.mekanism.low",
            Self::Pulse => "redstone_control.mekanism.pulse",
        }
    }
}

impl IncrementalEnum for RedstoneControl {
    fn value_count() -> usize {
        Self::ALL.len()
    }

    fn by_index(index: usize) -> Self {
        // `ByIdMap.continuous(.., OutOfBoundsStrategy.ZERO)`: anything out of range is `DISABLED`.
        Self::ALL.get(index).copied().unwrap_or(Self::Disabled)
    }

    fn ordinal(self) -> usize {
        self as usize
    }
}

/// `TileEntityMekanism`'s redstone fields: the mode, the current power and the previous tick's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RedstoneState {
    /// The machine's current mode (`controlType`), `DISABLED` until a save or a player sets one.
    control_type: RedstoneControl,
    /// Whether a neighbouring signal reaches the machine (`redstone`).
    powered: bool,
    /// Whether it reached it last tick (`redstoneLastTick`), for `PULSE`.
    powered_last_tick: bool,
}

impl RedstoneState {
    /// A machine that ignores redstone and is unpowered, as a fresh tile starts.
    pub const fn new() -> Self {
        Self {
            control_type: RedstoneControl::Disabled,
            powered: false,
            powered_last_tick: false,
        }
    }

    /// The current mode (`getControlType`).
    pub const fn control_type(&self) -> RedstoneControl {
        self.control_type
    }

    /// The mode a save restored.
    pub(crate) fn set_control_type_raw(&mut self, mode: RedstoneControl) {
        self.control_type = mode;
    }

    /// Sets the mode as `TileEntityMekanism.setControlType` does: an unsupported mode becomes the
    /// next supported one, and the change is reported so the caller can mark the tile for save.
    ///
    /// `supports_mode` is the tile's `supportsMode`; `ITileRedstone`'s default refuses `PULSE`.
    pub fn set_control_type(
        &mut self,
        mode: RedstoneControl,
        supports_redstone: bool,
        supports_mode: impl Fn(RedstoneControl) -> bool,
    ) -> bool {
        if !supports_redstone {
            return false;
        }
        let mode = supported_or_next(mode, &supports_mode);
        if mode == self.control_type {
            return false;
        }
        self.control_type = mode;
        true
    }

    /// Whether a neighbouring signal reaches the machine (`isPowered`), false for a machine that
    /// does not support redstone.
    pub fn is_powered(&self, supports_redstone: bool) -> bool {
        supports_redstone && self.powered
    }

    /// Whether it reached it last tick (`wasPowered`).
    pub fn was_powered(&self, supports_redstone: bool) -> bool {
        supports_redstone && self.powered_last_tick
    }

    /// The current power, for saving (`redstone`).
    pub const fn raw_powered(&self) -> bool {
        self.powered
    }

    /// Restores the saved power (`loadAdditional`'s `redstone`).
    pub(crate) fn set_raw_powered(&mut self, powered: bool) {
        self.powered = powered;
    }

    /// Records a neighbour's signal (`updatePower`): true when it changed, so the caller runs the
    /// tile's `onPowerChange`.
    pub fn update_power(&mut self, supports_redstone: bool, powered: bool) -> bool {
        if supports_redstone && self.powered != powered {
            self.powered = powered;
            return true;
        }
        false
    }

    /// `isRedstoneActivated`: whether the machine may run. A machine without redstone support
    /// always may.
    pub fn is_redstone_activated(&self, supports_redstone: bool) -> bool {
        if !supports_redstone {
            return true;
        }
        match self.control_type {
            RedstoneControl::Disabled => true,
            RedstoneControl::High => self.powered,
            RedstoneControl::Low => !self.powered,
            RedstoneControl::Pulse => self.powered && !self.powered_last_tick,
        }
    }

    /// The end of `tickServer`'s redstone handling (`redstoneLastTick = redstone`).
    pub fn end_tick(&mut self, supports_redstone: bool) {
        if supports_redstone {
            self.powered_last_tick = self.powered;
        }
    }
}

/// `TileEntityMekanism.supportedOrNextType`: the mode itself when the tile supports it, else the
/// next one it does (`RedstoneControl.getNext(this::supportsMode)`).
pub fn supported_or_next(
    mode: RedstoneControl,
    supports_mode: impl Fn(RedstoneControl) -> bool,
) -> RedstoneControl {
    if supports_mode(mode) {
        mode
    } else {
        mode.next_matching(supports_mode)
    }
}

/// `ITileRedstone.supportsMode`'s default: every mode but `PULSE`.
pub fn default_supports_mode(mode: RedstoneControl) -> bool {
    mode != RedstoneControl::Pulse
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The serialized names and the translation keys are the ones the data files and the lang files
    /// carry.
    #[test]
    fn names_ordinals_and_keys_are_mekanism_s() {
        assert_eq!(
            RedstoneControl::ALL.map(RedstoneControl::serialized_name),
            ["disabled", "high", "low", "pulse"]
        );
        assert_eq!(
            RedstoneControl::ALL.map(RedstoneControl::translation_key),
            [
                "redstone_control.mekanism.disabled",
                "redstone_control.mekanism.high",
                "redstone_control.mekanism.low",
                "redstone_control.mekanism.pulse",
            ]
        );
        assert_eq!(RedstoneControl::Pulse.ordinal(), 3);
        assert_eq!(RedstoneControl::by_name("low"), Some(RedstoneControl::Low));
        assert_eq!(RedstoneControl::by_name("Low"), None);
        // `ByIdMap.continuous(.., OutOfBoundsStrategy.ZERO)`
        assert_eq!(RedstoneControl::by_index(9), RedstoneControl::Disabled);
    }

    /// `isRedstoneActivated`'s full truth table, from `TileEntityMekanism`'s switch.
    #[test]
    fn the_activation_truth_table_matches_mekanism() {
        // (mode, powered, was powered) -> may run
        let cases = [
            (RedstoneControl::Disabled, false, false, true),
            (RedstoneControl::Disabled, true, true, true),
            (RedstoneControl::High, false, false, false),
            (RedstoneControl::High, true, false, true),
            (RedstoneControl::Low, false, false, true),
            (RedstoneControl::Low, true, true, false),
            (RedstoneControl::Pulse, false, false, false),
            // A signal that was already there last tick is not a pulse.
            (RedstoneControl::Pulse, true, true, false),
            (RedstoneControl::Pulse, true, false, true),
        ];
        for (mode, powered, powered_last_tick, expected) in cases {
            let mut state = RedstoneState::new();
            state.set_control_type_raw(mode);
            state.set_raw_powered(powered);
            state.powered_last_tick = powered_last_tick;
            assert_eq!(
                state.is_redstone_activated(true),
                expected,
                "{mode:?} powered={powered} last={powered_last_tick}"
            );
        }
        // A machine that does not support redstone always runs, whatever its fields say.
        let mut inverting = RedstoneState::new();
        inverting.set_control_type_raw(RedstoneControl::Low);
        inverting.set_raw_powered(true);
        assert!(inverting.is_redstone_activated(false));
        assert!(!inverting.is_powered(false));
        assert!(!inverting.was_powered(false));
    }

    /// `supportedOrNextType`: a mode the tile refuses becomes the next one it accepts. `PULSE` is
    /// the only mode `ITileRedstone`'s default refuses, and it wraps to `DISABLED`.
    #[test]
    fn an_unsupported_mode_becomes_the_next_supported_one() {
        assert_eq!(
            supported_or_next(RedstoneControl::Pulse, default_supports_mode),
            RedstoneControl::Disabled
        );
        assert_eq!(
            supported_or_next(RedstoneControl::High, default_supports_mode),
            RedstoneControl::High
        );
        // A tile that accepts nothing but `LOW` still lands on `LOW`, wherever it starts.
        let low_only = |mode: RedstoneControl| mode == RedstoneControl::Low;
        for start in RedstoneControl::ALL {
            assert_eq!(supported_or_next(start, low_only), RedstoneControl::Low);
        }

        let mut state = RedstoneState::new();
        assert!(!state.set_control_type(RedstoneControl::Disabled, true, default_supports_mode));
        // The default tile refuses `PULSE`, so setting it puts the tile on the next mode it accepts
        // — `DISABLED` — which is the one it is already on, so nothing changed.
        assert!(!state.set_control_type(RedstoneControl::Pulse, true, default_supports_mode));
        assert_eq!(state.control_type(), RedstoneControl::Disabled);
        assert!(state.set_control_type(RedstoneControl::Low, true, default_supports_mode));
        assert_eq!(state.control_type(), RedstoneControl::Low);
        // A machine without redstone support keeps whatever mode it was saved with.
        assert!(!state.set_control_type(RedstoneControl::High, false, default_supports_mode));
        assert_eq!(state.control_type(), RedstoneControl::Low);

        // A tile that accepts every mode (`TileEntityElectricPump.supportsMode` returns true) takes
        // `PULSE`, and reports the change.
        let every_mode = |_: RedstoneControl| true;
        assert!(state.set_control_type(RedstoneControl::Pulse, true, every_mode));
        assert_eq!(state.control_type(), RedstoneControl::Pulse);
        assert!(!state.set_control_type(RedstoneControl::High, false, every_mode));
        assert_eq!(state.control_type(), RedstoneControl::Pulse);
    }

    /// `updatePower` reports a change once, and `end_tick` records the tick's power for `PULSE`.
    #[test]
    fn power_changes_are_reported_once() {
        let mut state = RedstoneState::new();
        assert!(state.update_power(true, true));
        assert!(!state.update_power(true, true));
        assert!(state.is_powered(true));
        assert!(!state.was_powered(true));
        state.end_tick(true);
        assert!(state.was_powered(true));
        assert!(state.update_power(true, false));
        assert!(!state.is_powered(true));
        // Without redstone support the field never moves.
        let mut cold = RedstoneState::new();
        assert!(!cold.update_power(false, true));
        assert!(!cold.raw_powered());
    }
}
