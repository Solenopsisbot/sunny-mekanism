// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Implementation of [`mekanism_api::text::TooltipHelper`] (`mekanism.common.util.text.TooltipHelper`).

use crate::mekanism;
use crate::text::text_utils;
use crate::unit_display::{self, RadiationUnit};
use mekanism_api::lang::MekanismLang;
use mekanism_api::temperature::TemperatureUnit;
use mekanism_api::text::{LangEntry, TextArg, TooltipHelper};
use mod_api::Text;

/// Default Mekanism implementation of [`mekanism_api::text::TooltipHelper`]
/// (`mekanism.common.util.text.TooltipHelper`, whose methods read `MekanismConfig` directly).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MekanismTooltipHelper;

impl TooltipHelper for MekanismTooltipHelper {
    fn get_energy_per_mb_display_short(&self, energy: i64, full_energy_display: bool) -> Text {
        let display = unit_display::get_energy_display(energy, full_energy_display);
        MekanismLang::GenericPerMb.translate_args(&[TextArg::from(display)])
    }

    fn get_radioactivity_display_short(&self, radioactivity: f64) -> Text {
        unit_display::get_radiation_display(radioactivity, RadiationUnit::Svh, 2)
    }

    fn get_temperature_display_short(&self, temperature: f64) -> Text {
        mekanism::get_temperature_display(temperature, TemperatureUnit::Kelvin, true)
    }

    fn get_formatted_number(&self, number: i64) -> String {
        text_utils::format_int(number)
    }

    fn get_percent(&self, ratio: f64) -> Text {
        text_utils::get_percent(ratio)
    }

    fn get_energy_display(&self, energy: i64, per_tick: bool, full_energy_display: bool) -> Text {
        let display = unit_display::get_energy_display(energy, full_energy_display);
        if per_tick {
            MekanismLang::GenericPerTick.translate_args(&[TextArg::from(display)])
        } else {
            display
        }
    }

    fn get_fluid_display(&self, mb: i64, per_tick: bool) -> Text {
        let formatted_mb = Text::literal(self.get_formatted_number(mb));
        if per_tick {
            MekanismLang::GenericPerTick.translate_args(&[TextArg::from(formatted_mb)])
        } else {
            formatted_mb
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::text::TextContent;

    #[test]
    fn tooltip_helper_formats_energy_fluid_and_per_tick() {
        let helper = MekanismTooltipHelper;
        assert_eq!(helper.get_formatted_number(12_345), "12,345");

        let fluid_tick = helper.get_fluid_display(1_000, true);
        match &fluid_tick.content {
            TextContent::Translatable { key, arguments, .. } => {
                assert_eq!(key, "generic.mekanism.per_tick");
                assert_eq!(arguments[0].content, TextContent::Literal("1,000".into()));
            }
            other => panic!("expected Translatable, got {other:?}"),
        }

        let per_mb = helper.get_energy_per_mb_display_short(200, false);
        assert!(matches!(
            &per_mb.content,
            TextContent::Translatable { key, .. } if key == "generic.mekanism.per_mb"
        ));
    }
}
