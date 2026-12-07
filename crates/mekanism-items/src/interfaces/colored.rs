// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `IColoredItem`: an item whose colour follows its frequency.
//!
//! Java's `IColoredItem.syncColorWithFrequency` reads the item's frequency component, and when the
//! frequency it names implements `IColorableFrequency` writes that frequency's colour into
//! `mekanism:color`, clearing the component otherwise. The frequency itself belongs to package B3,
//! so the ported part is the write: the caller resolves the stack's frequency and passes what
//! colour it reports.

use mekanism_api::text::EnumColor;
use mekanism_components::descriptors;
use mod_api::ItemStack;

/// An item that wears its frequency's colour (`IColoredItem`).
pub trait ColoredItem: Send + Sync {
    /// The frequency component the colour follows (`getFrequencyComponent`), or `None` for an item
    /// with no frequency.
    fn frequency_component(&self) -> Option<&'static str> {
        None
    }

    /// Writes `frequency_color` into `mekanism:color`, clearing it when the stack has no
    /// colour-bearing frequency (`syncColorWithFrequency`).
    fn sync_color_with_frequency(
        &self,
        stack: &mut ItemStack,
        frequency_color: Option<EnumColor>,
    ) -> Result<(), mod_api::StackError> {
        sync_color_with_frequency(stack, frequency_color)
    }
}

/// Writes `frequency_color` into `mekanism:color`, or removes the component when there is none
/// (`IColoredItem.syncColorWithFrequency`).
pub fn sync_color_with_frequency(
    stack: &mut ItemStack,
    frequency_color: Option<EnumColor>,
) -> Result<(), mod_api::StackError> {
    match frequency_color {
        Some(color) => stack.set(&descriptors::COLOR, color),
        None => {
            stack.remove(&descriptors::COLOR);
            Ok(())
        }
    }
}
