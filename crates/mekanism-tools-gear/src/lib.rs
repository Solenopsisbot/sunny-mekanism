// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's tools and armour (`mekanism.common.item.gear`) and the Meka-Tool's modules
//! (`mekanism.common.content.gear.mekatool`).
//!
//! Package E14 of the Mekanism → Sunrise port. The module *system* is E15's
//! ([`mekanism_gear`]): its registry rows, [`Module`](mekanism_gear::Module), the container an
//! item carries ([`InstalledModules`](mekanism_gear::InstalledModules)) and its codec. This crate
//! is the content that plugs into it: the nine module types the Meka-Tool adds ([`mekatool`], with
//! their rows in [`registry`]), and the items themselves.
//!
//! The items fall into three groups:
//!
//! - **charged or fuelled gear** — the atomic disassembler, electric bow, flamethrower, canteen,
//!   jetpack, scuba tank and free runners. Their bar shows a container that package A9 stores on
//!   the stack, and [`mekanism_items`] already owns the bar maths ([`EnergizedBar`] and the
//!   container types), so each item here is its declaration, its modes and the numbers its
//!   behaviour uses;
//! - **armour** — the hazmat suit, the scuba mask and the two armored variants, whose facts are an
//!   equipment slot, a material and (for the hazmat suit) a radiation-shielding ratio;
//! - **the HDPE elytra**, whose facts are entirely component data.
//!
//! A Java item class is a declaration (`Item.Properties` components, stack size, rarity, attack
//! attributes) plus `@Override`s. In Sunrise a declaration is [`mod_api::Item`] and the overrides
//! are an [`ItemPart`](mod_api::ItemPart), so each `gear/*.rs` file holds the declaration, the
//! pure behaviour (mode stepping, energy costs, bar shapes) with tests, and the part for the
//! moments the mod API covers.
//!
//! Calls into systems another package owns are marked `// LATER(<package>)`; things the mod API
//! cannot express yet carry a row in `docs/gaps/port-e14.md`.

pub mod declar;
pub mod gear;
pub mod lang;
pub mod mekatool;
pub mod registry;

#[cfg(test)]
mod tests;

pub use declar::{ArmorPiece, ComponentPatch, declare, description, encoded};
pub use gear::{
    AtomicDisassembler, Canteen, DisassemblerMode, ElectricBow, FLAME_ENTITY_ID, FLAMETHROWER_ID,
    FlameEntity, FlameHandles, FlamePart, FlameProjectileState, FlameRegistrationError,
    FlameSpawnOutcome, Flamethrower, FlamethrowerMode, FlamethrowerPart, FlamethrowerTickOutcome,
    FreeRunners, GearAttributes, HazmatSuit, HdpeElytra, Jetpack, ScubaMask, ScubaTank,
};
pub use mekatool::{AttackDamage, BlastRadius, ExcavationMode, ExcavationRange, FarmingRadius};
pub use registry::Modules;

/// Java's `Mth.ceil(float)`: `(int) Math.ceil(value)`, which truncates `NaN` to 0.
pub fn ceil_f32(value: f32) -> i32 {
    value.ceil() as i32
}
