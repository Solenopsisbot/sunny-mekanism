// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's non-block items (`mekanism.common.item`'s package root).
//!
//! An item in Sunrise is a declaration (`mod_api::Item`: its components, rarity, stack size and
//! template) plus an [`ItemPart`](mod_api::ItemPart) registered for it. This module carries the
//! declaration side and every piece of the behaviour that needs no host; the parts themselves
//! belong to the package that owns the moment, and each item's doc says which one.
//!
//! | Mekanism file | Here | What it is |
//! |---|---|---|
//! | `ItemAlloy.java` | [`alloy`] | an alloy ingot that upgrades a transmitter's tier |
//! | `ItemEnergized.java` | [`energized`] | the base for every item with an energy bar |
//! | `ItemRefinedGlowstoneIngot.java` | [`energized`] | a piglin currency |
//! | `ItemCraftingFormula.java` | [`formula`] | a saved crafting recipe, shown in the item's name |
//! | `ItemDictionary.java` | [`readers`] | reads a block, fluid, block entity or entity's tags |
//! | `ItemNetworkReader.java` | [`readers`] | reads a network's transmitters, buffers and throughput |
//! | `ItemSeismicReader.java` | [`readers`] | opens the seismic reader's screen |
//! | `ItemGeigerCounter.java` | [`radiation`] | a held radiation reading |
//! | `ItemDosimeter.java` | [`radiation`] | a reading of the player or the entity clicked |
//! | `ItemGaugeDropper.java` | [`containers`] | a dropper holding a fluid and a chemical |
//! | `ItemNutritionalPasteBucket.java` | [`containers`] | a drinkable bucket of nutritional paste |
//! | `ItemPortableTeleporter.java` | [`frequency`] | a teleporter bound to a frequency |
//! | `ItemPortableQIODashboard.java` | [`frequency`] | a QIO dashboard bound to a frequency |
//! | `ItemRobit.java` | [`robit`] | spawns a Robit on a chargepad |
//! | `ItemConfigurator.java` | [`configurator`] | the wrench: configure, empty, rotate |
//! | `ItemConfigurationCard.java` | [`configuration_card`] | copies a machine's settings |
//! | `ItemTierInstaller.java` | [`tier_installer`] | upgrades a block's tier |
//! | `ItemUpgrade.java` | [`upgrade`] | installs an upgrade in a machine |
//!
//! Every declaration here returns [`mod_api::Item`], which the mod's registration passes to
//! `Content::declare`; the components come from package A9's
//! [`mekanism_components::descriptors`], so a value written here is the same value a machine reads.

pub mod alloy;
pub mod configuration_card;
pub mod configurator;
pub mod containers;
pub mod energized;
pub mod formula;
pub mod frequency;
pub mod radiation;
pub mod readers;
pub mod robit;
pub mod tier_installer;
pub mod upgrade;

pub use alloy::ItemAlloy;
pub use configuration_card::ItemConfigurationCard;
pub use configurator::{ConfiguratorMode, ItemConfigurator};
pub use containers::{GaugeDropperTanks, ItemGaugeDropper, ItemNutritionalPasteBucket};
pub use energized::{ItemEnergized, ItemRefinedGlowstoneIngot};
pub use formula::ItemCraftingFormula;
pub use frequency::{ItemPortableQIODashboard, ItemPortableTeleporter};
pub use radiation::{ItemDosimeter, ItemGeigerCounter, RadiationDose};
pub use readers::{
    ItemDictionary, ItemNetworkReader, ItemSeismicReader, NetworkInfo, TagKind, border_line,
    compile_list, network_lines, tag_lines, tags_containing,
};
pub use robit::ItemRobit;
pub use tier_installer::ItemTierInstaller;
pub use upgrade::{ItemUpgrade, UpgradeHolder};

use mod_api::{Component, Item, JavaString, Rarity, Tag, Text};

/// A component patch entry a declaration applies over its template: the component's id and the
/// value to set, or `None` to remove the template's (`Item.Properties.component`). The same shape
/// package C2 uses for block items.
pub type ComponentPatch = (String, Option<Tag>);

/// A component set from a value's own encoding (`Component::encode`).
pub(crate) fn encoded<C: Component>(descriptor: &C, value: C::Value) -> ComponentPatch {
    (descriptor.id().to_owned(), Some(descriptor.encode(value)))
}

/// The `mekanism:description` line an item's tooltip shows (`MekanismDataComponents.DESCRIPTION`).
pub(crate) fn description(key: &'static str) -> ComponentPatch {
    encoded(
        &mekanism_components::descriptors::DESCRIPTION,
        Text::translate(key, Vec::new()),
    )
}

/// Builds a declaration: the item's id, the vanilla item it copies, and the facts Mekanism's
/// `Item.Properties` set.
pub(crate) fn declare(
    id: &str,
    template: &str,
    max_stack_size: Option<u8>,
    rarity: Option<Rarity>,
    components: Vec<ComponentPatch>,
) -> Item {
    // `mod_api::Item` is `#[non_exhaustive]`, so it is built from its constructor and then set.
    let mut item = Item::new(id, template);
    item.max_stack_size = max_stack_size;
    item.rarity = rarity;
    item.components = components;
    item
}

/// `TextComponentUtil.build(..., EnumColor.X, entry)`: `text` in `color`.
pub(crate) fn colored(text: Text, color: mekanism_api::text::EnumColor) -> Text {
    // `TextComponentUtil.build(EnumColor, ...)`: the colour sets the style of what follows.
    mekanism_api::text::build(&[
        mekanism_api::text::TextArg::EnumColor(color),
        mekanism_api::text::TextArg::from(text),
    ])
}

/// Vanilla's `minecraft:use_cooldown` component (`Item.Properties.useCooldown`): the seconds a use
/// costs, with no cooldown group, so the item's own stack is the group.
pub(crate) fn use_cooldown(seconds: f32) -> ComponentPatch {
    let mut value = mod_api::Compound::new();
    value.insert(JavaString::from("seconds"), Tag::Float(seconds.to_bits()));
    (
        "minecraft:use_cooldown".to_owned(),
        Some(Tag::Compound(value)),
    )
}
