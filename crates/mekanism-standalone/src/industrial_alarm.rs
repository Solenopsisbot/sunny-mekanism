// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The industrial alarm (`TileEntityIndustrialAlarm`): a lamp that is active exactly while it is
//! powered, and whose block state turns off three ticks after it loses power.
//!
//! `TileEntityIndustrialAlarm.java:10-30`:
//! - `delaySupplier = () -> 3` ([`DEACTIVATION_DELAY`]), the deactivation delay the base tile
//!   counts down before writing `active = false`.
//! - `onPowerChange` sets the active flag from live redstone power (`setActive(isPowered())`).
//! - `setLevel` invokes `onPowerChange` on load so a chunk load with a powered alarm does not
//!   leave the lamp dark until the next neighbour change.

use mekanism_api::serialization_constants;
use mekanism_blocks::AttributeSet;
use mekanism_blocks::attribute::types::AttributeStateActive;
use mekanism_tile::active::{Active, ActiveUpdate};
use mekanism_tile::facts::TileFacts;
use mekanism_tile::state::SharedState;
use mod_api::{
    BlockUpdateFlags, Compound, Host, JavaString, LevelHost, LevelRef, LevelWriteError,
    LevelWriteHost, ServerHost, Tag,
};

use crate::part::{StandaloneKind, StandalonePart, lock_tile};

/// Ticks the alarm stays lit after losing power (`TileEntityIndustrialAlarm`'s `delaySupplier`).
pub const DEACTIVATION_DELAY: i32 = 3;

/// Whether the alarm is active at `powered` (`onPowerChange`'s `setActive(isPowered())`).
pub const fn active_for(powered: bool) -> bool {
    powered
}

/// Error returned when loading saved industrial-alarm state rejects malformed NBT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlarmLoadError {
    /// `redstone` key was present with a non-byte tag.
    InvalidRedstoneTag,
    /// `active_state` key was present with a non-byte tag.
    InvalidActiveTag,
    /// `update_delay` key was present with a non-int tag or negative value.
    InvalidUpdateDelay,
}

/// The alarm's active state: package C3's [`Active`] with the alarm's three-tick delay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AlarmState {
    active: Active,
}

impl AlarmState {
    /// An alarm freshly loaded, whose `setLevel` asks for the power state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Mirrors an [`Active`] state machine kept in `SharedState`.
    pub const fn from_active(active: Active) -> Self {
        Self { active }
    }

    /// Synchronizes this mirror with `active`.
    pub fn set_active(&mut self, active: Active) {
        self.active = active;
    }

    /// The alarm's active flag (`getActive`).
    pub const fn is_active(&self) -> bool {
        self.active.current()
    }

    /// The stored state machine, for a tile that keeps one.
    pub const fn active(&self) -> &Active {
        &self.active
    }

    /// `onPowerChange`: the lamp is on exactly while powered.
    ///
    /// Answers the block state the tick has to write, if any (`Active::request`): turning on writes
    /// at once, turning off starts the three-tick delay.
    pub fn on_power_change(
        &mut self,
        powered: bool,
        is_activatable: bool,
        has_active_state: bool,
    ) -> ActiveUpdate {
        self.active.request(
            active_for(powered),
            is_activatable,
            has_active_state,
            DEACTIVATION_DELAY,
        )
    }

    /// The delay's tick (`tickServer`'s block), which writes the off state when it runs out.
    pub fn tick(&mut self, is_activatable: bool, client_active: bool) -> ActiveUpdate {
        self.active.tick(is_activatable, client_active)
    }
}

/// Reads live redstone power reaching `pos` in `level` (`SignalGetter.getBestNeighborSignal > 0`
/// / `SignalGetter.hasNeighborSignal`).
pub fn read_redstone_power(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> bool {
    match level.best_neighbor_signal(host, pos) {
        Some(signal) => signal > 0,
        None => level.has_neighbor_signal(host, pos),
    }
}

/// Reads live redstone power reaching `pos` through a [`LevelHost`].
pub fn read_redstone_power_in(level: &dyn LevelHost, pos: [i32; 3]) -> Option<bool> {
    level
        .best_neighbor_signal(pos)
        .map(|signal| signal > 0)
        .or_else(|| level.has_neighbor_signal(pos))
}

/// Applies `powered` to both the tile's shared redstone/active state and its [`AlarmState`] mirror
/// (`TileEntityMekanism.updatePower` + `TileEntityIndustrialAlarm.onPowerChange`,
/// `TileEntityIndustrialAlarm.java:18-23`).
pub fn apply_power(
    powered: bool,
    facts: TileFacts,
    attributes: &AttributeSet,
    state: &SharedState,
    alarm: &mut AlarmState,
) -> ActiveUpdate {
    let mut guard = state.lock();
    guard
        .redstone
        .update_power(facts.supports_redstone, powered);
    let is_powered = guard.redstone.is_powered(facts.supports_redstone);
    let update = guard.active.request(
        active_for(is_powered),
        facts.is_activatable,
        attributes.has::<AttributeStateActive>(),
        DEACTIVATION_DELAY,
    );
    alarm.set_active(guard.active);
    update
}

/// Writes the alarm's `active` block property in `level` at `pos`.
pub fn write_active_property(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    value: bool,
) -> Result<bool, LevelWriteError> {
    level.set_block_property(
        host,
        pos,
        "active",
        if value { "true" } else { "false" },
        BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
    )
}

/// Runs `TileEntityIndustrialAlarm.setLevel` → `onPowerChange(level)` on load
/// (`TileEntityIndustrialAlarm.java:26-29`): reads live redstone power at `pos`, updates the
/// alarm's active state, and writes `"active"` immediately if the block state should change.
pub fn sync_on_load(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    facts: TileFacts,
    attributes: &AttributeSet,
    state: &SharedState,
    alarm: &mut AlarmState,
) -> Result<bool, LevelWriteError> {
    let powered = read_redstone_power(host as &dyn Host, level, pos);
    let requested = apply_power(powered, facts, attributes, state, alarm);
    let client_active = level
        .block_state(host as &dyn Host, pos)
        .is_some_and(|bs| attributes.is_active(host as &dyn Host, bs));
    let settled = {
        let mut guard = state.lock();
        let update = guard.active.settle(client_active);
        alarm.set_active(guard.active);
        update
    };
    let target = match (requested, settled) {
        (_, ActiveUpdate::Write(v)) | (ActiveUpdate::Write(v), ActiveUpdate::None) => Some(v),
        (ActiveUpdate::None, ActiveUpdate::None) => None,
    };
    match target {
        Some(value) => write_active_property(host, level, pos, value),
        None => Ok(false),
    }
}

/// Validates and loads the alarm's persisted redstone/active fields from `tag` into `state` and
/// `alarm`. Any malformed field returns an [`AlarmLoadError`] without modifying prior state.
pub fn try_read_state(
    facts: TileFacts,
    tag: &Compound,
    state: &SharedState,
    alarm: &mut AlarmState,
) -> Result<(), AlarmLoadError> {
    if let Some(value) = tag.get(&JavaString::from(serialization_constants::REDSTONE))
        && !matches!(value, Tag::Byte(_))
    {
        return Err(AlarmLoadError::InvalidRedstoneTag);
    }
    if let Some(value) = tag.get(&JavaString::from(serialization_constants::ACTIVE_STATE))
        && !matches!(value, Tag::Byte(_))
    {
        return Err(AlarmLoadError::InvalidActiveTag);
    }
    if let Some(value) = tag.get(&JavaString::from(serialization_constants::UPDATE_DELAY)) {
        match value {
            Tag::Int(delay) if *delay >= 0 => {}
            _ => return Err(AlarmLoadError::InvalidUpdateDelay),
        }
    }
    let mut guard = state.lock();
    guard.read(facts, tag);
    alarm.set_active(guard.active);
    Ok(())
}

/// Block Part for `mekanism:industrial_alarm` delivering immediate `neighbor_changed` and
/// `on_place` redstone updates to the resident [`StandalonePart`]
/// (`TileEntityIndustrialAlarm.onPowerChange`, `TileEntityIndustrialAlarm.java:18-23`).
#[derive(Clone, Debug)]
pub struct IndustrialAlarmBlockPart(pub StandalonePart);

impl IndustrialAlarmBlockPart {
    fn refresh_power(&self, level: &mut dyn LevelWriteHost, pos: [i32; 3]) {
        let Some(powered) = read_redstone_power_in(level, pos) else {
            return;
        };
        let Some(handle) = self.0.value_in(level, pos) else {
            return;
        };
        let update = {
            let mut tile = lock_tile(&handle);
            if tile.kind() != StandaloneKind::IndustrialAlarm {
                return;
            }
            tile.apply_alarm_power(powered)
        };
        if let ActiveUpdate::Write(value) = update {
            // `LevelWriteHost::set_block_property` returns `bool` (whether state changed); false is
            // a valid no-op when the block already shows `value`.
            let _changed = level.set_block_property(
                pos,
                "active",
                if value { "true" } else { "false" },
                BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
            );
        }
    }
}

#[mod_api::sunrise_part]
impl mod_api::BlockPart for IndustrialAlarmBlockPart {
    fn neighbor_changed(
        &self,
        level: &mut dyn LevelWriteHost,
        event: &mut mod_api::NeighborChangedEvent,
    ) {
        self.refresh_power(level, [event.pos.x, event.pos.y, event.pos.z]);
    }

    fn on_place(&self, level: &mut dyn LevelWriteHost, event: &mut mod_api::OnPlaceEvent) {
        self.refresh_power(level, [event.pos.x, event.pos.y, event.pos.z]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    use mekanism_blocks::content::blocktype::BlockType;
    use mod_api::__private::game::BackendMutRefOf;
    use mod_api::testing::{FakeHost, FakeJournal};
    use mod_api::{
        Backend, BackendMut, BackendMutRef, BackendRef, BlockState, LevelRef, ServerHost,
        TransactionScopeError,
    };

    use crate::part::StandaloneTile;

    /// Minimal `ServerHost` wrapper over `FakeHost` supplying live redstone signals and tracking
    /// `active` property writes so industrial alarm load/tick tests run through `TileTick::run`.
    struct AlarmTestHost {
        fake: FakeHost,
        best_signals: HashMap<[i32; 3], i32>,
        has_signals: HashMap<[i32; 3], bool>,
        active_prop: HashMap<[i32; 3], bool>,
        writes: Vec<([i32; 3], bool)>,
    }

    impl AlarmTestHost {
        fn new() -> Self {
            Self {
                fake: FakeHost::new(),
                best_signals: HashMap::new(),
                has_signals: HashMap::new(),
                active_prop: HashMap::new(),
                writes: Vec::new(),
            }
        }
    }

    impl Host for AlarmTestHost {
        fn is_client_side(&self) -> bool {
            false
        }
        fn backend(&self) -> Option<BackendRef<'_>> {
            Some(mod_api::__private::backend_ref(self))
        }
    }
    impl Backend for AlarmTestHost {}
    impl BackendMut for AlarmTestHost {}
    mod_api::impl_host_areas!(AlarmTestHost, except());
    mod_api::impl_backend_areas!(
        AlarmTestHost,
        except(block_states, level_blocks, level_signals, level_time)
    );
    mod_api::impl_server_host_areas!(AlarmTestHost, except());
    mod_api::impl_backend_mut_areas!(AlarmTestHost, except(level_blocks));

    impl mod_api::prelude::LevelTimeBackend for AlarmTestHost {
        fn level_game_time(&self, _level: LevelRef) -> Option<i64> {
            None
        }
    }

    impl mod_api::prelude::BlockStatesBackend for AlarmTestHost {
        fn block_metadata_property(
            &self,
            state: BlockState,
            key: &str,
        ) -> Result<Option<&str>, mod_api::BlockStateError> {
            if key == "active" {
                // Encode active=true as ordinal 1, active=false as ordinal 0 in test states.
                Ok(Some(if state.ordinal() != 0 {
                    "true"
                } else {
                    "false"
                }))
            } else {
                Ok(None)
            }
        }
    }
    impl mod_api::prelude::LevelSignalsBackend for AlarmTestHost {
        fn level_best_neighbor_signal(&self, _level: LevelRef, pos: [i32; 3]) -> Option<i32> {
            self.best_signals.get(&pos).copied()
        }
        fn level_has_neighbor_signal(&self, _level: LevelRef, pos: [i32; 3]) -> bool {
            self.has_signals.get(&pos).copied().unwrap_or(false)
        }
    }
    impl mod_api::prelude::LevelBlocksBackend for AlarmTestHost {
        fn level_block_state(&self, _level: LevelRef, pos: [i32; 3]) -> Option<BlockState> {
            let active = self.active_prop.get(&pos).copied().unwrap_or(false);
            let block = mod_api::__private::parts_installation::block_key(1);
            Some(mod_api::__private::block_state_from_ordinal(
                block,
                u16::from(active),
            ))
        }
    }
    impl mod_api::prelude::LevelBlocksBackendMut for AlarmTestHost {
        fn level_set_block_property(
            &mut self,
            _level: LevelRef,
            pos: [i32; 3],
            key: &str,
            value: &str,
            _flags: BlockUpdateFlags,
        ) -> Result<bool, LevelWriteError> {
            if key != "active" {
                return Ok(false);
            }
            let next = value == "true";
            let prev = self.active_prop.insert(pos, next).unwrap_or(false);
            self.writes.push((pos, next));
            Ok(prev != next)
        }
    }
    impl ServerHost for AlarmTestHost {
        fn backend_mut(&mut self) -> Option<BackendMutRef<'_>> {
            Some(BackendMutRef::of(self))
        }
        fn with_current_transaction_scope(
            &mut self,
            callback: &mut dyn for<'loan> FnMut(
                &'loan mut dyn ServerHost,
                &'loan mod_api::TransactionContext,
            ),
        ) -> Result<(), mod_api::TransactionUnavailable> {
            FakeJournal::with_current_scope(self, |h| &h.fake.journal, callback)
        }
        fn with_transaction_scope(
            &mut self,
            callback: &mut dyn for<'loan> FnMut(
                &'loan mut dyn ServerHost,
                &'loan mod_api::TransactionContext,
            ) -> bool,
        ) -> Result<bool, TransactionScopeError> {
            FakeJournal::with_scope(
                self,
                |h| &mut h.fake.journal,
                |h| {
                    (
                        h.fake.players.clone(),
                        h.fake.level.clone(),
                        h.fake.menus.clone(),
                        h.fake.payloads.clone(),
                        h.fake.attachments.clone(),
                        h.fake.level_attachments.clone(),
                    )
                },
                |h, (players, level, menus, payloads, attachments, level_attachments)| {
                    h.fake.players = players;
                    h.fake.level = level;
                    h.fake.payloads = payloads;
                    h.fake.menus = menus;
                    h.fake.attachments.replace_contents(attachments);
                    h.fake.level_attachments = level_attachments;
                },
                callback,
            )
        }
        fn transaction_matches(&self, tx: Option<&mod_api::TransactionContext>) -> bool {
            self.fake.transaction_matches(tx)
        }
        fn enlist_snapshot_journal(
            &mut self,
            tx: &mod_api::TransactionContext,
            id: mod_api::__private::SnapshotJournalId,
            capture: &mut dyn FnMut() -> mod_api::__private::SnapshotEntry,
        ) -> Result<(), mod_api::InvalidTransactionContext> {
            self.fake.enlist_snapshot_journal(tx, id, capture)
        }
    }

    fn alarm_block() -> &'static BlockType {
        static BLOCK: std::sync::LazyLock<BlockType> = std::sync::LazyLock::new(|| {
            let mut block = BlockType::tile(
                "mekanism:industrial_alarm",
                "description.mekanism.industrial_alarm",
            );
            block.add(mekanism_blocks::attribute::constants::ACTIVE_FULL_LIGHT);
            block.add(mekanism_blocks::attribute::constants::REDSTONE);
            block.named("mekanism:industrial_alarm")
        });
        &BLOCK
    }

    #[test]
    fn the_alarm_lights_from_power() {
        assert!(active_for(true));
        assert!(!active_for(false));
    }

    #[test]
    fn the_lamp_turns_off_three_ticks_after_the_power_goes() {
        assert_eq!(DEACTIVATION_DELAY, 3);
        let mut state = AlarmState::new();
        assert_eq!(
            state.on_power_change(true, true, true),
            ActiveUpdate::Write(true)
        );
        assert!(state.is_active());
        assert_eq!(
            state.on_power_change(false, true, true),
            ActiveUpdate::Write(false)
        );
        assert!(!state.is_active());
        assert_eq!(state.active().update_delay(), DEACTIVATION_DELAY);
        for _ in 0..DEACTIVATION_DELAY {
            assert_eq!(state.tick(true, false), ActiveUpdate::None);
        }
        assert_eq!(state.active().update_delay(), 0);
    }

    #[test]
    fn a_quick_re_power_waits_for_the_delay_before_showing_off() {
        let mut state = AlarmState::new();
        assert_eq!(
            state.on_power_change(true, true, true),
            ActiveUpdate::Write(true)
        );
        assert_eq!(
            state.on_power_change(false, true, true),
            ActiveUpdate::Write(false)
        );
        assert_eq!(
            state.on_power_change(true, true, true),
            ActiveUpdate::Write(true)
        );
        assert_eq!(state.active().update_delay(), DEACTIVATION_DELAY);
        assert_eq!(state.on_power_change(false, true, true), ActiveUpdate::None);
        assert_eq!(state.tick(true, true), ActiveUpdate::None);
        assert_eq!(state.tick(true, true), ActiveUpdate::None);
        assert_eq!(state.tick(true, true), ActiveUpdate::Write(false));
    }

    #[test]
    fn a_lamp_already_off_needs_no_write() {
        let mut state = AlarmState::new();
        assert_eq!(state.on_power_change(false, true, true), ActiveUpdate::None);
        assert_eq!(state.tick(true, false), ActiveUpdate::None);
    }

    /// `TileEntityIndustrialAlarm.java:18-29`: follows live `best_neighbor_signal` on load and
    /// server tick, writing `active=true` immediately and applying the 3-tick deactivation delay
    /// on rapid re-power/unpower cycles.
    #[test]
    fn alarm_follows_live_redstone_on_load_and_ticks_with_three_tick_delay() {
        let mut host = AlarmTestHost::new();
        let level = host.fake.level.level();
        let pos = [3, 65, -2];
        host.best_signals.insert(pos, 7);

        let mut tile = StandaloneTile::new(
            StandaloneKind::IndustrialAlarm,
            mekanism_api::tier::BaseTier::Basic,
            alarm_block(),
            level,
            pos,
            None,
        );

        // Load while powered: lights immediately (`setLevel` → `onPowerChange`).
        tile.sync_alarm_on_load(&mut host, level, pos)
            .expect("load sync ok");
        assert!(tile.alarm().is_active());
        assert_eq!(host.active_prop.get(&pos), Some(&true));

        let tick_once = |host: &mut AlarmTestHost, tile: &mut StandaloneTile| {
            let state = level.block_state(host as &dyn Host, pos).unwrap();
            mekanism_tile::tick::run(host, tile, level, pos, state);
        };

        // Power drops to 0: first switch-off writes false at once and arms delay=3.
        host.best_signals.insert(pos, 0);
        tick_once(&mut host, &mut tile);
        assert!(!tile.alarm().is_active());
        assert_eq!(host.active_prop.get(&pos), Some(&false));
        assert_eq!(tile.alarm().active().update_delay(), DEACTIVATION_DELAY);

        // Re-powered next tick: lights at once while delay counts down (3 -> 2).
        host.best_signals.insert(pos, 15);
        tick_once(&mut host, &mut tile);
        assert!(tile.alarm().is_active());
        assert_eq!(host.active_prop.get(&pos), Some(&true));

        // Unpowered while delay is still active: block stays lit for 3 ticks, then turns off.
        host.best_signals.insert(pos, 0);
        tick_once(&mut host, &mut tile);
        assert!(!tile.alarm().is_active());
        assert_eq!(host.active_prop.get(&pos), Some(&true), "waiting on delay");
        tick_once(&mut host, &mut tile);
        assert_eq!(host.active_prop.get(&pos), Some(&true), "tick 2 of delay");
        tick_once(&mut host, &mut tile);
        assert_eq!(host.active_prop.get(&pos), Some(&true), "tick 3 of delay");
        tick_once(&mut host, &mut tile);
        assert_eq!(host.active_prop.get(&pos), Some(&false), "delay expired");
    }

    #[test]
    fn rejected_alarm_load_retains_previous_state() {
        let block = alarm_block();
        let facts = TileFacts::of(block, false);
        let shared = SharedState::empty();
        let mut alarm = AlarmState::new();
        apply_power(true, facts, block.attributes(), &shared, &mut alarm);
        assert!(alarm.is_active());

        let mut bad = Compound::new();
        bad.insert(
            JavaString::from(serialization_constants::UPDATE_DELAY),
            Tag::Int(-4),
        );
        assert_eq!(
            try_read_state(facts, &bad, &shared, &mut alarm),
            Err(AlarmLoadError::InvalidUpdateDelay)
        );
        assert!(alarm.is_active(), "previous active flag retained");
    }
}
