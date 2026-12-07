// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Robit's energy: the travelling cost, the damage drain and the charging rate limit.
//!
//! A Robit carries a `VariableCapacityEnergyContainer` whose capacity is
//! `[gear] robit.maxEnergy` (default 1,000) and whose charging is rate limited to
//! `[gear] robit.chargeRate` percent of that capacity per tick
//! (`EntityRobit(EntityType, Level)`, `MekanismConfig.gear.robitChargeRate`/`robitMaxEnergy`).
//!
//! Three costs come out of it, each ported here as the arithmetic Java runs:
//!
//! - travelling: `Mth.ceil(1.5 * Math.sqrt(distanceToSqr(xo, yo, zo)))` every tick the owner is
//!   further than 2 blocks away and a path is still running (`baseTick`);
//! - being hit: `1000 * damageContainer.getNewDamage()`, clamped to an `int` (`onDamageTaken`);
//! - smelting: the energized smelter's per-tick usage, out of [`crate::smelting`].

use mekanism_api::math::clamp_to_int;
use mekanism_api::transaction::{SharedRateLimitTracker, internal_bypass_rate_limit};
use mekanism_config::CachedLongValue;
use mekanism_util::energy::calculate_rate;

/// The energy a Robit spends per tick travelling, from the distance it moved since the previous
/// tick (`getRoundedTravelEnergy`: `Mth.ceil(1.5 * Math.sqrt(distanceToSqr(xo, yo, zo)))`).
pub fn travel_cost(distance_sqr: f64) -> i32 {
    // `Mth.ceil` is Java's `(int) Math.ceil`, which saturates rather than wrapping.
    clamp_to_int((1.5 * distance_sqr.max(0.0).sqrt()).ceil())
}

/// The energy one hit drains (`onDamageTaken`): `MathUtils.clampToInt(1_000 * newDamage)`.
///
/// `new_damage` is the damage the hit will deal after the event, so a hit reduced to nothing
/// drains nothing.
pub fn damage_drain(new_damage: f32) -> i32 {
    clamp_to_int(1_000.0 * f64::from(new_damage))
}

/// The Robit's energy settings, from `[gear] robit` (`MekanismConfig.gear.robitMaxEnergy` and
/// `robitChargeRate`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RobitEnergyRules {
    /// The container's capacity (`robitMaxEnergy`, default 1,000).
    pub capacity: i64,
    /// The charge rate as a percentage of the capacity per tick (`robitChargeRate`, default 1.0).
    pub charge_rate: f64,
}

impl RobitEnergyRules {
    /// The rules a config value pair holds.
    pub fn new(capacity: i64, charge_rate: f64) -> Self {
        Self {
            capacity,
            charge_rate,
        }
    }

    /// The configured rules (`MekanismConfig.gear.robitMaxEnergy` and
    /// `MekanismConfig.gear.robitChargeRate`).
    pub fn from_config() -> Self {
        let gear = mekanism_config::MekanismConfig::gear();
        Self::from_values(&gear.robit_max_energy, &gear.robit_charge_rate)
    }

    /// The rules two config values hold, read the way Java's cached config values are.
    pub fn from_values(
        max_energy: &CachedLongValue,
        charge_rate: &mekanism_config::CachedDoubleValue,
    ) -> Self {
        Self::new(max_energy.get_or_default(), charge_rate.get_or_default())
    }

    /// The energy a tick may charge, `EnergyUtils.calculateRate(chargeRate, maxEnergy)`: the
    /// percentage of the capacity, floored at one.
    pub fn rate_per_tick(&self) -> i32 {
        calculate_rate(self.charge_rate, self.capacity)
    }

    /// The rate limit tracker the container charges through
    /// (`ITransactionHelper.createInternalBypassRateLimit`): internal automation — the Robit's own
    /// charging — is bypassed, so a chargepad's push is what is limited.
    pub fn rate_limiter(
        &self,
        game_time: impl Fn() -> i64 + Send + Sync + 'static,
    ) -> SharedRateLimitTracker {
        let rate = self.rate_per_tick();
        internal_bypass_rate_limit(game_time, move || rate)
    }
}

/// What one tick of the Robit's own accounting spends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RobitSpend {
    /// The energy the travelling cost asked for, before the container's own limit.
    pub travel: i32,
    /// The energy the hit asked for.
    pub damage: i32,
}

impl RobitSpend {
    /// The travel cost of this tick, when the owner is far enough away and a path is running
    /// (`baseTick`: `distanceToSqr(owner) > 4 && !getNavigation().isDone() && !energyContainer.isEmpty()`).
    ///
    /// `distance_sqr` is `distanceToSqr(xo, yo, zo)`: the squared distance from the owner to the
    /// position the Robit had at the start of the tick, which is what vanilla's
    /// `distanceToSqr(double, double, double)` measures.
    pub fn travel(
        distance_sqr: f64,
        owned_and_following: bool,
        navigation_running: bool,
        empty: bool,
    ) -> i32 {
        if owned_and_following && distance_sqr > 4.0 && navigation_running && !empty {
            travel_cost(distance_sqr)
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_travel_cost_is_one_and_a_half_times_the_root_rounded_up() {
        // getRoundedTravelEnergy: Mth.ceil(1.5 * sqrt(distanceToSqr(xo, yo, zo))).
        assert_eq!(travel_cost(0.0), 0);
        // A two-block move: 1.5 * 2 = 3.
        assert_eq!(travel_cost(4.0), 3);
        // Five blocks: 1.5 * 5 = 7.5, rounded up to 8.
        assert_eq!(travel_cost(25.0), 8);
        // Nine blocks: 1.5 * 3 = 4.5, up to 5.
        assert_eq!(travel_cost(9.0), 5);
        // A hundred blocks: 1.5 * 100 = 150 (`EntityRobit.java:281`).
        assert_eq!(travel_cost(10_000.0), 150);
        // A negative distance is treated as zero, and Java saturates rather than wrapping.
        assert_eq!(travel_cost(-1.0), 0);
        assert_eq!(travel_cost(f64::MAX), i32::MAX);
    }

    #[test]
    fn a_hit_drains_a_thousand_energy_a_point_of_damage() {
        // onDamageTaken: MathUtils.clampToInt(1_000 * damageContainer.getNewDamage()).
        assert_eq!(damage_drain(1.0), 1_000);
        assert_eq!(damage_drain(0.5), 500);
        assert_eq!(damage_drain(2.5), 2_500);
        assert_eq!(damage_drain(0.0), 0);
        assert_eq!(damage_drain(1e30), i32::MAX);
    }

    #[test]
    fn the_charge_rate_is_the_configured_percentage_of_the_capacity() {
        // [gear] robit.chargeRate 1.0 and robit.maxEnergy 1_000 by default: 10 a tick.
        let rules = RobitEnergyRules::new(1_000, 1.0);
        assert_eq!(rules.rate_per_tick(), 10);
        // The rate is floored at one, so a slow charge still moves something.
        assert_eq!(RobitEnergyRules::new(10, 0.5).rate_per_tick(), 1);
        assert_eq!(RobitEnergyRules::new(10_000, 5.0).rate_per_tick(), 500);
        assert_eq!(RobitEnergyRules::from_config().capacity, 1_000);
        assert_eq!(RobitEnergyRules::from_config().charge_rate, 1.0);
    }

    #[test]
    fn travelling_is_only_charged_while_following_a_distant_owner_on_a_path() {
        // baseTick: distanceToSqr > 4 && !isDone() && !empty.
        assert_eq!(RobitSpend::travel(25.0, true, true, false), 8);
        assert_eq!(
            RobitSpend::travel(4.0, true, true, false),
            0,
            "two blocks is not far"
        );
        assert_eq!(
            RobitSpend::travel(25.0, false, true, false),
            0,
            "not following"
        );
        assert_eq!(
            RobitSpend::travel(25.0, true, false, false),
            0,
            "no path running"
        );
        assert_eq!(
            RobitSpend::travel(25.0, true, true, true),
            0,
            "empty container"
        );
    }
}
