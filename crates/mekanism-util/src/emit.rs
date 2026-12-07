// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Capability-cache handler collection helpers (`mekanism.common.util.EmitUtils`).
//!
//! Fair multi-acceptor splitting (`sendToAcceptors` over `Target`/`SplitInfo`) depends on
//! `lib/distribution` (package E5) and is deferred there.

use mod_api::{BlockCapabilityCache, Capability, ServerHost};

/// Collects references to all currently-present handlers from a slice of
/// [`BlockCapabilityCache`]s (`EmitUtils.getHandlersFromCaches`).
pub fn get_handlers_from_caches<'a, T: ?Sized + 'static>(
    host: &mut dyn ServerHost,
    caches: &'a mut [BlockCapabilityCache<T>],
) -> Vec<&'a Capability<T>> {
    if caches.is_empty() {
        return Vec::new();
    }
    let mut handlers = Vec::with_capacity(caches.len());
    for cache in caches {
        if let Some(cap) = cache.get(host) {
            handlers.push(cap);
        }
    }
    handlers
}
