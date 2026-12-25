// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Laser armor dissipation and refraction (`LaserDissipationHandler.java:1-34`,
//! `TileEntityBasicLaser.java:189-206`).

use mekanism_api::lasers::{LASER_DISSIPATION, LaserDissipation};
use mod_api::{EntityRef, EquipmentSlot, ItemPlace, ServerHost};

/// Humanoid armor slots inspected by `TileEntityBasicLaser.fireLaser`
/// (`LivingEntityEquipmentWrapper.of(livingEntity, EquipmentSlot.Type.HUMANOID_ARMOR)`,
/// `TileEntityBasicLaser.java:192`).
pub const HUMANOID_ARMOR_SLOTS: [EquipmentSlot; 4] = [
    EquipmentSlot::Feet,
    EquipmentSlot::Legs,
    EquipmentSlot::Chest,
    EquipmentSlot::Head,
];

/// Typed refusal when constructing a [`LaserDissipationHandler`] with an out-of-range percent
/// (`LaserDissipationHandler.java:8-13`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LaserDissipationError {
    /// `dissipationPercent` was outside `0.0..=1.0` or `NaN`.
    InvalidDissipation(f32),
    /// `refractionPercent` was outside `0.0..=1.0` or `NaN`.
    InvalidRefraction(f32),
}

impl std::fmt::Display for LaserDissipationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidDissipation(value) => write!(
                f,
                "Dissipation percent must be between zero and one inclusive (got {value})"
            ),
            Self::InvalidRefraction(value) => write!(
                f,
                "Refraction percent must be between zero and one inclusive (got {value})"
            ),
        }
    }
}

impl std::error::Error for LaserDissipationError {}

/// Immutable [`LaserDissipation`] capability implementation
/// (`mekanism.common.capabilities.laser.item.LaserDissipationHandler`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaserDissipationHandler {
    dissipation_percent: f32,
    refraction_percent: f32,
}

impl LaserDissipationHandler {
    /// Validates and constructs a handler (`LaserDissipationHandler.create`, `:7-15`).
    pub fn create(
        dissipation_percent: f32,
        refraction_percent: f32,
    ) -> Result<Self, LaserDissipationError> {
        if !(0.0..=1.0).contains(&dissipation_percent) {
            return Err(LaserDissipationError::InvalidDissipation(
                dissipation_percent,
            ));
        }
        if !(0.0..=1.0).contains(&refraction_percent) {
            return Err(LaserDissipationError::InvalidRefraction(refraction_percent));
        }
        Ok(Self {
            dissipation_percent,
            refraction_percent,
        })
    }

    /// Configured dissipation ratio (`0.0..=1.0`).
    pub const fn dissipation_ratio(&self) -> f32 {
        self.dissipation_percent
    }

    /// Configured refraction ratio (`0.0..=1.0`).
    pub const fn refraction_ratio(&self) -> f32 {
        self.refraction_percent
    }
}

impl LaserDissipation for LaserDissipationHandler {
    fn dissipation_percent(&self, _host: &mut dyn ServerHost) -> f32 {
        self.dissipation_percent
    }

    fn refraction_percent(&self, _host: &mut dyn ServerHost) -> f32 {
        self.refraction_percent
    }
}

/// Sums the worn armor's [`LASER_DISSIPATION`] capability across [`HUMANOID_ARMOR_SLOTS`]
/// (`TileEntityBasicLaser.java:190-206`), stopping early once `dissipation_percent >= 1.0`.
pub fn collect_armor_dissipation(host: &mut dyn ServerHost, entity: EntityRef) -> (f32, f32) {
    let mut dissipation_percent = 0.0_f32;
    let mut refraction_percent = 0.0_f32;
    for slot in HUMANOID_ARMOR_SLOTS {
        let place = ItemPlace::Equipment {
            entity: entity.id().get(),
            slot,
        };
        if let Some(cap) = place.capability(host, &LASER_DISSIPATION) {
            dissipation_percent += cap.dissipation_percent(host);
            refraction_percent += cap.refraction_percent(host);
            if dissipation_percent >= 1.0 {
                // `TileEntityBasicLaser.java:200-203`: full dissipation skips the remaining slots.
                break;
            }
        }
    }
    (dissipation_percent, refraction_percent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handler_validates_inclusive_unit_bounds() {
        // MekaSuit chestplate values (`ItemMekaSuitArmor.java`, `protection.rs:229`).
        let chest = LaserDissipationHandler::create(0.3, 0.4).expect("valid chestplate ratios");
        assert_eq!(chest.dissipation_ratio(), 0.3);
        assert_eq!(chest.refraction_ratio(), 0.4);

        let zero = LaserDissipationHandler::create(0.0, 0.0).expect("zero bounds allowed");
        assert_eq!(zero.dissipation_ratio(), 0.0);
        let one = LaserDissipationHandler::create(1.0, 1.0).expect("unit bounds allowed");
        assert_eq!(one.refraction_ratio(), 1.0);

        assert_eq!(
            LaserDissipationHandler::create(-0.01, 0.5),
            Err(LaserDissipationError::InvalidDissipation(-0.01))
        );
        assert_eq!(
            LaserDissipationHandler::create(1.01, 0.5),
            Err(LaserDissipationError::InvalidDissipation(1.01))
        );
        assert!(matches!(
            LaserDissipationHandler::create(f32::NAN, 0.5),
            Err(LaserDissipationError::InvalidDissipation(_))
        ));
        assert_eq!(
            LaserDissipationHandler::create(0.5, -0.01),
            Err(LaserDissipationError::InvalidRefraction(-0.01))
        );
        assert_eq!(
            LaserDissipationHandler::create(0.5, 1.01),
            Err(LaserDissipationError::InvalidRefraction(1.01))
        );
        assert!(matches!(
            LaserDissipationHandler::create(0.5, f32::NAN),
            Err(LaserDissipationError::InvalidRefraction(_))
        ));
    }
}
