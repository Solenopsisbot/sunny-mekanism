// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The GUI actions this package answers (package C5's payload enums).
//!
//! `PacketGuiInteract` carries one `GuiInteraction` and an extra integer; the tile at the packet's
//! position decides what it means. Java's tiles each override `consume(level, player, extra)` and
//! switch on the interaction. The port splits that in two: [`MinerAction`] and
//! [`AssemblerAction`] are the actions for these two machines, and the machine's part applies one
//! with the method named on it. The payload handler itself
//! (`crates/mekanism-network/src/to_server/gui.rs`, its arms marked `LATER(C3/C4/E3b/…)`) resolves
//! the tile and calls these.
//!
//! Anything another machine owns (`CONTAINER_TRACK_*`, the QIO, sorter, laser and security arms)
//! is `None` here.

use mekanism_network::to_server::gui::GuiInteraction;

use crate::assemblicator::FormulaicAssemblicator;
use crate::miner::DigitalMiner;

/// An action a digital miner's screen asked for (`TileEntityDigitalMiner.consume`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MinerAction {
    /// Start the search and mining (`START_BUTTON`).
    Start,
    /// Stop mining (`STOP_BUTTON`).
    Stop,
    /// Stop and clear the search (`RESET_BUTTON`).
    Reset,
    /// Toggle inverse mode (`INVERSE_BUTTON`).
    ToggleInverse,
    /// Toggle whether inverse mode requires a replacement
    /// (`INVERSE_REQUIRES_REPLACEMENT_BUTTON`).
    ToggleInverseRequiresReplacement,
    /// Toggle silk touch (`SILK_TOUCH_BUTTON`).
    ToggleSilkTouch,
    /// Toggle auto eject (`AUTO_EJECT_BUTTON`).
    ToggleAutoEject,
    /// Toggle auto pull (`AUTO_PULL_BUTTON`).
    ToggleAutoPull,
    /// Set the radius (`SET_RADIUS`, the extra is the radius).
    SetRadius(i32),
    /// Set the lowest Y (`SET_MIN_Y`, the extra is the level).
    SetMinY(i32),
    /// Set the highest Y (`SET_MAX_Y`, the extra is the level).
    SetMaxY(i32),
}

impl MinerAction {
    /// The action `interaction` names for a miner, `None` when it belongs to another machine.
    pub const fn of(interaction: GuiInteraction, extra: i32) -> Option<Self> {
        match interaction {
            GuiInteraction::StartButton => Some(Self::Start),
            GuiInteraction::StopButton => Some(Self::Stop),
            GuiInteraction::ResetButton => Some(Self::Reset),
            GuiInteraction::InverseButton => Some(Self::ToggleInverse),
            GuiInteraction::InverseRequiresReplacementButton => {
                Some(Self::ToggleInverseRequiresReplacement)
            }
            GuiInteraction::SilkTouchButton => Some(Self::ToggleSilkTouch),
            GuiInteraction::AutoEjectButton => Some(Self::ToggleAutoEject),
            GuiInteraction::AutoPullButton => Some(Self::ToggleAutoPull),
            GuiInteraction::SetRadius => Some(Self::SetRadius(extra)),
            GuiInteraction::SetMinY => Some(Self::SetMinY(extra)),
            GuiInteraction::SetMaxY => Some(Self::SetMaxY(extra)),
            _ => None,
        }
    }

    /// Applies the actions the miner answers without a level or a host: the toggles. The others
    /// need the search or the level's build range and are applied by the caller
    /// (`DigitalMiner::start`, `reset`, `set_radius_from_packet`, …).
    ///
    /// Returns whether the action was one of those toggles.
    pub fn apply_toggle(self, miner: &mut DigitalMiner) -> bool {
        match self {
            Self::ToggleInverse => miner.toggle_inverse(),
            Self::ToggleInverseRequiresReplacement => miner.toggle_inverse_requires_replacement(),
            Self::ToggleSilkTouch => miner.toggle_silk_touch(),
            Self::ToggleAutoEject => miner.toggle_auto_eject(),
            Self::ToggleAutoPull => miner.toggle_auto_pull(),
            _ => return false,
        }
        true
    }
}

/// An action a formulaic assemblicator's screen asked for
/// (`TileEntityFormulaicAssemblicator.consume`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssemblerAction {
    /// Encode the grid into the formula item (`ENCODE_FORMULA`).
    EncodeFormula,
    /// Toggle stock control (`STOCK_CONTROL_BUTTON`).
    ToggleStockControl,
    /// Craft one item (`CRAFT_SINGLE`).
    CraftSingle,
    /// Craft everything that fits (`CRAFT_ALL`).
    CraftAll,
    /// Empty the grid into the input slots (`EMPTY_GRID`).
    EmptyGrid,
    /// Fill the grid from the formula (`FILL_GRID`).
    FillGrid,
    /// Step the machine's mode (`NEXT_MODE`).
    NextMode,
    /// Step the machine's mode the other way (`PREVIOUS_MODE`).
    PreviousMode,
}

impl AssemblerAction {
    /// The action `interaction` names for an assembler, `None` for another machine's.
    pub const fn of(interaction: GuiInteraction) -> Option<Self> {
        match interaction {
            GuiInteraction::EncodeFormula => Some(Self::EncodeFormula),
            GuiInteraction::StockControlButton => Some(Self::ToggleStockControl),
            GuiInteraction::CraftSingle => Some(Self::CraftSingle),
            GuiInteraction::CraftAll => Some(Self::CraftAll),
            GuiInteraction::EmptyGrid => Some(Self::EmptyGrid),
            GuiInteraction::FillGrid => Some(Self::FillGrid),
            GuiInteraction::NextMode => Some(Self::NextMode),
            GuiInteraction::PreviousMode => Some(Self::PreviousMode),
            _ => None,
        }
    }
}

/// The machine a clicked tab asks to open (`ClickedTileButton::DigitalMinerConfig`), for the
/// payload handler's `BACK_BUTTON` / `DIGITAL_MINER_CONFIG` arms.
pub const MINER_CONFIG_WINDOW: mekanism_network::to_server::button::ClickedTileButton =
    mekanism_network::to_server::button::ClickedTileButton::DigitalMinerConfig;

/// The assembler's current mode after an action, for a caller that wants to know (`nextMode`).
pub fn assembler_mode(assembler: &FormulaicAssemblicator) -> bool {
    assembler.auto_mode()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The miner's screen arms are the miner's, and the assembler's are the assembler's; a
    /// machine never answers another's (`GuiInteraction.consume`'s per-tile switch).
    #[test]
    fn each_machine_answers_only_its_own_arms() {
        assert_eq!(
            MinerAction::of(GuiInteraction::SetRadius, 12),
            Some(MinerAction::SetRadius(12))
        );
        assert_eq!(
            MinerAction::of(GuiInteraction::SilkTouchButton, 0),
            Some(MinerAction::ToggleSilkTouch)
        );
        assert_eq!(MinerAction::of(GuiInteraction::CraftSingle, 0), None);
        assert_eq!(
            AssemblerAction::of(GuiInteraction::CraftSingle),
            Some(AssemblerAction::CraftSingle)
        );
        assert_eq!(AssemblerAction::of(GuiInteraction::SetRadius), None);
        assert_eq!(
            MinerAction::of(GuiInteraction::AutoEjectButton, 0),
            Some(MinerAction::ToggleAutoEject)
        );
    }

    /// A toggle changes the miner and needs nothing else; a start or a reset needs the search, so
    /// the toggle path declines it.
    #[test]
    fn only_the_toggles_apply_without_a_level() {
        let mut miner = DigitalMiner::new();
        assert!(!miner.inverse());
        assert!(MinerAction::ToggleInverse.apply_toggle(&mut miner));
        assert!(miner.inverse());
        assert!(!MinerAction::Start.apply_toggle(&mut miner));
    }
}
