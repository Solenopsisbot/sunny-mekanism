// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TileEntityMekanism.tickServer`: the order a machine's server tick runs in.
//!
//! The order is the specification, so the port keeps it as code that runs the steps in Mekanism's
//! sequence rather than a list a machine is free to reorder. Every step the base class owns is
//! here; the steps that belong to a component, a capability or the machine itself are methods of
//! [`TileTick`], which the machine package implements.
//!
//! Java's sequence, from `tickServer`:
//!
//! 1. a pending bounding-cell resync (`AttributeHasBounding.syncMasterPosition`);
//! 2. the frequency component (`TileComponentFrequency.tickServer`);
//! 3. the upgrade component (`TileComponentUpgrade.tickServer`);
//! 4. the chunk loader, when the tile is one;
//! 5. the deactivation delay, which may write the block state;
//! 6. a requested energy-capacity update (`MachineEnergyContainer.updateEnergy`);
//! 7. the machine's own `onUpdateServer`, which may ask for an update packet;
//! 8. the radiation scale, which may ask for an update packet too;
//! 9. the energy tracker's tick boundary (`checkTickChanged`);
//! 10. the comparator, which tells the neighbours only on a changed level;
//! 11. the tick counter (`ticker++`);
//! 12. `redstoneLastTick = redstone`;
//! 13. the update packet, when one was asked for.

use mekanism_blocks::attribute::AttributeSet;
use mod_api::{BlockState, BlockUpdateFlags, HostBlockStates, LevelRef, ServerHost};

use crate::active::{ActiveUpdate, DEFAULT_BLOCK_DEACTIVATION_DELAY};
use crate::facts::TileFacts;
use crate::state::SharedState;

/// The parts of a machine's tick that belong to its own class, its components or its capabilities.
///
/// A machine that has no frequency component, no upgrades and no chunk loader answers the matching
/// method with its default; the base class's own steps always run.
pub trait TileTick {
    /// The tile's support flags (`setSupportedTypes`).
    fn facts(&self) -> TileFacts;

    /// The tile's live state (`currentActive`, `updateDelay`, `redstone`, `controlType`,
    /// `currentRedstoneLevel`).
    fn state(&self) -> SharedState;

    /// The block type's attributes, for the active state's read and write.
    fn attributes(&self) -> &AttributeSet;

    /// The configured `general.blockDeactivationDelay` (60 by default).
    fn deactivation_delay(&self) -> i32 {
        DEFAULT_BLOCK_DEACTIVATION_DELAY
    }

    /// `AttributeHasBounding.syncMasterPosition`, when the tile asked for a resync. `&mut self` so
    /// the machine can clear its own flag, as Java clears `syncMasterToBounding`.
    fn sync_bounding(&mut self, _host: &mut dyn ServerHost, _level: LevelRef, _pos: [i32; 3]) {}

    /// `TileComponentFrequency.tickServer`.
    fn tick_frequency(&mut self, _host: &mut dyn ServerHost, _level: LevelRef, _pos: [i32; 3]) {}

    /// `TileComponentUpgrade.tickServer`.
    fn tick_upgrades(&mut self, _host: &mut dyn ServerHost, _level: LevelRef, _pos: [i32; 3]) {}

    /// `IChunkLoader.getChunkLoader().tickServer`.
    fn tick_chunk_loader(&mut self, _host: &mut dyn ServerHost, _level: LevelRef, _pos: [i32; 3]) {}

    /// A pending `needsEnergyUpdate` (`MachineEnergyContainer.updateEnergy`).
    fn tick_energy_update(&mut self, _host: &mut dyn ServerHost, _level: LevelRef, _pos: [i32; 3]) {
    }

    /// The machine's own tick (`onUpdateServer`). `true` asks for an update packet.
    fn on_update_server(
        &mut self,
        _host: &mut dyn ServerHost,
        _level: LevelRef,
        _pos: [i32; 3],
        _state: BlockState,
    ) -> bool {
        false
    }

    /// `updateRadiationScale`: recompute the scale and report whether it moved enough to sync.
    fn tick_radiation(
        &mut self,
        _host: &mut dyn ServerHost,
        _level: LevelRef,
        _pos: [i32; 3],
    ) -> bool {
        false
    }

    /// `LastEnergyTracker.checkTickChanged`, when the tile tracks its received energy.
    fn check_energy_tick(&mut self, _host: &mut dyn ServerHost, _level: LevelRef, _pos: [i32; 3]) {}

    /// The tile's own `getRedstoneLevel`.
    fn read_comparator_level(&mut self, _host: &mut dyn ServerHost) -> i32 {
        0
    }

    /// `level.updateNeighbourForOutputSignal(pos, state.getBlock())`.
    fn notify_comparator(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        state: BlockState,
    ) {
        if let Err(error) =
            level.update_neighbors(host, pos, state, mod_api::NeighbourUpdate::OutputSignal)
        {
            log::error!("Failed to update comparator neighbours at {pos:?}: {error:?}");
        }
    }

    /// The tile's `sendUpdatePacket`.
    fn send_update_packet(&mut self, _host: &mut dyn ServerHost) {}
}

/// A step of a machine's server tick, in the order [`run`] runs it. A machine that records the
/// callbacks it is told can be compared with Mekanism's own sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickStep {
    /// 1. A pending bounding resync.
    Bounding,
    /// 2. The frequency component.
    Frequency,
    /// 3. The upgrade component.
    Upgrades,
    /// 4. The chunk loader.
    ChunkLoader,
    /// 5. The deactivation delay.
    Delay,
    /// 6. A requested energy update.
    Energy,
    /// 7. `onUpdateServer`.
    Update,
    /// 8. The radiation scale.
    Radiation,
    /// 9. The energy tracker's tick boundary.
    EnergyTick,
    /// 10. The comparator.
    Comparator,
    /// 11. and 12. `ticker++` and `redstoneLastTick = redstone`.
    Bookkeeping,
    /// 13. The update packet.
    Packet,
}

/// Every step, in the order [`run`] runs them.
pub const TICK_ORDER: [TickStep; 12] = [
    TickStep::Bounding,
    TickStep::Frequency,
    TickStep::Upgrades,
    TickStep::ChunkLoader,
    TickStep::Delay,
    TickStep::Energy,
    TickStep::Update,
    TickStep::Radiation,
    TickStep::EnergyTick,
    TickStep::Comparator,
    TickStep::Bookkeeping,
    TickStep::Packet,
];

/// Runs `TileEntityMekanism.tickServer` for one tick, returning whether an update packet must be
/// sent.
///
/// The active state and the comparator live in the tile's [`SharedState`], so this reads and
/// stores them there exactly as `TileEntityMekanism` reads and stores its own fields.
pub fn run(
    host: &mut dyn ServerHost,
    tick: &mut dyn TileTick,
    level: LevelRef,
    pos: [i32; 3],
    state: BlockState,
) -> bool {
    let facts = tick.facts();
    let values = tick.state();

    // 1. A bounding resync the tile asked for.
    if facts.has_bounding {
        tick.sync_bounding(host, level, pos);
    }
    // 2. The frequency component.
    tick.tick_frequency(host, level, pos);
    // 3. The upgrade component.
    if facts.supports_upgrades {
        tick.tick_upgrades(host, level, pos);
    }
    // 4. The chunk loader.
    if facts.has_chunkloader {
        tick.tick_chunk_loader(host, level, pos);
    }
    // 5. The deactivation delay.
    if facts.is_activatable {
        let mut active = values.lock().active;
        let client_active = attributes_of(tick).is_active(&*host, state);
        if let ActiveUpdate::Write(active_value) = active.tick(facts.is_activatable, client_active)
        {
            write_active(host, level, pos, active_value);
        }
        values.lock().active = active;
    }
    // 6. A requested energy update.
    tick.tick_energy_update(host, level, pos);
    // 7. The machine's own tick, and then the active state it asked for: Java's `setActive` writes
    // the block state from inside `onUpdateServer`, and the port applies the flag here, in the same
    // tick, because a recipe cache's callback has no host.
    let mut send_packet = tick.on_update_server(host, level, pos, state);
    if facts.is_activatable {
        let client_active = attributes_of(tick).is_active(&*host, state);
        // The lock is a temporary of this statement, released before the write below.
        let update = values.lock().active.settle(client_active);
        if let ActiveUpdate::Write(active_value) = update {
            write_active(host, level, pos, active_value);
        }
    }
    // 8. The radiation scale.
    if tick.tick_radiation(host, level, pos) {
        send_packet = true;
    }
    // 9. The energy tracker's tick boundary.
    tick.check_energy_tick(host, level, pos);
    // 10. The comparator: only a pending re-read reads the level, and only a changed level tells
    // the neighbours.
    if facts.supports_comparator {
        let mut comparator = values.lock().comparator;
        if comparator.update_pending()
            && let Some(air) = host.block_states().is_air(state)
        {
            let level_signal = if air {
                0
            } else {
                tick.read_comparator_level(host)
            };
            let tell = comparator.tick(facts.supports_comparator, air, || level_signal);
            values.lock().comparator = comparator;
            if tell {
                tick.notify_comparator(host, level, pos, state);
            }
        }
    }
    // 11. and 12. The tick counter and the redstone tick boundary.
    values.lock().redstone.end_tick(facts.supports_redstone);
    // 13. The update packet.
    if send_packet {
        tick.send_update_packet(host);
    }
    send_packet
}

/// `level.setBlockAndUpdate(pos, state.setValue(ACTIVE, value))`.
fn write_active(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], active: bool) {
    // `AttributeStateActive.setActive`: the property write, which preserves the block entity.
    if let Err(error) = level.set_block_property(
        host,
        pos,
        "active",
        if active { "true" } else { "false" },
        BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
    ) {
        log::error!("Failed to set active={active} at {pos:?}: {error:?}");
    }
}

/// The attributes through the tick's own read, keeping the borrow of `host` short.
fn attributes_of(tick: &dyn TileTick) -> &AttributeSet {
    tick.attributes()
}
