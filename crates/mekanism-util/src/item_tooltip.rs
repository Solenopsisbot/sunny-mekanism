// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Item tooltip visibility and description-hiding helpers (`mekanism.common.util.ItemTooltipUtils`).
//!
//! Sunrise's `Registrar::register_tooltip_appender` already checks component presence and
//! `tooltip_display` visibility before invoking [`mod_api::TooltipAppender::append`]; this module
//! ports Mekanism's details/description modifier-key rules on top of `ClientHost` and
//! [`TooltipAppendContext`].

use mod_api::{ClientHost, ModKeyMappingRef, TooltipAppendContext};

/// Namespaced ID of Mekanism's description data component (`MekanismDataComponents.DESCRIPTION`).
pub const DESCRIPTION_COMPONENT_ID: &str = "mekanism:description";

/// Controls whether a tooltip component should be hidden while the item's description is shown
/// (`ItemTooltipUtils.TooltipHideType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TooltipHideType {
    None,
    Any,
}

impl TooltipHideType {
    pub const fn check_details(self) -> bool {
        matches!(self, Self::Any)
    }
}

/// Whether detailed Mekanism tooltips should be shown (`ItemTooltipUtils.shouldDisplayDetails`).
///
/// On Sunrise, [`TooltipAppender`](mod_api::TooltipAppender) runs on the client; `details_key` is
/// Mekanism's registered details key mapping (Shift by default, registered in E12).
pub fn should_display_details(
    host: &dyn ClientHost,
    details_key: Option<ModKeyMappingRef>,
    show_all_information: bool,
) -> Result<bool, mod_api::ModKeyRefusal> {
    if show_all_information {
        return Ok(true);
    }
    match details_key {
        Some(key) => key.is_down(host),
        None => Ok(false),
    }
}

/// Whether the item's description tooltip should be shown (`ItemTooltipUtils.shouldDisplayDescription`).
pub fn should_display_description(
    host: &dyn ClientHost,
    description_key: Option<ModKeyMappingRef>,
    show_all_information: bool,
) -> Result<bool, mod_api::ModKeyRefusal> {
    if show_all_information {
        return Ok(true);
    }
    match description_key {
        Some(key) => key.is_down(host),
        None => Ok(false),
    }
}

/// Returns `true` when non-description details should be hidden because the description is active
/// (`ItemTooltipUtils.shouldHideDetails`).
pub fn should_hide_details(
    hide_type: TooltipHideType,
    show_all_information: bool,
    has_visible_description: bool,
    description_displayed: bool,
) -> bool {
    hide_type.check_details()
        && !show_all_information
        && has_visible_description
        && description_displayed
}

/// Pure helper checking if a [`TooltipAppendContext`] requests creative-tab or advanced tooltips.
pub const fn is_advanced_or_creative(context: &TooltipAppendContext) -> bool {
    context.advanced || context.creative
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hide_details_only_triggers_when_any_and_description_active() {
        assert!(should_hide_details(TooltipHideType::Any, false, true, true));
        assert!(!should_hide_details(
            TooltipHideType::None,
            false,
            true,
            true
        ));
        assert!(!should_hide_details(TooltipHideType::Any, true, true, true));
        assert!(!should_hide_details(
            TooltipHideType::Any,
            false,
            false,
            true
        ));
        assert!(!should_hide_details(
            TooltipHideType::Any,
            false,
            true,
            false
        ));
    }
}
