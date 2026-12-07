// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemAtomicDisassembler` and its five modes.
//!
//! The disassembler is its mode: each mode is an efficiency and an energy cost per block, and the
//! item's destroy speed, its attack damage and the energy a block or a hit costs all follow from
//! that pair. Vanilla damage is switched off for it (`minecraft:weapon` with zero damage per
//! attack), so the attack damage is an attribute the item adds itself, scaled down while its charge
//! is short.

use crate::declar::{ENCHANTABLE, declare};
use crate::gear::special_armor::stack_energy;
use crate::lang;
use mekanism_api::IncrementalEnum;
use mekanism_api::math::divide_to_level;
use mekanism_api::text::EnumColor;
use mekanism_components::containers::ComponentBackedAccess;
use mekanism_components::containers::energy::{
    ComponentBackedEnergyContainer, ComponentBackedEnergyHandler, always_allow_energy,
};
use mekanism_config::MekanismConfig;
use mekanism_helpers::radial::{DisableableEnumRadialData, RadialMode, RadialModeItem};
use mekanism_items::interfaces::mode::ModeComponent;
use mekanism_items::{DisplayChange, HudProvider, ModeChange, ModeItem};
use mod_api::{
    Component, Compound, EquipmentSlot, Hand, Host, HostTransaction, HurtEnemyEvent, ITEM_ENERGY,
    Identifier, Item, ItemBarEvent, ItemPart, ItemPlace, ItemStack, JavaString, PlayerRef, Rarity,
    ServerHost, ShouldCauseBlockBreakResetEvent, SupportsEnchantmentEvent, Tag, Text,
    TransactionContext,
};
use std::sync::{Arc, LazyLock};

/// The component a disassembler's mode lives in (`MekanismDataComponents.DISASSEMBLER_MODE`).
pub const DISASSEMBLER_MODE: ModeComponent<DisassemblerMode> =
    ModeComponent::new("mekanism:disassembler_mode");

/// `ItemAtomicDisassembler.DISABLES_BLOCKING_FOR_SECONDS` (`ItemAtomicDisassembler.java:90`): half of
/// `Weapon.AXE_DISABLES_BLOCKING_FOR_SECONDS`, which is 5 (every vanilla axe's `weapon` component).
pub const DISABLES_BLOCKING_FOR_SECONDS: f32 = 2.5;

/// The attack-damage modifier's id (vanilla's `BASE_ATTACK_DAMAGE_ID`).
pub const ATTACK_DAMAGE_ID: &str = "minecraft:base_attack_damage";
/// The attack-speed modifier's id (vanilla's `BASE_ATTACK_SPEED_ID`).
pub const ATTACK_SPEED_ID: &str = "minecraft:base_attack_speed";

/// A disassembler's mode (`ItemAtomicDisassembler.DisassemblerMode`), in ordinal order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DisassemblerMode {
    /// `NORMAL`: efficiency 20, one energy a block.
    Normal = 0,
    /// `SLOW`: efficiency 8, pays only half the time (`disassemblerSlowEnergyChance`).
    Slow = 1,
    /// `FAST`: efficiency 128, `disassemblerFastEnergyUsage` a block.
    Fast = 2,
    /// `VEIN`: efficiency 20 and vein mining, when `disassemblerVeinMining` is on.
    Vein = 3,
    /// `OFF`: no mining at all.
    Off = 4,
}

impl DisassemblerMode {
    /// All five modes in ordinal order (`VALUES`).
    pub const ALL: [Self; 5] = [Self::Normal, Self::Slow, Self::Fast, Self::Vein, Self::Off];

    /// The mode a new stack starts in (`getDefaultMode`): normal.
    pub const DEFAULT: Self = Self::Normal;

    /// The mode's serialized name (`getSerializedName`), which the component holds.
    pub const fn serialized_name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Slow => "slow",
            Self::Fast => "fast",
            Self::Vein => "vein",
            Self::Off => "off",
        }
    }

    /// Parses [`Self::serialized_name`] (`CODEC`, which maps a disabled mode back to normal).
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.serialized_name() == name)
            .map(|mode| {
                if mode.is_enabled() {
                    mode
                } else {
                    Self::Normal
                }
            })
    }

    /// The mode's name key (`MekanismLang.RADIAL_*`).
    pub const fn lang_key(self) -> &'static str {
        match self {
            Self::Normal => lang::RADIAL_EXCAVATION_SPEED_NORMAL,
            Self::Slow => lang::RADIAL_EXCAVATION_SPEED_SLOW,
            Self::Fast => lang::RADIAL_EXCAVATION_SPEED_FAST,
            Self::Vein => lang::RADIAL_VEIN_NORMAL,
            Self::Off => lang::RADIAL_EXCAVATION_SPEED_OFF,
        }
    }

    /// The mode's colour (`EnumColor` in the enum's constructor).
    pub const fn color(self) -> EnumColor {
        match self {
            Self::Normal => EnumColor::BrightGreen,
            Self::Slow => EnumColor::Pink,
            Self::Fast => EnumColor::Red,
            Self::Vein => EnumColor::Aqua,
            Self::Off => EnumColor::White,
        }
    }

    /// The mode's radial icon (`ExcavationMode.icon()` or `mekanism:radial/vein_normal`).
    pub const fn icon(self) -> &'static str {
        match self {
            Self::Normal => "mekanism:radial/speed_normal",
            Self::Slow => "mekanism:radial/speed_slow",
            Self::Fast => "mekanism:radial/speed_extreme",
            Self::Vein => "mekanism:radial/vein_normal",
            Self::Off => "mekanism:radial/speed_off",
        }
    }

    /// The mode's efficiency (`getEfficiency`).
    pub const fn efficiency(self) -> i32 {
        match self {
            Self::Normal | Self::Vein => 20,
            Self::Slow => 8,
            Self::Fast => 128,
            Self::Off => 0,
        }
    }

    /// The energy one block costs in this mode (`getEnergyUsage`), read from the config.
    pub fn energy_usage(self) -> i32 {
        let gear = MekanismConfig::gear();
        match self {
            Self::Normal | Self::Slow | Self::Vein => gear.disassembler_energy_usage.get(),
            Self::Fast => gear.disassembler_fast_energy_usage.get(),
            Self::Off => 0,
        }
    }

    /// Whether the config allows this mode (`isEnabled`): slow, fast and vein mining can be
    /// switched off, and normal and off are always allowed.
    pub fn is_enabled(self) -> bool {
        let gear = MekanismConfig::gear();
        match self {
            Self::Normal | Self::Off => true,
            Self::Slow => gear.disassembler_slow_mode.get(),
            Self::Fast => gear.disassembler_fast_mode.get(),
            Self::Vein => gear.disassembler_vein_mining.get(),
        }
    }

    /// The mode's display text (`getTextComponent`): its name in its own colour.
    pub fn text(self) -> Text {
        crate::declar::colored(Text::translate(self.lang_key(), Vec::new()), self.color())
    }

    /// Steps by `shift`, skipping modes the config disabled (`adjust` through
    /// `IDisableableEnum.adjustEnabled`).
    pub fn adjust(self, shift: i32) -> Self {
        if shift == 0 {
            return self;
        }
        let mut index = self as isize;
        let step = shift.signum() as isize;
        let mut left = shift.unsigned_abs();
        while left > 0 {
            loop {
                index = (index + step).rem_euclid(Self::ALL.len() as isize);
                if Self::ALL[index as usize].is_enabled() {
                    break;
                }
            }
            left -= 1;
        }
        Self::ALL[index as usize]
    }

    /// The scroll text (`getScrollTextComponent`): `"<mode> (<efficiency>)"` in indigo and aqua.
    pub fn scroll_text(self) -> Text {
        Text::translate(
            lang::GENERIC_WITH_PARENTHESIS,
            vec![
                crate::declar::colored(self.text(), EnumColor::Indigo),
                crate::declar::colored(
                    Text::literal(self.efficiency().to_string()),
                    EnumColor::Aqua,
                ),
            ],
        )
    }

    /// `changeMode`'s overlay text: `"<mode> (<efficiency>)"` with the mode indigo and the
    /// efficiency aqua (`DISASSEMBLER_MODE_CHANGE`).
    pub fn mode_change_text(self) -> Text {
        Text::translate(
            lang::DISASSEMBLER_MODE_CHANGE,
            vec![
                crate::declar::colored(self.text(), EnumColor::Indigo),
                crate::declar::colored(
                    Text::literal(self.efficiency().to_string()),
                    EnumColor::Aqua,
                ),
            ],
        )
    }
}

impl mekanism_items::interfaces::mode::SerializedMode for DisassemblerMode {
    fn serialized_name(&self) -> &'static str {
        DisassemblerMode::serialized_name(*self)
    }

    fn from_serialized_name(name: &str) -> Option<Self> {
        DisassemblerMode::from_serialized_name(name)
    }
}

impl RadialMode for DisassemblerMode {
    fn slice_name(&self) -> Text {
        self.text()
    }

    fn icon(&self) -> Identifier {
        Identifier::parse(Self::icon(*self)).expect("static radial icon")
    }

    fn color(&self) -> Option<EnumColor> {
        Some(Self::color(*self))
    }
}

impl RadialModeItem for AtomicDisassembler {
    type Mode = DisassemblerMode;
    type Data = DisableableEnumRadialData<DisassemblerMode>;
    const ITEM_ID: &'static str = "mekanism:atomic_disassembler";

    fn typed_radial_data(&self) -> &'static Arc<Self::Data> {
        static DATA: LazyLock<Arc<DisableableEnumRadialData<DisassemblerMode>>> =
            LazyLock::new(|| {
                Arc::new(DisableableEnumRadialData::with_first_default(
                    Identifier::parse(DISASSEMBLER_MODE.id()).expect("static radial menu id"),
                    DisassemblerMode::ALL.to_vec(),
                ))
            });
        &DATA
    }

    fn current_mode(&self, stack: &ItemStack) -> Self::Mode {
        Self::mode(stack)
    }

    fn radial_component(&self) -> impl Component<Value = Self::Mode> {
        DISASSEMBLER_MODE
    }
}

impl IncrementalEnum for DisassemblerMode {
    fn value_count() -> usize {
        Self::ALL.len()
    }

    fn by_index(index: usize) -> Self {
        // `ByIdMap.continuous(..., OutOfBoundsStrategy.ZERO)`: out of range reads as normal.
        Self::ALL.get(index).copied().unwrap_or(Self::Normal)
    }

    fn ordinal(self) -> usize {
        self as usize
    }
}

impl mekanism_api::incremental_enum::DisableableEnum for DisassemblerMode {
    /// `IDisableableEnum.isEnabled`: slow, fast and vein mining follow their config.
    fn is_enabled(self) -> bool {
        DisassemblerMode::is_enabled(self)
    }
}

/// `ItemAtomicDisassembler`: the multi-mode mining tool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AtomicDisassembler;

impl AtomicDisassembler {
    /// The charge container's capacity (`gear.disassemblerMaxEnergy`, 1,500 FE).
    pub fn capacity() -> i64 {
        MekanismConfig::gear().disassembler_max_energy.get()
    }

    /// The energy one block costs at `hardness` (`getDestroyEnergy`): half a block's cost for a
    /// block with no hardness, never below one.
    pub fn destroy_energy(base: i32, hardness: f32) -> i32 {
        // The same formula as the Meka-Tool's (`ItemMekaTool.getDestroyEnergy`).
        mekanism_gear::item::MekaTool::destroy_energy(base, hardness)
    }

    /// The destroy speed (`getDestroySpeed`): zero when off or unpowered, the mode's efficiency
    /// scaled by the fraction of the block's cost the stack can pay when short.
    pub fn destroy_speed(mode: DisassemblerMode, required: i32, available: i32) -> f32 {
        if mode == DisassemblerMode::Off {
            return 0.0;
        }
        if required <= 0 {
            return mode.efficiency() as f32;
        }
        if available < required {
            return mode.efficiency() as f32 * (available as f32 / required as f32);
        }
        mode.efficiency() as f32
    }

    /// Whether a swing pays its energy (`mineBlock`): slow mode only pays
    /// `disassemblerSlowEnergyChance` of the time, every other mode always does when it has the
    /// charge.
    pub fn pays(mode: DisassemblerMode, roll: f64) -> bool {
        mode != DisassemblerMode::Slow
            || roll < MekanismConfig::gear().disassembler_slow_energy_chance.get()
    }

    /// The attack damage the tool shows (`adjustAttributes`): the maximum while charged, the
    /// minimum plus the difference scaled by the charge otherwise.
    pub fn attack_damage(energy: i64, energy_cost: i32) -> f64 {
        let gear = MekanismConfig::gear();
        let cost = i64::from(energy_cost);
        if energy < cost {
            let min_damage = f64::from(gear.disassembler_min_damage.get());
            let max_damage = f64::from(gear.disassembler_max_damage.get());
            min_damage + (max_damage - min_damage) * divide_to_level(energy as f64, cost as f64)
        } else {
            f64::from(gear.disassembler_max_damage.get())
        }
    }

    /// The attack speed (`disassemblerAttackSpeed`, -2.4).
    pub fn attack_speed() -> f64 {
        MekanismConfig::gear().disassembler_attack_speed.get()
    }

    /// The energy a hit costs (`disassemblerEnergyUsageWeapon`).
    pub fn weapon_energy() -> i32 {
        MekanismConfig::gear()
            .disassembler_energy_usage_weapon
            .get()
    }

    /// The item declaration: one item, rare, in the tool's damage type, with a `minecraft:weapon`
    /// that deals no vanilla damage and disables blocking for half an axe's time, and a
    /// `minecraft:tool` that mines everything at speed 1.
    pub fn declaration(&self) -> Item {
        declare(
            Self::ITEM_ID,
            "minecraft:diamond_pickaxe",
            Some(1),
            Some(Rarity::Rare),
            vec![
                (
                    "mekanism:disassembler_mode".to_owned(),
                    Some(Tag::String(JavaString::from(
                        DisassemblerMode::Normal.serialized_name(),
                    ))),
                ),
                weapon(),
                tool(),
            ],
        )
    }

    /// The stack's mode (`getMode`).
    pub fn mode(stack: &ItemStack) -> DisassemblerMode {
        stack
            .get(&DISASSEMBLER_MODE)
            .unwrap_or(DisassemblerMode::Normal)
    }

    /// The stack's charge.
    pub fn energy(stack: &ItemStack) -> i64 {
        stack_energy(stack)
    }

    /// Builds the disassembler's component-backed `ITEM_ENERGY` handler (`MekanismItems.java`).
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

/// `minecraft:weapon` with no damage per attack (`new Weapon(0, DISABLES_BLOCKING_FOR_SECONDS)`).
fn weapon() -> (String, Option<Tag>) {
    let mut value = Compound::new();
    value.insert(JavaString::from("item_damage_per_attack"), Tag::Int(0));
    value.insert(
        JavaString::from("disable_blocking_for_seconds"),
        Tag::Float(DISABLES_BLOCKING_FOR_SECONDS.to_bits()),
    );
    ("minecraft:weapon".to_owned(), Some(Tag::Compound(value)))
}

/// Java's deny rule and tool defaults (ItemAtomicDisassembler.java:105–108).
/// The following AnyHolderSet rule requires tool-component codec support (port-n23.md).
fn tool() -> (String, Option<Tag>) {
    let deny = Tag::compound([
        (
            "blocks",
            Tag::String(JavaString::from("#mekanism:incorrect_for_disassembler")),
        ),
        ("correct_for_drops", Tag::Byte(0)),
    ]);
    let mut value = Compound::new();
    value.insert(JavaString::from("rules"), Tag::List(vec![deny]));
    value.insert(
        JavaString::from("default_mining_speed"),
        Tag::Float(1.0f32.to_bits()),
    );
    value.insert(JavaString::from("damage_per_block"), Tag::Int(0));
    value.insert(
        JavaString::from("can_destroy_blocks_in_creative"),
        Tag::Byte(1),
    );
    ("minecraft:tool".to_owned(), Some(Tag::Compound(value)))
}

/// The disassembler's bar: its charge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisassemblerBar {
    /// The container's capacity in FE.
    pub capacity: i64,
}

#[mod_api::sunrise_part]
impl ItemPart for DisassemblerBar {
    fn item_bar(&self, _: &dyn mod_api::ClientHost, event: &mut ItemBarEvent<'_>) {
        *event.bar = mekanism_items::ItemEnergized::bar(
            AtomicDisassembler::energy(event.stack),
            self.capacity,
        );
    }

    fn hurt_enemy(&self, host: &mut dyn ServerHost, _event: &mut HurtEnemyEvent<'_>) {
        // ItemAtomicDisassembler.java:177-189: extract weapon energy in survival/adventure.
        let Some(player) = host.players().acting_player() else {
            return;
        };
        if !mekanism_util::mekanism::is_playing_mode(host, player) {
            return;
        }
        let cost = AtomicDisassembler::weapon_energy().max(0) as u32;
        if cost == 0 {
            return;
        }
        let place = ItemPlace::PlayerHand {
            player: player.uuid(),
            hand: Hand::Main,
        };
        let Some(handler) = place.capability(host, &ITEM_ENERGY) else {
            return;
        };
        if let Err(error) = host.transaction(|host, tx| handler.extract(host, tx, cost)) {
            log::warn!("atomic disassembler hurt_enemy energy debit failed: {error:?}");
        }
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
        // ItemEnergized.java:40-43: ignore component churn on the same item.
        if event
            .held
            .is_some_and(|held| held.item() == event.stack.item())
        {
            event.reset = false;
        }
    }
}

impl HudProvider for AtomicDisassembler {
    /// `addHUDStrings`: the mode and its efficiency.
    fn add_hud_strings(&self, lines: &mut Vec<Text>, stack: &ItemStack, _slot: EquipmentSlot) {
        let mode = Self::mode(stack);
        lines.push(Text::translate(
            lang::MODE,
            vec![
                crate::declar::colored(Text::literal(""), EnumColor::Gray),
                crate::declar::colored(mode.text(), EnumColor::Indigo),
            ],
        ));
        lines.push(Text::translate(
            lang::DISASSEMBLER_EFFICIENCY,
            vec![
                crate::declar::colored(Text::literal(""), EnumColor::Gray),
                crate::declar::colored(
                    Text::literal(mode.efficiency().to_string()),
                    EnumColor::Indigo,
                ),
            ],
        ));
    }
}

impl ModeItem for AtomicDisassembler {
    fn mode_component(&self) -> &'static str {
        "mekanism:disassembler_mode"
    }
}

impl ModeChange for AtomicDisassembler {
    /// `changeMode`: step the mode with the config's enabled filter and write it.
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
                .get(&DISASSEMBLER_MODE)
                .unwrap_or(DisassemblerMode::Normal)
        }) else {
            return Ok(());
        };
        let new_mode = current.adjust(shift);
        if new_mode == current {
            return Ok(());
        }
        mekanism_items::interfaces::mode::set_held_mode(
            host,
            tx,
            place,
            &DISASSEMBLER_MODE,
            new_mode,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_match_mekanisms_efficiencies_and_costs() {
        // `DisassemblerMode`: NORMAL 20/1, SLOW 8/1, FAST 128/5, VEIN 20/1, OFF 0/0.
        assert_eq!(DisassemblerMode::Normal.efficiency(), 20);
        assert_eq!(DisassemblerMode::Slow.efficiency(), 8);
        assert_eq!(DisassemblerMode::Fast.efficiency(), 128);
        assert_eq!(DisassemblerMode::Vein.efficiency(), 20);
        assert_eq!(DisassemblerMode::Off.efficiency(), 0);
        assert_eq!(DisassemblerMode::Normal.energy_usage(), 1);
        assert_eq!(DisassemblerMode::Fast.energy_usage(), 5);
        assert_eq!(DisassemblerMode::Off.energy_usage(), 0);
    }

    #[test]
    fn a_zero_hardness_block_costs_half_rounded_up() {
        // `getDestroyEnergy`: `hardness == 0 ? max(base / 2, 1) : base`.
        assert_eq!(AtomicDisassembler::destroy_energy(1, 0.0), 1);
        assert_eq!(AtomicDisassembler::destroy_energy(5, 0.0), 2);
        assert_eq!(AtomicDisassembler::destroy_energy(5, 2.0), 5);
    }

    #[test]
    fn destroy_speed_falls_with_the_charge() {
        assert_eq!(
            AtomicDisassembler::destroy_speed(DisassemblerMode::Off, 5, 5),
            0.0
        );
        assert_eq!(
            AtomicDisassembler::destroy_speed(DisassemblerMode::Normal, 5, 5),
            20.0
        );
        // Half the energy: half the efficiency.
        assert_eq!(
            AtomicDisassembler::destroy_speed(DisassemblerMode::Fast, 4, 2),
            64.0
        );
    }

    #[test]
    fn attack_damage_scales_between_min_and_max() {
        // minDamage 4, maxDamage 20, energyUsageWeapon 5.
        assert_eq!(AtomicDisassembler::attack_damage(5, 5), 20.0);
        assert_eq!(AtomicDisassembler::attack_damage(1_000, 5), 20.0);
        // No charge at all: the minimum.
        assert_eq!(AtomicDisassembler::attack_damage(0, 5), 4.0);
        // Two of the five energy: `divideToLevel(2, 5)` is 0.4, so 4 + 16 * 0.4.
        assert_eq!(AtomicDisassembler::attack_damage(2, 5), 4.0 + 16.0 * 0.4);
        // One unit: 4 + 16 * 0.2.
        assert_eq!(AtomicDisassembler::attack_damage(1, 5), 4.0 + 16.0 * 0.2);
    }

    #[test]
    fn slow_mode_pays_half_the_time() {
        // `disassemblerSlowEnergyChance` is 0.5 by default.
        assert!(AtomicDisassembler::pays(DisassemblerMode::Slow, 0.49));
        assert!(!AtomicDisassembler::pays(DisassemblerMode::Slow, 0.5));
        assert!(AtomicDisassembler::pays(DisassemblerMode::Normal, 0.9));
    }

    #[test]
    fn disabled_modes_are_skipped_when_stepping() {
        // `disassemblerVeinMining` is false by default, so a step from FAST reaches OFF.
        assert!(!DisassemblerMode::Vein.is_enabled());
        assert_eq!(DisassemblerMode::Fast.adjust(1), DisassemblerMode::Off);
        assert_eq!(DisassemblerMode::Off.adjust(1), DisassemblerMode::Normal);
        assert_eq!(DisassemblerMode::Normal.adjust(-1), DisassemblerMode::Off);
    }

    #[test]
    fn its_weapon_disables_blocking_for_half_an_axes_time() {
        // `ItemAtomicDisassembler.java:90`: `Weapon.AXE_DISABLES_BLOCKING_FOR_SECONDS / 2`, and every
        // vanilla axe's `minecraft:weapon` component disables blocking for 5 seconds.
        let (id, value) = weapon();
        assert_eq!(id, "minecraft:weapon");
        let Some(Tag::Compound(value)) = value else {
            panic!("the weapon component is a compound");
        };
        assert_eq!(
            value.get(&JavaString::from("disable_blocking_for_seconds")),
            Some(&Tag::Float(2.5f32.to_bits()))
        );
    }
}
