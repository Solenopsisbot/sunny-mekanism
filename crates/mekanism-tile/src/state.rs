// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The saved state of a Mekanism tile, with Mekanism's own NBT keys.
//!
//! `TileEntityMekanism.loadAdditional`/`saveAdditional` write the redstone level, the components,
//! each container type's contents, the active flag with its delay and the comparator level;
//! `readSustainedData`/`writeSustainedData` write the redstone mode and the custom name. The port
//! keeps the same keys and the same conditions:
//!
//! | Key | Field | Written when |
//! |---|---|---|
//! | `redstone` | [`RedstoneState::raw_powered`] | always |
//! | `control_type` | [`RedstoneState::control_type`] | the block supports redstone |
//! | `CustomName` | [`TileState::custom_name`] | the tile is nameable and has a name |
//! | `active_state` | [`Active::current`] | the tile is activatable |
//! | `update_delay` | [`Active::update_delay`] | the tile is activatable |
//! | `current_redstone` | [`ComparatorState::current_level`] | the block supports comparators |
//! | `progress` | [`TileState::progress`] | a progress machine |
//! | `used_so_far` | [`TileState::used_so_far`] | an advanced electric machine |
//!
//! Mekanism's currency — items, chemicals, fluids, energy and heat — is not here: each container
//! type saves itself (`ContainerType.ITEM.saveTo` and friends), which in Sunrise is the container's
//! own journal and, for the automation side, the block's declared slots.
//!
//! # Why the state is shared behind a lock
//!
//! `mekanism-recipes`' cached recipes (B6) take `'static` callbacks for the active flag, the tick
//! count, the energy requirements and the operating-tick counter, and a machine's progress
//! callback writes the value that `progress` later saves. A plain per-tick value cannot be closed
//! over, so a tile's state is an [`Arc`] + [`Mutex`] pair ([`SharedState`]) that the attachment
//! holds and the callbacks clone. Java's own fields are equally non-transactional: the operating
//! tick counter and the active flag are not rolled back with an aborted recipe tick, and
//! `CachedRecipeCore` documents the same for the cache it drives.

use std::sync::{Arc, Mutex, MutexGuard};

use mekanism_api::serialization_constants;
use mod_api::{Compound, JavaString, Tag};

use crate::active::Active;
use crate::comparator::ComparatorState;
use crate::facts::TileFacts;
use crate::redstone::{RedstoneControl, RedstoneState, supported_or_next};

/// The saved state of one tile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TileState {
    /// `redstone`, `control_type`: the neighbour signal and the machine's redstone mode.
    pub redstone: RedstoneState,
    /// `active_state`, `update_delay`: whether the machine is running and the delay before the
    /// block state may say it is not.
    pub active: Active,
    /// `current_redstone`: the level a comparator last saw.
    pub comparator: ComparatorState,
    /// `CustomName`: the name a player gave the tile, when it is nameable.
    pub custom_name: Option<String>,
    /// `progress`: the operating ticks a progress machine had spent.
    pub progress: i32,
    /// `used_so_far`: the chemical an advanced electric machine has spent on its operation.
    pub used_so_far: i32,
}

impl TileState {
    /// A tile that has never run: unpowered, redstone ignored, inactive, no progress.
    pub fn new() -> Self {
        Self::default()
    }

    /// The mode a save would restore, refusing one the tile cannot run.
    ///
    /// `readSustainedData` calls `supportedOrNextType` on the saved value, so a data file or an
    /// older save that names `pulse` on a machine without pulse support lands on the next mode it
    /// accepts.
    pub fn restored_control_type(&self, facts: TileFacts) -> RedstoneControl {
        if facts.supports_redstone {
            supported_or_next(
                self.redstone.control_type(),
                crate::redstone::default_supports_mode,
            )
        } else {
            self.redstone.control_type()
        }
    }

    /// `saveAdditional` then `writeSustainedData`: the tile's own fields into `tag`.
    ///
    /// `writeSustainedData` runs after `super.saveAdditional`, so the mode and the name are written
    /// before the active state and the comparator level, as Java orders them.
    pub fn write(&self, facts: TileFacts, tag: &mut Compound) {
        if facts.supports_redstone {
            tag.insert(
                JavaString::from(serialization_constants::CONTROL_TYPE),
                Tag::String(JavaString::from(
                    self.redstone.control_type().serialized_name(),
                )),
            );
        }
        if facts.nameable
            && let Some(name) = &self.custom_name
        {
            tag.insert(
                JavaString::from(serialization_constants::CUSTOM_NAME),
                Tag::String(JavaString::from(name.as_str())),
            );
        }
        tag.insert(
            JavaString::from(serialization_constants::REDSTONE),
            Tag::Byte(i8::from(self.redstone.raw_powered())),
        );
        if facts.is_activatable {
            tag.insert(
                JavaString::from(serialization_constants::ACTIVE_STATE),
                Tag::Byte(i8::from(self.active.current())),
            );
            tag.insert(
                JavaString::from(serialization_constants::UPDATE_DELAY),
                Tag::Int(self.active.update_delay()),
            );
        }
        if facts.supports_comparator {
            tag.insert(
                JavaString::from(serialization_constants::CURRENT_REDSTONE),
                Tag::Int(self.comparator.current_level()),
            );
        }
    }

    /// `loadAdditional` then `readSustainedData`: the tile's own fields out of `tag`.
    ///
    /// Every field keeps Java's default when the key is missing (`getBooleanOr(.., false)`,
    /// `getIntOr(.., 0)`), and the mode is validated against the tile's support.
    pub fn read(&mut self, facts: TileFacts, tag: &Compound) {
        self.redstone
            .set_raw_powered(bool_or(tag, serialization_constants::REDSTONE, false));
        if facts.supports_redstone {
            // `readSustainedData` is `supportedOrNextType(input.read(CONTROL_TYPE,
            // RedstoneControl.CODEC).orElse(RedstoneControl.DISABLED))`: a missing or unknown value
            // is `DISABLED`, not the value the tile already had, and the result is validated
            // against the modes the tile accepts.
            let saved = match tag.get(&JavaString::from(serialization_constants::CONTROL_TYPE)) {
                Some(Tag::String(name)) => RedstoneControl::by_name(&name.to_string_lossy()),
                _ => None,
            };
            self.redstone
                .set_control_type_raw(saved.unwrap_or(RedstoneControl::Disabled));
            let restored = self.restored_control_type(facts);
            self.redstone.set_control_type_raw(restored);
        }
        if facts.nameable {
            self.custom_name =
                match tag.get(&JavaString::from(serialization_constants::CUSTOM_NAME)) {
                    Some(Tag::String(name)) => Some(name.to_string_lossy()),
                    _ => None,
                };
        }
        if facts.is_activatable {
            self.active
                .set_current(bool_or(tag, serialization_constants::ACTIVE_STATE, false));
            self.active
                .set_update_delay(int_or(tag, serialization_constants::UPDATE_DELAY, 0));
        }
        if facts.supports_comparator {
            self.comparator.set_current_level(int_or(
                tag,
                serialization_constants::CURRENT_REDSTONE,
                0,
            ));
        }
    }

    /// The progress monitor's extra field (`ProgressRecipeCacheLookupMonitor`).
    pub fn write_progress(&self, tag: &mut Compound) {
        tag.insert(
            JavaString::from(serialization_constants::PROGRESS),
            Tag::Int(self.progress),
        );
    }

    /// Reads the progress monitor's `progress`, defaulting to zero as `getIntOr(.., 0)` does.
    pub fn read_progress(&mut self, tag: &Compound) {
        self.progress = int_or(tag, serialization_constants::PROGRESS, 0);
    }

    /// The advanced electric machine's extra field (`TileEntityAdvancedElectricMachine`).
    pub fn write_used_so_far(&self, tag: &mut Compound) {
        tag.insert(
            JavaString::from(serialization_constants::USED_SO_FAR),
            Tag::Int(self.used_so_far),
        );
    }

    /// Reads `used_so_far`, defaulting to zero as Java's `getIntOr(.., 0)` does.
    pub fn read_used_so_far(&mut self, tag: &Compound) {
        self.used_so_far = int_or(tag, serialization_constants::USED_SO_FAR, 0);
    }

    /// Sets the redstone mode through the tile's support, reporting a change
    /// (`setControlType`, which also marks the tile for save).
    pub fn set_control_type(&mut self, facts: TileFacts, mode: RedstoneControl) -> bool {
        self.redstone.set_control_type(
            mode,
            facts.supports_redstone,
            crate::redstone::default_supports_mode,
        )
    }
}

/// A tile's live state, shared with the `'static` callbacks its recipe cache closes over.
///
/// One of these exists per block entity. [`SharedState::lock`] lends the value; nothing here is
/// saved — the tile's own save hook writes [`TileState`] to the chunk.
#[derive(Clone, Debug)]
pub struct SharedState(Arc<Mutex<TileState>>);

impl SharedState {
    /// A shared state around `state`.
    pub fn new(state: TileState) -> Self {
        Self(Arc::new(Mutex::new(state)))
    }

    /// An empty state.
    pub fn empty() -> Self {
        Self::new(TileState::new())
    }

    /// Borrows the state. A panicking holder poisons the lock, which this treats as the value it
    /// last wrote, as a `Mutex` guard's own recovery does.
    pub fn lock(&self) -> MutexGuard<'_, TileState> {
        self.0.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    /// A second handle to the same state, for a cached recipe's callbacks.
    pub fn clone_handle(&self) -> Self {
        Self(Arc::clone(&self.0))
    }

    /// The value as an owned copy, for a save or a test.
    pub fn snapshot(&self) -> TileState {
        self.lock().clone()
    }

    /// Replaces the value.
    pub fn store(&self, state: TileState) {
        *self.lock() = state;
    }
}

impl Default for SharedState {
    fn default() -> Self {
        Self::empty()
    }
}

/// A boolean NBT field, defaulting when absent or of another type (`getBooleanOr`).
fn bool_or(tag: &Compound, key: &str, default: bool) -> bool {
    match tag.get(&JavaString::from(key)) {
        Some(Tag::Byte(value)) => *value != 0,
        _ => default,
    }
}

/// An integer NBT field, defaulting when absent or of another type (`getIntOr`).
fn int_or(tag: &Compound, key: &str, default: i32) -> i32 {
    match tag.get(&JavaString::from(key)) {
        Some(Tag::Int(value)) => *value,
        _ => default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_blocks::content::blocktype::types::block_type;

    fn facts(id: &str) -> TileFacts {
        TileFacts::of(block_type(id).expect("a declared machine"), true)
    }

    fn sample_state() -> TileState {
        let mut state = TileState::new();
        state.redstone.set_raw_powered(true);
        // `HIGH` is a mode a machine without a pulse override accepts
        // (`ITileRedstone.supportsMode` refuses only `PULSE`).
        state.redstone.set_control_type_raw(RedstoneControl::High);
        state.custom_name = Some("Ore Goes In".into());
        state.active.set_current(true);
        state.active.set_update_delay(41);
        state.comparator.set_current_level(7);
        state.progress = 123;
        state.used_so_far = 9;
        state
    }

    /// A machine's whole state survives a save and a load, under Mekanism's keys.
    #[test]
    fn a_machine_s_state_round_trips() {
        let facts = facts("mekanism:enrichment_chamber");
        let state = sample_state();
        let mut tag = Compound::new();
        state.write(facts, &mut tag);
        state.write_progress(&mut tag);
        state.write_used_so_far(&mut tag);

        // The keys are Mekanism's, and a machine writes every one of them.
        for key in [
            serialization_constants::REDSTONE,
            serialization_constants::CONTROL_TYPE,
            serialization_constants::CUSTOM_NAME,
            serialization_constants::ACTIVE_STATE,
            serialization_constants::UPDATE_DELAY,
            serialization_constants::CURRENT_REDSTONE,
            serialization_constants::PROGRESS,
            serialization_constants::USED_SO_FAR,
        ] {
            assert!(
                tag.get(&JavaString::from(key)).is_some(),
                "missing key {key}"
            );
        }

        let mut loaded = TileState::new();
        loaded.read(facts, &tag);
        loaded.read_progress(&tag);
        loaded.read_used_so_far(&tag);
        assert_eq!(loaded, state);
    }

    /// A tile that supports neither redstone nor a comparator writes neither field, and a tile
    /// that cannot be activated writes no active state.
    #[test]
    fn unsupported_fields_are_not_written() {
        let plain = TileFacts::PLAIN;
        let state = sample_state();
        let mut tag = Compound::new();
        state.write(plain, &mut tag);
        assert!(
            tag.get(&JavaString::from(serialization_constants::REDSTONE))
                .is_some()
        );
        for key in [
            serialization_constants::CONTROL_TYPE,
            serialization_constants::CUSTOM_NAME,
            serialization_constants::ACTIVE_STATE,
            serialization_constants::UPDATE_DELAY,
            serialization_constants::CURRENT_REDSTONE,
        ] {
            assert!(
                tag.get(&JavaString::from(key)).is_none(),
                "unexpected key {key}"
            );
        }
    }

    /// A save without the keys loads Mekanism's defaults: unpowered, `disabled`, inactive, zero
    /// delay and no comparator level.
    #[test]
    fn a_missing_field_takes_mekanism_s_default() {
        let facts = facts("mekanism:enrichment_chamber");
        let mut state = sample_state();
        state.read(facts, &Compound::new());
        // The progress monitor and the advanced machine read their own fields, each
        // `getIntOr(key, 0)`: a save without them resets them.
        state.read_progress(&Compound::new());
        state.read_used_so_far(&Compound::new());
        assert_eq!(state, TileState::new());
    }

    /// `readSustainedData` validates the saved mode: a machine without pulse support cannot be
    /// saved into it.
    #[test]
    fn a_saved_mode_the_tile_refuses_becomes_the_next_it_accepts() {
        let facts = facts("mekanism:enrichment_chamber");
        let mut tag = Compound::new();
        tag.insert(
            JavaString::from(serialization_constants::CONTROL_TYPE),
            Tag::String(JavaString::from("pulse")),
        );
        let mut state = TileState::new();
        state.read(facts, &tag);
        assert_eq!(state.redstone.control_type(), RedstoneControl::Disabled);

        tag.insert(
            JavaString::from(serialization_constants::CONTROL_TYPE),
            Tag::String(JavaString::from("high")),
        );
        state.read(facts, &tag);
        assert_eq!(state.redstone.control_type(), RedstoneControl::High);
    }

    /// A tag of the wrong type reads as absent, as `getBooleanOr`/`getIntOr` do.
    #[test]
    fn a_wrongly_typed_field_reads_as_absent() {
        let facts = facts("mekanism:enrichment_chamber");
        let mut tag = Compound::new();
        tag.insert(
            JavaString::from(serialization_constants::REDSTONE),
            Tag::Int(1),
        );
        tag.insert(
            JavaString::from(serialization_constants::CURRENT_REDSTONE),
            Tag::Byte(9),
        );
        let mut state = TileState::new();
        state.read(facts, &tag);
        assert!(!state.redstone.raw_powered());
        assert_eq!(state.comparator.current_level(), 0);
    }

    /// `setControlType` refuses an unsupported mode and reports only a real change.
    #[test]
    fn setting_the_mode_reports_only_a_change() {
        let facts = facts("mekanism:enrichment_chamber");
        let mut state = TileState::new();
        assert!(!state.set_control_type(facts, RedstoneControl::Disabled));
        // The default tile refuses `PULSE`, which lands on `DISABLED` and so changes nothing.
        assert!(!state.set_control_type(facts, RedstoneControl::Pulse));
        assert_eq!(state.redstone.control_type(), RedstoneControl::Disabled);
        assert!(state.set_control_type(facts, RedstoneControl::High));
        assert_eq!(state.redstone.control_type(), RedstoneControl::High);
        // A tile without redstone support keeps its mode.
        assert!(!state.set_control_type(TileFacts::PLAIN, RedstoneControl::Low));
        assert_eq!(state.redstone.control_type(), RedstoneControl::High);
    }

    /// The shared handle is the same state through every clone, which is what a cached recipe's
    /// `'static` callback relies on.
    #[test]
    fn a_shared_state_is_one_value_through_every_handle() {
        let shared = SharedState::empty();
        let callback = shared.clone_handle();
        callback.lock().progress = 17;
        assert_eq!(shared.snapshot().progress, 17);
        callback.lock().active.set_current(true);
        assert!(shared.lock().active.current());
    }
}
