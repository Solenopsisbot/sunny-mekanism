// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemElectricBow`: a bow that pays energy instead of taking arrows.
//!
//! Vanilla's bow does the shooting; the item only makes the release cost energy first, which is why
//! `releaseUsing` is a transaction around `super.releaseUsing`. Its one boolean mode is "flame":
//! fire arrows with no Flame enchantment, at a higher energy cost, and refuse to let an anvil put
//! Flame on the bow because the mode already grants it.

use crate::declar::{declare, enchantable};
use crate::gear::special_armor::stack_energy;
use crate::lang;
use mekanism_api::text::EnumColor;
use mekanism_components::containers::ComponentBackedAccess;
use mekanism_components::containers::energy::{
    ComponentBackedEnergyContainer, ComponentBackedEnergyHandler, always_allow_energy,
};
use mekanism_components::registry::descriptors;
use mekanism_config::MekanismConfig;
use mekanism_items::{DisplayChange, HudProvider, ModeChange, ModeItem};
use mod_api::{
    EquipmentSlot, Item, ItemBarEvent, ItemPart, ItemPlace, ItemStack, ItemStackView, PlayerRef,
    Rarity, ServerHost, Text, TransactionContext,
};
use std::sync::Arc;

/// The stack's fire mode (`getMode`): off when the component is missing.
pub fn mode_of(stack: &ItemStackView<'_>) -> bool {
    stack.get(&descriptors::ELECTRIC_BOW_MODE).unwrap_or(false)
}

/// `ItemElectricBow`: a charged bow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ElectricBow;

impl ElectricBow {
    /// The charge container's capacity (`gear.electricBowMaxEnergy`, 128 FE).
    pub fn capacity() -> i64 {
        MekanismConfig::gear().electric_bow_max_energy.get()
    }

    /// The energy an arrow costs (`electricBowEnergyUsage`, 1 FE), or
    /// `electricBowEnergyUsageFlame` (5 FE) in fire mode.
    pub fn arrow_cost(flame: bool) -> i32 {
        let gear = MekanismConfig::gear();
        if flame {
            gear.electric_bow_energy_usage_fire.get()
        } else {
            gear.electric_bow_energy_usage.get()
        }
    }

    /// Whether a release fires (`releaseUsing`): the charge covered the arrow *and* vanilla's own
    /// release had an arrow to shoot.
    pub const fn fires(paid: bool, shot: bool) -> bool {
        paid && shot
    }

    /// The item declaration: one item, rare, enchantable 1, fire mode off.
    pub fn declaration(&self) -> Item {
        declare(
            "mekanism:electric_bow",
            "minecraft:bow",
            Some(1),
            Some(Rarity::Rare),
            vec![
                enchantable(1),
                (
                    "mekanism:electric_bow_mode".to_owned(),
                    Some(mod_api::Tag::Byte(0)),
                ),
            ],
        )
    }

    /// The stack's charge.
    pub fn energy(stack: &ItemStack) -> i64 {
        stack_energy(stack)
    }

    /// The Flame level the bow shows (`getEnchantmentLevel`): at least 1 in fire mode, whatever the
    /// stack's own enchantments say.
    pub fn flame_level(flame: bool, own_level: u32) -> u32 {
        if flame { own_level.max(1) } else { own_level }
    }

    /// Builds the electric bow's component-backed `ITEM_ENERGY` handler (`MekanismItems.java`).
    pub fn energy_handler(place: ItemPlace) -> ComponentBackedEnergyHandler {
        let access = ComponentBackedAccess::new(place, None);
        ComponentBackedEnergyHandler::new(access, |place| {
            Arc::new(ComponentBackedEnergyContainer::new(
                place,
                always_allow_energy(),
                always_allow_energy(),
                Arc::new(|_| Self::capacity()),
                None,
                None,
            ))
        })
    }

    /// Whether the anvil may add `enchantment` (`supportsEnchantment`): never Flame (the mode
    /// grants it), never when `minecraft:enchantable` is absent, and `None` otherwise so vanilla's
    /// bow enchantment rules govern the rest (`ItemElectricBow.java:104-108`).
    pub fn supports_enchantment(enchantment: &str, enchantable: bool) -> Option<bool> {
        if enchantment == "minecraft:flame" || !enchantable {
            return Some(false);
        }
        None
    }

    /// Whether a stack change restarts a block break (`shouldCauseBlockBreakReset`): only when the
    /// item changed, because an energized item's components churn every tick.
    pub fn causes_block_break_reset(same_item: bool, same_components: bool) -> bool {
        let _ = same_components;
        !same_item
    }
}

/// The bow's bar: its charge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ElectricBowBar {
    /// The container's capacity in FE.
    pub capacity: i64,
}

#[mod_api::sunrise_part]
impl ItemPart for ElectricBowBar {
    fn item_bar(&self, _: &dyn mod_api::ClientHost, event: &mut ItemBarEvent<'_>) {
        *event.bar =
            mekanism_items::ItemEnergized::bar(ElectricBow::energy(event.stack), self.capacity);
    }
}

/// The bow's part: its enchantment rules and its block-break comparison.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ElectricBowPart;

#[mod_api::sunrise_part]
impl ItemPart for ElectricBowPart {
    fn supports_enchantment(
        &self,
        _host: &dyn mod_api::Host,
        event: &mut mod_api::SupportsEnchantmentEvent<'_>,
    ) -> Option<bool> {
        let enchanted = event.stack.get(&crate::declar::ENCHANTABLE).is_some();
        ElectricBow::supports_enchantment(event.enchantment, enchanted)
    }

    /// `shouldCauseBlockBreakReset`: ignore the components an energized item always changes.
    fn should_cause_block_break_reset(
        &self,
        _: &dyn mod_api::ClientHost,
        event: &mut mod_api::ShouldCauseBlockBreakResetEvent<'_>,
    ) {
        let held = event.held;
        let same_item = held.is_some_and(|held| held.item() == event.stack.item());
        let same_components = held.is_some_and(|held| held.same_components(event.stack));
        event.reset = ElectricBow::causes_block_break_reset(same_item, same_components);
    }
}

impl HudProvider for ElectricBow {
    /// `addHUDStrings`: the fire mode (`MekanismLang.FIRE_MODE` with `OnOff`).
    fn add_hud_strings(&self, lines: &mut Vec<Text>, stack: &ItemStack, _slot: EquipmentSlot) {
        lines.push(fire_mode_line(mode_of(&ItemStackView::from_stack(stack))));
    }
}

/// The fire-mode line: `MekanismLang.FIRE_MODE` with `on`/`off`, pink.
pub fn fire_mode_line(flame: bool) -> Text {
    crate::declar::colored(
        Text::translate(
            lang::FIRE_MODE,
            vec![Text::translate(
                crate::gear::scuba_tank::on_off_key(flame),
                Vec::new(),
            )],
        ),
        EnumColor::Pink,
    )
}

impl ModeItem for ElectricBow {
    fn mode_component(&self) -> &'static str {
        "mekanism:electric_bow_mode"
    }

    fn mode_tooltip(&self) -> &'static str {
        lang::FIRE_MODE
    }
}

impl ModeChange for ElectricBow {
    /// `changeMode`: an odd scroll step toggles fire mode.
    fn change_mode(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        place: &ItemPlace,
        _player: PlayerRef,
        shift: i32,
        _display: DisplayChange,
    ) -> Result<(), mod_api::ItemPlaceEditError> {
        if shift.abs() % 2 == 0 {
            return Ok(());
        }
        let Some(new_state) = place.with_stack(host, |stack| !mode_of(&stack)) else {
            return Ok(());
        };
        mekanism_items::interfaces::mode::set_held_mode(
            host,
            tx,
            place,
            &descriptors::ELECTRIC_BOW_MODE,
            new_state,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fire_mode_costs_five_energy_a_shot_instead_of_one() {
        // `electricBowEnergyUsage` 1, `electricBowEnergyUsageFlame` 5.
        assert_eq!(ElectricBow::arrow_cost(false), 1);
        assert_eq!(ElectricBow::arrow_cost(true), 5);
    }

    #[test]
    fn a_shot_needs_both_the_charge_and_an_arrow() {
        assert!(ElectricBow::fires(true, true));
        assert!(!ElectricBow::fires(false, true));
        assert!(!ElectricBow::fires(true, false));
    }

    #[test]
    fn fire_mode_grants_flame_but_the_anvil_may_not_add_it() {
        assert_eq!(ElectricBow::flame_level(true, 0), 1);
        assert_eq!(ElectricBow::flame_level(true, 2), 2);
        assert_eq!(ElectricBow::flame_level(false, 0), 0);
        assert_eq!(
            ElectricBow::supports_enchantment("minecraft:flame", true),
            Some(false)
        );
        assert_eq!(
            ElectricBow::supports_enchantment("minecraft:power", true),
            None
        );
        assert_eq!(
            ElectricBow::supports_enchantment("minecraft:power", false),
            Some(false)
        );
    }
}
