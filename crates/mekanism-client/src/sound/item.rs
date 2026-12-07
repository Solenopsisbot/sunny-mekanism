// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The six concrete player sounds (`client/sound/*Sound.java`): their events and their
//! `shouldPlaySound` predicates.
//!
//! None of these owns a sound engine handle in the port: a `PlayerSound` is
//! [`PlayerSoundState`](crate::sound::PlayerSoundState) plus the event id, and the caller plays and
//! follows it through the mod API. What the classes decide, and what is here, is *whether* the
//! sound should be audible this tick — which for the flamethrower is a four-way decision between
//! the two hands.

/// `MekanismSounds.FLAMETHROWER_IDLE` (`item.flamethrower.idle`).
pub const FLAMETHROWER_IDLE_SOUND: &str = "mekanism:item.flamethrower.idle";
/// `MekanismSounds.FLAMETHROWER_ACTIVE` (`item.flamethrower.active`).
pub const FLAMETHROWER_ACTIVE_SOUND: &str = "mekanism:item.flamethrower.active";
/// `MekanismSounds.SCUBA_MASK` (`item.scuba_mask`).
pub const SCUBA_MASK_SOUND: &str = "mekanism:item.scuba_mask";
/// `MekanismSounds.JETPACK` (`item.jetpack`).
pub const JETPACK_SOUND: &str = "mekanism:item.jetpack";
/// `MekanismSounds.GRAVITATIONAL_MODULATION_UNIT` (`item.gravitational_modulation_unit`).
pub const GRAVITATIONAL_MODULATION_SOUND: &str = "mekanism:item.gravitational_modulation_unit";

/// Which hand an item is in (`InteractionHand`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hand {
    /// `InteractionHand.MAIN_HAND`.
    MainHand,
    /// `InteractionHand.OFF_HAND`.
    OffHand,
}

impl Hand {
    /// The other hand (`usedHand == MAIN_HAND ? OFF_HAND : MAIN_HAND`).
    pub const fn other(self) -> Self {
        match self {
            Self::MainHand => Self::OffHand,
            Self::OffHand => Self::MainHand,
        }
    }
}

/// What the client read off a player for the flamethrower sounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlamethrowerUse {
    /// `Player.isUsingItem()`.
    pub using_item: bool,
    /// `Player.getUsedItemHand()`.
    pub used_hand: Hand,
    /// `player.getItemInHand(getUsedItemHand()).getItem() instanceof ItemFlamethrower`.
    pub used_hand_is_flamethrower: bool,
    /// `ItemFlamethrower.isIdleFlamethrower(player, MAIN_HAND)`: a flamethrower with gas in the
    /// main hand.
    pub main_is_idle_flamethrower: bool,
    /// `ItemFlamethrower.isIdleFlamethrower(player, OFF_HAND)`.
    pub off_is_idle_flamethrower: bool,
}

impl FlamethrowerUse {
    /// An idle flamethrower in `hand` (`ItemFlamethrower.isIdleFlamethrower`).
    pub fn idle_in(&self, hand: Hand) -> bool {
        match hand {
            Hand::MainHand => self.main_is_idle_flamethrower,
            Hand::OffHand => self.off_is_idle_flamethrower,
        }
    }
}

/// `FlamethrowerSoundActive.shouldPlaySound`: the player is using a flamethrower, whichever hand
/// it is in.
pub fn active_plays(use_state: FlamethrowerUse) -> bool {
    use_state.using_item && use_state.used_hand_is_flamethrower
}

/// `FlamethrowerSoundIdle.shouldPlaySound`.
///
/// While a flamethrower is in use the idle sound is off; while something else is in use only the
/// other hand is considered; and with nothing in use either hand may be an idle flamethrower.
/// `SoundHandler.startFlamethrowerSound` starts both sounds and leaves it to these predicates,
/// so exactly one of them can ever be audible.
pub fn idle_plays(use_state: FlamethrowerUse) -> bool {
    if use_state.using_item {
        if use_state.used_hand_is_flamethrower {
            // The used item is a flamethrower, so the idle sound must not play.
            return false;
        }
        // The used item is not a flamethrower: only the other hand can be idling.
        return use_state.idle_in(use_state.used_hand.other());
    }
    use_state.main_is_idle_flamethrower || use_state.off_is_idle_flamethrower
}

/// The player facts the other three sounds read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerItemState {
    /// `Mekanism.playerState.isJetpackOn(player)`.
    pub jetpack_on: bool,
    /// `ClientTickHandler.isScubaMaskOn(player)`.
    pub scuba_mask_on: bool,
    /// `ClientTickHandler.isGravitationalModulationOn(player)`.
    pub gravitational_modulation_on: bool,
}

/// `JetpackSound.shouldPlaySound`.
pub fn jetpack_plays(state: PlayerItemState) -> bool {
    state.jetpack_on
}

/// `ScubaMaskSound.shouldPlaySound`.
pub fn scuba_mask_plays(state: PlayerItemState) -> bool {
    state.scuba_mask_on
}

/// `GravitationalModulationSound.shouldPlaySound`.
pub fn gravitational_modulation_plays(state: PlayerItemState) -> bool {
    state.gravitational_modulation_on
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bare() -> FlamethrowerUse {
        FlamethrowerUse {
            using_item: false,
            used_hand: Hand::MainHand,
            used_hand_is_flamethrower: false,
            main_is_idle_flamethrower: false,
            off_is_idle_flamethrower: false,
        }
    }

    #[test]
    fn the_active_sound_needs_a_flamethrower_in_use() {
        let mut use_state = bare();
        assert!(!active_plays(use_state));
        // A flamethrower in the hand is not enough: it must be the item in use.
        use_state.main_is_idle_flamethrower = true;
        assert!(!active_plays(use_state));
        use_state.using_item = true;
        use_state.used_hand_is_flamethrower = true;
        assert!(active_plays(use_state));
        // The off hand counts the same.
        use_state.used_hand = Hand::OffHand;
        assert!(active_plays(use_state));
    }

    #[test]
    fn an_idle_flamethrower_plays_only_while_nothing_is_in_use() {
        let mut use_state = bare();
        assert!(!idle_plays(use_state));
        use_state.main_is_idle_flamethrower = true;
        assert!(idle_plays(use_state));
        use_state.off_is_idle_flamethrower = true;
        assert!(idle_plays(use_state));
    }

    #[test]
    fn a_flamethrower_in_use_silences_the_idle_sound() {
        // `FlamethrowerSoundIdle`: using a flamethrower returns false outright, even though the
        // stack is a flamethrower with gas.
        let use_state = FlamethrowerUse {
            using_item: true,
            used_hand: Hand::MainHand,
            used_hand_is_flamethrower: true,
            main_is_idle_flamethrower: true,
            off_is_idle_flamethrower: true,
        };
        assert!(!idle_plays(use_state));
    }

    #[test]
    fn using_something_else_only_checks_the_other_hand() {
        // The used item is not a flamethrower, so a main-hand flamethrower must not idle while
        // the main hand is busy; the off hand does.
        let mut use_state = FlamethrowerUse {
            using_item: true,
            used_hand: Hand::MainHand,
            used_hand_is_flamethrower: false,
            main_is_idle_flamethrower: true,
            off_is_idle_flamethrower: false,
        };
        assert!(!idle_plays(use_state));
        use_state.off_is_idle_flamethrower = true;
        assert!(idle_plays(use_state));
        // Mirror image: using an off-hand item leaves the main hand free.
        let use_state = FlamethrowerUse {
            using_item: true,
            used_hand: Hand::OffHand,
            used_hand_is_flamethrower: false,
            main_is_idle_flamethrower: true,
            off_is_idle_flamethrower: false,
        };
        assert!(idle_plays(use_state));
    }

    #[test]
    fn a_flamethrower_without_gas_is_not_idle() {
        // `isIdleFlamethrower` requires `hasChemical`; the caller resolves that, so an empty tank
        // reads as false and neither hand sounds.
        let use_state = FlamethrowerUse {
            using_item: false,
            used_hand: Hand::MainHand,
            used_hand_is_flamethrower: false,
            main_is_idle_flamethrower: false,
            off_is_idle_flamethrower: false,
        };
        assert!(!idle_plays(use_state));
        assert!(!active_plays(use_state));
    }

    #[test]
    fn the_three_armour_sounds_read_their_own_flag() {
        let state = PlayerItemState {
            jetpack_on: true,
            scuba_mask_on: false,
            gravitational_modulation_on: false,
        };
        assert!(jetpack_plays(state));
        assert!(!scuba_mask_plays(state));
        assert!(!gravitational_modulation_plays(state));
        let state = PlayerItemState {
            jetpack_on: false,
            scuba_mask_on: true,
            gravitational_modulation_on: true,
        };
        assert!(!jetpack_plays(state));
        assert!(scuba_mask_plays(state));
        assert!(gravitational_modulation_plays(state));
    }
}
