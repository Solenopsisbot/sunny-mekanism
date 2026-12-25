// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Active player gear state and attribute modifier tracking (`mekanism.common.base.PlayerState`).

use mekanism_client::sound::handler::player_sounds_enabled;
use mekanism_config::MekanismConfig;
use mekanism_gear::Helper;
use mekanism_gear::mekasuit::{ElytraUnit, HydraulicPropulsionUnit};
use mekanism_items::FreeRunnerItem;
use mekanism_network::codec::GearType;
use mekanism_network::to_client::player_data::PlayerData;
use mekanism_network::to_server::gear::{GearStateUpdate, gear_state_update_channel};
use mekanism_tools_gear::FreeRunners;
use mod_api::{
    AttributeModifier, AttributeOperation, ClientHost, EquipmentSlot, Host, Identifier, ItemStack,
    LivingRef, ModifierLifetime, PlayerRef, ServerHost, SoundSource,
};
use std::collections::HashMap;
use std::ops::ControlFlow;
use std::sync::{LazyLock, RwLock};

/// Attribute modifier ID for step assist (`PlayerState.STEP_ASSIST_MODIFIER_ID`).
pub const STEP_ASSIST_MODIFIER_ID: &str = "mekanism:step_assist";

/// Attribute modifier ID for disabling elytra flight (`PlayerState.DISABLE_ELYTRA_MODIFIER_ID`).
pub const DISABLE_ELYTRA_MODIFIER_ID: &str = "mekanism:disable_elytra";

/// Vanilla step height attribute ID (`Attributes.STEP_HEIGHT`).
pub const STEP_HEIGHT_ATTRIBUTE: &str = "minecraft:step_height";

/// Tracks per-player active jetpacks, scuba masks, gravitational modulators, and transient
/// attribute modifiers (`mekanism.common.base.PlayerState`).
#[derive(Debug, Default)]
pub struct PlayerState {
    gear: RwLock<HashMap<u128, PlayerData>>,
    /// `(dimension_id, is_client_side)` set on `level_load` / `client_level_load`.
    active_level: RwLock<Option<(String, bool)>>,
}

impl PlayerState {
    pub fn new() -> Self {
        Self::default()
    }

    /// The local renderer and sound engine keep their own view, including in single player.
    pub fn client() -> &'static Self {
        static CLIENT: LazyLock<PlayerState> = LazyLock::new(PlayerState::new);
        &CLIENT
    }

    /// Builds the `DISABLE_ELYTRA_MODIFIER` (`-1.0`, `ADD_MULTIPLIED_TOTAL`).
    pub fn disable_elytra_modifier() -> AttributeModifier {
        AttributeModifier::new(
            Identifier::parse(DISABLE_ELYTRA_MODIFIER_ID).expect("valid modifier id"),
            -1.0,
            AttributeOperation::AddMultipliedTotal,
        )
    }

    /// Records the active level (`PlayerState#init`).
    pub fn init(&self, dimension: &str, is_client_side: bool) {
        *self.active_level.write().unwrap_or_else(|e| e.into_inner()) =
            Some((dimension.to_owned(), is_client_side));
    }

    /// Returns whether the currently tracked level is client-side (`None` before [`Self::init`]).
    pub fn is_client_side(&self) -> Option<bool> {
        self.active_level
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|(_, client)| *client)
    }

    /// Clears all tracked gear states (`PlayerState#clear`).
    pub fn clear(&self, is_client_side: bool) {
        self.gear.write().unwrap_or_else(|e| e.into_inner()).clear();
        if is_client_side {
            // `SoundHandler.clearPlayerSounds()`: the client's looping sounds go with the state.
            crate::client::clear_player_sounds();
        }
    }

    /// Clears all tracked gear state for a single player (`PlayerState#clearPlayer`).
    ///
    /// `client_player_uuid` is Java's `clientPlayer`: `Some` only on the client, where it is the
    /// local player's uuid, and the branch that also clears sound and exposure state. The
    /// `PacketResetPlayerClient` broadcast Java runs from that branch is not a client's to send (a
    /// client has no server to send to); the server broadcasts it when a player respawns
    /// (`CommonPlayerTracker.respawnEvent`), in `src/server.rs`.
    pub fn clear_player(&self, uuid: u128, client_player_uuid: Option<u128>) {
        self.gear
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&uuid);
        if let Some(local_uuid) = client_player_uuid {
            // `SoundHandler.clearPlayerSounds(uuid)`, then the Geiger clicks for the local player.
            crate::client::clear_player_sounds_for(uuid);
            if local_uuid == uuid {
                crate::client::clear_radiation_sounds();
            }
        }
        // GAP: `PlayerExposure.resetPlayer(uuid)` (`PlayerExposure.java`) clears that player's
        // `previousRadiationData` entry, and the port has no owner for that map yet: the radiation
        // manager keeps the dose, not the last reading sent. See docs/gaps/port-w3.md.
    }

    pub fn snapshot(&self, uuid: u128) -> PlayerData {
        self.gear
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&uuid)
            .copied()
            .unwrap_or_else(|| Self::inactive(uuid))
    }

    fn inactive(uuid: u128) -> PlayerData {
        PlayerData {
            uuid,
            active_jetpack: false,
            active_scuba_mask: false,
            active_modulator: false,
        }
    }

    fn store(states: &mut HashMap<u128, PlayerData>, data: PlayerData) {
        if data.active_jetpack || data.active_scuba_mask || data.active_modulator {
            states.insert(data.uuid, data);
        } else {
            states.remove(&data.uuid);
        }
    }

    /// Update one flag and capture the complete outgoing packet under the same lock.
    pub fn update(&self, uuid: u128, gear: GearType, active: bool) -> (bool, PlayerData) {
        let mut states = self.gear.write().unwrap_or_else(|e| e.into_inner());
        let mut data = states
            .get(&uuid)
            .copied()
            .unwrap_or_else(|| Self::inactive(uuid));
        let flag = match gear {
            GearType::Jetpack => &mut data.active_jetpack,
            GearType::ScubaMask => &mut data.active_scuba_mask,
            GearType::GravitationalModulator => &mut data.active_modulator,
        };
        let changed = *flag != active;
        if changed {
            *flag = active;
            Self::store(&mut states, data);
        }
        (changed, data)
    }

    /// Clears all tracked gear states and stops every live gear [`mod_api::SoundRef`] on `host`
    /// (`PlayerState#clear(true)` + `SoundHandler.clearPlayerSounds()`).
    pub fn clear_with_host(&self, host: &dyn ClientHost) -> usize {
        self.gear.write().unwrap_or_else(|e| e.into_inner()).clear();
        crate::client::sounds()
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .stop_and_clear_all(host)
    }

    /// Clears tracked gear state for a single player and stops ONLY that player's live
    /// [`mod_api::SoundRef`] handles (plus Geiger clicks if `client_player_uuid == Some(uuid)`),
    /// leaving all other players' loops running (`PlayerState#clearPlayer`).
    pub fn clear_player_with_host(
        &self,
        host: &dyn ClientHost,
        uuid: u128,
        client_player_uuid: Option<u128>,
    ) -> usize {
        self.gear
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&uuid);
        let mut sounds = crate::client::sounds()
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let mut stopped = sounds.stop_and_clear_player(host, uuid);
        if client_player_uuid == Some(uuid) {
            stopped += sounds.stop_and_clear_clicks(host);
        }
        stopped
    }

    /// Snapshot of every player currently tracked in this state table.
    pub fn tracked_players(&self) -> Vec<(u128, PlayerData)> {
        self.gear
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(&uuid, &data)| (uuid, data))
            .collect()
    }

    /// Client-side edge-triggered gear state transition (`PlayerState#setJetpackState` and
    /// siblings): updates state, sends `PacketGearStateUpdate` ONCE when `is_local` and the flag
    /// changed, starts ONE looping [`mod_api::SoundRef`] when turning on, and stops ONLY
    /// `(uuid, slot)`'s [`mod_api::SoundRef`] when turning off.
    pub fn set_gear_state_client(
        &self,
        host: &mut dyn ClientHost,
        uuid: u128,
        gear: GearType,
        active: bool,
        is_local: bool,
    ) -> bool {
        let (changed, _) = self.update(uuid, gear, active);
        if !changed {
            return false;
        }
        if is_local
            && let Some(channel) = gear_state_update_channel()
            && let Err(error) = channel.send(
                host,
                &GearStateUpdate {
                    gear_type: gear,
                    uuid,
                    state: active,
                },
            )
        {
            log::error!("mekanism: sending {gear:?} change for {uuid}: {error:?}");
        }
        Self::sync_gear_sound_transition(host, uuid, gear, active);
        true
    }

    fn sync_gear_sound_transition(host: &dyn ClientHost, uuid: u128, gear: GearType, active: bool) {
        let slot = crate::client::sound_slot(gear);
        let mut sounds = crate::client::sounds()
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if active {
            let enable_player_sounds = MekanismConfig::client().enable_player_sounds.get();
            if !enable_player_sounds {
                return;
            }
            let player_sounds_on = player_sounds_enabled(
                host.sound_source_scale(SoundSource::Master),
                host.sound_source_scale(SoundSource::Players),
            );
            let Some(position) = host
                .player(uuid)
                .and_then(|player| player.body(host)?.entity().position(host))
            else {
                return;
            };
            sounds.set_engine_loaded(true);
            let _handle = sounds.start_with_host(
                host,
                uuid,
                slot,
                position,
                enable_player_sounds,
                player_sounds_on,
            );
        } else {
            let _stopped = sounds.stop_and_clear_slot(host, uuid, slot);
        }
    }

    /// A received snapshot starts ONE looping [`mod_api::SoundRef`] for each newly active gear and
    /// stops ONLY the deactivated slot's [`mod_api::SoundRef`] without sending a local key update.
    pub fn receive(&self, host: &mut dyn ClientHost, data: PlayerData) {
        let previous = {
            let mut states = self.gear.write().unwrap_or_else(|e| e.into_inner());
            let previous = states
                .get(&data.uuid)
                .copied()
                .unwrap_or_else(|| Self::inactive(data.uuid));
            Self::store(&mut states, data);
            previous
        };
        for (gear, before, after) in [
            (
                GearType::Jetpack,
                previous.active_jetpack,
                data.active_jetpack,
            ),
            (
                GearType::ScubaMask,
                previous.active_scuba_mask,
                data.active_scuba_mask,
            ),
            (
                GearType::GravitationalModulator,
                previous.active_modulator,
                data.active_modulator,
            ),
        ] {
            if before != after {
                Self::sync_gear_sound_transition(host, data.uuid, gear, after);
            }
        }
    }

    pub fn set_jetpack_state(&self, uuid: u128, active: bool) -> bool {
        self.update(uuid, GearType::Jetpack, active).0
    }

    pub fn is_jetpack_on(&self, uuid: u128) -> bool {
        self.snapshot(uuid).active_jetpack
    }

    pub fn set_scuba_mask_state(&self, uuid: u128, active: bool) -> bool {
        self.update(uuid, GearType::ScubaMask, active).0
    }

    pub fn is_scuba_mask_on(&self, uuid: u128) -> bool {
        self.snapshot(uuid).active_scuba_mask
    }

    pub fn set_gravitational_modulation_state(&self, uuid: u128, active: bool) -> bool {
        self.update(uuid, GearType::GravitationalModulator, active)
            .0
    }

    pub fn is_gravitational_modulation_on(&self, uuid: u128) -> bool {
        self.snapshot(uuid).active_modulator
    }

    /// CommonPlayerTickHandler.java:82–97,110–111. Sneaking suppresses step assist.
    pub fn tick_gear(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let Some(body) = player.body(host) else {
            return;
        };
        let Some(living) = host.living(body.entity()) else {
            return;
        };
        let Some(sneaking) = body.entity().is_shift_key_down(host) else {
            return;
        };
        let mut boost = 0.0;
        if sneaking && living.is_gliding(host) == Some(true) {
            static ELYTRA: LazyLock<Identifier> =
                LazyLock::new(|| Identifier::parse("mekanism:elytra_unit").expect("module id"));
            let can_fly = living
                .with_equipment(host, EquipmentSlot::Chest, |view| {
                    let stack = view.project()?;
                    let container = Helper::global().container(host, &stack)?;
                    Some(container.has_enabled(&ELYTRA) && ElytraUnit::can_fly(&stack))
                })
                .flatten()
                == Some(true);
            self.update_elytra_flight(host, living, can_fly);
        } else if !sneaking {
            // `CommonPlayerTickHandler.java:83-87`: `player.getItemBySlot(EquipmentSlot.FEET)` is
            // the empty stack for bare feet, and an empty stack gives no step assist.
            // `with_equipment` answers `None` for an empty slot exactly as for an unavailable or
            // stale entity, with no error side. The entity answered `is_shift_key_down` above, so
            // it is readable and `None` here is the empty slot.
            boost = living
                .with_equipment(host, EquipmentSlot::Feet, |view| {
                    view.project()
                        .map_or(0.0, |stack| Self::step_boost(host, &stack))
                })
                .unwrap_or(0.0);
        }
        self.update_step_assist(host, living, boost);
    }

    fn step_boost(host: &dyn Host, stack: &ItemStack) -> f32 {
        static HYDRAULIC: LazyLock<Identifier> = LazyLock::new(|| {
            Identifier::parse("mekanism:hydraulic_propulsion_unit").expect("module id")
        });
        if let Some(modules) = Helper::global().container(host, stack)
            && let Some(module) =
                mekanism_gear::interfaces::enabled_module(Some(&modules), &HYDRAULIC)
        {
            // CommonPlayerTickHandler.java:88–97 reads the installed instance, then checks
            // free runners when the module supplies no boost.
            if let Some(hydraulic) = module
                .custom()
                .as_any()
                .downcast_ref::<HydraulicPropulsionUnit>()
            {
                return hydraulic.step_height();
            }
            log::error!(
                "unexpected step-assist behaviour for {}",
                module.data().id()
            );
        }
        if matches!(
            stack.item().id(host),
            Some("mekanism:free_runners" | "mekanism:free_runners_armored")
        ) && FreeRunners::PLAIN
            .free_runner_mode(stack)
            .provides_step_boost()
        {
            return 0.5;
        }
        0.0
    }

    /// Applies or removes the transient `mekanism:step_assist` modifier on `minecraft:step_height`
    /// (`PlayerState#updateStepAssist`).
    pub fn update_step_assist(
        &self,
        host: &mut dyn ServerHost,
        living: LivingRef,
        step_boost: f32,
    ) {
        static MODIFIER_ID: LazyLock<Identifier> = LazyLock::new(|| {
            Identifier::parse(STEP_ASSIST_MODIFIER_ID).expect("valid modifier id")
        });
        let mut existing_amount: Option<f64> = None;
        if let Err(error) =
            living.visit_attribute_modifiers(host, STEP_HEIGHT_ATTRIBUTE, &mut |view| {
                if view.id == STEP_ASSIST_MODIFIER_ID {
                    existing_amount = Some(view.amount);
                    ControlFlow::Break(())
                } else {
                    ControlFlow::Continue(())
                }
            })
        {
            log::debug!("Could not read step height for {living:?}: {error:?}");
            return;
        }
        let additional = f64::from(step_boost);
        if let Some(current) = existing_amount {
            if current == additional {
                return;
            }
            if !living.remove_attribute_modifier(host, STEP_HEIGHT_ATTRIBUTE, &MODIFIER_ID) {
                return;
            }
        }
        if additional > 0.0 {
            let modifier = AttributeModifier::new(
                MODIFIER_ID.clone(),
                additional,
                AttributeOperation::AddValue,
            );
            // A departed player or an unavailable attribute needs no further update this tick.
            living.add_attribute_modifier(
                host,
                STEP_HEIGHT_ATTRIBUTE,
                modifier,
                ModifierLifetime::Transient,
            );
        }
    }

    // ---------------------------------------------------
    // Elytra Unit holding shift to disengage flight check
    // ---------------------------------------------------

    /// Disengages MekaSuit Elytra Unit gliding while sneaking (`PlayerState#updateElytraFlight`).
    ///
    /// Note: NeoForge's `NeoForgeMod.GLIDING_FLIGHT` attribute is not yet present in Sunrise (see
    /// `docs/gaps/port-a7.md`); until then, package E15 calls `living.stop_gliding(host)` directly
    /// when `should_disable_elytra` is true.
    pub fn update_elytra_flight(
        &self,
        host: &mut dyn ServerHost,
        living: LivingRef,
        should_disable_elytra: bool,
    ) {
        if should_disable_elytra && living.is_gliding(host) == Some(true) {
            // A player who already landed has no flight left to stop.
            living.stop_gliding(host);
        }
    }
}

/// Live client wiring for Mekanism port package **P64**:
///
/// - **Player HUD** (`mekanism_render::hud::layers`): [`MekanismHudDataSource`],
///   [`register_gui_layers`], live `MekanismConfig::client()` HUD colours & P54 `SpecialColors`.
/// - **Armour models** (`mekanism_render::armor::layers`): [`MekanismArmorInspect`],
///   [`register_client_item_extensions`], [`register_entity_layers`],
///   [`register_render_state_modifiers`], [`standalone_models`], [`model_baking_completed`],
///   [`client_resources_reloaded`], [`render_arm`].
/// - **Key bindings & client tick** (`mekanism_client::{key, tick}`): [`register`],
///   [`client_tick_pre`], [`mouse_scrolling`], [`compute_fog_color`], [`render_fog`].
/// - **Gear sounds & lifecycle** (`mekanism_client::sound::handler`, [`PlayerState`]):
///   [`client_player_logging_in`], [`client_player_logging_out`], [`client_player_clone`],
///   [`client_level_unload`], [`on_remote_player_reset`].
///
/// Exact hook wiring call sites for `crates/mekanism/src/{lib,client,registration}.rs` are
/// documented under `## Coordinator` in `docs/gaps/port-p64.md`.
pub mod p64 {
    use super::PlayerState;
    use mekanism_api::gear::{HudColor, ModuleContainer};
    use mekanism_api::radiation::BASELINE_RADIATION;
    use mekanism_client::key::{
        HandModeFacts, KeyAction, KeyPollContext, MekanismKeyRuntime, register_key_mappings,
    };
    use mekanism_client::sound::handler::{TrackedPlayerAudio, player_sounds_enabled};
    use mekanism_client::sound::item::{FlamethrowerUse, Hand as SoundHand, PlayerItemState};
    use mekanism_client::tick::{
        ClientTickRuntime, JetpackUse, ScubaFacts, is_jetpack_in_use, is_scuba_mask_on,
    };
    use mekanism_config::MekanismConfig;
    use mekanism_gear::Helper;
    use mekanism_gear::item::mekasuit::MekaSuitPart;
    use mekanism_gear::item::mekatool::MekaTool;
    use mekanism_gear::mekasuit::{
        GravitationalModulatingUnit, JetpackUnit, VisionEnhancementUnit, hud_color_argb,
        stack_energy, stack_has_energy,
    };
    use mekanism_gear::shared::ColorModulationUnit;
    use mekanism_items::HudProvider;
    use mekanism_items::interfaces::jetpack::{JETPACK_MODE, JetpackMode};
    use mekanism_network::codec::{GearType, GuiType};
    use mekanism_network::to_server::gear::{
        ModeChange as ModeChangePacket, key_channel, mode_change_channel,
    };
    use mekanism_network::to_server::misc::{OpenGui, open_gui_channel, portable_teleport_channel};
    use mekanism_radiation::scale::RadiationScale;
    use mekanism_render::armor::ModuleSpec;
    use mekanism_render::armor::layers::{
        ArmorInspect, ArmorKeys, ArmorRenderState, NO_TINT_ARGB, bake_armor_models,
        refresh_standalone_armor_models,
        register_client_item_extensions as install_item_extensions,
        register_entity_layers as install_entity_layers,
        register_render_state_modifiers as install_render_state_modifiers,
        register_standalone_armor_models, render_mekasuit_arm,
    };
    use mekanism_render::hud::HudColours;
    use mekanism_render::hud::layers::{
        EnergyBarSnapshot, HudDataSource, HudLayersState, HudSnapshot, ModuleHudEntry,
        RadiationOverlaySnapshot, StatusOverlaySnapshot, register_gui_layers as install_gui_layers,
    };
    use mekanism_tools_gear::gear::scuba_tank;
    use mekanism_tools_gear::gear::special_armor::ChemicalArmor;
    use mekanism_tools_gear::{
        AtomicDisassembler, ElectricBow, FLAMETHROWER_ID, Flamethrower, FreeRunners, Jetpack,
        ScubaTank,
    };
    use mod_api::client::fog::{FogData, FogType};
    use mod_api::{
        BlockEntityDrawContext, ClientHost, ClientItemExtensionsRegistrar, EntityLayers, EntityRef,
        EntityRenderState, EquipmentSlot, GameMode, GuiLayerRegistrar, Hand, Host, Identifier,
        ItemKey, ItemStack, ItemStackView, LivingRef, MainHand, Pose, Registrar, RenderAssets,
        RenderStateModifiers, SoundSource, StandaloneModelsEvent, Text,
    };
    use std::collections::BTreeSet;
    use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

    const MEKASUIT_HELMET_ID: &str = "mekanism:mekasuit_helmet";
    const MEKASUIT_BODYARMOR_ID: &str = "mekanism:mekasuit_bodyarmor";
    const MEKASUIT_PANTS_ID: &str = "mekanism:mekasuit_pants";
    const MEKASUIT_BOOTS_ID: &str = "mekanism:mekasuit_boots";
    const MEKA_TOOL_ID: &str = "mekanism:meka_tool";
    const JETPACK_ID: &str = "mekanism:jetpack";
    const JETPACK_ARMORED_ID: &str = "mekanism:jetpack_armored";
    const SCUBA_MASK_ID: &str = "mekanism:scuba_mask";
    const SCUBA_TANK_ID: &str = "mekanism:scuba_tank";
    const FREE_RUNNERS_ID: &str = "mekanism:free_runners";
    const FREE_RUNNERS_ARMORED_ID: &str = "mekanism:free_runners_armored";
    const ATOMIC_DISASSEMBLER_ID: &str = "mekanism:atomic_disassembler";
    const ELECTRIC_BOW_ID: &str = "mekanism:electric_bow";

    const COLOR_MODULATION_ID: &str = "mekanism:color_modulation_unit";
    const JETPACK_UNIT_ID: &str = "mekanism:jetpack_unit";
    const GRAVITATIONAL_UNIT_ID: &str = "mekanism:gravitational_modulating_unit";
    const ELYTRA_UNIT_ID: &str = "mekanism:elytra_unit";
    const VISION_UNIT_ID: &str = "mekanism:vision_enhancement_unit";

    static HUD_LAYERS_STATE: LazyLock<Arc<HudLayersState>> =
        LazyLock::new(|| Arc::new(HudLayersState::default()));
    static ARMOR_RENDER_STATE: LazyLock<Arc<Mutex<ArmorRenderState>>> =
        LazyLock::new(|| Arc::new(Mutex::new(ArmorRenderState::new())));
    static KEY_RUNTIME: LazyLock<Mutex<MekanismKeyRuntime>> =
        LazyLock::new(|| Mutex::new(MekanismKeyRuntime::new()));
    static TICK_RUNTIME: LazyLock<Mutex<ClientTickRuntime>> =
        LazyLock::new(|| Mutex::new(ClientTickRuntime::new()));

    fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    /// Shared HUD layer state (`RadiationOverlay`, `MekanismStatusOverlay`, `HUDRenderer` jitter).
    pub fn hud_layers_state() -> &'static Arc<HudLayersState> {
        &HUD_LAYERS_STATE
    }

    /// Shared armour render state (resolved `ArmorKeys`, baked models, module specs).
    pub fn armor_render_state() -> &'static Arc<Mutex<ArmorRenderState>> {
        &ARMOR_RENDER_STATE
    }

    /// Shared edge-triggered key-binding runtime (`MekanismKeyHandler` + `MekanismClient.updateKey`).
    pub fn key_runtime() -> &'static Mutex<MekanismKeyRuntime> {
        &KEY_RUNTIME
    }

    /// Shared client tick runtime (vision enhancement fog, scroll incrementer, pending teleports).
    pub fn tick_runtime() -> &'static Mutex<ClientTickRuntime> {
        &TICK_RUNTIME
    }

    fn equipment_stack(
        host: &dyn Host,
        living: LivingRef,
        slot: EquipmentSlot,
    ) -> Option<ItemStack> {
        living
            .with_equipment(host, slot, |view| view.project())
            .flatten()
    }

    fn is_playing_mode(host: &dyn Host, player: mod_api::PlayerRef) -> bool {
        matches!(
            player.game_mode(host),
            Some(GameMode::Survival | GameMode::Adventure)
        )
    }

    fn is_spectator(host: &dyn Host, player: mod_api::PlayerRef) -> bool {
        player.game_mode(host) == Some(GameMode::Spectator)
    }

    fn client_runs_normally(host: &dyn ClientHost) -> bool {
        if host.is_paused() {
            return false;
        }
        host.tick_rate()
            .is_none_or(|rate| !rate.frozen || rate.frozen_ticks_to_run > 0)
    }

    fn module_id(raw: &'static str) -> Identifier {
        Identifier::parse(raw).expect("static Mekanism module id is valid")
    }

    /// Maps an `IHUDElement`'s resolved ARGB back to the semantic [`HudColor`] bucket against the
    /// live client HUD config (`MekanismConfig::client()`).
    fn classify_hud_color(argb: u32) -> HudColor {
        if argb == hud_color_argb(HudColor::Danger) {
            HudColor::Danger
        } else if argb == hud_color_argb(HudColor::Warning) {
            HudColor::Warning
        } else if argb == hud_color_argb(HudColor::Faded) {
            HudColor::Faded
        } else {
            HudColor::Regular
        }
    }

    fn is_mode_item_id(id: &str, slot: EquipmentSlot) -> bool {
        match id {
            JETPACK_ID | JETPACK_ARMORED_ID | SCUBA_TANK_ID => slot == EquipmentSlot::Chest,
            FREE_RUNNERS_ID | FREE_RUNNERS_ARMORED_ID => slot == EquipmentSlot::Feet,
            FLAMETHROWER_ID | ATOMIC_DISASSEMBLER_ID | ELECTRIC_BOW_ID | MEKA_TOOL_ID => {
                matches!(slot, EquipmentSlot::MainHand | EquipmentSlot::OffHand)
            }
            MEKASUIT_HELMET_ID => slot == EquipmentSlot::Head,
            MEKASUIT_BODYARMOR_ID => slot == EquipmentSlot::Chest,
            MEKASUIT_PANTS_ID => slot == EquipmentSlot::Legs,
            MEKASUIT_BOOTS_ID => slot == EquipmentSlot::Feet,
            _ => false,
        }
    }

    fn scroll_text_for_stack(host: &dyn Host, stack: &ItemStack) -> Option<Text> {
        let id = stack.item().id(host)?;
        let mut lines = Vec::new();
        match id {
            FLAMETHROWER_ID => {
                Flamethrower.add_hud_strings(&mut lines, stack, EquipmentSlot::MainHand);
            }
            ATOMIC_DISASSEMBLER_ID => {
                AtomicDisassembler.add_hud_strings(&mut lines, stack, EquipmentSlot::MainHand);
            }
            ELECTRIC_BOW_ID => {
                ElectricBow.add_hud_strings(&mut lines, stack, EquipmentSlot::MainHand);
            }
            JETPACK_ID => {
                Jetpack::PLAIN.add_hud_strings(&mut lines, stack, EquipmentSlot::Chest);
            }
            JETPACK_ARMORED_ID => {
                Jetpack::ARMORED.add_hud_strings(&mut lines, stack, EquipmentSlot::Chest);
            }
            SCUBA_TANK_ID => {
                ScubaTank.add_hud_strings(&mut lines, stack, EquipmentSlot::Chest);
            }
            FREE_RUNNERS_ID => {
                FreeRunners::PLAIN.add_hud_strings(&mut lines, stack, EquipmentSlot::Feet);
            }
            FREE_RUNNERS_ARMORED_ID => {
                FreeRunners::ARMORED.add_hud_strings(&mut lines, stack, EquipmentSlot::Feet);
            }
            _ => return None,
        }
        lines.into_iter().next()
    }

    fn collect_hud_strings_for_slot(
        host: &dyn Host,
        player: mod_api::PlayerRef,
        stack: &ItemStack,
        slot: EquipmentSlot,
    ) -> Vec<Text> {
        let mut lines = Vec::new();
        let Some(id) = stack.item().id(host) else {
            return lines;
        };
        match id {
            JETPACK_ID => Jetpack::PLAIN.add_hud_strings(&mut lines, stack, slot),
            JETPACK_ARMORED_ID => Jetpack::ARMORED.add_hud_strings(&mut lines, stack, slot),
            SCUBA_TANK_ID => ScubaTank.add_hud_strings(&mut lines, stack, slot),
            FREE_RUNNERS_ID => FreeRunners::PLAIN.add_hud_strings(&mut lines, stack, slot),
            FREE_RUNNERS_ARMORED_ID => {
                FreeRunners::ARMORED.add_hud_strings(&mut lines, stack, slot)
            }
            FLAMETHROWER_ID => Flamethrower.add_hud_strings(&mut lines, stack, slot),
            ATOMIC_DISASSEMBLER_ID => AtomicDisassembler.add_hud_strings(&mut lines, stack, slot),
            ELECTRIC_BOW_ID => ElectricBow.add_hud_strings(&mut lines, stack, slot),
            MEKASUIT_HELMET_ID
            | MEKASUIT_BODYARMOR_ID
            | MEKASUIT_PANTS_ID
            | MEKASUIT_BOOTS_ID
            | MEKA_TOOL_ID => {
                let container = Helper::global().container_unchecked(host, stack);
                lines.extend(container.hud_strings(host, player, stack));
            }
            _ => {}
        }
        lines
    }

    /// Live [`HudDataSource`] bridging Sunrise's registered HUD layers to `MekanismConfig`,
    /// P54's live reloadable `SpecialColors`, `mekanism-gear`, `mekanism-tools-gear`, and
    /// `mekanism-radiation`.
    #[derive(Clone, Copy, Debug, Default)]
    pub struct MekanismHudDataSource;

    impl HudDataSource for MekanismHudDataSource {
        fn radiation_overlay(&self, host: &dyn ClientHost) -> Option<RadiationOverlaySnapshot> {
            let player = host.local_player()?;
            let radiation_enabled = MekanismConfig::general().radiation_enabled.get();
            let playing_mode = is_playing_mode(host, player);
            let env = mekanism_radiation::client::reading();
            // RadiationOverlay uses the player's dose severity (environmental reading fallback
            // when no player-dose attachment is mirrored on the client).
            let dose = env.radiation().max(BASELINE_RADIATION);
            Some(RadiationOverlaySnapshot {
                radiation_enabled,
                playing_mode,
                scaled_dose_severity: RadiationScale::scaled_dose_severity(dose),
                baseline_radiation: BASELINE_RADIATION,
            })
        }

        fn energy_bar(&self, host: &dyn ClientHost) -> Option<EnergyBarSnapshot> {
            let player = host.local_player()?;
            let living = host.living(player.body(host)?.entity())?;
            let enabled = MekanismConfig::client()
                .hud_render_meka_suit_energy_bar
                .get();
            let can_hurt_player = is_playing_mode(host, player);
            let mut stored: i64 = 0;
            let mut capacity: i64 = 0;
            for slot in [
                EquipmentSlot::Head,
                EquipmentSlot::Chest,
                EquipmentSlot::Legs,
                EquipmentSlot::Feet,
            ] {
                let Some(stack) = equipment_stack(host, living, slot) else {
                    continue;
                };
                let Some(id) = stack.item().id(host) else {
                    continue;
                };
                let Some(piece) = MekaSuitPart::from_id(id) else {
                    continue;
                };
                let energy_units = MekaSuitPart::installed_energy_units(host, &stack);
                stored = stored.saturating_add(stack_energy(&stack).max(0));
                capacity = capacity.saturating_add(piece.energy_capacity(energy_units).max(0));
            }
            Some(EnergyBarSnapshot {
                can_hurt_player,
                enabled,
                stored,
                capacity,
            })
        }

        fn status_overlay(&self, host: &dyn ClientHost) -> Option<StatusOverlaySnapshot> {
            let player = host.local_player()?;
            let living = host.living(player.body(host)?.entity())?;
            let eligible = !is_spectator(host, player);
            let can_hurt_player = is_playing_mode(host, player);
            let scroll_text = equipment_stack(host, living, EquipmentSlot::MainHand)
                .and_then(|stack| scroll_text_for_stack(host, &stack));
            Some(StatusOverlaySnapshot {
                eligible,
                can_hurt_player,
                overlay_message_visible: false,
                scroll_text,
            })
        }

        fn mekanism_hud(&self, host: &dyn ClientHost) -> Option<HudSnapshot> {
            let player = host.local_player()?;
            let entity = player.body(host)?.entity();
            let living = host.living(entity)?;
            let cfg = MekanismConfig::client();
            let visible = !is_spectator(host, player) && cfg.enable_hud.get();

            // Read live reloadable SpecialColors (P54) alongside live client HUD colour config.
            let _special_colors = crate::client::special_colors();
            let hud_opacity = cfg.hud_opacity.get();
            let hud_colours = HudColours::from_config(
                cfg.hud_color.get(),
                cfg.hud_warning_color.get(),
                cfg.hud_danger_color.get(),
                hud_opacity,
            );

            // `MekanismHUD.EQUIPMENT_ORDER`: OffHand, MainHand, Head, Chest, Legs, Feet.
            let mut text_groups = Vec::new();
            for slot in [
                EquipmentSlot::OffHand,
                EquipmentSlot::MainHand,
                EquipmentSlot::Head,
                EquipmentSlot::Chest,
                EquipmentSlot::Legs,
                EquipmentSlot::Feet,
            ] {
                if let Some(stack) = equipment_stack(host, living, slot) {
                    let group = collect_hud_strings_for_slot(host, player, &stack, slot);
                    if !group.is_empty() {
                        text_groups.push(group);
                    }
                }
            }

            let mekasuit_helmet_worn = equipment_stack(host, living, EquipmentSlot::Head)
                .and_then(|stack| stack.item().id(host).map(str::to_owned))
                .is_some_and(|id| id == MEKASUIT_HELMET_ID);

            // `HUDRenderer.EQUIPMENT_ORDER`: Head, Chest, Legs, Feet, MainHand, OffHand.
            let mut energy_icons = Vec::new();
            let mut module_elements = Vec::new();
            if mekasuit_helmet_worn {
                let armor_slots = [
                    (0usize, EquipmentSlot::Head),
                    (1, EquipmentSlot::Chest),
                    (2, EquipmentSlot::Legs),
                    (3, EquipmentSlot::Feet),
                ];
                for (icon_index, slot) in armor_slots {
                    let Some(stack) = equipment_stack(host, living, slot) else {
                        continue;
                    };
                    let Some(id) = stack.item().id(host) else {
                        continue;
                    };
                    if let Some(piece) = MekaSuitPart::from_id(id) {
                        let energy_units = MekaSuitPart::installed_energy_units(host, &stack);
                        let cap = piece.energy_capacity(energy_units);
                        let ratio = if cap > 0 {
                            (stack_energy(&stack).max(0) as f64 / cap as f64).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        energy_icons.push((icon_index, ratio));
                        let container = Helper::global().container_unchecked(host, &stack);
                        for elem in container.hud_elements(host, player, &stack) {
                            module_elements.push(ModuleHudEntry {
                                icon: elem.icon().as_str().to_owned(),
                                text: elem.text().clone(),
                                color: classify_hud_color(elem.color()),
                            });
                        }
                    }
                }

                for (icon_index, slot) in [
                    (4usize, EquipmentSlot::MainHand),
                    (5, EquipmentSlot::OffHand),
                ] {
                    let Some(stack) = equipment_stack(host, living, slot) else {
                        continue;
                    };
                    let Some(id) = stack.item().id(host) else {
                        continue;
                    };
                    if id == MEKA_TOOL_ID {
                        let energy_units = MekaSuitPart::installed_energy_units(host, &stack);
                        let cap = MekaTool::energy_capacity(energy_units);
                        let ratio = if cap > 0 {
                            (stack_energy(&stack).max(0) as f64 / cap as f64).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        energy_icons.push((icon_index, ratio));
                        let container = Helper::global().container_unchecked(host, &stack);
                        for elem in container.hud_elements(host, player, &stack) {
                            module_elements.push(ModuleHudEntry {
                                icon: elem.icon().as_str().to_owned(),
                                text: elem.text().clone(),
                                color: classify_hud_color(elem.color()),
                            });
                        }
                    }
                }
            }

            let [head_yaw, pitch] = entity.rotation(host).unwrap_or([0.0, 0.0]);
            let game_time = host.clock().map_or(0, |clock| clock.game_time);
            let runs_normally = client_runs_normally(host);

            Some(HudSnapshot {
                visible,
                hud_scale: cfg.hud_scale.get(),
                reverse_hud: cfg.reverse_hud.get(),
                text_groups,
                mekasuit_helmet_worn,
                hud_opacity,
                hud_jitter: cfg.hud_jitter.get(),
                hud_colours,
                energy_icons,
                module_elements,
                subtitles_width: 0.0,
                head_yaw,
                pitch,
                game_time,
                runs_normally,
            })
        }
    }

    /// Live [`ArmorInspect`] reading `ColorModulationUnit`, active MekaSuit module specs, and
    /// held Meka-Tools from `mekanism-gear`.
    #[derive(Clone, Copy, Debug, Default)]
    pub struct MekanismArmorInspect;

    impl MekanismArmorInspect {
        fn color_from_stack(host: &dyn ClientHost, stack: &ItemStack) -> u32 {
            let color_id = module_id(COLOR_MODULATION_ID);
            let container = Helper::global().container_unchecked(host, stack);
            let Some(module) = container.get_if_enabled(&color_id) else {
                return NO_TINT_ARGB;
            };
            if let Some(unit) = module.custom_as::<ColorModulationUnit>() {
                return unit.color;
            }
            NO_TINT_ARGB
        }
    }

    impl ArmorInspect for MekanismArmorInspect {
        fn mekasuit_argb(&self, host: &dyn ClientHost, stack: &ItemStack) -> u32 {
            Self::color_from_stack(host, stack)
        }

        fn mekasuit_view_argb(&self, host: &dyn ClientHost, stack: &ItemStackView<'_>) -> u32 {
            let Some(owned) = stack.project() else {
                return NO_TINT_ARGB;
            };
            Self::color_from_stack(host, &owned)
        }

        fn module_spec_active(
            &self,
            host: &dyn ClientHost,
            _entity: Option<EntityRef>,
            state: &EntityRenderState,
            stack: &ItemStack,
            spec: &ModuleSpec,
        ) -> Option<bool> {
            let container = Helper::global().container_unchecked(host, stack);
            let _enabled = container.get_if_enabled(&spec.module)?;
            if spec.module.as_str() == ELYTRA_UNIT_ID {
                let gliding = state
                    .living
                    .is_some_and(|living| living.pose == Pose::FallFlying);
                Some(gliding)
            } else {
                Some(true)
            }
        }

        fn held_meka_tools(
            &self,
            host: &dyn ClientHost,
            entity: Option<EntityRef>,
            meka_tool: ItemKey,
        ) -> (bool, bool) {
            let Some(entity) = entity else {
                return (false, false);
            };
            let Some(living) = host.living(entity) else {
                return (false, false);
            };
            let main_has = equipment_stack(host, living, EquipmentSlot::MainHand)
                .is_some_and(|s| s.item() == meka_tool);
            let off_has = equipment_stack(host, living, EquipmentSlot::OffHand)
                .is_some_and(|s| s.item() == meka_tool);
            let main_arm = entity.main_arm(host).unwrap_or(MainHand::Right);
            match main_arm {
                MainHand::Left => (main_has, off_has),
                _ => (off_has, main_has),
            }
        }
    }

    // -----------------------------------------------------------------------
    // Exported hook installers (see `## Coordinator` in docs/gaps/port-p64.md)
    // -----------------------------------------------------------------------

    /// `Hooks::register`: registers all 10 Mekanism key mappings and resolves [`ArmorKeys`].
    pub fn register(registrar: &mut dyn Registrar) {
        register_key_mappings(registrar);
        let keys = ArmorKeys::request(registrar);
        ArmorRenderState::lock(armor_render_state()).keys = Some(keys);
    }

    /// `Hooks::register_gui_layers`: registers Mekanism's four HUD layers with live data source.
    pub fn register_gui_layers(layers: &mut dyn GuiLayerRegistrar) -> bool {
        install_gui_layers(
            layers,
            Arc::new(MekanismHudDataSource),
            Arc::clone(hud_layers_state()),
        )
    }

    /// `Hooks::register_client_item_extensions`: registers extensions for MekaSuit, Jetpack,
    /// Scuba Mask/Tank, Free Runners, and Hazmat armour.
    pub fn register_client_item_extensions(
        extensions: &mut dyn ClientItemExtensionsRegistrar,
    ) -> Result<(), String> {
        install_item_extensions(
            Arc::clone(armor_render_state()),
            Arc::new(MekanismArmorInspect),
            extensions,
        )
    }

    /// `Hooks::register_entity_layers`: attaches `MekanismArmorLayer` to player models and
    /// humanoid armour-bearing living entities.
    pub fn register_entity_layers(layers: &mut dyn EntityLayers) -> Result<usize, String> {
        install_entity_layers(Arc::clone(armor_render_state()), layers)
    }

    /// `Hooks::register_render_state_modifiers`: attaches `MekaSuitRenderStateModifier` to player
    /// models and humanoid armour entities.
    pub fn register_render_state_modifiers(
        modifiers: &mut dyn RenderStateModifiers,
    ) -> Result<usize, String> {
        install_render_state_modifiers(
            Arc::clone(armor_render_state()),
            Arc::new(MekanismArmorInspect),
            modifiers,
            &[
                "minecraft:armor_stand",
                "minecraft:zombie",
                "minecraft:skeleton",
                "minecraft:piglin",
            ],
        )
    }

    /// `Hooks::standalone_models`: registers the four Free Runner standalone leg models.
    pub fn standalone_models(event: &mut StandaloneModelsEvent<'_>) {
        register_standalone_armor_models(event);
    }

    /// `Hooks::model_baking_completed`: bakes humanoid armour trees and resolves Free Runner models.
    pub fn model_baking_completed(host: &dyn ClientHost) -> bool {
        bake_armor_models(armor_render_state(), host)
    }

    /// `Hooks::client_resources_reloaded`: refreshes standalone Free Runner model handles.
    pub fn client_resources_reloaded(assets: &dyn RenderAssets) {
        refresh_standalone_armor_models(armor_render_state(), assets);
    }

    /// `Hooks::render_arm`: draws the first-person MekaSuit arm and cancels vanilla's bare arm.
    pub fn render_arm(
        host: &dyn ClientHost,
        _player: u128,
        left: bool,
        draw: &mut dyn BlockEntityDrawContext,
        canceled: &mut bool,
    ) -> bool {
        let chest = host
            .local_player()
            .and_then(|p| host.living(p.body(host)?.entity()))
            .and_then(|living| equipment_stack(host, living, EquipmentSlot::Chest));
        render_mekasuit_arm(
            host,
            armor_render_state(),
            chest.as_ref(),
            &MekanismArmorInspect,
            left,
            draw,
            canceled,
        )
    }

    fn inspect_flamethrower(
        host: &dyn ClientHost,
        living: LivingRef,
        is_local: bool,
    ) -> FlamethrowerUse {
        let main_stack = equipment_stack(host, living, EquipmentSlot::MainHand);
        let off_stack = equipment_stack(host, living, EquipmentSlot::OffHand);
        let is_fuelled_ft = |stack: Option<&ItemStack>| {
            stack.is_some_and(|s| {
                s.item().id(host) == Some(FLAMETHROWER_ID) && ChemicalArmor::stored(s) > 0
            })
        };
        let (using_item, used_hand) = if is_local {
            match host.local_item_use() {
                Some(use_info) => (
                    true,
                    match use_info.hand {
                        Hand::Main => SoundHand::MainHand,
                        Hand::Off => SoundHand::OffHand,
                    },
                ),
                None => match living.used_item_hand(host) {
                    Some(Hand::Main) => (true, SoundHand::MainHand),
                    Some(Hand::Off) => (true, SoundHand::OffHand),
                    None => (false, SoundHand::MainHand),
                },
            }
        } else {
            match living.used_item_hand(host) {
                Some(Hand::Main) => (true, SoundHand::MainHand),
                Some(Hand::Off) => (true, SoundHand::OffHand),
                None => (false, SoundHand::MainHand),
            }
        };
        let used_stack = match used_hand {
            SoundHand::MainHand => main_stack.as_ref(),
            SoundHand::OffHand => off_stack.as_ref(),
        };
        FlamethrowerUse {
            using_item,
            used_hand,
            used_hand_is_flamethrower: is_fuelled_ft(used_stack),
            main_is_idle_flamethrower: is_fuelled_ft(main_stack.as_ref()),
            off_is_idle_flamethrower: is_fuelled_ft(off_stack.as_ref()),
        }
    }

    /// `Hooks::client_tick_pre`: edge-triggered key bindings, local gear state detection &
    /// `PacketGearStateUpdate`, multi-player gear `SoundRef` ticking, vision enhancement flag,
    /// and pending portable teleports.
    ///
    /// Preserves P59's `crate::dose::client_tick_pre` Geiger sound ticking without double-ticking.
    pub fn client_tick_pre(host: &mut dyn ClientHost) {
        if host.is_paused() {
            return;
        }
        let Some(local_player) = host.local_player() else {
            return;
        };
        let Some(body) = local_player.body(host) else {
            return;
        };
        let Some(living) = host.living(body.entity()) else {
            return;
        };
        let local_uuid = local_player.uuid();
        let spectator = is_spectator(host, local_player);
        let screen_open = !host.playing();
        let runs_normally = client_runs_normally(host);

        // 1. Poll edge-triggered key bindings and dispatch packets/actions ONCE per press.
        let main_stack = equipment_stack(host, living, EquipmentSlot::MainHand);
        let off_stack = equipment_stack(host, living, EquipmentSlot::OffHand);
        let head_stack = equipment_stack(host, living, EquipmentSlot::Head);
        let chest_stack = equipment_stack(host, living, EquipmentSlot::Chest);
        let legs_stack = equipment_stack(host, living, EquipmentSlot::Legs);
        let feet_stack = equipment_stack(host, living, EquipmentSlot::Feet);

        let main_is_mode = main_stack
            .as_ref()
            .and_then(|s| s.item().id(host))
            .is_some_and(|id| is_mode_item_id(id, EquipmentSlot::MainHand));
        let off_is_mode = off_stack
            .as_ref()
            .and_then(|s| s.item().id(host))
            .is_some_and(|id| is_mode_item_id(id, EquipmentSlot::OffHand));
        let armor_mode_items = [
            head_stack
                .as_ref()
                .and_then(|s| s.item().id(host))
                .is_some_and(|id| is_mode_item_id(id, EquipmentSlot::Head)),
            chest_stack
                .as_ref()
                .and_then(|s| s.item().id(host))
                .is_some_and(|id| is_mode_item_id(id, EquipmentSlot::Chest)),
            legs_stack
                .as_ref()
                .and_then(|s| s.item().id(host))
                .is_some_and(|id| is_mode_item_id(id, EquipmentSlot::Legs)),
            feet_stack
                .as_ref()
                .and_then(|s| s.item().id(host))
                .is_some_and(|id| is_mode_item_id(id, EquipmentSlot::Feet)),
        ];
        let shift_down = body.entity().is_shift_key_down(host).unwrap_or(false);

        let poll_out = lock(key_runtime()).poll_host(
            host,
            KeyPollContext {
                player_uuid: local_uuid,
                shift_down,
                hand_mode: HandModeFacts {
                    main_non_radial_mode_item: main_is_mode,
                    main_mode_item: main_is_mode,
                    off_non_radial_mode_item: off_is_mode,
                },
                armor_mode_items,
            },
        );

        for packet in poll_out.key_packets {
            if let Some(channel) = key_channel()
                && let Err(error) = channel.send(host, &packet)
            {
                log::error!("mekanism: sending PacketKey({packet:?}): {error:?}");
            }
        }
        for action in poll_out.actions {
            match action {
                KeyAction::ModeChange { slot, shift } => {
                    let packet = ModeChangePacket {
                        slot,
                        shift: if shift { -1 } else { 1 },
                        display_change_message: true,
                    };
                    if let Some(channel) = mode_change_channel()
                        && let Err(error) = channel.send(host, &packet)
                    {
                        log::error!("mekanism: sending PacketModeChange({packet:?}): {error:?}");
                    }
                    if slot == EquipmentSlot::MainHand {
                        hud_layers_state().set_status_timer();
                    }
                }
                KeyAction::OpenModuleTweaker => {
                    let packet = OpenGui {
                        gui_type: GuiType::ModuleTweaker,
                    };
                    if let Some(channel) = open_gui_channel()
                        && let Err(error) = channel.send(host, &packet)
                    {
                        log::error!("mekanism: sending PacketOpenGui(ModuleTweaker): {error:?}");
                    }
                }
                KeyAction::ToggleHud => {
                    let enable_hud = &MekanismConfig::client().enable_hud;
                    enable_hud.set(!enable_hud.get());
                }
                KeyAction::Boost(_) | KeyAction::None => {}
            }
        }

        // 2. Evaluate local jetpack, scuba mask, gravitational modulator, and vision enhancement.
        let on_ground_or_sleeping =
            body.entity().on_ground(host) == Some(true) || living.is_sleeping(host) == Some(true);
        let jetpack_active = match chest_stack.as_ref() {
            Some(chest) => match chest.item().id(host) {
                Some(JETPACK_ID | JETPACK_ARMORED_ID) => {
                    let mode = chest.get(&JETPACK_MODE).unwrap_or(JetpackMode::Normal);
                    let has_fuel = ChemicalArmor::stored(chest) > 0;
                    is_jetpack_in_use(JetpackUse {
                        present: true,
                        empty: !has_fuel,
                        spectator,
                        mode,
                        gui_open: screen_open,
                        ascending: poll_out.ascending,
                        descending: poll_out.descending,
                        on_ground_or_sleeping,
                    })
                }
                Some(MEKASUIT_BODYARMOR_ID) => {
                    let container = Helper::global().container_unchecked(host, chest);
                    let jp_id = module_id(JETPACK_UNIT_ID);
                    let mode = container
                        .get_if_enabled(&jp_id)
                        .and_then(|m| m.custom_as::<JetpackUnit>())
                        .map_or(JetpackMode::Disabled, |u| u.mode.item_mode());
                    let has_fuel = ChemicalArmor::stored(chest) > 0;
                    is_jetpack_in_use(JetpackUse {
                        present: mode != JetpackMode::Disabled,
                        empty: !has_fuel,
                        spectator,
                        mode,
                        gui_open: screen_open,
                        ascending: poll_out.ascending,
                        descending: poll_out.descending,
                        on_ground_or_sleeping,
                    })
                }
                _ => false,
            },
            None => false,
        };

        let scuba_active = !spectator
            && is_scuba_mask_on(ScubaFacts {
                mask_equipped: head_stack.as_ref().and_then(|s| s.item().id(host))
                    == Some(SCUBA_MASK_ID),
                tank_equipped: chest_stack.as_ref().and_then(|s| s.item().id(host))
                    == Some(SCUBA_TANK_ID),
                tank_has_chemical: chest_stack
                    .as_ref()
                    .is_some_and(|s| ChemicalArmor::stored(s) > 0),
                tank_mode_on: chest_stack
                    .as_ref()
                    .is_some_and(|s| scuba_tank::mode_of(&ItemStackView::from_stack(s))),
            });

        let abilities_flying = local_player
            .abilities(host)
            .is_some_and(|abilities| abilities.flying);
        let grav_active = !spectator
            && abilities_flying
            && chest_stack.as_ref().is_some_and(|chest| {
                if chest.item().id(host) != Some(MEKASUIT_BODYARMOR_ID) {
                    return false;
                }
                let container = Helper::global().container_unchecked(host, chest);
                let grav_id = module_id(GRAVITATIONAL_UNIT_ID);
                let usage = GravitationalModulatingUnit::energy_usage().max(0) as u32;
                container.has_enabled(&grav_id) && stack_has_energy(chest, usage)
            });

        let state = PlayerState::client();
        state.set_gear_state_client(host, local_uuid, GearType::Jetpack, jetpack_active, true);
        state.set_gear_state_client(host, local_uuid, GearType::ScubaMask, scuba_active, true);
        state.set_gear_state_client(
            host,
            local_uuid,
            GearType::GravitationalModulator,
            grav_active,
            true,
        );

        let vision_on = !spectator
            && head_stack.as_ref().is_some_and(|head| {
                if head.item().id(host) != Some(MEKASUIT_HELMET_ID) {
                    return false;
                }
                let container = Helper::global().container_unchecked(host, head);
                let vision_id = module_id(VISION_UNIT_ID);
                let usage = VisionEnhancementUnit::energy_usage().max(0) as u32;
                container.has_enabled(&vision_id) && stack_has_energy(head, usage)
            });
        // Client-side MobEffectInstance write is server-only in Sunrise (see docs/gaps/port-p64.md);
        // `ClientTickRuntime` still tracks `vision_enhancement` for `compute_fog_color` / `render_fog`.
        let _night_vision_step = lock(tick_runtime()).update_vision_enhancement(vision_on, None);

        // 3. Tick local + remote player gear SoundRef loops (`SoundHandler`).
        let mut uuids = BTreeSet::new();
        uuids.insert(local_uuid);
        for (uuid, _) in state.tracked_players() {
            uuids.insert(uuid);
        }
        let mut tracked_audio = Vec::with_capacity(uuids.len());
        for uuid in uuids {
            let Some(player) = host.player(uuid) else {
                continue;
            };
            let Some(body) = player.body(host) else {
                continue;
            };
            let Some(pos) = body.entity().position(host) else {
                continue;
            };
            let alive = body.entity().is_alive(host).unwrap_or(true);
            let data = state.snapshot(uuid);
            let flamethrower = host
                .living(body.entity())
                .map(|liv| inspect_flamethrower(host, liv, uuid == local_uuid))
                .unwrap_or(FlamethrowerUse {
                    using_item: false,
                    used_hand: SoundHand::MainHand,
                    used_hand_is_flamethrower: false,
                    main_is_idle_flamethrower: false,
                    off_is_idle_flamethrower: false,
                });
            tracked_audio.push(TrackedPlayerAudio {
                uuid,
                position: pos,
                alive,
                silent: false,
                item_state: PlayerItemState {
                    jetpack_on: data.active_jetpack,
                    scuba_mask_on: data.active_scuba_mask,
                    gravitational_modulation_on: data.active_modulator,
                },
                flamethrower,
            });
        }

        let cfg = MekanismConfig::client();
        let enable_player_sounds = cfg.enable_player_sounds.get();
        let base_sound_volume = cfg.base_sound_volume.get();
        let player_sounds_on = player_sounds_enabled(
            host.sound_source_scale(SoundSource::Master),
            host.sound_source_scale(SoundSource::Players),
        );
        {
            let mut sounds = lock(crate::client::sounds());
            sounds.set_engine_loaded(true);
            sounds.tick_gear_sounds(
                host,
                &tracked_audio,
                runs_normally,
                enable_player_sounds,
                base_sound_volume,
                player_sounds_on,
            );
        }

        // 4. Advance pending portable teleports.
        if let Some(clock) = host.clock() {
            let (ready, _waiting) = lock(tick_runtime()).tick_portable_teleports(clock.game_time);
            for packet in ready {
                if let Some(channel) = portable_teleport_channel()
                    && let Err(error) = channel.send(host, &packet)
                {
                    log::error!("mekanism: sending PortableTeleport: {error:?}");
                }
            }
        }
    }

    /// `Hooks::mouse_scrolling`: steps the main-hand mode item while sneaking and cancels
    /// vanilla hotbar scrolling when `allowModeScroll` is enabled.
    pub fn mouse_scrolling(host: &mut dyn ClientHost, scroll: [f64; 2], canceled: &mut bool) {
        let Some(player) = host.local_player() else {
            return;
        };
        let Some(body) = player.body(host) else {
            return;
        };
        let Some(living) = host.living(body.entity()) else {
            return;
        };
        let allow_scroll = MekanismConfig::client().allow_mode_scroll.get();
        let sneaking =
            body.entity().is_shift_key_down(host).unwrap_or(false) || host.modifiers().shift();
        let main_is_mode = equipment_stack(host, living, EquipmentSlot::MainHand)
            .and_then(|s| s.item().id(host))
            .is_some_and(|id| is_mode_item_id(id, EquipmentSlot::MainHand));
        let change = lock(tick_runtime()).handle_mouse_scrolling(
            scroll[1],
            i64::from(host.gui_ticks()),
            allow_scroll,
            sneaking,
            main_is_mode,
        );
        if change.cancelled {
            *canceled = true;
        }
        if change.shift != 0 {
            let packet = ModeChangePacket {
                slot: EquipmentSlot::MainHand,
                shift: change.shift,
                display_change_message: true,
            };
            if let Some(channel) = mode_change_channel()
                && let Err(error) = channel.send(host, &packet)
            {
                log::error!("mekanism: sending scroll PacketModeChange: {error:?}");
            }
        }
        if change.show_overlay {
            hud_layers_state().set_status_timer();
        }
    }

    /// `Hooks::compute_fog_color`: blends fog RGB towards green while Vision Enhancement is on.
    pub fn compute_fog_color(rgb: &mut [f32; 3]) -> bool {
        lock(tick_runtime()).apply_compute_fog_color(rgb)
    }

    /// `Hooks::render_fog`: pushes fog planes out while Vision Enhancement is on.
    pub fn render_fog(host: &dyn ClientHost, fog_type: FogType, fog: &mut FogData) -> bool {
        let installed = host
            .local_player()
            .and_then(|p| host.living(p.body(host)?.entity()))
            .and_then(|living| equipment_stack(host, living, EquipmentSlot::Head))
            .filter(|head| head.item().id(host) == Some(MEKASUIT_HELMET_ID))
            .and_then(|head| {
                let container = Helper::global().container_unchecked(host, &head);
                let vision_id = module_id(VISION_UNIT_ID);
                container
                    .get_if_enabled(&vision_id)
                    .map(|m| m.installed_count() as i32)
            })
            .unwrap_or(1);
        lock(tick_runtime()).apply_render_fog(fog_type, fog, installed, 4)
    }

    /// `Hooks::client_player_logging_in`: marks client session joined and sound engine loaded.
    pub fn client_player_logging_in(host: &dyn ClientHost) {
        let _joined = lock(key_runtime()).session_mut().join();
        lock(crate::client::sounds()).set_engine_loaded(true);
        if let Some(level) = host.local_player().and_then(|p| p.level(host)) {
            PlayerState::client().init(level.dimension_id(), true);
        }
    }

    /// `Hooks::client_player_logging_out`: stops every live gear AND Geiger `SoundRef`, clears
    /// client `PlayerState`, resets key bindings, tick state, HUD timers, and client radiation.
    pub fn client_player_logging_out(host: &dyn ClientHost) -> usize {
        client_player_logging_out_in(crate::client::sounds(), PlayerState::client(), host, true)
    }

    /// Implementation of [`client_player_logging_out`] operating on explicit `sounds` and `state`
    /// instances, allowing isolated parallel tests without racing unrelated global-registry tests.
    pub fn client_player_logging_out_in(
        sounds: &Mutex<mekanism_client::sound::handler::PlayerSounds>,
        state: &PlayerState,
        host: &dyn ClientHost,
        reset_radiation: bool,
    ) -> usize {
        let stopped = lock(sounds).stop_and_clear_everything(host);
        state.clear(false);
        {
            let mut keys = lock(key_runtime());
            let _left = keys.session_mut().leave();
            keys.reset();
        }
        lock(tick_runtime()).reset();
        hud_layers_state().reset_all();
        if reset_radiation {
            mekanism_radiation::client::reset();
        }
        stopped
    }

    /// `Hooks::client_player_clone`: resets dimension-scoped player state and sounds when the
    /// player changed dimensions.
    pub fn client_player_clone(host: &dyn ClientHost, dimension_changed: bool) -> usize {
        if !dimension_changed {
            return 0;
        }
        let mut stopped = PlayerState::client().clear_with_host(host);
        stopped += lock(crate::client::sounds()).stop_and_clear_clicks(host);
        hud_layers_state().reset_all();
        mekanism_radiation::client::reset();
        stopped
    }

    /// `Hooks::client_level_unload`: clears client gear states, live sound loops, and tick state.
    pub fn client_level_unload(host: &dyn ClientHost) -> usize {
        let stopped = lock(crate::client::sounds()).stop_and_clear_everything(host);
        PlayerState::client().clear(false);
        lock(tick_runtime()).reset();
        hud_layers_state().reset_all();
        mekanism_radiation::client::reset();
        stopped
    }

    /// Handles `PacketResetPlayerClient`: stops ONLY `uuid`'s sound loops and clears ONLY `uuid`'s
    /// tracked gear flags, leaving other players' sounds and flags untouched.
    pub fn on_remote_player_reset(host: &dyn ClientHost, uuid: u128) -> usize {
        let local_uuid = host.local_player().map(|p| p.uuid());
        PlayerState::client().clear_player_with_host(host, uuid, local_uuid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gear_state_tracking_and_clearing() {
        let state = PlayerState::new();
        state.init("minecraft:overworld", false);
        assert_eq!(state.is_client_side(), Some(false));

        let p1 = 1_u128;
        let p2 = 2_u128;

        assert!(state.set_jetpack_state(p1, true));
        assert!(!state.set_jetpack_state(p1, true));
        assert!(state.is_jetpack_on(p1));
        assert!(!state.is_jetpack_on(p2));

        assert!(state.set_scuba_mask_state(p1, true));
        assert!(state.set_gravitational_modulation_state(p2, true));
        assert!(state.is_scuba_mask_on(p1));
        assert!(state.is_gravitational_modulation_on(p2));

        state.clear_player(p1, None);
        assert!(!state.is_jetpack_on(p1));
        assert!(!state.is_scuba_mask_on(p1));
        assert!(state.is_gravitational_modulation_on(p2));

        state.clear(false);
        assert!(!state.is_gravitational_modulation_on(p2));
    }

    // PacketPlayerData.java:27–32,40–43 and PacketResetPlayerClient.java:25–27.
    #[test]
    fn snapshots_replace_all_flags_and_reset_only_the_named_client_player() {
        let _guard = P64_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let server = PlayerState::new();
        let client = PlayerState::new();
        use mod_api::prelude::PlayersHost;
        let mut fake = mod_api::testing::FakeHost::new();
        fake.join(11, 1);
        let player = fake.player(11).unwrap();
        let mut host = mekanism_test_host::TestHost::from(fake);
        let position = [2.0, 64.0, 8.0];
        host.entity_positions
            .insert(player.body(&host).unwrap().entity(), position);
        host.sound_scales.insert(mod_api::SoundSource::Master, 1.0);
        host.sound_scales.insert(mod_api::SoundSource::Players, 0.5);
        client.clear_player_with_host(&host, 11, None);
        let (_, first) = server.update(11, GearType::Jetpack, true);
        client.receive(&mut host, first);
        client.set_jetpack_state(22, true);
        server.set_jetpack_state(11, false);
        let (_, second) = server.update(11, GearType::ScubaMask, true);
        assert_eq!(
            second,
            PlayerData {
                uuid: 11,
                active_jetpack: false,
                active_scuba_mask: true,
                active_modulator: false
            }
        );
        client.receive(&mut host, second);
        assert_eq!(client.snapshot(11), second);
        client.receive(&mut host, second);
        let sounds = host.fake.local_sounds();
        assert_eq!(
            sounds
                .iter()
                .map(|sound| sound.identifier.as_str())
                .collect::<Vec<_>>(),
            ["mekanism:item.jetpack", "mekanism:item.scuba_mask"]
        );
        assert!(
            sounds
                .iter()
                .all(|sound| sound.looping && sound.position == position)
        );
        assert_eq!(sounds[0].state, mod_api::SoundState::Stopped);
        assert_eq!(sounds[1].state, mod_api::SoundState::Playing);

        client.clear_player_with_host(&host, 11, Some(22));
        assert!(!client.is_scuba_mask_on(11));
        assert!(client.is_jetpack_on(22));
        assert!(server.is_scuba_mask_on(11));
        assert_eq!(
            host.fake.local_sounds()[1].state,
            mod_api::SoundState::Stopped
        );
    }

    // CommonPlayerTickHandler.java:93–96: only the primary free runners in Normal give 0.5F.
    #[test]
    fn worn_free_runner_mode_controls_step_boost() {
        use mekanism_items::interfaces::free_runner::{FREE_RUNNER_MODE, FreeRunnerMode};
        use mod_api::prelude::ItemsHost;
        mod_api::testing::with_recipe_types(&[], || {
            let mut host = mod_api::testing::FakeHost::new();
            let id = Identifier::parse(FreeRunners::ARMORED.id()).unwrap();
            crate::test_items::resolve(&mut host);
            let mut boots = ItemStack::of(host.item_key(&id).unwrap());
            assert_eq!(PlayerState::step_boost(&host, &boots), 0.5);
            boots
                .set(&FREE_RUNNER_MODE, FreeRunnerMode::Safety)
                .unwrap();
            assert_eq!(PlayerState::step_boost(&host, &boots), 0.0);
        });
    }

    #[test]
    fn disable_elytra_modifier_matches_upstream_constants() {
        let m = PlayerState::disable_elytra_modifier();
        assert_eq!(m.id.as_str(), "mekanism:disable_elytra");
        assert_eq!(m.amount, -1.0);
        assert_eq!(m.operation, AttributeOperation::AddMultipliedTotal);
    }

    static P64_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn chemical_stack_with(
        host: &mut mekanism_test_host::TestHost,
        item_id: &str,
        chemical_id: &str,
        amount: i64,
    ) -> ItemStack {
        use mekanism_api::chemical::{ChemicalResource, ChemicalResourceCodec};
        use mekanism_api::resource::LargeResourceStack;
        use mekanism_components::containers::resource::AttachedResources;
        use mod_api::prelude::ItemsHost;
        use mod_api::{Compound, JavaString};

        let key = host
            .item_key(&Identifier::parse(item_id).unwrap())
            .expect("test item resolved");
        let mut stack = ItemStack::of(key);
        let chem = ChemicalResource::parse(chemical_id).expect("valid chemical id");
        let attached = AttachedResources::new(vec![
            LargeResourceStack::of(chem, amount).expect("positive chemical amount"),
        ]);
        let mut patch = Compound::new();
        patch.insert(
            JavaString::from("mekanism:chemicals"),
            attached
                .encode_nbt(host, &ChemicalResourceCodec)
                .expect("encode attached chemicals"),
        );
        stack.set_components(patch).unwrap();
        stack
    }

    #[test]
    fn p64_hud_snapshots_worn_vs_removed_equipment_values_and_live_hud_colour() {
        use mekanism_components::descriptors::{ATTACHED_ENERGY, SCUBA_TANK_MODE};
        use mekanism_render::hud::layers::{
            ANCHOR_ARMOR_LEVEL, ANCHOR_SELECTED_ITEM_NAME, ANCHOR_SUBTITLE_OVERLAY, HudDataSource,
            LAYER_ENERGY_LEVEL, LAYER_HUD, LAYER_RADIATION_OVERLAY, LAYER_STATUS_OVERLAY,
        };
        use mod_api::prelude::{ItemsHost, PlayersHost};
        use mod_api::{
            GameMode, GuiLayerDraw, GuiLayerPlacement, GuiLayerRegistrar, GuiLayerWrapper,
        };

        let _guard = P64_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        // 1. Register all 4 HUD layers via p64::register_gui_layers and assert exact anchors.
        #[derive(Default)]
        struct RecordingLayers {
            registered: Vec<(String, GuiLayerPlacement)>,
        }
        impl GuiLayerRegistrar for RecordingLayers {
            fn register(
                &mut self,
                id: String,
                placement: GuiLayerPlacement,
                _render: Box<GuiLayerDraw>,
            ) -> bool {
                self.registered.push((id, placement));
                true
            }
            fn replace_layer(&mut self, _target: &str, _render: Box<GuiLayerDraw>) -> bool {
                false
            }
            fn wrap_layer(&mut self, _target: &str, _render: Box<GuiLayerWrapper>) -> bool {
                false
            }
        }
        let mut layers = RecordingLayers::default();
        assert!(p64::register_gui_layers(&mut layers));
        assert_eq!(
            layers.registered,
            vec![
                (
                    LAYER_RADIATION_OVERLAY.to_owned(),
                    GuiLayerPlacement::BelowAll
                ),
                (
                    LAYER_ENERGY_LEVEL.to_owned(),
                    GuiLayerPlacement::Above(ANCHOR_ARMOR_LEVEL.to_owned())
                ),
                (
                    LAYER_STATUS_OVERLAY.to_owned(),
                    GuiLayerPlacement::Above(ANCHOR_SELECTED_ITEM_NAME.to_owned())
                ),
                (
                    LAYER_HUD.to_owned(),
                    GuiLayerPlacement::Above(ANCHOR_SUBTITLE_OVERLAY.to_owned())
                ),
            ]
        );

        // 2. Build TestHost with local player wearing MekaSuit helmet + charged chestplate.
        let mut fake = mod_api::testing::FakeHost::new();
        crate::test_items::resolve(&mut fake);
        fake.join(501, 10);
        let player = fake.player(501).unwrap();
        let mut host = mekanism_test_host::TestHost::from(fake);
        host.local_player = Some(player);
        host.player_game_modes.insert(player, GameMode::Survival);

        let helmet_key = host
            .item_key(&Identifier::parse("mekanism:mekasuit_helmet").unwrap())
            .unwrap();
        let chest_key = host
            .item_key(&Identifier::parse("mekanism:mekasuit_bodyarmor").unwrap())
            .unwrap();
        let mut helmet = ItemStack::of(helmet_key);
        helmet.set(&ATTACHED_ENERGY, 8_000_000).unwrap();
        let mut chest = ItemStack::of(chest_key);
        chest.set(&ATTACHED_ENERGY, 12_000_000).unwrap();
        host.living_equipment.insert(
            (
                player.body(&host).unwrap().id().get(),
                EquipmentSlot::Head as usize,
            ),
            helmet,
        );
        host.living_equipment.insert(
            (
                player.body(&host).unwrap().id().get(),
                EquipmentSlot::Chest as usize,
            ),
            chest,
        );

        let cfg = MekanismConfig::client();
        let orig_color = cfg.hud_color.get();
        let orig_opacity = cfg.hud_opacity.get();
        let orig_enable = cfg.enable_hud.get();
        cfg.enable_hud.set(true);
        cfg.hud_color.set(0x11_CC_88);
        cfg.hud_opacity.set(0.75);

        let source = p64::MekanismHudDataSource;
        let energy_worn = source.energy_bar(&host).unwrap();
        assert_eq!(energy_worn.stored, 20_000_000);
        assert!(energy_worn.capacity > 0);
        assert!(energy_worn.can_hurt_player);

        let hud_worn = source.mekanism_hud(&host).unwrap();
        assert!(hud_worn.visible);
        assert!(hud_worn.mekasuit_helmet_worn);
        assert_eq!(hud_worn.energy_icons.len(), 2);
        assert_eq!(hud_worn.hud_colours.regular & 0x00FF_FFFF, 0x11_CC_88);
        assert_eq!(hud_worn.hud_colours.regular >> 24, 191);

        // Swap to Scuba Tank (oxygen + mode ON) -> HUD text group reflects scuba tank lines,
        // and removing MekaSuit helmet turns off `mekasuit_helmet_worn`.
        host.living_equipment.remove(&(
            player.body(&host).unwrap().id().get(),
            EquipmentSlot::Head as usize,
        ));
        let mut scuba =
            chemical_stack_with(&mut host, "mekanism:scuba_tank", "mekanism:oxygen", 12_000);
        scuba.set(&SCUBA_TANK_MODE, true).unwrap();
        host.living_equipment.insert(
            (
                player.body(&host).unwrap().id().get(),
                EquipmentSlot::Chest as usize,
            ),
            scuba,
        );

        let energy_removed = source.energy_bar(&host).unwrap();
        assert_eq!(energy_removed.stored, 0);
        assert_eq!(energy_removed.capacity, 0);

        let hud_scuba = source.mekanism_hud(&host).unwrap();
        assert!(!hud_scuba.mekasuit_helmet_worn);
        assert!(hud_scuba.energy_icons.is_empty());
        assert_eq!(hud_scuba.text_groups.len(), 1);
        assert_eq!(hud_scuba.text_groups[0].len(), 2);

        // Removing all equipment yields empty HUD text groups.
        host.living_equipment.clear();
        let hud_bare = source.mekanism_hud(&host).unwrap();
        assert!(hud_bare.text_groups.is_empty());

        cfg.hud_color.set(orig_color);
        cfg.hud_opacity.set(orig_opacity);
        cfg.enable_hud.set(orig_enable);
    }

    #[test]
    fn p64_armor_installers_wire_all_six_armor_families_and_mekasuit_color_module() {
        use mekanism_api::gear::config::{
            AnyModuleConfig, ModuleBooleanConfig, ModuleColorConfig, enabled_key,
        };
        use mekanism_gear::{InstalledModules, Module, ModuleContainerCodec, Modules};
        use mekanism_render::armor::layers::{ArmorInspect, ArmorKeys, ArmorRenderState};
        use mod_api::prelude::ItemsHost;
        use mod_api::{
            ArmorLayerPass, ArmorLayerSlot, ArmorModelRef, ArmorTextureRef, ClientItemExtensions,
            ClientItemExtensionsRegistrar, EntityLayers, EntityRenderLayer,
            EntityRenderStateModifier, LayerTarget, ModelPart, PlayerModel, RenderStateModifiers,
            StockLayer,
        };
        use std::sync::Arc;

        let _guard = P64_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        // Exercise `p64::register` on Sunrise's real `PartRegistrar` via `run_parts`, declaring
        // the 15 wearable armor/tool items that `ArmorKeys::request` resolves.
        struct ArmorRegMod;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for ArmorRegMod {
            fn items(
                &self,
                ctx: &mod_api::RegistrationContext,
                event: &mut mod_api::ItemsEvent<'_>,
            ) {
                crate::items::register(ctx, event);
            }
            fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
                p64::register(r);
            }
        }
        mod_api::testing::run_parts(&[mod_api::ModEntry::new("mekanism", Box::new(ArmorRegMod))])
            .expect("p64::register passes Sunrise registrar validation");
        assert!(
            ArmorRenderState::lock(p64::armor_render_state())
                .keys
                .is_some()
        );
        let _keys: ArmorKeys = ArmorRenderState::lock(p64::armor_render_state())
            .keys
            .expect("ArmorKeys resolved");

        #[derive(Default)]
        struct RecExt {
            count: usize,
        }
        impl ClientItemExtensionsRegistrar for RecExt {
            fn register_model(&mut self, _: &str, _: &ModelPart) -> Result<ArmorModelRef, String> {
                Ok(ArmorModelRef::VANILLA)
            }
            fn register_texture(&mut self, _: &str) -> Result<ArmorTextureRef, String> {
                Ok(ArmorTextureRef::DEFAULT)
            }
            fn client_item_extensions(
                &mut self,
                _: mod_api::ItemKey,
                _: Arc<dyn ClientItemExtensions>,
            ) -> Result<(), String> {
                self.count += 1;
                Ok(())
            }
        }
        let mut ext = RecExt::default();
        p64::register_client_item_extensions(&mut ext).unwrap();
        assert_eq!(ext.count, 14);

        const PLAYERS: [PlayerModel; 2] = [PlayerModel::Wide, PlayerModel::Slim];
        const STOCK: [StockLayer; 1] = [StockLayer::Armor(
            ArmorLayerSlot::Chest,
            ArmorLayerPass::Base,
        )];
        struct RecLayers {
            types: Vec<String>,
            added: usize,
        }
        impl EntityLayers for RecLayers {
            fn entity_types(&self) -> &[String] {
                &self.types
            }
            fn is_living(&self, _: &str) -> bool {
                true
            }
            fn player_models(&self) -> &[PlayerModel] {
                &PLAYERS
            }
            fn has_mod_renderer(&self, _: &str) -> bool {
                false
            }
            fn stock_layers(&self, _: &LayerTarget) -> &[StockLayer] {
                &STOCK
            }
            fn add(&mut self, _: LayerTarget, _: Arc<dyn EntityRenderLayer>) -> Result<(), String> {
                self.added += 1;
                Ok(())
            }
            fn hide(&mut self, _: LayerTarget, _: StockLayer) -> Result<(), String> {
                Ok(())
            }
        }
        let mut layers = RecLayers {
            types: vec!["minecraft:zombie".to_owned()],
            added: 0,
        };
        assert_eq!(p64::register_entity_layers(&mut layers).unwrap(), 3);
        assert_eq!(layers.added, 3);

        #[derive(Default)]
        struct RecMods {
            count: usize,
        }
        impl RenderStateModifiers for RecMods {
            fn register(
                &mut self,
                _: LayerTarget,
                _: Arc<dyn EntityRenderStateModifier>,
            ) -> Result<(), String> {
                self.count += 1;
                Ok(())
            }
        }
        let mut mods = RecMods::default();
        assert_eq!(p64::register_render_state_modifiers(&mut mods).unwrap(), 6);
        assert_eq!(mods.count, 6);

        // Live ColorModulationUnit color read via MekanismArmorInspect.
        let mut fake = mod_api::testing::FakeHost::new();
        crate::test_items::resolve(&mut fake);
        let host = mekanism_test_host::TestHost::from(fake);
        let chest_key = host
            .item_key(&Identifier::parse("mekanism:mekasuit_bodyarmor").unwrap())
            .unwrap();
        let mut chest = ItemStack::of(chest_key);
        let color_id = Identifier::parse("mekanism:color_modulation_unit").unwrap();
        let data = Modules::resolve(&host, &color_id).expect("color_modulation_unit exists");
        let color_cfg =
            ModuleColorConfig::argb(Identifier::parse("mekanism:color").unwrap(), 0xFF22_88EE);
        let module = Module::with_configs(
            data,
            1,
            vec![
                Box::new(ModuleBooleanConfig::create(enabled_key(), true))
                    as Box<dyn AnyModuleConfig>,
                Box::new(color_cfg) as Box<dyn AnyModuleConfig>,
            ],
        )
        .unwrap();
        let installed = InstalledModules::create(vec![module], Default::default());
        ModuleContainerCodec
            .write_to_stack(&host, &mut chest, &installed)
            .unwrap();

        let inspect = p64::MekanismArmorInspect;
        assert_eq!(inspect.mekasuit_argb(&host, &chest), 0xFF22_88EE);
        assert_eq!(
            inspect.mekasuit_view_argb(&host, &mod_api::ItemStackView::from_stack(&chest)),
            0xFF22_88EE
        );
    }

    #[test]
    fn p64_holding_keys_sends_single_edge_triggered_transition_and_updates_player_state() {
        use mekanism_client::client::{KEY_ASCEND, KEY_BOOST};
        use mod_api::prelude::PlayersHost;

        let _guard = P64_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut fake = mod_api::testing::FakeHost::new();
        crate::test_items::resolve(&mut fake);
        fake.join(701, 20);
        let player = fake.player(701).unwrap();
        let mut host = mekanism_test_host::TestHost::from(fake);
        host.local_player = Some(player);
        host.sim.client_playing = true;
        host.entity_positions
            .insert(player.body(&host).unwrap().entity(), [0.0, 64.0, 0.0]);
        host.sound_scales.insert(SoundSource::Master, 1.0);
        host.sound_scales.insert(SoundSource::Players, 1.0);

        p64::on_remote_player_reset(&host, 701);
        p64::key_runtime().lock().unwrap().reset();
        p64::tick_runtime().lock().unwrap().reset();
        p64::client_player_logging_in(&host);

        let jetpack =
            chemical_stack_with(&mut host, "mekanism:jetpack", "mekanism:hydrogen", 5_000);
        host.living_equipment.insert(
            (
                player.body(&host).unwrap().id().get(),
                EquipmentSlot::Chest as usize,
            ),
            jetpack,
        );

        let orig_enable_hud = MekanismConfig::client().enable_hud.get();
        MekanismConfig::client().enable_hud.set(true);

        // Hold jump + boost + HUD toggle across 5 consecutive ticks:
        // - HUD flips ONCE (true -> false), NOT every tick.
        // - KeySync records ASCEND + BOOST once.
        // - Local PlayerState flips jetpack ON and starts ONE jetpack SoundRef loop.
        host.sim.vanilla_keys_down.insert("key.jump".to_owned());
        host.sim
            .mod_keys_down
            .insert(("mekanism".to_owned(), "key_boost".to_owned()));
        host.sim
            .mod_keys_down
            .insert(("mekanism".to_owned(), "key_hud".to_owned()));

        for _ in 0..5 {
            p64::client_tick_pre(&mut host);
        }
        assert!(
            !MekanismConfig::client().enable_hud.get(),
            "holding HUD key across 5 ticks must toggle exactly once"
        );
        {
            let rt = p64::key_runtime().lock().unwrap();
            assert!(rt.session().keys().has(701, KEY_ASCEND));
            assert!(rt.session().keys().has(701, KEY_BOOST));
        }
        assert!(PlayerState::client().is_jetpack_on(701));
        assert_eq!(host.fake.local_sounds().len(), 1);
        assert_eq!(
            host.fake.local_sounds()[0].identifier,
            "mekanism:item.jetpack"
        );
        assert_eq!(
            host.fake.local_sounds()[0].state,
            mod_api::SoundState::Playing
        );

        // Opening a screen releases ASCEND/BOOST and turns local jetpack OFF, stopping its SoundRef.
        host.sim.client_playing = false;
        p64::client_tick_pre(&mut host);
        {
            let rt = p64::key_runtime().lock().unwrap();
            assert!(!rt.session().keys().has(701, KEY_ASCEND));
            assert!(!rt.session().keys().has(701, KEY_BOOST));
        }
        assert!(!PlayerState::client().is_jetpack_on(701));
        assert_eq!(
            host.fake.local_sounds()[0].state,
            mod_api::SoundState::Stopped
        );

        p64::on_remote_player_reset(&host, 701);
        p64::key_runtime().lock().unwrap().reset();
        p64::tick_runtime().lock().unwrap().reset();
        MekanismConfig::client().enable_hud.set(orig_enable_hud);
    }

    #[test]
    fn p64_multiplayer_gear_and_geiger_sounds_start_one_loop_and_stop_only_target_player() {
        use mekanism_components::descriptors::SCUBA_TANK_MODE;
        use mod_api::prelude::{ItemsHost, PlayersHost};

        let _guard = P64_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut fake = mod_api::testing::FakeHost::new();
        crate::test_items::resolve(&mut fake);
        fake.join(1001, 30);
        fake.join(2002, 31);
        let local = fake.player(1001).unwrap();
        let remote = fake.player(2002).unwrap();
        let mut host = mekanism_test_host::TestHost::from(fake);
        host.local_player = Some(local);
        host.sim.client_playing = true;
        host.entity_positions
            .insert(local.body(&host).unwrap().entity(), [1.0, 64.0, 2.0]);
        host.entity_positions
            .insert(remote.body(&host).unwrap().entity(), [12.0, 70.0, -4.0]);
        host.sound_scales.insert(SoundSource::Master, 1.0);
        host.sound_scales.insert(SoundSource::Players, 1.0);

        p64::on_remote_player_reset(&host, 1001);
        p64::on_remote_player_reset(&host, 2002);
        p64::key_runtime().lock().unwrap().reset();
        p64::tick_runtime().lock().unwrap().reset();
        p64::client_player_logging_in(&host);

        // Local wears active Scuba Mask + Scuba Tank.
        let mask_key = host
            .item_key(&Identifier::parse("mekanism:scuba_mask").unwrap())
            .unwrap();
        host.living_equipment.insert(
            (
                local.body(&host).unwrap().id().get(),
                EquipmentSlot::Head as usize,
            ),
            ItemStack::of(mask_key),
        );
        let mut tank =
            chemical_stack_with(&mut host, "mekanism:scuba_tank", "mekanism:oxygen", 8_000);
        tank.set(&SCUBA_TANK_MODE, true).unwrap();
        host.living_equipment.insert(
            (
                local.body(&host).unwrap().id().get(),
                EquipmentSlot::Chest as usize,
            ),
            tank,
        );

        // Remote activates jetpack + gravitational modulator via synced PlayerData snapshot.
        PlayerState::client().receive(
            &mut host,
            PlayerData {
                uuid: 2002,
                active_jetpack: true,
                active_scuba_mask: false,
                active_modulator: true,
            },
        );

        // Tick several times: one loop per active sound, zero duplicates.
        for _ in 0..3 {
            p64::client_tick_pre(&mut host);
        }

        let (local_scuba, remote_jp, remote_grav) = {
            let sounds = crate::client::sounds().lock().unwrap();
            (
                sounds
                    .handle(1001, mekanism_client::sound::handler::SoundSlot::ScubaMask)
                    .unwrap(),
                sounds
                    .handle(2002, mekanism_client::sound::handler::SoundSlot::Jetpack)
                    .unwrap(),
                sounds
                    .handle(
                        2002,
                        mekanism_client::sound::handler::SoundSlot::GravitationalModulator,
                    )
                    .unwrap(),
            )
        };
        assert_eq!(local_scuba.state(&host), Some(mod_api::SoundState::Playing));
        assert_eq!(remote_jp.state(&host), Some(mod_api::SoundState::Playing));
        assert_eq!(remote_grav.state(&host), Some(mod_api::SoundState::Playing));
        assert_eq!(host.fake.local_sounds().len(), 3);

        // Remote player reset stops ONLY remote's two loops, leaving local's scuba alive.
        assert_eq!(p64::on_remote_player_reset(&host, 2002), 2);
        assert_eq!(remote_jp.state(&host), Some(mod_api::SoundState::Stopped));
        assert_eq!(remote_grav.state(&host), Some(mod_api::SoundState::Stopped));
        assert_eq!(local_scuba.state(&host), Some(mod_api::SoundState::Playing));

        // Clean up local test player from shared registry without racing other tests.
        assert_eq!(p64::on_remote_player_reset(&host, 1001), 1);
        assert_eq!(local_scuba.state(&host), Some(mod_api::SoundState::Stopped));

        // Verify combined gear + P59 Geiger clicks + full logout teardown against isolated
        // PlayerSounds and PlayerState instances so parallel global tests stay race-free.
        let isolated_sounds =
            std::sync::Mutex::new(mekanism_client::sound::handler::PlayerSounds::new());
        let isolated_state = PlayerState::new();
        let (iso_local_scuba, iso_remote_jp, iso_geiger) = {
            let mut sounds = isolated_sounds.lock().unwrap();
            let scuba = sounds
                .start_with_host(
                    &host,
                    1001,
                    mekanism_client::sound::handler::SoundSlot::ScubaMask,
                    [1.0, 64.0, 2.0],
                    true,
                    true,
                )
                .unwrap();
            let jp = sounds
                .start_with_host(
                    &host,
                    2002,
                    mekanism_client::sound::handler::SoundSlot::Jetpack,
                    [12.0, 70.0, -4.0],
                    true,
                    true,
                )
                .unwrap();
            sounds.tick_geiger(
                &host,
                mekanism_radiation::scale::RadiationScale::Elevated,
                [1.0, 64.0, 2.0],
                true,
                false,
                true,
                true,
                1.0,
                true,
            );
            let g = sounds
                .click_handle(mekanism_radiation::scale::RadiationScale::Elevated)
                .unwrap();
            (scuba, jp, g)
        };
        isolated_state.set_scuba_mask_state(1001, true);
        isolated_state.set_jetpack_state(2002, true);

        // Stopping remote player 2002 stops ONLY 2002, preserving local scuba + P59 Geiger.
        assert_eq!(
            isolated_sounds
                .lock()
                .unwrap()
                .stop_and_clear_player(&host, 2002),
            1
        );
        assert_eq!(
            iso_remote_jp.state(&host),
            Some(mod_api::SoundState::Stopped)
        );
        assert_eq!(
            iso_local_scuba.state(&host),
            Some(mod_api::SoundState::Playing)
        );
        assert_eq!(iso_geiger.state(&host), Some(mod_api::SoundState::Playing));

        // Full logout teardown stops both remaining local gear and P59 Geiger loops with zero leaks.
        assert_eq!(
            p64::client_player_logging_out_in(&isolated_sounds, &isolated_state, &host, false),
            2
        );
        assert_eq!(
            iso_local_scuba.state(&host),
            Some(mod_api::SoundState::Stopped)
        );
        assert_eq!(iso_geiger.state(&host), Some(mod_api::SoundState::Stopped));
        assert!(!isolated_state.is_scuba_mask_on(1001));
        assert!(!isolated_state.is_jetpack_on(2002));
        {
            let sounds = isolated_sounds.lock().unwrap();
            assert_eq!(sounds.active_handle_count(), 0);
            assert!(sounds.is_empty());
            assert!(sounds.clicks().is_empty());
        }
    }
}
