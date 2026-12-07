// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The energy cube (`TileEntityEnergyCube`): a tiered buffer with a charge slot, a discharge slot,
//! a comparator on its contents and a per-side model state.
//!
//! The container is package B1's [`EnergyCubeEnergyContainer`] over [`EnergyCubeTile`], which this
//! module implements: the cube's tier and the level time the container's internal rate limiter
//! reads. What is left of the Java class is
//!
//! - the **scale** it sends to the client (`MekanismUtils.getScale` over its contents, sent only
//!   when the rounded tenth changed), and
//! - the **model's side state**, one of three values per face derived from the side config: a face
//!   that can output glows, one that can only input does not, and one with no data type is dark.
//!
//! The charge and discharge slots are B8's `EnergyInventorySlot`; draining and filling them is
//! that slot's own call, made by the part where `onUpdateServer` makes it.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use crate::tier::StorageTier;
use mekanism_api::RelativeSide;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::preconditions::PreconditionError;
use mekanism_api::tier::BaseTier;
use mekanism_capabilities::energy::{EnergyCubeEnergyContainer, EnergyCubeTile};
use mekanism_components::side_config::TransmissionType;
use mekanism_tile::component::TileComponentConfig;
use mekanism_util::mekanism::{get_scale_of_energy, redstone_level_from_contents, scale_changed};
use mod_api::Tag;

/// A face's state for the cube's model (`CubeSideState`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CubeSideState {
    /// The face offers nothing (`INACTIVE`, ordinal 0: `EnergyCubeModel` relies on it).
    #[default]
    Inactive,
    /// The face can output, so it glows (`ACTIVE_LIT`).
    ActiveLit,
    /// The face can only input (`ACTIVE_UNLIT`).
    ActiveUnlit,
}

impl CubeSideState {
    /// All three states in ordinal order.
    pub const ALL: [Self; 3] = [Self::Inactive, Self::ActiveLit, Self::ActiveUnlit];

    /// The ordinal the model reads (`CubeSideState.ordinal`).
    pub const fn ordinal(self) -> u8 {
        match self {
            Self::Inactive => 0,
            Self::ActiveLit => 1,
            Self::ActiveUnlit => 2,
        }
    }
}

/// The face state the config gives `side` (`getModelData`'s loop body).
pub fn side_state(config: &TileComponentConfig, side: RelativeSide) -> CubeSideState {
    let Some(info) = config
        .config_for(TransmissionType::Energy)
        .and_then(|energy| energy.slot_info_for_side(side))
    else {
        return CubeSideState::Inactive;
    };
    if info.can_output() {
        CubeSideState::ActiveLit
    } else if info.can_input() {
        CubeSideState::ActiveUnlit
    } else {
        CubeSideState::Inactive
    }
}

/// Every face's state in `RelativeSide` ordinal order (`getModelData`).
pub fn side_states(config: &TileComponentConfig) -> [CubeSideState; 6] {
    let mut states = [CubeSideState::Inactive; 6];
    for side in RelativeSide::ALL {
        states[side.ordinal()] = side_state(config, side);
    }
    states
}

/// Whether a side config change moved the model's state, so the client has to rebuild it
/// (`handleUpdateTag`'s comparison).
pub fn model_state_changed(before: &[CubeSideState; 6], after: &[CubeSideState; 6]) -> bool {
    before != after
}

/// The cube's tile contract for package B1's container (`EnergyCubeTile`).
pub struct EnergyCubeTileState {
    tier: StorageTier,
    game_time: Arc<AtomicI64>,
}

impl EnergyCubeTileState {
    /// A cube of `tier`; `game_time` is the level's clock, advanced by the part each tick.
    pub fn new(tier: StorageTier, game_time: Arc<AtomicI64>) -> Self {
        Self { tier, game_time }
    }

    /// The cube's tier (`getTier`).
    pub const fn storage_tier(&self) -> &StorageTier {
        &self.tier
    }

    /// Creates the cube's energy container over this tile (`EnergyCubeEnergyContainer.create`).
    pub fn energy_container(
        tile: Arc<Self>,
    ) -> Result<EnergyCubeEnergyContainer, PreconditionError> {
        EnergyCubeEnergyContainer::create(tile, None)
    }
}

impl EnergyCubeTile for EnergyCubeTileState {
    fn tier(&self) -> BaseTier {
        self.tier.tier()
    }

    fn game_time(&self) -> i64 {
        self.game_time.load(Ordering::Relaxed)
    }
}

/// The cube's visual scale: its fill rounded to a tenth (`MekanismUtils.getScale` over the energy
/// container).
pub fn energy_scale(prev_scale: f32, container: &dyn EnergyContainer) -> f32 {
    get_scale_of_energy(prev_scale, container)
}

/// Whether `scale` differs enough from `prev` to send an update (`MekanismUtils.scaleChanged`).
pub fn scale_has_changed(scale: f32, prev: f32) -> bool {
    scale_changed(scale, prev)
}

/// The cube's `mekanism:energy` component (`ContainerType.ENERGY`'s attachment, a long): what a
/// broken cube's item carries through the loot table's `copy_components` and what placing it merges
/// back. `None` for an empty cube, as Java's `shouldAddAttachment` adds nothing then.
pub fn component(container: &dyn EnergyContainer) -> Option<Tag> {
    let stored = container.amount_as_long();
    (stored != 0).then(|| Tag::Long(stored))
}

/// The `mekanism:energy` component back into the cube.
pub fn read_component(container: &dyn EnergyContainer, tag: &Tag) {
    let Tag::Long(stored) = tag else {
        return;
    };
    let capacity = container.capacity_as_long();
    if let Err(error) = container.set_energy((*stored).clamp(0, capacity), None) {
        log::error!("mekanism: energy cube contents refused: {error}");
    }
}

/// The comparator signal of the cube's contents (`MekanismUtils.redstoneLevelFromContents`).
pub fn redstone_level(container: &dyn EnergyContainer) -> i32 {
    let capacity = container.capacity_as_long();
    redstone_level_from_contents(container.amount_as_long(), capacity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_capabilities::holder::single::EnergySlotInfo;
    use mekanism_components::side_config::DataType;
    use mekanism_config::MekanismConfig;
    use mekanism_tile::component::host::DetachedHost;

    /// A config with every face set to `data_type`, whose slot info offers what it says.
    fn config_with(data_type: DataType) -> TileComponentConfig {
        let host = Arc::new(DetachedHost::default());
        let config = TileComponentConfig::new(host, &[TransmissionType::Energy]);
        let info = config.config_nn(TransmissionType::Energy);
        let (can_input, can_output) = match data_type {
            DataType::Input => (true, false),
            DataType::Output => (false, true),
            _ => (true, true),
        };
        info.add_slot_info(
            data_type,
            Arc::new(EnergySlotInfo {
                can_input,
                can_output,
                container: None,
            }),
        );
        for side in RelativeSide::ALL {
            info.set_data_type(data_type, side);
        }
        config
    }

    #[test]
    fn side_states_light_a_face_that_can_output() {
        let output = config_with(DataType::Output);
        assert_eq!(
            side_states(&output),
            [CubeSideState::ActiveLit; 6],
            "an output face glows"
        );
        let input = config_with(DataType::Input);
        assert_eq!(side_states(&input), [CubeSideState::ActiveUnlit; 6]);
        // Input/output is an output face as far as the model is concerned.
        let both = config_with(DataType::InputOutput);
        assert_eq!(side_states(&both), [CubeSideState::ActiveLit; 6]);
        // The model's ordinals are its enum's order.
        assert_eq!(CubeSideState::Inactive.ordinal(), 0);
        assert_eq!(CubeSideState::ActiveLit.ordinal(), 1);
        assert_eq!(CubeSideState::ActiveUnlit.ordinal(), 2);
    }

    #[test]
    fn a_face_with_no_config_is_inactive() {
        // The cube's energy config exists but has no slot info until the tile sets it up.
        let host = Arc::new(DetachedHost::default());
        let config = TileComponentConfig::new(host, &[TransmissionType::Energy]);
        assert_eq!(side_states(&config), [CubeSideState::Inactive; 6]);
        assert!(model_state_changed(
            &[CubeSideState::Inactive; 6],
            &[CubeSideState::ActiveLit; 6]
        ));
        assert!(!model_state_changed(
            &[CubeSideState::ActiveLit; 6],
            &[CubeSideState::ActiveLit; 6]
        ));
    }

    #[test]
    fn the_energy_rides_in_the_energy_component() {
        let state = Arc::new(EnergyCubeTileState::new(
            StorageTier::energy_cube(BaseTier::Basic),
            Arc::new(AtomicI64::new(0)),
        ));
        let container = EnergyCubeTileState::energy_container(Arc::clone(&state))
            .expect("the basic cube's container");
        assert_eq!(
            component(&container),
            None,
            "an empty cube adds no component"
        );
        container
            .set_energy(3_000, None)
            .expect("the cube takes energy");
        let encoded = component(&container).expect("a charged cube adds the component");
        let fresh = EnergyCubeTileState::energy_container(state).expect("a second container");
        read_component(&fresh, &encoded);
        assert_eq!(fresh.amount_as_long(), 3_000);
        assert_eq!(redstone_level(&fresh), redstone_level(&container));
    }

    #[test]
    fn the_tier_reads_the_configured_capacity() {
        let tier = StorageTier::energy_cube(BaseTier::Basic);
        assert_eq!(tier.capacity(), 5_000);
        assert_eq!(tier.transfer_rate(), 500);
        assert_eq!(tier.tier(), BaseTier::Basic);
        assert!(!tier.is_creative());
        let creative = StorageTier::energy_cube(BaseTier::Creative);
        assert_eq!(creative.capacity(), i64::MAX);
        assert_eq!(creative.transfer_rate(), i32::MAX);
        assert!(creative.is_creative());
        // The config the tile reads is the global one.
        assert_eq!(MekanismConfig::tiers().energy_cubes.len(), 5);
    }
}
