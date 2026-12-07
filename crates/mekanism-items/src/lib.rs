// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's non-block items (`mekanism.common.item`) and their interfaces, predicates and loot
//! functions, ported to Sunrise's native mod API (`mod_api`).
//!
//! Covers package E13 of the Mekanism → Sunrise port: the `common/item` package root, plus
//! `common/item/interfaces`, `common/item/predicate` and `common/item/loot`. Block items live in
//! [`mekanism_blocks::item`] (package C2), and this crate reuses that package's contracts rather
//! than restating them:
//!
//! - [`mekanism_blocks::item::DroppableContents`] for an item whose carried contents spill when it
//!   is destroyed (`IDroppableContents`);
//! - [`mekanism_blocks::item::GuiItem`] for an item that opens a menu from the hand (`IGuiItem`);
//! - [`mekanism_blocks::item::ModeItem`] for an attachment-backed mode (`IAttachmentBasedModeItem`).
//!
//! Java items are classes with `@Override`s; a Sunrise item is data plus an
//! [`ItemPart`](mod_api::ItemPart). So each item here is split the same way the block package
//! splits its blocks:
//!
//! - a **declaration**: the components a new stack starts with, its rarity, stack size and
//!   description key ([`item`]), read by the mod's registration; and
//! - a **contract**: the part of the item's behaviour that needs a system this package does not
//!   own ([`interfaces`]), which a later package's part implements.
//!
//! Behaviour that needs no host — the mode enums, the jetpack motion maths, the bar widths, the
//! configuration-card round trip, the dictionary's tag lines, the canteen predicate — is ported
//! outright here, with unit tests whose expected values come from Mekanism's own code.
//!
//! Calls into subsystems not yet ported are marked `// LATER(<package>)` naming the package in
//! `docs/mekanism-map.md` §4 that fills them in.

pub mod interfaces;
pub mod item;
pub mod lang;
pub mod loot;
pub mod parts;
pub mod predicate;

pub use interfaces::{
    ChemicalItem, ColoredItem, ConditionalAttributes, DisplayChange, DroppableContents, FluidItem,
    FreeRunnerItem, FreeRunnerMode, GuiItem, HudProvider, JetpackItem, JetpackMode, ModeChange,
    ModeComponent, ModeItem, SerializedMode,
};
pub use item::{
    ConfiguratorMode, GaugeDropperTanks, ItemAlloy, ItemConfigurationCard, ItemConfigurator,
    ItemCraftingFormula, ItemDictionary, ItemDosimeter, ItemEnergized, ItemGaugeDropper,
    ItemGeigerCounter, ItemNetworkReader, ItemNutritionalPasteBucket, ItemPortableQIODashboard,
    ItemPortableTeleporter, ItemRefinedGlowstoneIngot, ItemRobit, ItemSeismicReader,
    ItemTierInstaller, ItemUpgrade, NetworkInfo, RadiationDose, TagKind, UpgradeHolder,
};
pub use loot::{PERSONAL_STORAGE_CONTENTS, PersonalStorageContentsLoot};
pub use parts::EnergizedBar;
pub use predicate::{
    FULL_CANTEEN, FullCanteenItemPredicate, InstalledModule, MAXED_MODULE_CONTAINER,
    MaxedModuleContainerItemPredicate, ModuleContainer,
};

#[cfg(test)]
mod tests;
