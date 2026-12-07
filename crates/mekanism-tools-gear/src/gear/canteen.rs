// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemCanteen`: a canteen of nutritional paste.
//!
//! Its whole behaviour is a drink gate: a right click starts drinking only when the canteen holds
//! at least one food point's worth of paste (`gear.nutritionalPasteMBPerFood`), and finishing the
//! drink fills the player's hunger up to the missing food, eating a point per paste spent. The
//! eating half needs a player's food data, which Sunrise's player handle does not yet carry
//! (`docs/gaps/port-e15.md`), so the arithmetic is here and the write waits for that API.

use crate::declar::declare;
use mekanism_api::AutomationType;
use mekanism_api::fluid::FluidResourceCodec;
use mekanism_api::transaction::manual_bypass_rate_limit;
use mekanism_components::containers::ComponentBackedAccess;
use mekanism_components::containers::resource::{
    AttachedResources, ComponentBackedResourceContainer, ComponentBackedResourceHandler,
};
use mekanism_config::MekanismConfig;
use mod_api::{ComponentId, Compound, FluidResource, Item, ItemPlace, JavaString, Rarity, Tag};
use std::sync::Arc;

/// Vanilla's `FoodConstants.MAX_FOOD`: twenty hunger points.
pub const MAX_FOOD: i32 = 20;

/// Vanilla's consume time (`Consumable.DEFAULT_CONSUME_SECONDS` × 20 ticks): 32 ticks.
pub const USE_TICKS: i32 = 32;

/// The fluid it holds (`getFluidType`): nutritional paste.
pub const FLUID: &str = "mekanism:nutritional_paste";

/// `ItemCanteen`: a drinkable canteen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Canteen;

impl Canteen {
    /// The tank's capacity in mB (`gear.canteenMaxStorage`, 64 buckets).
    pub fn capacity() -> i64 {
        MekanismConfig::gear().canteen_max_storage.get()
    }

    /// The transfer rate (`gear.canteenTransferRate`, 128 mB).
    pub fn transfer_rate() -> i32 {
        MekanismConfig::gear().canteen_transfer_rate.get()
    }

    /// How much paste one food point costs (`gear.nutritionalPasteMBPerFood`).
    pub fn paste_per_food() -> i32 {
        MekanismConfig::general()
            .nutritional_paste_mb_per_food
            .get()
    }

    /// The item declaration: one item, uncommon, a drink with vanilla's consume time.
    pub fn declaration(&self) -> Item {
        declare(
            "mekanism:canteen",
            "minecraft:stick",
            Some(1),
            Some(Rarity::Uncommon),
            vec![consumable()],
        )
    }

    /// Whether a right click starts the drink (`use`): the player can eat, and the canteen holds
    /// at least one food point's worth of paste.
    pub const fn starts_drink(can_eat: bool, extracted: i32, paste_per_food: i32) -> bool {
        can_eat && extracted == paste_per_food && paste_per_food > 0
    }

    /// How much of the missing food the canteen can cover (`finishUsingItem`):
    /// `extract(missingFood * pastePerFood) / pastePerFood`.
    pub const fn food_to_fill(extracted: i32, paste_per_food: i32) -> i32 {
        if paste_per_food <= 0 {
            0
        } else {
            extracted / paste_per_food
        }
    }

    /// The food the player is missing (`MAX_FOOD - getFoodLevel`).
    pub const fn missing_food(food_level: i32) -> i32 {
        MAX_FOOD - food_level
    }

    /// The paste a completed drink spends (`foodToFill * pastePerFood`).
    pub const fn paste_to_use(food_to_fill: i32, paste_per_food: i32) -> i32 {
        food_to_fill * paste_per_food
    }

    /// The use duration (`getUseDuration`): vanilla's consume time, 32 ticks.
    pub const fn use_ticks() -> i32 {
        USE_TICKS
    }

    /// Builds the canteen's component-backed nutritional paste tank (`MekanismItems.java`).
    pub fn fluid_handler(
        place: ItemPlace,
        automation: AutomationType,
    ) -> ComponentBackedResourceHandler<FluidResource> {
        let access = ComponentBackedAccess::new(place, None);
        ComponentBackedResourceHandler::new(access, 1, move |place, index| {
            Arc::new(ComponentBackedResourceContainer::new(
                place,
                ComponentId::new("mekanism:fluids").expect("valid component id"),
                Arc::new(FluidResourceCodec),
                Arc::new(|_| Some(AttachedResources::with_empty_slots(1))),
                index,
                Arc::new(|_, auto| !auto.is_external()),
                Arc::new(|_, _| true),
                Arc::new(|host, fluid: &FluidResource| {
                    let id = match fluid.fluid() {
                        mod_api::FluidIdentity::Resolved(key) => key.id(host),
                        mod_api::FluidIdentity::Unresolved(name) => Some(name.id().as_str()),
                        _ => None,
                    };
                    id == Some(FLUID)
                }),
                Arc::new(|_| Self::capacity()),
                Some(Box::new(manual_bypass_rate_limit(
                    || 0,
                    Self::transfer_rate,
                ))),
                None,
            ))
        })
        .with_automation_type(automation)
    }
}

/// Vanilla's `minecraft:consumable` for a drink (`Consumable` with the drink animation and no
/// effects): what gives the item its 32-tick use.
fn consumable() -> (String, Option<Tag>) {
    let mut value = Compound::new();
    value.insert(
        JavaString::from("consume_seconds"),
        Tag::Float(1.6f32.to_bits()),
    );
    value.insert(
        JavaString::from("animation"),
        Tag::String(JavaString::from("drink")),
    );
    (
        "minecraft:consumable".to_owned(),
        Some(Tag::Compound(value)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drinking_needs_a_point_of_paste_and_a_hungry_player() {
        // `GeneralConfig.nutritionalPasteMBPerFood` is 50 mB (`GeneralConfig.java:266-267`).
        assert_eq!(Canteen::paste_per_food(), 50);
        assert!(Canteen::starts_drink(true, 50, 50));
        assert!(!Canteen::starts_drink(false, 50, 50));
        assert!(!Canteen::starts_drink(true, 49, 50));
    }

    #[test]
    fn a_full_drink_fills_the_missing_food() {
        // A player at food level 6 is missing 14.
        assert_eq!(Canteen::missing_food(6), 14);
        // 700 mB of paste covers 14 food at 50 mB a point.
        assert_eq!(Canteen::food_to_fill(700, 50), 14);
        assert_eq!(Canteen::paste_to_use(14, 50), 700);
        // A partial point of paste buys nothing.
        assert_eq!(Canteen::food_to_fill(49, 50), 0);
        assert_eq!(Canteen::use_ticks(), 32);
    }
}
