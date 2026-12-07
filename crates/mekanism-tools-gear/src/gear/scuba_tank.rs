// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemScubaTank`: the scuba set's chestplate.
//!
//! It holds oxygen as a chemical (package A9's `mekanism:chemicals` tank) and has one boolean
//! mode, `mekanism:scuba_tank_mode`, which the player toggles with an odd scroll step. What the
//! oxygen *does* — refilling the wearer's air — is the player-tick handler's job
//! (`CommonPlayerTickHandler`), not the item's, so the model here is the tank and its mode.

use crate::declar::{ArmorPiece, ENCHANTABLE, declare, equippable};
use crate::gear::special_armor::ChemicalArmor;
use crate::lang;
use mekanism_api::AutomationType;
use mekanism_api::chemical::{ChemicalResource, ChemicalResourceCodec};
use mekanism_api::transaction::manual_bypass_rate_limit;
use mekanism_components::containers::ComponentBackedAccess;
use mekanism_components::containers::resource::{
    AttachedResources, ComponentBackedResourceContainer, ComponentBackedResourceHandler,
};
use mekanism_components::registry::descriptors;
use mekanism_config::MekanismConfig;
use mekanism_items::{ChemicalItem, DisplayChange, HudProvider, ModeChange, ModeItem};
use mod_api::{
    ComponentId, EquipmentSlot, Host, Item, ItemPart, ItemPlace, ItemStack, PlayerRef, Rarity,
    ServerHost, SupportsEnchantmentEvent, Text, TransactionContext,
};
use std::sync::Arc;

/// The equipment asset the tank draws with (`MekanismEquipmentAssets.SCUBA_GEAR`).
pub const ASSET: &str = "mekanism:scuba_gear";

/// The chemical it holds (`getChemicalType`): oxygen.
pub const CHEMICAL: &str = "mekanism:oxygen";

/// `ItemScubaTank`: an oxygen tank worn on the chest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScubaTank;

impl ScubaTank {
    /// The tank's capacity in mB (`gear.scubaTankCapacity`, 24 buckets).
    pub fn capacity() -> i64 {
        MekanismConfig::gear().scuba_tank_capacity.get()
    }

    /// The fill rate the creative-tab variant and a filling machine use
    /// (`gear.scubaFillRate`).
    pub fn fill_rate() -> i32 {
        MekanismConfig::gear().scuba_fill_rate.get()
    }

    /// The item declaration: one item, rare, worn on the chest, holding oxygen, mode off.
    pub fn declaration(&self) -> Item {
        declare(
            "mekanism:scuba_tank",
            "minecraft:leather_chestplate",
            Some(1),
            Some(Rarity::Rare),
            vec![
                equippable(ArmorPiece::Chestplate, ASSET),
                (
                    "mekanism:scuba_tank_mode".to_owned(),
                    Some(mod_api::Tag::Byte(0)),
                ),
            ],
        )
    }

    /// Builds the scuba tank's component-backed oxygen tank (`MekanismItems.java`): internal
    /// storage (external fill up to `scubaFillRate`, no external extraction), capacity
    /// `scubaTankCapacity`, accepting only `mekanism:oxygen`.
    ///
    /// Pass `AutomationType::External` for the `ITEM_CHEMICALS` item capability and
    /// `AutomationType::Manual` for breathing consumption (`CommonPlayerTickHandler.java:144-173`).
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

    /// The tank's part: its chemical bar and enchantment rules.
    pub fn part(&self) -> ScubaTankPart {
        ScubaTankPart {
            capacity: Self::capacity(),
        }
    }
}

/// The bar and enchantment rules for an oxygen tank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScubaTankPart {
    /// The tank's capacity in mB.
    pub capacity: i64,
}

#[mod_api::sunrise_part]
impl ItemPart for ScubaTankPart {
    fn item_bar(&self, host: &dyn mod_api::ClientHost, event: &mut mod_api::ItemBarEvent<'_>) {
        // `ContainerType.CHEMICAL.getBarWidth`: the tank's contents over its capacity.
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

/// `getMode`: the tank's on/off state, off when the component is missing.
pub fn mode_of(stack: &mod_api::ItemStackView<'_>) -> bool {
    stack.get(&descriptors::SCUBA_TANK_MODE).unwrap_or(false)
}

/// The mode's HUD line (`MekanismLang.SCUBA_TANK_MODE` with `OnOff.of(mode, true)`): `on`/`off`.
pub fn mode_line(mode: bool) -> Text {
    crate::declar::colored(
        Text::translate(
            lang::SCUBA_TANK_MODE,
            vec![Text::translate(on_off_key(mode), Vec::new())],
        ),
        mekanism_api::text::EnumColor::DarkGray,
    )
}

/// `BooleanStateDisplay.OnOff.of(value, true).getTextComponent()`: `on` or `off`.
pub const fn on_off_key(mode: bool) -> &'static str {
    if mode {
        "gui.mekanism.on"
    } else {
        "gui.mekanism.off"
    }
}

impl ChemicalItem for ScubaTank {
    fn chemical_type(&self) -> &'static str {
        CHEMICAL
    }
}

impl HudProvider for ScubaTank {
    fn add_hud_strings(&self, lines: &mut Vec<Text>, stack: &ItemStack, slot: EquipmentSlot) {
        if slot != EquipmentSlot::Chest {
            return;
        }
        lines.push(mode_line(mode_of(&mod_api::ItemStackView::from_stack(
            stack,
        ))));
        let stored = ChemicalArmor::stored(stack);
        lines.push(ChemicalArmor::stored_line(
            Text::translate("chemical.mekanism.oxygen", Vec::new()),
            stored,
        ));
    }
}

impl ModeItem for ScubaTank {
    fn mode_component(&self) -> &'static str {
        "mekanism:scuba_tank_mode"
    }

    fn default_mode(&self) -> bool {
        // `getDefaultMode`: `Boolean.FALSE`, the tank starts closed.
        false
    }
}

impl ModeChange for ScubaTank {
    /// `changeMode`: an odd scroll step toggles the flow, and the overlay says `flowing`.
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
        // The dispatcher sends the overlay after the transaction commits.
        set_mode(host, place, tx, new_state)
    }
}

/// Writes the tank's mode into `place` (`IAttachmentBasedModeItem.setMode`).
pub fn set_mode(
    host: &mut dyn ServerHost,
    place: &ItemPlace,
    tx: &TransactionContext,
    mode: bool,
) -> Result<(), mod_api::ItemPlaceEditError> {
    mekanism_items::interfaces::mode::set_held_mode(
        host,
        tx,
        place,
        &descriptors::SCUBA_TANK_MODE,
        mode,
    )
}
