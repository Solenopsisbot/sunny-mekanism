// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's Robit (`mekanism.common.entity`) and its API (`mekanism.api.robit`), ported to
//! Sunrise's native mod API (`mod_api`).
//!
//! Package E19 of the Mekanism → Sunrise port: `EntityRobit`, its AI goals, its inventory, energy,
//! smelting, skins and the item that spawns it.
//!
//! The API half (`mekanism.api.robit`) is package A3's [`mekanism_api::robit`]; this crate reuses
//! it rather than restating it.
//!
//! `RobitPackage::register` declares the living type, per-entity state and goals.

pub mod ai;
pub mod energy;
pub mod entity;
pub mod inventory;
pub mod packets;
pub mod render;
pub mod skin;
pub mod smelting;
pub mod state;

use std::sync::{Mutex, MutexGuard};

pub use ai::{
    PICKUP_SEARCH_RADIUS, RobitGoals, TELEPORT_ATTEMPTS, TICKS_PER_HALF_SECOND, squared_distance,
};
pub use energy::{RobitEnergyRules, RobitSpend, damage_drain, travel_cost};
pub use entity::{
    DEFAULT_DROP_PICKUP, DEFAULT_FOLLOW, DROP_PICKUP_DELAY, DropSecurity, FOLLOW_MAX_DISTANCE,
    FOLLOW_MIN_DISTANCE, GENERIC_KILL, HomeCheck, MAX_HEALTH, MOVEMENT_SPEED, PICKUP_INFLATE,
    RobitDefaults, RobitInteraction, RobitNavigationSetup, TELEPORT_DISTANCE_SQR,
    TRAVEL_COST_DISTANCE_SQR, checks_home, configurator_drops, drop_motion, drop_position,
    home_check, interaction, is_pushable, item_is_valid, item_variant, pickup_box,
    pickup_sound_pitch, refills_health, removes_when_far_away, stack_is_robit_item,
};
pub use inventory::{
    CollectResult, MAX_STACK_SIZE, RobitInventory, RobitSlotLayout, SlotKind, collect_items,
    container_slots, menu_slots,
};
use mod_api::{AttachmentKey, Registrar};
pub use packets::{
    EASTER_EGGS, SARA_SKINS, easter_egg_skins, random_easter_egg_skin, rename_changes_skin,
};
pub use render::{RobitRenderData, RobitRenderStateModifier, robit_render_data_key};
pub use skin::{
    ALLAY, AnimatedTextures, BASE, COMMON_BLACK, COMMON_WHITE, DEFAULT_SECURITY_MODE, PRIDE_SKINS,
    PRIDE_VALUES, RobitPrideSkinData, RobitSkinLookup, SkinChange, SkinRefusal, base_skin,
    base_skins, plan_skin_change, pride_skin_id, skin_lookup,
};
pub use smelting::{
    RECIPE_CHECK_FREQUENCY, SMELTING_TICKS, SmeltingErrors, SmeltingWarnings, TRACKED_ERROR_TYPES,
    check_offset, energy_per_operation, energy_per_tick, recheck_all_recipe_errors,
    smelting_progress, tracked_recipe_errors,
};
pub use state::{
    OwnerUpdate, ROBIT_SKIN_REGISTRY, ROBIT_STATE_ATTACHMENT_ID, RobitState, RobitStateHandle,
    SkinData, keys, owner_update, read_skin, resolve_skin, robit_state_codec,
    robit_state_descriptor, robit_state_sync_codec,
};

/// The Robit's entity type id (`MekanismEntityTypes.ROBIT`, `mekanism:robit`).
pub const ROBIT_ENTITY_ID: &str = "mekanism:robit";

/// Registers the living type and retains the state key for entity hooks.
#[derive(Default)]
pub struct RobitPackage {
    installed: Mutex<Option<Installed>>,
}

/// What [`RobitPackage::register`] resolved.
#[derive(Clone, Debug)]
pub struct Installed {
    /// The state attachment.
    pub state: AttachmentKey<RobitState>,
}

/// The registrar refused the Robit entry at one of its two declarations.
#[derive(Debug)]
pub enum RobitRegistrationError {
    Entity(mod_api::LivingEntityRegistrationError),
    Attachment(String),
}

impl RobitPackage {
    fn lock(&self) -> MutexGuard<'_, Option<Installed>> {
        self.installed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Declares the state attachment and attaches the goal part to `mekanism:robit`.
    ///
    /// MekanismEntityTypes.java:27 and EntityRobit.java:268–279 require both declarations.
    pub fn register(&self, r: &mut dyn Registrar) -> Result<Installed, RobitRegistrationError> {
        r.declare_living_entity(
            ROBIT_ENTITY_ID,
            mod_api::LivingEntityType {
                category: mod_api::MobCategory::Misc,
                width: f64::from(0.6_f32),
                height: f64::from(0.65_f32),
                eye_height: f64::from(0.65_f32 * 0.85),
                fire_immune: true,
                attributes: RobitDefaults::default().attributes(),
                ..Default::default()
            },
        )
        .map_err(RobitRegistrationError::Entity)?;
        let state = r
            .register_attachment_type(robit_state_descriptor())
            .map_err(RobitRegistrationError::Attachment)?;
        let item = r.item_key(ROBIT_ENTITY_ID);
        r.entity_part(ROBIT_ENTITY_ID, RobitGoals::new(state.clone(), item));
        let installed = Installed { state };
        *self.lock() = Some(installed.clone());
        Ok(installed)
    }

    /// The state attachment, or `None` before [`Self::register`].
    pub fn state_key(&self) -> Option<AttachmentKey<RobitState>> {
        self.lock()
            .as_ref()
            .map(|installed| installed.state.clone())
    }

    /// A handle on one Robit's state, or `None` before [`Self::register`].
    pub fn state_of(&self, entity: mod_api::EntityRef) -> Option<RobitStateHandle> {
        self.state_key()
            .map(|key| RobitStateHandle::new(entity, key))
    }
}
