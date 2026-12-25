// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Live per-stack gear capabilities, `ItemPart`s, attribute/enchantment/mining hooks, and
//! client/server jetpack + scuba ticks (`CommonPlayerTickHandler`, `ClientTickHandler`,
//! `ItemMekaSuitArmor`, `ItemMekaTool`, `ItemAtomicDisassembler`, `ItemJetpack`,
//! `ItemScubaTank`, `ItemScubaMask`, `ItemFreeRunners`, `ItemElectricBow`, `ItemHazmatSuitArmor`).

use std::ops::ControlFlow;
use std::sync::{LazyLock, Mutex, RwLock};

use mekanism_api::AutomationType;
use mekanism_api::chemical::{ChemicalResource, ITEM_CHEMICALS, ids as chemical_ids};
use mekanism_api::gear::{AnyModule, ModuleUseContext};
use mekanism_components::registry::descriptors;
use mekanism_gear::component::{
    ENCHANTMENTS_KEY, MODULE_CONTAINER_ID, MODULES_KEY, ModuleContainerCodec, decode_enchantments,
};
use mekanism_gear::container::InstalledModules;
use mekanism_gear::item::mekasuit::{JETPACK_UNIT, MekaSuitPart};
use mekanism_gear::item::mekatool::MekaTool;
use mekanism_gear::mekasuit::movement::JetpackUnit;
use mekanism_gear::mekasuit::protection::{InhalationPurificationUnit, should_speed_up_effect};
use mekanism_gear::module::{AMOUNT_KEY, CONFIG_KEY, Module, TYPE_KEY};
use mekanism_gear::{Helper, ceil_f64};
use mekanism_items::interfaces::jetpack::{
    JETPACK_MODE, JetpackItem, JetpackMode, JetpackMotion, get_player_jetpack_mode,
    handle_jetpack_motion,
};
use mekanism_network::codec::GearType;
use mekanism_tools_gear::gear::atomic_disassembler::{
    ATTACK_DAMAGE_ID, ATTACK_SPEED_ID, AtomicDisassembler, DisassemblerBar, DisassemblerMode,
};
use mekanism_tools_gear::gear::attributes::GearAttributes;
use mekanism_tools_gear::gear::canteen::Canteen;
use mekanism_tools_gear::gear::electric_bow::{self, ElectricBow, ElectricBowBar, ElectricBowPart};
use mekanism_tools_gear::gear::free_runners::{FreeRunners, FreeRunnersBar};
use mekanism_tools_gear::gear::hazmat::{self, HazmatSuit};
use mekanism_tools_gear::gear::jetpack::{Jetpack, JetpackPart};
use mekanism_tools_gear::gear::scuba_mask::ScubaMaskPart;
use mekanism_tools_gear::gear::scuba_tank::{self, ScubaTank};
use mekanism_tools_gear::gear::special_armor::SpecialArmorPart;
use mekanism_tools_gear::mekatool::{
    AttackAmplificationUnit, BlastingUnit, ExcavationMode, ExcavationUnit, FarmingUnit,
    TeleportationUnit,
};
use mekanism_tools_gear::registry::Modules as ToolsModules;
use mekanism_util::mekanism::is_playing_mode;
use mod_api::{
    ArrowLooseEvent, AttributeModifier, AttributeOperation, BlockPos, CanPerformActionEvent,
    ClientHost, Component, EntityInvulnerabilityCheckEvent, EntityRef, EquipmentSlot,
    EquipmentSlotGroup, Flow, GetEnchantmentLevelEvent, Hand, Host, HostBlockStates, HostSide,
    HostTransaction, HurtEnemyEvent, ITEM_ENERGY, ITEM_FLUIDS, Identifier, InteractionResult,
    IsNotReplaceableByPickActionEvent, ItemAbilityContext, ItemAttributeModifierEvent,
    ItemBarEvent, ItemDestroyedEvent, ItemKey, ItemPart, ItemPlace, ItemStack, ItemStackView,
    LegacyRandomSource, LevelHost, LevelSide, LivingDeathEvent, LivingRef, PlayerBreakSpeedEvent,
    PlayerDestroyedBlockEvent, PlayerHarvestCheckEvent, PlayerRef, RandomSource, Registrar,
    ResourceHandler, ServerHost, ShouldCauseBlockBreakResetEvent, SupportsEnchantmentEvent, Tag,
    TagMembers, TransactionError, UseItemEvent, UseOnEvent, Vec3, WorldgenRandom, mth,
};

use crate::KeySync;
use crate::base::player_state::PlayerState;

/// Resolved item keys for fast, allocation-free hook dispatch.
#[derive(Clone, Debug)]
struct GearKeys {
    attributes: GearAttributes,
    meka_tool: ItemKey,
    mekasuit: [ItemKey; 4],
    electric_bow: ItemKey,
    jetpack: ItemKey,
    jetpack_armored: ItemKey,
    scuba_tank: ItemKey,
    scuba_mask: ItemKey,
}

impl GearKeys {
    fn request(registrar: &mut dyn Registrar) -> Self {
        Self {
            attributes: GearAttributes::request(registrar),
            meka_tool: registrar.item_key("mekanism:meka_tool"),
            mekasuit: [
                registrar.item_key(MekaSuitPart::Helmet.id()),
                registrar.item_key(MekaSuitPart::Chestplate.id()),
                registrar.item_key(MekaSuitPart::Leggings.id()),
                registrar.item_key(MekaSuitPart::Boots.id()),
            ],
            electric_bow: registrar.item_key("mekanism:electric_bow"),
            jetpack: registrar.item_key(Jetpack::PLAIN.id()),
            jetpack_armored: registrar.item_key(Jetpack::ARMORED.id()),
            scuba_tank: registrar.item_key("mekanism:scuba_tank"),
            scuba_mask: registrar.item_key("mekanism:scuba_mask"),
        }
    }

    fn is_mekasuit(&self, item: ItemKey) -> bool {
        self.mekasuit.contains(&item)
    }

    fn is_standalone_jetpack(&self, item: ItemKey) -> bool {
        item == self.jetpack || item == self.jetpack_armored
    }
}

static GEAR_KEYS: RwLock<Option<GearKeys>> = RwLock::new(None);

fn with_gear_keys<R>(f: impl FnOnce(&GearKeys) -> R) -> Option<R> {
    let guard = GEAR_KEYS.read().unwrap_or_else(|e| e.into_inner());
    guard.as_ref().map(f)
}

/// Raw NBT view of `mekanism:module_container`, for hooks that receive no [`Host`].
struct RawModuleContainer;

impl Component for RawModuleContainer {
    type Value = Tag;

    fn id(&self) -> &str {
        MODULE_CONTAINER_ID
    }

    fn decode(&self, tag: &Tag) -> Option<Tag> {
        Some(tag.clone())
    }

    fn encode(&self, value: Tag) -> Tag {
        value
    }
}

/// Decodes a `mekanism:module_container` component without a [`Host`] using the built-in module
/// catalog (`mekanism_tools_gear::Modules::resolve`).
fn decode_container_static(tag: &Tag) -> Option<InstalledModules> {
    if !matches!(tag, Tag::Compound(_)) {
        return None;
    }
    let Tag::List(entries) = tag.get(MODULES_KEY)? else {
        return None;
    };
    let mut modules = Vec::with_capacity(entries.len());
    for entry in entries {
        let Some(Tag::String(raw_id)) = entry.get(TYPE_KEY) else {
            continue;
        };
        let Ok(id) = Identifier::parse(&raw_id.to_string_lossy()) else {
            continue;
        };
        let Some(data) = ToolsModules::resolve(&id) else {
            continue;
        };
        let amount = match entry.get(AMOUNT_KEY) {
            Some(Tag::Int(n)) => *n,
            Some(Tag::Byte(n)) => i32::from(*n),
            Some(Tag::Short(n)) => i32::from(*n),
            _ => continue,
        };
        let Ok(installed) = u32::try_from(amount) else {
            continue;
        };
        let module = match entry.get(CONFIG_KEY) {
            None => Module::new(data, installed),
            Some(cfg_tag) => match data.config_codec(installed as usize) {
                Ok(codec) => match codec.decode_tag(cfg_tag) {
                    Ok(decoded) if decoded.is_ok() => {
                        Module::with_configs(data, installed, decoded.configs)
                    }
                    _ => continue,
                },
                Err(_) => continue,
            },
        };
        if let Ok(module) = module {
            modules.push(module);
        }
    }
    let enchantments = decode_enchantments(tag.get(ENCHANTMENTS_KEY)?)?;
    Some(InstalledModules::create(modules, enchantments))
}

fn decode_view_container_static(stack: &ItemStackView<'_>) -> Option<InstalledModules> {
    let raw = stack.get(&RawModuleContainer)?;
    decode_container_static(&raw)
}

fn decode_stack_container_static(stack: &ItemStack) -> Option<InstalledModules> {
    let raw = stack.get(&RawModuleContainer)?;
    decode_container_static(&raw)
}

/// Registers all MekaSuit, Meka-Tool, and standalone gear capabilities and `ItemPart`s.
pub fn register(registrar: &mut dyn Registrar) {
    let keys = GearKeys::request(registrar);
    *GEAR_KEYS.write().unwrap_or_else(|e| e.into_inner()) = Some(keys.clone());

    // Production MekaSuit capabilities (`ITEM_ENERGY`, `ITEM_FLUIDS`, `ITEM_CHEMICALS`,
    // `RADIATION_SHIELDING`, `LASER_DISSIPATION`) and `MekaSuitItemPart` live module tick dispatch.
    MekaSuitPart::register_all(registrar);

    // Production Meka-Tool `ITEM_ENERGY` capability and `MekaToolItemPart`.
    MekaTool::register_energy_capability(registrar);
    registrar.item_part(keys.meka_tool, MekaToolItemPart);

    // Atomic Disassembler: `ITEM_ENERGY` + bar/hurt_enemy/enchantment/break-reset part.
    registrar.item_capability(&ITEM_ENERGY, "mekanism:atomic_disassembler", |_, place| {
        Some(Box::new(AtomicDisassembler::energy_handler(place.clone())))
    });
    if let Some(dis_key) = keys.attributes.atomic_disassembler {
        registrar.item_part(
            dis_key,
            DisassemblerBar {
                capacity: AtomicDisassembler::capacity(),
            },
        );
    }

    // Free Runners (plain + armored): `ITEM_ENERGY` + bar/enchantment/break-reset part.
    for variant in [FreeRunners::PLAIN, FreeRunners::ARMORED] {
        let id = variant.id();
        let key = registrar.item_key(id);
        registrar.item_capability(&ITEM_ENERGY, id, |_, place| {
            Some(Box::new(FreeRunners::energy_handler(place.clone())))
        });
        registrar.item_part(
            key,
            FreeRunnersBar {
                capacity: FreeRunners::capacity(),
            },
        );
    }

    // Electric Bow: `ITEM_ENERGY` + bar + enchantment/break-reset part.
    registrar.item_capability(&ITEM_ENERGY, "mekanism:electric_bow", |_, place| {
        Some(Box::new(ElectricBow::energy_handler(place.clone())))
    });
    registrar.item_part(
        keys.electric_bow,
        ElectricBowBar {
            capacity: ElectricBow::capacity(),
        },
    );
    registrar.item_part(keys.electric_bow, ElectricBowPart);

    // Jetpacks (plain + armored): `ITEM_CHEMICALS` (external fill, internal draw) + bar/enchantment.
    for variant in [Jetpack::PLAIN, Jetpack::ARMORED] {
        let id = variant.id();
        let key = registrar.item_key(id);
        registrar.item_capability(&ITEM_CHEMICALS, id, |_, place| {
            Some(Box::new(Jetpack::chemical_handler(
                place.clone(),
                AutomationType::External,
            )))
        });
        registrar.item_part(
            key,
            JetpackPart {
                capacity: Jetpack::capacity(),
            },
        );
    }

    // Scuba Tank: `ITEM_CHEMICALS` + bar/enchantment part.
    registrar.item_capability(&ITEM_CHEMICALS, "mekanism:scuba_tank", |_, place| {
        Some(Box::new(ScubaTank::chemical_handler(
            place.clone(),
            AutomationType::External,
        )))
    });
    registrar.item_part(keys.scuba_tank, ScubaTank.part());

    // Scuba Mask: Aqua Affinity + `minecraft:enchantable` gate.
    registrar.item_part(keys.scuba_mask, ScubaMaskPart);

    // Hazmat Suit: `RADIATION_SHIELDING` capability + unenchantable `SpecialArmorPart`.
    HazmatSuit::register_all(registrar);
    for (id, _) in hazmat::PIECES {
        let key = registrar.item_key(id);
        registrar.item_part(key, SpecialArmorPart);
    }

    // Canteen: `ITEM_FLUIDS` capability.
    registrar.item_capability(&ITEM_FLUIDS, "mekanism:canteen", |_, place| {
        Some(Box::new(Canteen::fluid_handler(
            place.clone(),
            AutomationType::External,
        )))
    });
}

fn equipment_stack(host: &dyn Host, living: LivingRef, slot: EquipmentSlot) -> Option<ItemStack> {
    living
        .with_equipment(host, slot, |view| view.project())
        .flatten()
}

/// Reads a verified MekaGear stack's module container (`IModuleContainerItem.getModuleContainer`),
/// returning `None` when no `mekanism:module_container` component is present.
fn read_gear_container(
    host: &dyn Host,
    stack: &ItemStack,
) -> Option<mekanism_gear::InstalledModules> {
    ModuleContainerCodec.read_from_stack(host, stack)
}

fn read_gear_container_at(
    host: &mut dyn ServerHost,
    place: &ItemPlace,
) -> Option<mekanism_gear::InstalledModules> {
    let stack = place.with_stack(host, |view| view.project()).flatten()?;
    read_gear_container(host, &stack)
}

/// Per-stack `ItemPart` for `mekanism:meka_tool` (`ItemMekaTool.java`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MekaToolItemPart;

#[mod_api::sunrise_part]
impl ItemPart for MekaToolItemPart {
    fn item_bar(&self, host: &dyn ClientHost, event: &mut ItemBarEvent<'_>) {
        let energy_units = MekaSuitPart::installed_energy_units(host, event.stack);
        let stored = event.stack.get(&descriptors::ATTACHED_ENERGY).unwrap_or(0);
        *event.bar = MekaTool::bar(stored, MekaTool::energy_capacity(energy_units));
    }

    fn can_perform_action(
        &self,
        _ctx: &ItemAbilityContext<'_>,
        event: &mut CanPerformActionEvent<'_>,
    ) {
        let Some(container) = decode_view_container_static(&event.stack) else {
            return;
        };
        let Some(projected) = event.stack.project() else {
            return;
        };
        for module in container.module_list() {
            if module.is_enabled()
                && module
                    .custom()
                    .can_perform_action(module, &container, &projected, event.ability)
            {
                event.can_perform = true;
                return;
            }
        }
    }

    fn use_on(&self, side: HostSide<'_>, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        // ItemMekaTool.java:163-192
        let HostSide::Server(host) = side else {
            return None;
        };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        let place = ItemPlace::PlayerHand {
            player: player.uuid(),
            hand: event.hand,
        };
        let container = read_gear_container_at(host, &place)?;
        let ctx = ModuleUseContext {
            level,
            player: Some(player),
            hand: event.hand,
            hit: event.hit,
            item_place: &place,
        };
        let origin = BlockPos::new(event.pos[0], event.pos[1], event.pos[2]);
        for module in container.module_list() {
            if !module.is_enabled() {
                continue;
            }
            if let Some(farming) = module.custom().as_any().downcast_ref::<FarmingUnit>() {
                let result = farming.use_on_block(host, module, &ctx, origin);
                if result != InteractionResult::Pass {
                    return Some(result);
                }
                continue;
            }
            let outcome = host.transaction(|host, tx| {
                let result = module.custom().on_item_use(module, &ctx, host, tx);
                if result.consumes_action() {
                    Ok(result)
                } else {
                    Err(result)
                }
            });
            let result = match outcome {
                Ok(result) => result,
                Err(TransactionError::Aborted(result)) => result,
                Err(error) => {
                    log::warn!("meka_tool module use_on transaction failed: {error:?}");
                    InteractionResult::Pass
                }
            };
            if result != InteractionResult::Pass {
                return Some(result);
            }
        }
        None
    }

    fn use_item(
        &self,
        side: HostSide<'_>,
        event: &mut UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        // ItemMekaTool.java:384-434: TeleportationUnit right-click teleport.
        static TELEPORT: LazyLock<Identifier> =
            LazyLock::new(|| Identifier::parse("mekanism:teleportation_unit").expect("static id"));
        let HostSide::Server(host) = side else {
            return None;
        };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        let place = ItemPlace::PlayerHand {
            player: player.uuid(),
            hand: event.hand,
        };
        let container = read_gear_container_at(host, &place)?;
        let module = container.module(&TELEPORT)?;
        if !module.is_enabled() {
            return None;
        }
        let unit = module
            .custom()
            .as_any()
            .downcast_ref::<TeleportationUnit>()?;
        let entity = player.body(host)?.entity();
        let hit = entity.pick(host, f64::from(MekaTool::max_teleport_reach()), false)?;
        if unit.requires_block_target && hit.miss {
            return None;
        }
        let above1 = [hit.block[0], hit.block[1] + 1, hit.block[2]];
        let above2 = [hit.block[0], hit.block[1] + 2, hit.block[2]];
        let valid_dest = |pos: [i32; 3]| {
            level
                .block_state(host, pos)
                .and_then(|state| host.block_states().is_air(state))
                == Some(true)
        };
        if !valid_dest(above1) || !valid_dest(above2) {
            return None;
        }
        let pos = entity.position(host)?;
        let dx = pos[0] - f64::from(hit.block[0]);
        let dy = pos[1] - f64::from(hit.block[1]);
        let dz = pos[2] - f64::from(hit.block[2]);
        let dist_sqr = dx * dx + dy * dy + dz * dz;
        if dist_sqr < MekaTool::MIN_TELEPORT_DISTANCE_SQR {
            return Some(InteractionResult::Pass);
        }
        let playing = is_playing_mode(host, player);
        let energy_needed = MekaTool::teleport_energy(dist_sqr).max(0) as u32;
        let target = [
            f64::from(hit.block[0]) + 0.5,
            f64::from(hit.block[1]) + 1.5,
            f64::from(hit.block[2]) + 0.5,
        ];
        let result = host.transaction(|host, tx| {
            if playing {
                let Some(handler) = place.capability(host, &ITEM_ENERGY) else {
                    return Err(false);
                };
                match handler.extract(host, tx, energy_needed) {
                    Ok(got) if got == energy_needed => {}
                    Ok(_) => return Err(false),
                    Err(error) => {
                        log::warn!("meka_tool teleport energy debit failed: {error:?}");
                        return Err(false);
                    }
                }
            }
            if entity.teleport_to(host, target, None) {
                if let Err(error) = entity.reset_fall_distance(host) {
                    log::debug!("meka_tool teleport fall reset declined: {error:?}");
                }
                Ok(())
            } else {
                Err(false)
            }
        });
        match result {
            Ok(()) => Some(InteractionResult::Success),
            Err(TransactionError::Aborted(false)) => Some(InteractionResult::Pass),
            Err(error) => {
                log::warn!("meka_tool teleport transaction failed: {error:?}");
                Some(InteractionResult::Pass)
            }
        }
    }

    fn hurt_enemy(&self, host: &mut dyn ServerHost, _event: &mut HurtEnemyEvent<'_>) {
        // ItemMekaTool.java:342-355
        static ATTACK: LazyLock<Identifier> = LazyLock::new(|| {
            Identifier::parse("mekanism:attack_amplification_unit").expect("static id")
        });
        let Some(player) = host.players().acting_player() else {
            return;
        };
        if !is_playing_mode(host, player) {
            return;
        }
        let place = ItemPlace::PlayerHand {
            player: player.uuid(),
            hand: Hand::Main,
        };
        let Some(container) = read_gear_container_at(host, &place) else {
            return;
        };
        let Some(module) = container.module(&ATTACK) else {
            return;
        };
        if !module.is_enabled() {
            return;
        }
        let Some(unit) = module
            .custom()
            .as_any()
            .downcast_ref::<AttackAmplificationUnit>()
        else {
            return;
        };
        let unit_damage = unit.unit_damage();
        if unit_damage <= 0 {
            return;
        }
        let cost = MekaTool::attack_energy(unit_damage).max(0) as u32;
        if cost == 0 {
            return;
        }
        let Some(handler) = place.capability(host, &ITEM_ENERGY) else {
            return;
        };
        if let Err(error) = host.transaction(|host, tx| handler.extract(host, tx, cost)) {
            log::warn!("meka_tool hurt_enemy energy debit failed: {error:?}");
        }
    }

    fn is_not_replaceable_by_pick_action(
        &self,
        host: &dyn Host,
        event: &mut IsNotReplaceableByPickActionEvent<'_>,
    ) {
        if ModuleContainerCodec
            .read_from_stack(host, event.stack)
            .is_some_and(|container| !container.module_list().is_empty())
        {
            event.not_replaceable = true;
        }
    }

    fn item_destroyed(&self, host: &mut dyn ServerHost, event: &mut ItemDestroyedEvent<'_, '_>) {
        let Some(container) = ModuleContainerCodec.read_from_stack(host, event.stack) else {
            return;
        };
        let helper = Helper::global();
        for module in container.module_list() {
            let id = module.data().id();
            match helper.module_stack(host, id, module.installed_count()) {
                Ok(Some(drop)) => {
                    if let Err(error) = event.drops.push(drop) {
                        log::warn!("meka_tool destroyed: failed to drop module {id}: {error:?}");
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    log::warn!("meka_tool destroyed: failed to build drop for {id}: {error}");
                }
            }
        }
    }

    fn supports_enchantment(
        &self,
        _host: &dyn Host,
        _event: &mut SupportsEnchantmentEvent<'_>,
    ) -> Option<bool> {
        // ItemMekaTool.java:108: Meka-Tool uses modules, never vanilla enchantments.
        Some(false)
    }

    fn should_cause_block_break_reset(
        &self,
        _: &dyn ClientHost,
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

/// Conditional item attribute modifier hook (`Mekanism#onModifyItemAttributes`,
/// `ItemMekaTool.java:358-381`, `IModuleContainerItem.java:43-56`).
pub fn item_attribute_modifier(event: &mut ItemAttributeModifierEvent<'_>) {
    with_gear_keys(|keys| {
        let item = event.stack.item();
        if keys.attributes.answers(item) {
            if let Some(projected) = event.stack.project() {
                keys.attributes
                    .adjust(ItemStackView::from_stack(&projected), event.modifiers);
            }
            return;
        }
        if item == keys.meka_tool {
            adjust_meka_tool_attributes(&event.stack, event.modifiers);
            return;
        }
        if keys.is_mekasuit(item) {
            adjust_module_container_attributes(&event.stack, event.modifiers);
        }
    });
}

fn adjust_meka_tool_attributes(
    stack: &ItemStackView<'_>,
    modifiers: &mut mod_api::ItemAttributeModifiers,
) {
    // ItemMekaTool.java:358-381
    static ATTACK: LazyLock<Identifier> = LazyLock::new(|| {
        Identifier::parse("mekanism:attack_amplification_unit").expect("static id")
    });
    let container = decode_view_container_static(stack);
    let mut damage = MekaTool::base_damage();
    let attack_speed = MekaTool::attack_speed();
    if let Some(container) = container.as_ref()
        && let Some(module) = container.module(&ATTACK)
        && module.is_enabled()
        && let Some(unit) = module
            .custom()
            .as_any()
            .downcast_ref::<AttackAmplificationUnit>()
    {
        let unit_damage = unit.unit_damage();
        if unit_damage > 0 {
            let energy_cost = MekaTool::attack_energy(unit_damage);
            let energy = stack
                .get(&descriptors::ATTACHED_ENERGY)
                .unwrap_or(0)
                .clamp(0, i64::from(i32::MAX)) as i32;
            damage = MekaTool::attack_damage(damage, unit_damage, energy, energy_cost);
        }
    }
    modifiers.replace(
        Identifier::parse("minecraft:attack_damage").expect("static attribute id"),
        AttributeModifier::new(
            Identifier::parse(ATTACK_DAMAGE_ID).expect("static modifier id"),
            damage,
            AttributeOperation::AddValue,
        ),
        EquipmentSlotGroup::MainHand,
    );
    modifiers.replace(
        Identifier::parse("minecraft:attack_speed").expect("static attribute id"),
        AttributeModifier::new(
            Identifier::parse(ATTACK_SPEED_ID).expect("static modifier id"),
            attack_speed,
            AttributeOperation::AddValue,
        ),
        EquipmentSlotGroup::MainHand,
    );
    if let Some(container) = container
        && let Some(projected) = stack.project()
    {
        for module in container.module_list() {
            if module.is_enabled() {
                module
                    .custom()
                    .adjust_attributes(module, &container, &projected, modifiers);
            }
        }
    }
}

fn adjust_module_container_attributes(
    stack: &ItemStackView<'_>,
    modifiers: &mut mod_api::ItemAttributeModifiers,
) {
    // IModuleContainerItem.java:43-56
    let Some(container) = decode_view_container_static(stack) else {
        return;
    };
    let Some(projected) = stack.project() else {
        return;
    };
    for module in container.module_list() {
        if module.is_enabled() {
            module
                .custom()
                .adjust_attributes(module, &container, &projected, modifiers);
        }
    }
}

/// Dynamic enchantment levels for Electric Bow (Flame in fire mode) and module containers
/// (`ItemElectricBow.java:91-101`, `IModuleContainerItem.java:58-70`).
pub fn get_enchantment_level(event: &mut GetEnchantmentLevelEvent<'_>) {
    with_gear_keys(|keys| {
        let item = event.stack.item();
        if item == keys.electric_bow {
            if electric_bow::mode_of(&event.stack) {
                static FLAME: LazyLock<Identifier> =
                    LazyLock::new(|| Identifier::parse("minecraft:flame").expect("static id"));
                if event.target.is_none_or(|target| target == &*FLAME) {
                    event.enchantments.upgrade(FLAME.clone(), 1);
                }
            }
            return;
        }
        if item == keys.meka_tool || keys.is_mekasuit(item) {
            let Some(raw) = event.stack.get(&RawModuleContainer) else {
                return;
            };
            let Some(ench_tag) = raw.get(ENCHANTMENTS_KEY) else {
                return;
            };
            let Some(granted) = decode_enchantments(ench_tag) else {
                return;
            };
            for (id, level) in granted.iter() {
                if event.target.is_none_or(|target| target == id) {
                    event.enchantments.upgrade(id.clone(), level);
                }
            }
        }
    });
}

/// Runtime tool-harvest fallback for Meka-Tool and Atomic Disassembler (`ItemMekaTool.java:97-100`,
/// `ItemAtomicDisassembler.java:105-108`).
///
/// Sunrise's `minecraft:tool` component codec rejects `neoforge:any` (`sunrise-items/src/items.rs:5008`),
/// so third-party blocks outside `#mekanism:incorrect_for_meka_tool` /
/// `#mekanism:incorrect_for_disassembler` are marked harvestable here.
pub fn player_harvest_check(host: HostSide<'_>, event: &mut PlayerHarvestCheckEvent) {
    let reader: &dyn Host = match host {
        HostSide::Server(host) => host,
        HostSide::Client(host) => host,
    };
    with_gear_keys(|keys| {
        let Some(entity) = reader.entity(event.player) else {
            return;
        };
        let Some(living) = reader.living(entity) else {
            return;
        };
        let Some(main_hand) = equipment_stack(reader, living, EquipmentSlot::MainHand) else {
            return;
        };
        let item = main_hand.item();
        let deny_tag_str = if item == keys.meka_tool {
            "mekanism:incorrect_for_meka_tool"
        } else if Some(item) == keys.attributes.atomic_disassembler {
            "mekanism:incorrect_for_disassembler"
        } else {
            return;
        };
        let Some(level) = entity.level(reader) else {
            return;
        };
        let Some(state) = level.block_state(reader, event.pos) else {
            return;
        };
        let deny_id = Identifier::parse(deny_tag_str).expect("static tag id");
        let denied = reader
            .tags()
            .key(&deny_id)
            .and_then(|key| reader.tags().block_in_tag(state.block(), key.typed()))
            .unwrap_or(false);
        event.can_harvest = !denied;
    });
}

/// Break-speed hook: Meka-Tool & Atomic Disassembler efficiency/charge scaling, BlastingUnit
/// hardness scaling, and GyroscopicStabilizationUnit airborne 5x boost
/// (`ItemMekaTool.java:223-248`, `ItemAtomicDisassembler.java:129-150`,
/// `CommonPlayerTickHandler.java:361-392`).
pub fn player_break_speed(host: HostSide<'_>, event: &mut PlayerBreakSpeedEvent) -> Flow {
    let reader: &dyn Host = match host {
        HostSide::Server(host) => host,
        HostSide::Client(host) => host,
    };
    with_gear_keys(|keys| {
        let Some(entity) = reader.entity(event.player) else {
            return;
        };
        let Some(living) = reader.living(entity) else {
            return;
        };
        let level = entity.level(reader);
        let state = level.and_then(|lvl| lvl.block_state(reader, event.pos));
        let hardness = state
            .and_then(|s| reader.block_states().destroy_speed(s))
            .unwrap_or(1.0);

        if let Some(main_hand) = equipment_stack(reader, living, EquipmentSlot::MainHand) {
            let item = main_hand.item();
            if item == keys.meka_tool {
                event.new_speed = meka_tool_break_speed(reader, &main_hand, hardness);
                // Blasting hardness scaling (`CommonPlayerTickHandler.java:368-383`).
                if entity.is_shift_key_down(reader) != Some(true)
                    && let Some(lvl) = level
                    && hardness > 0.0
                    && let Some(radius) = enabled_blast_radius(reader, &main_hand)
                {
                    let mut max_hardness = hardness;
                    for dx in -radius..=radius {
                        for dy in -radius..=radius {
                            for dz in -radius..=radius {
                                if dx == 0 && dy == 0 && dz == 0 {
                                    continue;
                                }
                                let neighbor =
                                    [event.pos[0] + dx, event.pos[1] + dy, event.pos[2] + dz];
                                if let Some(ns) = lvl.block_state(reader, neighbor)
                                    && let Some(nh) = reader.block_states().destroy_speed(ns)
                                    && nh > max_hardness
                                {
                                    max_hardness = nh;
                                }
                            }
                        }
                    }
                    if max_hardness > hardness {
                        event.new_speed *= hardness / max_hardness;
                    }
                }
            } else if Some(item) == keys.attributes.atomic_disassembler {
                let mode = AtomicDisassembler::mode(&main_hand);
                let required = AtomicDisassembler::destroy_energy(mode.energy_usage(), hardness);
                let avail =
                    AtomicDisassembler::energy(&main_hand).clamp(0, i64::from(i32::MAX)) as i32;
                event.new_speed = AtomicDisassembler::destroy_speed(mode, required, avail);
            }
        }

        // Gyroscopic stabilization (`CommonPlayerTickHandler.java:387-389`).
        static GYRO: LazyLock<Identifier> = LazyLock::new(|| {
            Identifier::parse("mekanism:gyroscopic_stabilization_unit").expect("static id")
        });
        if entity.on_ground(reader) == Some(false)
            && let Some(legs) = equipment_stack(reader, living, EquipmentSlot::Legs)
            && keys.is_mekasuit(legs.item())
            && read_gear_container(reader, &legs).is_some_and(|c| c.has_enabled(&GYRO))
        {
            event.new_speed *= 5.0;
        }
    });
    Flow::Continue
}

fn meka_tool_break_speed(host: &dyn Host, stack: &ItemStack, hardness: f32) -> f32 {
    // ItemMekaTool.java:223-248
    static SILK: LazyLock<Identifier> =
        LazyLock::new(|| Identifier::parse("mekanism:silk_touch_unit").expect("static id"));
    static EXCAVATION: LazyLock<Identifier> = LazyLock::new(|| {
        Identifier::parse("mekanism:excavation_escalation_unit").expect("static id")
    });
    let Some(container) = read_gear_container(host, stack) else {
        return 0.0;
    };
    let mut energy = stack
        .get(&descriptors::ATTACHED_ENERGY)
        .unwrap_or(0)
        .clamp(0, i64::from(i32::MAX)) as i32;
    if container.has_enabled(&SILK) {
        let silk_energy = MekaTool::silk_energy();
        if energy < silk_energy {
            return 0.0;
        }
        energy -= silk_energy;
    }
    let excavation = container
        .module(&EXCAVATION)
        .filter(|m| m.is_enabled())
        .and_then(|m| m.custom().as_any().downcast_ref::<ExcavationUnit>());
    let mode = excavation.map_or(ExcavationMode::Normal, |u| u.mode);
    if mode == ExcavationMode::Off {
        return 0.0;
    }
    let required = MekaTool::destroy_energy(mode.energy_usage(), hardness);
    if energy < required {
        return MekaTool::short_speed(energy, required);
    }
    excavation.map_or_else(MekaTool::base_efficiency, |u| u.mode.efficiency() as f32)
}

fn enabled_blast_radius(host: &dyn Host, stack: &ItemStack) -> Option<i32> {
    static BLASTING: LazyLock<Identifier> =
        LazyLock::new(|| Identifier::parse("mekanism:blasting_unit").expect("static id"));
    let container = read_gear_container(host, stack)?;
    let module = container.module(&BLASTING)?;
    if !module.is_enabled() {
        return None;
    }
    let radius = module
        .custom()
        .as_any()
        .downcast_ref::<BlastingUnit>()?
        .blast_radius();
    (radius > 0).then_some(radius)
}

fn next_random_double() -> f64 {
    static STREAM: LazyLock<Mutex<LegacyRandomSource>> = LazyLock::new(|| {
        let seed = WorldgenRandom::unique().next_long();
        Mutex::new(LegacyRandomSource::new(seed))
    });
    STREAM
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .next_double()
}

/// Server-side block-break energy debit for Meka-Tool and Atomic Disassembler
/// (`ItemMekaTool.java:251-280`, `ItemAtomicDisassembler.java:153-174`).
pub fn player_destroyed_block(host: HostSide<'_>, event: &mut PlayerDestroyedBlockEvent) {
    let HostSide::Server(host) = host else {
        return;
    };
    let Some(player) = host.players().acting_player() else {
        return;
    };
    if !is_playing_mode(host, player) {
        return;
    }
    let place = ItemPlace::PlayerHand {
        player: player.uuid(),
        hand: Hand::Main,
    };
    let Some(stack) = place.with_stack(host, |view| view.project()).flatten() else {
        return;
    };
    let hardness = host
        .block_states()
        .destroy_speed(event.state)
        .unwrap_or(1.0);
    with_gear_keys(|keys| {
        let item = stack.item();
        if item == keys.meka_tool {
            static SILK: LazyLock<Identifier> =
                LazyLock::new(|| Identifier::parse("mekanism:silk_touch_unit").expect("static id"));
            static EXCAVATION: LazyLock<Identifier> = LazyLock::new(|| {
                Identifier::parse("mekanism:excavation_escalation_unit").expect("static id")
            });
            let Some(container) = read_gear_container(host, &stack) else {
                return;
            };
            let mode = container
                .module(&EXCAVATION)
                .filter(|m| m.is_enabled())
                .and_then(|m| m.custom().as_any().downcast_ref::<ExcavationUnit>())
                .map_or(ExcavationMode::Normal, |u| u.mode);
            if mode == ExcavationMode::Off {
                return;
            }
            let silk = container.has_enabled(&SILK);
            let silk_energy = if silk {
                MekaTool::silk_energy().max(0) as u32
            } else {
                0
            };
            let destroy_energy =
                if mode != ExcavationMode::Slow || MekaTool::slow_pays(next_random_double()) {
                    MekaTool::destroy_energy(mode.energy_usage(), hardness).max(0) as u32
                } else {
                    0
                };
            let Some(handler) = place.capability(host, &ITEM_ENERGY) else {
                return;
            };
            let result = host.transaction(|host, tx| {
                if silk_energy > 0 {
                    let got = handler
                        .extract(host, tx, silk_energy)
                        .map_err(|err| format!("{err:?}"))?;
                    if got < silk_energy {
                        return Err(String::new());
                    }
                }
                if destroy_energy > 0 {
                    let _extracted = handler
                        .extract(host, tx, destroy_energy)
                        .map_err(|err| format!("{err:?}"))?;
                }
                Ok(())
            });
            if let Err(TransactionError::Aborted(msg)) = result {
                if !msg.is_empty() {
                    log::warn!("meka_tool block break energy debit failed: {msg}");
                }
            } else if let Err(error) = result {
                log::warn!("meka_tool block break energy debit failed: {error:?}");
            }
        } else if Some(item) == keys.attributes.atomic_disassembler {
            let mode = AtomicDisassembler::mode(&stack);
            if mode == DisassemblerMode::Off {
                return;
            }
            if !AtomicDisassembler::pays(mode, next_random_double()) {
                return;
            }
            let cost =
                AtomicDisassembler::destroy_energy(mode.energy_usage(), hardness).max(0) as u32;
            if cost == 0 {
                return;
            }
            let Some(handler) = place.capability(host, &ITEM_ENERGY) else {
                return;
            };
            if let Err(error) = host.transaction(|host, tx| handler.extract(host, tx, cost)) {
                log::warn!("atomic disassembler block break energy debit failed: {error:?}");
            }
        }
    });
}

/// Electric Bow arrow release energy debit (`ItemElectricBow.java:53-77`).
///
/// Debits `arrow_cost(fire_mode)` in a single transaction; cancels the shot without debiting if
/// charge is insufficient.
pub fn arrow_loose(host: &mut dyn ServerHost, event: &mut ArrowLooseEvent<'_>) -> Flow {
    let Some(is_electric_bow) = with_gear_keys(|keys| event.stack.item() == keys.electric_bow)
    else {
        return Flow::Continue;
    };
    if !is_electric_bow {
        return Flow::Continue;
    }
    let Some(player) = host.players().acting_player() else {
        return Flow::Continue;
    };
    if !is_playing_mode(host, player) {
        return Flow::Continue;
    }
    let Some(body) = player.body(host) else {
        return Flow::Continue;
    };
    let living = host.living(body.entity());
    let hand = living
        .and_then(|l| l.used_item_hand(host))
        .unwrap_or_else(|| {
            let main_place = ItemPlace::PlayerHand {
                player: player.uuid(),
                hand: Hand::Main,
            };
            let main_is_bow = main_place
                .with_stack(host, |view| view.item() == event.stack.item())
                .unwrap_or(false);
            if main_is_bow { Hand::Main } else { Hand::Off }
        });
    let place = ItemPlace::PlayerHand {
        player: player.uuid(),
        hand,
    };
    let flame = electric_bow::mode_of(&ItemStackView::from_stack(event.stack));
    let cost = ElectricBow::arrow_cost(flame).max(0) as u32;
    if cost == 0 {
        return Flow::Continue;
    }
    let Some(handler) = place.capability(host, &ITEM_ENERGY) else {
        event.cancelled = true;
        return Flow::Cancel;
    };
    let paid = host.transaction(|host, tx| match handler.extract(host, tx, cost) {
        Ok(extracted) if extracted == cost => Ok(()),
        Ok(_) => Err(false),
        Err(error) => {
            log::warn!("electric bow arrow_loose energy debit failed: {error:?}");
            Err(false)
        }
    });
    if paid.is_err() {
        event.cancelled = true;
        Flow::Cancel
    } else {
        Flow::Continue
    }
}

/// Ignites non-fire-immune mobs killed by the Flamethrower so they drop cooked meat
/// (`CommonPlayerTickHandler.java:185-191`).
pub fn living_death(host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) -> Flow {
    if event.source.damage_type == "mekanism:flamethrower"
        && let Some(entity) = host.entity(event.entity)
        && entity.fire_immune(host) == Some(false)
        && entity.fire_ticks(host).unwrap_or(0) <= 0
    {
        // `set_remaining_fire_ticks` returns a changed/no-op bool.
        let _ignited = entity.set_remaining_fire_ticks(host, 20);
    }
    Flow::Continue
}

/// Marks `#mekanism:radiation_immune` entities invulnerable to `mekanism:radiation`
/// (`CommonPlayerTickHandler.java:193-201`).
pub fn entity_invulnerability_check(
    side: LevelSide<'_>,
    event: &mut EntityInvulnerabilityCheckEvent<'_>,
) {
    let host: &dyn LevelHost = match side {
        LevelSide::Server(host) | LevelSide::Client(host) => host,
    };
    static ENTITY_TYPE_REG: LazyLock<Identifier> =
        LazyLock::new(|| Identifier::parse("minecraft:entity_type").expect("static id"));
    static RADIATION_IMMUNE: LazyLock<Identifier> =
        LazyLock::new(|| Identifier::parse("mekanism:radiation_immune").expect("static id"));
    if !event.invulnerable
        && event.source.damage_type == "mekanism:radiation"
        && let TagMembers::Members(members) = host
            .tags()
            .registry_tag(&ENTITY_TYPE_REG, &RADIATION_IMMUNE)
        && members.iter().any(|id| id.as_str() == event.kind)
    {
        event.invulnerable = true;
    }
}

/// Vanilla `Entity.calculateViewVector(xRot, yRot)` using `mod_api::mth` trig.
fn calculate_view_vector(x_rot: f32, y_rot: f32) -> Vec3 {
    let f = f64::from(x_rot) * (std::f64::consts::PI / 180.0);
    let g = f64::from(-y_rot) * (std::f64::consts::PI / 180.0);
    let h = mth::cos(g);
    let i = mth::sin(g);
    let j = mth::cos(f);
    let k = mth::sin(f);
    Vec3::new(f64::from(i * j), f64::from(-k), f64::from(h * j))
}

fn jetpack_motion_input(
    host: &dyn Host,
    entity: EntityRef,
    living: LivingRef,
    ascending: bool,
) -> Option<JetpackMotion> {
    let vel = entity.delta_movement(host).unwrap_or([0.0, 0.0, 0.0]);
    let [yaw, pitch] = entity.rotation(host).unwrap_or([0.0, 0.0]);
    let shift = entity.is_shift_key_down(host).unwrap_or(false);
    let on_ground_or_sleeping =
        entity.on_ground(host) == Some(true) || living.is_sleeping(host) == Some(true);
    let fall_flying = living.is_gliding(host) == Some(true);
    Some(JetpackMotion {
        motion: Vec3::new(vel[0], vel[1], vel[2]),
        look: calculate_view_vector(pitch, yaw),
        up: calculate_view_vector(pitch - 90.0, yaw),
        fall_flying,
        shift,
        ascending,
        descending: shift,
        on_ground_or_sleeping,
    })
}

/// Inspects a chestplate stack as a jetpack (either standalone `ItemJetpack` or MekaSuit
/// chestplate with enabled `mekanism:jetpack_unit`), returning `(primary_mode, is_mekasuit, thrust_mult)`.
fn inspect_chest_jetpack(
    host: &dyn Host,
    keys: &GearKeys,
    stack: &ItemStack,
) -> Option<(JetpackMode, bool, f32)> {
    let item = stack.item();
    if keys.is_standalone_jetpack(item) {
        let mode = stack.get(&JETPACK_MODE).unwrap_or(JetpackMode::Normal);
        return Some((mode, false, 1.0));
    }
    if item == keys.mekasuit[1] {
        static JETPACK_ID: LazyLock<Identifier> =
            LazyLock::new(|| Identifier::parse(JETPACK_UNIT).expect("static id"));
        let container = read_gear_container(host, stack)?;
        let module = container.module(&JETPACK_ID)?;
        if !module.is_enabled() {
            return None;
        }
        let unit = module.custom().as_any().downcast_ref::<JetpackUnit>()?;
        return Some((unit.item_mode(), true, unit.thrust()));
    }
    None
}

/// Authoritative server-side player tick for Jetpack and Scuba Mask + Scuba Tank
/// (`CommonPlayerTickHandler.java:117-174`).
pub fn tick_player_server(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(keys) = with_gear_keys(Clone::clone) else {
        return;
    };
    let Some(body) = player.body(host) else {
        return;
    };
    let entity = body.entity();
    let Some(living) = host.living(entity) else {
        return;
    };
    let uuid = player.uuid();
    let spectator = entity.spectator(host) == Some(true);

    // 1. Jetpack tick (`CommonPlayerTickHandler.java:117-142`): debits hydrogen ONCE per tick.
    let chest_place = ItemPlace::PlayerSlot {
        player: uuid,
        slot: MekaSuitPart::Chestplate.inventory_slot(),
    };
    let mut jetpack_active = false;
    if entity.is_passenger(host) != Some(true)
        && let Some(chest_stack) = chest_place
            .with_stack(host, |view| view.project())
            .flatten()
        && let Some((primary_mode, is_mekasuit, thrust_mult)) =
            inspect_chest_jetpack(host, &keys, &chest_stack)
    {
        let on_cooldown = chest_stack
            .item()
            .id(host)
            .and_then(|id| player.has_item_cooldown(host, id))
            == Some(true);
        if !on_cooldown {
            let ascending = crate::key_map().has(uuid, KeySync::ASCEND);
            let shift = entity.is_shift_key_down(host).unwrap_or(false);
            let on_ground_or_sleeping =
                entity.on_ground(host) == Some(true) || living.is_sleeping(host) == Some(true);
            let mode = get_player_jetpack_mode(
                primary_mode,
                spectator,
                ascending,
                shift,
                on_ground_or_sleeping,
            );
            if mode != JetpackMode::Disabled {
                let Some(input) = jetpack_motion_input(host, entity, living, ascending) else {
                    return;
                };
                let outcome = host.transaction(|host, tx| {
                    let thrust = if is_mekasuit {
                        let Some(fuel) = ChemicalResource::parse(chemical_ids::HYDROGEN) else {
                            return Err(false);
                        };
                        let Some(handler) = chest_place.capability(host, &ITEM_CHEMICALS) else {
                            return Err(false);
                        };
                        let units = ceil_f64(f64::from(thrust_mult)).max(0) as u32;
                        let extracted = handler.extract(host, tx, &fuel, units).map_err(|err| {
                            log::warn!("mekasuit jetpack fuel debit failed: {err:?}");
                            false
                        })?;
                        Jetpack::fuel_for_units(extracted)
                    } else {
                        Jetpack::PLAIN
                            .use_jetpack_fuel(host, tx, &chest_place)
                            .map_err(|err| {
                                log::warn!("jetpack fuel debit failed: {err:?}");
                                false
                            })?
                    };
                    if thrust <= 0.0 {
                        return Err(false);
                    }
                    let motion_result = handle_jetpack_motion(mode, thrust, input);
                    let m = motion_result.motion;
                    if let Err(error) = entity.set_delta_movement(host, [m.x, m.y, m.z]) {
                        log::debug!("jetpack server velocity write declined: {error:?}");
                    }
                    if let Err(error) = entity.sync_velocity(host) {
                        log::debug!("jetpack server velocity sync declined: {error:?}");
                    }
                    if motion_result.reset_fall_distance
                        && let Err(error) = entity.reset_fall_distance(host)
                    {
                        log::debug!("jetpack server fall reset declined: {error:?}");
                    }
                    Ok(())
                });
                jetpack_active = outcome.is_ok();
            }
        }
    }
    let _changed = crate::player_state().update(uuid, GearType::Jetpack, jetpack_active);

    // 2. Scuba Mask + Scuba Tank tick (`CommonPlayerTickHandler.java:144-173`): debits oxygen ONCE.
    let head_place = ItemPlace::PlayerSlot {
        player: uuid,
        slot: MekaSuitPart::Helmet.inventory_slot(),
    };
    let mut scuba_active = false;
    if !spectator
        && let Some(head_stack) = head_place.with_stack(host, |view| view.project()).flatten()
        && head_stack.item() == keys.scuba_mask
        && let Some(chest_stack) = chest_place
            .with_stack(host, |view| view.project())
            .flatten()
        && chest_stack.item() == keys.scuba_tank
        && scuba_tank::mode_of(&ItemStackView::from_stack(&chest_stack))
    {
        let handler = ScubaTank::chemical_handler(chest_place.clone(), AutomationType::Manual);
        if let Some(oxygen) = ChemicalResource::parse(chemical_ids::OXYGEN)
            && mekanism_items::interfaces::chemical::has_chemical_of_type(
                host,
                &handler,
                chemical_ids::OXYGEN,
            )
            && let (Some(air), Some(max_air)) =
                (entity.air_supply(host), entity.max_air_supply(host))
        {
            let air_needed = (max_air - air).max(0);
            let to_extract = air_needed.max(1) as u32;
            let outcome = host.transaction(|host, tx| {
                let extracted = handler
                    .extract(host, tx, &oxygen, to_extract)
                    .map_err(|err| {
                        log::warn!("scuba tank oxygen debit failed: {err:?}");
                        false
                    })?;
                if extracted == 0 {
                    return Err(false);
                }
                if air_needed > 0 {
                    let new_air = (air + extracted as i32).min(max_air);
                    // `set_air_supply` returns a changed/no-op bool.
                    let _changed = entity.set_air_supply(host, new_air);
                }
                Ok(())
            });
            scuba_active = outcome.is_ok();
            if scuba_active && entity.air_supply(host) == Some(max_air) {
                let mut effects = Vec::new();
                if let Err(error) = living.visit_effects(host, &mut |effect| {
                    effects.push(effect.id);
                    ControlFlow::Continue(())
                }) {
                    log::debug!("scuba mask skipped reading active effects: {error:?}");
                } else {
                    for effect_id in effects {
                        if should_speed_up_effect(host, effect_id) {
                            // `tick_down_effect` returns a changed/no-op bool.
                            let _changed = living.tick_down_effect(
                                host,
                                effect_id,
                                InhalationPurificationUnit::SPEEDUPS_PER_TICK as u32,
                            );
                        }
                    }
                }
            }
        }
    }
    let _changed = crate::player_state().update(uuid, GearType::ScubaMask, scuba_active);
}

/// Reads stored chemical amount of `expected_id` from a stack's `mekanism:chemicals` component
/// without mutating it (for client-side jetpack prediction and scuba state).
fn stack_chemical_amount(stack: &ItemStack, expected_id: &str) -> i64 {
    stack
        .get(&descriptors::ATTACHED_CHEMICALS)
        .and_then(|tanks| {
            tanks
                .get(0)
                .filter(|tank| {
                    tank.resource()
                        .is_some_and(|res| res.id().as_str() == expected_id)
                })
                .map(|tank| tank.amount())
        })
        .unwrap_or(0)
}

/// Client-side gear tick: predicts jetpack motion without debiting fuel, updates client gear state,
/// and dispatches client-side module ticks for installed enabled MekaSuit modules
/// (`ClientTickHandler.java:77-105, 188-201`).
pub fn tick_player_client(host: &mut dyn ClientHost) {
    let Some(keys) = with_gear_keys(Clone::clone) else {
        return;
    };
    let Some(player) = host.local_player() else {
        return;
    };
    let Some(body) = player.body(host) else {
        return;
    };
    let entity = body.entity();
    let Some(living) = host.living(entity) else {
        return;
    };
    let uuid = player.uuid();
    let spectator = entity.spectator(host) == Some(true);

    // 1. Client jetpack prediction (`ClientTickHandler.java:77-98, 188-201`): zero stack debit.
    let mut jetpack_active = false;
    if !spectator
        && entity.is_passenger(host) != Some(true)
        && let Some(chest) = equipment_stack(host, living, EquipmentSlot::Chest)
        && let Some((primary_mode, is_mekasuit, thrust_mult)) =
            inspect_chest_jetpack(host, &keys, &chest)
    {
        let on_cooldown = chest
            .item()
            .id(host)
            .and_then(|id| player.has_item_cooldown(host, id))
            == Some(true);
        let stored_h2 = stack_chemical_amount(&chest, chemical_ids::HYDROGEN);
        let needed_units = if is_mekasuit {
            ceil_f64(f64::from(thrust_mult)).max(0) as u32
        } else {
            1
        };
        let available_units = stored_h2.clamp(0, i64::from(needed_units)) as u32;
        if !on_cooldown && available_units > 0 {
            let jump_down = match host.vanilla_key_mapping("key.jump") {
                Ok(mapping) => match mapping.is_down(host) {
                    Ok(down) => down,
                    Err(error) => {
                        log::debug!("client jetpack jump mapping state unavailable: {error:?}");
                        false
                    }
                },
                Err(error) => {
                    log::debug!("client jetpack jump mapping unavailable: {error:?}");
                    false
                }
            };
            let rising = jump_down && host.playing();
            let shift = entity.is_shift_key_down(host).unwrap_or(false);
            let on_ground_or_sleeping =
                entity.on_ground(host) == Some(true) || living.is_sleeping(host) == Some(true);
            let mode =
                get_player_jetpack_mode(primary_mode, false, rising, shift, on_ground_or_sleeping);
            if mode != JetpackMode::Disabled
                && let Some(input) = jetpack_motion_input(host, entity, living, rising)
            {
                let thrust = Jetpack::fuel_for_units(available_units);
                let motion_result = handle_jetpack_motion(mode, thrust, input);
                let m = motion_result.motion;
                if let Err(error) = entity.set_delta_movement(host, [m.x, m.y, m.z]) {
                    log::debug!("jetpack client prediction velocity write declined: {error:?}");
                }
                if motion_result.reset_fall_distance
                    && let Err(error) = entity.reset_fall_distance(host)
                {
                    log::debug!("jetpack client prediction fall reset declined: {error:?}");
                }
                jetpack_active = true;
            }
        }
    }
    let _changed = PlayerState::client().update(uuid, GearType::Jetpack, jetpack_active);

    // 2. Client scuba active state (`ClientTickHandler.java:100-105`).
    let scuba_active = !spectator
        && equipment_stack(host, living, EquipmentSlot::Head)
            .is_some_and(|head| head.item() == keys.scuba_mask)
        && equipment_stack(host, living, EquipmentSlot::Chest).is_some_and(|chest| {
            chest.item() == keys.scuba_tank
                && scuba_tank::mode_of(&ItemStackView::from_stack(&chest))
                && stack_chemical_amount(&chest, chemical_ids::OXYGEN) > 0
        });
    let _changed = PlayerState::client().update(uuid, GearType::ScubaMask, scuba_active);

    // 3. Client-side MekaSuit installed enabled module ticks (e.g. `LocomotiveBoostingUnit`).
    for slot in [
        EquipmentSlot::Feet,
        EquipmentSlot::Legs,
        EquipmentSlot::Chest,
        EquipmentSlot::Head,
    ] {
        let Some(stack) = equipment_stack(host, living, slot) else {
            continue;
        };
        if !keys.is_mekasuit(stack.item()) {
            continue;
        }
        let Some(container) = decode_stack_container_static(&stack) else {
            continue;
        };
        for module in container.module_list() {
            if module.is_enabled() {
                module.custom().tick_client(module, &stack, player, host);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MODID, Mekanism};
    use mekanism_api::chemical::ChemicalResourceCodec;
    use mekanism_api::fluid::FluidResourceCodec;
    use mekanism_api::gear::config::{ModuleBooleanConfig, enabled_key};
    use mekanism_api::resource::LargeResourceStack;
    use mekanism_components::containers::resource::AttachedResources;
    use mekanism_gear::item::mekasuit::ENERGY_UNIT;
    use mekanism_gear::mekasuit::movement::{HydrostaticRepulsorUnit, LocomotiveBoostingUnit};
    use mekanism_gear::mekasuit::support::{
        ChargeDistributionUnit, NutritionalInjectionUnit, VisionEnhancementUnit,
    };
    use mekanism_items::interfaces::free_runner::{FREE_RUNNER_MODE, FreeRunnerMode};
    use mekanism_test_host::{TestHost, resolve_block_keys};
    use mod_api::__private::game::RegistrationContextNew;
    use mod_api::prelude::*;
    use mod_api::testing::{FakeHost, with_mods};
    use mod_api::{
        ActiveEffect, BlockHit, BlockTransformPreview, Compound, EffectCategory, EffectKey,
        FluidIdentity, FluidStack, GameMode, ItemAttributeModifiers, ItemEnchantments, JavaString,
        ModEntry, Mods, PlayerFood, TagKey,
    };

    const GEAR_TEST_BLOCKS: &[&str] = &[
        "minecraft:air",
        "minecraft:dirt",
        "minecraft:farmland",
        "minecraft:stone",
        "testmod:mythril_ore",
        "testmod:unbreakable_alloy",
    ];

    const GEAR_TEST_ITEMS: &[&str] = &[
        "mekanism:mekasuit_helmet",
        "mekanism:mekasuit_bodyarmor",
        "mekanism:mekasuit_pants",
        "mekanism:mekasuit_boots",
        "mekanism:meka_tool",
        "mekanism:atomic_disassembler",
        "mekanism:electric_bow",
        "mekanism:free_runners",
        "mekanism:free_runners_armored",
        "mekanism:jetpack",
        "mekanism:jetpack_armored",
        "mekanism:scuba_tank",
        "mekanism:scuba_mask",
        "mekanism:hazmat_mask",
        "mekanism:hazmat_gown",
        "mekanism:hazmat_pants",
        "mekanism:hazmat_boots",
        "mekanism:canteen",
    ];

    const GEAR_TEST_EFFECTS: &[&str] = &[
        "minecraft:poison",
        "minecraft:bad_omen",
        "minecraft:mining_fatigue",
    ];

    fn with_production_gear(body: impl FnOnce(&mut TestHost)) {
        let entries = || vec![ModEntry::new(MODID, Box::new(Mekanism))];
        let recorded = mod_api::testing::run_parts(&entries()).expect("record Mekanism parts");
        let block_ids: Vec<String> = GEAR_TEST_BLOCKS
            .iter()
            .map(|id| (*id).to_owned())
            .chain(recorded.block_keys().into_iter().map(str::to_owned))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let fluid_ids: Vec<String> = [
            "minecraft:empty",
            "minecraft:water",
            "minecraft:lava",
            "mekanism:nutritional_paste",
        ]
        .into_iter()
        .map(str::to_owned)
        .chain(recorded.fluid_keys().into_iter().map(str::to_owned))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
        let item_ids: Vec<String> = GEAR_TEST_ITEMS
            .iter()
            .map(|id| (*id).to_owned())
            .chain(
                crate::test_items::TEST_ITEMS
                    .iter()
                    .map(|id| (*id).to_owned()),
            )
            .chain(crate::items::all().into_iter().map(|item| item.id))
            .chain(recorded.item_keys().into_iter().map(str::to_owned))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();

        with_mods(Mods::from(entries()), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries())
                .expect("install Mekanism production parts");
            let mut declared_blocks = Vec::new();
            {
                let _registration = mod_api::__private::RegistrationGuard::open();
                let ctx = mod_api::RegistrationContext::new();
                mod_api::dispatch_blocks(&ctx, &mut |listen| {
                    listen(&mut |declaration| {
                        declared_blocks.push(declaration.answer.id);
                        Ok(())
                    });
                });
            }
            let block_ids: Vec<String> = block_ids
                .into_iter()
                .chain(declared_blocks)
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            let mut fake = FakeHost::new();
            fake.registries
                .resolve_items(
                    item_ids
                        .iter()
                        .map(|raw| Identifier::parse(raw).expect("valid item id")),
                )
                .expect("resolve Mekanism and test items");
            fake.registries
                .resolve_fluids(fluid_ids.iter().map(String::as_str))
                .expect("resolve fluids");
            let block_refs: Vec<&str> = block_ids.iter().map(String::as_str).collect();
            let item_refs: Vec<&str> = item_ids.iter().map(String::as_str).collect();
            resolve_block_keys(&block_refs);
            mod_api::__private::resolve_parts(
                &std::collections::HashMap::new(),
                &std::collections::HashMap::new(),
                mod_api::__private::KnownIds {
                    block: &|id| id.starts_with("mekanism:") || block_refs.contains(&id),
                    item: &|id| id.starts_with("mekanism:") || item_refs.contains(&id),
                },
            )
            .expect("publish Mekanism production parts");
            if mod_api::__private::effect_key("minecraft:poison").is_none() {
                mod_api::__private::resolve_effects(
                    GEAR_TEST_EFFECTS.iter().copied(),
                    |id| GEAR_TEST_EFFECTS.iter().position(|known| *known == id),
                    |_| true,
                )
                .expect("resolve test mob effects");
            }
            let mut host = TestHost::from(fake);
            body(&mut host);
        });
    }

    fn key_of(host: &TestHost, id: &str) -> ItemKey {
        let parsed = Identifier::parse(id).expect("valid item id");
        host.item_key(&parsed)
            .unwrap_or_else(|| panic!("missing item key {id}"))
    }

    fn make_stack(host: &TestHost, id: &str) -> ItemStack {
        ItemStack::new(key_of(host, id), 1).expect("valid stack")
    }

    fn edit_components(stack: &mut ItemStack, edit: impl FnOnce(&mut Compound)) {
        let mut patch = stack
            .components()
            .map(|c| c.as_nbt().clone())
            .unwrap_or_default();
        edit(&mut patch);
        stack.set_components(patch).expect("apply component patch");
    }

    fn set_energy(stack: &mut ItemStack, energy: i64) {
        edit_components(stack, |patch| {
            patch.insert(JavaString::from("mekanism:energy"), Tag::Long(energy));
        });
    }

    fn set_chemical(host: &TestHost, stack: &mut ItemStack, chem_id: &str, amount: i64) {
        let chem = ChemicalResource::parse(chem_id).expect("valid chemical id");
        let attached = AttachedResources::new(vec![
            LargeResourceStack::of(chem, amount).expect("valid chemical stack"),
        ]);
        let tag = attached
            .encode_nbt(host, &ChemicalResourceCodec)
            .expect("encode chemicals");
        edit_components(stack, |patch| {
            patch.insert(JavaString::from("mekanism:chemicals"), tag);
        });
    }

    fn set_fluid(host: &TestHost, stack: &mut ItemStack, fluid_id: &str, amount: i64) {
        let fluid = match host.fluid_key(fluid_id) {
            Some(key) => FluidIdentity::Resolved(key),
            None => FluidIdentity::of_name(fluid_id).expect("valid fluid id"),
        };
        let res = mod_api::FluidResource::of(&FluidStack {
            fluid,
            amount: 1,
            components: None,
        });
        let attached = AttachedResources::new(vec![
            LargeResourceStack::of(res, amount).expect("valid fluid stack"),
        ]);
        let tag = attached
            .encode_nbt(host, &FluidResourceCodec)
            .expect("encode fluids");
        edit_components(stack, |patch| {
            patch.insert(JavaString::from("mekanism:fluids"), tag);
        });
    }

    fn module_with_enabled(id: &str, installed: u32, enabled: bool) -> Module {
        let ident = Identifier::parse(id).expect("valid module id");
        let data = ToolsModules::resolve(&ident).unwrap_or_else(|| panic!("unknown module {id}"));
        let base = Module::new(data, installed).expect("build module");
        if base.is_enabled() == enabled {
            return base;
        }
        base.with_replaced_config(Box::new(ModuleBooleanConfig::create(
            enabled_key(),
            enabled,
        )))
        .expect("toggle enabled config")
    }

    fn attach_modules(host: &TestHost, stack: &mut ItemStack, modules: Vec<Module>) {
        let container = InstalledModules::create(modules, ItemEnchantments::default());
        ModuleContainerCodec
            .write_to_stack(host, stack, &container)
            .expect("write module container");
    }

    fn make_food(level: i32, saturation: f32) -> PlayerFood {
        mod_api::__private::built::PlayerFood {
            level,
            saturation,
            exhaustion: 0.0,
        }
        .into()
    }

    fn make_effect(id: EffectKey, duration: i32) -> ActiveEffect {
        mod_api::__private::built::ActiveEffect {
            id,
            duration,
            amplifier: 0,
            ambient: false,
            visible: true,
            show_icon: true,
            hidden: None,
        }
        .into()
    }

    fn add_player(host: &mut TestHost, uuid: u128, entity_id: u32, mode: GameMode) -> PlayerRef {
        let level = host.fake.level.level();
        host.fake.players.join(uuid, entity_id, level);
        host.fake.level.entity(entity_id, "minecraft:player");
        let player = host.fake.player(uuid).expect("player handle");
        let player_body = player.body(host).unwrap();
        host.player_game_modes.insert(player, mode);
        host.entity_positions
            .insert(player_body.entity(), [0.0, 64.0, 0.0]);
        host.entity_rotations
            .insert(player_body.entity(), [0.0, 0.0]);
        host.sim
            .velocities
            .insert(player_body.entity(), [0.0, 0.0, 0.0]);
        host.sim.on_ground.insert(player_body.entity(), false);
        host.sim.air_supply.insert(player_body.entity(), 300);
        host.sim.max_air_supply.insert(player_body.entity(), 300);
        host.sim.player_food.insert(player, make_food(20, 5.0));
        player
    }

    fn put_slot(host: &mut TestHost, uuid: u128, slot: i32, stack: ItemStack) {
        host.fake
            .players
            .get_mut(uuid)
            .expect("player online")
            .slots
            .insert(slot, stack);
    }

    fn read_slot(host: &TestHost, uuid: u128, slot: i32) -> ItemStack {
        host.fake
            .players
            .get(uuid)
            .expect("player online")
            .slots
            .get(&slot)
            .expect("stack present")
            .clone()
    }

    #[test]
    fn production_mekasuit_item_energy_provider_scales_and_rolls_back() {
        with_production_gear(|host| {
            let uuid = 0x5601;
            let _player = add_player(host, uuid, 101, GameMode::Survival);

            // All 4 MekaSuit pieces expose production `ITEM_ENERGY`.
            for part in MekaSuitPart::ALL {
                let stack = make_stack(host, part.id());
                put_slot(host, uuid, part.inventory_slot(), stack);
                let place = ItemPlace::PlayerSlot {
                    player: uuid,
                    slot: part.inventory_slot(),
                };
                let server: &mut dyn ServerHost = host;
                let cap = place
                    .capability(server, &ITEM_ENERGY)
                    .unwrap_or_else(|| panic!("missing ITEM_ENERGY on {}", part.id()));
                assert_eq!(cap.capacity(server), part.base_energy_capacity());
                assert_eq!(cap.amount(server), 0);
            }

            // Installing 2 `mekanism:energy_unit` scales helmet capacity by 2^2 = 4x.
            let mut helmet = make_stack(host, MekaSuitPart::Helmet.id());
            attach_modules(
                host,
                &mut helmet,
                vec![module_with_enabled(ENERGY_UNIT, 2, true)],
            );
            let slot = MekaSuitPart::Helmet.inventory_slot();
            put_slot(host, uuid, slot, helmet);
            let place = ItemPlace::PlayerSlot { player: uuid, slot };
            let server: &mut dyn ServerHost = host;
            let cap = place
                .capability(server, &ITEM_ENERGY)
                .expect("helmet energy");
            assert_eq!(
                cap.capacity(server),
                MekaSuitPart::Helmet.energy_capacity(2)
            );

            // Committed insert + extract (GearConfig.java:299 baseHelmetEnergyCapacity = 400 -> 1600 with 2 units).
            let inserted = server
                .transaction(|h, tx| cap.insert(h, tx, 1_000))
                .expect("insert committed");
            assert_eq!(inserted, 1_000);
            assert_eq!(cap.amount(server), 1_000);

            // Aborted extract rolls back cleanly.
            let aborted: Result<(), TransactionError<&str>> = server.transaction(|h, tx| {
                let got = cap.extract(h, tx, 250).expect("extract");
                assert_eq!(got, 250);
                Err("rollback")
            });
            assert!(aborted.is_err());
            assert_eq!(cap.amount(server), 1_000);

            // Meka-Tool `ITEM_ENERGY` also registered and scales with EnergyUnit.
            let mut tool = make_stack(host, "mekanism:meka_tool");
            attach_modules(
                host,
                &mut tool,
                vec![module_with_enabled(ENERGY_UNIT, 1, true)],
            );
            put_slot(host, uuid, 0, tool);
            let tool_place = ItemPlace::PlayerSlot {
                player: uuid,
                slot: 0,
            };
            let server: &mut dyn ServerHost = host;
            let tool_cap = tool_place
                .capability(server, &ITEM_ENERGY)
                .expect("meka_tool energy");
            assert_eq!(tool_cap.capacity(server), MekaTool::energy_capacity(1));
        });
    }

    #[test]
    fn module_tick_dispatches_only_installed_enabled_modules_in_armor_slots() {
        with_production_gear(|host| {
            let uuid = 0x5602;
            let player = add_player(host, uuid, 102, GameMode::Survival);
            let player_body = player.body(host).unwrap();
            host.sim.sprinting.insert(player_body.entity());

            let helmet_key = key_of(host, MekaSuitPart::Helmet.id());
            let pants_key = key_of(host, MekaSuitPart::Leggings.id());

            // 1. Helmet in armor slot 103 with enabled VisionEnhancementUnit.
            let mut helmet = make_stack(host, MekaSuitPart::Helmet.id());
            set_energy(&mut helmet, 10_000);
            attach_modules(
                host,
                &mut helmet,
                vec![module_with_enabled(
                    "mekanism:vision_enhancement_unit",
                    1,
                    true,
                )],
            );
            put_slot(host, uuid, 103, helmet.clone());

            // 2. Identical helmet in hotbar slot 0 (non-armor): must NOT tick.
            put_slot(host, uuid, 0, helmet);

            // 3. Pants in armor slot 101 with DISABLED LocomotiveBoostingUnit: must NOT tick.
            let mut pants = make_stack(host, MekaSuitPart::Leggings.id());
            set_energy(&mut pants, 10_000);
            attach_modules(
                host,
                &mut pants,
                vec![module_with_enabled(
                    "mekanism:locomotive_boosting_unit",
                    1,
                    false,
                )],
            );
            put_slot(host, uuid, 101, pants);

            // Dispatch live `inventory_tick` through Sunrise's registered Parts.
            let head_place = ItemPlace::PlayerSlot {
                player: uuid,
                slot: 103,
            };
            mod_api::dispatch_inventory_tick(host, helmet_key, &head_place, 103, false);

            let hotbar_place = ItemPlace::PlayerSlot {
                player: uuid,
                slot: 0,
            };
            mod_api::dispatch_inventory_tick(host, helmet_key, &hotbar_place, 0, true);

            let legs_place = ItemPlace::PlayerSlot {
                player: uuid,
                slot: 101,
            };
            mod_api::dispatch_inventory_tick(host, pants_key, &legs_place, 101, false);

            let expected_after = 10_000 - i64::from(VisionEnhancementUnit::energy_usage());
            assert_eq!(
                read_slot(host, uuid, 103).get(&descriptors::ATTACHED_ENERGY),
                Some(expected_after),
                "enabled VisionEnhancementUnit in slot 103 must debit once"
            );
            assert_eq!(
                read_slot(host, uuid, 0).get(&descriptors::ATTACHED_ENERGY),
                Some(10_000),
                "helmet in non-armor hotbar slot 0 must not tick"
            );
            assert_eq!(
                read_slot(host, uuid, 101).get(&descriptors::ATTACHED_ENERGY),
                Some(10_000),
                "disabled LocomotiveBoostingUnit must not debit energy"
            );
            assert_eq!(
                host.sim.velocities.get(&player_body.entity()).copied(),
                Some([0.0, 0.0, 0.0]),
                "disabled LocomotiveBoostingUnit must not push velocity"
            );
        });
    }

    #[test]
    fn live_module_ticks_nutritional_charge_distribution_inhalation_and_locomotive() {
        with_production_gear(|host| {
            let uuid = 0x5603;
            let player = add_player(host, uuid, 103, GameMode::Survival);
            let player_body = player.body(host).unwrap();
            let helmet_key = key_of(host, MekaSuitPart::Helmet.id());
            let chest_key = key_of(host, MekaSuitPart::Chestplate.id());
            let pants_key = key_of(host, MekaSuitPart::Leggings.id());

            // --- A. NutritionalInjectionUnit ---
            // GearConfig.java:299/353: baseHelmetEnergyCapacity=400, nutritionalInjection=20_000/food.
            // 8 EnergyUnits scale helmet capacity to 400 * 2^8 = 102_400 FE so 4 food points (80_000 FE) fit.
            host.sim.player_food.insert(player, make_food(16, 1.0));
            let mut helmet = make_stack(host, MekaSuitPart::Helmet.id());
            set_energy(&mut helmet, 100_000);
            attach_modules(
                host,
                &mut helmet,
                vec![
                    module_with_enabled(ENERGY_UNIT, 8, true),
                    module_with_enabled("mekanism:nutritional_injection_unit", 1, true),
                ],
            );
            set_fluid(host, &mut helmet, "mekanism:nutritional_paste", 500);
            put_slot(host, uuid, 103, helmet);

            let head_place = ItemPlace::PlayerSlot {
                player: uuid,
                slot: 103,
            };
            mod_api::dispatch_inventory_tick(host, helmet_key, &head_place, 103, false);

            assert_eq!(
                host.sim.player_food.get(&player).map(|f| f.level),
                Some(20),
                "NutritionalInjectionUnit fills missing 4 food points"
            );
            let paste_cost = 4 * i64::from(NutritionalInjectionUnit::paste_per_food());
            let energy_cost = 4 * i64::from(NutritionalInjectionUnit::energy_per_food());
            let after_helmet = read_slot(host, uuid, 103);
            assert_eq!(
                after_helmet.get(&descriptors::ATTACHED_ENERGY),
                Some(100_000 - energy_cost)
            );
            let remaining_paste = head_place
                .capability(host, &mod_api::ITEM_FLUIDS)
                .expect("MekaSuit helmet must expose ITEM_FLUIDS")
                .amount(host, 0);
            assert_eq!(remaining_paste, 500 - paste_cost);

            // --- B. ChargeDistributionUnit (suit balance + inventory charge) ---
            let mut chest = make_stack(host, MekaSuitPart::Chestplate.id());
            set_energy(&mut chest, 20_000);
            let charge_dist = module_with_enabled("mekanism:charge_distribution_unit", 1, true)
                .with_replaced_config(Box::new(ModuleBooleanConfig::create(
                    Identifier::parse("mekanism:charge_inventory").expect("valid config id"),
                    true,
                )))
                .expect("enable charge_inventory");
            attach_modules(
                host,
                &mut chest,
                vec![module_with_enabled(ENERGY_UNIT, 6, true), charge_dist],
            );
            let mut pants = make_stack(host, MekaSuitPart::Leggings.id());
            set_energy(&mut pants, 0);
            attach_modules(
                host,
                &mut pants,
                vec![module_with_enabled(ENERGY_UNIT, 4, true)],
            );
            let mut boots = make_stack(host, MekaSuitPart::Boots.id());
            set_energy(&mut boots, 0);
            attach_modules(
                host,
                &mut boots,
                vec![module_with_enabled(ENERGY_UNIT, 4, true)],
            );
            let mut empty_helmet = make_stack(host, MekaSuitPart::Helmet.id());
            set_energy(&mut empty_helmet, 0);
            attach_modules(
                host,
                &mut empty_helmet,
                vec![module_with_enabled(ENERGY_UNIT, 4, true)],
            );
            put_slot(host, uuid, 103, empty_helmet);
            put_slot(host, uuid, 102, chest);
            put_slot(host, uuid, 101, pants);
            put_slot(host, uuid, 100, boots);
            let mut disassembler = make_stack(host, "mekanism:atomic_disassembler");
            set_energy(&mut disassembler, 0);
            put_slot(host, uuid, 0, disassembler);

            let chest_place = ItemPlace::PlayerSlot {
                player: uuid,
                slot: 102,
            };
            mod_api::dispatch_inventory_tick(host, chest_key, &chest_place, 102, false);

            let hand_energy = read_slot(host, uuid, 0)
                .get(&descriptors::ATTACHED_ENERGY)
                .unwrap_or(0);
            let expected_hand = AtomicDisassembler::capacity()
                .min(i64::from(ChargeDistributionUnit::inventory_charge_rate()))
                .min(20_000);
            assert_eq!(hand_energy, expected_hand);
            let suit_energies: Vec<i64> = (100..=103)
                .map(|s| {
                    read_slot(host, uuid, s)
                        .get(&descriptors::ATTACHED_ENERGY)
                        .unwrap_or(0)
                })
                .collect();
            let suit_total: i64 = suit_energies.iter().sum();
            assert_eq!(suit_total, 20_000 - expected_hand);
            assert!(
                suit_energies.iter().max().unwrap() - suit_energies.iter().min().unwrap() <= 1,
                "ChargeDistributionUnit must balance suit pieces evenly: {suit_energies:?}"
            );

            // --- C. InhalationPurificationUnit ---
            let poison = mod_api::__private::effect_key("minecraft:poison").expect("poison key");
            let bad_omen =
                mod_api::__private::effect_key("minecraft:bad_omen").expect("bad_omen key");
            host.sim
                .effect_categories
                .insert(poison, EffectCategory::Harmful);
            host.sim
                .effect_categories
                .insert(bad_omen, EffectCategory::Harmful);
            host.registry_tags
                .entry("minecraft:mob_effect".to_owned())
                .or_default()
                .insert(
                    "mekanism:speed_up_blacklist".to_owned(),
                    vec![Identifier::parse("minecraft:bad_omen").expect("id")],
                );
            host.sim.active_effects.insert(
                player_body.entity(),
                vec![make_effect(poison, 100), make_effect(bad_omen, 100)],
            );
            let mut purif_helmet = make_stack(host, MekaSuitPart::Helmet.id());
            set_energy(&mut purif_helmet, 100_000);
            attach_modules(
                host,
                &mut purif_helmet,
                vec![
                    module_with_enabled(ENERGY_UNIT, 8, true),
                    module_with_enabled("mekanism:inhalation_purification_unit", 1, true),
                ],
            );
            put_slot(host, uuid, 103, purif_helmet);
            mod_api::dispatch_inventory_tick(host, helmet_key, &head_place, 103, false);

            let effects = host
                .sim
                .active_effects
                .get(&player_body.entity())
                .expect("effects");
            assert_eq!(
                effects[0].duration, 91,
                "non-blacklisted poison sped up by 9 ticks"
            );
            assert_eq!(effects[1].duration, 100, "blacklisted bad_omen untouched");
            assert_eq!(
                read_slot(host, uuid, 103).get(&descriptors::ATTACHED_ENERGY),
                Some(100_000 - i64::from(InhalationPurificationUnit::tick_energy()))
            );

            // --- D. LocomotiveBoostingUnit (server debit + push) ---
            host.sim.sprinting.insert(player_body.entity());
            host.sim.on_ground.insert(player_body.entity(), true);
            host.sim
                .velocities
                .insert(player_body.entity(), [0.0, 0.0, 0.0]);
            let mut loco_pants = make_stack(host, MekaSuitPart::Leggings.id());
            set_energy(&mut loco_pants, 5_000);
            attach_modules(
                host,
                &mut loco_pants,
                vec![
                    module_with_enabled(ENERGY_UNIT, 4, true),
                    module_with_enabled("mekanism:locomotive_boosting_unit", 1, true),
                ],
            );
            put_slot(host, uuid, 101, loco_pants);

            let legs_place = ItemPlace::PlayerSlot {
                player: uuid,
                slot: 101,
            };
            mod_api::dispatch_inventory_tick(host, pants_key, &legs_place, 101, false);

            let after_loco_energy = read_slot(host, uuid, 101)
                .get(&descriptors::ATTACHED_ENERGY)
                .unwrap_or(0);
            assert!(
                after_loco_energy < 5_000,
                "enabled LocomotiveBoostingUnit debits sprint boost energy"
            );
            let server_vel = host
                .sim
                .velocities
                .get(&player_body.entity())
                .copied()
                .unwrap();
            assert!(
                server_vel[2] > 0.0,
                "yaw 0 boosts along +Z, got {server_vel:?}"
            );
            assert!(LocomotiveBoostingUnit::energy_for(0.1) > 0);
        });
    }

    #[test]
    fn jetpack_enabled_disabled_funded_empty_client_prediction_and_server_debit_once() {
        with_production_gear(|host| {
            let uuid = 0x5604;
            let player = add_player(host, uuid, 104, GameMode::Survival);
            let player_body = player.body(host).unwrap();
            host.client_local_player = Some(player);
            host.sim.client_playing = true;
            host.sim.vanilla_keys_down.insert("key.jump".to_owned());
            crate::key_map().add(uuid, KeySync::ASCEND);

            // 1. Disabled mode: zero debit, zero motion.
            let mut disabled_jp = make_stack(host, Jetpack::PLAIN.id());
            set_chemical(host, &mut disabled_jp, "mekanism:hydrogen", 10);
            edit_components(&mut disabled_jp, |patch| {
                patch.insert(
                    JavaString::from("mekanism:jetpack_mode"),
                    Tag::String(JavaString::from(JetpackMode::Disabled.serialized_name())),
                );
            });
            put_slot(host, uuid, 102, disabled_jp);
            tick_player_server(host, player);
            assert_eq!(
                stack_chemical_amount(&read_slot(host, uuid, 102), "mekanism:hydrogen"),
                10
            );
            assert_eq!(
                host.sim.velocities.get(&player_body.entity()),
                Some(&[0.0, 0.0, 0.0])
            );

            // 2. Empty tank in Normal mode: zero debit, zero motion on client & server.
            let empty_jp = make_stack(host, Jetpack::PLAIN.id());
            put_slot(host, uuid, 102, empty_jp);
            tick_player_client(host);
            tick_player_server(host, player);
            assert_eq!(
                host.sim.velocities.get(&player_body.entity()),
                Some(&[0.0, 0.0, 0.0])
            );

            // 3. Funded Normal mode: client predicts velocity WITHOUT debiting fuel.
            let mut funded_jp = make_stack(host, Jetpack::PLAIN.id());
            set_chemical(host, &mut funded_jp, "mekanism:hydrogen", 10);
            put_slot(host, uuid, 102, funded_jp);
            tick_player_client(host);
            let client_vel = host
                .sim
                .velocities
                .get(&player_body.entity())
                .copied()
                .unwrap();
            assert!(
                client_vel[1] > 0.0,
                "client jetpack prediction raises Y velocity"
            );
            assert_eq!(
                stack_chemical_amount(&read_slot(host, uuid, 102), "mekanism:hydrogen"),
                10,
                "client prediction must NEVER debit stack hydrogen"
            );

            // 4. Server tick debits hydrogen ONCE (10 -> 9), sets velocity, syncs, resets fall.
            host.sim
                .velocities
                .insert(player_body.entity(), [0.0, 0.0, 0.0]);
            host.sim.fall_resets.clear();
            host.sim.velocity_syncs.clear();
            tick_player_server(host, player);
            let server_vel = host
                .sim
                .velocities
                .get(&player_body.entity())
                .copied()
                .unwrap();
            assert_eq!(
                server_vel, client_vel,
                "server motion matches client prediction bit-for-bit"
            );
            assert_eq!(
                stack_chemical_amount(&read_slot(host, uuid, 102), "mekanism:hydrogen"),
                9,
                "server tick debits 1 mB hydrogen ONCE"
            );
            assert_eq!(host.sim.fall_resets.len(), 1);
            assert_eq!(host.sim.velocity_syncs.len(), 1);

            crate::key_map().remove(uuid, KeySync::ASCEND);
        });
    }

    #[test]
    fn scuba_mask_and_tank_enabled_disabled_funded_empty_debit_once() {
        with_production_gear(|host| {
            let uuid = 0x5605;
            let player = add_player(host, uuid, 105, GameMode::Survival);
            let player_body = player.body(host).unwrap();
            host.sim.air_supply.insert(player_body.entity(), 290);
            host.sim.max_air_supply.insert(player_body.entity(), 300);

            let mask = make_stack(host, "mekanism:scuba_mask");
            put_slot(host, uuid, 103, mask);

            // 1. Tank disabled (`scuba_tank_mode = false`): debits 0, air stays 290.
            let mut tank = make_stack(host, "mekanism:scuba_tank");
            set_chemical(host, &mut tank, "mekanism:oxygen", 100);
            put_slot(host, uuid, 102, tank);
            tick_player_server(host, player);
            assert_eq!(host.sim.air_supply.get(&player_body.entity()), Some(&290));
            assert_eq!(
                stack_chemical_amount(&read_slot(host, uuid, 102), "mekanism:oxygen"),
                100
            );

            // 2. Tank enabled but empty: air stays 290.
            let mut empty_tank = make_stack(host, "mekanism:scuba_tank");
            edit_components(&mut empty_tank, |patch| {
                patch.insert(JavaString::from("mekanism:scuba_tank_mode"), Tag::Byte(1));
            });
            put_slot(host, uuid, 102, empty_tank);
            tick_player_server(host, player);
            assert_eq!(host.sim.air_supply.get(&player_body.entity()), Some(&290));

            // 3. Tank enabled + funded (100 mB): debits 10 mB ONCE and refills air 290 -> 300.
            let mut funded_tank = make_stack(host, "mekanism:scuba_tank");
            edit_components(&mut funded_tank, |patch| {
                patch.insert(JavaString::from("mekanism:scuba_tank_mode"), Tag::Byte(1));
            });
            set_chemical(host, &mut funded_tank, "mekanism:oxygen", 100);
            put_slot(host, uuid, 102, funded_tank);
            tick_player_server(host, player);
            assert_eq!(host.sim.air_supply.get(&player_body.entity()), Some(&300));
            assert_eq!(
                stack_chemical_amount(&read_slot(host, uuid, 102), "mekanism:oxygen"),
                90,
                "scuba tank debits exact 10 mB ONCE to refill 10 air"
            );

            // 4. Next tick at full air (300/300): constant 1 mB drain (90 -> 89) + speeds up effect.
            let fatigue = mod_api::__private::effect_key("minecraft:mining_fatigue")
                .expect("mining_fatigue key");
            host.sim
                .active_effects
                .insert(player_body.entity(), vec![make_effect(fatigue, 50)]);
            tick_player_server(host, player);
            assert_eq!(
                stack_chemical_amount(&read_slot(host, uuid, 102), "mekanism:oxygen"),
                89,
                "constant 1 mB drain at full air"
            );
            assert_eq!(
                host.sim.active_effects.get(&player_body.entity()).unwrap()[0].duration,
                41,
                "scuba mask speeds up active effect by 9 ticks at full air"
            );
        });
    }

    #[test]
    fn conditional_attributes_apply_to_correct_stack_and_slot() {
        with_production_gear(|host| {
            let run_attrs = |stack: &ItemStack| -> ItemAttributeModifiers {
                let mut modifiers = ItemAttributeModifiers::default();
                mod_api::dispatch_item_attribute_modifier(
                    ItemStackView::from_stack(stack),
                    &mut modifiers,
                );
                modifiers
            };

            // 1. Atomic Disassembler: charged -> 20.0 in MainHand, depleted -> 4.0 in MainHand.
            let mut dis = make_stack(host, "mekanism:atomic_disassembler");
            set_energy(&mut dis, 100);
            let charged_mods = run_attrs(&dis);
            assert!(charged_mods.iter().any(|e| {
                e.attribute.as_str() == "minecraft:attack_damage"
                    && e.slot == EquipmentSlotGroup::MainHand
                    && (e.modifier.amount - 20.0).abs() < 1e-6
            }));
            set_energy(&mut dis, 0);
            let empty_mods = run_attrs(&dis);
            assert!(empty_mods.iter().any(|e| {
                e.attribute.as_str() == "minecraft:attack_damage"
                    && e.slot == EquipmentSlotGroup::MainHand
                    && (e.modifier.amount - 4.0).abs() < 1e-6
            }));

            // 2. Armored Jetpack -> Chest armor.
            let jp = make_stack(host, Jetpack::ARMORED.id());
            let jp_mods = run_attrs(&jp);
            assert!(jp_mods.iter().any(|e| {
                e.attribute.as_str() == "minecraft:armor"
                    && e.slot == EquipmentSlotGroup::Chest
                    && (e.modifier.amount - 8.0).abs() < 1e-6
            }));

            // 3. Free Runners -> Feet movement_efficiency ONLY in Normal mode.
            let mut fr = make_stack(host, FreeRunners::PLAIN.id());
            let fr_normal = run_attrs(&fr);
            assert!(fr_normal.iter().any(|e| {
                e.attribute.as_str() == "minecraft:movement_efficiency"
                    && e.slot == EquipmentSlotGroup::Feet
                    && (e.modifier.amount - 1.0).abs() < 1e-6
            }));
            edit_components(&mut fr, |patch| {
                patch.insert(
                    JavaString::from(FREE_RUNNER_MODE.id()),
                    Tag::String(JavaString::from(FreeRunnerMode::Disabled.serialized_name())),
                );
            });
            assert!(run_attrs(&fr).is_empty());

            // 4. Meka-Tool with AttackAmplificationUnit (Med = +8) in MainHand.
            let mut tool = make_stack(host, "mekanism:meka_tool");
            set_energy(&mut tool, 100_000);
            attach_modules(
                host,
                &mut tool,
                vec![module_with_enabled(
                    "mekanism:attack_amplification_unit",
                    1,
                    true,
                )],
            );
            let tool_mods = run_attrs(&tool);
            assert!(tool_mods.iter().any(|e| {
                e.attribute.as_str() == "minecraft:attack_damage"
                    && e.slot == EquipmentSlotGroup::MainHand
                    && (e.modifier.amount - (MekaTool::base_damage() + 8.0)).abs() < 1e-6
            }));

            // 5. MekaSuit Pants with HydrostaticRepulsorUnit (2 units -> +0.5 Legs).
            let mut pants = make_stack(host, MekaSuitPart::Leggings.id());
            set_energy(&mut pants, 100_000);
            let hydro_mod = module_with_enabled("mekanism:hydrostatic_repulsor_unit", 2, true);
            let expected_water = f64::from(HydrostaticRepulsorUnit::water_movement(&hydro_mod));
            attach_modules(host, &mut pants, vec![hydro_mod]);
            let pants_mods = run_attrs(&pants);
            assert!(pants_mods.iter().any(|e| {
                e.attribute.as_str() == "minecraft:water_movement_efficiency"
                    && e.slot == EquipmentSlotGroup::Legs
                    && (e.modifier.amount - expected_water).abs() < 1e-6
            }));

            // 6. Unrelated stack receives zero modifiers.
            let stick = make_stack(host, "minecraft:stick");
            assert!(run_attrs(&stick).is_empty());
        });
    }

    #[test]
    fn tool_fallback_on_third_party_block_and_gyroscopic_break_speed() {
        with_production_gear(|host| {
            let uuid = 0x5606;
            let player = add_player(host, uuid, 106, GameMode::Survival);
            let player_body = player.body(host).unwrap();
            let level = host.fake.level.level();

            let mythril_key = host.block_key("testmod:mythril_ore").expect("mythril key");
            let unbreakable_key = host
                .block_key("testmod:unbreakable_alloy")
                .expect("unbreakable key");
            let mythril_state = mod_api::__private::block_state_from_ordinal(mythril_key, 0);
            let unbreakable_state =
                mod_api::__private::block_state_from_ordinal(unbreakable_key, 0);
            host.block_states_at
                .insert((level, [1, 64, 1]), mythril_state);
            host.block_states_at
                .insert((level, [2, 64, 1]), unbreakable_state);
            host.sim.destroy_speeds.insert(mythril_state, 3.0);

            for tag_name in [
                "mekanism:incorrect_for_meka_tool",
                "mekanism:incorrect_for_disassembler",
            ] {
                let id = Identifier::parse(tag_name).expect("tag id");
                let tag_key: TagKey<mod_api::BlockKey> =
                    host.tags().key(&id).expect("tag key").typed();
                host.block_tag_members
                    .entry(tag_key)
                    .or_default()
                    .insert(unbreakable_key);
            }

            // Meka-Tool harvests third-party block `testmod:mythril_ore` and rejects denied block.
            let mut tool = make_stack(host, "mekanism:meka_tool");
            set_energy(&mut tool, 10_000);
            put_slot(host, uuid, 0, tool);

            let mut can_harvest_ok = false;
            mod_api::dispatch_player_harvest_check(
                HostSide::Server(host),
                player_body.id().get(),
                [1, 64, 1],
                0,
                &mut can_harvest_ok,
            );
            assert!(
                can_harvest_ok,
                "Meka-Tool harvests third-party block outside deny tag"
            );

            let mut can_harvest_deny = true;
            mod_api::dispatch_player_harvest_check(
                HostSide::Server(host),
                player_body.id().get(),
                [2, 64, 1],
                0,
                &mut can_harvest_deny,
            );
            assert!(
                !can_harvest_deny,
                "Meka-Tool denies block in incorrect_for_meka_tool"
            );

            // Atomic Disassembler + airborne GyroscopicStabilizationUnit = 20.0 * 5.0 = 100.0.
            let mut dis = make_stack(host, "mekanism:atomic_disassembler");
            set_energy(&mut dis, 10_000);
            put_slot(host, uuid, 0, dis);

            let mut pants = make_stack(host, MekaSuitPart::Leggings.id());
            attach_modules(
                host,
                &mut pants,
                vec![module_with_enabled(
                    "mekanism:gyroscopic_stabilization_unit",
                    1,
                    true,
                )],
            );
            put_slot(host, uuid, 101, pants);
            host.sim.on_ground.insert(player_body.entity(), false);

            let mut new_speed = 1.0_f32;
            let mut cancelled = false;
            mod_api::dispatch_player_break_speed(
                HostSide::Server(host),
                player_body.id().get(),
                [1, 64, 1],
                0,
                1.0,
                &mut new_speed,
                &mut cancelled,
            );
            assert!(!cancelled);
            assert_eq!(new_speed, 100.0);
        });
    }

    #[test]
    fn unaffordable_previewed_transform_changes_no_block_or_energy() {
        with_production_gear(|host| {
            let uuid = 0x5607;
            let player = add_player(host, uuid, 107, GameMode::Survival);
            let player_body = player.body(host).unwrap();
            let level = host.fake.level.level();

            let dirt = mod_api::__private::block_state_from_ordinal(
                host.block_key("minecraft:dirt").expect("dirt"),
                0,
            );
            let farmland = mod_api::__private::block_state_from_ordinal(
                host.block_key("minecraft:farmland").expect("farmland"),
                0,
            );
            let pos = [5, 64, 5];
            host.block_states_at.insert((level, pos), dirt);
            host.sim.scripted_transforms.insert(
                ("minecraft:hoe".to_owned(), dirt),
                BlockTransformPreview::new(
                    farmland,
                    "minecraft:item.hoe.till".to_owned(),
                    None,
                    2,
                    String::new(),
                ),
            );

            // Equip Meka-Tool with enabled FarmingUnit and 1 FE (< 2 * hoe cost 1 FE = 2 FE).
            let mut tool = make_stack(host, "mekanism:meka_tool");
            set_energy(&mut tool, 1);
            attach_modules(
                host,
                &mut tool,
                vec![module_with_enabled("mekanism:farming_unit", 1, true)],
            );
            put_slot(host, uuid, 0, tool.clone());

            let hit = BlockHit::new([5.5, 65.0, 5.5], [0, 1, 0], false);
            let mut result = None;
            mod_api::dispatch_use_on(
                HostSide::Server(host),
                mod_api::__private::UseOnCall {
                    stack: &tool,
                    pos,
                    face: [0, 1, 0],
                    hand: Hand::Main,
                    hit,
                    player: uuid,
                    player_entity_id: player_body.wire_id(),
                    result: &mut result,
                },
            );
            assert!(result.is_none() || result == Some(InteractionResult::Pass));
            assert_eq!(
                host.block_states_at.get(&(level, pos)),
                Some(&dirt),
                "unaffordable previewed transform must NOT change block"
            );
            assert_eq!(
                read_slot(host, uuid, 0).get(&descriptors::ATTACHED_ENERGY),
                Some(1),
                "unaffordable previewed transform must NOT debit energy"
            );

            // Now fund Meka-Tool with 100 FE -> transform succeeds and debits exact 2 * hoe cost.
            let mut funded = read_slot(host, uuid, 0);
            set_energy(&mut funded, 100);
            put_slot(host, uuid, 0, funded.clone());
            let use_funded = |host: &mut TestHost| {
                let mut result = None;
                mod_api::dispatch_use_on(
                    HostSide::Server(host),
                    mod_api::__private::UseOnCall {
                        stack: &funded,
                        pos,
                        face: [0, 1, 0],
                        hand: Hand::Main,
                        hit,
                        player: uuid,
                        player_entity_id: player_body.wire_id(),
                        result: &mut result,
                    },
                );
                result
            };
            // A candidate may preview successfully and still fail write admission.
            // The provisional debit must roll back before the next use.
            host.refuse_set_block.insert((level, pos));
            assert!(matches!(
                use_funded(host),
                None | Some(InteractionResult::Pass)
            ));
            assert_eq!(host.block_states_at.get(&(level, pos)), Some(&dirt));
            assert_eq!(read_slot(host, uuid, 0), funded);
            host.refuse_set_block.remove(&(level, pos));
            assert_eq!(use_funded(host), Some(InteractionResult::Success));
            assert_eq!(host.block_states_at.get(&(level, pos)), Some(&farmland));
            let expected_after = 100
                - 2 * i64::from(
                    mekanism_config::MekanismConfig::gear()
                        .meka_tool_energy_usage_hoe
                        .get(),
                );
            assert_eq!(
                read_slot(host, uuid, 0).get(&descriptors::ATTACHED_ENERGY),
                Some(expected_after)
            );
        });
    }

    #[test]
    fn electric_bow_enchantment_and_arrow_loose_debit_or_cancel() {
        with_production_gear(|host| {
            let uuid = 0x5608;
            let _player = add_player(host, uuid, 108, GameMode::Survival);
            host.fake.players.acting = Some(uuid);

            let mut bow = make_stack(host, "mekanism:electric_bow");
            edit_components(&mut bow, |patch| {
                patch.insert(JavaString::from("mekanism:electric_bow_mode"), Tag::Byte(1));
                patch.insert(JavaString::from("mekanism:energy"), Tag::Long(3));
            });
            put_slot(host, uuid, 0, bow.clone());

            // Fire mode grants Flame 1 via GetEnchantmentLevelEvent.
            let mut ench = ItemEnchantments::default();
            mod_api::dispatch_get_enchantment_level(
                ItemStackView::from_stack(&bow),
                None,
                &mut ench,
            );
            assert_eq!(
                ench.level(&Identifier::parse("minecraft:flame").expect("id")),
                1
            );

            // Underfunded (3 FE < 5 FE fire cost): cancels shot and leaves 3 FE untouched.
            let mut charge = 20;
            let mut cancelled = false;
            mod_api::dispatch_arrow_loose(host, &bow, true, &mut charge, &mut cancelled);
            assert!(cancelled);
            assert_eq!(
                read_slot(host, uuid, 0).get(&descriptors::ATTACHED_ENERGY),
                Some(3)
            );

            // Funded (10 FE >= 5 FE): fires and debits 5 FE -> 5 FE left.
            set_energy(&mut bow, 10);
            put_slot(host, uuid, 0, bow.clone());
            let mut cancelled2 = false;
            mod_api::dispatch_arrow_loose(host, &bow, true, &mut charge, &mut cancelled2);
            assert!(!cancelled2);
            assert_eq!(
                read_slot(host, uuid, 0).get(&descriptors::ATTACHED_ENERGY),
                Some(5)
            );
        });
    }
}
