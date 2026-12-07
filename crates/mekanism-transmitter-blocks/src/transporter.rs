// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The logistical transporter's shell: everything about a transporter that is *not* the pathfinder.
//!
//! Mekanism's `LogisticalTransporterBase` is one class holding both halves. Package E7 owns the second
//! half — [`PathfinderCache`], `TransporterStack`, `TransporterManager`, `TransitRequest` and the
//! per-tick transit loop — and this crate owns the first: the mode and colour rules, whether a face
//! offers an insert capability, the travel cost, what a running transit costs a tick, and the
//! diversion transporter's three-state control. The join is [`crate::logistical`], which implements
//! E7's traits over this crate's tile and network and keeps the per-level state Java holds in statics.

use mekanism_api::color_map::SupportsColorMap;
use mekanism_api::text::EnumColor;
use mekanism_transmitters::Kind;

pub use crate::connections::DiversionControl;
use crate::kind::TransmitterType;
use crate::tier::FamilyStats;

/// `RestrictiveTransporter.getCost`: a restrictive transporter is a thousand times as expensive to
/// route through as a basic one, which is what keeps paths short.
pub const RESTRICTIVE_COST: f64 = 1_000.0;

/// The travel cost of a transporter of `stats`'s tier (`LogisticalTransporterBase.getCost`):
/// `TransporterTier.ULTIMATE.getSpeed() / tier.getSpeed()`, so the basic transporter costs ten times
/// an ultimate one.
pub fn cost(stats: &FamilyStats) -> f64 {
    let speed = stats.speed.max(1);
    f64::from(crate::tier::transporter_base_speed(
        mekanism_api::tier::BaseTier::Ultimate,
    )) / f64::from(speed)
}

/// Whether a transporter of `stats`'s tier is a restrictive one, whose cost is fixed.
pub fn cost_of(kind: TransmitterType, stats: &FamilyStats) -> f64 {
    if kind == TransmitterType::RestrictiveTransporter {
        RESTRICTIVE_COST
    } else {
        cost(stats)
    }
}

/// A transporter's colour as the block tint source's packed ARGB (`BlockTintSource`), white when it
/// has none (`LogisticalTransporterBlockTintSource.colorInWorld`).
pub fn tint(colour: Option<EnumColor>) -> u32 {
    match colour {
        Some(colour) => colour.packed_color(),
        None => 0xFFFF_FFFF,
    }
}

/// `LogisticalTransporterBase.handlesRedstone`: never.
pub const fn handles_redstone() -> bool {
    false
}

/// `LogisticalTransporterBase.getCost`'s family: whether `kind` is a transporter at all.
pub const fn is_transporter(kind: TransmitterType) -> bool {
    matches!(
        kind,
        TransmitterType::LogisticalTransporter
            | TransmitterType::RestrictiveTransporter
            | TransmitterType::DiversionTransporter
    )
}

/// `TileEntityLogisticalTransporterBase.sideChanged`'s rule: a side's capability changes only when
/// it moves between "offers an insert" and "does not".
///
/// Java's condition is a pair of comparisons against `PUSH` and `NONE`, because those are the two
/// modes that do not accept; every other mode does. Answers whether the face's capability must be
/// invalidated, and `Some(true)` also for a face that must be re-offered.
pub fn capability_changed(
    old: mekanism_transmitters::Mode,
    new: mekanism_transmitters::Mode,
) -> bool {
    let before = old.can_accept();
    let after = new.can_accept();
    before != after
}

/// The family a transporter belongs to (always [`Kind::Item`]), for a caller that has a `Kind`.
pub const fn family() -> Kind {
    Kind::Item
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tier::spec_for;
    use mekanism_api::tier::BaseTier;
    use mekanism_transmitters::Mode;

    #[test]
    fn a_basic_transporter_costs_ten_times_an_ultimate_one() {
        // `getCost()`: `ULTIMATE.getSpeed() / tier.getSpeed()`, speeds 5/10/20/50.
        let basic = cost(&spec_for(Kind::Item, BaseTier::Basic));
        let advanced = cost(&spec_for(Kind::Item, BaseTier::Advanced));
        let ultimate = cost(&spec_for(Kind::Item, BaseTier::Ultimate));
        assert_eq!(basic, 10.0);
        assert_eq!(advanced, 5.0);
        assert_eq!(ultimate, 1.0);
        assert_eq!(
            cost_of(
                TransmitterType::RestrictiveTransporter,
                &spec_for(Kind::Item, BaseTier::Basic)
            ),
            1_000.0
        );
        assert_eq!(
            cost_of(
                TransmitterType::LogisticalTransporter,
                &spec_for(Kind::Item, BaseTier::Basic)
            ),
            10.0
        );
    }

    #[test]
    fn an_uncoloured_transporter_draws_white() {
        // `LogisticalTransporterBlockTintSource`: `CommonColors.WHITE` when there is no colour.
        assert_eq!(tint(None), 0xFFFF_FFFF);
        assert_eq!(tint(Some(EnumColor::White)), 0xFFFF_FFFF);
        assert_ne!(tint(Some(EnumColor::Red)), 0xFFFF_FFFF);
    }

    #[test]
    fn only_the_insert_capability_face_flips() {
        // `TileEntityLogisticalTransporterBase.sideChanged`: only a move between an accepting and a
        // non-accepting mode changes the exposed capability.
        assert!(capability_changed(Mode::None, Mode::Pull));
        assert!(capability_changed(Mode::Push, Mode::Normal));
        assert!(
            !capability_changed(Mode::Push, Mode::None),
            "both refuse inserts"
        );
        assert!(
            !capability_changed(Mode::Normal, Mode::Pull),
            "both accept inserts"
        );
    }

    #[test]
    fn only_the_three_transporters_are_transporters() {
        assert!(!is_transporter(TransmitterType::UniversalCable));
        assert!(is_transporter(TransmitterType::LogisticalTransporter));
        assert!(is_transporter(TransmitterType::RestrictiveTransporter));
        assert!(is_transporter(TransmitterType::DiversionTransporter));
        assert!(!handles_redstone(), "a transporter never handles redstone");
        assert_eq!(family(), Kind::Item);
    }
}
