// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's security modes, owners and the frequency system ported to Sunrise's native mod API
//! (`mod_api`).
//!
//! Covers package B3 of the Mekanism → Sunrise port (`mekanism/common/lib/security`,
//! `mekanism/common/lib/frequency`, 2,324 Java lines):
//!
//! - [`frequency`]: the frequency framework — [`frequency::FrequencyType`] (`FrequencyTypes`'
//!   registered types), the shared [`frequency::FrequencyBase`] (`Frequency`), the
//!   [`frequency::FrequencyLookup`] that stores a player's or the world's frequencies of one type
//!   and security mode, the [`frequency::FrequencyController`] that owns a type's public,
//!   private and trusted lookups, and the [`frequency::manager`] that persists them with the
//!   world and ticks the types that ask for it.
//! - [`security`]: [`security::SecurityUtils`] (access checks, the security desk's override and
//!   the operator bypass), [`security::SecurityFrequency`] (a player's default mode and trusted
//!   list), the block/entity/item capability front-ends, and the `mekanism:sync_security` payload
//!   with its client-side caches.
//!
//! The concrete frequency types of later packages plug in here: E16's `QIOFrequency`,
//! E18's `TeleporterFrequency` and the entangloporter's `InventoryFrequency` implement
//! [`frequency::Frequency`] for their type and register their controller through
//! [`frequency::manager::FrequencyManager::ensure`].
//!
//! Storage follows Sunrise rather than NeoForge's `SavedData`: `FrequencyLookup` files live under
//! the world folder (`ServerHost::world_dir`) so the save's own copy and backup carry them, and
//! they are written when the world saves. See [`frequency::store`] and `PORTING.md`.

pub mod frequency;
pub mod security;

#[cfg(test)]
mod test_support;

pub use frequency::{
    ControllerType, Frequency, FrequencyBase, FrequencyController, FrequencyIdentity, FrequencyKey,
    FrequencyLookup, FrequencyType, IdentitySerializer,
};
pub use security::{SecurityData, SecurityFrequency, SecurityUtils};
