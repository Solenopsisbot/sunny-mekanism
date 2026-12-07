// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ModuleShearingUnit`: the Meka-Tool as shears.
//!
//! The module answers three vanilla tool actions — `shears_dig` (break wool and the like),
//! `shears_disarm` (tripwire) and `shears_trim` (pumpkins, cave vines) — and each costs energy when
//! the Meka-Tool is the thing holding it. Only the *decision* is here: the shear itself is the
//! game's (`on_sheared`, `block_tool_modification`), and the tool's own block change is the
//! tool-modified-state hook.

use mekanism_api::gear::{AnyModule, CustomModule, ModuleContainer};
use mekanism_config::MekanismConfig;
use mod_api::ItemStack;

/// Vanilla's `ItemAbilities.SHEARS_DIG`: break a block as shears would.
pub const SHEARS_DIG: &str = "shears_dig";
/// Vanilla's `ItemAbilities.SHEARS_DISARM`: cut a tripwire.
pub const SHEARS_DISARM: &str = "shears_disarm";
/// Vanilla's `ItemAbilities.SHEARS_TRIM`: trim a pumpkin or a cave vine.
pub const SHEARS_TRIM: &str = "shears_trim";

/// `ModuleShearingUnit`: the shears module.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShearingUnit;

impl ShearingUnit {
    /// The energy a trim costs (`gear.mekaToolEnergyUsageShearTrim`).
    pub fn trim_cost() -> i32 {
        MekanismConfig::gear()
            .meka_tool_energy_usage_shear_trim
            .get()
    }

    /// The energy shearing an entity costs (`gear.mekaToolEnergyUsageShearEntity`).
    pub fn entity_cost() -> i32 {
        MekanismConfig::gear()
            .meka_tool_energy_usage_shear_entity
            .get()
    }

    /// The cost of disarming a tripwire (`canPerformAction`): the destroy energy of a
    /// zero-hardness block, plus silk touch's surcharge when the container has silk touch enabled.
    pub fn disarm_cost(installed_energy_usage: i32, has_silk_touch: bool) -> i32 {
        let base = mekanism_gear::item::MekaTool::destroy_energy(installed_energy_usage, 0.0);
        if has_silk_touch {
            base + MekanismConfig::gear().meka_tool_energy_usage_silk.get()
        } else {
            base
        }
    }

    /// Whether the `shears_dig` action has enough energy (`energyRequired <= available ||
    /// available / required > Mth.EPSILON`): the tool may still dig short, just slower.
    pub fn can_dig(available: i32, required: i32) -> bool {
        if required <= 0 {
            return true;
        }
        required <= available || f64::from(available) / f64::from(required) > f32::EPSILON as f64
    }

    /// Whether the action is one of the three this module answers, or a default shears action when
    /// the stack is not a Meka-Tool.
    pub fn answers(ability: &str) -> bool {
        matches!(ability, SHEARS_DIG | SHEARS_DISARM | SHEARS_TRIM)
    }
}

impl CustomModule for ShearingUnit {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    /// `canPerformAction`: the three shears actions, with the energy each needs when the stack is a
    /// Meka-Tool, and vanilla's default shears actions for anything else.
    fn can_perform_action(
        &self,
        _module: &dyn AnyModule,
        _container: &dyn ModuleContainer,
        stack: &ItemStack,
        ability: &str,
    ) -> bool {
        // `instance.is(MODULE_CONTAINERS_HELD_MEKA_TOOL)`: only a held module container pays energy
        // here; anything else answers vanilla's default shears actions. The tag itself needs a
        // host, which `can_perform_action` does not carry, so the container component is the test —
        // the Meka-Tool is the only held item that has one.
        let is_meka_tool = stack
            .get(&crate::declar::HasComponent::new(
                "mekanism:module_container",
            ))
            .is_some();
        if !is_meka_tool {
            return Self::answers(ability);
        }
        match ability {
            SHEARS_TRIM => {
                let energy = stack
                    .get(&mekanism_components::descriptors::ATTACHED_ENERGY)
                    .unwrap_or(0);
                energy >= i64::from(Self::trim_cost())
            }
            // The disarm and dig halves need the tool's installed module data, which the caller
            // holds; `disarm_cost` and `can_dig` are those halves.
            _ => Self::answers(ability),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tripwire_costs_the_minimum_block_cost() {
        // `mekaToolEnergyUsage` 1, `destroyEnergy(base, 0)` is `max(base / 2, 1)` = 1.
        assert_eq!(ShearingUnit::disarm_cost(1, false), 1);
        // With silk touch, the surcharge of 10 is added.
        assert_eq!(ShearingUnit::disarm_cost(1, true), 11);
        assert_eq!(ShearingUnit::disarm_cost(5, false), 2);
    }

    #[test]
    fn digging_is_allowed_when_short_but_not_empty() {
        assert!(ShearingUnit::can_dig(10, 5));
        assert!(ShearingUnit::can_dig(4, 5));
        assert!(!ShearingUnit::can_dig(0, 5));
        assert!(ShearingUnit::can_dig(1, 0));
    }

    #[test]
    fn the_three_actions_are_mekanisms() {
        assert_eq!(ShearingUnit::trim_cost(), 1);
        assert_eq!(ShearingUnit::entity_cost(), 1);
        assert!(ShearingUnit::answers("shears_dig"));
        assert!(ShearingUnit::answers("shears_disarm"));
        assert!(ShearingUnit::answers("shears_trim"));
        assert!(!ShearingUnit::answers("axe_dig"));
    }
}
