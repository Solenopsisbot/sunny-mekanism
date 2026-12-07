// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `IJetpackItem` and `JetpackMode`: the jetpack contract and its flight maths.
//!
//! The mode maths is Mekanism's own (`IJetpackItem.handleJetpackMotion`,
//! `getPlayerJetpackMode`), ported as a pure function over the values vanilla's `Player` would have
//! handed over, so it can be tested without a player: [`JetpackMotion`] carries the motion, look and
//! up vectors and the four player facts the Java reads, and [`handle_jetpack_motion`] returns the
//! motion to set and whether the fall distance resets.

use crate::interfaces::mode::{ModeComponent, SerializedMode};
use mekanism_api::IncrementalEnum;
use mekanism_capabilities::ITEM_ENERGY;
use mekanism_util::item_access::for_entity_slot;
use mod_api::java_math;
use mod_api::{
    EntityRef, EquipmentSlot, ItemPlace, ItemStack, Overanswered, ServerHost, TransactionContext,
    TransactionError, Vec3,
};

/// A jetpack's mode (`IJetpackItem.JetpackMode`), in declaration order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JetpackMode {
    Normal = 0,
    Hover = 1,
    Vector = 2,
    Disabled = 3,
}

impl JetpackMode {
    /// All four modes in ordinal order.
    pub const ALL: [Self; 4] = [Self::Normal, Self::Hover, Self::Vector, Self::Disabled];

    /// The language key naming the mode (`MekanismLang.JETPACK_*`).
    pub const fn lang_key(self) -> &'static str {
        match self {
            Self::Normal => crate::lang::JETPACK_NORMAL,
            Self::Hover => crate::lang::JETPACK_HOVER,
            Self::Vector => crate::lang::JETPACK_VECTOR,
            Self::Disabled => crate::lang::JETPACK_DISABLED,
        }
    }

    /// The serialized name (`StringRepresentable.getSerializedName`): the lower-case variant name.
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Hover => "hover",
            Self::Vector => "vector",
            Self::Disabled => "disabled",
        }
    }

    /// Parses [`Self::serialized_name`].
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.serialized_name() == name)
    }

    /// The HUD icon (`mekanism:hud/jetpack_normal`, `jetpack_hover`, `jetpack_vector`,
    /// `jetpack_off`).
    pub const fn hud_icon(self) -> &'static str {
        match self {
            Self::Normal => "mekanism:hud/jetpack_normal",
            Self::Hover => "mekanism:hud/jetpack_hover",
            Self::Vector => "mekanism:hud/jetpack_vector",
            Self::Disabled => "mekanism:hud/jetpack_off",
        }
    }

    /// The mode icon (`IHasModeIcon.getModeIcon`: `mekanism:mode/jetpack_normal`, …).
    pub const fn mode_icon(self) -> &'static str {
        match self {
            Self::Normal => "mekanism:mode/jetpack_normal",
            Self::Hover => "mekanism:mode/jetpack_hover",
            Self::Vector => "mekanism:mode/jetpack_vector",
            Self::Disabled => "mekanism:mode/jetpack_off",
        }
    }
}

/// The component this mode lives in (`MekanismDataComponents.JETPACK_MODE`).
pub const JETPACK_MODE: ModeComponent<JetpackMode> = ModeComponent::new("mekanism:jetpack_mode");

impl SerializedMode for JetpackMode {
    fn serialized_name(&self) -> &'static str {
        JetpackMode::serialized_name(*self)
    }

    fn from_serialized_name(name: &str) -> Option<Self> {
        JetpackMode::from_serialized_name(name)
    }
}

impl IncrementalEnum for JetpackMode {
    fn value_count() -> usize {
        Self::ALL.len()
    }

    fn by_index(index: usize) -> Self {
        // `ByIdMap.continuous(..., OutOfBoundsStrategy.ZERO)` clamps to the first mode.
        Self::ALL.get(index).copied().unwrap_or(Self::Normal)
    }

    fn ordinal(self) -> usize {
        self as usize
    }
}

/// The player facts `IJetpackItem.handleJetpackMotion` reads, as values.
///
/// `ascending` is the caller's ascending check (its own key mapping), `descending` vanilla's
/// `Player.isDescending()`, and `on_ground_or_sleeping` `CommonPlayerTickHandler
/// .isOnGroundOrSleeping`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JetpackMotion {
    /// `Player.getDeltaMovement()`.
    pub motion: Vec3,
    /// `Player.getLookAngle()`.
    pub look: Vec3,
    /// `Player.getUpVector(1F)`.
    pub up: Vec3,
    /// `Player.isFallFlying()`.
    pub fall_flying: bool,
    /// `Player.isShiftKeyDown()`.
    pub shift: bool,
    /// The ascending check's answer.
    pub ascending: bool,
    /// `Player.isDescending()`.
    pub descending: bool,
    /// `CommonPlayerTickHandler.isOnGroundOrSleeping(player)`.
    pub on_ground_or_sleeping: bool,
}

/// What `handleJetpackMotion` leaves behind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JetpackMotionResult {
    /// The motion to set (`player.addDeltaMovement` or `player.setDeltaMovement`).
    pub motion: Vec3,
    /// Whether the fall distance resets (`handleJetpackMotion`'s return value).
    pub reset_fall_distance: bool,
}

/// `Vec3.add`: component-wise, in Java's order.
fn add(left: Vec3, right: Vec3) -> Vec3 {
    Vec3::new(left.x + right.x, left.y + right.y, left.z + right.z)
}

/// `Vec3.subtract`: component-wise, in Java's order.
fn subtract(left: Vec3, right: Vec3) -> Vec3 {
    Vec3::new(left.x - right.x, left.y - right.y, left.z - right.z)
}

/// `Vec3.scale`: each component times `factor`, in Java's order.
fn scale(vector: Vec3, factor: f64) -> Vec3 {
    Vec3::new(vector.x * factor, vector.y * factor, vector.z * factor)
}

/// The vertical damping of a jetpack's thrust (`IJetpackItem.getVerticalCoefficient`):
/// `Math.min(1, Math.exp(-currentYVelocity))`.
///
/// Java's `Math.exp` is `StrictMath`-backed and machine-exact, so this goes through the engine's
/// own Java `Math` path rather than the platform `f64::exp`, whose last bit can differ.
pub fn vertical_coefficient(current_y_velocity: f64) -> f64 {
    1.0_f64.min(java_math::exp(-current_y_velocity))
}

/// Applies one tick of jetpack thrust (`IJetpackItem.handleJetpackMotion`).
///
/// A shift-held `Vector` jetpack falls back to `Normal`, as Java does. `Fall` is never a mode of its
/// own: `Normal` keeps 8% of the horizontal motion and `Hover` replaces the motion outright, while
/// `Normal`, `Vector` and the elytra branch add their delta to the current motion.
pub fn handle_jetpack_motion(
    mode: JetpackMode,
    thrust: f64,
    input: JetpackMotion,
) -> JetpackMotionResult {
    let motion = input.motion;
    let mode = if mode == JetpackMode::Vector && input.shift {
        JetpackMode::Normal
    } else {
        mode
    };
    if matches!(mode, JetpackMode::Normal | JetpackMode::Vector) && input.fall_flying {
        // Elytra flight: push along the look vector and pull towards it.
        let forward = input.look;
        let drag = scale(subtract(scale(forward, 1.5), motion), 0.5);
        let delta = add(scale(forward, thrust), drag);
        return JetpackMotionResult {
            motion: add(motion, delta),
            reset_fall_distance: false,
        };
    }
    let coefficient = vertical_coefficient(motion.y);
    match mode {
        JetpackMode::Normal => JetpackMotionResult {
            motion: add(
                motion,
                Vec3::new(0.08 * motion.x, thrust * coefficient, 0.08 * motion.z),
            ),
            reset_fall_distance: true,
        },
        JetpackMode::Vector => {
            let thrust_vec = scale(input.up, thrust);
            JetpackMotionResult {
                motion: add(
                    motion,
                    Vec3::new(thrust_vec.x, thrust_vec.y * coefficient, thrust_vec.z),
                ),
                reset_fall_distance: true,
            }
        }
        JetpackMode::Hover => JetpackMotionResult {
            motion: hover_motion(motion, thrust, &input),
            reset_fall_distance: true,
        },
        JetpackMode::Disabled => JetpackMotionResult {
            motion,
            reset_fall_distance: true,
        },
    }
}

/// The `Hover` branch of `handleJetpackMotion`: it holds altitude, rising or falling by at most
/// `thrust` a tick and never past `±2 * thrust`.
fn hover_motion(motion: Vec3, thrust: f64, input: &JetpackMotion) -> Vec3 {
    let ascending = input.ascending;
    let descending = input.descending;
    if ascending == descending {
        if motion.y > 0.0 {
            Vec3::new(motion.x, (motion.y - thrust).max(0.0), motion.z)
        } else if motion.y < 0.0 && !input.on_ground_or_sleeping {
            Vec3::new(motion.x, (motion.y + thrust).min(0.0), motion.z)
        } else {
            motion
        }
    } else if ascending {
        Vec3::new(motion.x, (motion.y + thrust).min(2.0 * thrust), motion.z)
    } else if input.on_ground_or_sleeping {
        motion
    } else {
        Vec3::new(motion.x, (motion.y - thrust).max(-2.0 * thrust), motion.z)
    }
}

/// The mode a player's jetpack actually flies in this tick (`IJetpackItem.getPlayerJetpackMode`):
/// a spectator, a disabled jetpack and a `Hover` jetpack on the ground with no input all answer
/// `Disabled`.
pub fn get_player_jetpack_mode(
    mode: JetpackMode,
    spectator: bool,
    ascending: bool,
    descending: bool,
    on_ground_or_sleeping: bool,
) -> JetpackMode {
    if !spectator && mode != JetpackMode::Disabled {
        if mode == JetpackMode::Hover {
            if (ascending && !descending) || !on_ground_or_sleeping {
                return mode;
            }
        } else if ascending {
            return mode;
        }
    }
    JetpackMode::Disabled
}

/// A worn jetpack (`IJetpackItem`).
pub trait JetpackItem: Send + Sync {
    /// Whether this stack has fuel to fly with (`canUseJetpack`).
    fn can_use_jetpack(&self, host: &mut dyn ServerHost, place: &ItemPlace) -> bool;

    /// The stack's mode (`getJetpackMode`).
    fn jetpack_mode(&self, stack: &ItemStack) -> JetpackMode;

    /// Burns fuel for one tick (`useJetpackFuel`) and returns the thrust it bought; `0.0` when the
    /// stack had none to give.
    fn use_jetpack_fuel(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        place: &ItemPlace,
    ) -> Result<f64, TransactionError<Overanswered>>;
}

/// The chest slot as a place, which is where a jetpack is worn
/// (`ItemAccessUtils.forEntitySlot(entity, EquipmentSlot.CHEST)`).
pub fn chest_slot(entity: EntityRef) -> ItemPlace {
    for_entity_slot(entity, EquipmentSlot::Chest)
}

/// Whether the chest slot holds a jetpack (`IJetpackItem.getJetpack`), asked through `accepts`.
///
/// Java falls back to the Curios slots when Curios is loaded; that fallback belongs to the Curios
/// integration (package F8), which asks [`chest_slot`]'s question of its own slots.
pub fn worn_jetpack(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    accepts: impl FnOnce(&mut dyn ServerHost, &ItemPlace) -> bool,
) -> Option<ItemPlace> {
    let place = chest_slot(entity);
    accepts(host, &place).then_some(place)
}

/// The chest slot's jetpack when it has fuel (`IJetpackItem.getActiveJetpack`).
///
/// Java checks a passenger first (`entity.isPassenger()`: no jetpack thrust while riding) and then
/// the player's item cooldowns; both belong to the tick handler that asks.
pub fn active_jetpack(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    is_passenger: bool,
    accepts: impl FnOnce(&mut dyn ServerHost, &ItemPlace) -> bool,
) -> Option<ItemPlace> {
    if is_passenger {
        return None;
    }
    worn_jetpack(host, entity, accepts)
}

/// Whether the stack at `place` holds any energy (`getActiveJetpack`'s fuel check).
pub fn has_energy(host: &mut dyn ServerHost, place: &ItemPlace) -> bool {
    place
        .capability(host, &ITEM_ENERGY)
        .is_some_and(|handler| handler.amount(host) > 0)
}
