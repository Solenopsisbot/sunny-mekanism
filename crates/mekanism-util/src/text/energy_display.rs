// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Formatted energy / capacity display component (`mekanism.common.util.text.EnergyDisplay`).

use crate::unit_display;
use mekanism_api::lang::MekanismLang;
use mekanism_api::text::{HasTextComponent, LangEntry, TextArg};
use mod_api::{EnergyHandler, ServerHost, Text};

/// Formatted energy display (`<energy>` or `<energy>/<max>`, with `Infinite` for `i64::MAX`)
/// (`mekanism.common.util.text.EnergyDisplay`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EnergyDisplay {
    energy: i64,
    max: i64,
    full_energy_display: bool,
}

impl EnergyDisplay {
    /// Zero energy display (`EnergyDisplay.ZERO`).
    pub const ZERO: Self = Self::of(0, false);

    /// Constructs a single-value energy display (`EnergyDisplay.of(long, boolean)`).
    pub const fn of(energy: i64, full_energy_display: bool) -> Self {
        Self::of_with_max(energy, 0, full_energy_display)
    }

    /// Constructs an `energy / max` display (`EnergyDisplay.of(long, long, boolean)`).
    pub const fn of_with_max(energy: i64, mut max: i64, full_energy_display: bool) -> Self {
        // Mask edge cases where stored energy exceeds max (matching EnergyDisplay.java:19-23 in dev/prod).
        if max > 0 && energy > max {
            max = energy;
        }
        Self {
            energy: if energy < 0 { 0 } else { energy },
            max: if max < 0 { 0 } else { max },
            full_energy_display,
        }
    }

    /// Reads current amount and capacity from a Sunrise [`EnergyHandler`]
    /// (`EnergyDisplay.of(EnergyHandler, boolean)`).
    pub fn of_handler(
        host: &mut dyn ServerHost,
        handler: &dyn EnergyHandler,
        full_energy_display: bool,
    ) -> Result<Self, std::num::TryFromIntError> {
        Ok(Self::of_with_max(
            i64::try_from(handler.amount(host))?,
            i64::try_from(handler.capacity(host))?,
            full_energy_display,
        ))
    }

    pub const fn energy(self) -> i64 {
        self.energy
    }

    pub const fn max(self) -> i64 {
        self.max
    }

    /// Builds the [`Text`] component (`EnergyDisplay#getTextComponent`).
    fn build_text(self) -> Text {
        if self.energy == i64::MAX {
            return MekanismLang::Infinite.translate();
        }
        let energy_display =
            unit_display::get_energy_display(self.energy, self.full_energy_display);
        if self.max == 0 {
            return energy_display;
        }
        let max_arg = if self.max == i64::MAX {
            TextArg::from(MekanismLang::Infinite)
        } else {
            TextArg::from(unit_display::get_energy_display(
                self.max,
                self.full_energy_display,
            ))
        };
        MekanismLang::GenericFraction.translate_args(&[TextArg::from(energy_display), max_arg])
    }
}

impl HasTextComponent for EnergyDisplay {
    fn text_component(&self) -> Text {
        self.build_text()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::text::TextContent;

    #[test]
    fn energy_display_handles_zero_fraction_and_infinite() {
        let inf = EnergyDisplay::of(i64::MAX, false).text_component();
        assert!(matches!(
            &inf.content,
            TextContent::Translatable { key, .. } if key == "gui.mekanism.infinite"
        ));

        let frac = EnergyDisplay::of_with_max(5_000, 100_000, false).text_component();
        match &frac.content {
            TextContent::Translatable { key, arguments, .. } => {
                assert_eq!(key, "generic.mekanism.fraction");
                assert_eq!(arguments.len(), 2);
            }
            other => panic!("expected Translatable, got {other:?}"),
        }

        // Negative values clamp to 0; stored > max clamps max up to stored
        let clamped = EnergyDisplay::of_with_max(200, 100, false);
        assert_eq!(clamped.energy(), 200);
        assert_eq!(clamped.max(), 200);
        assert_eq!(EnergyDisplay::of(-50, false).energy(), 0);
    }
}
