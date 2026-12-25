// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The client-facing payloads that show something: a block being broken, a lightning bolt, a
//! teleporter's particles, a recipe transfer's answer, a movement change and the "mode changed"
//! notice.

use crate::codec::LightningPreset;
use mod_api::{
    BlockPos, ClientHost, Direction, IPayloadContext, MoveWriteError, PayloadAccepted, PayloadId,
    PayloadRegistrar, PayloadSendError, Vec3,
};
use std::sync::RwLock;

/// Show a block's breaking effect at a position (`PacketHitBlockEffect`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct HitBlockEffect {
    /// The block's position (`pos`).
    pub pos: BlockPos,
    /// The face that was hit (`direction`).
    pub direction: Direction,
    /// Whether the hit makes a sound (`playSound`).
    pub play_sound: bool,
}

/// The payload's channel (`PacketHitBlockEffect.TYPE`).
pub const HIT_BLOCK_ID: &str = "mekanism:hit_block";

/// Draw a lightning bolt between two points (`PacketLightningRender`).
#[derive(Clone, Copy, Debug, PartialEq, mod_api::Wire)]
pub struct LightningRender {
    /// Which bolt to draw (`preset`).
    pub preset: LightningPreset,
    /// The renderer the bolt belongs to, so a later packet can update it (`renderer`).
    pub renderer: i32,
    /// The bolt's start (`start`).
    pub start: [f32; 3],
    /// The bolt's end (`end`).
    pub end: [f32; 3],
    /// How many segments the bolt is drawn with (`segments`).
    pub segments: i32,
}

/// The payload's channel (`PacketLightningRender.TYPE`).
pub const LIGHTNING_RENDER_ID: &str = "mekanism:render_bolt";

/// Show a teleporter's particles at a position and the block above it (`PacketPortalFX`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct PortalFx {
    /// The teleporter's position (`pos`).
    pub pos: BlockPos,
    /// The face the second burst appears on (`direction`), `UP` when the sender used the
    /// one-argument constructor.
    pub direction: Direction,
}

/// The payload's channel (`PacketPortalFX.TYPE`).
pub const PORTAL_FX_ID: &str = "mekanism:portal_fx";

/// The answer to a recipe transfer (`PacketRecipeTransferResult`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct RecipeTransferResult {
    /// The transfer the client is waiting on (`transferId`).
    pub transfer_id: i32,
    /// Whether the transfer happened (`successful`).
    pub successful: bool,
}

/// The payload's channel (`PacketRecipeTransferResult.TYPE`).
pub const RECIPE_TRANSFER_RESULT_ID: &str = "mekanism:recipe_transfer_result";

/// Set the receiving player's movement (`PacketSetDeltaMovement`).
#[derive(Clone, Copy, Debug, PartialEq, mod_api::Wire)]
pub struct SetDeltaMovement {
    /// The movement to apply (`deltaMovement`).
    pub delta_movement: Vec3,
}

/// The payload's channel (`PacketSetDeltaMovement.TYPE`).
pub const SET_DELTA_MOVEMENT_ID: &str = "mekanism:set_delta_movement";

payload_token!(
    HIT_BLOCK_CHANNEL,
    hit_block_effect_channel,
    HitBlockEffect,
    ToClient
);
payload_token!(
    LIGHTNING_RENDER_CHANNEL,
    lightning_render_channel,
    LightningRender,
    ToClient
);
payload_token!(PORTAL_FX_CHANNEL, portal_fx_channel, PortalFx, ToClient);
payload_token!(
    RECIPE_TRANSFER_RESULT_CHANNEL,
    recipe_transfer_result_channel,
    RecipeTransferResult,
    ToClient
);
payload_token!(
    SET_DELTA_MOVEMENT_CHANNEL,
    set_delta_movement_channel,
    SetDeltaMovement,
    ToClient
);

/// The "your mode changed" notice's channel (`Mekanism.rl("show_mode_change")`).
pub const SHOW_MODE_CHANGE_ID: &str = "mekanism:show_mode_change";

payload_token!(SHOW_MODE_CHANGE, show_mode_change_channel, (), ToClient);

/// Registers the six client-facing show payloads.
pub fn register(view: &mut PayloadRegistrar<'_>) {
    let channel = view.play_to_client_typed::<HitBlockEffect>(
        PayloadId(HIT_BLOCK_ID.to_owned()),
        |value, context| handle_hit_block(context, value),
    );
    install_once!(HIT_BLOCK_CHANNEL, channel);
    let channel = view.play_to_client_typed::<LightningRender>(
        PayloadId(LIGHTNING_RENDER_ID.to_owned()),
        |value, context| handle_lightning(context, value),
    );
    install_once!(LIGHTNING_RENDER_CHANNEL, channel);
    let channel = view
        .play_to_client_typed::<PortalFx>(PayloadId(PORTAL_FX_ID.to_owned()), |value, context| {
            handle_portal_fx(context, value)
        });
    install_once!(PORTAL_FX_CHANNEL, channel);
    let channel = view.play_to_client_typed::<RecipeTransferResult>(
        PayloadId(RECIPE_TRANSFER_RESULT_ID.to_owned()),
        |value, context| handle_recipe_transfer_result(context, value),
    );
    install_once!(RECIPE_TRANSFER_RESULT_CHANNEL, channel);
    let channel = view.play_to_client_typed::<SetDeltaMovement>(
        PayloadId(SET_DELTA_MOVEMENT_ID.to_owned()),
        |value, context| handle_set_delta_movement(context, value),
    );
    install_once!(SET_DELTA_MOVEMENT_CHANNEL, channel);
    // A unit payload: the notice carries no data, so its body is empty.
    let channel = view
        .play_to_client_typed::<()>(PayloadId(SHOW_MODE_CHANGE_ID.to_owned()), |(), _context| {
            Ok(())
        });
    install_once!(SHOW_MODE_CHANGE, channel);
}

/// Sends the recipe transfer's answer on the connection the request arrived on
/// (`context.reply(new PacketRecipeTransferResult(transferId, successful))`).
///
/// Returns `None` when the channel was not registered, which only a unit test's bare context
/// sees.
pub fn send_reply(
    context: &mut dyn IPayloadContext,
    transfer_id: i32,
    successful: bool,
) -> Option<Result<PayloadAccepted, PayloadSendError>> {
    let channel = recipe_transfer_result_channel()?;
    Some(channel.reply(
        context,
        &RecipeTransferResult {
            transfer_id,
            successful,
        },
    ))
}

// ---------------------------------------------------------------------------------------------
// The client sink: the effects this crate cannot perform itself
// ---------------------------------------------------------------------------------------------

/// What a client does with a server-to-client payload when the crate that does it sits *above*
/// `mekanism-network` (`mekanism-render`, the recipe viewer, the transmitter registry, the
/// transporter tiles and the QIO viewer all do, per `cargo tree -i`).
///
/// A handler here decides and this sink applies, as `Host` hooks do: the network crate checks the
/// payload (channel, window, position) and the sink performs the client's write. Every method
/// returns whether the client took the value, so a handler can log a payload the mod's client half
/// has not wired yet; the default answers `false`, which is a client that installed nothing.
///
/// # Installing it
///
/// [`install_client_sink`] takes the one implementation for the process, which the mod's client
/// side installs once during registration. It is a seam and not a dependency because
/// `mekanism-render` and `mekanism-client` depend on this crate and a crate below them can never
/// depend on them back.
pub trait ClientSink: Send + Sync {
    /// Show a block's hit effect on `host`'s client level: the mining crumb on `direction` and,
    /// when `play_sound`, the hit sound (`Level#addBreakingBlockEffects`).
    fn hit_block(&self, host: &mut dyn ClientHost, value: &HitBlockEffect) -> bool;
    /// Queue the configured bolt in the client renderer.
    fn lightning(&self, _host: &mut dyn ClientHost, _value: &LightningRender) -> bool {
        false
    }
    /// Emit the teleporter's two interleaved particle bursts.
    fn portal_fx(&self, _host: &mut dyn ClientHost, _value: &PortalFx) -> bool {
        false
    }
    /// Finish only the request identified by this reply.
    fn complete_transfer(&self, _transfer_id: i32, _successful: bool) -> bool {
        false
    }
}

/// The installed client sink, if the mod's client half installed one.
///
/// A `RwLock` rather than a `OnceLock` so a test can install its own and put the process back
/// afterwards; payload handlers are not a hot path (one per packet), and the lock is taken once per
/// handler.
static CLIENT_SINK: RwLock<Option<&'static dyn ClientSink>> = RwLock::new(None);

/// Installs the one client sink for this process, from the mod's client registration
/// (`ClientRegistration`'s init). Returns whether this call was the first.
pub fn install_client_sink(sink: &'static dyn ClientSink) -> bool {
    let mut slot = CLIENT_SINK
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let first = slot.is_none();
    *slot = Some(sink);
    first
}

/// Takes the client sink back out, which only a test does: the process has one for the session.
#[cfg(test)]
fn uninstall_client_sink() {
    let mut slot = CLIENT_SINK
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *slot = None;
}

/// The installed client sink, or `None` when the mod's client half has not installed one.
pub fn client_sink() -> Option<&'static dyn ClientSink> {
    *CLIENT_SINK
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

// ---------------------------------------------------------------------------------------------
// The handlers
// ---------------------------------------------------------------------------------------------

/// `PacketHitBlockEffect#handle`: `level.addBreakingBlockEffects(pos, direction, playSound)`.
///
/// The effect is vanilla's `ClientLevel` hit path — the mining crumb on the hit face, after the
/// optional hit sound — so the client sink draws it from the loaded level's block at `pos`. A
/// client with no level, or a block there that is not loaded, shows nothing.
pub fn show_hit_block(host: &mut dyn ClientHost, value: &HitBlockEffect) -> bool {
    match client_sink() {
        Some(sink) => sink.hit_block(host, value),
        None => {
            log::debug!("mekanism: hit_block arrived; no client sink is installed");
            false
        }
    }
}

fn handle_hit_block(
    context: &mut dyn IPayloadContext,
    value: HitBlockEffect,
) -> Result<(), String> {
    let host = context
        .client_host()
        .map_err(|error| format!("{error:?}"))?;
    show_hit_block(host, &value);
    Ok(())
}

fn handle_lightning(
    context: &mut dyn IPayloadContext,
    value: LightningRender,
) -> Result<(), String> {
    if let Some(sink) = client_sink() {
        sink.lightning(
            context
                .client_host()
                .map_err(|error| format!("{error:?}"))?,
            &value,
        );
    }
    Ok(())
}

fn handle_portal_fx(context: &mut dyn IPayloadContext, value: PortalFx) -> Result<(), String> {
    if let Some(sink) = client_sink() {
        sink.portal_fx(
            context
                .client_host()
                .map_err(|error| format!("{error:?}"))?,
            &value,
        );
    }
    Ok(())
}

fn handle_recipe_transfer_result(
    _context: &mut dyn IPayloadContext,
    value: RecipeTransferResult,
) -> Result<(), String> {
    if let Some(sink) = client_sink() {
        sink.complete_transfer(value.transfer_id, value.successful);
    }
    Ok(())
}

/// `PacketSetDeltaMovement#handle`: `player.lerpMotion(deltaMovement)`, which vanilla defines as
/// `setDeltaMovement(movement)` — the velocity is replaced, not added to.
///
/// The write is the local player's, on the client that received the payload, so it is this
/// crate's own: [`EntityRef::set_delta_movement`] has the client arm.
pub fn set_player_motion(
    host: &mut dyn ClientHost,
    player: mod_api::EntityRef,
    movement: Vec3,
) -> Result<(), MoveWriteError> {
    player.set_delta_movement(host, [movement.x, movement.y, movement.z])
}

fn handle_set_delta_movement(
    context: &mut dyn IPayloadContext,
    value: SetDeltaMovement,
) -> Result<(), String> {
    let player = context.player().map_err(|error| format!("{error:?}"))?;
    let host = context
        .client_host()
        .map_err(|error| format!("{error:?}"))?;
    let body = player.body(host).ok_or("movement target has no body")?;
    set_player_motion(host, body.entity(), value.delta_movement).map_err(|error| error.to_string())
}

/// Sends the notice to one player (`PacketHandler#showModeChange`).
pub fn send_show_mode_change(
    host: &mut dyn mod_api::ServerHost,
    player: mod_api::PlayerRef,
) -> Option<Result<PayloadAccepted, PayloadSendError>> {
    let channel = show_mode_change_channel()?;
    Some(channel.send(host, player, &()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::wire::{Reader, Writer};

    #[test]
    fn a_lightning_bolt_is_preset_renderer_two_vectors_and_segments() {
        let bolt = LightningRender {
            preset: LightningPreset::ToolAoe,
            renderer: 4,
            start: [1.5, 2.0, -3.25],
            end: [0.0, 64.0, 8.0],
            segments: 12,
        };
        let mut writer = Writer::new();
        writer.put(&bolt);
        assert!(writer.error().is_none());
        let bytes = writer.into_bytes();
        let mut expected = 1u32.to_le_bytes().to_vec(); // TOOL_AOE
        expected.extend_from_slice(&4i32.to_le_bytes());
        for value in [1.5f32, 2.0, -3.25, 0.0, 64.0, 8.0] {
            expected.extend_from_slice(&value.to_le_bytes());
        }
        expected.extend_from_slice(&12i32.to_le_bytes());
        assert_eq!(bytes, expected);
        let mut reader = Reader::new(&bytes);
        assert_eq!(reader.take::<LightningRender>().expect("decodes"), bolt);
    }

    /// A client sink sees the payload this crate hands it, which is what installing one is for.
    #[test]
    fn the_installed_client_sink_receives_the_hit_effect() {
        use mod_api::testing::FakeHost;
        use std::sync::Mutex;

        static SEEN: Mutex<Option<HitBlockEffect>> = Mutex::new(None);

        struct Sink;
        impl ClientSink for Sink {
            fn hit_block(&self, _: &mut dyn ClientHost, value: &HitBlockEffect) -> bool {
                *SEEN.lock().unwrap() = Some(*value);
                true
            }
        }
        static SINK: Sink = Sink;

        // A client that installed nothing takes nothing.
        uninstall_client_sink();
        let value = HitBlockEffect {
            pos: BlockPos { x: 4, y: 64, z: -7 },
            direction: Direction::Up,
            play_sound: true,
        };
        let mut fake = FakeHost::new();
        assert!(!show_hit_block(&mut fake as &mut dyn ClientHost, &value));

        install_client_sink(&SINK);
        assert!(show_hit_block(&mut fake as &mut dyn ClientHost, &value));
        assert_eq!(*SEEN.lock().unwrap(), Some(value));

        uninstall_client_sink();
    }

    /// `PacketSetDeltaMovement` replaces the player's velocity with the payload's, which is what
    /// vanilla's `lerpMotion` does:
    ///
    /// ```java
    /// public void lerpMotion(final Vec3 movement) { setDeltaMovement(movement); }
    /// ```
    ///
    /// The write is `EntityRef::set_delta_movement`'s client arm, and a host that cannot perform a
    /// client write says so instead of claiming success: `FakeHost` is a `ClientHost` whose
    /// `client_backend_mut` keeps the trait's default `None`, so the payload's write is refused
    /// with [`MoveWriteError::Unavailable`].
    ///
    /// GAP: a mod crate cannot build a client host *with* a backend — `ClientBackendMutRef::of` is
    /// `pub(crate)` and the only route is `mod_api::__private` — so the landing itself is covered
    /// inside the API crate (`crates/sunrise-mod-vocab/src/entity/move_write_error.rs`), where a
    /// stub backend records `entity_set_delta_movement`. `docs/gaps/port-w14.md` asks for a public
    /// test double.
    #[test]
    fn a_movement_payload_goes_through_the_client_motion_write() {
        use mod_api::prelude::PlayersHost;
        use mod_api::testing::FakeHost;

        let mut fake = FakeHost::new();
        fake.join(42, 4);
        let player = fake
            .player(42)
            .expect("the joined player")
            .body(&fake)
            .unwrap();

        assert_eq!(
            set_player_motion(
                &mut fake as &mut dyn ClientHost,
                player.entity(),
                Vec3 {
                    x: 0.5,
                    y: -0.25,
                    z: 2.0
                }
            ),
            Err(MoveWriteError::Unavailable),
            "a client host without a backend refuses the write"
        );
    }
}
