// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The tools and armour (`mekanism.common.item.gear`).
//!
//! | Mekanism file | Here | What it is |
//! |---|---|---|
//! | `ItemSpecialArmor.java` | [`special_armor`] | the base every Mekanism armour piece extends |
//! | `ItemChemicalArmor.java` | [`special_armor`] | that base plus a chemical bar |
//! | `ItemHazmatSuitArmor.java` | [`hazmat`] | the four-piece hazmat suit |
//! | `ItemScubaMask.java` | [`scuba_mask`] | a helmet that takes aqua affinity |
//! | `ItemScubaTank.java` | [`scuba_tank`] | a chestplate holding oxygen |
//! | `ItemJetpack.java` | [`jetpack`] | a chestplate holding hydrogen, and its two variants |
//! | `ItemFreeRunners.java` | [`free_runners`] | boots that step up and cushion falls |
//! | `ItemAtomicDisassembler.java` | [`atomic_disassembler`] | the multi-mode mining tool |
//! | `ItemElectricBow.java` | [`electric_bow`] | a bow that pays energy instead of arrows |
//! | `ItemFlamethrower.java` | [`flamethrower`] | a hydrogen flamethrower |
//! | `EntityFlame.java` | [`flame`] | the server flame entity spawned by the flamethrower |
//! | `ItemCanteen.java` | [`canteen`] | a canteen of nutritional paste |
//! | `MekanismItems.HDPE_REINFORCED_ELYTRA` | [`hdpe_elytra`] | the HDPE reinforced elytra |
//!
//! Two gear items are package E13's, because they live in the `common/item` package root and their
//! behaviour is the wrench's and the reader's: `ItemConfigurator` ([`mekanism_items::ItemConfigurator`])
//! and `ItemNetworkReader` ([`mekanism_items::ItemNetworkReader`]). Nothing is duplicated here.

pub mod atomic_disassembler;
pub mod attributes;
pub mod canteen;
pub mod electric_bow;
pub mod flame;
pub mod flamethrower;
pub mod free_runners;
pub mod hazmat;
pub mod hdpe_elytra;
pub mod jetpack;
pub mod scuba_mask;
pub mod scuba_tank;
pub mod special_armor;

pub use atomic_disassembler::{AtomicDisassembler, DisassemblerMode};
pub use attributes::GearAttributes;
pub use canteen::Canteen;
pub use electric_bow::ElectricBow;
pub use flame::{
    FLAME_ENTITY_ID, FlameEntity, FlameHandles, FlamePart, FlameProjectileState,
    FlameRegistrationError, FlameSpawnOutcome,
};
pub use flamethrower::{
    FLAMETHROWER_ID, Flamethrower, FlamethrowerMode, FlamethrowerPart, FlamethrowerTickOutcome,
};
pub use free_runners::FreeRunners;
pub use hazmat::HazmatSuit;
pub use hdpe_elytra::HdpeElytra;
pub use jetpack::Jetpack;
pub use scuba_mask::ScubaMask;
pub use scuba_tank::ScubaTank;
pub use special_armor::SpecialArmor;
