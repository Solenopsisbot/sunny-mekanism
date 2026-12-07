// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's item predicates (`mekanism.common.item.predicate`).
//!
//! A predicate is a `minecraft:data_component_predicate` a loot table or a recipe can name: vanilla
//! reads it against a stack's components and this crate supplies the answer. Both of Mekanism's are
//! about what a stack carries — a canteen full of paste, a module container with every module at its
//! maximum — so they read the components package A9 owns.

use mekanism_api::resource::LargeResourceStack;
use mod_api::{FluidKey, FluidResource};

/// `MekanismItemPredicates.FULL_CANTEEN`: `mekanism:full_canteen`.
pub const FULL_CANTEEN: &str = "mekanism:full_canteen";

/// `MekanismItemPredicates.MAXED_MODULE_CONTAINER_ITEM`: `mekanism:maxed_module_container`.
pub const MAXED_MODULE_CONTAINER: &str = "mekanism:maxed_module_container";

/// The nutritional paste fluid (`MekanismFluids.NUTRITIONAL_PASTE`).
pub const NUTRITIONAL_PASTE: &str = "mekanism:nutritional_paste";

/// The full-canteen predicate (`FullCanteenItemPredicate`).
///
/// Matches a stack whose canteen tanks all hold a full tank of nutritional paste. Java's version reads
/// `ContainerType.FLUID.getAttachedContents(stack)` and requires the list to be non-empty, every tank
/// at `gear.canteenMaxStorage`, and every tank's fluid to be the paste — so an item with no fluid tanks
/// at all does not match.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FullCanteenItemPredicate;

impl FullCanteenItemPredicate {
    /// Whether the canteen's `tanks` satisfy the predicate (`matches`).
    ///
    /// The predicate names the paste by its registry id and the tanks carry fluid keys, so the caller
    /// resolves one to the other; `capacity` is `gear.canteenMaxStorage`.
    pub fn matches(
        tanks: &[LargeResourceStack<FluidResource>],
        paste: FluidKey,
        capacity: i64,
    ) -> bool {
        if tanks.is_empty() {
            return false;
        }
        tanks.iter().all(|tank| {
            tank.amount() == capacity
                && tank
                    .resource()
                    .and_then(|fluid| fluid.fluid().key())
                    .is_some_and(|fluid| fluid == paste)
        })
    }

    /// The rule itself, over tanks already described as `(fluid id, amount)` (`matches`): a
    /// non-empty list whose every tank is full and holds [`NUTRITIONAL_PASTE`].
    pub fn matches_tanks<'a>(
        tanks: impl IntoIterator<Item = (Option<&'a str>, i64)>,
        capacity: i64,
    ) -> bool {
        let mut any = false;
        for (fluid, amount) in tanks {
            any = true;
            if amount != capacity || fluid != Some(NUTRITIONAL_PASTE) {
                return false;
            }
        }
        any
    }
}

/// One installed module of a module container (`IModule`), as the predicate needs it.
pub trait InstalledModule {
    /// How many of this module are installed (`getInstalledCount`).
    fn installed_count(&self) -> u32;

    /// The most that can be (`getUntypedData().getMaxStackSize()`).
    fn max_stack_size(&self) -> u32;
}

/// A module container as the predicate reads it (`IModuleContainer`).
///
/// Package E15 owns the container; the predicate needs only the module types it holds and the modules
/// themselves.
pub trait ModuleContainer {
    /// Whether the container holds every module type `item` supports (`moduleTypes()
    /// .containsAll(IModuleHelper.getSupported(item))`).
    fn holds_all_supported(&self, item: &str) -> bool;

    /// The installed modules (`modules()`).
    fn modules(&self) -> Vec<Box<dyn InstalledModule>>;
}

/// The maxed-module-container predicate (`MaxedModuleContainerItemPredicate`).
///
/// Matches a module container that holds every module type its item supports and has every installed
/// module at its maximum stack size. Java also requires the stack's item to *be* a module container,
/// which is why [`Self::matches`] takes the container rather than a stack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MaxedModuleContainerItemPredicate;

impl MaxedModuleContainerItemPredicate {
    /// Whether `container` is a fully populated container of `item` (`matches`).
    pub fn matches(item: &str, container: &dyn ModuleContainer) -> bool {
        if !container.holds_all_supported(item) {
            return false;
        }
        container
            .modules()
            .iter()
            .all(|module| module.installed_count() == module.max_stack_size())
    }
}
