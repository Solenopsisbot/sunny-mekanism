// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Creative mode tab handles and content-building helpers (`CreativeTabDeferredRegister`).
//!
//! In Sunrise, new creative tabs are declared in `data/<id>/sunrise/creative_tab/<name>.json`,
//! and dynamic additions (like Mekanism's charged/filled variants, module stacks, and cross-tab
//! vanilla tab injections) run inside `Hooks::build_creative_mode_tab_contents`.

use crate::block::ResolvedBlock;
use crate::entry::{NamedEntry, RegistryId};
use crate::fluid::ResolvedFluid;
use crate::item::{ItemEntry, ResolvedItem};
use mod_api::{
    CreativeTabEditError, CreativeTabOutput, CreativeTabPlacement, CreativeTabVisibility, ItemKey,
    ItemStack,
};

/// Compile-time descriptor for a Mekanism creative tab (`CreativeTabDeferredRegister`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CreativeTabEntry {
    id: RegistryId,
    title_key: &'static str,
    icon: ItemEntry,
    label_color: Option<u32>,
}

impl CreativeTabEntry {
    /// Creates a creative tab descriptor in `namespace` with an explicit title translation key and
    /// icon item (`CreativeTabDeferredRegister.register`).
    pub const fn new(
        namespace: &'static str,
        path: &'static str,
        title_key: &'static str,
        icon: ItemEntry,
    ) -> Self {
        Self {
            id: RegistryId::new(namespace, path),
            title_key,
            icon,
            label_color: None,
        }
    }

    /// Creates a mod's main creative tab whose path equals its namespace
    /// (`CreativeTabDeferredRegister.registerMain`).
    pub const fn main_tab(
        namespace: &'static str,
        title_key: &'static str,
        icon: ItemEntry,
    ) -> Self {
        Self::new(namespace, namespace, title_key, icon)
    }

    /// Attaches an optional ARGB label color (`MekanismCreativeTab.getLabelColor`).
    pub const fn with_label_color(mut self, argb: u32) -> Self {
        self.label_color = Some(argb);
        self
    }

    /// Returns the underlying [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Translation key for the tab title.
    pub const fn title_key(self) -> &'static str {
        self.title_key
    }

    /// Icon item entry for the tab button.
    pub const fn icon(self) -> ItemEntry {
        self.icon
    }

    /// Optional custom ARGB label color.
    pub const fn label_color(self) -> Option<u32> {
        self.label_color
    }

    /// Renders Sunrise's `data/<id>/sunrise/creative_tab/<name>.json` declaration object.
    pub fn to_sunrise_tab_json(&self, static_item_ids: &[&str]) -> serde_json::Value {
        serde_json::json!({
            "title": self.title_key,
            "icon": self.icon.id_string(),
            "items": static_item_ids,
        })
    }
}

impl NamedEntry for CreativeTabEntry {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Trait for items that contribute extra/custom stacks to a creative tab
/// (`CreativeTabDeferredRegister.ICustomCreativeTabContents`).
pub trait CustomCreativeTabContents {
    /// Whether the default bare item stack should be added before [`Self::add_items`] runs.
    fn add_default(&self) -> bool {
        true
    }

    /// Emits custom creative tab stacks for `item` into `add_to_tab`.
    fn add_items(&self, item: ItemKey, add_to_tab: &mut dyn FnMut(ItemStack));
}

/// Appends one count-1 [`ItemStack`] to `output` with `visibility`, ignoring `Duplicate` errors
/// so repeated additions stay idempotent.
pub fn add_stack_to_display(
    output: &mut dyn CreativeTabOutput,
    stack: ItemStack,
    visibility: CreativeTabVisibility,
) -> Result<(), CreativeTabEditError> {
    match output.insert(CreativeTabPlacement::Last, stack, visibility) {
        Ok(()) | Err(CreativeTabEditError::Duplicate(_)) => Ok(()),
        Err(err) => Err(err),
    }
}

/// Appends a slice of [`ResolvedItem`] handles to `output`
/// (`CreativeTabDeferredRegister.addToDisplay(ItemDeferredRegister, ...)`).
pub fn add_items_to_display(
    output: &mut dyn CreativeTabOutput,
    items: &[ResolvedItem],
    visibility: CreativeTabVisibility,
) -> Result<(), CreativeTabEditError> {
    for &item in items {
        add_stack_to_display(output, item.as_single_stack(), visibility)?;
    }
    Ok(())
}

/// Appends every item-bearing [`ResolvedBlock`] to `output`
/// (`CreativeTabDeferredRegister.addToDisplay(BlockDeferredRegister, ...)`).
pub fn add_blocks_to_display(
    output: &mut dyn CreativeTabOutput,
    blocks: &[ResolvedBlock],
    visibility: CreativeTabVisibility,
) -> Result<(), CreativeTabEditError> {
    for &block in blocks {
        if let Some(item_key) = block.item_key() {
            let stack = ItemStack::new(item_key, 1).expect("count 1 is always valid");
            add_stack_to_display(output, stack, visibility)?;
        }
    }
    Ok(())
}

/// Appends every bucket-bearing [`ResolvedFluid`] to `output`
/// (`CreativeTabDeferredRegister.addToDisplay(FluidDeferredRegister, ...)`).
pub fn add_fluid_buckets_to_display(
    output: &mut dyn CreativeTabOutput,
    fluids: &[ResolvedFluid],
    visibility: CreativeTabVisibility,
) -> Result<(), CreativeTabEditError> {
    for &fluid in fluids {
        if let Some(bucket_key) = fluid.bucket_key() {
            let stack = ItemStack::new(bucket_key, 1).expect("count 1 is always valid");
            add_stack_to_display(output, stack, visibility)?;
        }
    }
    Ok(())
}

/// Appends an item implementing [`CustomCreativeTabContents`] to `output`
/// (`CreativeTabDeferredRegister.java:91-95`).
pub fn add_custom_item_to_display(
    output: &mut dyn CreativeTabOutput,
    item: ItemKey,
    custom: &dyn CustomCreativeTabContents,
    visibility: CreativeTabVisibility,
) -> Result<(), CreativeTabEditError> {
    if custom.add_default() {
        let stack = ItemStack::new(item, 1).expect("count 1 is always valid");
        add_stack_to_display(output, stack, visibility)?;
    }
    let mut first_err = None;
    custom.add_items(item, &mut |stack| {
        if first_err.is_none()
            && let Err(err) = add_stack_to_display(output, stack, visibility)
        {
            first_err = Some(err);
        }
    });
    match first_err {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creative_tab_entry_formats_main_tab_and_sunrise_json() {
        const ICON: ItemEntry = ItemEntry::mekanism("atomic_alloy");
        const TAB: CreativeTabEntry =
            CreativeTabEntry::main_tab("mekanism", "constants.mekanism.mod_name", ICON);
        assert_eq!(TAB.id_string(), "mekanism:mekanism");
        assert_eq!(
            TAB.to_sunrise_tab_json(&["mekanism:ingot_osmium"]),
            serde_json::json!({
                "title": "constants.mekanism.mod_name",
                "icon": "mekanism:atomic_alloy",
                "items": ["mekanism:ingot_osmium"],
            })
        );
    }
}
