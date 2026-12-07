// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The radiation reading a client shows (`PacketEnvironmentalRadiationData`).
//!
//! The server sends the level around a player and the strongest source behind it, and the client
//! turns both into the HUD's scale and its particles
//! ([`mekanism_radiation::client::ClientRadiation`]).

use mod_api::{
    IPayloadContext, PayloadId, PayloadRegistrar, PayloadSendError, PlayerRef, ServerHost,
};

/// The environmental radiation around a player (`PacketEnvironmentalRadiationData`).
#[derive(Clone, Copy, Debug, PartialEq, mod_api::Wire)]
pub struct EnvironmentalRadiationData {
    /// The radiation level at the player (`radiation`).
    pub radiation: f64,
    /// The strongest source behind it (`maxMagnitude`).
    pub max_magnitude: f64,
}

/// The payload's channel (`PacketEnvironmentalRadiationData.TYPE`).
pub const ENVIRONMENTAL_RADIATION_ID: &str = "mekanism:environmental_radiation";

payload_token!(
    ENVIRONMENTAL_RADIATION_CHANNEL,
    environmental_radiation_data_channel,
    EnvironmentalRadiationData,
    ToClient
);

/// Registers the radiation payload.
pub fn register(view: &mut PayloadRegistrar<'_>) {
    let channel = view.play_to_client_typed::<EnvironmentalRadiationData>(
        PayloadId(ENVIRONMENTAL_RADIATION_ID.to_owned()),
        |value, context| handle_environmental_radiation(context, value),
    );
    install_once!(ENVIRONMENTAL_RADIATION_CHANNEL, channel);
}

/// Sends a reading to one player (`PacketDistributor.sendToPlayer`).
pub fn send(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    value: &EnvironmentalRadiationData,
) -> Option<Result<mod_api::PayloadAccepted, PayloadSendError>> {
    let channel = environmental_radiation_data_channel()?;
    Some(channel.send(host, player, value))
}

/// `PacketEnvironmentalRadiationData#handle`:
/// `ClientRadiation.setClientEnvironmentalRadiation(radiation, maxMagnitude)`.
///
/// The reading goes into the radiation crate's session store, which the HUD's wash, the Geiger
/// counter and the client tick's particles read.
fn handle_environmental_radiation(
    context: &mut dyn IPayloadContext,
    value: EnvironmentalRadiationData,
) -> Result<(), String> {
    let _ = context;
    mekanism_radiation::client::set_environmental_radiation(value.radiation, value.max_magnitude);
    Ok(())
}
