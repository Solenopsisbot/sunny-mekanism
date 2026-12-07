// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use super::{Generation, Inventory, MAX_STACK, Result, TransferError, UPGRADE_TYPE, effective};
use mekanism_components::{UpgradeAware, descriptors, nbt_codec::tag_as_i64};
use mod_api::{Component, Compound, Identifier, ItemResource, ItemStack, LoopContext, Tag};
use std::collections::BTreeMap;

pub(super) fn resource(ctx: &dyn LoopContext, tag: &Tag) -> Result<ItemResource> {
    let Tag::Compound(map) = tag else {
        return Err(TransferError::InvalidData);
    };
    ItemStack::from_nbt(ctx, map)
        .as_ref()
        .map(ItemResource::of)
        .ok_or(TransferError::InvalidData)
}

pub(super) fn encode_resource(ctx: &dyn LoopContext, value: &ItemResource) -> Result<Tag> {
    value
        .as_stack()
        .to_nbt(ctx)
        .map(Tag::Compound)
        .ok_or(TransferError::UnresolvedPrototype)
}

#[derive(Clone)]
pub(super) struct Stored {
    resource: ItemResource,
    amount: i64,
}

impl Stored {
    fn decode(ctx: &dyn LoopContext, tag: &Tag) -> Result<Option<Self>> {
        if matches!(tag, Tag::Compound(c) if c.is_empty()) {
            return Ok(None);
        }
        let amount = tag
            .get("amount")
            .and_then(tag_as_i64)
            .filter(|n| *n >= 0)
            .ok_or(TransferError::InvalidData)?;
        let resource = resource(ctx, tag.get("type").ok_or(TransferError::InvalidData)?)?;
        Ok((amount > 0).then_some(Self { resource, amount }))
    }

    fn encode(ctx: &dyn LoopContext, slot: Option<&Self>) -> Result<Tag> {
        match slot {
            Some(s) => Ok(Tag::compound([
                ("type", encode_resource(ctx, &s.resource)?),
                ("amount", Tag::Long(s.amount)),
            ])),
            None => Ok(Tag::Compound(Compound::new())),
        }
    }
}

pub(super) fn slots(ctx: &dyn LoopContext, tag: &Tag) -> Result<Vec<Option<Stored>>> {
    let Some(Tag::List(list)) = tag.get("containers") else {
        return Err(TransferError::InvalidData);
    };
    list.iter()
        .map(|entry| Stored::decode(ctx, entry))
        .collect()
}

fn stack_limit(data: &Generation, stack: &ItemStack) -> Result<i64> {
    effective(stack, data.prototype(stack)?, MAX_STACK)
        .and_then(tag_as_i64)
        .filter(|n| (1..=99).contains(n))
        .ok_or(TransferError::UnresolvedPrototype)
}

pub(super) fn insert(
    ctx: &dyn LoopContext,
    data: &Generation,
    inventory: Inventory,
    initial: Option<&Tag>,
    contents: Vec<Stored>,
) -> Result<Tag> {
    let count = match inventory {
        Inventory::Bin(_) => 1,
        Inventory::Ordinary(n) => n,
        _ => return Err(TransferError::UnreadableContainer),
    };
    let mut rows = match initial {
        Some(value) => slots(ctx, value)?,
        None => vec![None; count],
    };
    if rows.len() != count {
        return Err(TransferError::UnreadableContainer);
    }
    for content in contents {
        let stack = content.resource.as_stack();
        let cap = match inventory {
            Inventory::Bin(cap) => {
                let nested = data
                    .prototype(stack)?
                    .rules
                    .as_ref()
                    .ok_or(TransferError::UnresolvedPrototype)?;
                if matches!(nested.inventory, Inventory::Bin(_)) {
                    return Err(TransferError::Incompatible);
                }
                cap
            }
            _ => stack_limit(data, stack)?,
        };
        let mut left = content.amount;
        for row in rows
            .iter_mut()
            .flatten()
            .filter(|s| s.resource == content.resource)
        {
            let take = (cap - row.amount).max(0).min(left);
            row.amount += take;
            left -= take;
        }
        for row in rows.iter_mut().filter(|r| r.is_none()) {
            if left == 0 {
                break;
            }
            let take = left.min(cap);
            *row = Some(Stored {
                resource: content.resource.clone(),
                amount: take,
            });
            left -= take;
        }
        if left != 0 {
            return Err(TransferError::Incompatible);
        }
    }
    let list = rows
        .iter()
        .map(|s| Stored::encode(ctx, s.as_ref()))
        .collect::<Result<_>>()?;
    Ok(Tag::compound([("containers", Tag::List(list))]))
}

#[derive(Default)]
pub(super) struct UpgradeData {
    counts: BTreeMap<Identifier, u32>,
    input: Option<Stored>,
    output: Option<Stored>,
}

impl UpgradeData {
    pub(super) fn is_empty(&self) -> bool {
        self.counts.is_empty() && self.input.is_none() && self.output.is_none()
    }

    pub(super) fn merge(
        &mut self,
        ctx: &dyn LoopContext,
        data: &Generation,
        limits: &BTreeMap<Identifier, u32>,
        tag: &Tag,
    ) -> Result<()> {
        let map = tag.get("upgrades").ok_or(TransferError::InvalidData)?;
        let counts = UpgradeAware::decode_upgrades_map(map).ok_or(TransferError::InvalidData)?;
        for (id, n) in counts {
            let limit = limits.get(&id).ok_or(TransferError::Incompatible)?;
            let stored = self.counts.entry(id).or_default();
            *stored = stored
                .checked_add(n)
                .filter(|v| v <= limit)
                .ok_or(TransferError::Incompatible)?;
        }
        for key in ["input", "output"] {
            let Some(mut slot) =
                Stored::decode(ctx, tag.get(key).ok_or(TransferError::InvalidData)?)?
            else {
                continue;
            };
            let stack = slot.resource.as_stack();
            let id = effective(stack, data.prototype(stack)?, UPGRADE_TYPE)
                .and_then(|t| descriptors::UPGRADE_TYPE.decode(t))
                .ok_or(TransferError::Incompatible)?;
            let cap = stack_limit(data, stack)?;
            if limits.contains_key(&id) {
                match self.input.as_mut() {
                    None => {
                        self.input = Some(slot);
                        continue;
                    }
                    Some(s) if s.resource == slot.resource => {
                        let n = (cap - s.amount).max(0).min(slot.amount);
                        s.amount += n;
                        slot.amount -= n;
                    }
                    _ => {}
                }
            }
            if slot.amount != 0 {
                match self.output.as_mut() {
                    None => self.output = Some(slot),
                    Some(s) if s.resource == slot.resource && slot.amount <= cap - s.amount => {
                        s.amount += slot.amount
                    }
                    _ => return Err(TransferError::Incompatible),
                }
            }
        }
        Ok(())
    }

    pub(super) fn encode(&self, ctx: &dyn LoopContext) -> Result<Tag> {
        Ok(Tag::compound([
            ("upgrades", UpgradeAware::encode_upgrades_map(&self.counts)),
            ("input", Stored::encode(ctx, self.input.as_ref())?),
            ("output", Stored::encode(ctx, self.output.as_ref())?),
        ]))
    }
}
