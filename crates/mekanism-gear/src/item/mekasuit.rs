// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `ItemMekaSuitArmor`: the four MekaSuit pieces.
//!
//! Each piece is an epic, unstackable armour item that carries a module container, an energy
//! container whose capacity the energy unit doubles per unit, and — on the helmet and chestplate —
//! one fill-only tank. What the class itself decides is small and entirely local: which slot it
//! fits, how much of a laser it dissipates, which fraction of a hit it can absorb, and whether the
//! jetpack may fire. Each is a function over the piece plus the container, so the parts that own
//! the moments can call them without an item class.

use crate::component::ModuleContainerCodec;
use crate::helper::Helper;
use crate::item::{
    ComponentPatch, MEKASUIT_ASSET, armor_attributes, declare, empty_module_container, equippable,
    fire_resistant, reduced_mob_visibility,
};
use crate::mekasuit::movement::JetpackUnit;
use crate::mekasuit::protection::LaserDissipation;
use crate::mekasuit::{config as module_config, stack_energy, stack_has_energy};
use crate::shared::EnergyUnit;
use mekanism_api::AutomationType;
use mekanism_api::chemical::{ChemicalResource, ChemicalResourceCodec, ITEM_CHEMICALS};
use mekanism_api::fluid::{FluidResource, FluidResourceCodec};
use mekanism_api::gear::{AnyModule, ExclusiveFlag};
use mekanism_api::lasers::{LASER_DISSIPATION, LaserDissipation as LaserDissipationCap};
use mekanism_api::radiation::capability::{RADIATION_SHIELDING, RadiationShielding};
use mekanism_components::containers::ComponentBackedAccess;
use mekanism_components::containers::energy::{
    ComponentBackedEnergyContainer, ComponentBackedEnergyHandler, always_allow_energy,
};
use mekanism_components::containers::resource::{
    AttachedResources, ComponentBackedResourceContainer, ComponentBackedResourceHandler,
};
use mekanism_config::MekanismConfig;
use mekanism_items::{ItemEnergized, JetpackMode};
use mod_api::{
    ClientHost, Component, ComponentId, EquipmentSlot, Host, HostTransaction, ITEM_ENERGY,
    ITEM_FLUIDS, Identifier, InventoryTickEvent, IsNotReplaceableByPickActionEvent, Item,
    ItemBarEvent, ItemDestroyedEvent, ItemPart, ItemPlace, ItemStack, Rarity, Registrar,
    ServerHost, ShouldCauseBlockBreakResetEvent, SupportsEnchantmentEvent, Tag,
};
use std::sync::{Arc, LazyLock};

/// The module that doubles the piece's energy capacity (`MekanismModules.ENERGY_UNIT`).
pub const ENERGY_UNIT: &str = "mekanism:energy_unit";

/// The module that unlocks the helmet's tank.
pub const NUTRITIONAL_INJECTION_UNIT: &str = "mekanism:nutritional_injection_unit";

/// The module that unlocks the chestplate's hydrogen tank.
pub const JETPACK_UNIT: &str = "mekanism:jetpack_unit";

/// The module that gives the piece radiation shielding.
pub const RADIATION_SHIELDING_UNIT: &str = "mekanism:radiation_shielding_unit";

/// The module that gives the piece laser dissipation.
pub const LASER_DISSIPATION_UNIT: &str = "mekanism:laser_dissipation_unit";

/// The fluid the helmet's tank holds (`MekanismFluids.NUTRITIONAL_PASTE`).
pub const NUTRITIONAL_PASTE: &str = "mekanism:nutritional_paste";

/// The chemical the chestplate's tank holds (`ChemicalIds.HYDROGEN`).
pub const HYDROGEN: &str = "mekanism:hydrogen";

/// A fill-only tank a piece offers (`GenericTankSpec.createFillOnly`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TankSpec {
    /// The resource the tank takes.
    pub resource: &'static str,
    /// How much one transfer may move (`transferRate`).
    pub transfer_rate: i32,
    /// How much it holds (`capacity`), or `0` when the capacity depends on an installed module.
    pub capacity: i64,
    /// The module that has to be installed for the tank to exist.
    pub required_module: &'static str,
    /// Whether the tank's capacity is multiplied by that module's installed count
    /// (`mekaSuitJetpackMaxStorage * module.getInstalledCount()`).
    pub per_module_unit: bool,
}

impl TankSpec {
    /// The capacity with `installed` units of [`Self::required_module`] installed.
    pub fn capacity_for(&self, installed: u32) -> i64 {
        if self.per_module_unit {
            self.capacity * i64::from(installed)
        } else {
            self.capacity
        }
    }
}

/// Which piece of the MekaSuit this is (`ArmorType`), in vanilla's slot order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MekaSuitPart {
    /// The helmet.
    Helmet,
    /// The chestplate.
    Chestplate,
    /// The leggings.
    Leggings,
    /// The boots.
    Boots,
}

impl MekaSuitPart {
    /// Every piece.
    pub const ALL: [Self; 4] = [Self::Helmet, Self::Chestplate, Self::Leggings, Self::Boots];

    /// The item's registry id (`MekanismItems.java:126-141`).
    pub const fn id(self) -> &'static str {
        match self {
            Self::Helmet => "mekanism:mekasuit_helmet",
            Self::Chestplate => "mekanism:mekasuit_bodyarmor",
            Self::Leggings => "mekanism:mekasuit_pants",
            Self::Boots => "mekanism:mekasuit_boots",
        }
    }

    /// The equipment slot the piece goes in (`ArmorType.getSlot`).
    pub const fn slot(self) -> EquipmentSlot {
        match self {
            Self::Helmet => EquipmentSlot::Head,
            Self::Chestplate => EquipmentSlot::Chest,
            Self::Leggings => EquipmentSlot::Legs,
            Self::Boots => EquipmentSlot::Feet,
        }
    }

    /// The vanilla `ArmorType` name: the suffix of the armour modifiers' ids
    /// (`minecraft:armor.helmet`).
    pub const fn armor_type_name(self) -> &'static str {
        match self {
            Self::Helmet => "helmet",
            Self::Chestplate => "chestplate",
            Self::Leggings => "leggings",
            Self::Boots => "boots",
        }
    }

    /// The vanilla slot name (`minecraft:equippable`'s `slot` and the modifier's `slot`).
    pub const fn slot_name(self) -> &'static str {
        match self {
            Self::Helmet => "head",
            Self::Chestplate => "chest",
            Self::Leggings => "legs",
            Self::Boots => "feet",
        }
    }

    /// The armour points the piece gives (`MekanismArmorMaterials.MEKASUIT`'s `defense` map,
    /// `startup.toml`'s `mekaSuit*Armor`).
    pub fn armor_points(self) -> i32 {
        let startup = MekanismConfig::startup();
        match self {
            Self::Helmet => startup.meka_suit_helmet_armor.get(),
            Self::Chestplate => startup.meka_suit_body_armor_armor.get(),
            Self::Leggings => startup.meka_suit_pants_armor.get(),
            Self::Boots => startup.meka_suit_boots_armor.get(),
        }
    }

    /// `ItemMekaSuitArmor`'s declaration (`ItemMekaSuitArmor.java:104-110`, as
    /// `MekanismItems.java:128-141` registers it): one epic, unstackable, fire-resistant piece in
    /// its own slot, wearing `mekanism:mekasuit`, with the material's armour modifiers, the
    /// reduced-visibility component and an empty module container. It takes no durability damage
    /// (its shield is energy), so it copies vanilla's own item defaults rather than an armour
    /// item's.
    pub fn declaration(self) -> Item {
        let startup = MekanismConfig::startup();
        let components: Vec<ComponentPatch> = vec![
            armor_attributes(
                self.armor_type_name(),
                self.slot_name(),
                f64::from(self.armor_points()),
                f64::from(startup.meka_suit_toughness.get()),
                f64::from(startup.meka_suit_knockback_resistance.get()),
            ),
            equippable(self.slot_name(), MEKASUIT_ASSET),
            fire_resistant(),
            reduced_mob_visibility(),
            empty_module_container(),
        ];
        declare(
            self.id(),
            "minecraft:stick",
            Some(1),
            Rarity::Epic,
            components,
        )
    }

    /// The piece's laser dissipation and refraction (`ItemMekaSuitArmor`'s constructor).
    pub const fn laser(self) -> LaserDissipation {
        match self {
            Self::Helmet => LaserDissipation::HELMET,
            Self::Chestplate => LaserDissipation::CHESTPLATE,
            Self::Leggings => LaserDissipation::LEGGINGS,
            Self::Boots => LaserDissipation::BOOTS,
        }
    }

    /// The base energy capacity (`mekaSuitBase<Slot>EnergyCapacity`), before energy units.
    pub fn base_energy_capacity(self) -> i64 {
        let gear = MekanismConfig::gear();
        match self {
            Self::Helmet => gear.meka_suit_base_helmet_energy_capacity.get(),
            Self::Chestplate => gear.meka_suit_base_chestplate_energy_capacity.get(),
            Self::Leggings => gear.meka_suit_base_leggings_energy_capacity.get(),
            Self::Boots => gear.meka_suit_base_boots_energy_capacity.get(),
        }
    }

    /// The base charge rate (`mekaSuitBase<Slot>ChargeRate`).
    pub fn base_charge_rate(self) -> f64 {
        let gear = MekanismConfig::gear();
        match self {
            Self::Helmet => gear.meka_suit_base_helmet_charge_rate.get(),
            Self::Chestplate => gear.meka_suit_base_chestplate_charge_rate.get(),
            Self::Leggings => gear.meka_suit_base_leggings_charge_rate.get(),
            Self::Boots => gear.meka_suit_base_boots_charge_rate.get(),
        }
    }

    /// The piece's capacity with `energy_units` energy units installed
    /// (`ModuleEnergyUnit.getEnergyCapacity`).
    pub fn energy_capacity(self, energy_units: u32) -> i64 {
        EnergyUnit::capacity(self.base_energy_capacity(), energy_units)
    }

    /// The tank the piece offers, if any.
    pub fn tank(self) -> Option<TankSpec> {
        let gear = MekanismConfig::gear();
        match self {
            Self::Helmet => Some(TankSpec {
                resource: NUTRITIONAL_PASTE,
                transfer_rate: gear.meka_suit_nutritional_transfer_rate.get(),
                capacity: gear.meka_suit_nutritional_max_storage.get(),
                required_module: NUTRITIONAL_INJECTION_UNIT,
                per_module_unit: false,
            }),
            Self::Chestplate => Some(TankSpec {
                resource: HYDROGEN,
                transfer_rate: gear.meka_suit_jetpack_transfer_rate.get(),
                capacity: gear.meka_suit_jetpack_max_storage.get(),
                required_module: JETPACK_UNIT,
                per_module_unit: true,
            }),
            _ => None,
        }
    }

    /// Whether the piece may walk on powdered snow (`canWalkOnPowderedSnow`): the boots.
    pub const fn walks_on_powdered_snow(self) -> bool {
        matches!(self, Self::Boots)
    }

    /// The armour bar (`isBarVisible`/`getBarWidth`), showing the charge.
    pub fn bar(self, stored: i64, energy_units: u32) -> Option<(i32, u32)> {
        ItemEnergized::bar(stored, self.energy_capacity(energy_units))
    }

    /// `supportsSlotType`: the piece's own slot, and only while some installed module answers a
    /// mode key (radial modes are the Meka-Tool's).
    pub fn supports_slot_type(self, slot: EquipmentSlot, any_handles_mode_change: bool) -> bool {
        slot == self.slot() && any_handles_mode_change
    }

    /// `canUseJetpack`: the chestplate, when the jetpack unit is enabled or when another enabled
    /// module claims the jump override channel.
    pub fn can_use_jetpack(self, jetpack_enabled: bool, any_override_jump: bool) -> bool {
        if self != Self::Chestplate {
            return false;
        }
        jetpack_enabled || any_override_jump
    }

    /// The mask's flags for a module type id: whether an enabled module claims the jump override.
    pub fn claims_jump_override(exclusive_flags: u32, enabled: bool) -> bool {
        enabled && (exclusive_flags & ExclusiveFlag::OverrideJump.mask()) != 0
    }

    /// `getJetpackMode`: the configured mode, or [`JetpackMode::Disabled`] without the unit.
    pub fn jetpack_mode(unit: Option<&JetpackUnit>) -> JetpackMode {
        unit.map_or(JetpackMode::Disabled, JetpackUnit::item_mode)
    }

    /// `useJetpackFuel`: `0.15` thrust per unit of hydrogen, scaled by the multiplier.
    ///
    /// The caller extracts `ceil(thrustMultiplier)` hydrogen first and passes how much it got; a
    /// short extraction means less thrust, never a failed jump.
    pub fn thrust_for(extracted: u32) -> f64 {
        JetpackUnit::fuel_to_thrust(extracted)
    }

    /// `onGlideDamage`: the glide tick's energy, paid as far as the piece can.
    pub fn glide_energy() -> u32 {
        crate::mekasuit::movement::ElytraUnit::glide_energy()
    }

    /// Whether the piece's stack holds enough energy for an elytra tick
    /// (`ModuleElytraUnit`'s `hasEnoughEnergy` in the attribute hook).
    pub fn can_glide(stack: &ItemStack) -> bool {
        stack_has_energy(stack, Self::glide_energy())
    }

    /// The level a module grants of `enchantment` (`getEnchantmentLevel`): the module's own level,
    /// or the item's built-in one, whichever is higher.
    pub fn enchantment_level(module_level: u32, built_in_level: u32) -> u32 {
        module_level.max(built_in_level)
    }

    /// `isNotReplaceableByPickAction`: never replaced while modules are installed.
    pub fn not_replaceable(has_modules: bool) -> bool {
        has_modules
    }

    /// The module id of the radiation shielding unit, for the capability gate
    /// (`attachCapabilities`).
    pub fn shielding_module() -> Identifier {
        Identifier::parse(RADIATION_SHIELDING_UNIT).expect("static id")
    }

    /// The module id of the laser dissipation unit.
    pub fn dissipation_module() -> Identifier {
        Identifier::parse(LASER_DISSIPATION_UNIT).expect("static id")
    }

    /// The helmet's tank fluid id, as a module config would name it.
    pub fn paste() -> Identifier {
        Identifier::parse(NUTRITIONAL_PASTE).expect("static id")
    }

    /// The jetpack unit's id, for a caller that has a container rather than an id.
    pub fn jetpack_unit() -> Identifier {
        Identifier::parse(module_config::JETPACK_MODE).expect("static id")
    }

    /// Resolves a MekaSuit piece from its canonical item id (`MekanismItems.java:126-141`).
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "mekanism:mekasuit_helmet" => Some(Self::Helmet),
            "mekanism:mekasuit_bodyarmor" => Some(Self::Chestplate),
            "mekanism:mekasuit_pants" => Some(Self::Leggings),
            "mekanism:mekasuit_boots" => Some(Self::Boots),
            _ => None,
        }
    }

    /// The player inventory slot number (`Inventory.tick` / `ItemPlace::PlayerSlot`) where this
    /// armour piece is worn (`100` feet to `103` head).
    pub const fn inventory_slot(self) -> i32 {
        match self {
            Self::Boots => 100,
            Self::Leggings => 101,
            Self::Chestplate => 102,
            Self::Helmet => 103,
        }
    }

    /// The radiation shielding ratio when `RADIATION_SHIELDING_UNIT` is enabled
    /// (`ItemMekaSuitArmor.java:267` -> `ItemHazmatSuitArmor.getShieldingByArmor`).
    pub const fn radiation_shielding_ratio(self) -> f64 {
        match self {
            Self::Helmet => 0.25,
            Self::Chestplate => 0.4,
            Self::Leggings => 0.2,
            Self::Boots => 0.15,
        }
    }

    /// Counts installed `mekanism:energy_unit` modules on `stack` (`ModuleEnergyUnit.java:18-24`).
    pub fn installed_energy_units(host: &dyn Host, stack: &ItemStack) -> u32 {
        static ID: LazyLock<Identifier> =
            LazyLock::new(|| Identifier::parse(ENERGY_UNIT).expect("static id"));
        ModuleContainerCodec
            .read_from_stack(host, stack)
            .map_or(0, |container| container.installed_count(&ID))
    }

    /// Builds this piece's production `ITEM_ENERGY` handler (`MekanismItems.java:126-141`,
    /// `EnergyContainerBuilder.java:73-81`, `ModuleEnergyUnit.java:18-24`).
    ///
    /// Capacity scales dynamically with installed `mekanism:energy_unit` modules (`base * 2^n`).
    /// Both insert and extract are enabled on the Sunrise `ITEM_ENERGY` surface so module ticks
    /// (`Module.useAllEnergy`, `SolarRechargingUnit`, `GeothermalGeneratorUnit`) and chargers
    /// share the same transactional component store (`mekanism:energy`).
    pub fn energy_handler(self, place: ItemPlace) -> ComponentBackedEnergyHandler {
        let access = ComponentBackedAccess::new(place, None);
        ComponentBackedEnergyHandler::new(access, move |place| {
            let place_for_cap = place.clone();
            let max_energy = Arc::new(move |host: &mut dyn ServerHost| {
                let installed = place_for_cap
                    .with_stack(host, |view| view.project())
                    .flatten()
                    .map_or(0, |stack| Self::installed_energy_units(host, &stack));
                self.energy_capacity(installed)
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

    /// Builds the helmet's nutritional-paste fluid tank (`ItemMekaSuitArmor.java:113-118`).
    ///
    /// Returns `None` for non-helmet pieces. When `NUTRITIONAL_INJECTION_UNIT` is absent the tank
    /// reports zero capacity and refuses insertion.
    pub fn fluid_handler(
        self,
        host: &mut dyn ServerHost,
        place: ItemPlace,
    ) -> Option<ComponentBackedResourceHandler<FluidResource>> {
        if self != Self::Helmet {
            return None;
        }
        static UNIT: LazyLock<Identifier> =
            LazyLock::new(|| Identifier::parse(NUTRITIONAL_INJECTION_UNIT).expect("static id"));
        let cap = if place
            .with_stack(host, |view| view.project())
            .flatten()
            .and_then(|stack| ModuleContainerCodec.read_from_stack(host, &stack))
            .is_some_and(|container| container.has(&UNIT))
        {
            MekanismConfig::gear()
                .meka_suit_nutritional_max_storage
                .get()
        } else {
            0
        };
        let access = ComponentBackedAccess::new(place, None);
        Some(
            ComponentBackedResourceHandler::new(access, 1, move |place, index| {
                Arc::new(ComponentBackedResourceContainer::new(
                    place,
                    ComponentId::new("mekanism:fluids").expect("valid component id"),
                    Arc::new(FluidResourceCodec),
                    Arc::new(|_| Some(AttachedResources::with_empty_slots(1))),
                    index,
                    Arc::new(|_, _| true),
                    Arc::new(|_, _| true),
                    Arc::new(|host, fluid: &FluidResource| {
                        let id = match fluid.fluid() {
                            mod_api::FluidIdentity::Resolved(key) => key.id(host),
                            mod_api::FluidIdentity::Unresolved(name) => Some(name.id().as_str()),
                            _ => None,
                        };
                        id == Some(NUTRITIONAL_PASTE)
                    }),
                    Arc::new(move |_| cap),
                    None,
                    None,
                ))
            })
            .with_automation_type(AutomationType::Manual),
        )
    }

    /// Builds the chestplate's hydrogen chemical tank (`ItemMekaSuitArmor.java:119-131`).
    ///
    /// Returns `None` for non-chestplate pieces. Capacity is `mekaSuitJetpackMaxStorage * installed`
    /// without requiring the jetpack unit to be enabled (`ItemMekaSuitArmor.java:121`).
    pub fn chemical_handler(
        self,
        host: &mut dyn ServerHost,
        place: ItemPlace,
    ) -> Option<ComponentBackedResourceHandler<ChemicalResource>> {
        if self != Self::Chestplate {
            return None;
        }
        static UNIT: LazyLock<Identifier> =
            LazyLock::new(|| Identifier::parse(JETPACK_UNIT).expect("static id"));
        let installed = place
            .with_stack(host, |view| view.project())
            .flatten()
            .and_then(|stack| ModuleContainerCodec.read_from_stack(host, &stack))
            .map_or(0, |container| container.installed_count(&UNIT));
        let cap = MekanismConfig::gear().meka_suit_jetpack_max_storage.get() * i64::from(installed);
        let access = ComponentBackedAccess::new(place, None);
        Some(
            ComponentBackedResourceHandler::new(access, 1, move |place, index| {
                Arc::new(ComponentBackedResourceContainer::new(
                    place,
                    ComponentId::new("mekanism:chemicals").expect("valid component id"),
                    Arc::new(ChemicalResourceCodec),
                    Arc::new(|_| Some(AttachedResources::with_empty_slots(1))),
                    index,
                    Arc::new(|_, _| true),
                    Arc::new(|_, _| true),
                    Arc::new(|_, chem: &ChemicalResource| chem.id().as_str() == HYDROGEN),
                    Arc::new(move |_| cap),
                    None,
                    None,
                ))
            })
            .with_automation_type(AutomationType::Manual),
        )
    }

    /// Registers this MekaSuit piece's item capabilities (`ITEM_ENERGY`, `RADIATION_SHIELDING`,
    /// `LASER_DISSIPATION`, plus `ITEM_FLUIDS` on helmet and `ITEM_CHEMICALS` on chestplate) and
    /// its [`MekaSuitItemPart`] (`ItemMekaSuitArmor.java:144-274`).
    pub fn register(self, registrar: &mut dyn Registrar) {
        let id = self.id();
        registrar.item_capability(&ITEM_ENERGY, id, move |_, place| {
            Some(Box::new(self.energy_handler(place.clone())))
        });
        if self == Self::Helmet {
            registrar.item_capability(&ITEM_FLUIDS, id, move |host, place| {
                self.fluid_handler(host, place.clone())
                    .map(|h| Box::new(h) as Box<dyn mod_api::ResourceHandler<FluidResource>>)
            });
        }
        if self == Self::Chestplate {
            registrar.item_capability(&ITEM_CHEMICALS, id, move |host, place| {
                self.chemical_handler(host, place.clone())
                    .map(|h| Box::new(h) as Box<dyn mod_api::ResourceHandler<ChemicalResource>>)
            });
        }
        registrar.item_capability(&RADIATION_SHIELDING, id, move |host, place| {
            let stack = place.with_stack(host, |view| view.project()).flatten()?;
            let container = ModuleContainerCodec.read_from_stack(host, &stack)?;
            container.has_enabled(&Self::shielding_module()).then(|| {
                Box::new(MekaSuitRadiationShielding(self.radiation_shielding_ratio()))
                    as Box<dyn RadiationShielding>
            })
        });
        registrar.item_capability(&LASER_DISSIPATION, id, move |host, place| {
            let stack = place.with_stack(host, |view| view.project()).flatten()?;
            let container = ModuleContainerCodec.read_from_stack(host, &stack)?;
            container.has_enabled(&Self::dissipation_module()).then(|| {
                Box::new(LaserDissipationHandler::new(self.laser())) as Box<dyn LaserDissipationCap>
            })
        });
        let key = registrar.item_key(id);
        registrar.item_part(key, MekaSuitItemPart { part: self });
    }

    /// Registers capabilities and item Parts for all four MekaSuit pieces.
    pub fn register_all(registrar: &mut dyn Registrar) {
        for part in Self::ALL {
            part.register(registrar);
        }
    }
}

/// `LaserDissipationHandler` (`mekanism.common.capabilities.laser.item.LaserDissipationHandler`):
/// exposes a MekaSuit piece's laser dissipation and refraction fractions while its
/// `mekanism:laser_dissipation_unit` is enabled (`ItemMekaSuitArmor.java:270-273`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaserDissipationHandler {
    dissipation: f32,
    refraction: f32,
}

impl LaserDissipationHandler {
    /// Creates a handler from a piece's [`LaserDissipation`] constants, clamping both to `0.0..=1.0`.
    pub fn new(values: LaserDissipation) -> Self {
        Self {
            dissipation: values.dissipation.clamp(0.0, 1.0),
            refraction: values.refraction.clamp(0.0, 1.0),
        }
    }
}

impl LaserDissipationCap for LaserDissipationHandler {
    fn dissipation_percent(&self, _host: &mut dyn ServerHost) -> f32 {
        self.dissipation
    }

    fn refraction_percent(&self, _host: &mut dyn ServerHost) -> f32 {
        self.refraction
    }
}

/// Radiation shielding capability exposed by a MekaSuit piece with `RADIATION_SHIELDING_UNIT`
/// enabled (`ItemMekaSuitArmor.java:263-268`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MekaSuitRadiationShielding(pub f64);

impl RadiationShielding for MekaSuitRadiationShielding {
    fn radiation_shielding(&self, _host: &dyn Host) -> f64 {
        self.0
    }
}

/// Presence descriptor for `minecraft:enchantable` (`ItemSpecialArmor.supportsEnchantment`).
struct EnchantableComponent;

impl Component for EnchantableComponent {
    type Value = ();

    fn id(&self) -> &str {
        "minecraft:enchantable"
    }

    fn decode(&self, _: &Tag) -> Option<()> {
        Some(())
    }

    fn encode(&self, (): ()) -> Tag {
        Tag::Compound(Default::default())
    }
}

/// Per-stack `ItemPart` for a MekaSuit piece (`ItemMekaSuitArmor.java:144-236,345-349`).
///
/// Drives:
/// - `item_bar`: energy charge bar scaled by installed `mekanism:energy_unit` count;
/// - `inventory_tick`: server-side live module dispatch in a single root transaction for installed
///   enabled modules when worn in an armor slot (`100..=103`);
/// - `is_not_replaceable_by_pick_action`: protects stacks carrying installed modules;
/// - `item_destroyed`: spills installed module stacks into `event.drops`;
/// - `supports_enchantment`: refuses enchantments unless `minecraft:enchantable` is present;
/// - `should_cause_block_break_reset`: suppresses break resets on same-item component churn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MekaSuitItemPart {
    /// Which MekaSuit piece this part serves.
    pub part: MekaSuitPart,
}

#[mod_api::sunrise_part]
impl ItemPart for MekaSuitItemPart {
    fn item_bar(&self, host: &dyn ClientHost, event: &mut ItemBarEvent<'_>) {
        let energy_units = MekaSuitPart::installed_energy_units(host, event.stack);
        *event.bar = self.part.bar(stack_energy(event.stack), energy_units);
    }

    fn inventory_tick(&self, host: &mut dyn ServerHost, event: &mut InventoryTickEvent<'_>) {
        // ItemMekaSuitArmor.java:219-236: tick installed modules only while worn in an armor slot.
        if !(100..=103).contains(&event.slot) {
            return;
        }
        let player_uuid = match event.place {
            ItemPlace::PlayerSlot { player, .. } => *player,
            _ => return,
        };
        let Some(player) = host.player(player_uuid) else {
            return;
        };
        let Some(stack) = event
            .place
            .with_stack(host, |view| view.project())
            .flatten()
        else {
            return;
        };
        let Some(container) = ModuleContainerCodec.read_from_stack(host, &stack) else {
            return;
        };
        if container.module_list().is_empty() {
            return;
        }
        if let Err(error) = host.transaction(|host, tx| {
            for module in container.module_list() {
                module.tick_server(module, event.place, player, host, tx);
            }
            Ok::<(), ()>(())
        }) {
            log::error!(
                "MekaSuit {} server module tick transaction failed: {error:?}",
                self.part.id()
            );
        }
    }

    fn is_not_replaceable_by_pick_action(
        &self,
        host: &dyn Host,
        event: &mut IsNotReplaceableByPickActionEvent<'_>,
    ) {
        if let Some(container) = ModuleContainerCodec.read_from_stack(host, event.stack)
            && MekaSuitPart::not_replaceable(!container.module_list().is_empty())
        {
            event.not_replaceable = true;
        }
    }

    fn item_destroyed(&self, host: &mut dyn ServerHost, event: &mut ItemDestroyedEvent<'_, '_>) {
        // ItemMekaSuitArmor.java:145-147: drop installed module items when the suit piece is destroyed.
        let Some(container) = ModuleContainerCodec.read_from_stack(host, event.stack) else {
            return;
        };
        let helper = Helper::global();
        for module in container.module_list() {
            let id = module.data().id();
            match helper.module_stack(host, id, module.installed_count()) {
                Ok(Some(drop)) => {
                    if let Err(error) = event.drops.push(drop) {
                        log::error!(
                            "dropping module {id} for {} refused: {error:?}",
                            self.part.id()
                        );
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    log::error!(
                        "building dropped module {id} for {}: {error}",
                        self.part.id()
                    );
                }
            }
        }
    }

    fn supports_enchantment(
        &self,
        _host: &dyn Host,
        event: &mut SupportsEnchantmentEvent<'_>,
    ) -> Option<bool> {
        if event.stack.get(&EnchantableComponent).is_none() {
            Some(false)
        } else {
            None
        }
    }

    fn should_cause_block_break_reset(
        &self,
        _host: &dyn ClientHost,
        event: &mut ShouldCauseBlockBreakResetEvent<'_>,
    ) {
        if let Some(held) = event.held
            && held.item() == event.stack.item()
        {
            event.reset = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::{JavaString, Tag};

    /// The four declarations are `MekanismItems.java:128-141` over `ItemMekaSuitArmor.java:104-110`:
    /// epic, unstackable, fire resistant, equippable in their own slot with the `mekanism:mekasuit`
    /// asset, carrying the reduced-visibility component and an empty module container, and the
    /// armour attributes `MekanismArmorMaterials.java:17-30` builds — vanilla netherite's defence
    /// per piece (3, 8, 6, 3), toughness 3.0 and knockback resistance 0.1 are
    /// `MekanismConfig.startup`'s own defaults for the MekaSuit.
    #[test]
    fn each_mekasuit_piece_declares_itemmekasuitarmors_properties() {
        for (part, id, slot, armor_type, defense) in [
            (
                MekaSuitPart::Helmet,
                "mekanism:mekasuit_helmet",
                "head",
                "helmet",
                3.0,
            ),
            (
                MekaSuitPart::Chestplate,
                "mekanism:mekasuit_bodyarmor",
                "chest",
                "chestplate",
                8.0,
            ),
            (
                MekaSuitPart::Leggings,
                "mekanism:mekasuit_pants",
                "legs",
                "leggings",
                6.0,
            ),
            (
                MekaSuitPart::Boots,
                "mekanism:mekasuit_boots",
                "feet",
                "boots",
                3.0,
            ),
        ] {
            let item = part.declaration();
            assert_eq!(item.id, id);
            assert_eq!(item.max_stack_size, Some(1), "{id}: `stacksTo(1)`");
            assert_eq!(item.rarity, Some(Rarity::Epic), "{id}: `rarity(EPIC)`");
            let component = |name: &str| {
                item.components
                    .iter()
                    .find(|(component, _)| component == name)
                    .and_then(|(_, value)| value.clone())
                    .unwrap_or_else(|| panic!("{id}: {name} is set"))
            };
            assert!(
                item.components
                    .iter()
                    .any(|(name, _)| name == "minecraft:damage_resistant"),
                "{id}: `fireResistant()`"
            );
            assert_eq!(
                component("minecraft:equippable"),
                Tag::compound([
                    ("slot", Tag::String(slot.into())),
                    ("asset_id", Tag::String("mekanism:mekasuit".into())),
                ]),
                "{id}: `Equippable.builder(slot).setAsset(MEKASUIT)`"
            );
            assert_eq!(
                component("minecraft:mob_visibility"),
                Tag::compound([
                    (
                        "targeting_entity_types",
                        Tag::String("#mekanism:mekasuit_reduced_visibility".into()),
                    ),
                    ("visibility", Tag::Float(0.9f32.to_bits())),
                ]),
                "{id}: `new MobVisibility(tag, 0.9F)`"
            );
            let Tag::List(modifiers) = component("minecraft:attribute_modifiers") else {
                panic!("{id}: the material's attributes are set");
            };
            let ids: Vec<&Tag> = modifiers
                .iter()
                .filter_map(|modifier| modifier.get("id"))
                .collect();
            let expected_id = Tag::String(JavaString::from(
                format!("minecraft:armor.{armor_type}").as_str(),
            ));
            assert!(
                ids.iter().all(|value| **value == expected_id),
                "{id}: every modifier is `minecraft:armor.{armor_type}`"
            );
            let amount = |attribute: &str| {
                modifiers
                    .iter()
                    .find(|modifier| modifier.get("type") == Some(&Tag::String(attribute.into())))
                    .and_then(|modifier| modifier.get("amount"))
                    .and_then(|amount| match amount {
                        Tag::Double(bits) => Some(f64::from_bits(*bits)),
                        _ => None,
                    })
            };
            assert_eq!(amount("minecraft:armor"), Some(defense), "{id}: defence");
            assert_eq!(
                amount("minecraft:armor_toughness"),
                Some(3.0),
                "{id}: `mekaSuitToughness`"
            );
            assert_eq!(
                amount("minecraft:knockback_resistance"),
                // The material holds it as a `float` and `AttributeModifier` widens it, exactly as
                // vanilla's own netherite helmet states it (`0.10000000149011612` in
                // `prepared/sunrise-client/26.3/items.json`).
                Some(f64::from(0.1f32)),
                "{id}: `mekaSuitKnockbackResistance`"
            );
            assert!(
                item.components
                    .iter()
                    .any(|(name, _)| name == crate::component::MODULE_CONTAINER_ID),
                "{id}: an empty module container"
            );
        }
    }

    #[test]
    fn laser_dissipation_matches_mekanism() {
        assert_eq!(MekaSuitPart::Helmet.laser().dissipation, 0.15);
        assert_eq!(MekaSuitPart::Helmet.laser().refraction, 0.2);
        assert_eq!(MekaSuitPart::Chestplate.laser().dissipation, 0.3);
        assert_eq!(MekaSuitPart::Chestplate.laser().refraction, 0.4);
        assert_eq!(MekaSuitPart::Leggings.laser().dissipation, 0.1875);
        assert_eq!(MekaSuitPart::Leggings.laser().refraction, 0.25);
        assert_eq!(MekaSuitPart::Boots.laser().dissipation, 0.1125);
        assert_eq!(MekaSuitPart::Boots.laser().refraction, 0.15);
    }

    #[test]
    fn energy_capacity_doubles_per_energy_unit() {
        let base = MekaSuitPart::Helmet.base_energy_capacity();
        assert_eq!(MekaSuitPart::Helmet.energy_capacity(0), base);
        assert_eq!(MekaSuitPart::Helmet.energy_capacity(1), base * 2);
        assert_eq!(MekaSuitPart::Helmet.energy_capacity(8), base * 256);
    }

    #[test]
    fn only_the_chestplate_flies_and_only_the_boots_walk_on_powder() {
        assert!(MekaSuitPart::Chestplate.can_use_jetpack(true, false));
        assert!(!MekaSuitPart::Chestplate.can_use_jetpack(false, false));
        assert!(MekaSuitPart::Chestplate.can_use_jetpack(false, true));
        assert!(!MekaSuitPart::Helmet.can_use_jetpack(true, true));
        assert!(MekaSuitPart::Boots.walks_on_powdered_snow());
        assert!(!MekaSuitPart::Helmet.walks_on_powdered_snow());
    }

    #[test]
    fn the_chestplate_tank_scales_with_the_jetpack_unit() {
        let tank = MekaSuitPart::Chestplate.tank().expect("tank");
        assert_eq!(tank.resource, HYDROGEN);
        let one = tank.capacity_for(1);
        assert_eq!(tank.capacity_for(3), one * 3);
        assert_eq!(MekaSuitPart::Boots.tank(), None);
    }
}
