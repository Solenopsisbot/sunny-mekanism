// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Generic [`ResourceHandler`] query helpers (`mekanism.common.util.ResourceUtils`).
//!
//! Overloads taking `IResourceContainer` (package A2), `ResourceHandlerTarget` (package E5),
//! and `SlotDisplay` (package B6) are deferred until those packages land.

use mod_api::resource_util::find_extractable_resource;
use mod_api::{
    Host, HostTransaction, Overanswered, ResourceHandler, ServerHost, TransactionContext,
    TransactionError,
};

/// Returns the stored amount of the first slot in `handler` whose resource matches `matches`,
/// or `0` if none matches (`ResourceUtils.getContainedResource`).
pub fn get_contained_resource<R>(
    host: &mut dyn ServerHost,
    handler: &dyn ResourceHandler<R>,
    mut matches: impl FnMut(&R) -> bool,
) -> u64 {
    let size = handler.size(host);
    for slot in 0..size {
        if let Some(res) = handler.resource(host, slot)
            && matches(&res)
        {
            return handler.amount(host, slot);
        }
    }
    0
}

/// Returns `current` if it is `Some`, otherwise finds the first resource in `handler` that passes
/// `filter` and can be extracted in a simulated transaction (`ResourceUtils.getTypeToExtract`).
pub fn get_type_to_extract<R>(
    host: &mut dyn ServerHost,
    current: Option<R>,
    handler: &dyn ResourceHandler<R>,
    filter: impl Fn(&dyn Host, &R) -> bool,
    tx: Option<&TransactionContext>,
) -> Result<Option<R>, TransactionError<Overanswered>> {
    if current.is_some() {
        return Ok(current);
    }
    find_extractable_resource(host, handler, filter, tx)
}

/// Emits up to `amount` of `resource` into a single target [`ResourceHandler`] inside a committed
/// nested transaction (`ResourceUtils.emit` single-target fast path).
pub fn emit_single<R>(
    host: &mut dyn ServerHost,
    target: &dyn ResourceHandler<R>,
    resource: &R,
    amount: i64,
) -> Result<u32, TransactionError<Overanswered>> {
    if amount <= 0 {
        return Ok(0);
    }
    let capped = amount.min(i64::from(u32::MAX)) as u32;
    host.transaction(|host, sub_tx| target.insert(host, sub_tx, resource, capped))
        .map_err(|err| match err {
            TransactionError::InvalidContext => TransactionError::InvalidContext,
            TransactionError::Unavailable => TransactionError::Unavailable,
            TransactionError::CommitRefused => TransactionError::CommitRefused,
            TransactionError::Aborted(inner) => inner,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::prelude::ItemsHost;
    use mod_api::testing::FakeHost;
    use mod_api::{ITEMS, Identifier, ItemResource, ItemStack};

    #[test]
    fn get_contained_and_type_to_extract_work_on_fake_container() {
        let mut host = FakeHost::new();
        let level = host.level.level();
        let iron_id = Identifier::parse("minecraft:iron_ingot").unwrap();
        let gold_id = Identifier::parse("minecraft:gold_ingot").unwrap();
        host.registries
            .resolve_items([iron_id.clone(), gold_id.clone()])
            .unwrap();
        let iron_key = host.item_key(&iron_id).unwrap();
        let gold_key = host.item_key(&gold_id).unwrap();

        host.level.block_entity([0, 64, 0]).with_items(2);
        host.level
            .block_entity([0, 64, 0])
            .items
            .as_mut()
            .unwrap()
            .slots[0] = Some(ItemStack::new(iron_key, 12).unwrap());
        host.level
            .block_entity([0, 64, 0])
            .items
            .as_mut()
            .unwrap()
            .slots[1] = Some(ItemStack::new(gold_key, 5).unwrap());

        let server: &mut dyn ServerHost = &mut host;
        let cap = level.capability(server, &ITEMS, [0, 64, 0], None).unwrap();

        assert_eq!(
            get_contained_resource(server, &cap, |r: &ItemResource| r.item() == gold_key),
            5
        );
        assert_eq!(
            get_contained_resource(server, &cap, |r: &ItemResource| r.item() == iron_key),
            12
        );

        let found = get_type_to_extract(
            server,
            None,
            &cap,
            |_: &dyn Host, r: &ItemResource| r.item() == gold_key,
            None,
        )
        .unwrap();
        assert_eq!(found.map(|r| r.item()), Some(gold_key));
    }
}
