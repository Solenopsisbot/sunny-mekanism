// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Held-item menus, world scans, and client screen bindings for the Dictionary and Seismic Reader
//! (package P26).
//!
//! Oracle references in upstream Mekanism:
//! - `MekanismContainerTypes.java:93-95`: `DICTIONARY` and `SEISMIC_READER` held-item containers
//! - `DictionaryContainer.java:10-25` and `SeismicReaderContainer.java:11-21`
//! - `ItemDictionary.java:41-118`: `useOn`, `interactLivingEntity`, `use`, `sendTagsToPlayer`
//! - `ItemSeismicReader.java:29-41` and `WorldUtils.java:624-632`: chunk vibration check,
//!   `VIEW_VIBRATIONS` advancement trigger, and menu open
//! - `GuiDictionary.java:23-114`, `GuiDictionaryTarget.java:124-209`, `GuiSeismicReader.java:39-186`
//!
//! Both items already have earlier `ItemPart`s registered by package P16 (`crate::items`):
//! - `mekanism_items::ItemDictionary` checks the opening hand on server and returns `None` for an
//!   unchanged hand; [`DictionaryPart`] chains behind it for `use_on` and `use_item`.
//! - `crate::items::SeismicReader` handles unvibrated chunks and returns `None` when the player's
//!   chunk is vibrated; [`SeismicReaderMenuPart`] chains behind it to trigger
//!   `mekanism:view_vibrations`, scan the vertical column, and open `mekanism:seismic_reader`.

use std::collections::BTreeSet;
use std::sync::Arc;

use mekanism_api::lang::MekanismLang;
use mekanism_api::text::{EnumColor, LangEntry, TextArg};
#[cfg(test)]
use mekanism_commands::advancements::triggers::Trigger;
use mekanism_components::HostComponentCodec as _;
use mekanism_components::registry::descriptors;
use mekanism_feature_screens::item::dictionary::{
    self as dictionary_screen, DictionaryResolver, DictionaryTagType, TagScan, TargetInspection,
};
use mekanism_feature_screens::item::seismic_reader::{self as seismic_screen, SeismicColumn};
use mekanism_feature_screens::parts::dictionary_target::TargetStack;
use mekanism_items::parts::clicked_hand;
use mekanism_menus::container_type::{ContainerTarget, ids};
use mekanism_util::mekanism::{log_format, log_format_colored};
use mod_api::{
    BlockEntityTypeKey, ClientHost, Component as _, Compound, FluidIdentity, Hand, Host,
    HostBlockStates, HostSide, Identifier, InteractionResult, ItemInteractMobEvent, ItemPart,
    ItemStack, JavaString, LevelRef, ModMenuOpen, PlayerRef, Registrar, ServerHost, Tag,
    TagMembers, Text, UseItemEvent, UseOnEvent,
};

/// Canonical item id of Mekanism's Dictionary (`MekanismItems.DICTIONARY`).
pub const DICTIONARY_ITEM_ID: &str = "mekanism:dictionary";

/// Canonical item id of Mekanism's Seismic Reader (`MekanismItems.SEISMIC_READER`).
pub const SEISMIC_READER_ITEM_ID: &str = "mekanism:seismic_reader";

/// Vanilla default `Attributes.BLOCK_INTERACTION_RANGE` (`Player.java:196`).
const DEFAULT_BLOCK_INTERACTION_RANGE: f64 = 4.5;

/// Sunrise's `ModMenuOpen::extra` byte ceiling (32 KiB).
const MAX_MENU_EXTRA_BYTES: usize = 32 * 1024;

/// Registers P26's held-item menu Parts and client screen factories.
///
/// Called from [`crate::Mekanism::register`] after `registration::register` (which attaches P16's
/// `ItemDictionary` and `SeismicReader` Parts) and `mekanism_menus::item::register_held_menu_parts`.
pub fn register(registrar: &mut dyn Registrar) {
    let dictionary_item = registrar.item_key(DICTIONARY_ITEM_ID);
    registrar.item_part(dictionary_item, DictionaryPart);

    let seismic_reader_item = registrar.item_key(SEISMIC_READER_ITEM_ID);
    registrar.item_part(seismic_reader_item, SeismicReaderMenuPart);

    if let Err(error) =
        dictionary_screen::register_screen(registrar, Arc::new(HostDictionaryResolver))
    {
        log::error!(
            "{} failed to register dictionary menu screen: {error}",
            crate::LOG_TAG
        );
    }
    if let Err(error) = seismic_screen::register_screen(registrar) {
        log::error!(
            "{} failed to register seismic reader menu screen: {error}",
            crate::LOG_TAG
        );
    }
}

/// Resolves live tags for `GuiDictionaryTarget.setTargetSlot` (`GuiDictionaryTarget.java:124-209`)
/// using Sunrise's synced host registries and tag tables.
///
/// Registries whose tag enumeration Sunrise does not expose (such as `minecraft:attribute` and
/// `minecraft:mob_effect`, gap B10) are reported as [`TagScan::Unavailable`] rather than fabricated
/// or collapsed into an empty list.
#[derive(Clone, Copy, Debug, Default)]
pub struct HostDictionaryResolver;

impl DictionaryResolver for HostDictionaryResolver {
    fn inspect(&self, host: &dyn ClientHost, target: &TargetStack) -> TargetInspection {
        inspect_target(host, target)
    }
}

/// Inspects `target` against `host`'s authoritative registries and tag tables
/// (`GuiDictionaryTarget.java:124-209`).
pub fn inspect_target(host: &dyn Host, target: &TargetStack) -> TargetInspection {
    match target {
        TargetStack::Item(stack) => inspect_item_stack(host, stack),
        TargetStack::Fluid { fluid, .. } => {
            if fluid.is_empty() {
                return TargetInspection::empty();
            }
            let mut inspection = TargetInspection::empty();
            inspection.insert(
                DictionaryTagType::Fluid,
                tags_of_members(host, DictionaryTagType::Fluid.registry_id(), &[fluid]),
            );
            inspection
        }
        TargetStack::Chemical { chemical, .. } => {
            if chemical.is_empty() {
                return TargetInspection::empty();
            }
            let mut inspection = TargetInspection::empty();
            inspection.insert(
                DictionaryTagType::Chemical,
                tags_of_members(host, DictionaryTagType::Chemical.registry_id(), &[chemical]),
            );
            inspection
        }
    }
}

fn inspect_item_stack(host: &dyn Host, stack: &ItemStack) -> TargetInspection {
    if stack.count() == 0 {
        return TargetInspection::empty();
    }
    let mut inspection = TargetInspection::empty();
    let item = stack.item();

    // 1. Item tags (`GuiDictionaryTarget.java:136`).
    let item_scan = match host.tags().item_tags(item) {
        Some(tags) => TagScan::Resolved(sorted_identifier_strings(tags)),
        None => match item.id(host) {
            Some(id) => tags_of_members(host, DictionaryTagType::Item.registry_id(), &[id]),
            None => TagScan::Unavailable {
                registry: DictionaryTagType::Item.registry_id(),
            },
        },
    };
    inspection.insert(DictionaryTagType::Item, item_scan);

    // 2. Block & BlockEntityType tags (`GuiDictionaryTarget.java:137-143`).
    if let Some(block) = host.item_block(item) {
        let block_scan = match block.id(host) {
            Some(block_id) => {
                tags_of_members(host, DictionaryTagType::Block.registry_id(), &[block_id])
            }
            None => TagScan::Unavailable {
                registry: DictionaryTagType::Block.registry_id(),
            },
        };
        inspection.insert(DictionaryTagType::Block, block_scan);

        let be_types = host.block_entity_types_of(block);
        if !be_types.is_empty() {
            inspection.insert(
                DictionaryTagType::BlockEntityType,
                tags_of_block_entity_types(host, &be_types),
            );
        }
    }

    // 3. EntityType tags from spawn egg `minecraft:entity_data` (`GuiDictionaryTarget.java:145-148`).
    if let Some(entity_id) = extract_entity_data_id(host, stack) {
        inspection.insert(
            DictionaryTagType::EntityType,
            tags_of_members(
                host,
                DictionaryTagType::EntityType.registry_id(),
                &[entity_id.as_str()],
            ),
        );
    }

    // 4. Enchantment tags from `minecraft:enchantments` & `minecraft:stored_enchantments`
    //    (`GuiDictionaryTarget.java:150-153`).
    let enchantments = extract_enchantment_ids(host, stack);
    if !enchantments.is_empty() {
        let refs: Vec<&str> = enchantments.iter().map(String::as_str).collect();
        inspection.insert(
            DictionaryTagType::Enchantment,
            tags_of_members(host, DictionaryTagType::Enchantment.registry_id(), &refs),
        );
    }

    // 5. Potion & MobEffect tags from `minecraft:potion_contents` (`GuiDictionaryTarget.java:155-163`).
    if let Some(potion_contents) = effective_component(host, stack, "minecraft:potion_contents") {
        let (potion_id, custom_effects) = extract_potion_contents(&potion_contents);
        if let Some(potion) = potion_id {
            inspection.insert(
                DictionaryTagType::Potion,
                tags_of_members(
                    host,
                    DictionaryTagType::Potion.registry_id(),
                    &[potion.as_str()],
                ),
            );
        }
        let effect_refs: Vec<&str> = custom_effects.iter().map(String::as_str).collect();
        inspection.insert(
            DictionaryTagType::MobEffect,
            tags_of_members(
                host,
                DictionaryTagType::MobEffect.registry_id(),
                &effect_refs,
            ),
        );
    }

    // 6. Attribute tags from `minecraft:attribute_modifiers` (`GuiDictionaryTarget.java:165-176`).
    let attributes = extract_attribute_ids(host, stack);
    if !attributes.is_empty() {
        let refs: Vec<&str> = attributes.iter().map(String::as_str).collect();
        inspection.insert(
            DictionaryTagType::Attribute,
            tags_of_members(host, DictionaryTagType::Attribute.registry_id(), &refs),
        );
    }

    // 7. Fluid tags from vanilla/world bucket fluid + Mekanism `mekanism:fluids` component
    //    (`GuiDictionaryTarget.java:177-179`; detached item capabilities for third-party items are
    //    tracked under B10 / Sunrise #1249 in `docs/gaps/port-p26.md`).
    let mut has_fluid_container = false;
    let mut fluid_ids = BTreeSet::new();
    if let Some(fluid_key) = item.bucket_fluid(&host.block_states()) {
        has_fluid_container = true;
        if let Some(fluid_id) = fluid_key.id(host)
            && fluid_id != "minecraft:empty"
        {
            fluid_ids.insert(fluid_id.to_owned());
        }
    }
    if let Some(attached_tag) = effective_component(host, stack, "mekanism:fluids") {
        match descriptors::ATTACHED_FLUIDS.decode(host, &attached_tag) {
            Some(attached) => {
                has_fluid_container = true;
                for index in 0..attached.len() {
                    if let Some(tank) = attached.get(index)
                        && let Some(resource) = tank.resource()
                        && let Some(fluid_id) = fluid_identity_id(host, resource.fluid())
                        && fluid_id != "minecraft:empty"
                    {
                        fluid_ids.insert(fluid_id.to_owned());
                    }
                }
            }
            None => {
                log::warn!(
                    "{} dictionary could not decode mekanism:fluids component",
                    crate::LOG_TAG
                );
            }
        }
    }
    if has_fluid_container {
        let refs: Vec<&str> = fluid_ids.iter().map(String::as_str).collect();
        inspection.insert(
            DictionaryTagType::Fluid,
            tags_of_members(host, DictionaryTagType::Fluid.registry_id(), &refs),
        );
    }

    // 8. Chemical tags from Mekanism `mekanism:chemicals` component (`GuiDictionaryTarget.java:180-181`).
    if let Some(attached_tag) = effective_component(host, stack, "mekanism:chemicals") {
        match descriptors::ATTACHED_CHEMICALS.decode(&attached_tag) {
            Some(attached) => {
                let mut chem_ids = BTreeSet::new();
                for index in 0..attached.len() {
                    if let Some(tank) = attached.get(index)
                        && let Some(resource) = tank.resource()
                    {
                        chem_ids.insert(resource.id().as_str().to_owned());
                    }
                }
                let refs: Vec<&str> = chem_ids.iter().map(String::as_str).collect();
                inspection.insert(
                    DictionaryTagType::Chemical,
                    tags_of_members(host, DictionaryTagType::Chemical.registry_id(), &refs),
                );
            }
            None => {
                log::warn!(
                    "{} dictionary could not decode mekanism:chemicals component",
                    crate::LOG_TAG
                );
            }
        }
    }

    inspection
}

/// Resolves all tags in `registry` containing any identifier in `members`.
///
/// Checks `host.tags().registry_tag_names` first so an unsupported registry (B10) always reports
/// [`TagScan::Unavailable`] rather than falsely returning an empty resolved list.
pub fn tags_of_members(host: &dyn Host, registry: &'static str, members: &[&str]) -> TagScan {
    let Ok(registry_id) = Identifier::parse(registry) else {
        log::error!(
            "{} invalid registry identifier '{registry}' in dictionary lookup",
            crate::LOG_TAG
        );
        return TagScan::Unavailable { registry };
    };
    let Some(tag_names) = host.tags().registry_tag_names(&registry_id) else {
        return TagScan::Unavailable { registry };
    };
    if members.is_empty() {
        return TagScan::Resolved(Vec::new());
    }
    let mut parsed_members = Vec::with_capacity(members.len());
    for member in members {
        match Identifier::parse(member) {
            Ok(id) => parsed_members.push(id),
            Err(error) => {
                log::warn!(
                    "{} skipping invalid {registry} member id '{member}': {error:?}",
                    crate::LOG_TAG
                );
            }
        }
    }
    if parsed_members.is_empty() {
        return TagScan::Resolved(Vec::new());
    }
    let mut matched = BTreeSet::new();
    for tag_name in tag_names {
        match host.tags().registry_tag(&registry_id, &tag_name) {
            TagMembers::Members(tag_members) => {
                if parsed_members
                    .iter()
                    .any(|member| tag_members.contains(member))
                {
                    matched.insert(tag_name.as_str().to_owned());
                }
            }
            TagMembers::Missing => {}
            TagMembers::Unavailable | _ => {
                return TagScan::Unavailable { registry };
            }
        }
    }
    TagScan::Resolved(matched.into_iter().collect())
}

fn tags_of_block_entity_types(host: &dyn Host, types: &[BlockEntityTypeKey]) -> TagScan {
    let mut resolved = BTreeSet::new();
    let mut fallback_ids = Vec::new();
    for &kind in types {
        if let Some(tags) = host.tags().block_entity_type_tags(kind) {
            for tag in tags {
                resolved.insert(tag.as_str().to_owned());
            }
        } else if let Some(id) = kind.id(host) {
            fallback_ids.push(id);
        } else {
            return TagScan::Unavailable {
                registry: DictionaryTagType::BlockEntityType.registry_id(),
            };
        }
    }
    if fallback_ids.is_empty() {
        return TagScan::Resolved(resolved.into_iter().collect());
    }
    match tags_of_members(
        host,
        DictionaryTagType::BlockEntityType.registry_id(),
        &fallback_ids,
    ) {
        TagScan::Resolved(extra) => {
            resolved.extend(extra);
            TagScan::Resolved(resolved.into_iter().collect())
        }
        unavailable @ TagScan::Unavailable { .. } => unavailable,
    }
}

fn sorted_identifier_strings(ids: Vec<Identifier>) -> Vec<String> {
    let set: BTreeSet<String> = ids.into_iter().map(|id| id.as_str().to_owned()).collect();
    set.into_iter().collect()
}

fn fluid_identity_id<'a>(host: &'a dyn Host, identity: &'a FluidIdentity) -> Option<&'a str> {
    match identity {
        FluidIdentity::Resolved(key) => key.id(host),
        FluidIdentity::Unresolved(name) => Some(name.id().as_str()),
        _ => None,
    }
}

fn compound_get<'a>(map: &'a Compound, key: &str) -> Option<&'a Tag> {
    map.get(&JavaString::from(key))
}

fn java_string_non_empty(value: &JavaString) -> Option<String> {
    let text = value.to_string_lossy();
    (!text.is_empty()).then_some(text)
}

fn effective_component(host: &dyn Host, stack: &ItemStack, id: &str) -> Option<Tag> {
    if let Some(patch) = stack.components().map(mod_api::Components::as_nbt) {
        let removed_key = format!("!{id}");
        if patch.contains_key(&JavaString::from(removed_key.as_str())) {
            return None;
        }
        if let Some(tag) = compound_get(patch, id) {
            return Some(tag.clone());
        }
    }
    host.item_default_component(stack.item(), id)
}

fn extract_entity_data_id(host: &dyn Host, stack: &ItemStack) -> Option<String> {
    let Tag::Compound(map) = effective_component(host, stack, "minecraft:entity_data")? else {
        return None;
    };
    match compound_get(&map, "id") {
        Some(Tag::String(id)) => java_string_non_empty(id),
        _ => None,
    }
}

fn extract_enchantment_ids(host: &dyn Host, stack: &ItemStack) -> Vec<String> {
    let mut ids = BTreeSet::new();
    for component_id in ["minecraft:enchantments", "minecraft:stored_enchantments"] {
        let Some(Tag::Compound(map)) = effective_component(host, stack, component_id) else {
            continue;
        };
        let levels = match compound_get(&map, "levels") {
            Some(Tag::Compound(levels)) => levels,
            _ => &map,
        };
        for (key, value) in levels {
            let key_str = key.to_string_lossy();
            if key_str == "show_in_tooltip" {
                continue;
            }
            let active = match value {
                Tag::Int(n) => *n > 0,
                Tag::Short(n) => *n > 0,
                Tag::Byte(n) => *n > 0,
                _ => false,
            };
            if active && !key_str.is_empty() {
                ids.insert(key_str);
            }
        }
    }
    ids.into_iter().collect()
}

fn extract_potion_contents(tag: &Tag) -> (Option<String>, Vec<String>) {
    match tag {
        Tag::String(potion) => (java_string_non_empty(potion), Vec::new()),
        Tag::Compound(map) => {
            let potion = match compound_get(map, "potion") {
                Some(Tag::String(id)) => java_string_non_empty(id),
                _ => None,
            };
            let mut effects = BTreeSet::new();
            if let Some(Tag::List(list)) = compound_get(map, "custom_effects") {
                for entry in list {
                    if let Tag::Compound(effect) = entry
                        && let Some(Tag::String(id)) = compound_get(effect, "id")
                        && let Some(id_str) = java_string_non_empty(id)
                    {
                        effects.insert(id_str);
                    }
                }
            }
            (potion, effects.into_iter().collect())
        }
        _ => (None, Vec::new()),
    }
}

fn extract_attribute_ids(host: &dyn Host, stack: &ItemStack) -> Vec<String> {
    let Some(tag) = effective_component(host, stack, "minecraft:attribute_modifiers") else {
        return Vec::new();
    };
    let entries = match &tag {
        Tag::List(list) => Some(list.as_slice()),
        Tag::Compound(map) => match compound_get(map, "modifiers") {
            Some(Tag::List(list)) => Some(list.as_slice()),
            _ => None,
        },
        _ => None,
    };
    let mut ids = BTreeSet::new();
    if let Some(entries) = entries {
        for entry in entries {
            if let Tag::Compound(modifier) = entry
                && let Some(Tag::String(attr)) = compound_get(modifier, "type")
                && let Some(attr_str) = java_string_non_empty(attr)
            {
                ids.insert(attr_str);
            }
        }
    }
    ids.into_iter().collect()
}

/// Server- and client-side behavior of `mekanism:dictionary` (`ItemDictionary.java:41-118`).
#[derive(Clone, Copy, Debug, Default)]
pub struct DictionaryPart;

#[mod_api::sunrise_part]
impl ItemPart for DictionaryPart {
    /// Inspects a clicked block, its fluid state, and any block entity at `event.pos`
    /// (`ItemDictionary.useOn`, `ItemDictionary.java:42-68`).
    fn use_on(&self, side: HostSide<'_>, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        match side {
            HostSide::Client(host) => {
                let player = host.player(event.player)?;
                let level = player.level(host)?;
                let has_tile = host.block_entity(level, event.pos).is_some();
                let sneaking = player.body(host)?.entity().is_shift_key_down(host)?;
                if has_tile || !sneaking {
                    Some(InteractionResult::Success)
                } else {
                    Some(InteractionResult::Pass)
                }
            }
            HostSide::Server(host) => {
                let player = host.player(event.player)?;
                let level = player.level(host)?;
                let tile = host.block_entity(level, event.pos);
                let sneaking = player.body(host)?.entity().is_shift_key_down(host)?;
                if tile.is_none() && sneaking {
                    return Some(InteractionResult::Pass);
                }
                if clicked_hand(host, player, event.hand, event.stack).is_none() {
                    return Some(InteractionResult::Fail);
                }

                let block_state = level.block_state(host, event.pos);
                let block_scan = match block_state.and_then(|state| state.block().id(host)) {
                    Some(block_id) => {
                        tags_of_members(host, DictionaryTagType::Block.registry_id(), &[block_id])
                    }
                    None => TagScan::Resolved(Vec::new()),
                };

                let fluid_state = block_state
                    .and_then(|state| state.fluid_state(&host.block_states()))
                    .or_else(|| level.fluid_state(host, event.pos));
                let fluid_scan = match fluid_state.and_then(|state| state.fluid.id(host)) {
                    Some(fluid_id) if fluid_id != "minecraft:empty" => {
                        tags_of_members(host, DictionaryTagType::Fluid.registry_id(), &[fluid_id])
                    }
                    _ => TagScan::Resolved(Vec::new()),
                };

                let tile_scan = match tile.and_then(|be| be.kind(host)) {
                    Some(kind) => tags_of_block_entity_types(host, &[kind]),
                    None => TagScan::Resolved(Vec::new()),
                };

                let mut sent_any = false;
                let mut unavailable_any = false;
                for (header, scan) in [
                    (MekanismLang::DictionaryBlockTagsFound, block_scan),
                    (MekanismLang::DictionaryFluidTagsFound, fluid_scan),
                    (MekanismLang::DictionaryBlockEntityTypeTagsFound, tile_scan),
                ] {
                    match send_tags_to_player(host, player, header, scan) {
                        TagDelivery::Sent => sent_any = true,
                        TagDelivery::Empty => {}
                        TagDelivery::Unavailable => unavailable_any = true,
                    }
                }
                if !sent_any && !unavailable_any {
                    tell(
                        host,
                        player,
                        log_format(MekanismLang::DictionaryNoKey.into()),
                    );
                }
                Some(InteractionResult::Success)
            }
        }
    }

    /// Sneak-use opens `mekanism:dictionary`; non-sneak use raycasts fluids (`ItemDictionary.use`,
    /// `ItemDictionary.java:82-100`).
    fn use_item(
        &self,
        side: HostSide<'_>,
        event: &mut UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        match side {
            HostSide::Client(host) => {
                let player = host.player(event.player)?;
                let sneaking = player.body(host)?.entity().is_shift_key_down(host)?;
                if sneaking {
                    Some(InteractionResult::SuccessServer)
                } else {
                    // `EntityRef::pick` is server-only on Sunrise `next` (see `docs/gaps/port-p26.md`).
                    Some(InteractionResult::Pass)
                }
            }
            HostSide::Server(host) => {
                let player = host.player(event.player)?;
                if clicked_hand(host, player, event.hand, event.stack).is_none() {
                    return Some(InteractionResult::Fail);
                }
                let entity = player.body(host)?.entity();
                let sneaking = entity.is_shift_key_down(host)?;
                if sneaking {
                    return Some(open_dictionary(host, player, event.hand, event.stack));
                }

                let reach = block_interaction_reach(host, entity);
                let Some(hit) = entity.pick(host, reach, true) else {
                    return Some(InteractionResult::Pass);
                };
                if hit.miss {
                    return Some(InteractionResult::Pass);
                }
                let level = player.level(host)?;
                let Some(fluid_state) = level.fluid_state(host, hit.block) else {
                    return Some(InteractionResult::Pass);
                };
                let Some(fluid_id) = fluid_state.fluid.id(host) else {
                    return Some(InteractionResult::Pass);
                };
                if fluid_id == "minecraft:empty" {
                    return Some(InteractionResult::Pass);
                }
                let scan =
                    tags_of_members(host, DictionaryTagType::Fluid.registry_id(), &[fluid_id]);
                send_tags_or_empty_to_player(
                    host,
                    player,
                    MekanismLang::DictionaryFluidTagsFound,
                    scan,
                );
                Some(InteractionResult::SuccessServer)
            }
        }
    }

    /// Inspects a clicked living mob's entity-type tags (`ItemDictionary.interactLivingEntity`,
    /// `ItemDictionary.java:70-79`).
    fn item_interact_mob(
        &self,
        side: HostSide<'_>,
        event: &mut ItemInteractMobEvent<'_>,
    ) -> Option<InteractionResult> {
        let (reader, player): (&dyn Host, PlayerRef) = match &side {
            HostSide::Client(host) => (&**host, host.local_player()?),
            HostSide::Server(host) => (&**host, host.players().acting_player()?),
        };
        if player.body(reader)?.entity().is_shift_key_down(reader)? {
            return Some(InteractionResult::Pass);
        }
        let HostSide::Server(host) = side else {
            return Some(InteractionResult::Success);
        };
        if clicked_hand(host, player, event.hand, event.stack).is_none() {
            return Some(InteractionResult::Fail);
        }
        let scan = tags_of_members(
            host,
            DictionaryTagType::EntityType.registry_id(),
            &[event.kind],
        );
        send_tags_or_empty_to_player(
            host,
            player,
            MekanismLang::DictionaryEntityTypeTagsFound,
            scan,
        );
        Some(InteractionResult::Success)
    }
}

/// Server-side menu opener for `mekanism:seismic_reader` (`ItemSeismicReader.java:29-41`).
///
/// Chains behind P16's `crate::items::SeismicReader` Part, which rejects unvibrated chunks and
/// yields `None` when the player's chunk has an active Seismic Vibrator.
#[derive(Clone, Copy, Debug, Default)]
pub struct SeismicReaderMenuPart;

#[mod_api::sunrise_part]
impl ItemPart for SeismicReaderMenuPart {
    fn use_item(
        &self,
        side: HostSide<'_>,
        event: &mut UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let HostSide::Server(host) = side else {
            return Some(InteractionResult::SuccessServer);
        };
        let player = host.player(event.player)?;
        if clicked_hand(host, player, event.hand, event.stack).is_none() {
            return Some(InteractionResult::Fail);
        }
        let level = player.level(host)?;
        let pos = player.body(host)?.entity().block_position(host)?;
        if !is_chunk_vibrated(level, pos) {
            tell(
                host,
                player,
                log_format_colored(EnumColor::Red, MekanismLang::NoVibrations.into()),
            );
            return Some(InteractionResult::SuccessServer);
        }

        // `crate::items::SeismicReader` already fired `mekanism:view_vibrations` (`ItemSeismicReader.java:36-38`)
        // before yielding `None` to this chained menu-opener Part.
        Some(open_seismic_reader(
            host,
            player,
            level,
            pos,
            event.hand,
            event.stack,
        ))
    }
}

/// Whether `level` and chunk `(pos[0] >> 4, pos[2] >> 4)` currently contain an active Seismic
/// Vibrator (`WorldUtils.isChunkVibrated`, `WorldUtils.java:624-632`).
pub fn is_chunk_vibrated(level: LevelRef, pos: [i32; 3]) -> bool {
    let chunk_x = pos[0] >> 4;
    let chunk_z = pos[2] >> 4;
    mekanism_utility_machines::vibrator::active_vibrators()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|tile| {
            tile.level == level && tile.pos[0] >> 4 == chunk_x && tile.pos[2] >> 4 == chunk_z
        })
}

fn open_dictionary(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    hand: Hand,
    stack: &ItemStack,
) -> InteractionResult {
    let Some(menu) = mekanism_registration::menu::menu_key(host, ids::DICTIONARY) else {
        log::error!(
            "{} dictionary menu '{}' is not registered",
            crate::LOG_TAG,
            ids::DICTIONARY
        );
        return InteractionResult::Fail;
    };
    let title = match host.hover_name(stack) {
        Ok(title) => title,
        Err(error) => {
            log::error!("{} dictionary hover name failed: {error:?}", crate::LOG_TAG);
            return InteractionResult::Fail;
        }
    };
    let mut request = ModMenuOpen::new(menu, title);
    request.opening_hand = Some(hand);
    request.extra = ContainerTarget::Item { hand }.to_bytes();
    match player.open_mod_menu(host, request) {
        Ok(Some(_)) => InteractionResult::SuccessServer,
        Ok(None) => {
            log::warn!(
                "{} dictionary menu open was cancelled for hand {hand:?}",
                crate::LOG_TAG
            );
            InteractionResult::Fail
        }
        Err(error) => {
            log::error!("{} dictionary menu open refused: {error:?}", crate::LOG_TAG);
            InteractionResult::Fail
        }
    }
}

fn open_seismic_reader(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    pos: [i32; 3],
    hand: Hand,
    stack: &ItemStack,
) -> InteractionResult {
    let Some(menu) = mekanism_registration::menu::menu_key(host, ids::SEISMIC_READER) else {
        log::error!(
            "{} seismic reader menu '{}' is not registered",
            crate::LOG_TAG,
            ids::SEISMIC_READER
        );
        return InteractionResult::Fail;
    };
    let title = match host.hover_name(stack) {
        Ok(title) => title,
        Err(error) => {
            log::error!(
                "{} seismic reader hover name failed: {error:?}",
                crate::LOG_TAG
            );
            return InteractionResult::Fail;
        }
    };

    let mut extra = ContainerTarget::Item { hand }.to_bytes();
    match SeismicColumn::scan_level(host, level, pos, Some(player)) {
        Ok(column) => {
            let encoded = column.encode();
            if extra.len() + encoded.len() <= MAX_MENU_EXTRA_BYTES {
                extra.extend_from_slice(&encoded);
            } else {
                log::warn!(
                    "{} seismic column payload ({} bytes) exceeded {MAX_MENU_EXTRA_BYTES}-byte opening extra cap; deferring to client level scan",
                    crate::LOG_TAG,
                    encoded.len()
                );
            }
        }
        Err(error) => {
            log::warn!(
                "{} seismic column server scan failed at {pos:?}: {error:?}",
                crate::LOG_TAG
            );
        }
    }

    let mut request = ModMenuOpen::new(menu, title);
    request.opening_hand = Some(hand);
    request.pos = Some(pos);
    request.extra = extra;
    match player.open_mod_menu(host, request) {
        Ok(Some(_)) => InteractionResult::SuccessServer,
        Ok(None) => {
            log::warn!(
                "{} seismic reader menu open was cancelled for hand {hand:?}",
                crate::LOG_TAG
            );
            InteractionResult::Fail
        }
        Err(error) => {
            log::error!(
                "{} seismic reader menu open refused: {error:?}",
                crate::LOG_TAG
            );
            InteractionResult::Fail
        }
    }
}

fn block_interaction_reach(host: &dyn ServerHost, entity: mod_api::EntityRef) -> f64 {
    match host
        .living(entity)
        .and_then(|living| living.attribute_value(host, "minecraft:block_interaction_range"))
    {
        Some(value) if value.is_finite() && value >= 0.0 => value,
        _ => DEFAULT_BLOCK_INTERACTION_RANGE,
    }
}

enum TagDelivery {
    Sent,
    Empty,
    Unavailable,
}

fn send_tags_or_empty_to_player(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    header: MekanismLang,
    scan: TagScan,
) {
    if matches!(
        send_tags_to_player(host, player, header, scan),
        TagDelivery::Empty
    ) {
        tell(
            host,
            player,
            log_format(MekanismLang::DictionaryNoKey.into()),
        );
    }
}

fn send_tags_to_player(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    header: MekanismLang,
    scan: TagScan,
) -> TagDelivery {
    match scan {
        TagScan::Resolved(tags) if !tags.is_empty() => {
            tell(host, player, log_format(header.into()));
            for tag in tags {
                let line = MekanismLang::DictionaryKey
                    .translate_colored_args(EnumColor::DarkGreen, &[TextArg::from(tag.as_str())]);
                tell(host, player, line);
            }
            TagDelivery::Sent
        }
        TagScan::Resolved(_) => TagDelivery::Empty,
        TagScan::Unavailable { registry } => {
            log::warn!(
                "{} dictionary tag enumeration unavailable for registry '{registry}' (B10)",
                crate::LOG_TAG
            );
            TagDelivery::Unavailable
        }
    }
}

fn tell(host: &mut dyn ServerHost, player: PlayerRef, line: Text) {
    match player.tell(host, line) {
        Ok(true) => {}
        Ok(false) => log::warn!("{} reader message player unavailable", crate::LOG_TAG),
        Err(error) => log::warn!("{} reader message refused: {error:?}", crate::LOG_TAG),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::chemical::{ChemicalResource, ids as chem_ids};
    use mekanism_api::resource::LargeResourceStack;
    use mekanism_components::AttachedResources;
    use mekanism_test_host::TestHost;
    use mekanism_tile::interfaces::TilePos;
    use mekanism_utility_machines::vibrator::active_vibrators;
    use mod_api::prelude::{BlockEntitiesHost, BlockStatesHost, ItemsHost, PlayersHost};
    use mod_api::{
        BlockState, ClipHit, Compound, FluidIdentity, FluidResource, FluidStack, LoadedMods,
        LoopContext, LoopSide, MenuOpeningItem, MenuScreenOpen, ModEntry, testing,
    };

    struct ServerLoop;

    impl LoopContext for ServerLoop {
        fn side(&self) -> LoopSide {
            LoopSide::Server
        }
        fn is_in_tag(
            &self,
            _: mod_api::ItemKey,
            _: mod_api::TagKey<mod_api::ItemKey>,
        ) -> Option<bool> {
            None
        }
        fn items_in_tag(
            &self,
            _: mod_api::TagKey<mod_api::ItemKey>,
        ) -> Option<&[mod_api::ItemKey]> {
            None
        }
        fn mod_recipe_property_contains(&self, _: &str, _: mod_api::ItemKey) -> bool {
            false
        }
        fn registry(&self, _: &str) -> Option<&[String]> {
            None
        }
        fn setting(&self, _: &str, _: &str) -> Option<&str> {
            None
        }
        fn mods(&self) -> &LoadedMods {
            unreachable!("no mod inventory read in menu_still_valid")
        }
    }

    fn mekanism_entries() -> Vec<ModEntry> {
        vec![ModEntry::new(crate::MODID, Box::new(crate::Mekanism))]
    }

    fn id(raw: &str) -> Identifier {
        Identifier::parse(raw).expect("valid test identifier")
    }

    fn block_state_of(name: &str) -> BlockState {
        let key = mod_api::CodecContext::empty()
            .block_key(name)
            .expect("resolved block key");
        mod_api::__private::block_state_from_ordinal(key, 0)
    }

    struct MekanismKeys {
        blocks: Vec<String>,
        fluids: Vec<String>,
        items: Vec<String>,
    }

    fn resolve_blocks(keys: &MekanismKeys, extra: &[&str]) {
        let mut all: BTreeSet<&str> = keys.blocks.iter().map(String::as_str).collect();
        all.extend(extra.iter().copied());
        let list: Vec<&str> = all.into_iter().collect();
        mekanism_test_host::resolve_block_keys(&list);
    }

    fn resolve_block_entities(keys: &MekanismKeys) {
        let mut all: BTreeSet<&str> = keys.blocks.iter().map(String::as_str).collect();
        all.insert("mekanism:enrichment_chamber");
        all.insert("mekanism:chargepad");
        mod_api::__private::resolve_block_entity_types(all, |_| Some(()))
            .expect("resolve Mekanism block entity types");
    }

    fn insert_registry_tag(host: &mut TestHost, registry: &str, tag: &str, members: &[&str]) {
        host.registry_tags
            .entry(registry.to_owned())
            .or_default()
            .insert(tag.to_owned(), members.iter().map(|m| id(m)).collect());
    }

    fn mark_registry_available(host: &mut TestHost, registry: &str) {
        host.registry_tags.entry(registry.to_owned()).or_default();
    }

    fn put_player_hand(host: &mut TestHost, uuid: u128, hand: Hand, stack: ItemStack) {
        let slot = match hand {
            Hand::Main => 0,
            Hand::Off => -106,
        };
        let player = host.fake.players.get_mut(uuid).expect("player joined");
        if hand == Hand::Main {
            player.selected_slot = 0;
        }
        player.slots.insert(slot, stack);
    }

    fn with_full_mekanism(body: impl FnOnce(&MekanismKeys)) {
        let recorded =
            testing::run_parts(&mekanism_entries()).expect("Mekanism records all requested keys");
        let keys = MekanismKeys {
            blocks: recorded
                .block_keys()
                .into_iter()
                .map(str::to_owned)
                .collect(),
            fluids: recorded
                .fluid_keys()
                .into_iter()
                .map(str::to_owned)
                .collect(),
            items: recorded
                .item_keys()
                .into_iter()
                .map(str::to_owned)
                .collect(),
        };
        testing::with_mods(mekanism_entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&mekanism_entries())
                .expect("Mekanism installs all parts and menu screen factories");
            body(&keys);
        });
    }

    fn setup_host_with_menus(
        keys: &MekanismKeys,
    ) -> (TestHost, mod_api::MenuKey, mod_api::MenuKey) {
        let mut host = TestHost::default();
        let mut item_ids: BTreeSet<String> = crate::test_items::TEST_ITEMS
            .iter()
            .map(|raw| (*raw).to_owned())
            .collect();
        item_ids.extend(crate::items::all().into_iter().map(|item| item.id));
        item_ids.extend(
            mekanism_blocks::content::blocktype::types::all()
                .map(|block_type| block_type.id().to_owned()),
        );
        item_ids.extend(
            crate::standalone::STANDALONE_BLOCKS
                .iter()
                .filter_map(|id| crate::standalone::block_type(id))
                .map(|block_type| block_type.id().to_owned()),
        );
        item_ids.insert(crate::entangloporter::BLOCK.id().to_owned());
        item_ids.insert(mekanism_robit::ROBIT_ENTITY_ID.to_owned());
        item_ids.insert(mekanism_tools_gear::FreeRunners::ARMORED.id().to_owned());
        item_ids.extend(keys.items.iter().cloned());
        host.fake
            .registries
            .resolve_items(item_ids.iter().map(|raw| id(raw)))
            .expect("resolve Mekanism and test items");
        let dict_menu = host
            .fake
            .registries
            .menu_type(ids::DICTIONARY, 0)
            .expect("register dictionary menu type");
        let seismic_menu = host
            .fake
            .registries
            .menu_type(ids::SEISMIC_READER, 0)
            .expect("register seismic_reader menu type");
        let mut all_fluids: BTreeSet<&str> = [
            "minecraft:empty",
            "minecraft:water",
            "minecraft:lava",
            "mekanism:nutritional_paste",
        ]
        .into_iter()
        .collect();
        all_fluids.extend(keys.fluids.iter().map(String::as_str));
        host.fake
            .registries
            .resolve_fluids(all_fluids)
            .expect("resolve fluids");
        (host, dict_menu, seismic_menu)
    }

    #[test]
    fn mekanism_registration_binds_dictionary_and_seismic_reader_menus_and_screens() {
        with_full_mekanism(|keys| {
            assert!(mod_api::__private::has_menu_screen_factory(ids::DICTIONARY));
            assert!(mod_api::__private::has_menu_screen_factory(
                ids::SEISMIC_READER
            ));

            let (mut host, dict_menu, seismic_menu) = setup_host_with_menus(keys);
            host.fake.join(11, 101);
            let player = host.fake.player(11).unwrap();
            let dict_stack = ItemStack::of(host.fake.item_key(&id(DICTIONARY_ITEM_ID)).unwrap());
            let seismic_stack =
                ItemStack::of(host.fake.item_key(&id(SEISMIC_READER_ITEM_ID)).unwrap());
            put_player_hand(&mut host, 11, Hand::Main, dict_stack.clone());
            put_player_hand(&mut host, 11, Hand::Off, seismic_stack.clone());
            host.sneaking
                .insert(player.body(&host).unwrap().entity(), true);

            // Sneak-use Dictionary in Main hand opens `mekanism:dictionary`.
            let mut result = None;
            mod_api::dispatch_use_item(
                HostSide::Server(&mut host),
                mod_api::__private::UseItemCall {
                    stack: &dict_stack,
                    hand: Hand::Main,
                    player: 11,
                    player_entity_id: 101,
                    result: &mut result,
                },
            );
            assert_eq!(result, Some(InteractionResult::SuccessServer));
            let opened = host
                .fake
                .menus
                .for_player(player)
                .expect("dictionary menu opened")
                .clone();
            assert_eq!(opened.kind, dict_menu);
            assert_eq!(opened.hand, Some(Hand::Main));
            assert_eq!(
                ContainerTarget::read(&opened.extra),
                Ok((ContainerTarget::Item { hand: Hand::Main }, 2))
            );

            // HeldMenuPart invalidates when the opening hand stack is replaced (`DictionaryContainer.java:22`).
            let mut valid = true;
            mod_api::dispatch_menu_still_valid(
                &ServerLoop,
                player.uuid(),
                ids::DICTIONARY,
                None,
                [0.0, 1.62, 0.0],
                Some(MenuOpeningItem::new(Hand::Main, true)),
                &mut valid,
            );
            assert!(valid);
            let mut replaced_valid = true;
            mod_api::dispatch_menu_still_valid(
                &ServerLoop,
                player.uuid(),
                ids::DICTIONARY,
                None,
                [0.0, 1.62, 0.0],
                Some(MenuOpeningItem::new(Hand::Main, false)),
                &mut replaced_valid,
            );
            assert!(!replaced_valid);

            // Replacing the hand stack before a delayed use_item is refused without reopening.
            let stick = ItemStack::of(host.fake.item_key(&id("minecraft:stick")).unwrap());
            put_player_hand(&mut host, 11, Hand::Main, stick);
            let mut stale_result = None;
            mod_api::dispatch_use_item(
                HostSide::Server(&mut host),
                mod_api::__private::UseItemCall {
                    stack: &dict_stack,
                    hand: Hand::Main,
                    player: 11,
                    player_entity_id: 101,
                    result: &mut stale_result,
                },
            );
            assert_eq!(stale_result, Some(InteractionResult::Fail));

            // Client screen factory builds the 176x171 Dictionary screen with [8, 89] inventory.
            let (owner, created) = mod_api::__private::create_menu_screen(
                &host,
                MenuScreenOpen {
                    window: 1,
                    menu: ids::DICTIONARY,
                    block: None,
                    pos: None,
                    title: Some(&opened.title),
                    backing_slots: 0,
                    player_slots: 36,
                    declared_player_slots: 0,
                    data_slots: 0,
                    extra: &opened.extra,
                },
            )
            .expect("dictionary screen factory registered");
            assert_eq!(owner, crate::MODID);
            let dict_screen = created
                .expect("dictionary screen factory did not panic")
                .expect("dictionary screen factory accepted opening");
            assert_eq!(dict_screen.layout().width, 176.0);
            assert_eq!(dict_screen.layout().height, 171.0);
            assert_eq!(dict_screen.layout().inventory_x, 8.0);
            assert_eq!(dict_screen.layout().inventory_y, 89.0);
            assert!(dict_screen.layout().slots.is_empty());

            // Seismic Reader also validates via HeldMenuPart and dispatches its 150x182 screen.
            let mut seismic_valid = true;
            mod_api::dispatch_menu_still_valid(
                &ServerLoop,
                player.uuid(),
                ids::SEISMIC_READER,
                None,
                [0.0, 1.62, 0.0],
                Some(MenuOpeningItem::new(Hand::Off, true)),
                &mut seismic_valid,
            );
            assert!(seismic_valid);
            let mut seismic_replaced = true;
            mod_api::dispatch_menu_still_valid(
                &ServerLoop,
                player.uuid(),
                ids::SEISMIC_READER,
                None,
                [0.0, 1.62, 0.0],
                Some(MenuOpeningItem::new(Hand::Off, false)),
                &mut seismic_replaced,
            );
            assert!(!seismic_replaced);
            assert_eq!(seismic_menu.id(&host).as_deref(), Some(ids::SEISMIC_READER));
        });
    }

    #[test]
    fn dictionary_world_and_entity_scans_report_tagged_untagged_and_b10_cleanly() {
        with_full_mekanism(|keys| {
            resolve_blocks(
                keys,
                &[
                    "minecraft:stone",
                    "minecraft:dirt",
                    "minecraft:oak_stairs",
                    "mekanism:enrichment_chamber",
                ],
            );
            resolve_block_entities(keys);

            let (mut host, _, _) = setup_host_with_menus(keys);
            let level = host.fake.level.level();
            host.fake.join(22, 202);
            let player = host.fake.player(22).unwrap();
            let dict_stack = ItemStack::of(host.fake.item_key(&id(DICTIONARY_ITEM_ID)).unwrap());
            put_player_hand(&mut host, 22, Hand::Off, dict_stack.clone());
            host.sneaking
                .insert(player.body(&host).unwrap().entity(), false);
            host.entity_positions
                .insert(player.body(&host).unwrap().entity(), [0.5, 64.0, 0.5]);
            host.living_can_use_portal
                .insert(player.body(&host).unwrap().entity(), true);

            // Waterlogged block + BE at [1, 64, 1].
            let chamber_state = block_state_of("mekanism:enrichment_chamber");
            host.block_states_at
                .insert((level, [1, 64, 1]), chamber_state);
            let water_key = host.fake.fluid_key("minecraft:water").unwrap();
            let water_state = mod_api::__private::fluid_state(water_key, 8, false, true);
            host.state_fluids.insert(chamber_state, water_state);
            host.fake
                .level
                .block_entity([1, 64, 1])
                .of_type("mekanism:enrichment_chamber");
            let be = host
                .block_entity(level, [1, 64, 1])
                .expect("block entity at [1, 64, 1]");
            let be_kind = be.kind(&host).expect("BE kind resolved");

            insert_registry_tag(
                &mut host,
                "minecraft:block",
                "minecraft:mineable/pickaxe",
                &["mekanism:enrichment_chamber", "minecraft:stone"],
            );
            insert_registry_tag(
                &mut host,
                "minecraft:fluid",
                "minecraft:water",
                &["minecraft:water"],
            );
            host.block_entity_type_tags
                .insert(be_kind, vec![id("mekanism:machines")]);

            // 1. Clicking tagged waterlogged BE prints all three sections (block, fluid, BE type).
            let mut result = None;
            mod_api::dispatch_use_on(
                HostSide::Server(&mut host),
                mod_api::__private::UseOnCall {
                    stack: &dict_stack,
                    pos: [1, 64, 1],
                    face: [0, 1, 0],
                    hit: mod_api::BlockHit::new([1.5, 65.0, 1.5], [0, 1, 0], false),
                    hand: Hand::Off,
                    player: 22,
                    player_entity_id: 202,
                    result: &mut result,
                },
            );
            assert_eq!(result, Some(InteractionResult::Success));
            let lines = host.chat_messages.remove(&player).expect("chat output");
            assert_eq!(lines.len(), 6, "3 headers + 3 tag lines: {lines:?}");

            // 2. Sneaking on a plain block without a tile passes (`ItemDictionary.java:48`).
            let dirt_state = block_state_of("minecraft:dirt");
            host.block_states_at.insert((level, [2, 64, 1]), dirt_state);
            host.sneaking
                .insert(player.body(&host).unwrap().entity(), true);
            let mut sneak_plain = None;
            mod_api::dispatch_use_on(
                HostSide::Server(&mut host),
                mod_api::__private::UseOnCall {
                    stack: &dict_stack,
                    pos: [2, 64, 1],
                    face: [0, 1, 0],
                    hit: mod_api::BlockHit::new([2.5, 65.0, 1.5], [0, 1, 0], false),
                    hand: Hand::Off,
                    player: 22,
                    player_entity_id: 202,
                    result: &mut sneak_plain,
                },
            );
            assert_eq!(sneak_plain, Some(InteractionResult::Pass));
            assert!(!host.chat_messages.contains_key(&player));

            // 3. Untagged block when registry IS available sends `DICTIONARY_NO_KEY`.
            host.sneaking
                .insert(player.body(&host).unwrap().entity(), false);
            let mut untagged = None;
            mod_api::dispatch_use_on(
                HostSide::Server(&mut host),
                mod_api::__private::UseOnCall {
                    stack: &dict_stack,
                    pos: [2, 64, 1],
                    face: [0, 1, 0],
                    hit: mod_api::BlockHit::new([2.5, 65.0, 1.5], [0, 1, 0], false),
                    hand: Hand::Off,
                    player: 22,
                    player_entity_id: 202,
                    result: &mut untagged,
                },
            );
            assert_eq!(untagged, Some(InteractionResult::Success));
            let no_key_lines = host.chat_messages.remove(&player).expect("no-key line");
            assert_eq!(
                no_key_lines,
                vec![log_format(MekanismLang::DictionaryNoKey.into())]
            );

            // 4. Non-sneak `use_item` raycasts fluid (`ItemDictionary.java:89-98`).
            host.fluid_states_at
                .insert((level, [4, 64, 1]), water_state);
            host.entity_picks.insert(
                player.body(&host).unwrap().entity(),
                ClipHit {
                    miss: false,
                    block: [4, 64, 1],
                    face: mod_api::BlockFace::Up,
                    location: [4.5, 65.0, 1.5],
                    inside: false,
                    world_border: false,
                },
            );
            let mut fluid_pick = None;
            mod_api::dispatch_use_item(
                HostSide::Server(&mut host),
                mod_api::__private::UseItemCall {
                    stack: &dict_stack,
                    hand: Hand::Off,
                    player: 22,
                    player_entity_id: 202,
                    result: &mut fluid_pick,
                },
            );
            assert_eq!(fluid_pick, Some(InteractionResult::SuccessServer));
            let fluid_lines = host.chat_messages.remove(&player).expect("fluid tag lines");
            assert_eq!(fluid_lines.len(), 2);
            assert_eq!(
                fluid_lines[0],
                log_format(MekanismLang::DictionaryFluidTagsFound.into())
            );
            assert_eq!(
                fluid_lines[1],
                MekanismLang::DictionaryKey.translate_colored_args(
                    EnumColor::DarkGreen,
                    &[TextArg::from("minecraft:water")]
                )
            );

            // 5. `item_interact_mob` inspects living mobs (`ItemDictionary.java:70-79`).
            host.fake.level.entity(303, "minecraft:pig");
            host.fake.players.acting = Some(22);
            insert_registry_tag(
                &mut host,
                "minecraft:entity_type",
                "minecraft:fall_damage_immune",
                &["minecraft:pig"],
            );
            let mut interact_res = None;
            mod_api::dispatch_item_interact_mob(
                HostSide::Server(&mut host),
                Hand::Off,
                303,
                "minecraft:pig",
                &dict_stack,
                &mut interact_res,
            );
            assert_eq!(interact_res, Some(InteractionResult::Success));
            let entity_lines = host
                .chat_messages
                .remove(&player)
                .expect("entity tag lines");
            assert_eq!(entity_lines.len(), 2);
            assert_eq!(
                entity_lines[0],
                log_format(MekanismLang::DictionaryEntityTypeTagsFound.into())
            );
            assert_eq!(
                entity_lines[1],
                MekanismLang::DictionaryKey.translate_colored_args(
                    EnumColor::DarkGreen,
                    &[TextArg::from("minecraft:fall_damage_immune")]
                )
            );

            // 6. B10: when entity_type tag registry is unavailable, never emit false `DICTIONARY_NO_KEY`.
            host.registry_tags.remove("minecraft:entity_type");
            let mut b10_res = None;
            mod_api::dispatch_item_interact_mob(
                HostSide::Server(&mut host),
                Hand::Off,
                303,
                "minecraft:pig",
                &dict_stack,
                &mut b10_res,
            );
            assert_eq!(b10_res, Some(InteractionResult::Success));
            assert!(
                !host.chat_messages.contains_key(&player),
                "unavailable registry must not fabricate DICTIONARY_NO_KEY"
            );
        });
    }

    #[test]
    fn host_dictionary_resolver_inspects_known_tagged_untagged_and_b10_targets() {
        with_full_mekanism(|keys| {
            resolve_blocks(keys, &["minecraft:iron_ore", "mekanism:enrichment_chamber"]);
            resolve_block_entities(keys);

            let (mut host, _, _) = setup_host_with_menus(keys);
            let resolver = HostDictionaryResolver;

            // Seed authoritative registries that Sunrise supports; leave `minecraft:attribute` and
            // `minecraft:mob_effect` absent to mirror Sunrise `next` (B10).
            insert_registry_tag(
                &mut host,
                "minecraft:block",
                "c:ores/iron",
                &["minecraft:iron_ore"],
            );
            insert_registry_tag(
                &mut host,
                "minecraft:enchantment",
                "minecraft:non_treasure",
                &["minecraft:sharpness"],
            );
            insert_registry_tag(
                &mut host,
                "minecraft:potion",
                "mekanism:test_potions",
                &["minecraft:healing"],
            );
            insert_registry_tag(
                &mut host,
                "minecraft:fluid",
                "c:nutritional_paste",
                &["mekanism:nutritional_paste"],
            );
            insert_registry_tag(
                &mut host,
                "mekanism:chemical",
                "c:hydrogen",
                &[chem_ids::HYDROGEN],
            );
            mark_registry_available(&mut host, "minecraft:item");

            // 1. Tagged BlockItem (`minecraft:iron_ore`) with enchantment, potion, and attribute components.
            let ore_item = host.fake.item_key(&id("minecraft:iron_ore")).unwrap();
            let ore_block = mod_api::CodecContext::empty()
                .block_key("minecraft:iron_ore")
                .unwrap();
            host.item_blocks.insert(ore_item, ore_block);
            host.item_tags
                .insert(ore_item, vec![id("c:ores"), id("c:ores/iron")]);

            let mut ore_stack = ItemStack::of(ore_item);
            let mut patch = Compound::new();
            let mut ench = Compound::new();
            ench.insert(JavaString::from("minecraft:sharpness"), Tag::Int(5));
            patch.insert(
                JavaString::from("minecraft:enchantments"),
                Tag::Compound(ench),
            );
            let mut potion = Compound::new();
            potion.insert(
                JavaString::from("potion"),
                Tag::String(JavaString::from("minecraft:healing")),
            );
            patch.insert(
                JavaString::from("minecraft:potion_contents"),
                Tag::Compound(potion),
            );
            let mut modifier = Compound::new();
            modifier.insert(
                JavaString::from("type"),
                Tag::String(JavaString::from("minecraft:attack_damage")),
            );
            patch.insert(
                JavaString::from("minecraft:attribute_modifiers"),
                Tag::List(vec![Tag::Compound(modifier)]),
            );
            ore_stack.set_components(patch).expect("valid patch");

            let inspection = resolver.inspect(&host, &TargetStack::Item(ore_stack));
            assert_eq!(
                inspection.scan(DictionaryTagType::Item),
                Some(&TagScan::Resolved(vec![
                    "c:ores".into(),
                    "c:ores/iron".into(),
                ]))
            );
            assert_eq!(
                inspection.scan(DictionaryTagType::Block),
                Some(&TagScan::Resolved(vec!["c:ores/iron".into()]))
            );
            assert_eq!(
                inspection.scan(DictionaryTagType::Enchantment),
                Some(&TagScan::Resolved(vec!["minecraft:non_treasure".into()]))
            );
            assert_eq!(
                inspection.scan(DictionaryTagType::Potion),
                Some(&TagScan::Resolved(vec!["mekanism:test_potions".into()]))
            );
            // B10: attribute & mob_effect registries are absent -> cleanly Unavailable, never fabricated.
            assert_eq!(
                inspection.scan(DictionaryTagType::Attribute),
                Some(&TagScan::Unavailable {
                    registry: "minecraft:attribute",
                })
            );
            assert_eq!(
                inspection.scan(DictionaryTagType::MobEffect),
                Some(&TagScan::Unavailable {
                    registry: "minecraft:mob_effect",
                })
            );

            // 2. Untagged plain item (`minecraft:stick`) resolves cleanly to empty `Resolved([])`.
            let stick_item = host.fake.item_key(&id("minecraft:stick")).unwrap();
            let stick_inspection =
                resolver.inspect(&host, &TargetStack::Item(ItemStack::of(stick_item)));
            assert_eq!(
                stick_inspection.supported_types(),
                vec![DictionaryTagType::Item]
            );
            assert_eq!(
                stick_inspection.scan(DictionaryTagType::Item),
                Some(&TagScan::Resolved(Vec::new()))
            );

            // 3. Bucket fluid (`mekanism:nutritional_paste_bucket`) & Mekanism gauge dropper
            //    (`mekanism:fluids` + `mekanism:chemicals`).
            let paste_fluid = host.fake.fluid_key("mekanism:nutritional_paste").unwrap();
            let bucket_item = host
                .fake
                .item_key(&id("mekanism:nutritional_paste_bucket"))
                .unwrap();
            host.bucket_fluids.insert(bucket_item, paste_fluid);
            let bucket_inspection =
                resolver.inspect(&host, &TargetStack::Item(ItemStack::of(bucket_item)));
            assert_eq!(
                bucket_inspection.scan(DictionaryTagType::Fluid),
                Some(&TagScan::Resolved(vec!["c:nutritional_paste".into()]))
            );

            let dropper_item = host
                .fake
                .item_key(&id(crate::items::GAUGE_DROPPER))
                .unwrap();
            let mut dropper = ItemStack::of(dropper_item);
            let paste_resource = FluidResource::of(&FluidStack {
                fluid: FluidIdentity::of_name("mekanism:nutritional_paste").unwrap(),
                amount: 1,
                components: None,
            });
            let attached_fluids = AttachedResources::new(vec![
                LargeResourceStack::of(paste_resource, 1_000).unwrap(),
            ]);
            let attached_chems = AttachedResources::new(vec![
                LargeResourceStack::of(ChemicalResource::parse(chem_ids::HYDROGEN).unwrap(), 500)
                    .unwrap(),
            ]);
            let mut dropper_patch = Compound::new();
            dropper_patch.insert(
                JavaString::from("mekanism:fluids"),
                descriptors::ATTACHED_FLUIDS
                    .encode(&host, &attached_fluids)
                    .expect("encode fluids"),
            );
            dropper_patch.insert(
                JavaString::from("mekanism:chemicals"),
                descriptors::ATTACHED_CHEMICALS.encode(attached_chems),
            );
            dropper
                .set_components(dropper_patch)
                .expect("set dropper components");

            let dropper_inspection = resolver.inspect(&host, &TargetStack::Item(dropper));
            assert_eq!(
                dropper_inspection.scan(DictionaryTagType::Fluid),
                Some(&TagScan::Resolved(vec!["c:nutritional_paste".into()]))
            );
            assert_eq!(
                dropper_inspection.scan(DictionaryTagType::Chemical),
                Some(&TagScan::Resolved(vec!["c:hydrogen".into()]))
            );
        });
    }

    #[test]
    fn seismic_reader_requires_active_vibrator_triggers_advancement_scans_column_and_opens_screen()
    {
        with_full_mekanism(|keys| {
            resolve_blocks(
                keys,
                &[
                    "minecraft:stone",
                    "minecraft:dirt",
                    "minecraft:cave_air",
                    "minecraft:water",
                    "minecraft:iron_ore",
                ],
            );
            let (mut host, _, seismic_menu) = setup_host_with_menus(keys);
            let level = host.fake.level.level();
            host.level_heights.insert(level, (0, 64));

            host.fake.join(33, 303);
            let player = host.fake.player(33).unwrap();
            let seismic_stack =
                ItemStack::of(host.fake.item_key(&id(SEISMIC_READER_ITEM_ID)).unwrap());
            put_player_hand(&mut host, 33, Hand::Main, seismic_stack.clone());
            host.entity_positions
                .insert(player.body(&host).unwrap().entity(), [16.5, 4.0, 32.5]);

            // Populate real level column at x=16, z=32 from y=0..=4:
            // y=0: stone, y=1: dirt, y=2: cave_air (-> air), y=3: water (fluid), y=4: waterlogged iron_ore
            let stone = block_state_of("minecraft:stone");
            let dirt = block_state_of("minecraft:dirt");
            let cave_air = block_state_of("minecraft:cave_air");
            let water_block = block_state_of("minecraft:water");
            let ore = block_state_of("minecraft:iron_ore");
            for (block_state, item_name) in [
                (stone, "minecraft:stone"),
                (dirt, "minecraft:dirt"),
                (ore, "minecraft:iron_ore"),
            ] {
                let item_key = host.fake.item_key(&id(item_name)).unwrap();
                host.block_items.insert(block_state.block(), item_key);
            }
            let water_key = host.fake.fluid_key("minecraft:water").unwrap();
            let water_state = mod_api::__private::fluid_state(water_key, 8, false, true);
            host.state_fluids.insert(water_block, water_state);
            host.state_fluids.insert(ore, water_state);

            host.block_states_at.insert((level, [16, 0, 32]), stone);
            host.block_states_at.insert((level, [16, 1, 32]), dirt);
            host.block_states_at.insert((level, [16, 2, 32]), cave_air);
            host.block_states_at
                .insert((level, [16, 3, 32]), water_block);
            host.block_states_at.insert((level, [16, 4, 32]), ore);

            // Ensure no stale vibrator exists in the player's chunk [1, 2].
            let far_vibrator = TilePos {
                level,
                pos: [0, 64, 0],
            };
            let local_vibrator = TilePos {
                level,
                pos: [20, 10, 35], // same chunk (1, 2) as player at (16, 32)
            };
            {
                let mut vibrators = active_vibrators().lock().unwrap_or_else(|e| e.into_inner());
                vibrators.remove(&local_vibrator);
                vibrators.insert(far_vibrator);
            }

            // 1. With only a vibrator in another chunk, reader reports `NO_VIBRATIONS` and opens nothing.
            let mut unvibrated = None;
            mod_api::dispatch_use_item(
                HostSide::Server(&mut host),
                mod_api::__private::UseItemCall {
                    stack: &seismic_stack,
                    hand: Hand::Main,
                    player: 33,
                    player_entity_id: 303,
                    result: &mut unvibrated,
                },
            );
            assert_eq!(unvibrated, Some(InteractionResult::SuccessServer));
            assert!(host.fake.menus.for_player(player).is_none());
            assert!(host.triggered_criteria.is_empty());
            assert_eq!(
                host.chat_messages.remove(&player),
                Some(vec![log_format_colored(
                    EnumColor::Red,
                    MekanismLang::NoVibrations.into()
                )])
            );

            // 2. Activating a vibrator in the player's chunk triggers `mekanism:view_vibrations`,
            //    scans the real level column, and opens `mekanism:seismic_reader`.
            active_vibrators()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(local_vibrator);
            let mut opened_result = None;
            mod_api::dispatch_use_item(
                HostSide::Server(&mut host),
                mod_api::__private::UseItemCall {
                    stack: &seismic_stack,
                    hand: Hand::Main,
                    player: 33,
                    player_entity_id: 303,
                    result: &mut opened_result,
                },
            );
            // Clean up shared vibrator set immediately.
            {
                let mut vibrators = active_vibrators().lock().unwrap_or_else(|e| e.into_inner());
                vibrators.remove(&local_vibrator);
                vibrators.remove(&far_vibrator);
            }

            assert_eq!(opened_result, Some(InteractionResult::SuccessServer));
            assert_eq!(
                host.triggered_criteria,
                vec![(player.uuid(), Trigger::ViewVibrations.identifier())]
            );
            let opened = host
                .fake
                .menus
                .for_player(player)
                .expect("seismic reader menu opened")
                .clone();
            assert_eq!(opened.kind, seismic_menu);
            assert_eq!(opened.hand, Some(Hand::Main));
            assert_eq!(opened.pos, Some([16, 4, 32]));

            // Decoded column matches the actual level blocks & fluids.
            let (column, needs_client_scan) = seismic_screen::decode_opening_column(&opened.extra);
            assert!(!needs_client_scan);
            assert_eq!(column.min_height, 0);
            assert_eq!(column.len(), 5);
            assert_eq!(
                column.blocks[0].block_name.as_deref(),
                Some("minecraft:stone")
            );
            assert_eq!(
                column.blocks[1].block_name.as_deref(),
                Some("minecraft:dirt")
            );
            assert_eq!(
                column.blocks[2].block_name.as_deref(),
                Some("minecraft:air")
            );
            assert_eq!(column.blocks[3].block_name, None);
            assert_eq!(column.blocks[3].fluid, Some(("minecraft:water".into(), 2)));
            assert_eq!(
                column.blocks[4].block_name.as_deref(),
                Some("minecraft:iron_ore")
            );
            assert_eq!(column.blocks[4].fluid, Some(("minecraft:water".into(), 2)));

            // Client screen factory builds the 150x182 empty-container Seismic Reader screen.
            let (owner, created) = mod_api::__private::create_menu_screen(
                &host,
                MenuScreenOpen {
                    window: 1,
                    menu: ids::SEISMIC_READER,
                    block: None,
                    pos: opened.pos,
                    title: Some(&opened.title),
                    backing_slots: 0,
                    player_slots: 0,
                    declared_player_slots: 0,
                    data_slots: 0,
                    extra: &opened.extra,
                },
            )
            .expect("seismic reader screen factory registered");
            assert_eq!(owner, crate::MODID);
            let screen = created
                .expect("seismic reader screen factory did not panic")
                .expect("seismic reader screen factory accepted opening");
            assert_eq!(screen.layout().width, 150.0);
            assert_eq!(screen.layout().height, 182.0);
            assert!(screen.layout().slots.is_empty());
        });
    }
}
