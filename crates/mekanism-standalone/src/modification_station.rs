// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Work counter for the modification station. Its resident inventory and energy transaction
//! live in the core mod's station adapter.

use mekanism_tile::component::TileComponent;
use mekanism_util::mekanism::TICKS_PER_HALF_SECOND;
use mod_api::{Compound, JavaString, Tag};

/// Ticks one install takes (`TileEntityModificationStation.BASE_TICKS_REQUIRED`).
pub const BASE_TICKS_REQUIRED: i32 = TICKS_PER_HALF_SECOND;

/// The station's saved state and counter (`operatingTicks` and `usedEnergy`; the ticks required is
/// fixed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModificationStationState {
    ticks_required: i32,
    operating_ticks: i32,
    used_energy: bool,
}

impl Default for ModificationStationState {
    fn default() -> Self {
        Self {
            ticks_required: BASE_TICKS_REQUIRED,
            operating_ticks: 0,
            used_energy: false,
        }
    }
}

impl ModificationStationState {
    /// A station with Mekanism's ten-tick operation.
    pub fn new() -> Self {
        Self::default()
    }

    /// `getTicksRequired`.
    pub const fn ticks_required(&self) -> i32 {
        self.ticks_required
    }

    /// The operation counter (`operatingTicks`).
    pub const fn operating_ticks(&self) -> i32 {
        self.operating_ticks
    }

    /// Whether the station spent energy on the last tick (`usedEnergy`), which the GUI shows.
    pub const fn used_energy(&self) -> bool {
        self.used_energy
    }

    /// `getScaledProgress`: the fraction of the operation done (`operatingTicks / ticksRequired`).
    pub fn scaled_progress(&self) -> f32 {
        if self.ticks_required <= 0 {
            0.0
        } else {
            self.operating_ticks as f32 / self.ticks_required as f32
        }
    }

    /// TileEntityModificationStation.java:93–126. With redstone disabled, progress pauses.
    /// A failed attempt while enabled resets it. A funded tick can cost zero by configuration.
    /// Returns true on the install tick.
    pub fn advance(&mut self, can_function: bool, energy_spent: Option<i32>) -> bool {
        self.used_energy = can_function && energy_spent.is_some_and(|cost| cost > 0);
        if !can_function {
            return false;
        }
        if energy_spent.is_none() {
            self.operating_ticks = 0;
            return false;
        }
        self.operating_ticks = self.operating_ticks.wrapping_add(1);
        if self.operating_ticks == self.ticks_required {
            self.operating_ticks = 0;
            return true;
        }
        false
    }

    /// `loadAdditional`: the counter under `SerializationConstants.PROGRESS`.
    pub fn read(&mut self, tag: &Compound) {
        self.operating_ticks = match tag.get(&JavaString::from(
            mekanism_api::serialization_constants::PROGRESS,
        )) {
            Some(Tag::Int(ticks)) => *ticks,
            _ => 0,
        };
    }

    /// `saveAdditional`.
    pub fn write(&self, tag: &mut Compound) {
        tag.insert(
            JavaString::from(mekanism_api::serialization_constants::PROGRESS),
            Tag::Int(self.operating_ticks),
        );
    }
}

impl TileComponent for ModificationStationState {
    fn component_key(&self) -> &str {
        // The station's counter is the tile's own saved field, not a component; it is a component
        // here so a part can keep it beside the components it walks.
        "modification_station"
    }

    fn save(&self, tag: &mut Compound) {
        self.write(tag);
    }

    fn load_tag(&mut self, tag: &Compound) {
        self.read(tag);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redstone_pauses_progress_but_an_unfunded_attempt_resets_it() {
        // TileEntityModificationStation.java:93–126, 158–168.
        let mut state = ModificationStationState::new();
        for _ in 0..9 {
            assert!(!state.advance(true, Some(10)));
        }
        assert!(!state.advance(false, None));
        assert!(!state.used_energy());
        let mut tag = Compound::new();
        state.write(&mut tag);
        let mut loaded = ModificationStationState::new();
        loaded.read(&tag);
        assert_eq!(loaded.operating_ticks(), 9);
        assert!(loaded.advance(true, Some(0)));
        assert!(!loaded.used_energy());
        assert_eq!(loaded.operating_ticks(), 0);

        assert!(!loaded.advance(true, Some(10)));
        assert!(loaded.used_energy());
        assert!(!loaded.advance(true, None));
        assert_eq!(loaded.operating_ticks(), 0);
        assert!(!loaded.used_energy());
    }
}
