// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What a dispenser does with a module container (`ModuleDispenseBehavior`,
//! `MekaSuitDispenseBehavior`).
//!
//! Vanilla's dispenser drops the stack; a module container's modules get a chance to act first, and
//! a module that answers `FAIL_PREVENT_DROP` keeps the stack in the dispenser. For the MekaSuit the
//! built-in behaviour runs first: equip it on an armour stand (or a player-shaped target) the
//! dispenser faces, and only drop it when there is nobody to wear it.

use crate::container::InstalledModules;
use mekanism_api::gear::{AnyModule, ModuleDispenseResult};

/// What the dispenser should do with the stack (`ModuleDispenseBehavior.execute`'s answer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispenseOutcome {
    /// A built-in action ran: the stack stays in the dispenser, the action already happened
    /// (`ModuleDispenseResult.HANDLED`).
    Handled,
    /// Nothing happened: drop the stack as vanilla would.
    Drop,
    /// Nothing happened, but the stack must not be dropped (`FAIL_PREVENT_DROP`).
    PreventDrop,
}

impl DispenseOutcome {
    /// Combines a module's answer into what the dispenser accumulates so far.
    pub fn merge(self, result: ModuleDispenseResult) -> Self {
        match (self, result) {
            (Self::Handled, _) | (_, ModuleDispenseResult::Handled) => Self::Handled,
            (Self::PreventDrop, _) | (_, ModuleDispenseResult::FailPreventDrop) => {
                Self::PreventDrop
            }
            _ => Self::Drop,
        }
    }

    /// Whether the stack stays where it is.
    pub fn keeps_stack(self) -> bool {
        !matches!(self, Self::Drop)
    }
}

/// The modules' turn: `fail_prevent_drop` is what the earlier iterations already decided.
///
/// `dispense` is called once per enabled module with the transaction of its own, and returns the
/// module's answer; a `HANDLED` answer stops the loop.
pub fn dispense_modules(
    module_ids: &[&mod_api::Identifier],
    mut fail_prevent_drop: bool,
    mut dispense: impl FnMut(&mod_api::Identifier) -> ModuleDispenseResult,
) -> DispenseOutcome {
    for id in module_ids {
        match dispense(id) {
            ModuleDispenseResult::Handled => return DispenseOutcome::Handled,
            ModuleDispenseResult::FailPreventDrop => fail_prevent_drop = true,
            ModuleDispenseResult::Default => {}
        }
    }
    if fail_prevent_drop {
        DispenseOutcome::PreventDrop
    } else {
        DispenseOutcome::Drop
    }
}

/// The enabled module ids of `container`, in install order (the ones the dispenser asks).
pub fn enabled_module_ids(container: &InstalledModules) -> Vec<&mod_api::Identifier> {
    container
        .module_list()
        .iter()
        .filter(|module| module.is_enabled())
        .map(|module| module.data().id())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handled_module_stops_the_loop_and_keeps_the_stack() {
        let mut asked = 0;
        let outcome = dispense_modules(&[], false, |_| {
            asked += 1;
            ModuleDispenseResult::Handled
        });
        assert_eq!(outcome, DispenseOutcome::Drop);
        assert_eq!(asked, 0);

        let jetpack = mod_api::Identifier::parse("mekanism:jetpack_unit").expect("static id");
        let outcome = dispense_modules(&[&jetpack], false, |_| {
            ModuleDispenseResult::FailPreventDrop
        });
        assert_eq!(outcome, DispenseOutcome::PreventDrop);
    }

    #[test]
    fn outcome_merge_prefers_handled_then_prevent_drop() {
        assert_eq!(
            DispenseOutcome::Drop.merge(ModuleDispenseResult::Handled),
            DispenseOutcome::Handled
        );
        assert_eq!(
            DispenseOutcome::PreventDrop.merge(ModuleDispenseResult::Default),
            DispenseOutcome::PreventDrop
        );
        assert_eq!(
            DispenseOutcome::Drop.merge(ModuleDispenseResult::FailPreventDrop),
            DispenseOutcome::PreventDrop
        );
        assert!(DispenseOutcome::PreventDrop.keeps_stack());
        assert!(!DispenseOutcome::Drop.keeps_stack());
    }
}
