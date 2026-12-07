// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemJetpack`: the chestplate that holds hydrogen and pushes the wearer around.
//!
//! The flight maths is package E13's (`IJetpackItem.handleJetpackMotion`,
//! [`mekanism_items::interfaces::jetpack`]); what this module owns is the item: its hydrogen tank,
//! the four modes, the fuel one tick costs (`0.15 * extracted(1)`) and, for the armored variant,
//! the armour points and toughness its `ArmorMaterial` gives it. The tick that spends the fuel and
//! moves the player belongs to the player-tick handler, as in Mekanism
//! (`CommonPlayerTickHandler`), and the HUD lines to the overlay.

use crate::declar::{ArmorPiece, ENCHANTABLE, declare, equippable};
use crate::gear::special_armor::ChemicalArmor;
use crate::lang;
use mekanism_api::AutomationType;
use mekanism_api::chemical::{ChemicalResource, ChemicalResourceCodec};
use mekanism_api::text::EnumColor;
use mekanism_api::transaction::manual_bypass_rate_limit;
use mekanism_components::containers::ComponentBackedAccess;
use mekanism_components::containers::resource::{
    AttachedResources, ComponentBackedResourceContainer, ComponentBackedResourceHandler,
};
use mekanism_config::MekanismConfig;
use mekanism_items::interfaces::jetpack::{JETPACK_MODE, JetpackItem, JetpackMode};
use mekanism_items::{ChemicalItem, DisplayChange, HudProvider, ModeChange, ModeItem};
use mod_api::{
    AttributeModifier, AttributeOperation, ComponentId, EquipmentSlot, EquipmentSlotGroup, Host,
    Identifier, Item, ItemBarEvent, ItemPart, ItemPlace, ItemStack, Overanswered, PlayerRef,
    Rarity, ResourceHandler, ServerHost, SupportsEnchantmentEvent, Text, TransactionContext,
    TransactionError,
};
use std::sync::Arc;

/// The equipment asset the plain jetpack draws with (`MekanismEquipmentAssets.JETPACK`).
pub const ASSET: &str = "mekanism:jetpack";

/// The equipment asset the armored jetpack draws with (`ARMORED_JETPACK`).
pub const ARMORED_ASSET: &str = "mekanism:armored_jetpack";

/// The chemical it burns (`getChemicalType`): hydrogen.
pub const CHEMICAL: &str = "mekanism:hydrogen";

/// What one unit of hydrogen is worth to the thrust (`0.15 * extract(fuel, 1)`).
pub const FUEL_PER_UNIT: f64 = 0.15;

/// The armour's modifier ids, as vanilla's `ArmorMaterial.createAttributes` names them.
pub const ARMOR_ID: &str = "minecraft:armor.chestplate";
/// The toughness modifier's id.
pub const TOUGHNESS_ID: &str = "minecraft:armor_toughness.chestplate";
/// The knockback resistance modifier's id.
pub const KNOCKBACK_ID: &str = "minecraft:knockback_resistance.chestplate";

/// `ItemJetpack`: a hydrogen jetpack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Jetpack {
    /// Whether this is the armored variant (`jetpack_armored`).
    pub armored: bool,
}

impl Jetpack {
    /// The plain jetpack (`MekanismItems.JETPACK`).
    pub const PLAIN: Self = Self { armored: false };
    /// The armored jetpack (`MekanismItems.ARMORED_JETPACK`).
    pub const ARMORED: Self = Self { armored: true };

    /// The tank's capacity in mB (`gear.jetpackCapacity`, 24 buckets).
    pub fn capacity() -> i64 {
        MekanismConfig::gear().jetpack_capacity.get()
    }

    /// The fill rate the creative-tab variant uses (`gear.jetpackFillRate`).
    pub fn fill_rate() -> i32 {
        MekanismConfig::gear().jetpack_fill_rate.get()
    }

    /// The variant's registry id.
    pub const fn id(self) -> &'static str {
        if self.armored {
            "mekanism:jetpack_armored"
        } else {
            "mekanism:jetpack"
        }
    }

    /// The variant's equipment asset.
    pub const fn asset(self) -> &'static str {
        if self.armored { ARMORED_ASSET } else { ASSET }
    }

    /// The item declaration: one item, rare, worn on the chest, holding hydrogen, mode normal.
    pub fn declaration(self) -> Item {
        declare(
            self.id(),
            "minecraft:leather_chestplate",
            Some(1),
            Some(Rarity::Rare),
            vec![
                equippable(ArmorPiece::Chestplate, self.asset()),
                (
                    "mekanism:jetpack_mode".to_owned(),
                    Some(mod_api::Tag::String(mod_api::JavaString::from(
                        JetpackMode::Normal.serialized_name(),
                    ))),
                ),
            ],
        )
    }

    /// The fuel one tick of thrust spends for `units` extracted (`useJetpackFuel`): `0.15` each.
    pub const fn fuel_for_units(units: u32) -> f64 {
        FUEL_PER_UNIT * units as f64
    }

    /// The armor points the variant adds (`startup.gear.armored_jetpack.armor`; the plain jetpack
    /// adds none).
    pub fn armor_points(self) -> i32 {
        if self.armored {
            MekanismConfig::startup().armored_jetpack_armor.get()
        } else {
            0
        }
    }

    /// The toughness the armored variant adds (`armored_jetpack_toughness`).
    pub fn toughness(self) -> f32 {
        if self.armored {
            MekanismConfig::startup().armored_jetpack_toughness.get()
        } else {
            0.0
        }
    }

    /// The knockback resistance the armored variant adds (`armored_jetpack_knockback_resistance`).
    pub fn knockback_resistance(self) -> f32 {
        if self.armored {
            MekanismConfig::startup()
                .armored_jetpack_knockback_resistance
                .get()
        } else {
            0.0
        }
    }

    /// The armour modifiers this variant grants (`MekanismArmorMaterials.armoredJetpack`), in the
    /// chest slot.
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
                EquipmentSlotGroup::Chest,
            ),
            (
                Identifier::parse("minecraft:armor_toughness").expect("static attribute id"),
                modifier(TOUGHNESS_ID, f64::from(self.toughness())),
                EquipmentSlotGroup::Chest,
            ),
            (
                Identifier::parse("minecraft:knockback_resistance").expect("static attribute id"),
                modifier(KNOCKBACK_ID, f64::from(self.knockback_resistance())),
                EquipmentSlotGroup::Chest,
            ),
        ]
    }
    /// Builds the jetpack's component-backed hydrogen tank (`MekanismItems.java`): internal storage
    /// (external fill up to `jetpackFillRate`, no external extraction), capacity `jetpackCapacity`,
    /// accepting only `mekanism:hydrogen`.
    ///
    /// Pass `AutomationType::External` for the `ITEM_CHEMICALS` item capability and
    /// `AutomationType::Manual` for flight fuel consumption (`ItemJetpack.java:75`).
    pub fn chemical_handler(
        place: ItemPlace,
        automation: AutomationType,
    ) -> ComponentBackedResourceHandler<ChemicalResource> {
        let access = ComponentBackedAccess::new(place, None);
        ComponentBackedResourceHandler::new(access, 1, move |place, index| {
            Arc::new(ComponentBackedResourceContainer::new(
                place,
                ComponentId::new("mekanism:chemicals").expect("valid component id"),
                Arc::new(ChemicalResourceCodec),
                Arc::new(|_| Some(AttachedResources::with_empty_slots(1))),
                index,
                Arc::new(|_, auto| !auto.is_external()),
                Arc::new(|_, _| true),
                Arc::new(|_, chem: &ChemicalResource| chem.id().as_str() == CHEMICAL),
                Arc::new(|_| Self::capacity()),
                Some(Box::new(manual_bypass_rate_limit(|| 0, Self::fill_rate))),
                None,
            ))
        })
        .with_automation_type(automation)
    }
}

/// The jetpack's bar and enchantment rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JetpackPart {
    /// The tank's capacity in mB.
    pub capacity: i64,
}

#[mod_api::sunrise_part]
impl ItemPart for JetpackPart {
    fn item_bar(&self, host: &dyn mod_api::ClientHost, event: &mut ItemBarEvent<'_>) {
        *event.bar = ChemicalArmor::stack_bar(host, event.stack, self.capacity);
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
}

impl ChemicalItem for Jetpack {
    fn chemical_type(&self) -> &'static str {
        CHEMICAL
    }
}

impl JetpackItem for Jetpack {
    /// `canUseJetpack`: the tank holds hydrogen (`ChemicalUtils.hasChemicalOfType`).
    fn can_use_jetpack(&self, host: &mut dyn ServerHost, place: &ItemPlace) -> bool {
        let handler = Self::chemical_handler(place.clone(), AutomationType::Manual);
        mekanism_items::interfaces::chemical::has_chemical_of_type(host, &handler, CHEMICAL)
    }

    /// `getJetpackMode`: the stack's `mekanism:jetpack_mode`, normal when missing.
    fn jetpack_mode(&self, stack: &ItemStack) -> JetpackMode {
        stack.get(&JETPACK_MODE).unwrap_or(JetpackMode::Normal)
    }

    /// `useJetpackFuel`: burn one unit and answer the thrust it bought, `0.0` when dry.
    fn use_jetpack_fuel(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        place: &ItemPlace,
    ) -> Result<f64, TransactionError<Overanswered>> {
        let handler = Self::chemical_handler(place.clone(), AutomationType::Manual);
        let Some(fuel) = ChemicalResource::parse(CHEMICAL) else {
            return Ok(0.0);
        };
        let extracted = handler.extract(host, tx, &fuel, 1)?;
        Ok(Self::fuel_for_units(extracted))
    }
}

impl HudProvider for Jetpack {
    fn add_hud_strings(&self, lines: &mut Vec<Text>, stack: &ItemStack, slot: EquipmentSlot) {
        if slot != EquipmentSlot::Chest {
            return;
        }
        lines.push(mode_line(
            stack.get(&JETPACK_MODE).unwrap_or(JetpackMode::Normal),
        ));
        lines.push(stored_line(
            ChemicalArmor::stored(stack),
            Self::capacity().max(1),
        ));
    }
}

/// The mode's HUD line (`MekanismLang.JETPACK_MODE` with the mode's own name).
pub fn mode_line(mode: JetpackMode) -> Text {
    crate::declar::colored(
        Text::translate(
            lang::JETPACK_MODE,
            vec![Text::translate(mode.lang_key(), Vec::new())],
        ),
        EnumColor::DarkGray,
    )
}

/// The stored line (`MekanismLang.JETPACK_STORED` with `String.format("%.0f", 100 * stored / capacity)`).
pub fn stored_line(stored: i64, capacity: i64) -> Text {
    let percent = format!("{:.0}", 100.0 * stored as f64 / capacity as f64);
    crate::declar::colored(
        Text::translate(
            lang::JETPACK_STORED,
            vec![
                crate::declar::colored(Text::literal(stored.to_string()), EnumColor::Orange),
                Text::literal(percent),
            ],
        ),
        EnumColor::DarkGray,
    )
}

impl ModeItem for Jetpack {
    fn mode_component(&self) -> &'static str {
        "mekanism:jetpack_mode"
    }

    fn mode_tooltip(&self) -> &'static str {
        lang::JETPACK_MODE
    }
}

impl ModeChange for Jetpack {
    /// `changeMode`: step the mode by `shift` and write it. The overlay message is the client's
    /// (E12); this half is the write.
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
            stack.get(&JETPACK_MODE).unwrap_or(JetpackMode::Normal)
        }) else {
            return Ok(());
        };
        let new_mode = mekanism_api::IncrementalEnum::adjust(current, shift as isize);
        if new_mode == current {
            return Ok(());
        }
        mekanism_items::interfaces::mode::set_held_mode(host, tx, place, &JETPACK_MODE, new_mode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuel_is_a_fifteenth_of_the_units_burned() {
        // `useJetpackFuel`: `0.15 * extract(fuel, 1)`.
        assert_eq!(Jetpack::fuel_for_units(0), 0.0);
        assert_eq!(Jetpack::fuel_for_units(1), 0.15);
        assert_eq!(Jetpack::fuel_for_units(10), 1.5);
        // The tank's own defaults: `jetpackCapacity` is 24 buckets.
        assert_eq!(
            MekanismConfig::gear().jetpack_capacity.default_value(),
            24_000
        );
    }

    #[test]
    fn the_plain_jetpack_adds_no_armour() {
        assert!(Jetpack::PLAIN.attributes().is_empty());
        assert_eq!(Jetpack::PLAIN.armor_points(), 0);
    }

    #[test]
    fn the_armored_jetpack_adds_eight_armour_and_two_toughness() {
        // `MekanismStartupConfig`: armor 8, toughness 2.0, knockbackResistance 0.0.
        assert_eq!(Jetpack::ARMORED.armor_points(), 8);
        assert_eq!(Jetpack::ARMORED.toughness(), 2.0);
        assert_eq!(Jetpack::ARMORED.knockback_resistance(), 0.0);
        assert_eq!(Jetpack::ARMORED.attributes().len(), 3);
    }
}
