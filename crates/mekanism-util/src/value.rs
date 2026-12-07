// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Container save/load helpers (`mekanism.common.util.ValueUtils`).
//!
//! Java reads and writes a container through its own `stackHelper()`; the mod API passes the
//! resource's [`ResourceTagCodec`] (A2's `LargeResourceStack.StackHelper`) alongside the
//! container, because a container does not own a codec.

use mekanism_api::resource::{ResourceContainer, ResourceTagCodec};
use mod_api::{Compound, Host};

/// Stores `container` under `key`, skipping empty containers (`ValueUtils.storeNonEmpty`).
pub fn store_non_empty<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &dyn Host,
    output: &mut Compound,
    key: &str,
    container: &dyn ResourceContainer<R>,
    codec: &dyn ResourceTagCodec<R>,
) {
    if !container.is_empty() {
        codec.store_non_empty(host, output, key, &container.as_stack());
    }
}

/// Loads `key` into `container`, leaving it empty when the key is absent or invalid
/// (`ValueUtils.readOrEmpty`).
pub fn read_or_empty<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &dyn Host,
    input: &Compound,
    key: &str,
    container: &dyn ResourceContainer<R>,
    codec: &dyn ResourceTagCodec<R>,
) -> Result<(), mod_api::InvalidTransactionContext> {
    let stack = codec.read_or_empty(host, input, key);
    container.set_contents(stack, None)
}
