// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Meka-Tool modules Mekanism registers (`MekanismModules`' Meka-Tool block, `:71-120`).
//!
//! Same shape as package E15's MekaSuit rows: a [`ModuleData`] declaration per module, in
//! registration order, with Mekanism's config defaults exactly as `MekanismModules.java` writes
//! them, plus the constructor that builds the behaviour from those configs.
//!
//! The `mekanism:module` registry itself is declared by E15 ([`mekanism_gear::Modules`]); this
//! crate opens it with [`ModuleRegister::open`] and adds its rows, which is what
//! `ModuleDeferredRegister` does for a second registration site in Java. A decoded stack resolves
//! its module types through [`crate::registry::Modules::module`], which checks this crate's rows
//! after E15's (`docs/gaps/port-e14.md`).

use crate::AtomicDisassembler;
use crate::mekatool::{
    AttackAmplificationUnit, AttackDamage, BlastRadius, BlastingUnit, ExcavationMode,
    ExcavationRange, ExcavationUnit, FarmingRadius, FarmingUnit, ShearingUnit, TeleportationUnit,
    VeinMiningUnit,
};
use mekanism_api::gear::config::{
    AnyModuleConfig, EnumConfigCodec, ModuleBooleanConfig, ModuleConfigCodec, ModuleConfigError,
    ModuleEnumConfig,
};
use mekanism_api::gear::{
    CustomModule, ExclusiveFlag, ModuleData, ModuleDataBuilder, ModuleDataError,
};
use mekanism_api::security::TypedSecurityUtils;
use mekanism_helpers::radial::{
    AnyRadialData, GenericRadialModeItem, RadialModeItem, walk_radial_path,
};
use mekanism_items::ItemConfigurator;
use mekanism_registration::ModuleRegister;
use mekanism_registration::custom::ModuleEntry;
use mekanism_security::security::ItemSecurityUtils;
use mod_api::{
    Host, HostTransaction, Identifier, ItemPlace, ItemRarity, ItemStack, PlayerRef, Registrar,
    ServerHost,
};
use std::sync::{Arc, OnceLock};

/// The radial provider for the declared item on this stack.
pub fn radial_item(
    host: &dyn Host,
    stack: &ItemStack,
) -> Option<&'static dyn GenericRadialModeItem> {
    match stack.item().id(host)? {
        AtomicDisassembler::ITEM_ID => Some(&AtomicDisassembler),
        ItemConfigurator::ITEM_ID => {
            static CONFIGURATOR: ItemConfigurator = ItemConfigurator::new();
            Some(&CONFIGURATOR)
        }
        _ => None,
    }
}

fn can_access(host: &mut dyn ServerHost, player: PlayerRef, place: &ItemPlace) -> bool {
    ItemSecurityUtils::get().can_access_player(host, player, Some(place))
}

struct HeldRadialItem {
    item: &'static dyn GenericRadialModeItem,
    stack: ItemStack,
    root: Arc<dyn AnyRadialData>,
}

impl HeldRadialItem {
    fn read(
        host: &mut dyn ServerHost,
        player: PlayerRef,
        place: &ItemPlace,
        access: impl FnOnce(&mut dyn ServerHost, PlayerRef, &ItemPlace) -> bool,
    ) -> Option<Self> {
        let stack = place.with_stack(host, |view| view.project())??;
        let item = radial_item(host, &stack)?;
        if !access(host, player, place) {
            return None;
        }
        let root = item.radial_data(&stack)?;
        Some(Self { item, stack, root })
    }
}

/// The accessible menu on the player's equipment place (PacketRadialModeChange.java:42–46).
pub fn radial_data(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    place: &ItemPlace,
) -> Option<Arc<dyn AnyRadialData>> {
    Some(HeldRadialItem::read(host, player, place, can_access)?.root)
}

/// Resolve the path against the current equipment and commit the choice to that place.
pub fn set_radial_mode(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    place: &ItemPlace,
    path: &[Identifier],
    representation: i32,
) -> bool {
    set_radial_mode_with_access(host, player, place, path, representation, can_access)
}

fn set_radial_mode_with_access(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    place: &ItemPlace,
    path: &[Identifier],
    representation: i32,
    access: impl FnOnce(&mut dyn ServerHost, PlayerRef, &ItemPlace) -> bool,
) -> bool {
    host.transaction(|host, tx| {
        let held = HeldRadialItem::read(host, player, place, access).ok_or(())?;
        let data = walk_radial_path(held.root.as_ref(), path).ok_or(())?;
        let mode = held
            .item
            .network_mode(&held.stack, data, representation)
            .ok_or(())?;
        held.item
            .set_mode_any(host, place, player, data, mode.as_ref(), Some(tx))
            .then_some(())
            .ok_or(())
    })
    .is_ok()
}

/// A module type as this crate declares it: its registry entry and its data.
#[derive(Clone, Copy, Debug)]
pub struct ModuleEntryRef {
    /// The registry entry.
    pub entry: ModuleEntry,
    /// The declared module type.
    pub data: &'static ModuleData,
}

/// The Meka-Tool modules (`MekanismModules`' Meka-Tool rows).
#[derive(Debug, Default)]
pub struct Modules;

impl Modules {
    /// Every module this crate declares, in registration order.
    pub fn all() -> &'static [ModuleEntryRef] {
        static ALL: OnceLock<Vec<ModuleEntryRef>> = OnceLock::new();
        ALL.get_or_init(build_all)
    }

    /// The declared module type with id `id`, if this crate declares it.
    pub fn module(id: &Identifier) -> Option<&'static ModuleData> {
        Self::all()
            .iter()
            .find(|entry| entry.data.id() == id)
            .map(|entry| entry.data)
    }

    /// Resolves a module type through E15's table first, then this crate's: what a
    /// `mekanism:module_container` decode needs, since a Meka-Tool carries both kinds.
    pub fn resolve(id: &Identifier) -> Option<&'static ModuleData> {
        mekanism_gear::Modules::module(id).or_else(|| Self::module(id))
    }

    /// Registers every module into the already-declared `mekanism:module` registry
    /// (`ModuleDeferredRegister` opened by E15).
    pub fn declare_all(registrar: &mut dyn Registrar) {
        let mut register = ModuleRegister::<&'static ModuleData>::open(registrar);
        for module in Self::all() {
            register.register(module.entry, module.data);
        }
    }
}

/// One declaration: its registry path and how to build a fresh [`ModuleData`].
type Declaration = (&'static str, fn() -> Result<ModuleData, ModuleDataError>);

/// Every declaration this crate makes, in `MekanismModules`' order.
fn declarations() -> Vec<Declaration> {
    vec![
        ("excavation_escalation_unit", excavation_escalation_unit),
        ("attack_amplification_unit", attack_amplification_unit),
        ("farming_unit", farming_unit),
        ("shearing_unit", shearing_unit),
        ("silk_touch_unit", silk_touch_unit),
        ("fortune_unit", fortune_unit),
        ("blasting_unit", blasting_unit),
        ("vein_mining_unit", vein_mining_unit),
        ("teleportation_unit", teleportation_unit),
    ]
}

/// Builds one declaration, panicking with the module's path when it does not declare.
fn declare(path: &str, build: fn() -> Result<ModuleData, ModuleDataError>) -> ModuleData {
    build().unwrap_or_else(|error| panic!("module {path} does not declare: {error}"))
}

/// Builds every declaration once and hands back `'static` references, as E15's table does.
fn build_all() -> Vec<ModuleEntryRef> {
    declarations()
        .into_iter()
        .map(|(path, build)| {
            let data: &'static ModuleData = Box::leak(Box::new(declare(path, build)));
            ModuleEntryRef {
                entry: ModuleEntry::mekanism(path),
                data,
            }
        })
        .collect()
}

/// A module config's id.
fn config_id(name: &str) -> Identifier {
    Identifier::parse(name).expect("static config id")
}

/// A boolean config's codec.
fn boolean_codec() -> Arc<dyn ModuleConfigCodec> {
    Arc::new(mekanism_api::gear::config::BooleanConfigCodec)
}

/// An enum config's codec, bounded to `selectable` values (`ModuleEnumConfig.codec`).
fn enum_codec<T: mekanism_api::gear::config::ModuleEnumValue>(
    selectable: usize,
) -> Result<Arc<dyn ModuleConfigCodec>, ModuleConfigError> {
    Ok(Arc::new(EnumConfigCodec::<T>::bounded(selectable)?))
}

/// A constructor that ignores the module's own configs (`customInstanced`).
fn instanced<M: CustomModule + 'static>(module: M) -> ModuleDataBuilder {
    ModuleDataBuilder::custom_instanced(Arc::new(module))
}

/// A boolean config built by a declaration (`ModuleBooleanConfig.create`).
fn boolean(name: &str, default: bool) -> Box<dyn AnyModuleConfig> {
    Box::new(ModuleBooleanConfig::create(config_id(name), default))
}

/// `MekanismModules.EXCAVATION_ESCALATION_UNIT`: four units, two modes each, a mode key and HUD.
fn excavation_escalation_unit() -> Result<ModuleData, ModuleDataError> {
    ModuleDataBuilder::custom(|module| Ok(Arc::new(ExcavationUnit::new(module)?)))
        .rarity(ItemRarity::Uncommon)?
        .max_stack_size(4)?
        .handles_mode_change()?
        .renders_hud()?
        .add_installed_count_config(
            |_| true,
            |installed| {
                Ok(Box::new(ModuleEnumConfig::create_bounded(
                    config_id(crate::mekatool::excavation::EXCAVATION_MODE),
                    ExcavationMode::Normal,
                    installed + 2,
                )?))
            },
            |installed| enum_codec::<ExcavationMode>(installed + 2),
        )?
        .build(config_id("mekanism:excavation_escalation_unit"))
}

/// `MekanismModules.ATTACK_AMPLIFICATION_UNIT`: four units, two damage steps each.
fn attack_amplification_unit() -> Result<ModuleData, ModuleDataError> {
    ModuleDataBuilder::custom(|module| Ok(Arc::new(AttackAmplificationUnit::new(module)?)))
        .rarity(ItemRarity::Uncommon)?
        .max_stack_size(4)?
        .renders_hud()?
        .add_installed_count_config(
            |_| true,
            |installed| {
                Ok(Box::new(ModuleEnumConfig::create_bounded(
                    config_id(crate::mekatool::attack::ATTACK_DAMAGE),
                    AttackDamage::Med,
                    installed + 2,
                )?))
            },
            |installed| enum_codec::<AttackDamage>(installed + 2),
        )?
        .build(config_id("mekanism:attack_amplification_unit"))
}

/// `MekanismModules.FARMING_UNIT`: exclusive with the block interactions.
fn farming_unit() -> Result<ModuleData, ModuleDataError> {
    ModuleDataBuilder::custom(|module| Ok(Arc::new(FarmingUnit::new(module)?)))
        .rarity(ItemRarity::Uncommon)?
        .max_stack_size(4)?
        .exclusive_flags(&[ExclusiveFlag::InteractBlock])
        .add_installed_count_config(
            |_| true,
            |installed| {
                Ok(Box::new(ModuleEnumConfig::create_bounded(
                    config_id(crate::mekatool::farming::FARMING_RADIUS),
                    FarmingRadius::Low,
                    installed + 1,
                )?))
            },
            |installed| enum_codec::<FarmingRadius>(installed + 1),
        )?
        .build(config_id("mekanism:farming_unit"))
}

/// `MekanismModules.SHEARING_UNIT`: an instanced module with no configs.
fn shearing_unit() -> Result<ModuleData, ModuleDataError> {
    instanced(ShearingUnit)
        .rarity(ItemRarity::Uncommon)?
        .exclusive_flags(&[ExclusiveFlag::InteractEntity, ExclusiveFlag::InteractBlock])
        .build(config_id("mekanism:shearing_unit"))
}

/// `MekanismModules.SILK_TOUCH_UNIT`: the enchantment-based module granting silk touch.
fn silk_touch_unit() -> Result<ModuleData, ModuleDataError> {
    instanced(mekanism_gear::shared::SimpleEnchantmentAwareUnit::new(
        "minecraft:silk_touch",
    ))
    .rarity(ItemRarity::Rare)?
    .exclusive_flags(&[ExclusiveFlag::OverrideDrops])
    .build(config_id("mekanism:silk_touch_unit"))
}

/// `MekanismModules.FORTUNE_UNIT`: the enchantment-based module granting fortune, three units.
fn fortune_unit() -> Result<ModuleData, ModuleDataError> {
    instanced(mekanism_gear::shared::SimpleEnchantmentAwareUnit::new(
        "minecraft:fortune",
    ))
    .rarity(ItemRarity::Rare)?
    .max_stack_size(3)?
    .exclusive_flags(&[ExclusiveFlag::OverrideDrops])
    .build(config_id("mekanism:fortune_unit"))
}

/// `MekanismModules.BLASTING_UNIT`: one radius per unit, a mode key and HUD.
fn blasting_unit() -> Result<ModuleData, ModuleDataError> {
    ModuleDataBuilder::custom(|module| Ok(Arc::new(BlastingUnit::new(module)?)))
        .rarity(ItemRarity::Rare)?
        .max_stack_size(4)?
        .handles_mode_change()?
        .renders_hud()?
        .add_installed_count_config(
            |_| true,
            |installed| {
                Ok(Box::new(ModuleEnumConfig::create_bounded(
                    config_id(crate::mekatool::blasting::BLAST_RADIUS),
                    BlastRadius::Low,
                    installed + 1,
                )?))
            },
            |installed| enum_codec::<BlastRadius>(installed + 1),
        )?
        .build(config_id("mekanism:blasting_unit"))
}

/// `MekanismModules.VEIN_MINING_UNIT`: the extended-mode boolean and one radius per unit.
fn vein_mining_unit() -> Result<ModuleData, ModuleDataError> {
    ModuleDataBuilder::custom(|module| Ok(Arc::new(VeinMiningUnit::new(module)?)))
        .rarity(ItemRarity::Rare)?
        .max_stack_size(4)?
        .handles_mode_change()?
        .renders_hud()?
        .add_config(
            boolean(crate::mekatool::vein::EXTENDED_MODE, false),
            boolean_codec(),
        )?
        .add_installed_count_config(
            |_| true,
            |installed| {
                Ok(Box::new(ModuleEnumConfig::create_bounded(
                    config_id(crate::mekatool::vein::EXCAVATION_RANGE),
                    ExcavationRange::Low,
                    installed + 1,
                )?))
            },
            |installed| enum_codec::<ExcavationRange>(installed + 1),
        )?
        .build(config_id("mekanism:vein_mining_unit"))
}

/// `MekanismModules.TELEPORTATION_UNIT`: epic, exclusive with every interaction, one boolean.
fn teleportation_unit() -> Result<ModuleData, ModuleDataError> {
    ModuleDataBuilder::custom(|module| Ok(Arc::new(TeleportationUnit::new(module))))
        .rarity(ItemRarity::Epic)?
        .exclusive_flags(&[
            ExclusiveFlag::InteractEmpty,
            ExclusiveFlag::InteractEntity,
            ExclusiveFlag::InteractBlock,
        ])
        .add_config(
            boolean(crate::mekatool::teleportation::REQUIRE_TARGET, true),
            boolean_codec(),
        )?
        .build(config_id("mekanism:teleportation_unit"))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::DisassemblerMode;
    use mekanism_api::security::{OwnerObject, SecurityUtils as _};
    use mekanism_components::registry::descriptors::OWNER;
    use mekanism_items::ConfiguratorMode;
    use mekanism_security::security::SecurityUtils;
    use mod_api::prelude::{ItemsHost, PlayersHost};
    use mod_api::testing::FakeHost;
    use mod_api::{DimensionKey, Hand, LevelRef, TransactionContext, WorldEpoch};

    fn equipped(id: &str) -> (FakeHost, PlayerRef, ItemPlace) {
        let mut host = FakeHost::new();
        let ids = [AtomicDisassembler::ITEM_ID, ItemConfigurator::ITEM_ID];
        host.registries.resolve_items(ids.map(config_id)).unwrap();
        for id in ids {
            host.registries
                .item_component(id, "minecraft:max_stack_size", mod_api::Tag::Int(1));
        }
        let key = host.item_key(&config_id(id)).unwrap();
        let player = host.players.join(
            7,
            1,
            LevelRef::new(WorldEpoch::new(1), DimensionKey::OVERWORLD),
        );
        player.selected_slot = 3;
        player.slots.insert(3, ItemStack::of(key));
        player.slots.insert(-106, ItemStack::of(key));
        let player = host.player(7).unwrap();
        let offhand = ItemPlace::PlayerHand {
            player: player.uuid(),
            hand: Hand::Off,
        };
        (host, player, offhand)
    }

    #[test]
    fn a_refused_mode_write_reaches_the_transaction() {
        use mekanism_items::interfaces::mode::{DisplayChange, ModeChange};
        use mod_api::{HostTransaction, ItemPlaceEditError, TransactionError};
        let (mut host, player, hand) = equipped(AtomicDisassembler::ITEM_ID);
        let current = host.players.get(7).unwrap().slots[&-106].clone();
        let result = host.transaction(|host, tx| {
            AtomicDisassembler.change_mode(
                host,
                tx,
                &ItemPlace::OneByOne(Box::new(hand)),
                player,
                1,
                DisplayChange::None,
            )
        });
        assert_eq!(
            result,
            Err(TransactionError::Aborted(
                ItemPlaceEditError::UnsupportedPlace
            ))
        );
        assert_eq!(host.players.get(7).unwrap().slots[&-106], current);
    }

    #[test]
    fn choosing_a_radial_mode_edits_only_the_addressed_stack() {
        // ItemConfigurator.java:74–80, 236–244; ItemAtomicDisassembler.java:91–92, 262–267.
        for (id, root_id, ordinal) in [
            ("mekanism:configurator", "mekanism:configurator_mode", 6),
            (
                "mekanism:atomic_disassembler",
                "mekanism:disassembler_mode",
                4,
            ),
        ] {
            let (mut host, player, offhand) = equipped(id);
            let root = radial_data(&mut host, player, &offhand).unwrap();
            assert_eq!(root.identifier(), &config_id(root_id));
            let before = host.players.get(7).unwrap().main_hand().unwrap().clone();
            assert!(set_radial_mode(&mut host, player, &offhand, &[], ordinal));
            let inventory = host.players.get(7).unwrap();
            assert_eq!(inventory.main_hand(), Some(&before));
            let offhand = &inventory.slots[&-106];
            let mode = radial_item(&host, offhand)
                .unwrap()
                .get_mode_any(offhand, root.as_ref())
                .unwrap();
            if id == "mekanism:configurator" {
                assert_eq!(
                    mode.downcast_ref::<ConfiguratorMode>(),
                    Some(&ConfiguratorMode::Rotate)
                );
            } else {
                assert_eq!(
                    mode.downcast_ref::<DisassemblerMode>(),
                    Some(&DisassemblerMode::Off)
                );
            }
        }
    }

    #[test]
    fn invalid_ordinals_and_paths_preserve_the_selected_mode() {
        // PacketRadialModeChange.java:47–54, 60–66. Both roots have no nested data.
        for (id, first_unknown) in [
            ("mekanism:configurator", 8),
            ("mekanism:atomic_disassembler", 5),
        ] {
            let (mut host, player, place) = equipped(id);
            assert!(set_radial_mode(&mut host, player, &place, &[], 1));
            let before = host.players.get(7).unwrap().slots.clone();
            assert!(!set_radial_mode(&mut host, player, &place, &[], -1));
            assert!(!set_radial_mode(
                &mut host,
                player,
                &place,
                &[],
                first_unknown
            ));
            assert!(!set_radial_mode(
                &mut host,
                player,
                &place,
                &[config_id("mekanism:missing")],
                0
            ));
            assert_eq!(host.players.get(7).unwrap().slots, before);
        }
    }

    /// The owner-only capability on the stack. FakeHost cannot install an item provider.
    struct Owner(u128);

    impl OwnerObject for Owner {
        fn owner_uuid(&self, _: &dyn Host) -> Option<u128> {
            Some(self.0)
        }
        fn owner_name(&self, _: &dyn Host) -> Option<String> {
            None
        }
        fn set_owner_uuid(
            &self,
            _: &mut dyn ServerHost,
            _: Option<u128>,
            _: Option<&TransactionContext>,
        ) {
        }
    }

    #[test]
    fn another_owners_locked_stack_refuses_the_choice() {
        // PacketRadialModeChange.java:42–45; SecurityUtils.java#canAccess checks an owner-only item.
        let (mut host, player, place) = equipped("mekanism:configurator");
        let stack = host
            .players
            .get_mut(7)
            .unwrap()
            .slots
            .get_mut(&-106)
            .unwrap();
        stack.set(&OWNER, 12).unwrap();
        let before = stack.clone();
        let access = |host: &mut dyn ServerHost, player, place: &ItemPlace| {
            let owner = Owner(
                place
                    .with_stack(host, |view| view.get(&OWNER))
                    .flatten()
                    .unwrap(),
            );
            SecurityUtils::get().can_access_player(host, player, None, Some(&owner))
        };
        assert!(!set_radial_mode_with_access(
            &mut host,
            player,
            &place,
            &[],
            6,
            access
        ));
        assert_eq!(host.players.get(7).unwrap().slots[&-106], before);
    }

    #[test]
    fn every_mekatool_module_is_declared_in_registration_order() {
        let paths: Vec<&str> = Modules::all()
            .iter()
            .map(|entry| entry.entry.registry_id().path_str())
            .collect();
        assert_eq!(
            paths,
            [
                "excavation_escalation_unit",
                "attack_amplification_unit",
                "farming_unit",
                "shearing_unit",
                "silk_touch_unit",
                "fortune_unit",
                "blasting_unit",
                "vein_mining_unit",
                "teleportation_unit",
            ]
        );
    }

    #[test]
    fn a_module_resolves_with_its_rarity_and_stack_size() {
        let fortune = Modules::module(&config_id("mekanism:fortune_unit")).unwrap();
        assert_eq!(fortune.rarity(), ItemRarity::Rare);
        assert_eq!(fortune.max_stack_size(), 3);
        let silk = Modules::module(&config_id("mekanism:silk_touch_unit")).unwrap();
        assert_eq!(silk.max_stack_size(), 1);
    }

    #[test]
    fn the_teleportation_unit_is_epic_and_exclusive() {
        let teleport = Modules::module(&config_id("mekanism:teleportation_unit")).unwrap();
        assert_eq!(teleport.rarity(), ItemRarity::Epic);
        assert!(teleport.exclusive_flags() & ExclusiveFlag::INTERACT_ANY != 0);
    }

    #[test]
    fn resolve_falls_back_from_e15s_table_to_this_one() {
        // E15's own energy unit resolves through the fallback's first half.
        assert!(Modules::resolve(&config_id("mekanism:energy_unit")).is_some());
        assert!(Modules::resolve(&config_id("mekanism:vein_mining_unit")).is_some());
        assert!(Modules::resolve(&config_id("mekanism:nonexistent_unit")).is_none());
    }
}
