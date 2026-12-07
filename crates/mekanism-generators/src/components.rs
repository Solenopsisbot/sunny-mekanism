// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The four item components the module registers (`GeneratorsDataComponents`).
//!
//! | Java | Here |
//! |---|---|
//! | `FISSION_LOGIC_TYPE` (`fission_logic`) | [`FISSION_LOGIC_COMPONENT`] |
//! | `FUSION_LOGIC_TYPE` (`fusion_logic`) | [`FUSION_LOGIC_COMPONENT`] |
//! | `ACTIVE_COOLED` (`active_cooled`) | [`ACTIVE_COOLED_COMPONENT`] |
//! | `REACTION_STARTER` (`reaction_starter`) | [`REACTION_STARTER_COMPONENT`] |
//!
//! A component's *type* is declared through `Hooks::component_types` by the core mod
//! (`LATER(core)`); what this module owns is the id, the default value each block item gets
//! (`GeneratorsBlocks`' `registerSimpleItem(..., properties.component(...))`) and the tooltip
//! lines (`GeneratorsDataComponents.registerTooltipAppenders`).
//!
//! `REACTION_STARTER` is a unit marker: a Hohlraum carries it so the fusion reactor's logic adapter
//! can tell a ready fuel cell from a dud.

use crate::lang::GeneratorsLang;
use mekanism_api::text::LangEntry;
use mekanism_api::text::TextArg;
use mod_api::Text;

/// `GeneratorsDataComponents.FISSION_LOGIC_TYPE`, on the fission logic adapter's item. Default:
/// `DISABLED` (`FissionReactorLogic`'s first value).
pub const FISSION_LOGIC_COMPONENT: &str = crate::ids::FISSION_LOGIC_COMPONENT;

/// `GeneratorsDataComponents.FUSION_LOGIC_TYPE`, on the fusion logic adapter's item. Default:
/// `DISABLED`.
pub const FUSION_LOGIC_COMPONENT: &str = crate::ids::FUSION_LOGIC_COMPONENT;

/// `GeneratorsDataComponents.ACTIVE_COOLED`, on the fusion logic adapter's item. Default `false`.
pub const ACTIVE_COOLED_COMPONENT: &str = crate::ids::ACTIVE_COOLED_COMPONENT;

/// `GeneratorsDataComponents.REACTION_STARTER`, on every Hohlraum. Always present (a unit).
pub const REACTION_STARTER_COMPONENT: &str = crate::ids::REACTION_STARTER_COMPONENT;

/// The component's full id (`mekanismgenerators:<name>`).
pub fn component_id(name: &str) -> String {
    crate::ids::id(name)
}

/// The logic adapter's redstone-mode tooltip line, appended after the factory-type line
/// (`registerComponentAppenderAfter(FISSION_LOGIC_TYPE, FACTORY_TYPE, …)`).
pub fn logic_type_tooltip(logic_name: &str) -> Text {
    GeneratorsLang::ReactorLogicRedstoneMode.translate_args(&[TextArg::from(logic_name)])
}

/// The fusion adapter's active-cooling tooltip line, appended after the fusion logic line
/// (`registerComponentAppenderAfter(ACTIVE_COOLED, FUSION_LOGIC_TYPE, …)`).
pub fn active_cooling_tooltip(active: bool) -> Text {
    GeneratorsLang::ReactorLogicActiveCooling.translate_args(&[TextArg::Bool(active)])
}

/// The Hohlraum's state line: "Ready for reaction" when its fuel tank is full, otherwise
/// "Insufficient fuel" (`registerComponentAppenderAfter(REACTION_STARTER, ATTACHED_CHEMICALS, …)`).
pub fn hohlraum_state_line(chemical_full: bool) -> Text {
    if chemical_full {
        GeneratorsLang::ReadyForReaction.translate()
    } else {
        GeneratorsLang::InsufficientFuel.translate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_ids_are_the_shipped_ones() {
        assert_eq!(
            component_id(FISSION_LOGIC_COMPONENT),
            "mekanismgenerators:fission_logic"
        );
        assert_eq!(
            component_id(FUSION_LOGIC_COMPONENT),
            "mekanismgenerators:fusion_logic"
        );
        assert_eq!(
            component_id(ACTIVE_COOLED_COMPONENT),
            "mekanismgenerators:active_cooled"
        );
        assert_eq!(
            component_id(REACTION_STARTER_COMPONENT),
            "mekanismgenerators:reaction_starter"
        );
    }
}
