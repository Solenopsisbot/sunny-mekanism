// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The portable teleporter's server handler (`PacketPortableTeleporterTeleport#handle`).
//!
//! The item is one of the teleporter network's clients: it names a frequency, the frequency answers
//! the closest teleporter to the holder, and the trip costs the item's own energy — not a block's
//! buffer. Java's body, in order (`PacketPortableTeleporterTeleport.java:55-100`):
//!
//! 1. the hand holds exactly one `MekanismItems.PORTABLE_TELEPORTER` (`getResource().is(...)` and
//!    `getAmount() == 1`) that the player may access (`IItemSecurityUtils.canAccess`);
//! 2. the frequency `identity` names exists for them, and has a closest block that is a loaded
//!    teleporter;
//! 3. a player in playing mode pays `TileEntityTeleporter.calculateEnergyCost(player, teleWorld,
//!    coords, true)` from the item, and a creative or spectator player pays nothing;
//! 4. after the event permits the move and travel succeeds, the destination records the player
//!    and starts its five-tick cooldown;
//! 5. the container they had open closes, the portal burst is sent to the players tracking where
//!    they left, and `PLAYER_TELEPORT` plays at both ends.
//!
//! [`teleport`] is the whole sequence; [`held_teleporter`] and [`destination`] are its two gates, so
//! each is tested without a world.
//!
//! One deliberate difference: Java anchors the portal burst at the destination's coordinates in the
//! *source* level (`PacketUtils.sendToAllTracking(..., player.level(), coords.pos())`), so a
//! cross-dimension trip draws nothing. The port sends the burst where the player left, which is what
//! the client draws for every other trip this crate makes ([`send_portal_fx`]).

use std::sync::{Arc, Mutex};

use mekanism_api::event::PortableTeleporterTeleportEvent;
use mekanism_api::security::{SecurityUtils as SecurityUtilsApi, item_owner, item_security};
use mekanism_security::frequency::FrequencyType;
use mekanism_security::frequency::manager::with_manager;
use mekanism_security::security::SecurityUtils;
use mod_api::{
    BlockPos, Direction, EnergyHandler, GameMode, Hand, Host, HostTransaction, ITEM_ENERGY,
    Identifier, ItemPlace, PlayerRef, ServerHost,
};

use super::frequency::TeleporterFrequency;
use super::registry::{self, TeleporterKey};
use super::tile::{DimensionScales, TeleportCosts, TeleporterState, target_pos};
use super::travel::{self, move_entity, play_teleport_sound, record_arrival, send_portal_fx};

/// `MekanismItems.PORTABLE_TELEPORTER`.
pub const ITEM_ID: &str = "mekanism:portable_teleporter";

/// `Inventory.SLOT_OFFHAND`: the off-hand slot index of an `ItemPlace::PlayerSlot`
/// (`ItemAccessUtils.playerHandAccess`).
pub const OFFHAND_SLOT: i32 = -106;

/// The item place a hand holds (`ItemAccessUtils.playerHandAccess`), without the
/// `InfiniteMaterials` wrapper Java adds for a creative player: the energy must come out of the
/// stack itself.
pub fn hand_place(host: &dyn Host, player: PlayerRef, hand: Hand) -> Option<ItemPlace> {
    let slot = match hand {
        Hand::Main => player.selected_slot(host)? as i32,
        Hand::Off => OFFHAND_SLOT,
    };
    Some(ItemPlace::PlayerSlot {
        player: player.uuid(),
        slot,
    })
}

/// Java's item gate: one portable teleporter, and its owner lets the player use it.
pub fn held_teleporter(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    hand: Hand,
) -> Option<ItemPlace> {
    let place = hand_place(host, player, hand)?;
    let resource = place.resource(host)?;
    if resource.item().id(host) != Some(ITEM_ID) || place.amount(host) != 1 {
        return None;
    }
    let security = item_security(host, &place);
    let owner = item_owner(host, &place);
    if !SecurityUtils::get().can_access_player(host, player, security.as_deref(), owner.as_deref())
    {
        return None;
    }
    Some(place)
}

/// Where a portable trip goes: the destination block, its dimension and the teleporter's state.
pub struct PortableDestination {
    /// The level the trip ends in.
    pub dimension: Identifier,
    /// The destination teleporter's block.
    pub pos: [i32; 3],
    /// The destination teleporter's state, for its frame direction, cooldown and teleport cache.
    pub state: Arc<Mutex<TeleporterState>>,
}

/// The frequency's closest teleporter to `player`, when it is loaded
/// (`FrequencyTypes.TELEPORTER.getFrequency` and `WorldUtils.getTileEntity`).
pub fn destination(
    host: &dyn ServerHost,
    player: PlayerRef,
    identity: &mekanism_security::frequency::FrequencyIdentity,
) -> Option<PortableDestination> {
    let uuid = player.uuid();
    // `with_manager` answers `None` when the world has no frequency manager and the lookup another
    // `None`; both are Java's `getFrequency` returning null.
    let coords = with_manager(|manager| {
        let frequency = manager.frequency::<TeleporterFrequency>(
            host,
            FrequencyType::Teleporter,
            identity,
            Some(uuid),
        )?;
        let dimension = Identifier::parse(player.level(host)?.dimension().id(host)?)
            .inspect_err(|error| log::error!("reading player dimension: {error:?}"))
            .ok()?;
        let [x, y, z] = player.entity().block_position(host)?;
        frequency.closest_for(&dimension, BlockPos::new(x, y, z))
    })??;
    let pos = [coords.pos().x, coords.pos().y, coords.pos().z];
    let key = TeleporterKey::new(coords.dimension().to_string(), pos);
    let state = registry::at(&key)?;
    Some(PortableDestination {
        dimension: coords.dimension().clone(),
        pos,
        state,
    })
}

/// The whole handler: `false` for every refusal Java makes silently.
///
/// The energy is paid inside the transaction that also fires the event and moves the player, so a
/// cancelled event or a refused move rolls the payment back, as Java's root transaction does.
pub fn teleport(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    hand: Hand,
    identity: &mekanism_security::frequency::FrequencyIdentity,
) -> bool {
    let Some(place) = held_teleporter(host, player, hand) else {
        return false;
    };
    let Some(destination) = destination(host, player, identity) else {
        return false;
    };
    let Some(source_level) = player.level(host) else {
        return false;
    };
    let Some(source_dimension) = source_level.dimension().id(host).and_then(|id| {
        Identifier::parse(id)
            .inspect_err(|error| log::error!("reading source dimension: {error:?}"))
            .ok()
    }) else {
        return false;
    };
    let same_dimension = destination.dimension == source_dimension;
    let target_level = if same_dimension {
        Some(source_level)
    } else {
        host.level(destination.dimension.to_string().as_str())
    };
    let Some(target_level) = target_level else {
        return false;
    };
    if !same_dimension && player.entity().can_change_level(host, target_level) != Some(true) {
        return false;
    }
    let Some(origin) = player.entity().position(host) else {
        return false;
    };
    let Some([x, y, z]) = player.entity().block_position(host) else {
        return false;
    };
    let frame = destination
        .state
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .frame_direction;
    let target = target_pos(destination.pos, frame);
    let scales: Option<DimensionScales> = if same_dimension {
        None
    } else {
        travel::source_and_target_scales(host, source_level, target_level)
    };
    let cost = if is_playing_mode(host, player) {
        let Ok(riders) =
            travel::travel_passengers(host, player.entity(), same_dimension, target_level)
                .inspect_err(|e| log::error!("reading portable teleporter passengers: {e:?}"))
        else {
            return false;
        };
        TeleportCosts::portable().cost(origin, destination.pos, scales, riders.len())
    } else {
        0
    };
    let outcome = host.transaction(|host, tx| -> Result<[f64; 3], ()> {
        if cost > 0 {
            let Some(energy) = place.capability(host, &ITEM_ENERGY) else {
                return Err(());
            };
            let paid = cost as u32;
            let extracted = energy.extract(host, tx, paid).map_err(|_| ())?;
            if extracted < paid {
                return Err(());
            }
        }
        let mut event = PortableTeleporterTeleportEvent::new(
            player,
            source_dimension.clone(),
            destination.dimension.clone(),
            target_level,
            BlockPos::new(target[0], target[1], target[2]),
            place.clone(),
            i64::from(cost),
        );
        if host.post(&mut event).cancelled {
            return Err(());
        }
        let point = event.target;
        let moved = move_entity(
            host,
            player.entity(),
            target_level,
            same_dimension,
            destination.dimension.to_string().as_str(),
            point,
            &destination.state,
        );
        if moved { Ok(point) } else { Err(()) }
    });
    let Ok(point) = outcome else {
        return false;
    };
    record_arrival(&destination.state, [player.uuid()]);
    // Java closes the container the player had open and resets the fall counter
    // (`player.closeContainer()`); Sunrise's close is the menu's.
    if let Some(menu) = player.container_menu(host) {
        menu.close_container(host);
    }
    send_portal_fx(host, source_level, [x, y, z], Direction::Up);
    play_teleport_sound(
        host,
        source_level,
        player.entity(),
        origin,
        point,
        same_dimension,
    );
    true
}

/// `MekanismUtils.isPlayingMode`: only a player in playing mode pays for a trip.
fn is_playing_mode(host: &dyn Host, player: PlayerRef) -> bool {
    matches!(
        player.game_mode(host),
        Some(GameMode::Survival | GameMode::Adventure)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::testing::FakeHost;
    use mod_api::{ItemResource, ItemStack};

    /// The stack `id` x`count` in a fresh player's main hand: a new host per case, because the item
    /// table is process-wide but the inventory is not.
    fn gate(id: &str, count: u32) -> bool {
        let mut host = FakeHost::new();
        host.join(9, 1);
        let item = crate::tests::test_item(&mut host, id);
        let player = mod_api::prelude::PlayersHost::player(&host, 9).expect("the player joined");
        let place = hand_place(&host, player, Hand::Main).expect("a main-hand slot");
        let resource = ItemResource::of(&ItemStack::new(item, count).expect("a positive count"));
        host.transaction(|host, tx| -> Result<(), ()> {
            place.insert(host, tx, &resource, count).map_err(|_| ())?;
            Ok(())
        })
        .expect("the hand takes the stack");
        let amount = place.amount(&mut host);
        assert_eq!(amount, count, "the hand holds what was put there");
        held_teleporter(&mut host, player, Hand::Main).is_some()
    }

    /// `PacketPortableTeleporterTeleport#handle`'s item gate
    /// (`PacketPortableTeleporterTeleport.java:57`): the hand must hold exactly one
    /// `MekanismItems.PORTABLE_TELEPORTER` (`getResource().is(...)` and `getAmount() == 1`).
    #[test]
    fn only_one_portable_teleporter_in_the_hand_passes_the_gate() {
        assert!(
            gate(ITEM_ID, 1),
            "one portable teleporter is the case Java acts on"
        );
        assert!(
            !gate(ITEM_ID, 2),
            "two stacks are refused by `getAmount() == 1`"
        );
        assert!(!gate("minecraft:dirt", 1), "another item is refused");
    }
}
