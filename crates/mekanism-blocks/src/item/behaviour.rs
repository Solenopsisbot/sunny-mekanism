// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The behaviour side of Mekanism's block items: the contracts `MekanismBlockItem` and its
//! subclasses implement, which a later package's [`ItemPart`](mod_api::ItemPart) runs.
//!
//! These are contracts, not parts: each one needs a system this package does not own.
//!
//! | Mekanism | Contract here | Needs |
//! |---|---|---|
//! | `MekanismBlockItem.onDestroyed`, `IDroppableContents` | [`DroppableContents`] | A9's component containers (the contents a stack carries) and the `item_destroyed` hook |
//! | `IGuiItem`, `ItemBlockPersonalStorage` | [`GuiItem`] | B9's menus and the personal-storage manager (E17) |
//! | `IFrequencyItem`, `FrequencyBlockItem` | [`FrequencyItem`](super::block::FrequencyItem) | the frequency system (B3) |
//! | `IAttachmentBasedModeItem`, `ItemBlockFluidTank` | [`ModeItem`] | A9's mode components; the bucket-mode interactions are S3's fluid utilities |
//!
//! `MekanismBlockItem.shouldCauseBlockBreakReset` is the one override that is a pure read of two
//! stacks; it is not here because the component flag it compares
//! (`DataComponentType::ignoreSwapAnimation`) is metadata A9 records but the mod API cannot yet
//! ask a component for (`docs/gaps/port-a9.md`), so the answer would be incomplete.

use mod_api::ItemStack;

/// An item whose carried contents spill when the dropped item is destroyed
/// (`MekanismBlockItem.onDestroyed` through `InventoryUtils.dropItemContents`).
pub trait DroppableContents: Send + Sync {
    /// Whether the stack's contents may drop at all (`ItemBlockBin.canContentsDrop`: a creative
    /// bin's do not).
    fn can_contents_drop(&self, _stack: &ItemStack) -> bool {
        true
    }

    /// How many of the item the drop represents (`IDroppableContents.getScalar`): 1 for a
    /// personal storage block, so destroying a stacked one drops a single backing item.
    fn scalar(&self) -> u32 {
        1
    }
}

/// An item that opens a menu from the hand (`IGuiItem`).
pub trait GuiItem: Send + Sync {
    /// The menu the item opens (`getContainerType`), by container id.
    fn container(&self) -> &'static str;

    /// The statistic opening it awards (`ItemBlockPersonalStorage.openStat`), if any.
    fn open_stat(&self) -> Option<&'static str> {
        None
    }
}

/// An item with an attachment-backed mode (`IAttachmentBasedModeItem`), such as the fluid tank's
/// bucket mode.
pub trait ModeItem: Send + Sync {
    /// The component the mode lives in (`getModeDataType`).
    fn mode_component(&self) -> &'static str;

    /// The mode a new stack starts in (`getDefaultMode`).
    fn default_mode(&self) -> bool {
        false
    }

    /// The line showing the mode (`getScrollTextComponent`).
    fn mode_tooltip(&self) -> &'static str {
        super::tooltips::BUCKET_MODE
    }
}
