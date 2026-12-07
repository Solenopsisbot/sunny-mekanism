// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Inventory stacking and oversized-stack drop helpers (`mekanism.common.util.InventoryUtils`).
//!
//! Full `dropItemContents` (needs `IDroppableContents`, `ContainerType`, `UpgradeAware`,
//! `IModuleContainer`, `IItemSecurityUtils`) and `getEjectItemMap` (needs `HandlerTransitRequest`,
//! `IInventorySlot`) are deferred to packages A2/A3/A9/B8/E13.

use mekanism_api::math::multiply_clamped_i64;
use mod_api::{Direction, Host, ItemResource, ItemStack};

/// Returns `true` if `to_insert` and `in_slot` can stack together, treating an empty (`None`)
/// stack/resource on either side as compatible (`InventoryUtils.areItemsStackable`).
pub fn are_items_stackable(to_insert: Option<&ItemStack>, in_slot: Option<&ItemResource>) -> bool {
    match (to_insert, in_slot) {
        (Some(stack), Some(resource)) => resource.matches(stack),
        _ => true,
    }
}

/// Splits a potentially oversized `amount` of `item_type` into stacks of at most `max_stack_size`
/// and invokes `dropper` for each (`InventoryUtils.dropStack`).
///
/// Matches Mekanism's guard: amounts exceeding `i32::MAX` or `<= 0` drop nothing; `max_stack_size`
/// is floored at `1`.
pub fn drop_stack<POS: Copy>(
    pos: POS,
    side: Option<Direction>,
    item_type: &ItemResource,
    amount: i64,
    max_stack_size: u32,
    mut dropper: impl FnMut(POS, Option<Direction>, ItemStack),
) {
    if amount <= 0 || amount > i64::from(i32::MAX) {
        return;
    }
    let max = max_stack_size.max(1);
    let mut remaining = amount as u32;
    while remaining > max {
        if let Some(stack) = item_type.to_stack(max) {
            dropper(pos, side, stack);
        }
        remaining -= max;
    }
    if remaining > 0
        && let Some(stack) = item_type.to_stack(remaining)
    {
        dropper(pos, side, stack);
    }
}

/// Convenience wrapper over [`drop_stack`] that resolves `max_stack_size` from `host`
/// including changes made by the stack’s component patch.
pub fn drop_stack_with_host<POS: Copy>(
    host: &dyn Host,
    pos: POS,
    side: Option<Direction>,
    item_type: &ItemResource,
    amount: i64,
    dropper: impl FnMut(POS, Option<Direction>, ItemStack),
) {
    let max = mekanism_api::inventory::max_stack_size(host, item_type);
    drop_stack(pos, side, item_type, amount, max, dropper);
}

/// Drops every `(ItemResource, amount)` entry scaled by `scalar` using [`drop_stack`]
/// (generic form of the private `InventoryUtils.dropItemContents` helper).
pub fn drop_entries<POS: Copy>(
    pos: POS,
    entries: impl IntoIterator<Item = (ItemResource, i64)>,
    scalar: i32,
    max_stack_size: impl Fn(&ItemResource) -> u32,
    mut dropper: impl FnMut(POS, Option<Direction>, ItemStack),
) {
    for (resource, mut amount) in entries {
        if scalar > 1 {
            amount = multiply_clamped_i64(amount, i64::from(scalar));
        }
        let max = max_stack_size(&resource);
        drop_stack(pos, None, &resource, amount, max, &mut dropper);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::Identifier;
    use mod_api::prelude::ItemsHost;
    use mod_api::testing::FakeHost;

    #[test]
    fn drop_stack_splits_oversized_counts_into_max_sized_stacks() {
        let mut host = FakeHost::new();
        let stone_id = Identifier::parse("minecraft:stone").unwrap();
        host.registries.resolve_items([stone_id.clone()]).unwrap();
        let key = host.item_key(&stone_id).unwrap();
        let resource = ItemResource::of(&ItemStack::of(key));

        let mut counts = Vec::new();
        drop_stack([0, 64, 0], None, &resource, 150, 64, |_, _, stack| {
            counts.push(stack.count());
        });
        assert_eq!(counts, vec![64, 64, 22]);

        // Over i32::MAX drops nothing (matches InventoryUtils.java:124-127)
        counts.clear();
        drop_stack(
            [0, 64, 0],
            None,
            &resource,
            i64::from(i32::MAX) + 1,
            64,
            |_, _, stack| {
                counts.push(stack.count());
            },
        );
        assert!(counts.is_empty());
    }

    #[test]
    fn are_items_stackable_treats_none_as_compatible() {
        let mut host = FakeHost::new();
        let stone_id = Identifier::parse("minecraft:stone").unwrap();
        let dirt_id = Identifier::parse("minecraft:dirt").unwrap();
        host.registries
            .resolve_items([stone_id.clone(), dirt_id.clone()])
            .unwrap();
        let stone = ItemStack::of(host.item_key(&stone_id).unwrap());
        let stone_res = ItemResource::of(&stone);
        let dirt_res = ItemResource::of(&ItemStack::of(host.item_key(&dirt_id).unwrap()));

        assert!(are_items_stackable(None, Some(&stone_res)));
        assert!(are_items_stackable(Some(&stone), None));
        assert!(are_items_stackable(Some(&stone), Some(&stone_res)));
        assert!(!are_items_stackable(Some(&stone), Some(&dirt_res)));
    }
}
