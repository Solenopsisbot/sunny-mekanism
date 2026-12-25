// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.common.network.PacketUtils`: the lengths, the optional-double codec and the three
//! broadcast shapes Mekanism's packets use.

use mekanism_helpers::math::range3d::Range3D;
use mod_api::{ChunkRef, LevelRef, PayloadSendError, PlayerRef, ServerHost, ToClient};
use std::ops::ControlFlow;

/// The longest username a payload carries (`PacketUtils.LAST_USERNAME_LENGTH`):
/// `Math.max(SharedConstants.MAX_PLAYER_NAME_LENGTH, 38)`, where 38 is a name that could not be
/// resolved and travelled as two characters plus a hyphenated UUID.
pub const LAST_USERNAME_LENGTH: usize = 38;

/// Says, once per packet at debug level, that a payload's handler is waiting on an unported
/// package.
///
/// Every handler in this crate that cannot finish its work yet calls this with the package names
/// its `PORTING.md` row lists. It is the runtime half of the `LATER(<package>)` notes: a developer
/// running with `RUST_LOG=mekanism_network=debug` sees which payloads arrived and what they await.
pub fn later(payload: &str, packages: &str) {
    log::debug!("mekanism: {payload} arrived; its handler waits on {packages}");
}

/// The block entity at `pos` in the player's level (`PacketUtils.blockEntity(IPayloadContext,
/// BlockPos)`'s unchecked overload for a packed position).
pub fn block_entity(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    pos: mod_api::BlockPos,
) -> Option<mod_api::BlockEntityRef> {
    let level = player.level(host)?;
    host.block_entity(level, [pos.x, pos.y, pos.z])
}

/// The block entity at `pos`, only when `player` may access it
/// (`PacketUtils.blockEntity(IPayloadContext, BlockPos)`).
///
/// This is the check every tile interaction starts with: the block must exist, and the player must
/// pass its security mode (`IBlockSecurityUtils.canAccess`).
pub fn accessible_block_entity(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    pos: mod_api::BlockPos,
) -> Option<mod_api::BlockEntityRef> {
    let level = player.level(host)?;
    let entity = host.block_entity(level, [pos.x, pos.y, pos.z])?;
    mekanism_security::security::block::can_access(host, player, level, pos).then_some(entity)
}

/// Whether any player is watching the chunk `pos` is in (`PacketUtils.hasPlayersTracking`).
/// Vanilla answers this from the chunk map's watcher set; the port asks the same set through
/// [`ChunkRef::visit_watchers`]. A stale or unavailable level, or a position past the world
/// border, has no watchers.
pub fn has_players_tracking(
    host: &dyn ServerHost,
    level: LevelRef,
    pos: mod_api::BlockPos,
) -> bool {
    let Some(chunk) = chunk_at(host, level, pos) else {
        return false;
    };
    match chunk.visit_watchers(host, &mut |_player: PlayerRef| ControlFlow::Break(())) {
        Ok(result) => result.is_break(),
        Err(error) => {
            log::error!("mekanism: cannot read watchers at {pos:?}: {error:?}");
            false
        }
    }
}

/// The chunk holding `pos`, or `None` when the level cannot address it.
fn chunk_at(host: &dyn ServerHost, level: LevelRef, pos: mod_api::BlockPos) -> Option<ChunkRef> {
    level.chunk_ref(host, [pos.x >> 4, pos.z >> 4])
}

/// Sends `value` to every player watching the chunk of `pos` (`PacketUtils.sendToAllTracking`).
///
/// Returns how many sends were accepted; a level that is not open, or a position in no chunk,
/// sends nothing.
pub fn send_to_all_tracking<T>(
    channel: &ToClient<T>,
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: mod_api::BlockPos,
    value: &T,
) -> Result<u32, PayloadSendError>
where
    T: mod_api::wire::Wire,
{
    let Some(chunk) = chunk_at(host, level, pos) else {
        return Ok(0);
    };
    channel.send_tracking_chunk(host, chunk, value)
}

/// Whether a player at `player_x`/`player_z` is within `range` widened by `view_distance`
/// (`PacketUtils.sendToAllTracking(DynamicBufferedNetwork, ...)`'s test).
///
/// Mekanism adds `1.99999` to the player's side and `0.99999` to the range's, keeping the
/// "extra + 1" of the pre-1.20.4 comparison exact. The heights are ignored: the test is
/// horizontal, as it is for a network whose transmitters span the level.
pub fn in_network_range(range: &Range3D, view_distance: i32, player_x: i32, player_z: i32) -> bool {
    let radius = view_distance * 16;
    let player_x = f64::from(player_x);
    let player_z = f64::from(player_z);
    let radius = f64::from(radius);
    player_x + radius + 1.999_99 > f64::from(range.x_min)
        && f64::from(range.x_max) + 0.999_99 > player_x - radius
        && player_z + radius + 1.999_99 > f64::from(range.z_min)
        && f64::from(range.z_max) + 0.999_99 > player_z - radius
}

/// Sends `value` to every player in the network's dimension whose position is inside the
/// network's packet range (`PacketUtils.sendToAllTracking(DynamicBufferedNetwork, ...)`).
///
/// `view_distance` is the server's view distance in chunks
/// (`PlayerList#getViewDistance`), which the host does not expose yet: the caller reads it from
/// its own settings (`server.properties`' `view-distance`). See `docs/gaps/port-c5.md`.
pub fn send_to_network_range<T>(
    channel: &ToClient<T>,
    host: &mut dyn ServerHost,
    range: &Range3D,
    view_distance: i32,
    value: &T,
) -> Result<u32, PayloadSendError>
where
    T: mod_api::wire::Wire,
{
    let mut targets: Vec<PlayerRef> = Vec::new();
    for player in host.players().server_players() {
        let Some(level) = player.level(host) else {
            continue;
        };
        if level.dimension_id() != range.dimension.as_str() {
            continue;
        }
        let Some(pos) = player
            .body(host)
            .and_then(|body| body.entity().position(host))
        else {
            continue;
        };
        if in_network_range(
            range,
            view_distance,
            pos[0].floor() as i32,
            pos[2].floor() as i32,
        ) {
            targets.push(player);
        }
    }
    let mut accepted = 0;
    for player in targets {
        channel.send(host, player, value)?;
        accepted += 1;
    }
    Ok(accepted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::Identifier;

    fn range(x_min: i32, z_min: i32, x_max: i32, z_max: i32) -> Range3D {
        Range3D::new(
            x_min,
            z_min,
            x_max,
            z_max,
            Identifier::parse("minecraft:overworld").expect("a valid id"),
        )
    }

    #[test]
    fn a_player_needs_more_than_the_view_distance_to_leave_the_range() {
        // `PacketUtils`' four comparisons, with the view distance in chunks turned into blocks.
        let range = range(-16, -16, 16, 16);
        assert!(in_network_range(&range, 10, 0, 0));
        // 160 blocks is the view distance; 1.99999 more still reaches the range's edge.
        assert!(in_network_range(&range, 10, 176, 0));
        // Two blocks past the widened range is out.
        assert!(!in_network_range(&range, 10, 178, 0));
        assert!(!in_network_range(&range, 10, -178, 0));
    }
}
