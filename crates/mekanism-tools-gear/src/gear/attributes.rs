// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The attribute modifiers this package's items add (`ItemAttributeModifierEvent`).
//!
//! Sunrise has no per-item part for the moment (its `item_attribute_modifier` is a `Hooks` method,
//! `crates/sunrise-mod-vocab/src/hooks/item_attribute_modifier.rs:22`), so the answers live in one
//! listener the mod's `Hooks` impl forwards to. The listener holds the [`ItemKey`]s of the items
//! that answer, requested once in `register`, and compares them with the stack's: Java compares
//! against the item class, which is the same test.
//!
//! Only three items in this package answer, and all three are dynamic:
//!
//! - the atomic disassembler replaces its attack damage with the value the charge allows and its
//!   attack speed with `disassemblerAttackSpeed`;
//! - the armored jetpack adds its chest armour, toughness and knockback resistance;
//! - the armored (and plain) free runners add feet armour for the armored variant plus the
//!   movement-efficiency modifier while the boots are in `normal` mode.

use crate::gear::atomic_disassembler::{ATTACK_DAMAGE_ID, ATTACK_SPEED_ID, AtomicDisassembler};
use crate::gear::free_runners::{self, FreeRunners};
use crate::gear::jetpack::Jetpack;
use mekanism_components::registry::descriptors;
use mekanism_items::interfaces::free_runner::{FREE_RUNNER_MODE, FreeRunnerMode};
use mod_api::{
    AttributeModifier, AttributeOperation, EquipmentSlotGroup, Identifier, ItemAttributeModifiers,
    ItemKey, ItemStackView, Registrar,
};

/// The items this package's attribute listener answers, resolved once at registration.
#[derive(Clone, Debug, Default)]
pub struct GearAttributes {
    /// `mekanism:atomic_disassembler`.
    pub atomic_disassembler: Option<ItemKey>,
    /// `mekanism:jetpack_armored`.
    pub armored_jetpack: Option<ItemKey>,
    /// `mekanism:free_runners` (its movement-efficiency answer is dynamic by mode).
    pub free_runners: Option<ItemKey>,
    /// `mekanism:free_runners_armored`.
    pub armored_free_runners: Option<ItemKey>,
}

impl GearAttributes {
    /// Requests the keys in `register` (`let stick = r.item_key("minecraft:stick")`).
    pub fn request(registrar: &mut dyn Registrar) -> Self {
        Self {
            atomic_disassembler: Some(registrar.item_key("mekanism:atomic_disassembler")),
            armored_jetpack: Some(registrar.item_key("mekanism:jetpack_armored")),
            free_runners: Some(registrar.item_key("mekanism:free_runners")),
            armored_free_runners: Some(registrar.item_key("mekanism:free_runners_armored")),
        }
    }

    /// The one item whose attributes a caller needs, for an item that is not one of these.
    pub fn empty() -> Self {
        Self::default()
    }

    /// `adjustAttributes` for `stack`, the answer the mod's `item_attribute_modifier` hook adds.
    pub fn adjust(&self, stack: ItemStackView<'_>, modifiers: &mut ItemAttributeModifiers) {
        let item = stack.item();
        if Some(item) == self.atomic_disassembler {
            adjust_disassembler(&stack, modifiers);
        } else if Some(item) == self.armored_jetpack {
            add_material(modifiers, Jetpack::ARMORED.attributes());
        } else if Some(item) == self.free_runners {
            adjust_free_runners(&stack, modifiers, false);
        } else if Some(item) == self.armored_free_runners {
            adjust_free_runners(&stack, modifiers, true);
        }
    }

    /// Whether this listener answers for `item` at all: the game can skip the dispatch for every
    /// other stack.
    pub fn answers(&self, item: ItemKey) -> bool {
        Some(item) == self.atomic_disassembler
            || Some(item) == self.armored_jetpack
            || Some(item) == self.free_runners
            || Some(item) == self.armored_free_runners
    }
}

/// The disassembler's `adjustAttributes`: the damage the charge buys, and its attack speed.
fn adjust_disassembler(stack: &ItemStackView<'_>, modifiers: &mut ItemAttributeModifiers) {
    let energy = stack.get(&descriptors::ATTACHED_ENERGY).unwrap_or(0);
    let cost = AtomicDisassembler::weapon_energy();
    modifiers.replace(
        Identifier::parse("minecraft:attack_damage").expect("static attribute id"),
        AttributeModifier::new(
            Identifier::parse(ATTACK_DAMAGE_ID).expect("static modifier id"),
            AtomicDisassembler::attack_damage(energy, cost),
            AttributeOperation::AddValue,
        ),
        EquipmentSlotGroup::MainHand,
    );
    modifiers.replace(
        Identifier::parse("minecraft:attack_speed").expect("static attribute id"),
        AttributeModifier::new(
            Identifier::parse(ATTACK_SPEED_ID).expect("static modifier id"),
            AtomicDisassembler::attack_speed(),
            AttributeOperation::AddValue,
        ),
        EquipmentSlotGroup::MainHand,
    );
}

/// The free runners' `adjustAttributes`: the armour of the armored pair, and movement efficiency
/// while the mode is `normal`.
fn adjust_free_runners(
    stack: &ItemStackView<'_>,
    modifiers: &mut ItemAttributeModifiers,
    armored: bool,
) {
    // The armored pair is the one with a material; the plain pair has none.
    let material = if armored {
        FreeRunners::ARMORED
    } else {
        FreeRunners::PLAIN
    };
    add_material(modifiers, material.attributes());
    let mode = stack
        .get(&FREE_RUNNER_MODE)
        .unwrap_or(FreeRunnerMode::Normal);
    if let Some(modifier) = FreeRunners::movement_efficiency(mode) {
        modifiers.add(
            Identifier::parse("minecraft:movement_efficiency").expect("static attribute id"),
            modifier,
            EquipmentSlotGroup::Feet,
        );
    }
}

/// Adds a material's modifiers (`ItemAttributeModifierEvent.addModifier`).
fn add_material(
    modifiers: &mut ItemAttributeModifiers,
    attributes: Vec<(Identifier, AttributeModifier, EquipmentSlotGroup)>,
) {
    for (attribute, modifier, slot) in attributes {
        modifiers.add(attribute, modifier, slot);
    }
}

/// The modifier id the movement-efficiency answer uses (`Mekanism.rl("free_runners")`).
pub const MOVEMENT_ID: &str = free_runners::MODIFIER_ID;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ids_are_mekanisms() {
        assert_eq!(MOVEMENT_ID, "mekanism:free_runners");
        assert_eq!(ATTACK_DAMAGE_ID, "minecraft:base_attack_damage");
        assert_eq!(ATTACK_SPEED_ID, "minecraft:base_attack_speed");
    }
}
