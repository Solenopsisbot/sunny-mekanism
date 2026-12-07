// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The laser amplifier (`TileEntityLaserAmplifier`): a laser that absorbs a beam aimed at it and
//! fires a clamped amount of its own on a delay, and that can drive redstone.
//!
//! It is a receptor, so it never breaks blocks (`can_lasers_dig` is false): a beam that reaches it
//! is inserted into its buffer, less nothing.
//!
//! Its own firing rules:
//!
//! - a counter runs `0..=delay` and then restarts;
//! - it fires only on the tick the counter has reached the delay and while the block can function;
//! - what it fires is its stored energy **clamped** to `[minThreshold, maxThreshold]`, and the
//!   thresholds are themselves clamped to the buffer's capacity when set;
//! - raising the minimum above the maximum raises the maximum with it, and lowering the maximum
//!   lowers the minimum (`updateMinThreshold`/`updateMaxThreshold`).
//!
//! Its redstone output has three modes: off, "an entity is in the beam" (on for the ticks the
//! beam hit something) and "energy contents" (the container's level). The block also answers
//! redstone directly, so a change tells its neighbours rather than only the comparators.

use mekanism_api::lang::MekanismLang;
use mekanism_api::math::clamp_to_int;
use mekanism_api::serialization_constants;
use mekanism_config::MekanismConfig;
use mekanism_util::mekanism::redstone_level_from_contents;
use mod_api::{Compound, JavaString, Tag};

/// The redstone output modes (`RedstoneOutput`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RedstoneOutput {
    /// No output (`OFF`).
    #[default]
    Off,
    /// Output while the beam hits an entity (`ENTITY_DETECTION`).
    EntityDetection,
    /// Output follows the buffer's fill (`ENERGY_CONTENTS`).
    EnergyContents,
}

impl RedstoneOutput {
    /// All three in ordinal order (`VALUES`).
    pub const ALL: [Self; 3] = [Self::Off, Self::EntityDetection, Self::EnergyContents];

    /// The ordinal (`RedstoneOutput.ordinal`).
    pub const fn ordinal(self) -> usize {
        match self {
            Self::Off => 0,
            Self::EntityDetection => 1,
            Self::EnergyContents => 2,
        }
    }

    /// The saved name (`getSerializedName`).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::EntityDetection => "entity_detection",
            Self::EnergyContents => "energy_contents",
        }
    }

    /// The mode a saved name names (`StringRepresentable.fromEnum`).
    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.serialized_name() == name)
    }

    /// The mode at `index`, with the out-of-range fallback to `OFF` (`ByIdMap.continuous(…, ZERO)`).
    pub fn by_id(index: i32) -> Self {
        usize::try_from(index)
            .ok()
            .and_then(|index| Self::ALL.get(index).copied())
            .unwrap_or(Self::Off)
    }

    /// The next mode, wrapping (`IIncrementalEnum#getNext`).
    pub const fn next(self) -> Self {
        match self {
            Self::Off => Self::EntityDetection,
            Self::EntityDetection => Self::EnergyContents,
            Self::EnergyContents => Self::Off,
        }
    }

    /// The previous mode, wrapping (`IIncrementalEnum#getPrevious`).
    pub const fn previous(self) -> Self {
        match self {
            Self::Off => Self::EnergyContents,
            Self::EntityDetection => Self::Off,
            Self::EnergyContents => Self::EntityDetection,
        }
    }

    /// The mode's translation key (`MekanismLang.OFF` and friends).
    pub const fn translation_key(self) -> MekanismLang {
        match self {
            Self::Off => MekanismLang::Off,
            Self::EntityDetection => MekanismLang::EntityDetection,
            Self::EnergyContents => MekanismLang::EnergyContents,
        }
    }
}

/// The amplifier's saved settings and its tick counters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AmplifierState {
    min_threshold: i32,
    max_threshold: i32,
    ticks: i32,
    delay: i32,
    emitting_redstone: bool,
    output_mode: RedstoneOutput,
}

impl AmplifierState {
    /// A fresh amplifier: minimum 0, maximum the configured buffer, no delay, output off
    /// (`DEFAULT_MIN_THRESHOLD`, `getDefaultMaxThreshold()`, `DEFAULT_DELAY`).
    pub fn new() -> Self {
        Self {
            min_threshold: 0,
            max_threshold: default_max_threshold(),
            ticks: 0,
            delay: 0,
            emitting_redstone: false,
            output_mode: RedstoneOutput::Off,
        }
    }

    /// The minimum it fires (`getMinThreshold`).
    pub const fn min_threshold(&self) -> i32 {
        self.min_threshold
    }

    /// The maximum it fires (`getMaxThreshold`).
    pub const fn max_threshold(&self) -> i32 {
        self.max_threshold
    }

    /// The delay in ticks (`getDelay`).
    pub const fn delay(&self) -> i32 {
        self.delay
    }

    /// The counter toward the next firing.
    pub const fn ticks(&self) -> i32 {
        self.ticks
    }

    /// The redstone output mode (`getOutputMode`).
    pub const fn output_mode(&self) -> RedstoneOutput {
        self.output_mode
    }

    /// Whether the last beam hit an entity (`emittingRedstone`).
    pub const fn emitting_redstone(&self) -> bool {
        self.emitting_redstone
    }

    /// `onUpdateServer`'s counter half: count to the delay, then restart.
    pub fn tick_counter(&mut self) {
        if self.ticks < self.delay {
            self.ticks += 1;
        } else {
            self.ticks = 0;
        }
    }

    /// The amplifier's firing tick start: `emittingRedstone` is cleared before the beam runs.
    pub fn begin_fire(&mut self) {
        self.emitting_redstone = false;
    }

    /// `setEmittingRedstone(foundEntity)`, which the beam calls when it finds (or does not find) an
    /// entity.
    pub fn set_emitting_redstone(&mut self, found_entity: bool) {
        self.emitting_redstone = found_entity;
    }

    /// The base tile's post-beam step: unless the mode is entity detection, the flag is cleared
    /// again.
    pub fn end_fire(&mut self) {
        if self.output_mode != RedstoneOutput::EntityDetection {
            self.emitting_redstone = false;
        }
    }

    /// `toFire`: the clamped amount, or 0 while the delay runs or the block may not function.
    pub fn to_fire(&self, stored: i32, can_function: bool) -> i32 {
        if self.ticks >= self.delay && can_function {
            stored.clamp(self.min_threshold, self.max_threshold)
        } else {
            0
        }
    }

    /// `getRedstoneLevel`: the buffer's level in energy-contents mode, else 15 while emitting.
    pub fn redstone_level(&self, stored: i32, capacity: i64) -> i32 {
        match self.output_mode {
            RedstoneOutput::EnergyContents => {
                redstone_level_from_contents(i64::from(stored), capacity)
            }
            _ => {
                if self.emitting_redstone {
                    15
                } else {
                    0
                }
            }
        }
    }

    /// `setDelay`: never negative; answers whether it changed (`markForSave`).
    pub fn set_delay(&mut self, delay: i32) -> bool {
        let delay = delay.max(0);
        if self.delay == delay {
            return false;
        }
        self.delay = delay;
        true
    }

    /// `nextMode` / `previousMode`: whether the mode changed (`setChanged`).
    pub fn set_output_mode(&mut self, mode: RedstoneOutput) -> bool {
        if self.output_mode == mode {
            return false;
        }
        self.output_mode = mode;
        true
    }

    /// `setMinThresholdFromPacket`: clamped to the capacity, and pushes the maximum up when it
    /// would fall below the minimum. Answers whether it changed.
    pub fn set_min_threshold(&mut self, target: i32, capacity: i32) -> bool {
        let threshold = target.min(capacity);
        if self.min_threshold == threshold {
            return false;
        }
        self.min_threshold = threshold;
        if self.min_threshold > self.max_threshold {
            self.max_threshold = self.min_threshold;
        }
        true
    }

    /// `setMaxThresholdFromPacket`: the mirror of the minimum.
    pub fn set_max_threshold(&mut self, target: i32, capacity: i32) -> bool {
        let threshold = target.min(capacity);
        if self.max_threshold == threshold {
            return false;
        }
        self.max_threshold = threshold;
        if self.max_threshold < self.min_threshold {
            self.min_threshold = self.max_threshold;
        }
        true
    }

    /// `readSustainedData`: the thresholds, the delay and the mode, with Java's defaults.
    pub fn read(&mut self, tag: &Compound, capacity: i32) {
        let min = get_int(tag, serialization_constants::MIN).unwrap_or_default();
        let max = get_int(tag, serialization_constants::MAX).unwrap_or_else(default_max_threshold);
        self.min_threshold = min.min(capacity);
        self.max_threshold = max.min(capacity);
        self.delay = get_int(tag, serialization_constants::TIME)
            .unwrap_or(0)
            .max(0);
        self.output_mode = match tag.get(&JavaString::from(serialization_constants::OUTPUT_MODE)) {
            Some(Tag::String(name)) => {
                RedstoneOutput::by_name(&name.to_string_lossy()).unwrap_or_default()
            }
            _ => RedstoneOutput::Off,
        };
    }

    /// `writeSustainedData`.
    pub fn write(&self, tag: &mut Compound) {
        tag.insert(
            JavaString::from(serialization_constants::MIN),
            Tag::Int(self.min_threshold),
        );
        tag.insert(
            JavaString::from(serialization_constants::MAX),
            Tag::Int(self.max_threshold),
        );
        tag.insert(
            JavaString::from(serialization_constants::TIME),
            Tag::Int(self.delay),
        );
        tag.insert(
            JavaString::from(serialization_constants::OUTPUT_MODE),
            Tag::String(JavaString::from(self.output_mode.serialized_name())),
        );
    }
}

impl Default for AmplifierState {
    fn default() -> Self {
        Self::new()
    }
}

fn get_int(tag: &Compound, key: &str) -> Option<i32> {
    match tag.get(&JavaString::from(key)) {
        Some(Tag::Int(value)) => Some(*value),
        _ => None,
    }
}

/// `getDefaultMaxThreshold`: `Ints.saturatedCast(storage.laserAmplifier)`.
pub fn default_max_threshold() -> i32 {
    i32::try_from(MekanismConfig::storage().laser_amplifier.get_or_default()).unwrap_or(i32::MAX)
}

/// The buffered energy a receptor takes from a beam (`receiveLaserEnergy`): it is inserted, so the
/// answer is what fit.
pub fn receive_laser_energy(stored: i32, capacity: i64, energy: i32) -> i32 {
    let room = capacity - i64::from(stored);
    if room <= 0 {
        return 0;
    }
    let accepted = i64::from(energy).min(room);
    clamp_to_int(accepted as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_modes_keep_their_names_ordinals_and_walks() {
        assert_eq!(
            RedstoneOutput::ALL.map(RedstoneOutput::serialized_name),
            ["off", "entity_detection", "energy_contents"]
        );
        for (index, mode) in RedstoneOutput::ALL.into_iter().enumerate() {
            assert_eq!(mode.ordinal(), index);
            assert_eq!(RedstoneOutput::by_id(index as i32), mode);
            assert_eq!(RedstoneOutput::by_name(mode.serialized_name()), Some(mode));
        }
        assert_eq!(RedstoneOutput::by_id(7), RedstoneOutput::Off);
        assert_eq!(RedstoneOutput::by_id(-1), RedstoneOutput::Off);
        assert_eq!(
            RedstoneOutput::next(RedstoneOutput::EnergyContents),
            RedstoneOutput::Off
        );
        assert_eq!(
            RedstoneOutput::previous(RedstoneOutput::Off),
            RedstoneOutput::EnergyContents
        );
        assert_eq!(
            RedstoneOutput::EnergyContents.translation_key().key(),
            "laser_amplifier.mekanism.energy_contents"
        );
    }

    #[test]
    fn the_counter_runs_to_the_delay_and_restarts() {
        let mut state = AmplifierState::new();
        // A delay of 5 fires on the fifth tick after the counter reaches 5, then restarts.
        assert!(state.set_delay(5));
        let mut seen = Vec::new();
        for _ in 0..13 {
            state.tick_counter();
            seen.push(state.ticks());
        }
        // 0→1→2→3→4→5 (fires here, because ticks >= delay), then 0→1→2→3→4→5.
        assert_eq!(seen, [1, 2, 3, 4, 5, 0, 1, 2, 3, 4, 5, 0, 1]);
        assert!(!state.set_delay(5));
        assert!(state.set_delay(-3));
        assert_eq!(state.delay(), 0);
    }

    #[test]
    fn firing_is_clamped_to_the_thresholds_and_gated_by_the_delay() {
        let mut state = AmplifierState::new();
        state.set_max_threshold(1_000, 10_000);
        // No delay, functioning: the whole buffer up to the maximum.
        assert_eq!(state.to_fire(5_000, true), 1_000);
        assert_eq!(state.to_fire(400, true), 400);
        // A delay that has not elapsed fires nothing.
        state.set_delay(3);
        assert_eq!(state.to_fire(5_000, true), 0);
        state.tick_counter();
        state.tick_counter();
        state.tick_counter();
        assert_eq!(state.to_fire(5_000, true), 1_000);
        // A block that may not function fires nothing.
        assert_eq!(state.to_fire(5_000, false), 0);
        // Lowering the minimum above the maximum pushes the maximum up.
        assert!(state.set_min_threshold(2_000, 10_000));
        assert_eq!(state.max_threshold(), 2_000);
        assert_eq!(state.to_fire(5_000, true), 2_000);
        // A threshold above the capacity is clamped to it.
        assert!(state.set_min_threshold(20_000, 10_000));
        assert_eq!(state.min_threshold(), 10_000);
        assert_eq!(state.max_threshold(), 10_000);
    }

    #[test]
    fn redstone_follows_the_mode() {
        let mut state = AmplifierState::new();
        state.set_emitting_redstone(true);
        assert_eq!(state.redstone_level(0, 10_000), 15);
        state.set_output_mode(RedstoneOutput::EnergyContents);
        assert_eq!(state.redstone_level(5_000, 10_000), 8);
        assert_eq!(state.redstone_level(0, 10_000), 0);
        // Setting the flag off does not matter in energy mode.
        state.set_emitting_redstone(false);
        assert_eq!(state.redstone_level(10_000, 10_000), 15);
        assert!(state.set_output_mode(RedstoneOutput::Off));
        assert!(!state.set_output_mode(RedstoneOutput::Off));
        assert_eq!(state.redstone_level(10_000, 10_000), 0);
    }

    #[test]
    fn only_entity_detection_keeps_the_flag_after_the_beam() {
        let mut state = AmplifierState::new();
        state.set_emitting_redstone(true);
        state.end_fire();
        assert!(!state.emitting_redstone(), "OFF clears it");
        state.set_output_mode(RedstoneOutput::EntityDetection);
        state.set_emitting_redstone(true);
        state.end_fire();
        assert!(state.emitting_redstone());
        state.begin_fire();
        assert!(!state.emitting_redstone(), "cleared before the beam runs");
    }

    #[test]
    fn the_settings_save_and_load_with_java_defaults() {
        let mut state = AmplifierState::new();
        assert_eq!(state.min_threshold(), 0);
        assert_eq!(state.max_threshold(), default_max_threshold());
        state.set_min_threshold(500, 10_000);
        state.set_max_threshold(2_500, 10_000);
        state.set_delay(20);
        state.set_output_mode(RedstoneOutput::EntityDetection);
        let mut tag = Compound::new();
        state.write(&mut tag);
        let mut read = AmplifierState::new();
        read.read(&tag, 10_000);
        assert_eq!(read.min_threshold(), 500);
        assert_eq!(read.max_threshold(), 2_500);
        assert_eq!(read.delay(), 20);
        assert_eq!(read.output_mode(), RedstoneOutput::EntityDetection);
        // A missing tag falls back to Mekanism's defaults, and `updateMaxThreshold` caps the
        // maximum at the buffer's capacity, so a 10,000 J buffer gets 10,000, not 5,000,000.
        assert_eq!(default_max_threshold(), 5_000_000);
        let mut fresh = AmplifierState::new();
        fresh.read(&Compound::new(), 10_000);
        assert_eq!(fresh.min_threshold(), 0);
        assert_eq!(fresh.max_threshold(), 10_000);
        assert_eq!(fresh.output_mode(), RedstoneOutput::Off);
    }

    #[test]
    fn a_receptor_takes_only_what_fits() {
        assert_eq!(receive_laser_energy(0, 10_000, 4_000), 4_000);
        assert_eq!(receive_laser_energy(8_000, 10_000, 4_000), 2_000);
        assert_eq!(receive_laser_energy(10_000, 10_000, 4_000), 0);
    }
}
