// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module's three standalone items (`GeneratorsItems`): `solar_panel`, `hohlraum` and
//! `turbine_blade`.
//!
//! A Hohlraum is a one-item chemical container: it holds `hohlraum.capacity` mB of D-T fuel, fills
//! at `hohlraum.fillRate` mB/t, carries the `reaction_starter` marker, and draws its durability bar
//! from the fuel it holds. A turbine blade lets a sneaking player place blocks against a turbine
//! rotor (`doesSneakBypassUse`) instead of putting the blade into the rotor's blades.
//!
//! The item's own *type* is declared through `Hooks::items` by the core mod (`LATER(core)`); this
//! module owns the item ids, the Hohlraum's capacity rules and the blade's bypass rule.

use crate::ids;
use crate::tags::chemicals;
use mekanism_api::tags::TagId;

/// `GeneratorsItems.SOLAR_PANEL`: a crafting part with no behaviour.
pub const SOLAR_PANEL: &str = ids::SOLAR_PANEL_ITEM;
/// `GeneratorsItems.HOHLRAUM`.
pub const HOHLRAUM: &str = ids::HOHLRAUM_ITEM;
/// `GeneratorsItems.TURBINE_BLADE`.
pub const TURBINE_BLADE: &str = ids::TURBINE_BLADE_ITEM;

/// A Hohlraum's stack size (`ItemHohlraum`: `properties.stacksTo(1)`).
pub const HOHLRAUM_STACK_SIZE: u8 = 1;

/// The chemical a Hohlraum holds (`ItemHohlraum.getChemicalType`: `ChemicalIds.FUSION_FUEL`).
pub const HOHLRAUM_CHEMICAL: &str = ids::FUSION_FUEL_CHEMICAL;

/// The tank uses the current datapack membership, including replacements of the built-in tag.
pub fn hohlraum_accepts(
    tags: &dyn mod_api::Tags,
    chemical: &mekanism_api::chemical::ChemicalResource,
) -> bool {
    let tag = HOHLRAUM_FUEL_TAG;
    matches!(tags.registry_tag(&tag.registry_identifier(), &tag.identifier()),
        mod_api::TagMembers::Members(members) if members.contains(chemical.id()))
}

/// The tag a Hohlraum's tank is filtered by (`GeneratorsItems.HOHLRAUM`'s
/// `addInternalStorage(..., gas -> gas.is(GeneratorTags.Chemicals.FUSION_FUEL))`).
pub const HOHLRAUM_FUEL_TAG: TagId<mekanism_api::chemical::ChemicalResource> =
    chemicals::FUSION_FUEL;

/// Whether a Hohlraum shows its durability bar (`ItemHohlraum.isBarVisible`:
/// `ContainerType.CHEMICAL.isBarVisible(stack)`, true whenever the tank holds fuel).
pub fn hohlraum_bar_visible(amount: i64) -> bool {
    amount > 0
}

/// Whether a Hohlraum's tank is full, which the tooltip calls "Ready for reaction".
pub fn hohlraum_ready(amount: i64, capacity: i64) -> bool {
    capacity > 0 && amount == capacity
}

/// Whether a sneaking player's use of the block at `block_id` is bypassed, so the item is used on
/// the world instead (`ItemTurbineBlade.doesSneakBypassUse`: the block is a turbine rotor).
pub fn blade_sneak_bypasses(block_id: &str) -> bool {
    block_id == "turbine_rotor"
}

/// The block a blade goes into (`TileEntityTurbineRotor.addBlades`), by id.
pub const BLADE_TARGET_BLOCK: &str = "turbine_rotor";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hohlraum_is_ready_exactly_when_its_tank_is_full() {
        let capacity = 10;
        assert!(!hohlraum_bar_visible(0));
        assert!(hohlraum_bar_visible(1));
        assert!(hohlraum_bar_visible(capacity));
        assert!(hohlraum_ready(capacity, capacity));
        assert!(!hohlraum_ready(capacity - 1, capacity));
        // A zero-capacity tank is never "ready", whatever it holds.
        assert!(!hohlraum_ready(0, 0));
    }

    #[test]
    fn a_blade_only_bypasses_use_on_a_turbine_rotor() {
        assert!(blade_sneak_bypasses(BLADE_TARGET_BLOCK));
        assert!(!blade_sneak_bypasses("turbine_casing"));
        assert!(!blade_sneak_bypasses(crate::ids::HEAT_GENERATOR_BLOCK));
    }
}
