// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Item-id reads available inside the level save callback.

use mekanism_api::serialization_constants as keys;
use mod_api::{Compound, ItemIdLookup, Tag};

/// MachineTile's host-free save uses the same published item registry as the level callback.
pub(crate) struct RegistryItems;
impl ItemIdLookup for RegistryItems {}

/// OverflowAware.ItemCount.CODEC keeps each distinct component-bearing resource and its count.
pub(crate) fn write_overflow(
    stacks: &[crate::OverflowStack],
    lookup: &(impl ItemIdLookup + ?Sized),
    tag: &mut Compound,
) {
    if stacks.is_empty() {
        tag.remove(&mod_api::JavaString::from(keys::OVERFLOW));
        return;
    }
    let rows = stacks
        .iter()
        .filter_map(|stack| {
            let item = stack.resource.as_stack().to_nbt(lookup)?;
            Some(Tag::compound([
                (keys::TYPE, Tag::Compound(item)),
                (keys::COUNT, Tag::Int(stack.count)),
            ]))
        })
        .collect();
    tag.insert(keys::OVERFLOW.into(), Tag::List(rows));
}
