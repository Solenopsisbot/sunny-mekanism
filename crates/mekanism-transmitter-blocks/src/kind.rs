// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Which transmitter a block is: its kind, its family and its registry id.
//!
//! `TransmitterType` itself is package C1's (`mekanism_blocks::states`, from
//! `common/block/states/TransmitterType.java`), because the block state helper needs its size.
//! What belongs here is the mapping the transmitter packages need: a kind's network family
//! (`TransmissionType`), the registry suffix the tiered blocks share, and the tier prefix Mekanism
//! registers them under (`MekanismBlocks.registerTieredBlock`).

use mekanism_api::tier::BaseTier;
use mekanism_transmitters::Kind;

pub use mekanism_blocks::states::{TransmitterSize as Size, TransmitterType};

/// The five kinds Mekanism registers once per tier
/// (`MekanismBlocks.BASIC_UNIVERSAL_CABLE` …): a tier name, an underscore and the suffix here.
pub const TIERED_KINDS: [TransmitterType; 5] = [
    TransmitterType::UniversalCable,
    TransmitterType::MechanicalPipe,
    TransmitterType::PressurizedTube,
    TransmitterType::LogisticalTransporter,
    TransmitterType::ThermodynamicConductor,
];

/// The kind's network family (`TransmissionType`), which picks the network kind, the capability
/// and the config table its tier reads.
pub const fn family(kind: TransmitterType) -> Kind {
    match kind {
        TransmitterType::UniversalCable => Kind::Energy,
        TransmitterType::MechanicalPipe => Kind::Fluid,
        TransmitterType::PressurizedTube => Kind::Chemical,
        TransmitterType::LogisticalTransporter
        | TransmitterType::RestrictiveTransporter
        | TransmitterType::DiversionTransporter => Kind::Item,
        TransmitterType::ThermodynamicConductor => Kind::Heat,
    }
}

/// The registry suffix a tiered block is registered under (`registerTieredBlock`'s `suffix`),
/// which is also the block's own path once the tier is prepended: `basic_universal_cable`.
pub const fn suffix(kind: TransmitterType) -> &'static str {
    match kind {
        TransmitterType::UniversalCable => "universal_cable",
        TransmitterType::MechanicalPipe => "mechanical_pipe",
        TransmitterType::PressurizedTube => "pressurized_tube",
        TransmitterType::LogisticalTransporter => "logistical_transporter",
        TransmitterType::ThermodynamicConductor => "thermodynamic_conductor",
        // The two special transporters are registered by name with no tier
        // (`MekanismBlocks.RESTRICTIVE_TRANSPORTER`/`DIVERSION_TRANSPORTER`).
        TransmitterType::RestrictiveTransporter => "restrictive_transporter",
        TransmitterType::DiversionTransporter => "diversion_transporter",
    }
}

/// Whether Mekanism registers this kind once per tier (`registerTieredBlock`) rather than alone.
pub const fn is_tiered(kind: TransmitterType) -> bool {
    matches!(
        kind,
        TransmitterType::UniversalCable
            | TransmitterType::MechanicalPipe
            | TransmitterType::PressurizedTube
            | TransmitterType::LogisticalTransporter
            | TransmitterType::ThermodynamicConductor
    )
}

/// The block's registry path for `kind` at `tier`: `basic_universal_cable`, and the bare suffix for
/// the two untiered transporters.
pub fn block_path(kind: TransmitterType, tier: BaseTier) -> String {
    if is_tiered(kind) {
        format!("{}_{}", tier.lower_name(), suffix(kind))
    } else {
        suffix(kind).to_owned()
    }
}

/// The kind and tier a registry path names, if any: the inverse of [`block_path`].
pub fn parse_path(path: &str) -> Option<(TransmitterType, BaseTier)> {
    for kind in TransmitterType::ALL {
        if !is_tiered(kind) {
            if path == suffix(kind) {
                // The untiered transporters carry `TransporterTier.BASIC`
                // (`LogisticalTransporterBase`'s constructor).
                return Some((kind, BaseTier::Basic));
            }
            continue;
        }
        let Some(rest) = path.strip_suffix(suffix(kind)) else {
            continue;
        };
        let Some(prefix) = rest.strip_suffix('_') else {
            continue;
        };
        for tier in [
            BaseTier::Basic,
            BaseTier::Advanced,
            BaseTier::Elite,
            BaseTier::Ultimate,
        ] {
            if prefix == tier.lower_name() {
                return Some((kind, tier));
            }
        }
    }
    None
}

/// Whether the kind's transmitter answers redstone at all (`Transmitter.handlesRedstone`, false for
/// the three transporters).
pub const fn handles_redstone(kind: TransmitterType) -> bool {
    !matches!(family(kind), Kind::Item)
}

/// Whether the kind's transmitter carries a colour (`LogisticalTransporter.getColor`; the
/// restrictive and diversion transporters have none).
pub const fn has_colour(kind: TransmitterType) -> bool {
    matches!(kind, TransmitterType::LogisticalTransporter)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn families_follow_mekanisms_classes() {
        assert_eq!(family(TransmitterType::UniversalCable), Kind::Energy);
        assert_eq!(family(TransmitterType::MechanicalPipe), Kind::Fluid);
        assert_eq!(family(TransmitterType::PressurizedTube), Kind::Chemical);
        assert_eq!(family(TransmitterType::ThermodynamicConductor), Kind::Heat);
        for kind in [
            TransmitterType::LogisticalTransporter,
            TransmitterType::RestrictiveTransporter,
            TransmitterType::DiversionTransporter,
        ] {
            assert_eq!(family(kind), Kind::Item, "{kind:?}");
            assert!(!handles_redstone(kind), "{kind:?} ignores redstone");
        }
        assert!(handles_redstone(TransmitterType::UniversalCable));
        assert!(has_colour(TransmitterType::LogisticalTransporter));
        assert!(!has_colour(TransmitterType::RestrictiveTransporter));
    }

    #[test]
    fn registry_paths_are_the_tier_prefix_and_the_suffix() {
        // `registerTieredBlock`: `tier.getBaseTier().getLowerName() + suffix`.
        assert_eq!(
            block_path(TransmitterType::UniversalCable, BaseTier::Basic),
            "basic_universal_cable"
        );
        assert_eq!(
            block_path(TransmitterType::ThermodynamicConductor, BaseTier::Ultimate),
            "ultimate_thermodynamic_conductor"
        );
        // The two untiered transporters keep their bare names.
        assert_eq!(
            block_path(TransmitterType::DiversionTransporter, BaseTier::Advanced),
            "diversion_transporter"
        );
        assert_eq!(
            block_path(TransmitterType::RestrictiveTransporter, BaseTier::Basic),
            "restrictive_transporter"
        );
    }

    #[test]
    fn every_path_parses_back_to_its_kind_and_tier() {
        for kind in TransmitterType::ALL {
            for tier in [
                BaseTier::Basic,
                BaseTier::Advanced,
                BaseTier::Elite,
                BaseTier::Ultimate,
            ] {
                let path = block_path(kind, tier);
                let parsed = parse_path(&path).unwrap_or_else(|| panic!("{path}"));
                assert_eq!(parsed.0, kind, "{path}");
                if is_tiered(kind) {
                    assert_eq!(parsed.1, tier, "{path}");
                } else {
                    assert_eq!(parsed.1, BaseTier::Basic, "{path}");
                }
            }
        }
        assert_eq!(parse_path("stone"), None);
        assert_eq!(parse_path("basic_universal_cable_2"), None);
    }

    #[test]
    fn the_five_tiered_kinds_are_the_ones_mekanism_registers_per_tier() {
        assert_eq!(TIERED_KINDS.len(), 5);
        for kind in TIERED_KINDS {
            assert!(is_tiered(kind), "{kind:?}");
            assert_eq!(kind.serialized_name(), suffix(kind));
        }
        assert!(!is_tiered(TransmitterType::DiversionTransporter));
    }
}
