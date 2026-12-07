// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `IFreeRunnerItem` and `FreeRunnerMode`: boots that prevent fall damage or boost a step.

use crate::interfaces::mode::{ModeComponent, SerializedMode};
use mekanism_api::IncrementalEnum;
use mekanism_capabilities::ITEM_ENERGY;
use mekanism_util::item_access::for_entity_slot;
use mod_api::{EntityRef, EquipmentSlot, ItemPlace, ItemStack, ServerHost};

/// A pair of free runners' mode (`IFreeRunnerItem.FreeRunnerMode`), in declaration order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FreeRunnerMode {
    /// No fall damage and a step boost.
    Normal = 0,
    /// No fall damage, no step boost.
    Safety = 1,
    /// Neither.
    Disabled = 2,
}

impl FreeRunnerMode {
    /// All three modes in ordinal order.
    pub const ALL: [Self; 3] = [Self::Normal, Self::Safety, Self::Disabled];

    /// Whether the boots take fall damage off the wearer (`preventsFallDamage`).
    pub const fn prevents_fall_damage(self) -> bool {
        matches!(self, Self::Normal | Self::Safety)
    }

    /// Whether the boots boost the wearer's step height (`providesStepBoost`).
    pub const fn provides_step_boost(self) -> bool {
        matches!(self, Self::Normal)
    }

    /// The language key naming the mode (`MekanismLang.FREE_RUNNER_*`).
    pub const fn lang_key(self) -> &'static str {
        match self {
            Self::Normal => crate::lang::FREE_RUNNER_NORMAL,
            Self::Safety => crate::lang::FREE_RUNNER_SAFETY,
            Self::Disabled => crate::lang::FREE_RUNNER_DISABLED,
        }
    }

    /// The serialized name (`StringRepresentable.getSerializedName`).
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Safety => "safety",
            Self::Disabled => "disabled",
        }
    }

    /// Parses [`Self::serialized_name`].
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.serialized_name() == name)
    }
}

/// The component this mode lives in (`MekanismDataComponents.FREE_RUNNER_MODE`).
pub const FREE_RUNNER_MODE: ModeComponent<FreeRunnerMode> =
    ModeComponent::new("mekanism:free_runner_mode");

impl SerializedMode for FreeRunnerMode {
    fn serialized_name(&self) -> &'static str {
        FreeRunnerMode::serialized_name(*self)
    }

    fn from_serialized_name(name: &str) -> Option<Self> {
        FreeRunnerMode::from_serialized_name(name)
    }
}

impl IncrementalEnum for FreeRunnerMode {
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

/// A pair of free runners (`IFreeRunnerItem`).
pub trait FreeRunnerItem: Send + Sync {
    /// The stack's mode (`getFreeRunnerMode`).
    fn free_runner_mode(&self, stack: &ItemStack) -> FreeRunnerMode;
}

/// The feet slot as a place (`ItemAccessUtils.forEntitySlot(entity, EquipmentSlot.FEET)`).
pub fn feet_slot(entity: EntityRef) -> ItemPlace {
    for_entity_slot(entity, EquipmentSlot::Feet)
}

/// The worn free runners (`IFreeRunnerItem.getFreeRunners`), asked through `accepts`.
///
/// Java falls back to the Curios slots when Curios is loaded; that fallback belongs to the Curios
/// integration (package F8).
pub fn worn_free_runners(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    accepts: impl FnOnce(&mut dyn ServerHost, &ItemPlace) -> bool,
) -> Option<ItemPlace> {
    let place = feet_slot(entity);
    accepts(host, &place).then_some(place)
}

/// The worn free runners when they hold energy (`getActiveFreeRunners`).
pub fn active_free_runners(
    host: &mut dyn ServerHost,
    entity: EntityRef,
    accepts: impl FnOnce(&mut dyn ServerHost, &ItemPlace) -> bool,
) -> Option<ItemPlace> {
    worn_free_runners(host, entity, accepts).filter(|place| has_energy(host, place))
}

/// Whether the stack at `place` holds any energy (`getActiveFreeRunners`'s fuel check).
pub fn has_energy(host: &mut dyn ServerHost, place: &ItemPlace) -> bool {
    place
        .capability(host, &ITEM_ENERGY)
        .is_some_and(|handler| handler.amount(host) > 0)
}
