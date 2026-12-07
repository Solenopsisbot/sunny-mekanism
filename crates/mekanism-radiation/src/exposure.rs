// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! An entity's accumulated dose: the capability Mekanism hangs on every living entity, and the
//! change detector that decides when a client needs a new reading
//! (`mekanism.common.lib.radiation.capability.RadiationEntity`, `PlayerExposure`).

use crate::manager::{RadiationManagerImpl, SharedRadiationManager};
use mekanism_api::radiation::capability::RadiationEntity;
use mod_api::{EntityRef, Holder, Host, ServerHost};

/// An entity's radiation dose, backed by the `mekanism:radiation` attachment
/// (`mekanism.common.lib.radiation.capability.RadiationEntity`).
pub struct RadiationEntityHandler {
    entity: EntityRef,
    holder: Holder,
    manager: SharedRadiationManager,
}

impl RadiationEntityHandler {
    pub(crate) fn open(
        manager: SharedRadiationManager,
        host: &dyn ServerHost,
        entity: EntityRef,
    ) -> Option<Self> {
        let holder = RadiationManagerImpl::holder_of(host, entity)?;
        Some(Self {
            entity,
            holder,
            manager,
        })
    }
}

impl RadiationEntity for RadiationEntityHandler {
    fn radiation(&self, host: &dyn Host) -> f64 {
        match self
            .manager
            .dose_key()
            .read(host, self.holder, |value| value.copied())
        {
            Ok(Some(value)) => value,
            Ok(None) => mekanism_api::radiation::BASELINE_RADIATION,
            Err(error) => {
                log::error!("reading radiation exposure: {error:?}");
                mekanism_api::radiation::BASELINE_RADIATION
            }
        }
    }

    fn radiate(&self, host: &mut dyn ServerHost, magnitude: f64) {
        if magnitude > 0.0 {
            let next = self.manager.dose(host, self.entity) + magnitude;
            self.set(host, next);
        }
    }

    fn decay(&self, host: &mut dyn ServerHost) {
        if let Err(error) = self.manager.try_decay_dose(host, self.entity) {
            log::error!("decaying radiation exposure: {error}");
        }
    }

    fn update(&self, host: &mut dyn ServerHost) {
        self.manager.update_dose_effects(host, self.entity);
    }

    fn set(&self, host: &mut dyn ServerHost, magnitude: f64) {
        self.manager.set_dose(host, self.entity, magnitude);
    }
}

/// The reading last sent to a player, and whether a new one is worth sending
/// (`PlayerExposure.PreviousRadiationData`).
///
/// Mekanism only re-syncs when the ambient level moved by at least the smallest unit the readout
/// currently shows — a hundredth of the SI prefix for the magnitude's decade — or when the number
/// of digits dropped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PreviousRadiationData {
    /// The level that was sent, Sv/h.
    pub magnitude: f64,
    /// `floor(log10(magnitude))`.
    pub power: i32,
    /// The smallest change worth showing at that decade, Sv/h.
    pub base: f64,
}

impl PreviousRadiationData {
    /// `Mth.floor(Math.log10(magnitude))`.
    pub fn power(magnitude: f64) -> i32 {
        magnitude.log10().floor() as i32
    }

    /// The data for a fresh reading of `magnitude`.
    pub fn of(magnitude: f64) -> Self {
        Self::data(magnitude, Self::power(magnitude))
    }

    fn data(magnitude: f64, power: i32) -> Self {
        // The readout uses SI prefixes, which step by 10^3; the client shows two decimals, so the
        // smallest unit it can display is 10^(siPower - 2).
        let si_power = power.div_euclid(3) * 3;
        Self {
            magnitude,
            power,
            base: 10f64.powi(si_power - 2),
        }
    }

    /// Whether `magnitude` needs a new sync, and what to remember if it does
    /// (`PreviousRadiationData#compareTo`).
    pub fn compare_to(previous: Option<&Self>, magnitude: f64) -> Option<Self> {
        let Some(previous) = previous else {
            // No cached value at all.
            return Some(Self::of(magnitude));
        };
        if (magnitude - previous.magnitude).abs() >= previous.base {
            // It moved by more than the smallest unit currently displayed.
            return Some(Self::of(magnitude));
        }
        if magnitude < previous.magnitude {
            let power = Self::power(magnitude);
            if power < previous.power {
                // The number of digits dropped: the readout changed even if the value barely did.
                return Some(Self::data(magnitude, power));
            }
        }
        None
    }
}

/// `PlayerExposure#tickServer`: one tick of exposure for a player.
pub fn tick_player(manager: &RadiationManagerImpl, host: &mut dyn ServerHost, player: EntityRef) {
    manager.tick_living(host, player);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shown_unit_steps_by_three_and_leaves_two_decimals() {
        // 0.05 Sv/h: floor(log10) = -2, the SI prefix is milli (10^-3), so 1e-5 is one hundredth
        // of a milli-sievert — the readout's last digit.
        let data = PreviousRadiationData::of(0.05);
        assert_eq!(data.power, -2);
        assert_eq!(data.base, 0.000_01);
        // 1 Sv/h: power 0, SI prefix 1, last digit 0.01.
        assert_eq!(PreviousRadiationData::of(1.0).power, 0);
        assert_eq!(PreviousRadiationData::of(1.0).base, 0.01);
        // 1,000 Sv/h: power 3, SI prefix kilo (10^3), last digit 10.
        assert_eq!(PreviousRadiationData::of(1_000.0).power, 3);
        assert_eq!(PreviousRadiationData::of(1_000.0).base, 10.0);
        // Just under a decade still reads as the decade below.
        assert_eq!(PreviousRadiationData::of(0.0099).power, -3);
    }

    #[test]
    fn a_sync_happens_only_when_the_readout_would_change() {
        let previous = PreviousRadiationData::of(0.05);
        // Nothing cached: send.
        assert_eq!(
            PreviousRadiationData::compare_to(None, 0.05),
            Some(previous)
        );
        // A change smaller than the last visible digit, downward or upward: keep quiet.
        assert_eq!(
            PreviousRadiationData::compare_to(Some(&previous), 0.05 + 0.000_005),
            None
        );
        assert_eq!(
            PreviousRadiationData::compare_to(Some(&previous), 0.05 - 0.000_002),
            None
        );
        // A whole visible digit: send.
        assert_eq!(
            PreviousRadiationData::compare_to(Some(&previous), 0.05 + 0.000_01),
            Some(PreviousRadiationData::of(0.05 + 0.000_01))
        );
        // A drop over a decade boundary sends even for a tiny change.
        let at_boundary = PreviousRadiationData::of(0.010_001);
        assert_eq!(at_boundary.power, -2);
        let below = 0.009_999_9;
        assert_eq!(PreviousRadiationData::power(below), -3);
        assert_eq!(
            PreviousRadiationData::compare_to(Some(&at_boundary), below),
            Some(PreviousRadiationData::of(below))
        );
    }
}
