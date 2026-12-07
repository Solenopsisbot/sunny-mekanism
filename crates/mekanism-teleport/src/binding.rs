// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The teleporter's half of C4's [`FrequencyBinding`]: selecting, re-validating and releasing a
//! [`TeleporterFrequency`] or an [`InventoryFrequency`] in the world's frequency manager.
//!
//! C4's `TileComponentFrequency` owns what is not typed (the track table, the selected
//! *identities*, the flags and the save format) and asks a [`FrequencyBinding`] for the four
//! operations that need the concrete type. Java's component is generic over `FrequencyType<FREQ>`
//! and holds the frequency objects, so its `setFrequencyFromData`, `updateFrequency`, `deactivate`
//! and `removeFrequencyFromData` are the four bodies of [`ManagerBinding`], with
//! `FrequencyManager` in place of the static lookups.
//!
//! [`ManagerBinding`] lives in `mekanism-tile` beside the trait it implements
//! (`crates/mekanism-tile/src/component/frequency.rs`), because a typed frequency is every
//! machine's and not only the teleporter's: E16's QIO network is the second user. This module
//! re-exports it and adds the two registrations this package owns, so the teleporter and the
//! entangloporter name it exactly as they did.
//!
//! # The old frequency
//!
//! Java's `setFrequencyFromData` deactivates the frequency the block used before selecting the new
//! one. The port's trait hands `select` no old identity (the component keeps it), so a binding
//! remembers the identity it last selected itself: `select` writes it, `refresh` and `release`
//! keep it in step, and a component and its binding agree on what the block is using as long as
//! both are driven by the component.
//!
//! # Registration
//!
//! A frequency type exists for the manager once a package registers it
//! ([`register_frequencies`]), the way E16's QIO package registers `FrequencyType::Qio`. The core
//! mod calls this after `mekanism_security::frequency::manager::server_load`.

use mekanism_security::FrequencyType;
use mekanism_security::frequency::manager::with_manager;
use mod_api::ServerHost;

pub use mekanism_tile::component::frequency::{FrequencyBinding, ManagerBinding, OwnerLookup};

use crate::entangloporter::InventoryFrequency;
use crate::teleporter::TeleporterFrequency;

/// Registers the frequency types this package owns: the teleporter network
/// (`FrequencyTypes.TELEPORTER`) and the entangloporter's inventory network
/// (`FrequencyTypes.INVENTORY`).
///
/// Both are `PUBLIC_PRIVATE_TRUSTED` in `FrequencyTypes`, which is how
/// [`FrequencyManager::ensure`](mekanism_security::FrequencyManager::ensure) creates their
/// controllers.
pub fn register_frequencies(host: &dyn ServerHost) -> bool {
    with_manager(|manager| {
        let teleporter = manager.ensure::<TeleporterFrequency>(FrequencyType::Teleporter, host);
        let inventory = manager.ensure::<InventoryFrequency>(FrequencyType::Inventory, host);
        teleporter && inventory
    })
    .unwrap_or(false)
}
