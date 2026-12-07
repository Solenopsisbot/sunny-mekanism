// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! XP containment tile capability marker (`mekanism.common.lib.SupportsXpContainment`).

use mod_api::{PlayerRef, ServerHost};

/// Implemented by tiles/handlers that can retain and release stored experience to a player
/// (`mekanism.common.lib.SupportsXpContainment`).
pub trait SupportsXpContainment {
    /// Returns whether this handler supports containing experience (or has the corresponding upgrade
    /// installed).
    fn has_xp_containment(&self) -> bool {
        true
    }

    /// Releases stored experience to `player`.
    fn pop_experience(&mut self, host: &mut dyn ServerHost, player: PlayerRef);
}
