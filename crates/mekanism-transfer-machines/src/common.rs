// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What the machines that run without a recipe cache need from package C3's tile: the run gate, the
//! active flag, a saved block position and a shuffle.
//!
//! A machine with a recipe cache gets `canFunction` and `setActive` from
//! `mekanism_tile::prefab::apply_common_settings`, which the cache frame installs. The pump, the
//! plenisher and the stabilizer set both themselves, so they use the same rules here
//! (`TileEntityMekanism.setActive`'s deactivation delay and `TileEntityMekanism.canFunction`'s
//! redstone gate).

use mekanism_machines::Machine;
use mekanism_tile::active::DEFAULT_BLOCK_DEACTIVATION_DELAY;
use mod_api::{LegacyRandomSource, RandomSource, Tag};

/// A short transfer rolls back quietly. Failed operations keep their diagnostic for the machine.
pub(crate) enum TransferAbort {
    Refused,
    Failed(String),
}

impl std::fmt::Display for TransferAbort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused => f.write_str("transfer refused"),
            Self::Failed(reason) => f.write_str(reason),
        }
    }
}

/// `canFunction()`: whether redstone lets the machine run.
pub fn can_function(machine: &Machine) -> bool {
    let facts = machine.facts;
    machine
        .state
        .lock()
        .redstone
        .is_redstone_activated(facts.supports_redstone)
}

/// `setActive(active)`: record the machine's running state, with the configured deactivation
/// delay (`general.blockDeactivationDelay`).
pub fn set_active(machine: &Machine, active: bool) {
    let facts = machine.facts;
    let mut state = machine.state.lock();
    let mut active_state = state.active;
    active_state.request(
        active,
        facts.is_activatable,
        facts.has_active_state,
        DEFAULT_BLOCK_DEACTIVATION_DELAY,
    );
    state.active = active_state;
}

/// `BlockPos.CODEC` on NbtOps: the three ints of `Codec.INT_STREAM`, which NbtOps writes as an
/// `IntArrayTag`. Package E8 already has the one implementation (`mekanism_multiblock::data`), so
/// the pump and the plenisher save their node lists through it rather than keeping a third copy.
pub fn pos_tag(pos: [i32; 3]) -> Tag {
    mekanism_multiblock::data::block_pos_tag(mod_api::BlockPos::new(pos[0], pos[1], pos[2]))
}

/// Reads a position written by [`pos_tag`].
pub fn read_pos_tag(tag: &Tag) -> Option<[i32; 3]> {
    let pos = mekanism_multiblock::data::read_block_pos(tag)?;
    Some([pos.x, pos.y, pos.z])
}

/// `Collections.shuffle(list)`'s algorithm, over `nodes`: Fisher–Yates from the end, drawing
/// `nextInt(i + 1)` each step. Java's no-argument shuffle draws from a shared static `Random`; the
/// port keeps a stream per machine instead, as package B7's cache slots do, so the world's draw
/// order is never touched (`CONTRIBUTING.md`: vanilla's RNG order).
pub fn shuffle(
    nodes: &mut [[i32; 3]],
    random: &mut LegacyRandomSource,
) -> Result<(), std::num::TryFromIntError> {
    let len = i32::try_from(nodes.len())?;
    for bound in (2..=len).rev() {
        let swap = random.next_int_bound(bound) as usize;
        nodes.swap((bound - 1) as usize, swap);
    }
    Ok(())
}
