// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.client.key`: Mekanism's ten bindings, the toggle/repeat rules behind them, and the
//! radial menu's conflict context.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `MekKeyBinding` | [`MekKeyBinding`]: `setDown`'s toggle and repeat rules, `isDown`'s context test |
//! | `MekKeyBindingBuilder` | [`bindings`]: the eleven registrations as data |
//! | `MekanismKeyHandler` | [`hand_mode_target`], [`armour_mode_target`], [`KeyAction`] |
//! | `MekKeyHandler` | [`is_key_pressed`], [`is_radial_pressed`] |
//! | `RadialConflictContext` | [`RadialContext`] |
//!
//! What a key *does* is a decision, not an action: `MODE_SWITCH`'s press works out which hand's
//! mode item steps, and the caller sends the mode-change packet (package C5) and plays the click.
//! The curios fallback of `handlePotentialModeItem` needs the curios integration Mekanism loads on
//! its own, so it is not here (`PORTING.md`).

use crate::client::{ClientSession, KEY_ASCEND, KEY_BOOST};
use mekanism_network::to_server::gear::Key as KeyPacket;
use mod_api::{
    ClientHost, EquipmentSlot, KeyConflictContext, MappingError, ModKeyMappingRef, ModKeyRefusal,
    Registrar, VanillaKeyMappingRef,
};

/// The ids and labels of the ten bindings, in `MekanismKeyHandler`'s declaration order.
pub mod bindings {
    use super::{Binding, Context};

    /// `MekanismKeyHandler.CATEGORY`'s translation key (`KeyMapping.Category(Mekanism.rl("main"))`).
    pub const CATEGORY: &str = "key.categories.mekanism.main";

    /// `handModeSwitchKey`.
    pub const HAND_MODE: Binding = Binding {
        id: "mode_switch",
        label: "key.mekanism.mode",
        key: "key.keyboard.n",
        context: Context::Radial,
    };
    /// `headModeSwitchKey`.
    pub const HEAD_MODE: Binding = Binding {
        id: "head_mode",
        label: "key.mekanism.head_mode",
        key: "key.keyboard.v",
        context: Context::InGame,
    };
    /// `chestModeSwitchKey`.
    pub const CHEST_MODE: Binding = Binding {
        id: "chest_mode",
        label: "key.mekanism.chest_mode",
        key: "key.keyboard.g",
        context: Context::InGame,
    };
    /// `legsModeSwitchKey`.
    pub const LEGS_MODE: Binding = Binding {
        id: "legs_mode",
        label: "key.mekanism.legs_mode",
        key: "key.keyboard.j",
        context: Context::InGame,
    };
    /// `feetModeSwitchKey`.
    pub const FEET_MODE: Binding = Binding {
        id: "feet_mode",
        label: "key.mekanism.feet_mode",
        key: "key.keyboard.b",
        context: Context::InGame,
    };
    /// `detailsKey`.
    pub const DETAILS: Binding = Binding {
        id: "details",
        label: "key.mekanism.details",
        key: "key.keyboard.left.shift",
        context: Context::Gui,
    };
    /// `descriptionKey`.
    pub const DESCRIPTION: Binding = Binding {
        id: "description",
        label: "key.mekanism.description",
        key: "key.keyboard.left.alt",
        context: Context::Gui,
    };
    /// `moduleTweakerKey`.
    pub const MODULE_TWEAKER: Binding = Binding {
        id: "module_tweaker",
        label: "key.mekanism.module_tweaker",
        key: "key.keyboard.backslash",
        context: Context::InGame,
    };
    /// `boostKey`.
    pub const BOOST: Binding = Binding {
        id: "key_boost",
        label: "key.mekanism.key_boost",
        key: "key.keyboard.left.control",
        context: Context::InGame,
    };
    /// `hudKey`.
    pub const HUD: Binding = Binding {
        id: "key_hud",
        label: "key.mekanism.key_hud",
        key: "key.keyboard.h",
        context: Context::InGame,
    };

    /// Every binding, in `registerKeybindings`'s order.
    pub const ALL: [Binding; 10] = [
        HAND_MODE,
        HEAD_MODE,
        CHEST_MODE,
        LEGS_MODE,
        FEET_MODE,
        DETAILS,
        DESCRIPTION,
        MODULE_TWEAKER,
        BOOST,
        HUD,
    ];
}

/// Which conflict context a binding declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Context {
    /// `KeyConflictContext.IN_GAME`.
    InGame,
    /// `KeyConflictContext.GUI`.
    Gui,
    /// `RadialConflictContext.INSTANCE`: no screen, or the radial selector itself.
    Radial,
}

impl Context {
    /// The mod API's conflict context for this binding; the radial context is a `Universal`
    /// binding that [`RadialContext`] decides for.
    pub const fn api(self) -> KeyConflictContext {
        match self {
            Self::InGame => KeyConflictContext::InGame,
            Self::Gui => KeyConflictContext::Gui,
            Self::Radial => KeyConflictContext::Universal,
        }
    }
}

/// One of Mekanism's bindings, as the registration plan carries it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    /// The binding's id within Mekanism (`mode_switch`).
    pub id: &'static str,
    /// The translation key Controls shows (`key.mekanism.mode`).
    pub label: &'static str,
    /// The default key (`key.keyboard.n`).
    pub key: &'static str,
    /// Its conflict context.
    pub context: Context,
}

impl Binding {
    /// The mod API registration this binding becomes.
    pub fn registration(&self) -> mod_api::KeyRegistration {
        mod_api::KeyRegistration::new(self.id, self.key)
            .label(self.label)
            .category(bindings::CATEGORY)
            .context(self.context.api())
    }
}

/// A press or release the binding reports (`MekKeyBinding.setDown`'s callback).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyEvent {
    /// `onKeyDown(key, lastState)`: `again` is whether the key was already down (`lastState`),
    /// which only a repeating binding sees again.
    Down {
        /// `lastState`: the key was already down.
        again: bool,
    },
    /// `onKeyUp(key)`.
    Up,
}

/// `MekKeyBinding`: a vanilla key mapping that can toggle and repeat.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MekKeyBinding {
    down: bool,
    last_state: bool,
    toggleable: bool,
    repeating: bool,
}

impl MekKeyBinding {
    /// A plain binding: no toggle, no repeat.
    pub const fn new() -> Self {
        Self {
            down: false,
            last_state: false,
            toggleable: false,
            repeating: false,
        }
    }

    /// `toggleable()`: a press flips the binding instead of setting it down.
    pub fn toggleable(mut self) -> Self {
        self.toggleable = true;
        self
    }

    /// `repeating()`: `onKeyDown` fires every press while the key is held.
    pub fn repeating(mut self) -> Self {
        self.repeating = true;
        self
    }

    /// `isDown()`: held, and (the context is active or the binding toggles).
    pub const fn is_down(&self, context_active: bool) -> bool {
        self.down && (context_active || self.toggleable)
    }

    /// `setDown(value)`: the raw state changes, then the binding reports a transition (or, when
    /// repeating, another press).
    ///
    /// `context_active` is `isConflictContextAndModifierActive()`. A toggleable binding only flips
    /// on a press whose context is active, so pressing it in a screen it does not belong to does
    /// nothing at all.
    pub fn set_down(&mut self, value: bool, context_active: bool) -> Option<KeyEvent> {
        if self.toggleable {
            if value && context_active {
                self.down = !self.down;
            }
        } else {
            self.down = value;
        }
        let state = self.is_down(context_active);
        if state == self.last_state && !(state && self.repeating) {
            return None;
        }
        let event = if state {
            KeyEvent::Down {
                again: self.last_state,
            }
        } else {
            KeyEvent::Up
        };
        self.last_state = state;
        Some(event)
    }

    /// `lastState`, which a repeating binding passes to `onKeyDown`.
    pub const fn last_state(&self) -> bool {
        self.last_state
    }
}

/// `RadialConflictContext`: the item-mode key is live with no screen open, and with the radial
/// selector open, so the selector's own key closes it again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RadialContext;

impl RadialContext {
    /// `isActive()`: `screen == null || screen instanceof GuiRadialSelector`.
    pub const fn is_active(screen_is_none: bool, screen_is_radial: bool) -> bool {
        screen_is_none || screen_is_radial
    }

    /// `conflicts(other)`: it conflicts with `IN_GAME`, `GUI` and itself.
    pub const fn conflicts(other: KeyConflictContext) -> bool {
        matches!(
            other,
            KeyConflictContext::InGame | KeyConflictContext::Gui | KeyConflictContext::Universal
        )
    }
}

/// What a binding's press decides to do; the caller performs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    /// Send a mode change for `slot`, in `shift`'s direction (`PacketModeChange`).
    ModeChange {
        /// The slot whose item steps.
        slot: EquipmentSlot,
        /// `player.isShiftKeyDown()`, which reverses the step.
        shift: bool,
    },
    /// Open the module tweaker (`PacketOpenGui(GuiType.MODULE_TWEAKER)`).
    OpenModuleTweaker,
    /// Tell the server the boost key went down or up (`MekanismClient.updateKey(kb, KeySync.BOOST)`).
    Boost(bool),
    /// Flip and save `ClientConfig.enableHUD`.
    ToggleHud,
    /// The press does nothing; the screens read the binding themselves (details, description).
    None,
}

/// What `IModeItem.isModeItem` found in the player's hands, for the mode-switch key.
///
/// `isModeItem(player, slot, false)` is a mode item that is not a radial item with radial data;
/// `isModeItem(player, slot)` is any mode item. Both are the stack's item's own answers
/// (`IModeItem.supportsSlotType`, plus the radial item's data), which package E13/E14 resolves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HandModeFacts {
    /// `isModeItem(player, MAIN_HAND, false)`.
    pub main_non_radial_mode_item: bool,
    /// `isModeItem(player, MAIN_HAND)`.
    pub main_mode_item: bool,
    /// `isModeItem(player, OFF_HAND, false)`.
    pub off_non_radial_mode_item: bool,
}

/// `handModeSwitchKey`'s press: the main hand's non-radial mode item, or, when the main hand
/// holds no mode item at all, the off hand's.
pub fn hand_mode_target(facts: HandModeFacts, shift: bool) -> KeyAction {
    if facts.main_non_radial_mode_item {
        KeyAction::ModeChange {
            slot: EquipmentSlot::MainHand,
            shift,
        }
    } else if !facts.main_mode_item && facts.off_non_radial_mode_item {
        KeyAction::ModeChange {
            slot: EquipmentSlot::OffHand,
            shift,
        }
    } else {
        KeyAction::None
    }
}

/// `handlePotentialModeItem(slot)`: the armour slot's mode item, if any. The curios fallback is
/// not ported (the integration is Mekanism's own).
pub fn armour_mode_target(slot: EquipmentSlot, holds_mode_item: bool, shift: bool) -> KeyAction {
    if holds_mode_item {
        KeyAction::ModeChange { slot, shift }
    } else {
        KeyAction::None
    }
}

/// `MekKeyHandler.isKeyPressed`: down, or the context and modifier are active and the key is
/// physically held, or the key is itself a modifier whose physical state vanilla's mapping never
/// carries.
pub fn is_key_pressed(
    down: bool,
    context_and_modifier_active: bool,
    physical_down: bool,
    key_is_modifier: bool,
) -> bool {
    down || (context_and_modifier_active && physical_down) || (key_is_modifier && physical_down)
}

/// `MekKeyHandler.isRadialPressed`: like [`is_key_pressed`], except that the radial key carries no
/// modifier, so it counts whenever its context is active, whatever other modifier is held.
pub fn is_radial_pressed(down: bool, context_active: bool, physical_down: bool) -> bool {
    down || (context_active && physical_down)
}

/// Mekanism's mod namespace for resolving registered key mappings (`ClientHost::mod_key_mapping`).
pub const MEKANISM_MOD_ID: &str = "mekanism";

/// Registers all ten Mekanism key mappings during `Hooks::register`
/// (`MekanismKeyHandler.registerKeybindings`).
pub fn register_key_mappings(registrar: &mut dyn Registrar) {
    for binding in &bindings::ALL {
        registrar.register_key_mapping(binding.registration());
    }
}

/// Resolved client handles for Mekanism's ten mod key mappings plus vanilla `key.jump` and
/// `key.sneak`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MekanismKeyHandles {
    pub hand_mode: Option<ModKeyMappingRef>,
    pub head_mode: Option<ModKeyMappingRef>,
    pub chest_mode: Option<ModKeyMappingRef>,
    pub legs_mode: Option<ModKeyMappingRef>,
    pub feet_mode: Option<ModKeyMappingRef>,
    pub details: Option<ModKeyMappingRef>,
    pub description: Option<ModKeyMappingRef>,
    pub module_tweaker: Option<ModKeyMappingRef>,
    pub boost: Option<ModKeyMappingRef>,
    pub hud: Option<ModKeyMappingRef>,
    pub jump: Option<VanillaKeyMappingRef>,
    pub sneak: Option<VanillaKeyMappingRef>,
}

fn resolve_mod_key(host: &dyn ClientHost, id: &str) -> Option<ModKeyMappingRef> {
    match host.mod_key_mapping(MEKANISM_MOD_ID, id) {
        Ok(handle) => Some(handle),
        Err(ModKeyRefusal::Unavailable) => None,
        Err(error) => {
            log::warn!("Mekanism: key mapping '{MEKANISM_MOD_ID}:{id}' unavailable ({error:?})");
            None
        }
    }
}

fn resolve_vanilla_key(host: &dyn ClientHost, name: &str) -> Option<VanillaKeyMappingRef> {
    match host.vanilla_key_mapping(name) {
        Ok(handle) => Some(handle),
        Err(MappingError::Unavailable) => None,
        Err(error) => {
            log::warn!("Mekanism: vanilla key mapping '{name}' unavailable ({error:?})");
            None
        }
    }
}

fn read_mod_down(host: &dyn ClientHost, mapping: Option<ModKeyMappingRef>) -> bool {
    let Some(handle) = mapping else {
        return false;
    };
    match handle.is_down(host) {
        Ok(down) => down,
        Err(ModKeyRefusal::Unavailable) => false,
        Err(error) => {
            log::debug!("Mekanism: mod key mapping read failed ({error:?})");
            false
        }
    }
}

fn read_vanilla_down(host: &dyn ClientHost, mapping: Option<VanillaKeyMappingRef>) -> bool {
    let Some(handle) = mapping else {
        return false;
    };
    match handle.is_down(host) {
        Ok(down) => down,
        Err(MappingError::Unavailable) => false,
        Err(error) => {
            log::debug!("Mekanism: vanilla key mapping read failed ({error:?})");
            false
        }
    }
}

impl MekanismKeyHandles {
    /// Resolves all ten Mekanism key mappings plus vanilla `key.jump` and `key.sneak` from `host`.
    pub fn resolve(host: &dyn ClientHost) -> Self {
        Self {
            hand_mode: resolve_mod_key(host, bindings::HAND_MODE.id),
            head_mode: resolve_mod_key(host, bindings::HEAD_MODE.id),
            chest_mode: resolve_mod_key(host, bindings::CHEST_MODE.id),
            legs_mode: resolve_mod_key(host, bindings::LEGS_MODE.id),
            feet_mode: resolve_mod_key(host, bindings::FEET_MODE.id),
            details: resolve_mod_key(host, bindings::DETAILS.id),
            description: resolve_mod_key(host, bindings::DESCRIPTION.id),
            module_tweaker: resolve_mod_key(host, bindings::MODULE_TWEAKER.id),
            boost: resolve_mod_key(host, bindings::BOOST.id),
            hud: resolve_mod_key(host, bindings::HUD.id),
            jump: resolve_vanilla_key(host, "key.jump"),
            sneak: resolve_vanilla_key(host, "key.sneak"),
        }
    }

    /// Reads the current raw held state of every tracked binding from `host`.
    pub fn sample(&self, host: &dyn ClientHost) -> KeyInputSnapshot {
        KeyInputSnapshot {
            hand_mode: read_mod_down(host, self.hand_mode),
            head_mode: read_mod_down(host, self.head_mode),
            chest_mode: read_mod_down(host, self.chest_mode),
            legs_mode: read_mod_down(host, self.legs_mode),
            feet_mode: read_mod_down(host, self.feet_mode),
            module_tweaker: read_mod_down(host, self.module_tweaker),
            boost: read_mod_down(host, self.boost),
            hud: read_mod_down(host, self.hud),
            jump: read_vanilla_down(host, self.jump),
            sneak: read_vanilla_down(host, self.sneak),
        }
    }
}

/// Raw pressed state of every gameplay binding polled on one client tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyInputSnapshot {
    pub hand_mode: bool,
    pub head_mode: bool,
    pub chest_mode: bool,
    pub legs_mode: bool,
    pub feet_mode: bool,
    pub module_tweaker: bool,
    pub boost: bool,
    pub hud: bool,
    pub jump: bool,
    pub sneak: bool,
}

/// Player equipment facts supplied to [`MekanismKeyRuntime::poll_raw`] / [`MekanismKeyRuntime::poll_host`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyPollContext {
    /// Local player UUID (keyed in `ClientSession`'s `KeySync` mirror).
    pub player_uuid: u128,
    /// Whether shift is held (`player.isShiftKeyDown()` or `key.sneak`).
    pub shift_down: bool,
    /// Hand mode-item facts (`IModeItem.isModeItem`).
    pub hand_mode: HandModeFacts,
    /// Whether `[head, chest, legs, feet]` hold a mode-switching armour item.
    pub armor_mode_items: [bool; 4],
}

/// Edge-triggered outputs emitted for one client tick.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyPollOutput {
    /// `PacketKey` transitions to send to the server (`KEY_ASCEND`, `KEY_BOOST`), emitted ONLY on
    /// edge transitions (never repeated while held).
    pub key_packets: Vec<KeyPacket>,
    /// Edge-triggered press actions (`ModeChange`, `OpenModuleTweaker`, `ToggleHud`).
    pub actions: Vec<KeyAction>,
    /// Whether jump/ascend is currently held.
    pub ascending: bool,
    /// Whether descend/sneak is currently held.
    pub descending: bool,
    /// Whether boost is currently held while playing.
    pub boost_down: bool,
}

/// Stateful client key-binding runtime combining edge-triggered [`MekKeyBinding`] state machines
/// with [`ClientSession`]'s `KeySync` mirror (`MekanismKeyHandler` + `MekanismClient.updateKey`).
///
/// Holding any key emits its transition **exactly once** on press (never per tick while held),
/// and releases cleanly when let go or when a GUI screen opens (`!host.playing()`).
#[derive(Clone, Debug, Default)]
pub struct MekanismKeyRuntime {
    handles: Option<MekanismKeyHandles>,
    session: ClientSession,
    hand_mode: MekKeyBinding,
    head_mode: MekKeyBinding,
    chest_mode: MekKeyBinding,
    legs_mode: MekKeyBinding,
    feet_mode: MekKeyBinding,
    module_tweaker: MekKeyBinding,
    hud: MekKeyBinding,
}

impl MekanismKeyRuntime {
    /// Creates a fresh runtime with no resolved handles yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Resolves and caches key mapping handles from `host` (`client_setup` or first tick).
    pub fn resolve_handles(&mut self, host: &dyn ClientHost) -> MekanismKeyHandles {
        let handles = MekanismKeyHandles::resolve(host);
        self.handles = Some(handles);
        handles
    }

    /// Cached handles, if resolved.
    pub fn handles(&self) -> Option<&MekanismKeyHandles> {
        self.handles.as_ref()
    }

    /// The client session holding the synced key mirror.
    pub fn session(&self) -> &ClientSession {
        &self.session
    }

    /// Mutable access to the client session (for `join` / `leave` / `reset`).
    pub fn session_mut(&mut self) -> &mut ClientSession {
        &mut self.session
    }

    /// Resets all edge-triggered bindings and clears the synced key mirror (`MekanismClient.reset`).
    pub fn reset(&mut self) {
        self.session.reset();
        self.hand_mode = MekKeyBinding::new();
        self.head_mode = MekKeyBinding::new();
        self.chest_mode = MekKeyBinding::new();
        self.legs_mode = MekKeyBinding::new();
        self.feet_mode = MekKeyBinding::new();
        self.module_tweaker = MekKeyBinding::new();
        self.hud = MekKeyBinding::new();
    }

    /// Polls `host` for all Mekanism and vanilla movement/mode keys and returns edge-triggered
    /// packets and actions for this tick.
    pub fn poll_host(&mut self, host: &dyn ClientHost, mut ctx: KeyPollContext) -> KeyPollOutput {
        let handles = match self.handles {
            Some(h) => h,
            None => self.resolve_handles(host),
        };
        let input = handles.sample(host);
        let screen_open = !host.playing();
        if input.sneak || host.modifiers().shift() {
            ctx.shift_down = true;
        }
        self.poll_raw(screen_open, input, ctx)
    }

    /// Pure edge-triggered polling step given raw key states and screen-open flag.
    pub fn poll_raw(
        &mut self,
        screen_open: bool,
        input: KeyInputSnapshot,
        ctx: KeyPollContext,
    ) -> KeyPollOutput {
        let mut output = KeyPollOutput {
            key_packets: Vec::new(),
            actions: Vec::new(),
            ascending: input.jump,
            descending: input.sneak || ctx.shift_down,
            boost_down: !screen_open && input.boost,
        };

        // 1. Server-synced held keys (`KeySync.ASCEND`, `KeySync.BOOST`):
        //    `ClientSession::update_key` emits `Some(true)` once on press and `Some(false)` once
        //    on release or screen open — never repeating while held.
        if let Some(add) =
            self.session
                .update_key(ctx.player_uuid, KEY_ASCEND, input.jump, screen_open)
        {
            output.key_packets.push(KeyPacket {
                key: KEY_ASCEND,
                add,
            });
        }
        if let Some(add) =
            self.session
                .update_key(ctx.player_uuid, KEY_BOOST, input.boost, screen_open)
        {
            output.key_packets.push(KeyPacket {
                key: KEY_BOOST,
                add,
            });
            output.actions.push(KeyAction::Boost(add));
        }

        // 2. Edge-triggered press actions (`MekKeyBinding`: no repeat while held).
        let in_game = !screen_open;
        let is_fresh_press =
            |event: Option<KeyEvent>| matches!(event, Some(KeyEvent::Down { again: false }));

        if is_fresh_press(self.hand_mode.set_down(input.hand_mode, in_game)) {
            let action = hand_mode_target(ctx.hand_mode, ctx.shift_down);
            if action != KeyAction::None {
                output.actions.push(action);
            }
        }
        let armor_slots = [
            (EquipmentSlot::Head, 0, input.head_mode),
            (EquipmentSlot::Chest, 1, input.chest_mode),
            (EquipmentSlot::Legs, 2, input.legs_mode),
            (EquipmentSlot::Feet, 3, input.feet_mode),
        ];
        let armor_bindings = [
            &mut self.head_mode,
            &mut self.chest_mode,
            &mut self.legs_mode,
            &mut self.feet_mode,
        ];
        for ((slot, idx, raw_down), binding) in armor_slots.into_iter().zip(armor_bindings) {
            if is_fresh_press(binding.set_down(raw_down, in_game)) {
                let action = armour_mode_target(slot, ctx.armor_mode_items[idx], ctx.shift_down);
                if action != KeyAction::None {
                    output.actions.push(action);
                }
            }
        }
        if is_fresh_press(self.module_tweaker.set_down(input.module_tweaker, in_game)) {
            output.actions.push(KeyAction::OpenModuleTweaker);
        }
        if is_fresh_press(self.hud.set_down(input.hud, in_game)) {
            output.actions.push(KeyAction::ToggleHud);
        }

        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ten_bindings_keep_mekanisms_keys_and_contexts() {
        // `MekanismKeyHandler`'s field initialisers.
        let keys: Vec<(&str, &str, Context)> = bindings::ALL
            .iter()
            .map(|b| (b.id, b.key, b.context))
            .collect();
        assert_eq!(
            keys,
            vec![
                ("mode_switch", "key.keyboard.n", Context::Radial),
                ("head_mode", "key.keyboard.v", Context::InGame),
                ("chest_mode", "key.keyboard.g", Context::InGame),
                ("legs_mode", "key.keyboard.j", Context::InGame),
                ("feet_mode", "key.keyboard.b", Context::InGame),
                ("details", "key.keyboard.left.shift", Context::Gui),
                ("description", "key.keyboard.left.alt", Context::Gui),
                ("module_tweaker", "key.keyboard.backslash", Context::InGame),
                ("key_boost", "key.keyboard.left.control", Context::InGame),
                ("key_hud", "key.keyboard.h", Context::InGame),
            ]
        );
    }

    #[test]
    fn a_binding_becomes_a_key_registration() {
        let registration = bindings::HEAD_MODE.registration();
        assert_eq!(registration.id, "head_mode");
        assert_eq!(registration.label, "key.mekanism.head_mode");
        assert_eq!(registration.key, "key.keyboard.v");
        assert_eq!(registration.category, "key.categories.mekanism.main");
        assert_eq!(registration.context, KeyConflictContext::InGame);
        // The radial context is universal on its own; `RadialContext` narrows it.
        assert_eq!(
            bindings::HAND_MODE.registration().context,
            KeyConflictContext::Universal
        );
    }

    #[test]
    fn a_plain_binding_reports_one_press_and_one_release() {
        let mut binding = MekKeyBinding::new();
        assert_eq!(
            binding.set_down(true, true),
            Some(KeyEvent::Down { again: false })
        );
        // Held: no second report.
        assert_eq!(binding.set_down(true, true), None);
        assert_eq!(binding.set_down(false, true), Some(KeyEvent::Up));
        assert_eq!(binding.set_down(false, true), None);
    }

    #[test]
    fn a_repeating_binding_fires_while_held() {
        let mut binding = MekKeyBinding::new().repeating();
        assert_eq!(
            binding.set_down(true, true),
            Some(KeyEvent::Down { again: false })
        );
        assert_eq!(
            binding.set_down(true, true),
            Some(KeyEvent::Down { again: true })
        );
        assert_eq!(binding.set_down(false, true), Some(KeyEvent::Up));
    }

    #[test]
    fn a_toggleable_binding_flips_and_stays_held() {
        let mut binding = MekKeyBinding::new().toggleable();
        assert_eq!(
            binding.set_down(true, true),
            Some(KeyEvent::Down { again: false })
        );
        // Releasing the physical key does not clear a toggle.
        assert!(binding.is_down(true));
        assert_eq!(binding.set_down(false, true), None);
        assert!(binding.is_down(true));
        // Pressing again flips it off.
        assert_eq!(binding.set_down(true, true), Some(KeyEvent::Up));
        assert!(!binding.is_down(true));
    }

    #[test]
    fn a_toggleable_binding_ignores_a_press_in_the_wrong_context() {
        let mut binding = MekKeyBinding::new().toggleable();
        assert_eq!(binding.set_down(true, false), None);
        assert!(!binding.is_down(false));
        // A toggleable binding stays "down" once toggled even where its context is inactive.
        let mut binding = MekKeyBinding::new().toggleable();
        binding.set_down(true, true);
        assert!(binding.is_down(false));
    }

    #[test]
    fn a_plain_binding_is_not_held_outside_its_context() {
        let mut binding = MekKeyBinding::new();
        // The state is recorded, but `isDown` is false while the context is inactive, so no
        // press is reported yet.
        assert_eq!(binding.set_down(true, false), None);
        // Entering the context with the key held reports it.
        assert_eq!(
            binding.set_down(true, true),
            Some(KeyEvent::Down { again: false })
        );
    }

    #[test]
    fn the_radial_context_is_the_world_or_the_selector_itself() {
        assert!(RadialContext::is_active(true, false));
        assert!(RadialContext::is_active(false, true));
        assert!(!RadialContext::is_active(false, false));
        assert!(RadialContext::conflicts(KeyConflictContext::InGame));
        assert!(RadialContext::conflicts(KeyConflictContext::Gui));
        assert!(RadialContext::conflicts(KeyConflictContext::Universal));
    }

    #[test]
    fn the_mode_key_steps_the_main_hand_first() {
        let facts = HandModeFacts {
            main_non_radial_mode_item: true,
            main_mode_item: true,
            off_non_radial_mode_item: true,
        };
        assert_eq!(
            hand_mode_target(facts, false),
            KeyAction::ModeChange {
                slot: EquipmentSlot::MainHand,
                shift: false
            }
        );
        assert_eq!(
            hand_mode_target(facts, true),
            KeyAction::ModeChange {
                slot: EquipmentSlot::MainHand,
                shift: true
            }
        );
    }

    #[test]
    fn the_mode_key_falls_through_to_the_off_hand_only_when_the_main_hand_holds_no_mode_item() {
        // An empty main hand and an off-hand mode item: the off hand steps.
        assert_eq!(
            hand_mode_target(
                HandModeFacts {
                    main_non_radial_mode_item: false,
                    main_mode_item: false,
                    off_non_radial_mode_item: true,
                },
                false
            ),
            KeyAction::ModeChange {
                slot: EquipmentSlot::OffHand,
                shift: false
            }
        );
        // A radial mode item in the main hand is not a *non-radial* item, but it still blocks the
        // off hand: the radial menu owns that press.
        assert_eq!(
            hand_mode_target(
                HandModeFacts {
                    main_non_radial_mode_item: false,
                    main_mode_item: true,
                    off_non_radial_mode_item: true,
                },
                false
            ),
            KeyAction::None
        );
        // No mode item anywhere: nothing happens.
        assert_eq!(
            hand_mode_target(HandModeFacts::default(), false),
            KeyAction::None
        );
    }

    #[test]
    fn an_armour_slot_steps_its_own_mode_item() {
        assert_eq!(
            armour_mode_target(EquipmentSlot::Chest, true, true),
            KeyAction::ModeChange {
                slot: EquipmentSlot::Chest,
                shift: true
            }
        );
        assert_eq!(
            armour_mode_target(EquipmentSlot::Chest, false, false),
            KeyAction::None
        );
    }

    #[test]
    fn a_held_key_reads_as_pressed_when_its_context_becomes_active() {
        // `isKeyPressed` falls back to the physical key so a press that never reached the mapping
        // still counts.
        assert!(is_key_pressed(true, false, false, false));
        assert!(is_key_pressed(false, true, true, false));
        assert!(!is_key_pressed(false, true, false, false));
        // Java's third branch wants `KeyModifier.isKeyCodeModifier(key)`, so a non-modifier key
        // that is not down and whose context is inactive is not pressed; a modifier key is.
        assert!(!is_key_pressed(false, false, true, false));
        assert!(
            is_key_pressed(false, false, true, true),
            "a modifier key itself"
        );
        assert!(!is_key_pressed(false, false, false, true));
    }

    #[test]
    fn the_radial_key_counts_while_its_own_context_is_active() {
        // A held radial key counts with no modifier to satisfy, and a press that never reached
        // the mapping counts only while the radial context is active (so a screen the selector
        // does not own can still take the key).
        assert!(is_radial_pressed(true, false, false));
        assert!(is_radial_pressed(false, true, true));
        assert!(!is_radial_pressed(false, false, true));
        assert!(!is_radial_pressed(false, true, false));
    }

    #[test]
    fn register_key_mappings_registers_all_ten_bindings_in_order() {
        struct KeyMod;
        #[mod_api::__subscriptions]
        impl mod_api::Hooks for KeyMod {
            fn register(&self, r: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
                register_key_mappings(r);
            }
        }

        mod_api::testing::run_parts(&[mod_api::ModEntry::new("mekanism", Box::new(KeyMod))])
            .expect("all 10 Mekanism key mappings pass Sunrise registrar validation");
        let ids: Vec<&str> = bindings::ALL.iter().map(|b| b.id).collect();
        assert_eq!(
            ids,
            vec![
                "mode_switch",
                "head_mode",
                "chest_mode",
                "legs_mode",
                "feet_mode",
                "details",
                "description",
                "module_tweaker",
                "key_boost",
                "key_hud",
            ]
        );
    }

    #[test]
    fn holding_sync_and_action_keys_emits_exactly_one_transition_with_no_per_tick_spam() {
        const PLAYER: u128 = 0xfeed_beef;
        let mut runtime = MekanismKeyRuntime::new();
        let ctx = KeyPollContext {
            player_uuid: PLAYER,
            shift_down: false,
            hand_mode: HandModeFacts {
                main_non_radial_mode_item: true,
                main_mode_item: true,
                off_non_radial_mode_item: false,
            },
            armor_mode_items: [true, true, true, true],
        };

        let held = KeyInputSnapshot {
            hand_mode: true,
            chest_mode: true,
            module_tweaker: true,
            hud: true,
            boost: true,
            jump: true,
            ..KeyInputSnapshot::default()
        };

        // Tick 1: each held key emits its transition ONCE.
        let first = runtime.poll_raw(false, held, ctx);
        assert_eq!(
            first.key_packets,
            vec![
                KeyPacket {
                    key: KEY_ASCEND,
                    add: true,
                },
                KeyPacket {
                    key: KEY_BOOST,
                    add: true,
                },
            ]
        );
        assert_eq!(
            first.actions,
            vec![
                KeyAction::Boost(true),
                KeyAction::ModeChange {
                    slot: EquipmentSlot::MainHand,
                    shift: false,
                },
                KeyAction::ModeChange {
                    slot: EquipmentSlot::Chest,
                    shift: false,
                },
                KeyAction::OpenModuleTweaker,
                KeyAction::ToggleHud,
            ]
        );

        // Ticks 2..=6 while holding the exact same keys: ZERO packets, ZERO duplicate actions.
        for _ in 0..5 {
            let repeat = runtime.poll_raw(false, held, ctx);
            assert!(
                repeat.key_packets.is_empty(),
                "must not spam key packets while held"
            );
            assert!(
                repeat.actions.is_empty(),
                "must not spam actions while held"
            );
            assert!(repeat.ascending);
            assert!(repeat.boost_down);
        }

        // Opening a screen releases synced held keys ONCE without a key-up event.
        let screen = runtime.poll_raw(true, held, ctx);
        assert_eq!(
            screen.key_packets,
            vec![
                KeyPacket {
                    key: KEY_ASCEND,
                    add: false,
                },
                KeyPacket {
                    key: KEY_BOOST,
                    add: false,
                },
            ]
        );
        assert_eq!(screen.actions, vec![KeyAction::Boost(false)]);
        assert!(!screen.boost_down);

        // Staying in the screen emits nothing further.
        let screen_again = runtime.poll_raw(true, held, ctx);
        assert!(screen_again.key_packets.is_empty());
        assert!(screen_again.actions.is_empty());

        // Releasing keys and pressing HUD once more triggers ToggleHud cleanly once.
        let released = runtime.poll_raw(false, KeyInputSnapshot::default(), ctx);
        assert!(released.key_packets.is_empty());
        assert!(released.actions.is_empty());
        let repress = runtime.poll_raw(
            false,
            KeyInputSnapshot {
                hud: true,
                ..KeyInputSnapshot::default()
            },
            ctx,
        );
        assert_eq!(repress.actions, vec![KeyAction::ToggleHud]);

        // Reset forgets key sync state cleanly.
        runtime.reset();
        assert!(!runtime.session().keys().has(PLAYER, KEY_ASCEND));
        assert!(!runtime.session().keys().has(PLAYER, KEY_BOOST));
    }
}
