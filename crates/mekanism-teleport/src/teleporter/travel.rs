// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The teleporter's travel: one server tick of `TileEntityTeleporter.onUpdateServer`, the check
//! that decides whether a trip happens (`canTeleport`) and the trip itself (`teleport`).
//!
//! The tick reads a level and writes to it through the host, so everything here takes a
//! [`ServerHost`]. What it does to an entity is the one thing this port does *not* reimplement:
//! a same-dimension move is [`EntityRef::teleport_to`] (`Entity.teleportTo`, which for a player is
//! the connection's teleport packet) and a cross-dimension one is
//! [`EntityRef::teleport_to_level`](mod_api::EntityRef::teleport_to_level) (`Entity.teleport` with a
//! `TeleportTransition`), the game's own travel path, with the yaw the destination teleporter gives
//! the player. Passengers come along because the game's teleport takes a vehicle's riders.
//!
//! # Reaching the destination teleporter
//!
//! Java holds the destination's tile object and writes its cooldown and "already teleported" set.
//! The port has no cross-block-entity hand, so every teleporter registers its state in
//! [`registry`] when its part is created and the source reaches the destination's state through
//! that: the only shared mutable state here, and the one place a teleporter writes another tile.

use mekanism_api::automation_type::AutomationType;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::event::TeleporterTeleportEvent;
use mekanism_network::to_client::misc::PortalFx;
use mod_api::{
    BlockKey, Direction, EntityRef, Host, HostTransaction, LevelRef, ServerHost, TransactionContext,
};
use std::ops::ControlFlow;
use std::sync::Mutex;

use crate::teleporter::frequency::{NetworkView, global_pos};
use crate::teleporter::registry::{self, TeleporterKey};
use crate::teleporter::tile::{
    HORIZONTAL, TELEPORT_DELAY, TeleportCosts, TeleportPlan, TeleporterState, TeleporterStatus,
    align_player_yaw, clean_teleport_cache, find_frame, target_pos,
};

/// The block a teleporter's frame is made of (`MekanismBlocks.TELEPORTER_FRAME`).
pub const FRAME_BLOCK: &str = "mekanism:teleporter_frame";

/// The entity type tag a teleporter refuses (`Tags.EntityTypes.TELEPORTING_NOT_SUPPORTED`).
pub const TELEPORTING_NOT_SUPPORTED: &str = "c:teleporting_not_supported";

/// The player teleport sound (`SoundEvents.PLAYER_TELEPORT`).
pub const PLAYER_TELEPORT_SOUND: &str = "minecraft:entity.player.teleport";
/// A fox's teleport sound (`SoundEvents.FOX_TELEPORT`).
pub const FOX_TELEPORT_SOUND: &str = "minecraft:entity.fox.teleport";
/// A shulker's teleport sound (`SoundEvents.SHULKER_TELEPORT`).
pub const SHULKER_TELEPORT_SOUND: &str = "minecraft:entity.shulker.teleport";
/// The fallback teleport sound (`SoundEvents.ENDERMAN_TELEPORT`).
pub const ENDERMAN_TELEPORT_SOUND: &str = "minecraft:entity.enderman.teleport";

/// The fixed things one teleporter's tick reads: where it is, what its frame is made of, what pays
/// for a trip and what the trip costs.
pub struct TeleporterPort<'a> {
    /// The teleporter's level.
    pub level: LevelRef,
    /// The teleporter's block position.
    pub pos: [i32; 3],
    /// The teleporter frame block, resolved once at registration.
    pub frame_block: BlockKey,
    /// The tile's energy buffer (`energyContainer`).
    pub energy: &'a dyn EnergyContainer,
    /// The configured costs (`MekanismConfig.usage.teleporter`).
    pub costs: TeleportCosts,
}

/// One server tick (`onUpdateServer`). Answers whether the client needs an update packet: the
/// status changed, or the portal started or stopped rendering (which also changes the comparator).
///
/// The part calls this with its own energy slot, which fills first: Java's `energySlot.fillContainerOrConvert`
/// runs at the end of the same tick, and the slot's own call covers it.
///
/// `network` is the selected network's [`NetworkView`], copied out of the frequency manager before
/// the tick; `None` for a block with no selection. `can_function` is `canFunction()`
/// (`TileEntityMekanism.java:1131-1133`): the redstone mode still lets the block teleport.
pub fn tick(
    host: &mut dyn ServerHost,
    port: &TeleporterPort<'_>,
    state: &mut TeleporterState,
    network: Option<&NetworkView>,
    can_function: bool,
) -> bool {
    let was_rendering = state.should_render;
    let previous_status = state.status;
    if state.needs_bounds() {
        state.reset_bounds(port.pos);
    }
    let plan = can_teleport(host, port, state, network);
    state.status = plan.status;
    if plan.status.is_ready()
        && state.tele_delay == 0
        && can_function
        && let Some(network) = network
    {
        teleport(host, port, state, network, &plan);
    }
    // `if (teleDelay == 0 && teleportBounds != null && !didTeleport.isEmpty()) cleanTeleportCache`
    if state.tele_delay == 0 && state.teleport_bounds.is_some() && !state.did_teleport.is_empty() {
        clean_cache(host, port.level, state);
    }
    state.should_render = plan.status.is_ready();
    state.tele_delay = (state.tele_delay - 1).max(0);
    state.should_render != was_rendering || state.status != previous_status
}

/// Sunrise's level walk visits the entity store, while player bodies live in
/// the server roster. Use the same open-box intersection for entry and for
/// retaining the destination's cooldown, including a player touching two cells.
fn opening_entities(
    host: &dyn ServerHost,
    level: LevelRef,
    min: [f64; 3],
    max: [f64; 3],
) -> Result<Vec<EntityRef>, mod_api::LevelReadError> {
    let mut entities = Vec::new();
    let _ = level.visit_entities_in(host, min, max, &mut |entity| {
        entities.push(entity);
        ControlFlow::Continue(())
    })?;
    let _ = level.visit_online_players(host, &mut |player| {
        let Some(body) = player.body(host) else {
            return ControlFlow::Continue(());
        };
        let entity = body.entity();
        if let Some([low, high]) = entity.bounding_box(host)
            && (0..3).all(|i| low[i] < max[i] && high[i] > min[i])
            && !entities.contains(&entity)
        {
            entities.push(entity);
        }
        ControlFlow::Continue(())
    })?;
    Ok(entities)
}

/// `cleanTeleportCache`: keep only the entities that are still in the opening.
fn clean_cache(host: &mut dyn ServerHost, level: LevelRef, state: &mut TeleporterState) {
    let Some([min, max]) = state.teleport_bounds else {
        return;
    };
    let entities = match opening_entities(host, level, min, max) {
        Ok(entities) => entities,
        Err(error) => {
            log::error!("reading teleporter cache bounds: {error:?}");
            return;
        }
    };
    let mut ids = Vec::with_capacity(entities.len());
    for entity in entities {
        if let Some(uuid) = entity.uuid(host) {
            ids.push(uuid);
        }
    }
    clean_teleport_cache(&ids, &mut state.did_teleport);
}

/// `isFrame`: the block at an **absolute** position is a teleporter frame.
///
/// [`find_frame`] adds the teleporter's position to each offset before it asks
/// (`TileEntityTeleporter.java:610-611`: `pos.setWithOffset(worldPosition, xOffset, …)`), so this
/// must not add the position again.
fn is_frame(host: &dyn Host, level: LevelRef, at: [i32; 3], frame: BlockKey) -> bool {
    level.block(host, at) == Some(frame)
}

/// `canTeleport`: the frame, the destination, the entities and the energy, in Java's order.
fn can_teleport(
    host: &mut dyn ServerHost,
    port: &TeleporterPort<'_>,
    state: &mut TeleporterState,
    network: Option<&NetworkView>,
) -> TeleportPlan {
    let frame = find_frame(port.pos, |at| {
        is_frame(host, port.level, at, port.frame_block)
    });
    let Some((direction, rotated)) = frame else {
        state.frame_direction = None;
        return TeleportPlan::none(TeleporterStatus::NoFrame);
    };
    if state.frame_direction != Some(direction) || state.frame_rotated != rotated {
        state.frame_direction = Some(direction);
        state.frame_rotated = rotated;
        state.reset_bounds(port.pos);
    }
    let Some(source_dimension) = global_pos(host, port.level, port.pos) else {
        return TeleportPlan::none(TeleporterStatus::NoDestination);
    };
    let Some(destination) = network.and_then(|network| network.closest.clone()) else {
        return TeleportPlan::none(TeleporterStatus::NoDestination);
    };
    let same_dimension = destination.dimension() == source_dimension.dimension();
    if !same_dimension && !can_enter_destination(host, port.level, &destination) {
        return TeleportPlan::none(TeleporterStatus::NoDestination);
    }
    let target_level = if same_dimension {
        port.level
    } else {
        match host.level(destination.dimension().to_string().as_str()) {
            Some(level) => level,
            None => return TeleportPlan::none(TeleporterStatus::NoDestination),
        }
    };
    let Some([min, max]) = state.teleport_bounds else {
        return TeleportPlan::none(TeleporterStatus::NoFrame);
    };
    let candidates = match opening_entities(host, port.level, min, max) {
        Ok(entities) => entities,
        Err(error) => {
            log::error!("reading teleporter candidates: {error:?}");
            return TeleportPlan::none(TeleporterStatus::NoDestination);
        }
    };
    let mut entities = Vec::with_capacity(candidates.len());
    for entity in candidates {
        if can_teleport_entity(host, entity, same_dimension, target_level, state) {
            entities.push(entity);
        }
    }
    let scales = (!same_dimension)
        .then(|| source_and_target_scales(host, port.level, target_level))
        .flatten();
    if !same_dimension && scales.is_none() {
        return TeleportPlan::none(TeleporterStatus::NoDestination);
    }
    let mut sum = 0i32;
    for &entity in &entities {
        let Some(from) = entity.position(host) else {
            return TeleportPlan::none(TeleporterStatus::NoDestination);
        };
        let Ok(riders) = travel_passengers(host, entity, same_dimension, target_level)
            .inspect_err(|e| log::error!("reading teleporter passengers: {e:?}"))
        else {
            return TeleportPlan::none(TeleporterStatus::NoDestination);
        };
        let cost = entity_cost(port.costs, from, &destination, scales, riders.len());
        let Some(next) = sum.checked_add(cost) else {
            return TeleportPlan::none(TeleporterStatus::NotEnoughEnergy);
        };
        sum = next;
    }
    if !energy_available(host, port.energy, sum) {
        return TeleportPlan::none(TeleporterStatus::NotEnoughEnergy);
    }
    TeleportPlan {
        status: TeleporterStatus::Ready,
        destination: Some(destination),
        entities,
    }
}

// ServerLevel.isAllowedToEnterPortal applies this rule to an incoming Nether trip.
fn can_enter_destination(
    host: &dyn Host,
    source: LevelRef,
    destination: &mod_api::GlobalPos,
) -> bool {
    destination.dimension().as_str() != "minecraft:the_nether"
        || matches!(
            source.game_rule(host, "minecraft:allow_entering_nether_using_portals"),
            Ok(Some(mod_api::GameRuleValue::Bool(true)))
        )
}

/// The source and target levels' coordinate scales (`DimensionType.coordinateScale`).
pub(crate) fn source_and_target_scales(
    host: &dyn Host,
    source: LevelRef,
    target: LevelRef,
) -> Option<crate::teleporter::tile::DimensionScales> {
    let source = source.dimension_type(host)?;
    let target = target.dimension_type(host)?;
    Some(crate::teleporter::tile::DimensionScales {
        source: source.coordinate_scale,
        target: target.coordinate_scale,
    })
}

/// One entity's cost (`calculateEnergyCost(entity, targetWorld, coords, false)`).
fn entity_cost(
    costs: TeleportCosts,
    from: [f64; 3],
    destination: &mod_api::GlobalPos,
    scales: Option<crate::teleporter::tile::DimensionScales>,
    passengers: usize,
) -> i32 {
    costs.cost(
        from,
        [
            destination.pos().x,
            destination.pos().y,
            destination.pos().z,
        ],
        scales,
        passengers,
    )
}

/// `canTeleportEntity`: whether this entity may go through at all.
fn can_teleport_entity(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    same_dimension: bool,
    target_level: LevelRef,
    state: &TeleporterState,
) -> bool {
    if entity.spectator(host) != Some(false)
        || entity.is_passenger(host) != Some(false)
        || entity.is_part(host) != Some(false)
        || (!same_dimension && entity.can_change_level(host, target_level) != Some(true))
    {
        return false;
    }
    let can_use_portal = match host.living(entity) {
        Some(living) => living.can_use_portal(host),
        None => entity.is_alive(host),
    };
    if can_use_portal != Some(true) {
        return false;
    }
    if let Some(id) = entity.kind(host).and_then(|kind| kind.id(host))
        && host.entity_type_in_tag(id.as_str(), TELEPORTING_NOT_SUPPORTED)
    {
        return false;
    }
    match entity.uuid(host) {
        Some(uuid) => !state.has_teleported(uuid),
        None => false,
    }
}

/// Walk the direct riders of each eligible vehicle; a refused rider's subtree stays behind.
pub(crate) fn travel_passengers(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    same_dimension: bool,
    target_level: LevelRef,
) -> Result<Vec<EntityRef>, mod_api::EntityReadError> {
    eligible_descendants(
        entity,
        |parent, children| {
            parent
                .visit_passengers(host, &mut |child| {
                    children.push(child);
                    ControlFlow::Continue(())
                })
                .map(|_| ())
        },
        |child| same_dimension || child.can_change_level(host, target_level) == Some(true),
    )
}

fn eligible_descendants<T: Copy, E>(
    root: T,
    mut append_children: impl FnMut(T, &mut Vec<T>) -> Result<(), E>,
    mut can_travel: impl FnMut(T) -> bool,
) -> Result<Vec<T>, E> {
    let mut riders = Vec::new();
    let mut children = Vec::new();
    let mut parent = root;
    let mut next = 0;
    loop {
        append_children(parent, &mut children)?;
        riders.extend(children.drain(..).filter(|&child| can_travel(child)));
        let Some(&rider) = riders.get(next) else {
            return Ok(riders);
        };
        parent = rider;
        next += 1;
    }
}

/// Simulate `amount`'s extraction (`Transaction.open` around `extract`), answering whether the
/// buffer could pay.
fn energy_available(host: &mut dyn ServerHost, energy: &dyn EnergyContainer, amount: i32) -> bool {
    // Carry the simulated extraction out through the deliberate rollback.
    mekanism_api::transaction::simulate(host, |host, tx| {
        energy.extract_energy(amount, host, tx, AutomationType::Internal)
    })
    .inspect_err(|e| log::error!("simulating teleporter energy extraction: {e:?}"))
    .is_ok_and(|extracted| extracted >= amount)
}

/// `teleport`: move every entity the plan collected, paying per entity in its own transaction.
fn teleport(
    host: &mut dyn ServerHost,
    port: &TeleporterPort<'_>,
    state: &mut TeleporterState,
    network: &NetworkView,
    plan: &TeleportPlan,
) {
    let Some(destination) = plan.destination.as_ref() else {
        return;
    };
    let Some(source_dimension) = global_pos(host, port.level, port.pos) else {
        return;
    };
    let same_dimension = source_dimension.dimension() == destination.dimension();
    let dimension = destination.dimension().to_string();
    let Some(target_level) = host.level(&dimension) else {
        return;
    };
    let pos = destination.pos();
    let destination_pos = [pos.x, pos.y, pos.z];
    let Some(destination_tile) = registry::at(&TeleporterKey::new(&dimension, destination_pos))
    else {
        return;
    };
    let scales = if same_dimension {
        None
    } else {
        source_and_target_scales(host, port.level, target_level)
    };
    if !same_dimension && scales.is_none() {
        return;
    }
    let target_position = target_pos(
        destination_pos,
        destination_tile
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .frame_direction,
    );
    let target_block =
        mod_api::BlockPos::new(target_position[0], target_position[1], target_position[2]);
    for &entity in &plan.entities {
        if !can_teleport_entity(host, entity, same_dimension, target_level, state) {
            continue;
        }
        let Ok(riders) = travel_passengers(host, entity, same_dimension, target_level)
            .inspect_err(|e| log::error!("reading teleporting passengers: {e:?}"))
        else {
            continue;
        };
        let Some(origin) = entity.position(host) else {
            continue;
        };
        let cost = entity_cost(port.costs, origin, destination, scales, riders.len());
        // Crossing a level can invalidate the original handles. Capture identities before travel.
        let ids: Vec<_> = std::iter::once(entity)
            .chain(riders)
            .filter_map(|e| e.uuid(host))
            .collect();
        let outcome = host.transaction(|host: &mut dyn ServerHost, tx: &TransactionContext| {
            if port
                .energy
                .extract_energy(cost, host, tx, AutomationType::Internal)
                .map_err(|e| log::error!("paying teleporter cost: {e:?}"))?
                < cost
            {
                return Err(());
            }
            let mut event = TeleporterTeleportEvent::new(
                entity,
                source_dimension.dimension().clone(),
                destination.dimension().clone(),
                target_level,
                target_block,
                i64::from(cost),
            );
            if host.post(&mut event).cancelled {
                return Err(());
            }
            let target = event.target;
            if move_entity(
                host,
                entity,
                target_level,
                same_dimension,
                &dimension,
                target,
                &destination_tile,
            ) {
                Ok(target)
            } else {
                Err(())
            }
        });
        let Ok(event_target) = outcome else { continue };
        record_arrival(&destination_tile, ids);
        send_teleport_particles(host, network, &source_dimension, state.frame_direction);
        play_teleport_sound(
            host,
            port.level,
            entity,
            origin,
            event_target,
            same_dimension,
        );
    }
}

/// Moves one entity to the destination, with the destination teleporter's yaw for a player.
///
/// The same-dimension arm is `Entity.teleportTo` (or, for a player, `ServerPlayer.connection.teleport`,
/// which is [`EntityRef::teleport_to`]'s player arm); the other is `Entity.teleport(transition)`.
pub(crate) fn move_entity(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    target_level: LevelRef,
    same_dimension: bool,
    dimension: &str,
    target: [f64; 3],
    destination_tile: &Mutex<TeleporterState>,
) -> bool {
    let rotation = entity.rotation(host);
    let player = entity
        .kind(host)
        .and_then(|k| k.id(host))
        .is_some_and(|k| k.as_str() == "minecraft:player");
    let rotation = travel_rotation(rotation, player, |yaw| {
        let frame = destination_tile
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .frame_direction;
        let mut first_empty = None;
        if matches!(frame, None | Some(Direction::Up | Direction::Down)) {
            let at = [
                (target[0].floor() as i32),
                (target[1].floor() as i32),
                (target[2].floor() as i32),
            ];
            for side in HORIZONTAL {
                let step = side.normal();
                if is_empty_block(
                    host,
                    target_level,
                    [at[0] + step[0], at[1] + step[1], at[2] + step[2]],
                ) {
                    first_empty = Some(side);
                    break;
                }
            }
        }
        align_player_yaw(frame, first_empty, yaw)
    });
    if same_dimension {
        entity.teleport_to(host, target, rotation)
    } else {
        entity.teleport_to_level(host, dimension, target, rotation)
    }
}

fn travel_rotation(
    rotation: Option<[f32; 2]>,
    player: bool,
    align: impl FnOnce(f32) -> f32,
) -> Option<[f32; 2]> {
    rotation.map(|[yaw, pitch]| [if player { align(yaw) } else { yaw }, pitch])
}

/// Whether the block at `at` is air, so a player coming out of an unframed teleporter can be
/// turned towards it (`level.isEmptyBlock`).
fn is_empty_block(host: &dyn Host, level: LevelRef, at: [i32; 3]) -> bool {
    match host.block_key("minecraft:air") {
        Some(air) => level.block(host, at) == Some(air),
        None => false,
    }
}

pub(crate) fn record_arrival(tile: &Mutex<TeleporterState>, ids: impl IntoIterator<Item = u128>) {
    let mut state = tile.lock().unwrap_or_else(|poison| poison.into_inner());
    for id in ids {
        state.mark_teleported(id);
    }
    state.tele_delay = TELEPORT_DELAY;
}

/// `sendTeleportParticles` for every teleporter on the network: the client draws two bursts, so
/// the payload names the block and the direction the second one takes.
fn send_teleport_particles(
    host: &mut dyn ServerHost,
    network: &NetworkView,
    source: &mod_api::GlobalPos,
    source_frame: Option<Direction>,
) {
    for coords in &network.active {
        let Some(level) = host.level(coords.dimension().to_string().as_str()) else {
            continue;
        };
        let frame = if coords == source {
            source_frame
        } else {
            let Some(tile) = registry::at(&TeleporterKey::new(
                coords.dimension().to_string(),
                [coords.pos().x, coords.pos().y, coords.pos().z],
            )) else {
                continue;
            };
            tile.lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .frame_direction
        };
        let pos = target_pos([coords.pos().x, coords.pos().y, coords.pos().z], frame);
        let direction = match frame {
            None | Some(Direction::Up) | Some(Direction::Down) => Direction::Up,
            Some(side) => side,
        };
        send_portal_fx(host, level, pos, direction);
    }
}

/// `PacketUtils.sendToAllTracking(new PacketPortalFX(pos, direction), level, pos)`: one portal
/// burst, to every player tracking the chunk the payload names.
pub(crate) fn send_portal_fx(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    direction: Direction,
) {
    let Some(chunk) = host.chunk(level, [pos[0] >> 4, pos[2] >> 4]) else {
        return;
    };
    let payload = PortalFx {
        pos: mod_api::BlockPos::new(pos[0], pos[1], pos[2]),
        direction,
    };
    if let Some(channel) = mekanism_network::to_client::misc::portal_fx_channel()
        && let Err(e) = channel.send_tracking_chunk(host, chunk, &payload)
    {
        log::error!("sending portal effects at {pos:?}: {e:?}");
    }
}

/// `getTeleportSound` played at the source and, when the entity went far, at the destination too.
pub(crate) fn play_teleport_sound(
    host: &mut dyn ServerHost,
    level: LevelRef,
    entity: EntityRef,
    origin: [f64; 3],
    target: [f64; 3],
    same_dimension: bool,
) {
    let sound = match entity
        .kind(host)
        .and_then(|kind| kind.id(host).map(|id| id.as_str().to_owned()))
    {
        Some(id) if id == "minecraft:player" => PLAYER_TELEPORT_SOUND,
        Some(id) if id == "minecraft:fox" => FOX_TELEPORT_SOUND,
        Some(id) if id == "minecraft:shulker" => SHULKER_TELEPORT_SOUND,
        _ => ENDERMAN_TELEPORT_SOUND,
    };
    let Some(source) = entity.sound_source(host) else {
        return;
    };
    let dx = target[0] - origin[0];
    let dy = target[1] - origin[1];
    let dz = target[2] - origin[2];
    if !same_dimension || dx * dx + dy * dy + dz * dz >= 25.0 {
        level.play_sound(host, sound, origin, source, 1.0, 1.0, None);
    }
    level.play_sound(host, sound, target, source, 1.0, 1.0, None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::{BlockPos, GameRuleValue, GlobalPos, Identifier, testing::FakeHost};

    #[test]
    fn forbidden_nether_entry_is_refused_before_pricing() {
        // TileEntityTeleporter.java:277–291 checks the target before collecting or pricing entities.
        let mut host = FakeHost::new();
        let level = host.level.level();
        let at = |id| GlobalPos::new(Identifier::parse(id).unwrap(), BlockPos::new(1, 64, 2));
        let nether = at("minecraft:the_nether");
        assert!(can_enter_destination(&host, level, &nether));
        assert!(level.set_game_rule(
            &mut host,
            "allow_entering_nether_using_portals",
            GameRuleValue::Bool(false)
        ));
        assert!(!can_enter_destination(&host, level, &nether));
        assert!(can_enter_destination(
            &host,
            level,
            &at("minecraft:the_end")
        ));
    }

    #[test]
    fn cross_level_price_and_arrival_omit_a_refused_riders_descendants() {
        // TileEntityTeleporter.java:406–414,537–543 recurses only through eligible riders.
        let seats = [vec![1, 2], vec![3], vec![4], vec![], vec![]];
        let riders = |cross_level: bool| {
            eligible_descendants(
                0,
                |parent: usize, out| {
                    out.extend(&seats[parent]);
                    Ok::<_, ()>(())
                },
                |child| !cross_level || child != 1,
            )
            .unwrap()
        };
        assert_eq!(riders(true), [2, 4]);
        assert_eq!(riders(false), [1, 2, 3, 4]);
    }

    #[test]
    fn only_players_turn_to_the_exit() {
        // TileEntityTeleporter.java:420–435,462 keeps a non-player's yaw and every entity's pitch.
        assert_eq!(
            travel_rotation(Some([37.0, -15.0]), false, |_| 180.0),
            Some([37.0, -15.0])
        );
        assert_eq!(
            travel_rotation(Some([37.0, -15.0]), true, |_| 180.0),
            Some([180.0, -15.0])
        );
    }
}
