// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemEnergized` and `ItemRefinedGlowstoneIngot`: a charged item, and a piglin currency.
//!
//! `ItemEnergized` is the base every Mekanism item with a charge extends: its whole job is the
//! durability bar, which shows the charge instead of damage. The charge itself is package A9's
//! `mekanism:energy` component, so the item reads the amount and its own capacity and nothing else.

use crate::item::{ComponentPatch, declare};
use mekanism_components::containers::container_type::{EnergyContainerType, storage_bar_width};
use mekanism_config::MekanismConfig;
use mod_api::{Item, ItemKey, ItemStack};

/// An item whose bar shows its charge (`ItemEnergized`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemEnergized;

impl ItemEnergized {
    /// Whether the bar shows (`isBarVisible`): a single-item stack with any charge in it.
    ///
    /// `ContainerType.ENERGY.isBarVisible` is "the container is not empty", and Java additionally
    /// requires `getMaxStackSize() == 1` so a stackable item never grows a bar.
    pub fn bar_visible(stored: i64) -> bool {
        stored > 0
    }

    /// The bar's width in `0..=13` pixels (`getBarWidth`): the charge's fraction of capacity.
    ///
    /// `ContainerType.ENERGY.getBarWidth` divides the stored amount by the capacity and rounds down,
    /// so a half-full item shows 7 pixels (`storage_bar_width(0.5) == 7`).
    pub fn bar_width(stored: i64, capacity: i64) -> i32 {
        if capacity <= 0 {
            return 0;
        }
        storage_bar_width(EnergyContainerType::divide_to_level(stored, capacity))
    }

    /// The bar's colour (`getBarColor`): `client.energyColor`, default `0x3CFE9A`.
    pub fn bar_color() -> u32 {
        MekanismConfig::client().energy_color.get() as u32
    }

    /// The bar as the `item_bar` hook wants it (`isBarVisible`/`getBarWidth`/`getBarColor`):
    /// `None` hides it, and the colour arrives opaque.
    pub fn bar(stored: i64, capacity: i64) -> Option<(i32, u32)> {
        if !Self::bar_visible(stored) {
            return None;
        }
        Some((
            Self::bar_width(stored, capacity),
            0xFF00_0000 | Self::bar_color(),
        ))
    }

    /// The item declaration `MekanismItems` registers under `id`.
    ///
    /// A charged item stacks to one. Its creative-tab entry is the full variant
    /// (`ContainerType.ENERGY.getFilledVariant`), which the creative-tab filler adds through the
    /// `build_creative_mode_tab_contents` hook.
    pub fn declaration(&self, id: &str) -> Item {
        declare(
            id,
            "minecraft:stick",
            Some(1),
            None,
            Vec::<ComponentPatch>::new(),
        )
    }

    /// The filled variant a creative tab shows (`addItems`): a stack at full charge.
    pub fn filled_variant(
        &self,
        item: ItemKey,
        capacity: i64,
    ) -> Result<ItemStack, mod_api::StackError> {
        // The container type writes its capacity into `mekanism:energy`; `getFilledVariant` leaves
        // the rest of the stack alone, so the caller passes the capacity its registration declares.
        let mut stack = ItemStack::of(item);
        stack.set(
            &mekanism_components::descriptors::ATTACHED_ENERGY,
            capacity.max(0),
        )?;
        Ok(stack)
    }
}

/// `ItemRefinedGlowstoneIngot`: refined glowstone counts as gold to a piglin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemRefinedGlowstoneIngot;

impl ItemRefinedGlowstoneIngot {
    /// Whether a piglin accepts the stack as currency (`isPiglinCurrency`): always.
    pub const fn is_piglin_currency() -> bool {
        true
    }

    /// The item declaration `MekanismItems` registers under `id`.
    pub fn declaration(&self, id: &str) -> Item {
        declare(
            id,
            "minecraft:stick",
            None,
            None,
            Vec::<ComponentPatch>::new(),
        )
    }
}
