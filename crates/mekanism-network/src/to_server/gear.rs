// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The three payloads a key press sends: the generic key map, a mode change on an equipment slot,
//! and the Curios variant of the same.

use crate::codec::GearType;
use crate::to_client::player_data::{self, PlayerData};
use crate::utils;
use mekanism_items::DisplayChange;
use mod_api::{
    ClientHost, EquipmentSlot, IPayloadContext, PayloadId, PayloadRegistrar, PlayerRef, ServerHost,
};
use std::sync::OnceLock;

/// A held key, added to or removed from the player's key map (`PacketKey`).
///
/// Mekanism watches a few of its own key bindings on the server (`Mekanism.keyMap`) so a client
/// that presses one while a menu is open still changes the machine: the payload is the binding's
/// id and whether the key went down or up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct Key {
    /// The key binding's id (`key`).
    pub key: i32,
    /// Whether the key went down (`true`) or up (`false`) (`add`).
    pub add: bool,
}

/// The payload's channel (`PacketKey.TYPE`).
pub const KEY_ID: &str = "mekanism:key";

/// A mode change on one of the player's equipment slots (`PacketModeChange`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct ModeChange {
    /// The slot whose item changes mode (`slot`).
    pub slot: EquipmentSlot,
    /// Which way to step: `1` forward, `-1` back (`shift`).
    pub shift: i32,
    /// Whether to show the change to nearby players (`displayChangeMessage`).
    pub display_change_message: bool,
}

/// The payload's channel (`PacketModeChange.TYPE`).
pub const MODE_ID: &str = "mekanism:mode";

/// A mode change on a Curios slot (`PacketModeChangeCurios`).
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct ModeChangeCurios {
    /// The Curios slot type's identifier (`slotType`).
    pub slot_type: String,
    /// The slot index inside that type (`slot`).
    pub slot: i32,
    /// Which way to step (`shift`).
    pub shift: i32,
    /// Whether to show the change to nearby players (`displayChangeMessage`).
    pub display_change_message: bool,
}

/// The payload's channel (`PacketModeChangeCurios.TYPE`).
pub const MODE_CURIOS_ID: &str = "mekanism:mode_curios";

/// A gear state change on a player (`PacketGearStateUpdate`).
///
/// The client sends this when a jetpack, scuba mask or gravitational modulator is switched on or
/// off, and the server repeats the whole of that player's state to everyone tracking them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct GearStateUpdate {
    /// Which piece of gear (`gearType`).
    pub gear_type: GearType,
    /// The player it belongs to (`uuid`).
    pub uuid: u128,
    /// Whether it is now on (`state`).
    pub state: bool,
}

/// The payload's channel (`PacketGearStateUpdate.TYPE`).
pub const UPDATE_GEAR_ID: &str = "mekanism:update_gear";

payload_token!(KEY_CHANNEL, key_channel, Key, ToServer);
payload_token!(MODE_CHANNEL, mode_change_channel, ModeChange, ToServer);
payload_token!(
    MODE_CURIOS_CHANNEL,
    mode_change_curios_channel,
    ModeChangeCurios,
    ToServer
);
payload_token!(
    UPDATE_GEAR_CHANNEL,
    gear_state_update_channel,
    GearStateUpdate,
    ToServer
);

/// The mod owns the equipped items and the player state on each side of the connection.
pub trait GearActions: Sync + Send {
    fn key(&self, player: PlayerRef, key: Key);
    fn change_mode(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        value: ModeChange,
        display: DisplayChange,
    ) -> Result<(), String>;
    fn update_gear(&self, value: GearStateUpdate) -> PlayerData;
    fn player_data(&self, host: &mut dyn ClientHost, data: PlayerData);
    fn reset_client(&self, uuid: u128, local: PlayerRef);
}

static ACTIONS: OnceLock<&'static dyn GearActions> = OnceLock::new();

pub fn install_actions(actions: &'static dyn GearActions) {
    ACTIONS.get_or_init(|| actions);
}

pub(crate) fn actions() -> Result<&'static dyn GearActions, String> {
    ACTIONS
        .get()
        .copied()
        .ok_or_else(|| String::from("gear actions are unavailable"))
}

/// Registers the four gear payloads.
pub fn register(view: &mut PayloadRegistrar<'_>) {
    let channel = view
        .play_to_server_typed::<Key>(PayloadId(KEY_ID.to_owned()), |value, context| {
            handle_key(context, value)
        });
    install_once!(KEY_CHANNEL, channel);
    let channel = view
        .play_to_server_typed::<ModeChange>(PayloadId(MODE_ID.to_owned()), |value, context| {
            handle_mode_change(context, value)
        });
    install_once!(MODE_CHANNEL, channel);
    let channel = view.play_to_server_typed::<ModeChangeCurios>(
        PayloadId(MODE_CURIOS_ID.to_owned()),
        |value, context| handle_mode_change_curios(context, value),
    );
    install_once!(MODE_CURIOS_CHANNEL, channel);
    let channel = view.play_to_server_typed::<GearStateUpdate>(
        PayloadId(UPDATE_GEAR_ID.to_owned()),
        |value, context| handle_gear_state_update(context, value),
    );
    install_once!(UPDATE_GEAR_CHANNEL, channel);
}

/// `PacketKey#handle`: add the key to or remove it from the sender's key map.
fn handle_key(context: &mut dyn IPayloadContext, value: Key) -> Result<(), String> {
    let player = context
        .player()
        .map_err(|error| format!("key: {error:?}"))?;
    actions()?.key(player, value);
    Ok(())
}

/// Step the equipped item's mode under its security policy (PacketModeChange.java:47–64).
fn handle_mode_change(context: &mut dyn IPayloadContext, value: ModeChange) -> Result<(), String> {
    let player = context
        .player()
        .map_err(|error| format!("mode: {error:?}"))?;
    let host = context
        .server_host()
        .map_err(|error| format!("mode: {error:?}"))?;
    let display = if !value.display_change_message {
        DisplayChange::None
    } else if value.slot == EquipmentSlot::MainHand {
        DisplayChange::MainHand
    } else {
        DisplayChange::Other
    };
    actions()?.change_mode(host, player, value, display)
}

/// `PacketModeChangeCurios#handle`: the same for a Curios slot, when Curios is installed.
///
/// LATER(C1/integration): `ICuriosHelper` is the Curios bridge, which the integration package owns;
/// a peer without Curios sends nothing.
fn handle_mode_change_curios(
    context: &mut dyn IPayloadContext,
    value: ModeChangeCurios,
) -> Result<(), String> {
    let Ok(player) = context.player() else {
        return Err(String::from("mode_curios outside play"));
    };
    let host = context
        .server_host()
        .map_err(|error| format!("mode_curios: {error:?}"))?;
    let _ = (player, host);
    let _ = value;
    utils::later("mode_curios", "C1, the Curios integration");
    Ok(())
}

/// `PacketGearStateUpdate#handle`: record the reported state and resend the player's whole state to
/// everyone tracking them (`PacketPlayerData`).
fn handle_gear_state_update(
    context: &mut dyn IPayloadContext,
    value: GearStateUpdate,
) -> Result<(), String> {
    let player = context
        .player()
        .map_err(|error| format!("update_gear: {error:?}"))?;
    let host = context
        .server_host()
        .map_err(|error| format!("update_gear: {error:?}"))?;
    if value.uuid != player.uuid() {
        return Err(String::from(
            "update_gear: sender does not own this gear state",
        ));
    }
    let body = player.body(host).ok_or("update_gear: sender has no body")?;
    let data = actions()?.update_gear(value);
    player_data::send_to_tracking(host, body.entity(), &data)
        .ok_or_else(|| String::from("player_data channel is unavailable"))?
        .map(|_recipients| ())
        .map_err(|error| format!("update_gear: {error:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::to_server::gui::fake::FakePayload;
    use mod_api::prelude::PlayersHost;
    use std::collections::HashSet;
    use std::sync::{LazyLock, Mutex};

    #[derive(Default)]
    struct Keys(Mutex<HashSet<(u128, i32)>>);
    impl GearActions for Keys {
        fn key(&self, player: PlayerRef, key: Key) {
            let mut keys = self.0.lock().unwrap();
            if key.add {
                keys.insert((player.uuid(), key.key));
            } else {
                keys.remove(&(player.uuid(), key.key));
            }
        }
        fn change_mode(
            &self,
            _: &mut dyn ServerHost,
            _: PlayerRef,
            _: ModeChange,
            _: DisplayChange,
        ) -> Result<(), String> {
            unreachable!()
        }
        fn update_gear(&self, _: GearStateUpdate) -> PlayerData {
            unreachable!()
        }
        fn player_data(&self, _: &mut dyn ClientHost, _: PlayerData) {
            unreachable!()
        }
        fn reset_client(&self, _: u128, _: PlayerRef) {
            unreachable!()
        }
    }

    // PacketKey.java:29–35 addresses the sender even when two players hold the same key.
    #[test]
    fn releasing_a_key_only_changes_the_senders_key_set() {
        static KEYS: LazyLock<Keys> = LazyLock::new(Keys::default);
        install_actions(&*KEYS);
        let (mut context, _) = FakePayload::with_tile([0; 3]);
        let first = context.player;
        context.host.join(12, 2);
        let second = context.host.player(12).unwrap();
        for sender in [first, second] {
            context.player = sender;
            handle_key(&mut context, Key { key: 0, add: true }).unwrap();
        }
        assert_eq!(
            *KEYS.0.lock().unwrap(),
            HashSet::from([(first.uuid(), 0), (second.uuid(), 0)])
        );
        context.player = first;
        handle_key(&mut context, Key { key: 0, add: false }).unwrap();
        assert_eq!(*KEYS.0.lock().unwrap(), HashSet::from([(second.uuid(), 0)]));
    }

    #[test]
    fn a_bodyless_sender_cannot_update_or_broadcast_gear() {
        let (mut context, _) = FakePayload::with_tile([0; 3]);
        let uuid = context.player.uuid();
        context.host.players.get_mut(uuid).unwrap().entity = 0;
        let update = GearStateUpdate {
            gear_type: GearType::Jetpack,
            uuid,
            state: true,
        };
        assert!(
            handle_gear_state_update(&mut context, update)
                .unwrap_err()
                .contains("no body")
        );
        assert!(context.host.payloads.is_empty());
    }

    #[test]
    fn a_sender_cannot_change_another_players_gear_flags() {
        let (mut context, _) = FakePayload::with_tile([0; 3]);
        let update = GearStateUpdate {
            gear_type: GearType::Jetpack,
            uuid: 12,
            state: true,
        };
        assert!(
            handle_gear_state_update(&mut context, update)
                .unwrap_err()
                .contains("sender does not own")
        );
        assert!(context.host.payloads.is_empty());
    }
}
