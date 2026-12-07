// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mod events posted by Mekanism on Sunrise's mod event bus (`mekanism.api.event`).
//!
//! Maps `MekanismTeleportEvent` subclasses onto cancellable server-side `mod_api::Event` structs.
//! Because Sunrise dispatches mod events by exact Rust type rather than class inheritance, each
//! concrete teleport source has its own event struct.

use mod_api::{
    BlockHit, BlockPos, EntityRef, GlobalPos, Identifier, ItemPlace, LevelRef, PlayerRef,
};

/// Fired on the server before a player teleports using the Meka-Tool's Teleportation Unit
/// (`MekanismTeleportEvent.MekaTool`).
#[derive(mod_api::Event)]
#[event(id = "mekanism:teleport_meka_tool", side = server, cancellable)]
#[non_exhaustive]
pub struct MekaToolTeleportEvent {
    /// Player teleporting with the Meka-Tool.
    pub player: PlayerRef,
    /// Destination level.
    pub target_level: LevelRef,
    /// Adjusted destination coordinates `[x, y, z]`.
    pub target: [f64; 3],
    /// Item slot/place holding the Meka-Tool.
    pub meka_tool: ItemPlace,
    /// Block hit result targeted by the teleportation unit.
    pub target_block: BlockHit,
    /// Whether a listener cancelled the teleport.
    pub cancelled: bool,
}

impl MekaToolTeleportEvent {
    /// Creates an uncancelled Meka-Tool teleport event.
    pub fn new(
        player: PlayerRef,
        target_level: LevelRef,
        target: [f64; 3],
        meka_tool: ItemPlace,
        target_block: BlockHit,
    ) -> Self {
        Self {
            player,
            target_level,
            target,
            meka_tool,
            target_block,
            cancelled: false,
        }
    }
}

/// Fired on the server before a Robit teleports back home (`MekanismTeleportEvent.Robit`).
#[derive(mod_api::Event)]
#[event(id = "mekanism:teleport_robit", side = server, cancellable)]
#[non_exhaustive]
pub struct RobitTeleportEvent {
    /// The Robit entity teleporting home.
    pub robit: EntityRef,
    /// Current dimension of the Robit before teleporting.
    pub source_dimension: Identifier,
    /// Target dimension of the Robit's home chargepad.
    pub target_dimension: Identifier,
    /// Resolved target level, if currently loaded.
    pub target_level: Option<LevelRef>,
    /// Destination coordinates (`home.x + 0.5, home.y + 0.3, home.z + 0.5`).
    pub target: [f64; 3],
    /// Whether a listener cancelled the teleport.
    pub cancelled: bool,
}

impl RobitTeleportEvent {
    /// Constructs a Robit teleport event from its home [`GlobalPos`], applying Mekanism's
    /// `(+0.5, +0.3, +0.5)` offset (`MekanismTeleportEvent.Robit`).
    pub fn from_home(
        robit: EntityRef,
        source_dimension: Identifier,
        home: &GlobalPos,
        target_level: Option<LevelRef>,
    ) -> Self {
        let pos = home.pos();
        Self {
            robit,
            source_dimension,
            target_dimension: home.dimension().clone(),
            target_level,
            target: [
                f64::from(pos.x) + 0.5,
                f64::from(pos.y) + 0.3,
                f64::from(pos.z) + 0.5,
            ],
            cancelled: false,
        }
    }

    /// Returns `true` if the teleport crosses dimensions (`GlobalTeleport#isTransDimensional`).
    pub fn is_trans_dimensional(&self) -> bool {
        self.source_dimension != self.target_dimension
    }
}

/// Fired on the server before a Teleporter moves an entity (`MekanismTeleportEvent.Teleporter`).
#[derive(mod_api::Event)]
#[event(id = "mekanism:teleport_teleporter", side = server, cancellable)]
#[non_exhaustive]
pub struct TeleporterTeleportEvent {
    /// Base entity teleporting (not fired separately for passengers).
    pub entity: EntityRef,
    /// Current dimension of the entity.
    pub source_dimension: Identifier,
    /// Destination dimension.
    pub target_dimension: Identifier,
    /// Destination level.
    pub target_level: LevelRef,
    /// Destination coordinates (`pos.x + 0.5, pos.y, pos.z + 0.5`).
    pub target: [f64; 3],
    /// Energy required to execute the teleportation.
    pub energy_cost: i64,
    /// Whether a listener cancelled the teleport.
    pub cancelled: bool,
}

impl TeleporterTeleportEvent {
    /// Creates an uncancelled teleporter event, applying Mekanism's `(+0.5, +0.0, +0.5)` offset.
    pub fn new(
        entity: EntityRef,
        source_dimension: Identifier,
        target_dimension: Identifier,
        target_level: LevelRef,
        teleporter_pos: BlockPos,
        energy_cost: i64,
    ) -> Self {
        Self {
            entity,
            source_dimension,
            target_dimension,
            target_level,
            target: [
                f64::from(teleporter_pos.x) + 0.5,
                f64::from(teleporter_pos.y),
                f64::from(teleporter_pos.z) + 0.5,
            ],
            energy_cost,
            cancelled: false,
        }
    }

    /// Returns `true` if the teleport crosses dimensions (`GlobalTeleport#isTransDimensional`).
    pub fn is_trans_dimensional(&self) -> bool {
        self.source_dimension != self.target_dimension
    }
}

/// Fired on the server before a Portable Teleporter moves a player
/// (`MekanismTeleportEvent.PortableTeleporter`).
#[derive(mod_api::Event)]
#[event(id = "mekanism:teleport_portable_teleporter", side = server, cancellable)]
#[non_exhaustive]
pub struct PortableTeleporterTeleportEvent {
    /// Player teleporting with the Portable Teleporter.
    pub player: PlayerRef,
    /// Current dimension of the player.
    pub source_dimension: Identifier,
    /// Destination dimension.
    pub target_dimension: Identifier,
    /// Destination level.
    pub target_level: LevelRef,
    /// Destination coordinates (`pos.x + 0.5, pos.y, pos.z + 0.5`).
    pub target: [f64; 3],
    /// Item slot/place holding the Portable Teleporter.
    pub portable_teleporter: ItemPlace,
    /// Energy required to execute the teleportation.
    pub energy_cost: i64,
    /// Whether a listener cancelled the teleport.
    pub cancelled: bool,
}

impl PortableTeleporterTeleportEvent {
    /// Creates an uncancelled portable teleporter event with Mekanism's `(+0.5, +0.0, +0.5)` offset.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        player: PlayerRef,
        source_dimension: Identifier,
        target_dimension: Identifier,
        target_level: LevelRef,
        teleporter_pos: BlockPos,
        portable_teleporter: ItemPlace,
        energy_cost: i64,
    ) -> Self {
        Self {
            player,
            source_dimension,
            target_dimension,
            target_level,
            target: [
                f64::from(teleporter_pos.x) + 0.5,
                f64::from(teleporter_pos.y),
                f64::from(teleporter_pos.z) + 0.5,
            ],
            portable_teleporter,
            energy_cost,
            cancelled: false,
        }
    }

    /// Returns `true` if the teleport crosses dimensions (`GlobalTeleport#isTransDimensional`).
    pub fn is_trans_dimensional(&self) -> bool {
        self.source_dimension != self.target_dimension
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::Event;

    #[test]
    fn event_ids_and_cancellation_contract() {
        assert_eq!(MekaToolTeleportEvent::ID, "mekanism:teleport_meka_tool");
        assert_eq!(RobitTeleportEvent::ID, "mekanism:teleport_robit");
        assert_eq!(TeleporterTeleportEvent::ID, "mekanism:teleport_teleporter");
        assert_eq!(
            PortableTeleporterTeleportEvent::ID,
            "mekanism:teleport_portable_teleporter"
        );
    }

    #[test]
    fn robit_event_computes_exact_home_offset_and_trans_dimensional() {
        use mod_api::prelude::EntitiesHost;

        let mut fake = mod_api::testing::FakeHost::new();
        fake.join(1, 7);
        let robit = fake.entity(7).unwrap();
        let overworld = Identifier::parse("minecraft:overworld").unwrap();
        let nether = Identifier::parse("minecraft:the_nether").unwrap();
        let home = GlobalPos::new(nether.clone(), BlockPos::new(10, 64, -5));

        let mut evt = RobitTeleportEvent::from_home(robit, overworld, &home, None);
        assert_eq!(evt.target, [10.5, 64.3, -4.5]);
        assert!(evt.is_trans_dimensional());
        assert!(!evt.is_cancelled());
        evt.set_cancelled(true);
        assert!(evt.is_cancelled());
    }
}
