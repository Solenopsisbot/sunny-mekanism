// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The ITEMS handler projects every query and transfer into the same resident handler coordinates.

use super::{MachineItemFace, MachineSession, MachineStorageLayout, session};
use crate::ReportError as _;
use crate::content::MachineMenu;
use mekanism_api::resource::{ResourceContainer, TransferError};
use mekanism_api::{AutomationType, RelativeSide};
use mod_api::{
    BlockEntityRef, BlockSide, Direction, Host, ITEMS, ItemResource, ItemStack, Overanswered,
    Registrar, ResourceHandler, ServerHost, StorageSlot, TransactionContext, TransactionError,
};
use std::sync::Arc;

pub(super) fn register(
    registrar: &mut dyn Registrar,
    menu: &MachineMenu,
    layout: MachineStorageLayout,
) {
    let size = layout.container_slots();
    assert!(
        layout
            .inputs
            .iter()
            .chain(layout.outputs)
            .all(|&i| i < size),
        "{}: automation role outside its declared handler",
        menu.block
    );
    if let Some(faces) = layout.faces {
        for face in faces {
            assert!(
                face.slots
                    .iter()
                    .enumerate()
                    .all(|(n, &i)| i < layout.handler_count() && !face.slots[..n].contains(&i)),
                "{}: invalid side-local handler mapping",
                menu.block
            );
        }
    }
    let block = menu.block;
    let directional = layout.faces.and_then(|_| {
        let kind = mekanism_blocks::block_type(block).expect("a sided machine has a block type");
        kind.has::<mekanism_blocks::attribute::state::AttributeStateFacing>()
            .then(|| kind.attributes())
    });
    let kind = registrar.block_entity_type_key(block);
    registrar.block_entity_capability_before_game(
        &ITEMS,
        &kind,
        move |level, at, state, entity, offer| {
            let facing = match (at.side, directional) {
                (Some(_), Some(attributes)) => {
                    let Some(facing) = attributes.facing_in(level, state) else {
                        return;
                    };
                    facing
                }
                _ => Direction::North,
            };
            // CapabilityHandlerManager.resolve declines a side with no containers.
            if Projection::new(layout, layout.handler_count(), facing, at.side).size == 0 {
                return;
            }
            offer.offer(|| {
                Box::new(MachineItems {
                    at,
                    entity,
                    directional,
                })
            });
        },
    );
}

struct MachineItems {
    at: BlockSide,
    entity: BlockEntityRef,
    directional: Option<&'static mekanism_blocks::AttributeSet>,
}

/// An unsided query sees all handler slots read-only. An unconfigured holder presents all its
/// slots on each side. An explicitly configured face presents only its listed handler indices.
struct Projection {
    slots: Option<&'static [usize]>,
    size: usize,
    can_insert: bool,
    can_extract: bool,
}

impl Projection {
    fn new(
        layout: MachineStorageLayout,
        size: usize,
        facing: Direction,
        side: Option<Direction>,
    ) -> Self {
        if let (Some(faces), Some(side)) = (layout.faces, side) {
            let MachineItemFace {
                slots,
                can_insert,
                can_extract,
            } = faces[RelativeSide::from_directions(facing, side).ordinal()];
            Self {
                slots: Some(slots),
                size: slots.len(),
                can_insert,
                can_extract,
            }
        } else {
            Self {
                slots: None,
                size,
                can_insert: side.is_some(),
                can_extract: side.is_some(),
            }
        }
    }

    fn handler_slot(&self, index: usize) -> Option<usize> {
        if let Some(slots) = self.slots {
            slots.get(index).copied()
        } else {
            (index < self.size).then_some(index)
        }
    }
}

impl MachineItems {
    fn projected(&self, host: &dyn Host) -> Option<(Arc<MachineSession>, Projection)> {
        if host.block_entity(self.at.level, self.at.pos)? != self.entity {
            return None;
        }
        let session = session(self.entity)?;
        // TileEntityMekanism.getDirection uses NORTH for a non-directional block. A directional
        // holder reads the current property even when a pipe kept its handle across a rotation.
        let facing = match (self.at.side, self.directional) {
            (Some(_), Some(attributes)) => {
                attributes.facing(host, self.at.level.block_state(host, self.at.pos)?)?
            }
            _ => Direction::North,
        };
        let projection =
            Projection::new(session.layout, session.handlers.len(), facing, self.at.side);
        Some((session, projection))
    }

    fn stack(&self, host: &dyn Host, index: usize) -> Option<ItemStack> {
        let (session, face) = self.projected(host)?;
        let slot = face.handler_slot(index)?;
        if slot >= session.handlers.len() - session.layout.transient_slots {
            return session.handlers[slot].as_item_stack();
        }
        self.entity
            .item_slot(host, slot as u32)
            .reported(format_args!("read machine item slot {index}"))?
    }

    fn transfer(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ItemResource,
        amount: u32,
        insert: bool,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let (session, face) = self.projected(host).ok_or(TransactionError::Unavailable)?;
        let Some(slot) = face.handler_slot(index) else {
            return Ok(0);
        };
        let allowed = if insert {
            face.can_insert && session.layout.inputs.contains(&slot)
        } else {
            face.can_extract && session.layout.outputs.contains(&slot)
        };
        if !allowed || amount == 0 {
            return Ok(0);
        }
        // A predicate can inspect a sibling input. Refresh before testing the offered stack.
        if !session.refresh(host) {
            return Err(TransactionError::Unavailable);
        }
        let slot = &session.handlers[slot];
        let amount = amount.min(i32::MAX as u32) as i32;
        let moved = if insert {
            slot.insert(resource, amount, host, tx, AutomationType::External)
        } else {
            slot.extract(resource, amount, host, tx, AutomationType::External)
        };
        moved
            .map(|moved| moved as u32)
            .map_err(TransferError::into_transaction_error)
    }
}

impl ResourceHandler<ItemResource> for MachineItems {
    fn size(&self, host: &mut dyn ServerHost) -> usize {
        self.projected(host).map_or(0, |(_, face)| face.size)
    }
    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<ItemResource> {
        self.stack(host, index).as_ref().map(ItemResource::of)
    }
    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> u64 {
        self.stack(host, index)
            .map_or(0, |stack| u64::from(stack.count()))
    }
    fn capacity(
        &self,
        host: &mut dyn ServerHost,
        index: usize,
        resource: Option<&ItemResource>,
    ) -> u64 {
        let Some((session, face)) = self.projected(host) else {
            return 0;
        };
        let Some(slot) = face.handler_slot(index) else {
            return 0;
        };
        if !session.refresh(host) {
            return 0;
        }
        session.handlers[slot].capacity_as_long(host, resource) as u64
    }
    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, resource: &ItemResource) -> bool {
        let Some((session, face)) = self.projected(host) else {
            return false;
        };
        face.handler_slot(index).is_some_and(|slot| {
            session.refresh(host) && session.handlers[slot].is_valid(host, resource)
        })
    }
    fn backing(&self, host: &mut dyn ServerHost, index: usize) -> Option<StorageSlot> {
        let (session, face) = self.projected(host)?;
        let slot = face.handler_slot(index)?;
        if slot >= session.handlers.len() - session.layout.transient_slots {
            return None;
        }
        Some(StorageSlot {
            level: self.at.level,
            pos: self.at.pos,
            slot,
        })
    }
    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        self.transfer(host, tx, index, resource, amount, true)
    }
    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        self.transfer(host, tx, index, resource, amount, false)
    }
}

#[cfg(test)]
mod tests;
