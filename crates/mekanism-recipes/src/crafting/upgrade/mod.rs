// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use mekanism_api::{security::SecurityMode, tier::BaseTier};
use mekanism_components::descriptors as dc;
use mekanism_config::MekanismConfig;
use mod_api::{
    Component, Compound, CraftingGrid, Identifier, ItemIdLookup, ItemKey, ItemStack, JavaString,
    LoopContext, ReloadContext, Tag, TagKey,
};
use std::collections::{BTreeMap, HashMap};

mod contents;
use contents::UpgradeData;

const OWNER: &str = "mekanism:owner";
const SECURITY: &str = "mekanism:security";
const ENERGY: &str = "mekanism:energy";
const ITEMS: &str = "mekanism:items";
const UPGRADES: &str = "mekanism:upgrades";
const LOCK: &str = "mekanism:lock";
const SORTING: &str = "mekanism:sorting";
const UPGRADE_TYPE: &str = "mekanism:upgrade_type";
const MAX_STACK: &str = "minecraft:max_stack_size";
const BIN: &str = "mekanism:tier/bin";
const CUBE: &str = "mekanism:tier/energy_cube";
const UNHANDLED: [&str; 3] = [
    "mekanism:fluids",
    "mekanism:chemicals",
    "mekanism:drive_contents",
];

#[derive(Debug, PartialEq, Eq)]
pub enum TransferError {
    WrongShape,
    Incompatible,
    UnresolvedPrototype,
    UnsupportedComponent(String),
    UnreadableContainer,
    InvalidData,
}
type Result<T> = std::result::Result<T, TransferError>;

/// Rules supplied by the item's declaration and the current published generation.
/// Only supply a machine when its detached transfer capabilities are known.
#[derive(Clone, Default)]
pub struct TransferRules {
    pub security: Security,
    /// Manual insertion capacity before applying transferred upgrades (Java enum order).
    pub energy_capacity: Option<i64>,
    pub inventory: Inventory,
    /// All supported upgrade ids and their current registry maxima.
    pub upgrades: Option<BTreeMap<Identifier, u32>>,
    pub sorting: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Security {
    #[default]
    None,
    Owner,
    Mode,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Inventory {
    #[default]
    None,
    Bin(i64),
    /// Every slot has the standard item stack limit and permits manual insertion of any item.
    Ordinary(usize),
    /// Contents can be read but the output slot's insertion predicate needs a live handler.
    ReadOnly,
}

#[derive(Default)]
pub(crate) struct Generation {
    pub(crate) tags: HashMap<String, TagKey<ItemKey>>,
    pub(crate) items: HashMap<ItemKey, Prototype>,
}

pub(crate) struct Prototype {
    pub(crate) rules: Option<TransferRules>,
    pub(crate) defaults: Compound,
}

impl Generation {
    pub(crate) fn bind(
        ctx: &dyn ReloadContext,
        mut rules: impl FnMut(ItemKey) -> Option<TransferRules>,
    ) -> Self {
        let tags = ctx.tags();
        let mut data = Self::default();
        if let Some(names) = tags.item_tag_names() {
            for id in names {
                if let Some(key) = tags.key(&id) {
                    data.tags.insert(id.to_string(), key.typed());
                }
            }
        }
        for key in ctx.item_keys() {
            let mut defaults = Compound::new();
            for id in [
                OWNER,
                SECURITY,
                ENERGY,
                ITEMS,
                UPGRADES,
                LOCK,
                SORTING,
                UPGRADE_TYPE,
                MAX_STACK,
                BIN,
                CUBE,
            ]
            .into_iter()
            .chain(UNHANDLED)
            {
                if let Some(tag) = ctx.item_default_component(key, id) {
                    defaults.insert(id.into(), tag);
                }
            }
            data.bind_item(key, ctx.item_id_of(key), defaults, rules(key));
        }
        data
    }

    pub(crate) fn bind_item(
        &mut self,
        key: ItemKey,
        id: Option<&str>,
        defaults: Compound,
        rules: Option<TransferRules>,
    ) {
        let rules = rules.or_else(|| builtin(id?, &defaults));
        self.items.insert(key, Prototype { rules, defaults });
    }

    fn prototype(&self, stack: &ItemStack) -> Result<&Prototype> {
        self.items
            .get(&stack.item())
            .ok_or(TransferError::UnresolvedPrototype)
    }
}

fn builtin(id: &str, defaults: &Compound) -> Option<TransferRules> {
    let mut rules = TransferRules::default();
    if id.starts_with("minecraft:") {
        return Some(rules);
    }
    let path = id.strip_prefix("mekanism:")?;
    let config = MekanismConfig::global();
    if path == "energy_tablet" {
        rules.energy_capacity = Some(config.gear.tablet_max_energy.get());
    } else if let Some(tier) = path
        .strip_suffix("_bin")
        .and_then(BaseTier::from_serialized_name)
    {
        if dc::BIN_TIER.decode(defaults.get(&BIN.into())?)? != tier {
            return None;
        }
        rules.inventory = Inventory::Bin(config.tiers.bin(tier).get());
    } else {
        let tier = BaseTier::from_serialized_name(path.strip_suffix("_energy_cube")?)?;
        if dc::ENERGY_CUBE_TIER.decode(defaults.get(&CUBE.into())?)? != tier {
            return None;
        }
        rules.energy_capacity = Some(config.tiers.energy_cube(tier).capacity.get());
        rules.inventory = Inventory::ReadOnly;
        rules.security = Security::Mode;
    }
    Some(rules)
}

fn effective<'a>(stack: &'a ItemStack, proto: &'a Prototype, id: &str) -> Option<&'a Tag> {
    if let Some(patch) = stack.components().map(|c| c.as_nbt()) {
        if patch.contains_key(&JavaString::from(format!("!{id}").as_str())) {
            return None;
        }
        if let Some(value) = patch.get(&id.into()) {
            return Some(value);
        }
    }
    proto.defaults.get(&id.into())
}

fn check_patch(stack: &ItemStack) -> Result<()> {
    if let Some(patch) = stack.components() {
        for key in patch.as_nbt().keys() {
            let key = key.to_string_lossy();
            let id = key.trim_start_matches('!');
            // GAP(B14): no authority to interpret addon data or rebuild a container after its tier changes.
            if !(id.starts_with("mekanism:") || id.starts_with("minecraft:"))
                || id.starts_with("mekanism:tier/")
            {
                return Err(TransferError::UnsupportedComponent(id.to_owned()));
            }
        }
    }
    Ok(())
}

fn mode(stack: &ItemStack, p: &Prototype) -> Result<SecurityMode> {
    match effective(stack, p, SECURITY) {
        None => Ok(SecurityMode::Public),
        Some(Tag::String(s)) => SecurityMode::from_serialized_name(&s.to_string_lossy())
            .ok_or(TransferError::InvalidData),
        _ => Err(TransferError::InvalidData),
    }
}

fn energy(stack: &ItemStack, p: &Prototype) -> Result<i64> {
    effective(stack, p, ENERGY)
        .map(|t| {
            dc::ATTACHED_ENERGY
                .decode(t)
                .ok_or(TransferError::InvalidData)
        })
        .transpose()
        .map(Option::unwrap_or_default)
}

fn set(stack: &mut ItemStack, id: &str, value: Tag) -> Result<()> {
    stack
        .apply_components(&[(id.into(), value)].into())
        .map_err(|_| TransferError::InvalidData)
}

pub(crate) fn transfer(
    ctx: &dyn LoopContext,
    gen_data: &Generation,
    grid: &CraftingGrid,
    mut out: ItemStack,
) -> Result<ItemStack> {
    let mut patched = grid
        .cells
        .iter()
        .flatten()
        .filter(|s| s.components().is_some() || s.damage_component().is_some())
        .peekable();
    if patched.peek().is_none() {
        return Ok(out);
    }
    let target = gen_data.prototype(&out)?;
    let dest = target
        .rules
        .as_ref()
        .ok_or(TransferError::UnresolvedPrototype)?;
    let mut owner = None;
    let mut security = SecurityMode::Public;
    let mut total_energy = 0_i64;
    let mut contents = Vec::new();
    let mut upgrades = UpgradeData::default();
    let mut lock = None;
    let mut sorting = false;
    for stack in patched {
        check_patch(stack)?;
        let proto = gen_data.prototype(stack)?;
        let source = proto
            .rules
            .as_ref()
            .ok_or(TransferError::UnresolvedPrototype)?;
        for id in UNHANDLED {
            if effective(stack, proto, id).is_some() {
                return Err(TransferError::UnsupportedComponent(id.into()));
            }
        }
        if source.security != Security::None
            && dest.security != Security::None
            && let Some(tag) = effective(stack, proto, OWNER)
        {
            let uuid = dc::OWNER.decode(tag).ok_or(TransferError::InvalidData)?;
            if owner.replace(uuid).is_some_and(|prev| prev != uuid) {
                return Err(TransferError::Incompatible);
            }
            if source.security == Security::Mode {
                let input = mode(stack, proto)?;
                if security.is_less_restrictive_than(input) {
                    security = input;
                }
            }
        }
        if dest.energy_capacity.is_some() && effective(stack, proto, ENERGY).is_some() {
            total_energy = total_energy.saturating_add(energy(stack, proto)?);
        }
        if dest.inventory != Inventory::None
            && let Some(tag) = effective(stack, proto, ITEMS)
        {
            contents.extend(contents::slots(ctx, tag)?.into_iter().flatten());
        }
        if matches!(
            (source.inventory, dest.inventory),
            (Inventory::Bin(_), Inventory::Bin(_))
        ) && let Some(tag) = effective(stack, proto, LOCK)
        {
            let value = tag.get("output").ok_or(TransferError::InvalidData)?;
            if !matches!(value, Tag::Compound(c) if c.is_empty()) {
                let resource = contents::resource(ctx, value)?;
                if lock
                    .replace(resource.clone())
                    .is_some_and(|prev| prev != resource)
                {
                    return Err(TransferError::Incompatible);
                }
            }
        }
        if dest.sorting
            && let Some(tag) = effective(stack, proto, SORTING)
        {
            sorting |= dc::SORTING.decode(tag).ok_or(TransferError::InvalidData)?;
        }
        if source.upgrades.is_some()
            && let Some(limits) = &dest.upgrades
            && let Some(tag) = effective(stack, proto, UPGRADES)
        {
            upgrades.merge(ctx, gen_data, limits, tag)?;
        }
    }
    if let Some(uuid) = owner {
        if let Some(previous) = effective(&out, target, OWNER)
            && dc::OWNER.decode(previous) != Some(uuid)
        {
            // Replacing an existing owner can invalidate frequencies on the live item.
            return Err(TransferError::UnreadableContainer);
        }
        set(&mut out, OWNER, dc::OWNER.encode(uuid))?;
        if dest.security == Security::Mode && mode(&out, target)? != security {
            if security == SecurityMode::Public {
                set(
                    &mut out,
                    "!mekanism:security",
                    Tag::Compound(Compound::new()),
                )?;
            } else {
                set(
                    &mut out,
                    SECURITY,
                    Tag::String(security.serialized_name().into()),
                )?;
            }
        }
    }
    if total_energy > 0
        && let Some(cap) = dest.energy_capacity
    {
        let stored = energy(&out, target)?;
        let filled = stored.saturating_add(total_energy).min(cap);
        if filled > stored {
            set(&mut out, ENERGY, dc::ATTACHED_ENERGY.encode(filled))?;
        }
    }
    if !contents.is_empty() {
        let rows = contents::insert(
            ctx,
            gen_data,
            dest.inventory,
            effective(&out, target, ITEMS),
            contents,
        )?;
        set(&mut out, ITEMS, rows)?;
    }
    if let Some(lock) = lock {
        set(
            &mut out,
            LOCK,
            Tag::compound([("output", contents::encode_resource(ctx, &lock)?)]),
        )?;
    }
    if sorting {
        set(&mut out, SORTING, dc::SORTING.encode(true))?;
    }
    if !upgrades.is_empty() {
        set(&mut out, UPGRADES, upgrades.encode(ctx)?)?;
    }
    Ok(out)
}
