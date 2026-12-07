// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `IHasConditionalAttributes`: an item whose attribute modifiers depend on its components.

use mod_api::{ItemAttributeModifiers, ItemStackView};

/// An item that grants attribute modifiers depending on what its stack carries.
///
/// Java answers through NeoForge's `ItemAttributeModifierEvent`; Sunrise's moment is the
/// `item_attribute_modifier` hook, which hands the borrowed stack and the modifiers the answer
/// starts from. The answer must be the same for the same stack, because a worn stack is asked
/// again only when it changes.
pub trait ConditionalAttributes: Send + Sync {
    /// Adds, replaces or removes the modifiers `stack` grants
    /// (`IHasConditionalAttributes.adjustAttributes`).
    fn adjust_attributes(&self, stack: ItemStackView<'_>, modifiers: &mut ItemAttributeModifiers);
}
