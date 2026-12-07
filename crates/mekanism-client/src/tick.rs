// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.client.ClientTickHandler`: what the client decides once a tick.
//!
//! The handler reads the local player, updates the player-state flags the armour sounds follow,
//! counts down a portable teleporter's delay, tops up the vision enhancement's night vision,
//! opens and closes the radial selector, and shapes the fog while the enhancement is on. Each of
//! those is a decision over values here, so the wiring (`client_tick_pre`) only reads the player
//! and acts on the answer.
//!
//! Not here: the jetpack's thrust (package E14's `IJetpackItem`), the relayed player-state packet
//! (C5), the radial selector screen itself (D4/D5), the night-vision effect's own application
//! (`ClientHost`), and the fog event's writes (`Host::set_fog_*`).

use mekanism_items::interfaces::jetpack::JetpackMode;
use mekanism_network::to_server::misc::PortableTeleport;
use mekanism_render::lib_render::ScrollIncrementer;
use mod_api::client::fog::{FogData, FogType};
use mod_api::{EquipmentSlot, java_math};
use std::collections::BTreeMap;

/// `ClientTickHandler`'s night vision: `11 * SharedConstants.TICKS_PER_SECOND` ticks.
pub const VISION_ENHANCEMENT_DURATION: i32 = 11 * 20;

/// The fog's near plane while the enhancement is on: the same as a spectator's for lava and
/// powdered snow (`-8.0F`).
pub const VISION_NEAR_PLANE: f32 = -8.0;

/// The farthest the enhancement may throw the fog: `192`, roughly a spectator's
/// (`Math.min(192, scalar)`).
pub const VISION_FAR_PLANE_LIMIT: f32 = 192.0;

/// The fog colour's share of the old colour while the enhancement is on (`oldRatio = 0.1F`).
pub const VISION_FOG_OLD_RATIO: f32 = 0.1;

/// The fog colour the enhancement blends towards: `(0.4, 0.8, 0.4)`.
pub const VISION_FOG_TARGET: [f32; 3] = [0.4, 0.8, 0.4];

/// How many times a tick the scuba mask speeds up each effect (`for (int i = 0; i < 9; i++)`).
pub const SCUBA_SPEED_UP_STEPS: i32 = 9;

/// How many portal particles a waiting portable teleport draws a tick
/// (`for (int i = 0; i < 100; i++)`).
pub const PORTABLE_TELEPORT_PARTICLES: i32 = 100;

/// What `isJetpackInUse` saw of the player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JetpackUse {
    /// The player holds a jetpack at all (`jetpack != null`); an empty slot is [`Self::empty`].
    pub present: bool,
    /// The held stack is empty (`jetpackType.isEmpty()`).
    pub empty: bool,
    /// `player.isSpectator()`.
    pub spectator: bool,
    /// The jetpack's mode (`getJetpackMode`).
    pub mode: JetpackMode,
    /// A screen is open (`minecraft.gui.screen() != null`).
    pub gui_open: bool,
    /// `player.input.keyPresses.jump()` — the jump key, whether or not a screen is open.
    pub ascending: bool,
    /// `player.input.keyPresses.shift()` — the descend key.
    pub descending: bool,
    /// `CommonPlayerTickHandler.isOnGroundOrSleeping`: on the ground, sleeping, or flying.
    pub on_ground_or_sleeping: bool,
}

/// `ClientTickHandler.isJetpackInUse`: whether the jetpack is firing this tick.
///
/// The normal and vector modes fire while the jump key is held and no screen is open. The hover
/// mode holds the player up whenever they are not on the ground, unless they are actively
/// descending or not asking to rise at all — which includes having a screen open, since a screen
/// makes `rising` false.
pub fn is_jetpack_in_use(use_state: JetpackUse) -> bool {
    if !use_state.present || use_state.spectator || use_state.empty {
        return false;
    }
    let rising = use_state.ascending && !use_state.gui_open;
    match use_state.mode {
        JetpackMode::Normal | JetpackMode::Vector => rising,
        JetpackMode::Hover => {
            if !rising || use_state.descending {
                !use_state.on_ground_or_sleeping
            } else {
                true
            }
        }
        JetpackMode::Disabled => false,
    }
}

/// `CommonPlayerTickHandler.isScubaMaskOn`, from the two slots it reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScubaFacts {
    /// The head slot's stack is a scuba mask and is not empty
    /// (`!mask.isEmpty() && mask.getItem() instanceof ItemScubaMask`).
    pub mask_equipped: bool,
    /// The chest item is a scuba tank (`tank.getItem() instanceof ItemScubaTank`).
    pub tank_equipped: bool,
    /// `scubaTank.hasChemical(tank)`: the tank holds oxygen.
    pub tank_has_chemical: bool,
    /// `scubaTank.getMode(tank)`: the tank is switched on.
    pub tank_mode_on: bool,
}

/// Whether the scuba mask is supplying air (`CommonPlayerTickHandler.isScubaMaskOn`).
pub fn is_scuba_mask_on(facts: ScubaFacts) -> bool {
    facts.mask_equipped && facts.tank_equipped && facts.tank_has_chemical && facts.tank_mode_on
}

/// What a portable teleporter's delay decided (`ClientTickHandler.portableTeleport`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeleportPlan {
    /// A delay of zero: send the teleport at once.
    Now,
    /// Wait until `at` (a game time) and draw portal particles meanwhile.
    Pending {
        /// The game time the teleport fires at (`gameTime + delay`).
        at: i64,
    },
}

/// `ClientTickHandler.portableTeleport`'s delay branch.
pub fn teleport_plan(delay_ticks: i32, game_time: i64) -> TeleportPlan {
    if delay_ticks == 0 {
        TeleportPlan::Now
    } else {
        TeleportPlan::Pending {
            at: game_time + i64::from(delay_ticks),
        }
    }
}

/// One portal particle's position around a waiting player
/// (`player.getX() + rand.nextDouble() - 0.5`, `+ rand * 2 - 2`, `- 0.5`).
pub fn portal_particle_position(player: [f64; 3], rand: [f64; 3]) -> [f64; 3] {
    [
        player[0] + rand[0] - 0.5,
        player[1] + rand[1] * 2.0 - 2.0,
        player[2] + rand[2] - 0.5,
    ]
}

/// What the vision enhancement does to the player's night vision this tick
/// (`ClientTickHandler.onTick`'s last block).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NightVision {
    /// The enhancement is on: add (or top up to) [`VISION_ENHANCEMENT_DURATION`] ticks.
    TopUp,
    /// The enhancement just went off and the effect is ours to remove (its remaining duration is
    /// at most [`VISION_ENHANCEMENT_DURATION`]).
    Remove,
    /// Leave the effect alone: either nothing changed, or its duration is longer than ours would
    /// be, so it belongs to someone else.
    Keep,
}

/// The night-vision step, from the enhancement's state before and after this tick and the
/// current effect's remaining duration (`None` when the player has no night vision).
pub fn night_vision_step(was_on: bool, is_on: bool, remaining: Option<i32>) -> NightVision {
    if is_on {
        NightVision::TopUp
    } else if was_on && remaining.is_some_and(|ticks| ticks <= VISION_ENHANCEMENT_DURATION) {
        NightVision::Remove
    } else {
        NightVision::Keep
    }
}

/// The scuba mask's effect speed-up: how many times each effect is ticked down
/// (`for (MobEffectInstance effect : getActiveEffects()) if (shouldSpeedUpEffect) for (int i = 0; i < 9; i++)`).
///
/// Only while the player's air is full, and only for effects the modpack has not blacklisted
/// (`shouldSpeedUpEffect`), which the caller filters.
pub fn scuba_speed_up(mask_on: bool, air: i32, max_air: i32, effects: usize) -> usize {
    if mask_on && air == max_air {
        effects * SCUBA_SPEED_UP_STEPS as usize
    } else {
        0
    }
}

/// `ViewportEvent.ComputeFogColor` while the enhancement is on: a tenth of the old colour plus
/// nine tenths of a green (`0.4, 0.8, 0.4`).
pub fn vision_fog_colour(colour: [f32; 3]) -> [f32; 3] {
    let new_ratio = 1.0 - VISION_FOG_OLD_RATIO;
    [
        VISION_FOG_OLD_RATIO * colour[0] + new_ratio * VISION_FOG_TARGET[0],
        VISION_FOG_OLD_RATIO * colour[1] + new_ratio * VISION_FOG_TARGET[1],
        VISION_FOG_OLD_RATIO * colour[2] + new_ratio * VISION_FOG_TARGET[2],
    ]
}

/// The fog's near and far planes before the module count scales them
/// (`ViewportEvent.RenderFog`).
///
/// The near plane is always [`VISION_NEAR_PLANE`]. The far plane only moves when it is nearer than
/// 20: lava gets a plane of `24 × far` (vanilla's lava fog is 1 or 3, so this is 24 or 72), and
/// everything else `5 + 2.5 × e^(0.16 × far)`, capped at [`VISION_FAR_PLANE_LIMIT`].
pub fn vision_fog_planes(in_lava: bool, far: f32) -> [f32; 2] {
    let near = VISION_NEAR_PLANE;
    if far >= 20.0 {
        return [near, far];
    }
    let scalar = if in_lava {
        24.0 * far
    } else {
        5.0 + 2.5 * java_math::pow(std::f64::consts::E, f64::from(0.16_f32 * far)) as f32
    };
    [near, scalar.min(VISION_FAR_PLANE_LIMIT)]
}

/// The far plane after the installed module count scales it
/// (`event.scaleFarPlaneDistance((float) Math.pow(count, 1.25) / maxStackSize)`).
pub fn scale_far_plane(far: f32, installed: i32, max_stack: i32) -> f32 {
    if max_stack <= 0 {
        return far;
    }
    let scale = java_math::pow(f64::from(installed.max(0)), 1.25) as f32 / max_stack as f32;
    far * scale
}

/// `ClientTickHandler.onFogLighting`'s guard: it only touches the colour while the enhancement is
/// on.
pub fn vision_fog_colour_for(enabled: bool, colour: [f32; 3]) -> [f32; 3] {
    if enabled {
        vision_fog_colour(colour)
    } else {
        colour
    }
}

/// The radial selector's step (`ClientTickHandler.onTick`'s radial block), from what the two hands
/// hold: the slot whose radial item the selector should show, or nothing to open.
pub fn radial_selector_target(main_radial: bool, off_radial: bool) -> Option<EquipmentSlot> {
    if main_radial {
        Some(EquipmentSlot::MainHand)
    } else if off_radial {
        Some(EquipmentSlot::OffHand)
    } else {
        None
    }
}

/// Whether the radial selector closes this tick: the key must be up or neither hand may still hold
/// a radial item, and a screen is only closed when one is open.
pub fn close_radial(pressed: bool, target: Option<EquipmentSlot>, screen_open: bool) -> bool {
    (!pressed || target.is_none()) && screen_open
}

/// A mouse-wheel mode change (`ClientTickHandler.onMouseEvent`): the shift to send and whether the
/// scroll is consumed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollModeChange {
    /// The mode steps to send (`PacketModeChange(slot, shift)`).
    pub shift: i32,
    /// Whether the scroll event was cancelled.
    pub cancelled: bool,
    /// Whether the mode-change overlay's timer should restart (it did when a shift was sent).
    pub show_overlay: bool,
}

/// `ClientTickHandler.onMouseEvent`: with `allowModeScroll`, sneaking and a mode item in the main
/// hand, the wheel steps its mode. Every scroll is cancelled in that state, even one that does not
/// add up to a step.
pub fn scroll_mode_change(
    incrementer: &mut ScrollIncrementer,
    delta: f64,
    gui_ticks: i64,
    allowed: bool,
    sneaking: bool,
    main_hand_is_mode_item: bool,
) -> ScrollModeChange {
    if !(allowed && sneaking && main_hand_is_mode_item) {
        return ScrollModeChange {
            shift: 0,
            cancelled: false,
            show_overlay: false,
        };
    }
    let shift = if delta == 0.0 {
        0
    } else {
        incrementer.scroll(delta, gui_ticks)
    };
    ScrollModeChange {
        shift,
        cancelled: true,
        show_overlay: shift != 0,
    }
}

/// The modes' own step directions are the items'; this is the item-mode key's own slot order,
/// which the radial menu asks for (`updateSelectorRenderer(MAINHAND)` then `OFFHAND`).
pub const RADIAL_SLOT_ORDER: [EquipmentSlot; 2] = [EquipmentSlot::MainHand, EquipmentSlot::OffHand];

/// One delayed portable-teleporter request waiting on client game time
/// (`ClientTickHandler.portableTeleports`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingTeleport {
    /// Target game time when [`Self::packet`] fires (`gameTime + delay`).
    pub target_tick: i64,
    /// Payload to send once `game_time >= target_tick`.
    pub packet: PortableTeleport,
}

/// Stateful client tick runtime holding the fields `ClientTickHandler` keeps across ticks:
/// vision enhancement active state, scroll incrementer, and pending portable teleports.
#[derive(Clone, Debug)]
pub struct ClientTickRuntime {
    vision_enhancement: bool,
    scroll_incrementer: ScrollIncrementer,
    pending_teleports: BTreeMap<u128, PendingTeleport>,
}

impl Default for ClientTickRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl ClientTickRuntime {
    /// Creates a fresh runtime with vision enhancement off and no pending teleports.
    pub fn new() -> Self {
        Self {
            vision_enhancement: false,
            scroll_incrementer: ScrollIncrementer::new(true),
            pending_teleports: BTreeMap::new(),
        }
    }

    /// Whether the MekaSuit Vision Enhancement Unit is currently active (`visionEnhancement`).
    pub const fn vision_enhancement(&self) -> bool {
        self.vision_enhancement
    }

    /// Updates `vision_enhancement` and returns the [`NightVision`] step for the local player.
    pub fn update_vision_enhancement(
        &mut self,
        is_on: bool,
        remaining_night_vision: Option<i32>,
    ) -> NightVision {
        let was_on = self.vision_enhancement;
        self.vision_enhancement = is_on;
        night_vision_step(was_on, is_on, remaining_night_vision)
    }

    /// `ViewportEvent.ComputeFogColor` (`ClientTickHandler.onFogLighting`): blends world fog RGB
    /// towards green while [`Self::vision_enhancement`] is active.
    pub fn apply_compute_fog_color(&self, rgb: &mut [f32; 3]) -> bool {
        if !self.vision_enhancement {
            return false;
        }
        *rgb = vision_fog_colour(*rgb);
        true
    }

    /// `ViewportEvent.RenderFog` (`ClientTickHandler.onFog`): pushes near/far environmental fog
    /// planes out while [`Self::vision_enhancement`] is active, scaled by installed vision units.
    pub fn apply_render_fog(
        &self,
        fog_type: FogType,
        fog: &mut FogData,
        installed_units: i32,
        max_stack: i32,
    ) -> bool {
        if !self.vision_enhancement {
            return false;
        }
        let in_lava = matches!(fog_type, FogType::Lava);
        let [near, stretched_far] = vision_fog_planes(in_lava, fog.environmental_end);
        fog.environmental_start = near;
        fog.environmental_end = scale_far_plane(stretched_far, installed_units, max_stack);
        true
    }

    /// `ClientTickHandler.onMouseEvent`: handles sneak + mouse wheel mode scrolling on a mode
    /// item in the main hand.
    pub fn handle_mouse_scrolling(
        &mut self,
        scroll_y: f64,
        gui_ticks: i64,
        allow_mode_scroll: bool,
        sneaking: bool,
        main_hand_is_mode_item: bool,
    ) -> ScrollModeChange {
        scroll_mode_change(
            &mut self.scroll_incrementer,
            scroll_y,
            gui_ticks,
            allow_mode_scroll,
            sneaking,
            main_hand_is_mode_item,
        )
    }

    /// Queues a portable teleport for `player_uuid` (`ClientTickHandler.portableTeleport`).
    ///
    /// Returns `Some(packet)` immediately when `delay_ticks == 0`; otherwise stores it in
    /// `pending_teleports` until `game_time + delay_ticks`.
    pub fn queue_portable_teleport(
        &mut self,
        player_uuid: u128,
        packet: PortableTeleport,
        delay_ticks: i32,
        game_time: i64,
    ) -> Option<PortableTeleport> {
        match teleport_plan(delay_ticks, game_time) {
            TeleportPlan::Now => Some(packet),
            TeleportPlan::Pending { at } => {
                self.pending_teleports.insert(
                    player_uuid,
                    PendingTeleport {
                        target_tick: at,
                        packet,
                    },
                );
                None
            }
        }
    }

    /// Advances pending portable teleports at `game_time`, returning `(ready_packets, still_waiting_uuids)`.
    pub fn tick_portable_teleports(
        &mut self,
        game_time: i64,
    ) -> (Vec<PortableTeleport>, Vec<u128>) {
        let mut ready = Vec::new();
        let mut waiting = Vec::new();
        let mut finished_ids = Vec::new();
        for (&uuid, pending) in &self.pending_teleports {
            if game_time >= pending.target_tick {
                ready.push(pending.packet.clone());
                finished_ids.push(uuid);
            } else {
                waiting.push(uuid);
            }
        }
        for uuid in finished_ids {
            self.pending_teleports.remove(&uuid);
        }
        (ready, waiting)
    }

    /// Pending teleports currently waiting for their delay to expire.
    pub fn pending_teleport_count(&self) -> usize {
        self.pending_teleports.len()
    }

    /// `ClientTickHandler.reset()`: clears vision enhancement and pending portable teleports.
    pub fn reset(&mut self) {
        self.vision_enhancement = false;
        self.pending_teleports.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jetpack(mode: JetpackMode) -> JetpackUse {
        JetpackUse {
            present: true,
            empty: false,
            spectator: false,
            mode,
            gui_open: false,
            ascending: false,
            descending: false,
            on_ground_or_sleeping: true,
        }
    }

    #[test]
    fn a_normal_jetpack_fires_only_while_rising() {
        let mut use_state = jetpack(JetpackMode::Normal);
        assert!(!is_jetpack_in_use(use_state));
        use_state.ascending = true;
        assert!(is_jetpack_in_use(use_state));
        // A screen makes the jump key not count.
        use_state.gui_open = true;
        assert!(!is_jetpack_in_use(use_state));
    }

    #[test]
    fn a_vector_jetpack_is_the_same_rider() {
        let mut use_state = jetpack(JetpackMode::Vector);
        assert!(!is_jetpack_in_use(use_state));
        use_state.ascending = true;
        assert!(is_jetpack_in_use(use_state));
    }

    #[test]
    fn a_hovering_jetpack_holds_an_airborne_player_whatever_the_keys() {
        // `if (!rising || descending) return !isOnGroundOrSleeping(player);` — airborne, the
        // hover mode returns true whether or not the crouch is held, because the crouch only
        // reaches that branch (it does not turn the lift off in the air).
        let mut use_state = jetpack(JetpackMode::Hover);
        use_state.on_ground_or_sleeping = false;
        assert!(is_jetpack_in_use(use_state));
        use_state.descending = true;
        assert!(is_jetpack_in_use(use_state));
        // Rising and crouching at once off the ground: still the same branch, still true.
        let mut both = jetpack(JetpackMode::Hover);
        both.on_ground_or_sleeping = false;
        both.ascending = true;
        both.descending = true;
        assert!(is_jetpack_in_use(both));
        // On the ground with nothing pressed: no lift.
        let mut grounded = jetpack(JetpackMode::Hover);
        grounded.on_ground_or_sleeping = true;
        assert!(!is_jetpack_in_use(grounded));
        // Crouching on the ground: still nothing.
        grounded.descending = true;
        assert!(!is_jetpack_in_use(grounded));
        // Rising on the ground: it lifts off.
        grounded.descending = false;
        grounded.ascending = true;
        assert!(is_jetpack_in_use(grounded));
        // Rising and crouching on the ground: the crouch takes the first branch, and the ground
        // holds it down.
        grounded.descending = true;
        assert!(!is_jetpack_in_use(grounded));
    }

    #[test]
    fn a_disabled_jetpack_spectator_or_empty_slot_never_fires() {
        let mut use_state = jetpack(JetpackMode::Normal);
        use_state.ascending = true;
        assert!(is_jetpack_in_use(use_state));
        use_state.spectator = true;
        assert!(!is_jetpack_in_use(use_state));
        use_state.spectator = false;
        use_state.empty = true;
        assert!(!is_jetpack_in_use(use_state));
        use_state.empty = false;
        use_state.present = false;
        assert!(!is_jetpack_in_use(use_state));
        let mut disabled = jetpack(JetpackMode::Disabled);
        disabled.ascending = true;
        assert!(!is_jetpack_in_use(disabled));
    }

    #[test]
    fn the_scuba_mask_needs_a_mask_a_tank_oxygen_and_its_mode_on() {
        let all = ScubaFacts {
            mask_equipped: true,
            tank_equipped: true,
            tank_has_chemical: true,
            tank_mode_on: true,
        };
        assert!(is_scuba_mask_on(all));
        for facts in [
            ScubaFacts {
                mask_equipped: false,
                ..all
            },
            ScubaFacts {
                tank_equipped: false,
                ..all
            },
            ScubaFacts {
                tank_has_chemical: false,
                ..all
            },
            ScubaFacts {
                tank_mode_on: false,
                ..all
            },
        ] {
            assert!(!is_scuba_mask_on(facts), "{facts:?}");
        }
    }

    #[test]
    fn a_portable_teleporter_with_no_delay_sends_at_once() {
        assert_eq!(teleport_plan(0, 1000), TeleportPlan::Now);
        assert_eq!(teleport_plan(40, 1000), TeleportPlan::Pending { at: 1040 });
        // The default delay is 50 ticks, two and a half seconds.
        assert_eq!(teleport_plan(50, 0), TeleportPlan::Pending { at: 50 });
    }

    #[test]
    fn a_portal_particle_spirals_around_the_waiting_player() {
        // The random draws are nextDouble in [0, 1); the y spread is two blocks either side.
        assert_eq!(
            portal_particle_position([10.0, 64.0, -3.0], [0.5, 0.0, 0.5]),
            [10.0, 62.0, -3.0]
        );
        assert_eq!(
            portal_particle_position([10.0, 64.0, -3.0], [0.9, 1.0, 0.1]),
            [10.4, 64.0, -3.4]
        );
    }

    #[test]
    fn the_vision_enhancement_tops_up_and_then_removes_its_own_effect() {
        // On: top up every tick.
        assert_eq!(night_vision_step(false, true, None), NightVision::TopUp);
        // Just went off, and the effect is ours (at most 220 left): remove it.
        assert_eq!(
            night_vision_step(true, false, Some(220)),
            NightVision::Remove
        );
        assert_eq!(night_vision_step(true, false, Some(1)), NightVision::Remove);
        // Someone else's longer effect stays.
        assert_eq!(night_vision_step(true, false, Some(221)), NightVision::Keep);
        // Nothing to remove.
        assert_eq!(night_vision_step(true, false, None), NightVision::Keep);
        // Off before and after: no change.
        assert_eq!(
            night_vision_step(false, false, Some(100)),
            NightVision::Keep
        );
    }

    #[test]
    fn a_full_air_scuba_mask_speeds_every_effect_up_nine_times() {
        assert_eq!(scuba_speed_up(true, 300, 300, 2), 18);
        assert_eq!(scuba_speed_up(true, 300, 300, 0), 0);
        // Air not full: no speed-up at all.
        assert_eq!(scuba_speed_up(true, 299, 300, 2), 0);
        // No mask: none either.
        assert_eq!(scuba_speed_up(false, 300, 300, 2), 0);
    }

    #[test]
    fn the_enhancement_fog_is_a_tenth_of_the_old_colour_plus_a_green() {
        // `0.1 * old + 0.9 * (0.4, 0.8, 0.4)`: (0.36, 0.72, 0.36) and (0.46, 0.77, 0.36).
        let black = vision_fog_colour([0.0, 0.0, 0.0]);
        for (got, want) in black.into_iter().zip([0.36, 0.72, 0.36]) {
            assert!((got - want).abs() < 1.0e-6, "{black:?}");
        }
        let mixed = vision_fog_colour([1.0, 0.5, 0.0]);
        for (got, want) in mixed.into_iter().zip([0.46, 0.77, 0.36]) {
            assert!((got - want).abs() < 1.0e-6, "{mixed:?}");
        }
        assert_eq!(
            vision_fog_colour_for(false, [1.0, 0.5, 0.0]),
            [1.0, 0.5, 0.0]
        );
    }

    #[test]
    fn the_enhancement_stretches_the_fog_from_a_near_plane_of_minus_eight() {
        // Far enough already: only the near plane moves.
        assert_eq!(vision_fog_planes(false, 64.0), [-8.0, 64.0]);
        // Lava at vanilla's 3 blocks: 24 * 3 = 72.
        assert_eq!(vision_fog_planes(true, 3.0), [-8.0, 72.0]);
        // Lava at 1: 24.
        assert_eq!(vision_fog_planes(true, 1.0), [-8.0, 24.0]);
        // Water at 16: 5 + 2.5 * e^2.56 = 5 + 2.5 * 12.93.. = 37.33..
        let [near, far] = vision_fog_planes(false, 16.0);
        assert_eq!(near, -8.0);
        assert!((far - 37.33).abs() < 0.05, "{far}");
        // Capped at 192: 5 + 2.5 * e^(0.16 * 19) = 5 + 2.5 * 20.9 = 57, under the cap;
        // the cap only bites for a far plane the formula overshoots.
        assert!(vision_fog_planes(false, 19.9)[1] <= 192.0);
    }

    #[test]
    fn the_module_count_scales_the_far_plane() {
        // One module of a stack of eight: 1^1.25 / 8.
        assert_eq!(scale_far_plane(80.0, 1, 8), 10.0);
        // Eight modules: 8^1.25 / 8 = 2.378.. — the power is 1.25, not 1.
        let eight = scale_far_plane(80.0, 8, 8);
        assert!((eight - 80.0 * (8.0_f32.powf(1.25) / 8.0)).abs() < 1.0e-3);
        assert!(eight > 80.0, "a full stack reaches further than vanilla");
    }

    #[test]
    fn the_radial_selector_follows_the_main_hand_first() {
        assert_eq!(
            radial_selector_target(true, true),
            Some(EquipmentSlot::MainHand)
        );
        assert_eq!(
            radial_selector_target(false, true),
            Some(EquipmentSlot::OffHand)
        );
        assert_eq!(radial_selector_target(false, false), None);
        assert_eq!(
            RADIAL_SLOT_ORDER,
            [EquipmentSlot::MainHand, EquipmentSlot::OffHand]
        );
    }

    #[test]
    fn the_radial_selector_closes_when_the_key_or_the_item_is_gone() {
        // Key released with a screen open: close.
        assert!(close_radial(false, Some(EquipmentSlot::MainHand), true));
        // Key held but the item gone: close.
        assert!(close_radial(true, None, true));
        // Key held and the item there: leave it open.
        assert!(!close_radial(true, Some(EquipmentSlot::MainHand), true));
        // No screen: nothing to close, so the world is left alone.
        assert!(!close_radial(false, Some(EquipmentSlot::MainHand), false));
    }

    #[test]
    fn a_sneaking_scroll_steps_one_mode_and_swallows_the_wheel() {
        let mut incrementer = ScrollIncrementer::new(true);
        let step = scroll_mode_change(&mut incrementer, 1.0, 0, true, true, true);
        assert_eq!(
            step,
            ScrollModeChange {
                shift: 1,
                cancelled: true,
                show_overlay: true
            }
        );
        // A second scroll in the same tick adds up to nothing new for a discrete incrementer.
        let step = scroll_mode_change(&mut incrementer, 0.2, 0, true, true, true);
        assert_eq!(step.shift, 0);
        assert!(step.cancelled, "the wheel is still swallowed");
        assert!(!step.show_overlay);
    }

    #[test]
    fn a_scroll_that_is_not_a_mode_scroll_passes_through() {
        let mut incrementer = ScrollIncrementer::new(true);
        for (allowed, sneaking, mode_item) in [
            (false, true, true),
            (true, false, true),
            (true, true, false),
        ] {
            let step = scroll_mode_change(&mut incrementer, 1.0, 0, allowed, sneaking, mode_item);
            assert_eq!(step.shift, 0);
            assert!(!step.cancelled);
        }
    }

    #[test]
    fn client_tick_runtime_applies_vision_fog_scroll_and_resets_cleanly() {
        let mut rt = ClientTickRuntime::new();
        assert!(!rt.vision_enhancement());

        // Vision off: fog color & planes stay untouched.
        let mut rgb = [0.2, 0.3, 0.4];
        assert!(!rt.apply_compute_fog_color(&mut rgb));
        assert_eq!(rgb, [0.2, 0.3, 0.4]);

        let mut fog = FogData {
            color: [0.2, 0.3, 0.4, 1.0],
            environmental_start: 0.0,
            environmental_end: 3.0,
            render_distance_start: 0.0,
            render_distance_end: 128.0,
            sky_end: 128.0,
            cloud_end: 128.0,
        };
        assert!(!rt.apply_render_fog(FogType::Lava, &mut fog, 4, 4));
        assert_eq!(fog.environmental_start, 0.0);

        // Turn vision enhancement on: fog color blends towards green and lava fog stretches.
        assert_eq!(rt.update_vision_enhancement(true, None), NightVision::TopUp);
        assert!(rt.vision_enhancement());
        assert!(rt.apply_compute_fog_color(&mut rgb));
        assert!((rgb[1] - (0.1 * 0.3 + 0.9 * 0.8)).abs() < 1.0e-5);
        assert!(rt.apply_render_fog(FogType::Lava, &mut fog, 4, 4));
        assert_eq!(fog.environmental_start, VISION_NEAR_PLANE);
        assert!(fog.environmental_end > 72.0);

        // Sneaking scroll steps mode and cancels gameplay scrolling.
        let scroll = rt.handle_mouse_scrolling(1.0, 10, true, true, true);
        assert_eq!(scroll.shift, 1);
        assert!(scroll.cancelled);

        // Turning vision enhancement off removes our night-vision effect, and reset clears state.
        assert_eq!(
            rt.update_vision_enhancement(false, Some(VISION_ENHANCEMENT_DURATION)),
            NightVision::Remove
        );
        rt.reset();
        assert!(!rt.vision_enhancement());
        assert_eq!(rt.pending_teleport_count(), 0);
    }
}
