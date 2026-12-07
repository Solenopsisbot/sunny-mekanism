// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The two security payloads a client receives: the whole table once, during the configuration
//! phase, and one player's settings whenever they change.
//!
//! `PacketSyncSecurity` was ported by package B3 together with the client caches it fills
//! ([`mekanism_security::security::sync`]); it is re-exported here so this package's table names
//! every channel it registers. [`BatchSecurityUpdate`] is the configuration-phase one.

use mekanism_security::SecurityData;
use mekanism_security::security::sync as security_sync;
use mod_api::{IPayloadContext, PayloadId, PayloadRegistrar};

/// Every player's security settings, sent once while the client configures
/// (`PacketBatchSecurityUpdate`).
#[derive(Clone, Debug, Default, PartialEq, Eq, mod_api::Wire)]
pub struct BatchSecurityUpdate {
    /// Each owner's settings, by owner UUID (`securityMap`).
    pub security_map: Vec<(u128, SecurityData)>,
    /// Each owner's last known username, by owner UUID (`uuidMap`).
    pub uuid_map: Vec<(u128, String)>,
}

/// The payload's channel (`PacketBatchSecurityUpdate.TYPE`).
pub const BATCH_SECURITY_ID: &str = "mekanism:batch_security";

/// The single-player security payload's channel (`PacketSyncSecurity.TYPE`), for the ledger.
pub const SYNC_SECURITY_ID: &str = security_sync::CHANNEL_ID;

payload_token!(BATCH_SECURITY, batch_channel, BatchSecurityUpdate, ToClient);

/// Registers the batch payload.
///
/// The single-player one is registered by [`security_sync::register`], which the security package
/// calls from its own `Hooks::register`: registering it twice would refuse the load.
pub fn register(view: &mut PayloadRegistrar<'_>) {
    let channel = view.configuration_to_client_typed::<BatchSecurityUpdate>(
        PayloadId(BATCH_SECURITY_ID.to_owned()),
        |value, context| handle_batch_security(context, value),
    );
    install_once!(BATCH_SECURITY, channel);
}

/// `PacketBatchSecurityUpdate#handle`: replace the client's whole security table.
///
/// Java's handler is `clear()` then `putAll(...)` for both maps, which
/// [`security_sync::replace`] does in one call: whatever the payload does not carry is gone, so a
/// client that joins a second server keeps nothing of the first.
fn handle_batch_security(
    context: &mut dyn IPayloadContext,
    value: BatchSecurityUpdate,
) -> Result<(), String> {
    let _ = context;
    security_sync::replace(&value.security_map, &value.uuid_map);
    Ok(())
}
