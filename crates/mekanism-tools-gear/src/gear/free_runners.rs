// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemFreeRunners`: the boots that step up and cushion a fall.
//!
//! Like the jetpack, the item is a mode, a charge and (for the armored variant) a material: the
//! step-up and the fall-damage reduction happen in the player-tick handler
//! (`CommonPlayerTickHandler`), the movement-efficiency modifier is here. Its three modes are
//! `normal`, `safety` (no fall damage, still energy) and `disabled`.

use crate::declar::{ArmorPiece, ENCHANTABLE, declare, equippable};
use crate::gear::special_armor::stack_energy;
use crate::lang;
use mekanism_api::text::EnumColor;
use mekanism_components::containers::ComponentBackedAccess;
use mekanism_components::containers::energy::{
    ComponentBackedEnergyContainer, ComponentBackedEnergyHandler, always_allow_energy,
};
use mekanism_config::MekanismConfig;
use mekanism_items::interfaces::free_runner::{FREE_RUNNER_MODE, FreeRunnerItem, FreeRunnerMode};
use mekanism_items::{DisplayChange, HudProvider, ModeChange, ModeItem};
use mekanism_util::unit_display::get_energy_display;
use mod_api::{
    AttributeModifier, AttributeOperation, EquipmentSlot, EquipmentSlotGroup, Host, Identifier,
    Item, ItemBarEvent, ItemPart, ItemPlace, ItemStack, PlayerRef, Rarity, ServerHost,
    ShouldCauseBlockBreakResetEvent, SupportsEnchantmentEvent, Text, TransactionContext,
};
use std::sync::Arc;

/// The equipment asset the plain boots draw with (`MekanismEquipmentAssets.FREE_RUNNERS`).
pub const ASSET: &str = "mekanism:free_runners";

/// The equipment asset the armored boots draw with (`ARMORED_FREE_RUNNERS`).
pub const ARMORED_ASSET: &str = "mekanism:armored_free_runners";

/// The movement-efficiency modifier's id (`Mekanism.rl("free_runners")`).
pub const MODIFIER_ID: &str = "mekanism:free_runners";

/// The armor modifier's id (`EquipmentSlotGroup.FEET`, `minecraft:armor.boots`).
pub const ARMOR_ID: &str = "minecraft:armor.boots";
/// The toughness modifier's id.
pub const TOUGHNESS_ID: &str = "minecraft:armor_toughness.boots";
/// The knockback resistance modifier's id.
pub const KNOCKBACK_ID: &str = "minecraft:knockback_resistance.boots";

/// `ItemFreeRunners`: boots with a charge and a mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FreeRunners {
    /// Whether this is the armored variant (`free_runners_armored`).
    pub armored: bool,
}

impl FreeRunners {
    /// The plain boots (`MekanismItems.FREE_RUNNERS`).
    pub const PLAIN: Self = Self { armored: false };
    /// The armored boots (`MekanismItems.ARMORED_FREE_RUNNERS`).
    pub const ARMORED: Self = Self { armored: true };

    /// The charge container's capacity (`gear.freeRunnerMaxEnergy`, 430 FE).
    pub fn capacity() -> i64 {
        MekanismConfig::gear().free_runner_max_energy.get()
    }

    /// The energy one cushioned fall costs (`gear.freeRunnerFallEnergyCost`, 1 FE).
    pub fn fall_energy_cost() -> i32 {
        MekanismConfig::gear().free_runner_fall_energy_cost.get()
    }

    /// The fraction of fall damage the boots remove (`gear.freeRunnerFallDamageRatio`, 1.0).
    pub fn fall_damage_ratio() -> f32 {
        MekanismConfig::gear().free_runner_fall_damage_ratio.get()
    }

    /// The variant's registry id.
    pub const fn id(self) -> &'static str {
        if self.armored {
            "mekanism:free_runners_armored"
        } else {
            "mekanism:free_runners"
        }
    }

    /// The variant's equipment asset.
    pub const fn asset(self) -> &'static str {
        if self.armored { ARMORED_ASSET } else { ASSET }
    }

    /// The item declaration: one item, rare, worn on the feet, mode normal.
    pub fn declaration(self) -> Item {
        declare(
            self.id(),
            "minecraft:leather_boots",
            Some(1),
            Some(Rarity::Rare),
            vec![
                (
                    "mekanism:free_runner_mode".to_owned(),
                    Some(mod_api::Tag::String(mod_api::JavaString::from(
                        FreeRunnerMode::Normal.serialized_name(),
                    ))),
                ),
                equippable(ArmorPiece::Boots, self.asset()),
            ],
        )
    }

    /// The armor points the armored variant adds (`armoredFreeRunnerArmor`; the plain boots add
    /// none).
    pub fn armor_points(self) -> i32 {
        if self.armored {
            MekanismConfig::startup().armored_free_runner_armor.get()
        } else {
            0
        }
    }

    /// The toughness the armored variant adds (`armoredFreeRunnerToughness`).
    pub fn toughness(self) -> f32 {
        if self.armored {
            MekanismConfig::startup()
                .armored_free_runner_toughness
                .get()
        } else {
            0.0
        }
    }

    /// The knockback resistance the armored variant adds (`armoredFreeRunnerKnockbackResistance`).
    pub fn knockback_resistance(self) -> f32 {
        if self.armored {
            MekanismConfig::startup()
                .armored_free_runner_knockback_resistance
                .get()
        } else {
            0.0
        }
    }

    /// The movement-efficiency modifier `adjustAttributes` adds while the mode is `normal`:
    /// `+1` on `minecraft:movement_efficiency` in the feet slot.
    pub fn movement_efficiency(mode: FreeRunnerMode) -> Option<AttributeModifier> {
        (mode == FreeRunnerMode::Normal).then(|| {
            AttributeModifier::new(
                Identifier::parse(MODIFIER_ID).expect("static modifier id"),
                1.0,
                AttributeOperation::AddValue,
            )
        })
    }

    /// The armour modifiers the armored variant grants
    /// (`MekanismArmorMaterials.armoredFreeRunners`).
    pub fn attributes(self) -> Vec<(Identifier, AttributeModifier, EquipmentSlotGroup)> {
        if !self.armored {
            return Vec::new();
        }
        let modifier = |name: &str, amount: f64| {
            AttributeModifier::new(
                Identifier::parse(name).expect("static modifier id"),
                amount,
                AttributeOperation::AddValue,
            )
        };
        vec![
            (
                Identifier::parse("minecraft:armor").expect("static attribute id"),
                modifier(ARMOR_ID, f64::from(self.armor_points())),
                EquipmentSlotGroup::Feet,
            ),
            (
                Identifier::parse("minecraft:armor_toughness").expect("static attribute id"),
                modifier(TOUGHNESS_ID, f64::from(self.toughness())),
                EquipmentSlotGroup::Feet,
            ),
            (
                Identifier::parse("minecraft:knockback_resistance").expect("static attribute id"),
                modifier(KNOCKBACK_ID, f64::from(self.knockback_resistance())),
                EquipmentSlotGroup::Feet,
            ),
        ]
    }
    /// Builds the free runners' component-backed `ITEM_ENERGY` handler (`MekanismItems.java`).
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
}

/// The boots' bar: their charge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FreeRunnersBar {
    /// The container's capacity in FE.
    pub capacity: i64,
}

#[mod_api::sunrise_part]
impl ItemPart for FreeRunnersBar {
    fn item_bar(&self, _: &dyn mod_api::ClientHost, event: &mut ItemBarEvent<'_>) {
        *event.bar = mekanism_items::ItemEnergized::bar(stack_energy(event.stack), self.capacity);
    }

    fn supports_enchantment(
        &self,
        _host: &dyn Host,
        event: &mut SupportsEnchantmentEvent<'_>,
    ) -> Option<bool> {
        if event.stack.get(&ENCHANTABLE).is_none() {
            Some(false)
        } else {
            None
        }
    }

    fn should_cause_block_break_reset(
        &self,
        _: &dyn mod_api::ClientHost,
        event: &mut ShouldCauseBlockBreakResetEvent<'_>,
    ) {
        if event
            .held
            .is_some_and(|held| held.item() == event.stack.item())
        {
            event.reset = false;
        }
    }
}

impl FreeRunnerItem for FreeRunners {
    fn free_runner_mode(&self, stack: &ItemStack) -> FreeRunnerMode {
        stack
            .get(&FREE_RUNNER_MODE)
            .unwrap_or(FreeRunnerMode::Normal)
    }
}

impl HudProvider for FreeRunners {
    fn add_hud_strings(&self, lines: &mut Vec<Text>, stack: &ItemStack, slot: EquipmentSlot) {
        if slot != EquipmentSlot::Feet {
            return;
        }
        let mode = stack
            .get(&FREE_RUNNER_MODE)
            .unwrap_or(FreeRunnerMode::Normal);
        lines.push(crate::declar::colored(
            Text::translate(
                lang::FREE_RUNNERS_MODE,
                vec![Text::translate(mode.lang_key(), Vec::new())],
            ),
            EnumColor::Gray,
        ));
        lines.push(stored_line(stack_energy(stack)));
    }
}

/// The stored line (`MekanismLang.FREE_RUNNERS_STORED` with `EnergyDisplay.of(handler, false)`):
/// the charge, not its capacity, because the wearer's HUD should not jump while sneaking.
pub fn stored_line(stored: i64) -> Text {
    crate::declar::colored(
        Text::translate(
            lang::FREE_RUNNERS_STORED,
            vec![
                crate::declar::colored(get_energy_display(stored, false), EnumColor::BrightGreen),
                Text::translate(lang::GENERIC_STORED, Vec::new()),
            ],
        ),
        EnumColor::Gray,
    )
}

impl ModeItem for FreeRunners {
    fn mode_component(&self) -> &'static str {
        "mekanism:free_runner_mode"
    }

    fn mode_tooltip(&self) -> &'static str {
        lang::FREE_RUNNERS_MODE
    }
}

impl ModeChange for FreeRunners {
    /// `changeMode`: step the mode by `shift` and write it.
    fn change_mode(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        place: &ItemPlace,
        _player: PlayerRef,
        shift: i32,
        _display: DisplayChange,
    ) -> Result<(), mod_api::ItemPlaceEditError> {
        let Some(current) = place.with_stack(host, |stack| {
            stack
                .get(&FREE_RUNNER_MODE)
                .unwrap_or(FreeRunnerMode::Normal)
        }) else {
            return Ok(());
        };
        let new_mode = mekanism_api::IncrementalEnum::adjust(current, shift as isize);
        if new_mode == current {
            return Ok(());
        }
        mekanism_items::interfaces::mode::set_held_mode(
            host,
            tx,
            place,
            &FREE_RUNNER_MODE,
            new_mode,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movement_efficiency_comes_from_normal_mode_only() {
        // `adjustAttributes`: only `FreeRunnerMode.NORMAL` adds it.
        assert!(FreeRunners::movement_efficiency(FreeRunnerMode::Normal).is_some());
        assert!(FreeRunners::movement_efficiency(FreeRunnerMode::Safety).is_none());
        assert!(FreeRunners::movement_efficiency(FreeRunnerMode::Disabled).is_none());
        let modifier = FreeRunners::movement_efficiency(FreeRunnerMode::Normal).unwrap();
        assert_eq!(modifier.amount, 1.0);
        assert_eq!(modifier.id.as_str(), "mekanism:free_runners");
    }

    #[test]
    fn the_fall_defaults_are_mekanism_defaults() {
        // `GearConfig`: fallEnergyCost 1, fallDamageReductionRatio 1, capacity 430.
        assert_eq!(FreeRunners::fall_energy_cost(), 1);
        assert_eq!(FreeRunners::fall_damage_ratio(), 1.0);
        assert_eq!(
            MekanismConfig::gear()
                .free_runner_max_energy
                .default_value(),
            430
        );
    }
}
