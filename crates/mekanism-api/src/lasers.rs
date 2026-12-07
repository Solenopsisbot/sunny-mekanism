// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Laser armor dissipation and block receptor capabilities (`mekanism.api.lasers`).

use mod_api::{
    CapabilityKey, InvalidTransactionContext, ItemCapabilityKey, ServerHost, TransactionContext,
};

/// Block capability key for [`LaserReceptor`] (`mekanism:laser_receptor`).
pub const LASER_RECEPTOR: CapabilityKey<dyn LaserReceptor> =
    CapabilityKey::new("mekanism:laser_receptor");

/// Item capability key for [`LaserDissipation`] (`mekanism:laser_dissipation`).
pub const LASER_DISSIPATION: ItemCapabilityKey<dyn LaserDissipation> =
    ItemCapabilityKey::new("mekanism:laser_dissipation");

/// Item capability exposed on armor pieces to dissipate and/or refract laser energy
/// (`mekanism.api.lasers.ILaserDissipation`).
///
/// Damage reduction order:
/// 1. Shield an entity is blocking with
/// 2. Total dissipation percent of worn armor (capped at `1.0`)
/// 3. Total refraction percent of worn armor (capped at `1.0`)
pub trait LaserDissipation: Send + Sync {
    /// Fraction of a laser's energy dissipated across this armor piece (`0.0..=1.0`).
    fn dissipation_percent(&self, host: &mut dyn ServerHost) -> f32;

    /// Fraction of a laser's energy refracted through this armor piece (`0.0..=1.0`).
    fn refraction_percent(&self, host: &mut dyn ServerHost) -> f32;
}

/// Block capability exposed on block entities that react to being hit by a laser
/// (`mekanism.api.lasers.ILaserReceptor`).
pub trait LaserReceptor: Send + Sync {
    /// Receives up to `energy` from a laser inside `tx`, returning the amount actually accepted.
    fn receive_laser_energy(
        &self,
        host: &mut dyn ServerHost,
        energy: u32,
        tx: &TransactionContext,
    ) -> Result<u32, InvalidTransactionContext>;

    /// Returns `false` to prevent lasers from breaking this block.
    fn can_lasers_dig(&self, host: &mut dyn ServerHost) -> bool;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_key_names_match_mekanism() {
        assert_eq!(LASER_RECEPTOR.name, "mekanism:laser_receptor");
        assert_eq!(LASER_DISSIPATION.name, "mekanism:laser_dissipation");
    }
}
