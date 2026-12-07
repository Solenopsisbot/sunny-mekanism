// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemMekaTool`: the multi-tool.
//!
//! The tool's own numbers are three: the energy one block costs (which the excavation module
//! scales), the attack damage (which the attack amplification module scales), and the teleport
//! cost (which grows with the square root of the distance). Everything else is a module's answer,
//! so this file is those three formulas plus the two rules that decide when a module applies at
//! all: silk touch's fixed surcharge and slow mode's chance of paying.

use crate::item::mekasuit::MekaSuitPart;
use crate::item::{ComponentPatch, declare, empty_module_container, fire_resistant};
use crate::shared::EnergyUnit;
use mekanism_api::math::{clamp_to_int, divide_to_level};
use mekanism_components::containers::ComponentBackedAccess;
use mekanism_components::containers::energy::{
    ComponentBackedEnergyContainer, ComponentBackedEnergyHandler, always_allow_energy,
};
use mekanism_config::MekanismConfig;
use mod_api::{
    ITEM_ENERGY, Item, ItemPlace, JavaString, Rarity, Registrar, ServerHost, Tag, java_math,
};
use std::sync::Arc;

/// The radial menu's id (`ItemMekaTool.RADIAL_ID`).
pub const RADIAL_ID: &str = "mekanism:meka_tool";

/// The blocking time a hit with the tool disables: vanilla's
/// `Weapon.AXE_DISABLES_BLOCKING_FOR_SECONDS` (5) halved (`ItemAtomicDisassembler.java:90`).
pub const DISABLES_BLOCKING_FOR_SECONDS: f32 = 2.5;

/// The datapack damage type a hit with the tool deals (`MekanismDamageTypes.DISASSEMBLING`).
pub const DAMAGE_TYPE: &str = "mekanism:disassembling";

/// The block tag on which the tool denies drops (`MekanismTags.Blocks.INCORRECT_FOR_MEKA_TOOL`).
pub const INCORRECT_FOR_MEKA_TOOL: &str = "#mekanism:incorrect_for_meka_tool";

/// `ItemMekaTool`: the server-side decisions of the Meka-Tool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MekaTool;

impl MekaTool {
    /// `getDestroyEnergy(base, hardness)`: half the base cost for a block with no hardness, never
    /// below one, so an instant-break block is not free.
    pub fn destroy_energy(base: i32, hardness: f32) -> i32 {
        if hardness == 0.0 {
            (base / 2).max(1)
        } else {
            base
        }
    }

    /// `getDestroySpeed`'s shortfall: the base efficiency scaled by how much of the cost the tool
    /// could actually pay.
    pub fn short_speed(available: i32, required: i32) -> f32 {
        let base = MekanismConfig::gear().meka_tool_base_efficiency.get();
        if required <= 0 {
            return base;
        }
        base * (available as f32 / required as f32)
    }

    /// The base efficiency (`mekaToolBaseEfficiency`), used when no excavation module is enabled.
    pub fn base_efficiency() -> f32 {
        MekanismConfig::gear().meka_tool_base_efficiency.get()
    }

    /// The silk touch surcharge (`mekaToolEnergyUsageSilk`), paid on top of a block's cost.
    pub fn silk_energy() -> i32 {
        MekanismConfig::gear().meka_tool_energy_usage_silk.get()
    }

    /// Whether slow mode pays this time (`world.getRandom().nextDouble() <
    /// mekaToolSlowEnergyChance`).
    pub fn slow_pays(roll: f64) -> bool {
        roll < MekanismConfig::gear().meka_tool_slow_energy_chance.get()
    }

    /// The energy one swing costs the weapon
    /// (`clampToInt(mekaToolEnergyUsageWeapon * (unitDamage / 4D))`).
    pub fn attack_energy(unit_damage: i32) -> i32 {
        let usage = MekanismConfig::gear().meka_tool_energy_usage_weapon.get();
        clamp_to_int(f64::from(usage) * (f64::from(unit_damage) / 4.0))
    }

    /// The attack damage the tool shows (`adjustAttributes`): base damage plus the unit's, scaled
    /// down proportionally when the tool cannot pay for all of it.
    pub fn attack_damage(base: f64, unit_damage: i32, energy: i32, energy_cost: i32) -> f64 {
        if unit_damage <= 0 {
            return base;
        }
        if energy < energy_cost {
            // Not enough power: use it at a reduced power level (most of the time).
            base + f64::from(unit_damage)
                * divide_to_level(f64::from(energy), f64::from(energy_cost))
        } else {
            base + f64::from(unit_damage)
        }
    }

    /// The configured base attack damage (`mekaToolBaseDamage`).
    pub fn base_damage() -> f64 {
        MekanismConfig::gear().meka_tool_base_damage.get() as f64
    }

    /// The configured attack speed (`mekaToolAttackSpeed`).
    pub fn attack_speed() -> f64 {
        MekanismConfig::gear().meka_tool_attack_speed.get()
    }

    /// The teleport's energy cost: `ceil(mekaToolEnergyUsageTeleport * sqrt(distanceSqr))`.
    pub fn teleport_energy(distance_sqr: f64) -> i32 {
        let usage = MekanismConfig::gear().meka_tool_energy_usage_teleport.get();
        crate::ceil_f64(f64::from(usage) * distance_sqr.sqrt())
    }

    /// The most a teleport may reach (`mekaToolMaxTeleportReach`).
    pub fn max_teleport_reach() -> i32 {
        MekanismConfig::gear().meka_tool_max_teleport_reach.get()
    }

    /// A target closer than this is not worth a teleport (`distanceToSqr < 5`).
    pub const MIN_TELEPORT_DISTANCE_SQR: f64 = 5.0;

    /// The multiplier vein mining charges for a block `distance` away: half the distance squared,
    /// or to the power 1.5 when the block is an ore.
    pub fn vein_multiplier(distance: f64, is_ore: bool) -> f64 {
        0.5 * java_math::pow(distance, if is_ore { 1.5 } else { 2.0 })
    }

    /// The energy one vein-mined block costs: `ceil(destroyEnergy(base, hardness) * multiplier)`.
    pub fn vein_energy(base: i32, hardness: f32, distance: f64, is_ore: bool) -> i32 {
        let destroy = Self::destroy_energy(base, hardness);
        crate::ceil_f64(f64::from(destroy) * Self::vein_multiplier(distance, is_ore))
    }

    /// The tool's base energy capacity (`gear.mekaToolBaseEnergyCapacity`, `MekanismItems.java:233`).
    pub fn base_energy_capacity() -> i64 {
        MekanismConfig::gear().meka_tool_base_energy_capacity.get()
    }

    /// The tool's capacity with `energy_units` energy units installed (`ModuleEnergyUnit.java:18-24`).
    pub fn energy_capacity(energy_units: u32) -> i64 {
        EnergyUnit::capacity(Self::base_energy_capacity(), energy_units)
    }

    /// Builds the Meka-Tool's production `ITEM_ENERGY` handler (`MekanismItems.java:231-235`,
    /// `EnergyContainerBuilder.mekaGear`).
    pub fn energy_handler(place: ItemPlace) -> ComponentBackedEnergyHandler {
        let access = ComponentBackedAccess::new(place, None);
        ComponentBackedEnergyHandler::new(access, |place| {
            let place_for_cap = place.clone();
            let max_energy = Arc::new(move |host: &mut dyn ServerHost| {
                let installed = place_for_cap
                    .with_stack(host, |view| view.project())
                    .flatten()
                    .map_or(0, |stack| {
                        MekaSuitPart::installed_energy_units(host, &stack)
                    });
                Self::energy_capacity(installed)
            });
            Arc::new(ComponentBackedEnergyContainer::new(
                place,
                always_allow_energy(),
                always_allow_energy(),
                max_energy,
                None,
                None,
            ))
        })
    }

    /// Registers `mekanism:meka_tool`'s `ITEM_ENERGY` item capability (`MekanismItems.java:231-235`).
    pub fn register_energy_capability(registrar: &mut dyn Registrar) {
        registrar.item_capability(&ITEM_ENERGY, "mekanism:meka_tool", |_, place| {
            Some(Box::new(Self::energy_handler(place.clone())))
        });
    }

    /// The tool's durability bar: an energized item's.
    pub fn bar(stored: i64, capacity: i64) -> Option<(i32, u32)> {
        mekanism_items::ItemEnergized::bar(stored, capacity)
    }

    /// `ItemMekaTool`'s declaration (`ItemMekaTool.java:92-101`, as `MekanismItems.java:231-234`
    /// registers it): one epic, unstackable, fire-resistant item that deals the disassembling
    /// damage type with no vanilla damage, mines at speed 1, denies drops on its own block tag, and
    /// starts with an empty module container.
    pub fn declaration(&self) -> Item {
        let components: Vec<ComponentPatch> = vec![
            fire_resistant(),
            weapon(),
            (
                "minecraft:damage_type".to_owned(),
                Some(Tag::String(JavaString::from(DAMAGE_TYPE))),
            ),
            tool(),
            empty_module_container(),
        ];
        // A plain `Item` that carries the components above: no durability (the tool's damage is
        // energy), so vanilla's own item defaults are the right template.
        declare(
            "mekanism:meka_tool",
            "minecraft:stick",
            Some(1),
            Rarity::Epic,
            components,
        )
    }
}

/// `minecraft:weapon`: no vanilla damage, and half an axe's blocking disable
/// (`new Weapon(0, DISABLES_BLOCKING_FOR_SECONDS)`).
fn weapon() -> ComponentPatch {
    (
        "minecraft:weapon".to_owned(),
        Some(Tag::compound([
            ("item_damage_per_attack", Tag::Int(0)),
            (
                "disable_blocking_for_seconds",
                Tag::Float(DISABLES_BLOCKING_FOR_SECONDS.to_bits()),
            ),
        ])),
    )
}

/// `minecraft:tool` (`new Tool(rules, 1, 0, true)`): the deny-drops rule for the blocks the tool is
/// not correct for, vanilla's default mining speed and damage per block, and creative block
/// breaking.
///
/// `// GAP`: Java's second rule is `new Tool.Rule(new AnyHolderSet<>(BuiltInRegistries.BLOCK),
/// Optional.empty(), Optional.of(true))` — every block, at speed 1, correct for drops. A rule names
/// its blocks with a holder set (a tag or a list of ids,
/// `crates/sunrise-world/src/component_value/json.rs:976`) and no tag holds every block, so that
/// rule is left out and a block outside the deny-drops tag is not correct for drops
/// (`docs/gaps/port-w28.md`).
fn tool() -> ComponentPatch {
    let deny = Tag::compound([
        (
            "blocks",
            Tag::String(JavaString::from(INCORRECT_FOR_MEKA_TOOL)),
        ),
        ("correct_for_drops", Tag::Byte(0)),
    ]);
    (
        "minecraft:tool".to_owned(),
        Some(Tag::compound([
            ("rules", Tag::List(vec![deny])),
            ("default_mining_speed", Tag::Float(1.0f32.to_bits())),
            ("damage_per_block", Tag::Int(0)),
            ("can_destroy_blocks_in_creative", Tag::Byte(1)),
        ])),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ItemMekaTool.java:92-101` is the whole declaration: one epic, unstackable, fire-resistant
    /// item whose weapon deals no vanilla damage and disables blocking for `5 / 2` seconds
    /// (`ItemAtomicDisassembler.java:90`), whose hits are `mekanism:disassembling`
    /// (`MekanismDamageTypes.java:12`), and whose tool mines every tag-matched block at speed 1
    /// without damage. `MekanismConfig.startup`'s values are vanilla netherite's, so the attribute
    /// list the MekaSuit test pins is not repeated here.
    #[test]
    fn the_meka_tool_declaration_is_itemmekatools_properties() {
        let tool = MekaTool.declaration();
        assert_eq!(tool.id, "mekanism:meka_tool");
        assert_eq!(tool.max_stack_size, Some(1), "`stacksTo(1)`");
        assert_eq!(tool.rarity, Some(Rarity::Epic), "`rarity(Rarity.EPIC)`");
        let component = |id: &str| {
            tool.components
                .iter()
                .find(|(component, _)| component == id)
                .and_then(|(_, value)| value.clone())
                .unwrap_or_else(|| panic!("{id} is set"))
        };
        assert!(
            tool.components
                .iter()
                .any(|(id, _)| id == "minecraft:damage_resistant"),
            "`fireResistant()`"
        );
        let weapon = component("minecraft:weapon");
        assert_eq!(
            weapon.get("item_damage_per_attack"),
            Some(&Tag::Int(0)),
            "the tool does no vanilla damage"
        );
        assert_eq!(
            weapon.get("disable_blocking_for_seconds"),
            Some(&Tag::Float(2.5f32.to_bits())),
            "half an axe's five seconds"
        );
        assert_eq!(
            component("minecraft:damage_type"),
            Tag::String(JavaString::from("mekanism:disassembling")),
            "`MekanismDamageTypes.DISASSEMBLING`"
        );
        let tool_component = component("minecraft:tool");
        assert_eq!(
            tool_component.get("default_mining_speed"),
            Some(&Tag::Float(1.0f32.to_bits())),
            "`new Tool(rules, 1, 0, true)`"
        );
        assert_eq!(
            tool_component.get("damage_per_block"),
            Some(&Tag::Int(0)),
            "its damage is energy, not durability"
        );
        assert_eq!(
            tool_component.get("can_destroy_blocks_in_creative"),
            Some(&Tag::Byte(1))
        );
        let Some(Tag::List(rules)) = tool_component.get("rules") else {
            panic!("the tool has its deny-drops rule");
        };
        assert_eq!(
            rules.first(),
            Some(&Tag::compound([
                (
                    "blocks",
                    Tag::String(JavaString::from("#mekanism:incorrect_for_meka_tool")),
                ),
                ("correct_for_drops", Tag::Byte(0)),
            ])),
            "`Tool.Rule.deniesDrops(INCORRECT_FOR_MEKA_TOOL)`"
        );
        assert!(
            tool.components
                .iter()
                .any(|(id, _)| id == crate::component::MODULE_CONTAINER_ID),
            "`applyModuleContainerProperties` gives it an empty module container"
        );
    }

    #[test]
    fn a_zero_hardness_block_costs_half_but_never_nothing() {
        assert_eq!(MekaTool::destroy_energy(100, 0.0), 50);
        assert_eq!(MekaTool::destroy_energy(1, 0.0), 1);
        assert_eq!(MekaTool::destroy_energy(100, 3.0), 100);
    }

    #[test]
    fn short_speed_scales_the_base_efficiency() {
        let base = MekaTool::base_efficiency();
        assert_eq!(MekaTool::short_speed(0, 100), 0.0);
        assert!((MekaTool::short_speed(100, 100) - base).abs() < 1e-6);
        assert!((MekaTool::short_speed(50, 100) - base * 0.5).abs() < 1e-6);
        assert_eq!(MekaTool::short_speed(10, 0), base);
    }

    #[test]
    fn attack_damage_scales_with_the_energy_available() {
        assert_eq!(MekaTool::attack_damage(5.0, 8, 0, 0), 13.0);
        // Half the energy needed means half the bonus.
        let cost = MekaTool::attack_energy(8);
        let half = MekaTool::attack_damage(5.0, 8, cost / 2, cost);
        assert!((half - 9.0).abs() < 1e-3, "half energy gave {half}");
    }

    #[test]
    fn teleport_energy_grows_with_the_square_root_of_distance() {
        // 100 blocks away is 10,000 squared, and `sqrt(10_000)` is 100: a hundred times the base
        // cost (`ItemMekaTool.java:406`).
        let usage = MekanismConfig::gear().meka_tool_energy_usage_teleport.get();
        assert_eq!(MekaTool::teleport_energy(10_000.0), usage * 100);
        assert_eq!(MekaTool::teleport_energy(4.0), usage * 2);
    }

    #[test]
    fn vein_mining_charges_more_for_ores_and_with_distance() {
        // A two-block gap, not an ore: 0.5 * 4 = 2x.
        assert_eq!(MekaTool::vein_multiplier(2.0, false), 2.0);
        // An ore at two blocks: 0.5 * 2^1.5.
        assert!((MekaTool::vein_multiplier(2.0, true) - 0.5 * 2f64.powf(1.5)).abs() < 1e-9);
        assert_eq!(MekaTool::vein_energy(100, 1.0, 2.0, false), 200);
    }
}
