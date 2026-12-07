// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Core base traits, player/key state, permissions, fake player, tag caches, profiler constants,
//! and holiday system (`mekanism.common.base`).

pub mod fake_player;
pub mod holiday;
pub mod permissions;
pub mod player_state;
pub mod tag_cache;

pub use fake_player::MekFakePlayer;
pub use holiday::{Holiday, HolidayManager, HolidayMessage, KnownDate, MonthlyDate, YearlyDate};
pub use permissions::{CommandPermissionNode, MekanismPermissions, PermissionNode};
pub use player_state::PlayerState;
pub use tag_cache::{MatchingStacks, TagCache};

use mekanism_helpers::Version;
use mod_api::Identifier;
use std::collections::{HashMap, HashSet};
use std::sync::RwLock;

/// Static properties describing a chemical and its liquid form (`mekanism.common.base.IChemicalConstant`).
pub trait ChemicalConstant {
    /// Registry identifier of the chemical (`ResourceKey<Chemical>`).
    fn key(&self) -> Identifier;

    /// Visual color in ARGB format (`0xAARRGGBB`).
    fn color(&self) -> i32;

    /// Temperature in Kelvin at which the chemical exists as a liquid.
    fn temperature(&self) -> f32;

    /// Density as a liquid in kg/m³.
    fn density(&self) -> f32;

    /// Viscosity as a liquid in m/s².
    fn viscosity(&self) -> i32;

    /// Light level emitted (`0..=15`).
    fn light_level(&self) -> i32;
}

/// Implemented by addon modules dependent on Mekanism (Generators, Tools, Additions)
/// (`mekanism.common.base.IModModule`).
pub trait ModModule: Send + Sync {
    /// Returns the module's semantic version.
    fn version(&self) -> Version;

    /// Returns the unique module name excluding the `"Mekanism"` prefix (e.g. `"Generators"`).
    fn name(&self) -> &str;

    /// Called when the player returns to the main menu.
    fn reset_client(&self) {}

    /// Called when the client changes dimension or returns to the main menu.
    fn reset_client_dimension_changed(&self) {}

    /// Called during the first tick after joining a game.
    fn launch_client(&self) {}
}

/// Active key state tracked per player (`KeySync.KeySet`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeySet {
    pub keys_active: HashSet<i32>,
}

impl KeySet {
    pub fn new(key: i32) -> Self {
        let mut keys_active = HashSet::new();
        keys_active.insert(key);
        Self { keys_active }
    }
}

/// Synchronized per-player gear key state (`mekanism.common.base.KeySync`).
///
/// Tracks `ASCEND` (jetpack/flight jump) and `BOOST` (sprint/boost) keys per player UUID.
#[derive(Debug, Default)]
pub struct KeySync {
    keys: RwLock<HashMap<u128, KeySet>>,
}

impl KeySync {
    /// Jetpack / flight ascend key id (`KeySync.ASCEND`).
    pub const ASCEND: i32 = 0;
    /// Boost key id (`KeySync.BOOST`).
    pub const BOOST: i32 = 1;

    pub fn new() -> Self {
        Self::default()
    }

    /// Returns a snapshot of the player's active key set, if any (`KeySync#getPlayerKeys`).
    pub fn get_player_keys(&self, player_uuid: u128) -> Option<KeySet> {
        self.keys
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&player_uuid)
            .cloned()
    }

    /// Marks `key` as active for `player_uuid` (`KeySync#add`).
    pub fn add(&self, player_uuid: u128, key: i32) {
        let mut guard = self.keys.write().unwrap_or_else(|e| e.into_inner());
        guard
            .entry(player_uuid)
            .and_modify(|set| {
                set.keys_active.insert(key);
            })
            .or_insert_with(|| KeySet::new(key));
    }

    /// Marks `key` as inactive for `player_uuid` (`KeySync#remove`).
    pub fn remove(&self, player_uuid: u128, key: i32) {
        let mut guard = self.keys.write().unwrap_or_else(|e| e.into_inner());
        if let Some(set) = guard.get_mut(&player_uuid) {
            set.keys_active.remove(&key);
        }
    }

    /// Returns whether `key` is currently active for `player_uuid` (`KeySync#has`).
    pub fn has(&self, player_uuid: u128, key: i32) -> bool {
        self.keys
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&player_uuid)
            .is_some_and(|set| set.keys_active.contains(&key))
    }

    /// Sets `key` active or inactive for `player_uuid` (`KeySync#update`).
    pub fn update(&self, player_uuid: u128, key: i32, add: bool) {
        if add {
            self.add(player_uuid, key);
        } else {
            self.remove(player_uuid, key);
        }
    }

    /// Removes all tracked keys for `player_uuid`.
    pub fn clear_player(&self, player_uuid: u128) {
        self.keys
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&player_uuid);
    }

    /// Clears all tracked key state.
    pub fn clear(&self) {
        self.keys.write().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

/// Profiler section identifiers (`mekanism.common.base.ProfilerConstants`).
pub mod profiler_constants {
    // Tile
    pub const BIN: &str = "bin";
    pub const CONFIGURABLE_MACHINE: &str = "configurableMachine";
    pub const DIGITAL_MINER: &str = "digitalMiner";
    pub const DIMENSIONAL_STABILIZER: &str = "dimensionalStabilizer";
    pub const DYNAMIC_TANK: &str = "dynamicTank";
    pub const ENERGY_CUBE: &str = "energyCube";
    pub const FLUID_TANK: &str = "fluidTank";
    pub const INDUSTRIAL_ALARM: &str = "industrialAlarm";
    pub const MEKANISM_OUTLINE: &str = "mekOutline";
    pub const AREA_MINE_OUTLINE: &str = "areaMineOutline";
    pub const NUTRITIONAL_LIQUIFIER: &str = "nutritionalLiquifier";
    pub const PERSONAL_CHEST: &str = "personalChest";
    pub const PIGMENT_MIXER: &str = "pigmentMixer";
    pub const RESISTIVE_HEATER: &str = "resistiveHeater";
    pub const SEISMIC_VIBRATOR: &str = "seismicVibrator";
    pub const TELEPORTER: &str = "teleporter";
    pub const THERMAL_EVAPORATION_CONTROLLER: &str = "thermalEvaporationController";
    pub const THERMOELECTRIC_BOILER: &str = "thermoelectricBoiler";
    pub const SPS: &str = "supercriticalPhaseShifter";

    // Transmitter
    pub const LOGISTICAL_TRANSPORTER: &str = "logisticalTransporter";
    pub const MECHANICAL_PIPE: &str = "mechanicalPipe";
    pub const PRESSURIZED_TUBE: &str = "pressurizedTube";
    pub const THERMODYNAMIC_CONDUCTOR: &str = "thermodynamicConductor";
    pub const UNIVERSAL_CABLE: &str = "universalCable";

    // Lazy/delayed rendering
    pub const DELAYED: &str = "delayedMekanismTranslucentBERs";
    pub const ENERGY_CUBE_CORE: &str = "energyCube.core";
    pub const SPS_CORE: &str = "supercriticalPhaseShifter.core";
    pub const SPS_ORBIT: &str = "supercriticalPhaseShifter.orbitEffect";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_sync_tracks_add_remove_update_and_clear() {
        let sync = KeySync::new();
        let player = 0x1234_u128;
        assert!(!sync.has(player, KeySync::ASCEND));
        assert!(sync.get_player_keys(player).is_none());

        sync.add(player, KeySync::ASCEND);
        assert!(sync.has(player, KeySync::ASCEND));
        assert!(!sync.has(player, KeySync::BOOST));

        sync.update(player, KeySync::BOOST, true);
        assert!(sync.has(player, KeySync::BOOST));
        assert_eq!(sync.get_player_keys(player).unwrap().keys_active.len(), 2);

        sync.update(player, KeySync::ASCEND, false);
        assert!(!sync.has(player, KeySync::ASCEND));
        assert!(sync.has(player, KeySync::BOOST));

        sync.clear();
        assert!(!sync.has(player, KeySync::BOOST));
    }

    #[test]
    fn profiler_constants_match_upstream_strings() {
        assert_eq!(profiler_constants::ENERGY_CUBE_CORE, "energyCube.core");
        assert_eq!(
            profiler_constants::SPS_CORE,
            "supercriticalPhaseShifter.core"
        );
        assert_eq!(
            profiler_constants::SPS_ORBIT,
            "supercriticalPhaseShifter.orbitEffect"
        );
        assert_eq!(
            profiler_constants::DELAYED,
            "delayedMekanismTranslucentBERs"
        );
    }
}
