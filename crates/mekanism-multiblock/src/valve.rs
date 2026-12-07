// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Valve bookkeeping (`IValveHandler`, `IValveHandler.ValveData`, `PositionedValve`).
//!
//! A valve is a frame block that also exposes the multiblock's tanks to the face it sits on. What
//! the multiblock itself keeps is small: which side the valve faces, which tanks it wraps, and how
//! long it has been active since the last transfer — the valve block entity reads that to send an
//! update packet only while a transfer is in flight (one and a half seconds after the last one,
//! `SharedConstants.TICKS_PER_SECOND + MekanismUtils.TICKS_PER_HALF_SECOND`).

use mekanism_api::fluid::FluidTank;
use mekanism_api::serialization_constants;
use mekanism_util::mekanism::TICKS_PER_HALF_SECOND;
use mod_api::{Compound, Direction, JavaString, Tag};
use std::collections::HashMap;
use std::sync::Arc;

/// Vanilla's `SharedConstants.TICKS_PER_SECOND`.
pub const TICKS_PER_SECOND: i32 = 20;

/// How long a valve stays active after a transfer.
pub const VALVE_ACTIVE_TICKS: i32 = TICKS_PER_SECOND + TICKS_PER_HALF_SECOND;

/// One valve of a formed multiblock (`IValveHandler.ValveData`).
///
/// Java extends `SnapshotJournal<Integer>` so a rolled-back transaction restores `activeTicks`; the
/// port keeps the same integer and performs the restore through
/// [`ValveData::revert_to`], which the caller's transaction journal calls. Nothing else in the
/// class is transactional.
#[derive(Clone)]
pub struct ValveData {
    /// The face the valve points out of (`side`).
    pub side: Direction,
    /// The tanks this valve wraps, once its block entity has asked (`valveTanks`). Empty until
    /// then, and the multiblock's whole tank list is used while it is empty.
    pub valve_tanks: Vec<Arc<dyn FluidTank>>,
    /// Whether the valve was active on the previous tick (`prevActive`).
    pub prev_active: bool,
    /// Ticks left of the active window (`activeTicks`).
    pub active_ticks: i32,
}

impl ValveData {
    /// A valve on `side` with no wrapped tanks and nothing active.
    pub fn new(side: Direction) -> Self {
        Self {
            side,
            valve_tanks: Vec::new(),
            prev_active: false,
            active_ticks: 0,
        }
    }

    /// Restores the saved fields: the `activeTicks` journal and the saved side.
    pub fn load(&mut self, side: Direction, active_ticks: i32) {
        self.side = side;
        self.active_ticks = active_ticks;
    }

    /// Forgets the wrapped tanks so the block entity can wrap the new ones (`resetTanks`).
    pub fn reset_tanks(&mut self) {
        self.valve_tanks.clear();
    }

    /// Wraps `tank` for this valve (`addTank`).
    pub fn add_tank(&mut self, tank: Arc<dyn FluidTank>) {
        self.valve_tanks.push(tank);
    }

    /// The wrapped tanks; empty when the valve has none.
    pub fn valve_tanks(&self) -> &[Arc<dyn FluidTank>] {
        &self.valve_tanks
    }

    /// A transfer went through this valve: its snapshot is updated and it stays active for
    /// [`VALVE_ACTIVE_TICKS`] (`onTransfer`).
    pub fn on_transfer(&mut self) {
        self.active_ticks = VALVE_ACTIVE_TICKS;
    }

    /// One tick of the active window. `true` when the active flag flipped, which is when the
    /// multiblock needs an update packet (`tick`).
    pub fn tick(&mut self) -> bool {
        if self.active_ticks > 0 {
            self.active_ticks -= 1;
        }
        if (self.active_ticks > 0) == self.prev_active {
            return false;
        }
        self.prev_active = !self.prev_active;
        true
    }

    /// The journal's value (`createSnapshot`).
    pub fn snapshot(&self) -> i32 {
        self.active_ticks
    }

    /// Rolls the journal back (`revertToSnapshot`).
    pub fn revert_to(&mut self, snapshot: i32) {
        self.active_ticks = snapshot;
    }

    /// Java's `equals`: a valve is its side.
    pub fn equals(&self, other: &Self) -> bool {
        other.side == self.side
    }

    /// Writes this valve as `{side, …}` under `valve` (`ValveData.CODEC`).
    pub fn save(&self, tag: &mut Compound) {
        tag.insert(
            JavaString::from(serialization_constants::SIDE),
            Tag::String(JavaString::from(direction_name(self.side))),
        );
    }

    /// Reads a valve written by [`save`](Self::save). An unknown side keeps `fallback`.
    pub fn load_tag(tag: &Compound, fallback: Direction) -> Self {
        let side = tag
            .get(&JavaString::from(serialization_constants::SIDE))
            .and_then(|tag| match tag {
                Tag::String(name) => direction_from_name(&name.to_string_lossy()),
                _ => None,
            })
            .unwrap_or(fallback);
        Self::new(side)
    }
}

impl std::fmt::Debug for ValveData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ValveData")
            .field("side", &self.side)
            .field("active_ticks", &self.active_ticks)
            .field("valve_tanks", &self.valve_tanks.len())
            .finish()
    }
}

impl PartialEq for ValveData {
    fn eq(&self, other: &Self) -> bool {
        self.equals(other)
    }
}

impl Eq for ValveData {}

/// One valve and where it sits (`IValveHandler.PositionedValve`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PositionedValve {
    /// The valve's block position (`location`).
    pub location: mod_api::BlockPos,
    /// The valve.
    pub valve: ValveData,
}

impl PositionedValve {
    /// The pair.
    pub fn new(location: mod_api::BlockPos, valve: ValveData) -> Self {
        Self { location, valve }
    }

    /// Writes `{position: [x, y, z], valve: {side}}` (`PositionedValve.CODEC`).
    pub fn save(&self, tag: &mut Compound) {
        tag.insert(
            JavaString::from(serialization_constants::POSITION),
            Tag::List(vec![
                Tag::Int(self.location.x),
                Tag::Int(self.location.y),
                Tag::Int(self.location.z),
            ]),
        );
        let mut valve = Compound::new();
        self.valve.save(&mut valve);
        tag.insert(
            JavaString::from(serialization_constants::VALVE),
            Tag::Compound(valve),
        );
    }

    /// Reads a pair written by [`save`](Self::save).
    pub fn load_tag(tag: &Compound) -> Option<Self> {
        let location = match tag.get(&JavaString::from(serialization_constants::POSITION)) {
            Some(Tag::List(list)) if list.len() == 3 => {
                let mut coords = [0i32; 3];
                for (slot, value) in coords.iter_mut().zip(list) {
                    match value {
                        Tag::Int(v) => *slot = *v,
                        _ => return None,
                    }
                }
                mod_api::BlockPos::new(coords[0], coords[1], coords[2])
            }
            _ => return None,
        };
        let valve = match tag.get(&JavaString::from(serialization_constants::VALVE)) {
            Some(Tag::Compound(compound)) => ValveData::load_tag(compound, Direction::North),
            _ => return None,
        };
        Some(Self { location, valve })
    }
}

/// A multiblock that has valves (`IValveHandler`).
///
/// The two saved halves are [`write_valves`](Valves::write_valves) and
/// [`read_valves`](Valves::read_valves); only the valves that are still active are written, as
/// Java skips `activeTicks == 0` and discards the list when it ends up empty.
#[derive(Clone, Debug, Default)]
pub struct Valves {
    valves: HashMap<mod_api::BlockPos, ValveData>,
}

impl Valves {
    /// No valves.
    pub fn new() -> Self {
        Self::default()
    }

    /// The valves, by position (`getValveData`).
    pub fn data(&self) -> &HashMap<mod_api::BlockPos, ValveData> {
        &self.valves
    }

    /// The valves, mutably.
    pub fn data_mut(&mut self) -> &mut HashMap<mod_api::BlockPos, ValveData> {
        &mut self.valves
    }

    /// Puts a valve at `pos` (`ctx.valves.put`).
    pub fn insert(&mut self, pos: mod_api::BlockPos, valve: ValveData) {
        self.valves.insert(pos, valve);
    }

    /// A valve set from formation's map.
    pub fn with(valves: HashMap<mod_api::BlockPos, ValveData>) -> Self {
        Self { valves }
    }

    /// Replaces every valve.
    pub fn set_all(&mut self, valves: HashMap<mod_api::BlockPos, ValveData>) {
        self.valves = valves;
    }

    /// Ticks every valve, returning whether any of them flipped its active flag
    /// (`MultiblockData.tick`).
    pub fn tick(&mut self) -> bool {
        let mut needs_packet = false;
        for valve in self.valves.values_mut() {
            needs_packet |= valve.tick();
        }
        needs_packet
    }

    /// Clears the valves (`readValves` starts with `clear`).
    pub fn clear(&mut self) {
        self.valves.clear();
    }

    /// Writes the active valves under `valve` (`writeValves`).
    pub fn write_valves(&self, tag: &mut Compound) {
        let active: Vec<PositionedValve> = self
            .valves
            .iter()
            .filter(|(_, valve)| valve.active_ticks > 0)
            .map(|(pos, valve)| PositionedValve::new(*pos, valve.clone()))
            .collect();
        let key = JavaString::from(serialization_constants::VALVE);
        if active.is_empty() {
            tag.remove(&key);
            return;
        }
        let mut list = Vec::with_capacity(active.len());
        for valve in &active {
            let mut child = Compound::new();
            valve.save(&mut child);
            list.push(Tag::Compound(child));
        }
        tag.insert(key, Tag::List(list));
    }

    /// Reads the active valves (`readValves`), replacing what was there.
    pub fn read_valves(&mut self, tag: &Compound) {
        self.valves.clear();
        if let Some(Tag::List(list)) = tag.get(&JavaString::from(serialization_constants::VALVE)) {
            for child in list {
                if let Tag::Compound(compound) = child
                    && let Some(valve) = PositionedValve::load_tag(compound)
                {
                    self.valves.insert(valve.location, valve.valve);
                }
            }
        }
    }
}

/// A [`Direction`]'s serialized name, as `Direction.CODEC` writes it.
pub const fn direction_name(direction: Direction) -> &'static str {
    match direction {
        Direction::Down => "down",
        Direction::Up => "up",
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
    }
}

/// [`direction_name`] in reverse.
pub fn direction_from_name(name: &str) -> Option<Direction> {
    Direction::ALL
        .into_iter()
        .find(|direction| direction_name(*direction) == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_valve_is_active_for_thirty_ticks_after_a_transfer() {
        // `ValveData.tick` counts down first and then compares `activeTicks > 0` with the previous
        // flag, so the window is thirty ticks: a transfer sets 30, the first tick flips the valve
        // on with 29 left, ticks 2..=29 tick the counter down to 1 quietly, and tick 30 — the tick
        // that reaches 0 — flips it off.
        let mut valve = ValveData::new(Direction::East);
        valve.on_transfer();
        assert_eq!(valve.active_ticks, 30);
        assert!(valve.tick(), "tick 1 flips it active");
        for _ in 1..29 {
            assert!(!valve.tick());
        }
        assert_eq!(
            valve.active_ticks, 1,
            "tick 29 leaves one tick of the window"
        );
        assert!(
            valve.tick(),
            "tick 30 brings the window to zero and flips it off"
        );
        assert_eq!(valve.active_ticks, 0);
        assert!(
            !valve.tick(),
            "nothing more happens once the window is over"
        );
    }

    #[test]
    fn only_active_valves_are_saved() {
        let mut valves = Valves::new();
        valves.insert(
            mod_api::BlockPos::new(1, 2, 3),
            ValveData::new(Direction::Up),
        );
        let mut idle = ValveData::new(Direction::Down);
        // A valve that has ticked down to zero is left out.
        idle.active_ticks = 0;
        valves.insert(mod_api::BlockPos::new(4, 5, 6), idle);
        valves
            .data_mut()
            .get_mut(&mod_api::BlockPos::new(1, 2, 3))
            .unwrap()
            .active_ticks = 4;

        let mut tag = Compound::new();
        valves.write_valves(&mut tag);
        let list = match tag.get(&JavaString::from(serialization_constants::VALVE)) {
            Some(Tag::List(list)) => list,
            other => panic!("expected a valve list, got {other:?}"),
        };
        assert_eq!(list.len(), 1);

        let mut read = Valves::new();
        read.read_valves(&tag);
        assert_eq!(read.data().len(), 1);
        let valve = read.data().get(&mod_api::BlockPos::new(1, 2, 3)).unwrap();
        assert_eq!(valve.side, Direction::Up);
    }

    #[test]
    fn an_empty_valve_list_is_discarded() {
        let mut valves = Valves::new();
        valves.insert(
            mod_api::BlockPos::new(0, 0, 0),
            ValveData::new(Direction::Up),
        );
        let mut tag = Compound::new();
        valves.write_valves(&mut tag);
        assert!(!tag.contains_key(&JavaString::from(serialization_constants::VALVE)));
    }
}
