// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemGeigerCounter` and `ItemDosimeter`: the two items that read radiation aloud.
//!
//! Both do the same thing in the same order: on a server use (never while sneaking) they send the
//! exposing entity's dose as `Radiation Exposure: <value>`, coloured by how severe it is, and — when
//! `local.enableDecayTimers` is on and the dose is above the scale's own floor — a second line with
//! how long it takes to decay. The Geiger Counter reads the level in Sv/h, the Dosimeter the
//! accumulated dose in Sv, and the Dosimeter can also read the entity it is used on.
//!
//! The reading itself (package B6's radiation system) and the severity colour
//! (`RadiationScale.getSeverityColor`) are not this package's, so a [`RadiationDose`] is built from
//! them and these are the two lines it renders.

use crate::item::{colored, declare};
use crate::lang;
use mekanism_api::text::EnumColor;
use mekanism_config::MekanismConfig;
use mekanism_util::text::text_utils::get_hours_minutes;
use mekanism_util::unit_display::{RadiationUnit, get_radiation_display};
use mod_api::{Item, Rarity, Text};

/// One radiation reading, ready to render (`ItemGeigerCounter.use`, `ItemDosimeter.use`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RadiationDose {
    /// The reading (`levelAndMaxMagnitude.level()`, or an entity's `mekanism:radiation`).
    pub magnitude: f64,
    /// The reading's severity colour (`RadiationScale.getSeverityColor`).
    pub severity: EnumColor,
    /// The unit the reading is shown in: Sv/h for a rate, Sv for an accumulated dose.
    pub unit: RadiationUnit,
}

impl RadiationDose {
    /// A reading of `magnitude` in `severity`'s colour, shown in `unit`.
    pub const fn new(magnitude: f64, severity: EnumColor, unit: RadiationUnit) -> Self {
        Self {
            magnitude,
            severity,
            unit,
        }
    }

    /// The value as the line shows it (`UnitDisplayUtils.getRadiationDisplay(magnitude, unit, 3)`):
    /// three decimals in whichever SI prefix keeps it readable.
    pub fn display(&self) -> Text {
        get_radiation_display(self.magnitude, self.unit, 3)
    }

    /// The exposure line (`MekanismLang.RADIATION_EXPOSURE`, or `…_ENTITY` for another entity):
    /// grey text with the reading in its severity colour.
    pub fn exposure(&self, entity: bool) -> Text {
        let key = if entity {
            lang::RADIATION_EXPOSURE_ENTITY
        } else {
            lang::RADIATION_EXPOSURE
        };
        colored(
            Text::translate(key, vec![colored(self.display(), self.severity)]),
            EnumColor::Gray,
        )
    }

    /// The decay line (`MekanismLang.RADIATION_DECAY_TIME`), when the config shows decay timers and
    /// `decay_ticks` is worth showing.
    ///
    /// Java gates it on `local.enableDecayTimers` and on the dose being above the scale's floor: the
    /// baseline level for a rate (Geiger) and the minimum magnitude for a dose (Dosimeter), which
    /// the caller passes as `floor`.
    pub fn decay(&self, decay_ticks: i64, tick_rate: f32, floor: f64) -> Option<Text> {
        if !MekanismConfig::local().enable_decay_timers.get() || self.magnitude <= floor {
            return None;
        }
        let time = get_hours_minutes(tick_rate, decay_ticks);
        Some(colored(
            Text::translate(
                lang::RADIATION_DECAY_TIME,
                vec![colored(time, self.severity)],
            ),
            EnumColor::Gray,
        ))
    }
}

/// A held Geiger Counter (`ItemGeigerCounter`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemGeigerCounter;

impl ItemGeigerCounter {
    /// The item declaration: one item, uncommon, with a half-second use cooldown.
    pub fn declaration(&self, id: &str) -> Item {
        declare(
            id,
            "minecraft:stick",
            Some(1),
            Some(Rarity::Uncommon),
            vec![crate::item::use_cooldown(0.5)],
        )
    }

    /// Whether the reading is shown at all (`ItemGeigerCounter.use`): sneaking passes the click
    /// through so the player can place blocks with the counter in hand.
    pub const fn reads_on_use(sneaking: bool) -> bool {
        !sneaking
    }
}

/// A Dosimeter (`ItemDosimeter`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemDosimeter;

impl ItemDosimeter {
    /// The item declaration: one item, uncommon, with a half-second use cooldown.
    pub fn declaration(&self, id: &str) -> Item {
        declare(
            id,
            "minecraft:stick",
            Some(1),
            Some(Rarity::Uncommon),
            vec![crate::item::use_cooldown(0.5)],
        )
    }

    /// Whether the reading is shown at all (`ItemDosimeter.use`, `interactLivingEntity`): always,
    /// except while sneaking.
    pub const fn reads_on_use(sneaking: bool) -> bool {
        !sneaking
    }
}
