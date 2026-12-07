// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's module system, MekaSuit and Meka-Tool (`mekanism.common.content.gear`,
//! `content.gear.mekasuit`, `item.gear.ItemMekaSuitArmor` and `item.gear.ItemMekaTool`).
//!
//! Package E15 of the Mekanism → Sunrise port. Package A3 ([`mekanism_api::gear`]) already owns
//! the *declaration* half of the module system — [`ModuleData`](mekanism_api::gear::ModuleData),
//! the config types and codecs, the [`CustomModule`](mekanism_api::gear::CustomModule) behaviour
//! trait, the [`AnyModule`](mekanism_api::gear::AnyModule) and
//! [`ModuleContainer`](mekanism_api::gear::ModuleContainer) views and the
//! [`ModuleHelper`](mekanism_api::gear::ModuleHelper) contract. This crate is the *implementation*
//! half: the installed module ([`module::Module`]), the container that holds them
//! ([`container::InstalledModules`]), how either is written into an item's
//! `mekanism:module_container` component ([`component`]), the
//! [`ModuleHelper`](mekanism_api::gear::ModuleHelper) itself ([`helper`]), the modules Mekanism
//! registers ([`registry`]), the MekaSuit module behaviours ([`mekasuit`]) and the two items'
//! server-side logic ([`item`]).
//!
//! Calls into systems another package owns are marked `// LATER(<package>)` naming the package in
//! `docs/mekanism-map.md` §4 that fills them in; things the mod API cannot express yet carry a
//! `// GAP(#<issue>)` and a row in `docs/gaps/port-e15.md`.

pub mod blasting;
pub mod component;
pub mod container;
pub mod damage;
pub mod dispense;
pub mod helper;
pub mod interfaces;
pub mod item;
pub mod lang;
pub mod mekasuit;
pub mod module;
pub mod registry;
pub mod shared;

/// Java's `Mth.ceil(float)`: `(int) Math.ceil(value)`, which truncates `NaN` to 0.
pub fn ceil_f32(value: f32) -> i32 {
    value.ceil() as i32
}

/// Java's `Mth.ceil(double)`.
pub fn ceil_f64(value: f64) -> i32 {
    value.ceil() as i32
}

#[cfg(test)]
mod tests;

pub use component::{ModuleContainerCodec, ModuleContainerDecode};
pub use container::InstalledModules;
pub use helper::Helper;
pub use module::{InstalledModuleData, Module};
pub use registry::{ModuleEntryRef, Modules};
pub use shared::{ColorModulationUnit, EnergyUnit, SimpleEnchantmentAwareUnit};
