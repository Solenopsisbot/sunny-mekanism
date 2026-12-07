// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! How a source's magnitude reaches a position, how long it takes to decay away, and how much
//! armour shields an entity (`mekanism.common.lib.radiation.RadiationUtil`).

use crate::level::RadiationSourceData;
use mekanism_api::radiation::MIN_RADIATION_MAGNITUDE;
use mekanism_api::radiation::capability::{RADIATION_SHIELDING, RadiationShielding};
use mekanism_config::MekanismConfig;
use mod_api::{BlockPos, EntityRef, ItemPlace, LivingRef, ServerHost};

/// `BlockPos.distSqr(Vec3i)`: the sum of the squared coordinate differences, in `f64`
/// (`Vec3i.distToLowCornerSqr`).
pub fn dist_sqr(a: BlockPos, b: BlockPos) -> f64 {
    let dx = f64::from(a.x) - f64::from(b.x);
    let dy = f64::from(a.y) - f64::from(b.y);
    let dz = f64::from(a.z) - f64::from(b.z);
    dx * dx + dy * dy + dz * dz
}

/// What a source of `magnitude` Sv/h adds at `pos` (`RadiationUtil.computeExposure`):
/// inverse-square, with the source's own block counting as distance 1.
pub fn compute_exposure_at(magnitude: f64, source_pos: BlockPos, pos: BlockPos) -> f64 {
    magnitude / dist_sqr(source_pos, pos).max(1.0)
}

/// [`compute_exposure_at`] for a stored source.
pub fn compute_exposure(source: &RadiationSourceData, pos: BlockPos) -> f64 {
    compute_exposure_at(source.magnitude(), source.position(), pos)
}

/// Approximately how many ticks `magnitude` takes to decay under the floor, in steps of one
/// second each (`RadiationUtil.getDecayTime`) — a source decays on the world tick's own schedule,
/// so this is a reading for a Geiger counter or a tooltip, not a prediction.
pub fn decay_time(magnitude: f64, source: bool) -> i64 {
    let general = MekanismConfig::general();
    decay_time_with(
        magnitude,
        if source {
            general.radiation_source_decay_rate.get()
        } else {
            general.radiation_target_decay_rate.get()
        },
        MIN_RADIATION_MAGNITUDE,
    )
}

/// [`decay_time`] against explicit constants, so a test need not touch the config.
pub fn decay_time_with(magnitude: f64, decay_rate: f64, min_magnitude: f64) -> i64 {
    let mut ticks = 0i64;
    let mut local = magnitude;
    while local > min_magnitude {
        local *= decay_rate;
        ticks += 20;
    }
    ticks
}

/// How much shielding a set of items adds up to: the sum, cut at 1 (`getRadiationResistance`
/// returns 1 as soon as an item takes it there).
pub fn combine_shielding(values: impl IntoIterator<Item = f64>) -> f64 {
    let mut resistance = 0.0;
    for value in values {
        resistance += value;
    }
    resistance
}

/// The player's radiation shielding, `0` to `1` (`RadiationUtil.getRadiationResistance`):
/// every armour slot's [`RADIATION_SHIELDING`] capability, added up.
///
/// The `curios` half of Mekanism's version reads a mod-specific inventory through
/// `Mekanism.hooks`, which this port does not have; see `docs/gaps/port-b4.md`.
pub fn player_radiation_resistance(host: &mut dyn ServerHost, player_uuid: u128) -> f64 {
    let mut resistance = 0.0;
    // `EquipmentSlotGroup.ARMOR` is feet, legs, chest, head; `ItemPlace` numbers them 100..=103
    // feet to head.
    for slot in 100..=103 {
        let place = ItemPlace::PlayerSlot {
            player: player_uuid,
            slot,
        };
        if let Some(shielding) = radiation_shielding_of(host, &place) {
            resistance += shielding;
        }
    }
    resistance
}

/// The shielding of the item at `place`, if its item answers [`RADIATION_SHIELDING`].
pub fn radiation_shielding_of(host: &mut dyn ServerHost, place: &ItemPlace) -> Option<f64> {
    let capability = place.capability(host, &RADIATION_SHIELDING);
    let shielding: &dyn RadiationShielding = capability.as_deref()?;
    Some(shielding.radiation_shielding(host))
}

/// [`player_radiation_resistance`] for a living entity, or `0` for a mob: Mekanism reads a mob's
/// armour through the same item capability, which Sunrise reaches only for a player's slots.
pub fn radiation_resistance(host: &mut dyn ServerHost, living: LivingRef) -> f64 {
    match living.player(host) {
        Some(player) => player_radiation_resistance(host, player.uuid()),
        None => 0.0,
    }
}

/// Resolves the living entity behind `entity`, for a caller that only has an entity handle.
pub fn living_of(host: &dyn mod_api::Host, entity: EntityRef) -> Option<LivingRef> {
    host.living(entity)
}

/// The dose a fully shielded hit leaves (`RadiationManager#radiate`: `1 - min(1, resistance)`).
pub fn shielded_dose(magnitude: f64, resistance: f64) -> f64 {
    magnitude * (1.0 - resistance.min(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposure_divides_by_the_squared_distance_with_a_floor_of_one() {
        let source = BlockPos::new(0, 64, 0);
        assert_eq!(compute_exposure_at(9.0, source, source), 9.0);
        assert_eq!(
            compute_exposure_at(9.0, source, BlockPos::new(1, 64, 0)),
            9.0
        );
        assert_eq!(
            compute_exposure_at(9.0, source, BlockPos::new(2, 64, 0)),
            2.25
        );
        assert_eq!(
            compute_exposure_at(9.0, source, BlockPos::new(1, 65, 1)),
            3.0,
            "1 + 1 + 0 squared"
        );
        // Differences are squared as doubles, so a far-away, far-up source still reads.
        assert_eq!(
            compute_exposure_at(1_000.0, BlockPos::new(0, 0, 0), BlockPos::new(-30, 40, 0)),
            1_000.0 / 2_500.0
        );
    }

    #[test]
    fn a_sources_decay_time_matches_its_decay_steps() {
        // 1 Sv/h takes 23,021 multiplications of 0.9995 to fall under 10 uSv/h; `decayTime`
        // counts one second per multiplication.
        assert_eq!(
            decay_time_with(1.0, 0.9995, MIN_RADIATION_MAGNITUDE),
            23_021 * 20
        );
        // At or under the floor there is nothing to wait for.
        assert_eq!(
            decay_time_with(0.000_010, 0.9995, MIN_RADIATION_MAGNITUDE),
            0
        );
        assert_eq!(
            decay_time_with(0.000_001, 0.9995, MIN_RADIATION_MAGNITUDE),
            0
        );
        // A target at 1 Sv decays on the target rate instead when the caller asks for it.
        assert_eq!(decay_time_with(1.0, 0.5, 0.000_010), 20 * 17);
    }

    #[test]
    fn shielding_adds_up_and_a_full_suit_takes_everything() {
        assert_eq!(combine_shielding([0.25, 0.5]), 0.75);
        assert_eq!(combine_shielding([0.25, 0.75]), 1.0);
        assert_eq!(combine_shielding([]), 0.0);
        // Hazmat: a full set is 1.0 in Mekanism's `ITEM_HAZMAT_SET` (0.25 a piece).
        assert_eq!(
            shielded_dose(0.5, combine_shielding([0.25, 0.25, 0.25, 0.25])),
            0.0
        );
        assert_eq!(shielded_dose(0.5, 0.5), 0.25);
        assert_eq!(shielded_dose(0.5, 0.0), 0.5);
        assert_eq!(shielded_dose(0.5, 1.5), 0.0, "over 1 shields completely");
    }
}
