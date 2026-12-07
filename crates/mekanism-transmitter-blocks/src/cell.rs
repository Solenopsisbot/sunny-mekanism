// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! One transmitter tile's own state: what `Transmitter` keeps in fields, what it saves, and the
//! connection pass it runs.
//!
//! # Why the state is separate from the registry's cell
//!
//! Package E5's [`Cell`](mekanism_transmitters::Cell) is what the *graph* reads every tick: the six
//! modes, the two bitsets and the share. It is built from the tile, and it is not where a tile keeps
//! the flags that only its own behaviour reads — whether it reacts to redstone, its colour, a
//! diversion side's control, whether it is mid-upgrade. Those are [`TransmitterState`], saved with
//! the chunk and kept beside the network registry for the level.
//!
//! Mekanism keeps the modes in both places too: the tile's `connectionTypes` array is the truth and
//! the network asks the transmitter for them. The port keeps that direction: [`TransmitterState`]
//! is authoritative for the modes, and every change writes them through
//! [`LevelNetworks::set_modes`] so the graph follows.
//!
//! # Transient state
//!
//! `loaded` (`TileEntityTransmitter.loaded`), `upgrading` (`Transmitter.isUpgrading`) and the
//! redstone power cache (`redstoneSet`/`redstonePowered`) are runtime only: they are `#[doc(hidden)]`
//! fields with accessors, not part of [`crate::wire`]'s saved keys, exactly as Java leaves them out
//! of `write`.
use mekanism_api::text::EnumColor;
use mekanism_api::tier::BaseTier;
use mekanism_transmitters::{Kind, Mode};

pub use crate::connections::DiversionControl;
use crate::connections::{
    ConnectionRules, DiversionControl as Control, Neighbour, NeighbourView, contains_side,
};
use crate::kind::{TransmitterType, family, has_colour};
use crate::shape::SIDES;
use crate::tier::{FamilyStats, spec_for};

/// One transmitter tile's state, saved with its chunk.
#[derive(Clone, Debug, PartialEq)]
pub struct TransmitterState {
    /// Its kind, which is its family and its size.
    pub kind: TransmitterType,
    /// The block's base tier (`AttributeTier`'s `getBaseTier`), which resolves its numbers.
    pub tier: BaseTier,
    /// The six side modes (`Transmitter.connectionTypes`), `Direction` order.
    pub modes: [Mode; SIDES],
    /// `redstoneReactive`: the saved toggle a right-click flips.
    pub redstone_reactive: bool,
    /// A logistical transporter's colour (`LogisticalTransporter.color`), always `None` for the
    /// other kinds.
    pub colour: Option<EnumColor>,
    /// A diversion transporter's per-side control (`DiversionTransporter.modes`).
    pub diversion: [Control; SIDES],
    /// `isUpgrading`: the alloy upgrade has taken the share and is swapping the block.
    pub upgrading: bool,
    /// `loaded` (`TileEntityTransmitter.loaded`): the network registry knows this transmitter.
    pub loaded: bool,
    /// `redstoneSet`/`redstonePowered`: the power read, cached until the next neighbour change.
    pub redstone_powered: Option<bool>,
    /// `nextId`: the next in-flight stack id a transporter hands out.
    pub next_stack_id: i32,
    /// `delay`: ticks before the next pull attempt.
    pub pull_delay: i32,
    /// `delayCount`: how many failed pulls in a row, which grows the backoff.
    pub pull_backoff: i32,
    /// The registry id of the fluid or chemical this transmitter's cell holds
    /// (`minecraft:water`), kept because naming a fluid needs a `Host` and a chunk save has none
    /// (`docs/gaps/port-e6.md`). A chemical names itself from its resource; a fluid's name is
    /// recorded when the share is loaded or pulled.
    pub resource_name: Option<String>,
}

impl TransmitterState {
    /// A fresh state for a `kind` transmitter at `tier`: every side `NORMAL`, as
    /// `Transmitter.connectionTypes` starts, and no colour.
    pub fn new(kind: TransmitterType, tier: BaseTier) -> Self {
        Self {
            kind,
            tier,
            modes: [Mode::Normal; SIDES],
            redstone_reactive: false,
            colour: None,
            diversion: [Control::Disabled; SIDES],
            upgrading: false,
            loaded: false,
            redstone_powered: None,
            next_stack_id: 0,
            pull_delay: 0,
            pull_backoff: 0,
            resource_name: None,
        }
    }

    /// Its family.
    pub const fn family(&self) -> Kind {
        family(self.kind)
    }

    /// Its resolved numbers.
    pub fn stats(&self) -> FamilyStats {
        spec_for(self.family(), self.tier)
    }

    /// The `CellSpec` the registry wants for it.
    pub fn cell_spec(&self) -> mekanism_transmitters::CellSpec {
        self.stats().cell_spec()
    }

    /// `setConnectionTypesRaw`: every side's mode at once (a load or an upgrade), which is what
    /// keeps `hasPullSide` right.
    pub fn set_modes(&mut self, modes: [Mode; SIDES]) {
        self.modes = modes;
    }

    /// `setConnectionTypeRaw(side, type)`: one side's mode, answering whether it changed.
    pub fn set_mode(&mut self, side: usize, mode: Mode) -> bool {
        if self.modes[side] == mode {
            return false;
        }
        self.modes[side] = mode;
        true
    }

    /// `getConnectionTypeRaw(side)`.
    pub const fn mode(&self, side: usize) -> Mode {
        self.modes[side]
    }

    /// `hasPullSide`: whether any side pulls, which skips the six-side scan before a pull pass.
    pub fn has_pull_side(&self) -> bool {
        self.modes.contains(&Mode::Pull)
    }

    /// The sides in [`Mode::Pull`], `Direction` order.
    pub fn pull_sides(&self) -> impl Iterator<Item = usize> + '_ {
        (0..SIDES).filter(|side| self.modes[*side] == Mode::Pull)
    }

    /// `TileEntityTransmitter.canSendTo(side)` (`canExtract`): the mode's `canSendTo`.
    pub fn can_send_to(&self, side: usize) -> bool {
        self.modes[side].can_send_to()
    }

    /// `TileEntityTransmitter.canInsert(side)`: the mode's `canAccept`, and a diversion side's
    /// control requirement.
    pub fn can_insert(&self, side: usize) -> bool {
        let base = self.modes[side].can_accept();
        base && self.diversion[side].reqs_met(self.is_powered())
    }

    /// `Transmitter.getConnectionType(side)`: visible mode derived from `links` and `acceptors`.
    pub fn visible_mode(&self, side: usize, links: u8, acceptors: u8) -> Mode {
        self.rules(None).visible_type(side, links, acceptors)
    }

    /// `TileEntityTransmitter.canInsert(side)` (`TileEntityTransmitter.java:433-440`) with the
    /// cell's live connection bitsets.
    pub fn can_insert_with(&self, side: usize, links: u8, acceptors: u8) -> bool {
        self.visible_mode(side, links, acceptors).can_accept()
            && self.diversion[side].reqs_met(self.is_powered())
    }

    /// `TileEntityTransmitter.canExtract(side)` (`TileEntityTransmitter.java:423-430`) with the
    /// cell's live connection bitsets.
    pub fn can_extract_with(&self, side: usize, links: u8, acceptors: u8) -> bool {
        self.visible_mode(side, links, acceptors).can_send_to()
    }

    /// Whether an external capability caller may insert into `side`: refuses when redstone
    /// disables the transmitter or the face is `PUSH`/`NONE`, while treating a linked transmitter
    /// side as `NORMAL` (`TileEntityUniversalCable.java:36,45-47`, `TileEntityTransmitter.java:433-440`).
    pub fn can_accept_external(&self, side: usize, links: u8) -> bool {
        if self.is_redstone_activated() {
            return false;
        }
        let mode = if contains_side(links, side) {
            Mode::Normal
        } else {
            self.modes[side]
        };
        mode.can_accept() && self.diversion[side].reqs_met(self.is_powered())
    }

    /// The cached power level, reading `false` until the first neighbour change.
    pub const fn is_powered(&self) -> bool {
        matches!(self.redstone_powered, Some(true))
    }

    /// `setRedstoneState`: cache what the level says (the caller reads `hasNeighborSignal`).
    pub fn set_powered(&mut self, powered: bool) {
        self.redstone_powered = Some(powered);
    }

    /// `isRedstoneActivated`: a redstone-sensitive kind with the toggle on and power.
    pub fn is_redstone_activated(&self) -> bool {
        crate::kind::handles_redstone(self.kind) && self.redstone_reactive && self.is_powered()
    }

    /// The rules this state yields, with `buffer` (the transmitter's own share resource) and the
    /// acceptor-relevant colour.
    pub fn rules(&self, buffer: Option<mekanism_transmitters::Res>) -> ConnectionRules {
        ConnectionRules {
            kind: self.kind,
            modes: self.modes,
            handles_redstone: crate::kind::handles_redstone(self.kind),
            redstone_reactive: self.redstone_reactive,
            redstone_powered: self.is_powered(),
            diversion: if self.kind == TransmitterType::DiversionTransporter {
                Some(self.diversion)
            } else {
                None
            },
            colour: self.colour,
            buffer,
        }
    }

    /// `Transmitter.onRightClick`'s redstone half: flip the sensitivity, answering the new value.
    pub fn toggle_redstone(&mut self) -> bool {
        self.redstone_reactive = !self.redstone_reactive;
        self.redstone_reactive
    }

    /// `LogisticalTransporter.onConfigure`: the next colour in `TransporterUtils.increment`'s cycle,
    /// which wraps `null` → black → dark blue → … → bright pink → `null`.
    pub fn cycle_colour(&mut self) -> Option<EnumColor> {
        if !has_colour(self.kind) {
            return None;
        }
        self.colour = match self.colour {
            None => Some(EnumColor::Black),
            Some(colour) => {
                let next = colour as usize + 1;
                (next < EnumColor::ALL.len()).then(|| EnumColor::ALL[next])
            }
        };
        self.colour
    }

    /// A diversion side's control (`DiversionTransporter.modes[side]`).
    pub const fn diversion(&self, side: usize) -> Control {
        self.diversion[side]
    }

    /// `DiversionTransporter.updateMode`: set a side's control, answering whether it changed.
    pub fn set_diversion(&mut self, side: usize, control: Control) -> bool {
        if self.diversion[side] == control {
            return false;
        }
        self.diversion[side] = control;
        true
    }

    /// `Transmitter.startUpgrading`: mark the tile mid-upgrade and drop its network.
    pub fn start_upgrading(&mut self) {
        self.upgrading = true;
    }

    /// Records the id of the resource the cell holds (`setLastType`), so a save can write it.
    pub fn set_resource_name(&mut self, name: Option<String>) {
        self.resource_name = name;
    }

    /// The recorded resource id, if any.
    pub fn resource_name(&self) -> Option<&str> {
        self.resource_name.as_deref()
    }

    /// Whether an acceptor bit is set for `side` on the given bitset.
    pub const fn accepts_on(acceptors: u8, side: usize) -> bool {
        contains_side(acceptors, side)
    }
}

/// A neighbour view assembled from answers the caller already has: what kind of thing is on each
/// side, and what it holds.
///
/// The tile builds one from the level (a block entity lookup per side) and from the level's network
/// registry (another transmitter's kind, colour and buffer); a test builds one directly.
pub struct Neighbours<F> {
    /// Answers what is on a side; called at most six times a pass.
    pub at: F,
}

impl<F: FnMut(usize) -> Neighbour> NeighbourView for Neighbours<F> {
    fn neighbour(&mut self, side: usize) -> Neighbour {
        (self.at)(side)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::SIDES;

    fn cable() -> TransmitterState {
        TransmitterState::new(TransmitterType::UniversalCable, BaseTier::Basic)
    }

    #[test]
    fn a_fresh_transmitter_is_normal_on_every_side() {
        // `Transmitter.connectionTypes` starts as six NORMALs and `redstoneReactive` is false.
        let state = cable();
        assert_eq!(state.modes, [Mode::Normal; SIDES]);
        assert!(!state.redstone_reactive);
        assert!(!state.has_pull_side());
        assert_eq!(state.colour, None);
        assert_eq!(state.cell_spec().capacity, 8_000);
        assert!(state.can_insert(0), "a NORMAL side takes inserts");
    }

    #[test]
    fn only_a_pull_side_shows_up_in_the_pull_pass() {
        let mut state = cable();
        assert!(!state.has_pull_side());
        state.set_mode(4, Mode::Pull);
        assert!(state.has_pull_side());
        assert_eq!(state.pull_sides().collect::<Vec<_>>(), vec![4]);
        assert!(state.set_mode(4, Mode::Push));
        assert!(!state.has_pull_side());
        assert!(
            !state.set_mode(4, Mode::Push),
            "an unchanged mode changes nothing"
        );
    }

    #[test]
    fn redstone_sensitivity_only_bites_kinds_that_handle_redstone() {
        // `handlesRedstone` is false for the transporters, so `isRedstoneActivated` is too.
        let mut cable = cable();
        cable.toggle_redstone();
        assert!(cable.redstone_reactive);
        assert!(!cable.is_redstone_activated(), "no power yet");
        cable.set_powered(true);
        assert!(cable.is_redstone_activated());
        assert!(cable.can_send_to(0));
        let rules = cable.rules(None);
        assert!(rules.is_redstone_activated());
        assert!(
            !rules.can_connect(0),
            "a powered reactive cable connects nothing"
        );

        let mut transporter =
            TransmitterState::new(TransmitterType::LogisticalTransporter, BaseTier::Basic);
        transporter.toggle_redstone();
        transporter.set_powered(true);
        assert!(!transporter.is_redstone_activated());
        assert!(transporter.rules(None).can_connect(0));
    }

    #[test]
    fn a_transporter_colour_cycles_through_all_eighteen_and_back_to_none() {
        // `TransporterUtils.increment`: none → BLACK … → BRIGHT_PINK → none.
        let mut transporter =
            TransmitterState::new(TransmitterType::LogisticalTransporter, BaseTier::Basic);
        assert_eq!(transporter.colour, None);
        assert_eq!(transporter.cycle_colour(), Some(EnumColor::Black));
        let mut seen = 1;
        while let Some(colour) = transporter.cycle_colour() {
            assert_eq!(colour as usize, seen);
            seen += 1;
        }
        assert_eq!(seen, EnumColor::ALL.len());
        assert_eq!(transporter.colour, None, "the cycle wraps to no colour");
        // A kind without a colour never gets one.
        let mut cable = cable();
        assert_eq!(cable.cycle_colour(), None);
        assert_eq!(cable.colour, None);
    }

    #[test]
    fn diversion_controls_gate_inserts_per_side() {
        let mut diversion =
            TransmitterState::new(TransmitterType::DiversionTransporter, BaseTier::Basic);
        assert!(diversion.set_diversion(0, Control::High));
        assert!(!diversion.set_diversion(0, Control::High), "no change");
        diversion.set_powered(false);
        assert!(!diversion.can_insert(0), "HIGH needs power");
        assert!(diversion.can_insert(1), "DISABLED always accepts");
        diversion.set_powered(true);
        assert!(diversion.can_insert(0));
        assert!(diversion.rules(None).can_connect(0));
    }
}
