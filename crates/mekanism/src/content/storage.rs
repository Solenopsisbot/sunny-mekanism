// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The P-A machine storage seam.
//!
//! A machine's recipe slots remain ordinary `BasicInventorySlot`s, but a converted machine binds
//! them to the block entity's engine container. This module owns the short-lived place-provider
//! index used by menu positions that are private to a machine component. It stores slot handles,
//! never a second item stack or a borrowed Host.

mod automation;

use crate::ReportError as _;
use mekanism_api::AutomationType;
use mekanism_api::resource::ResourceContainer;
use mekanism_inventory::slot::BasicInventorySlot;
use mod_api::{
    BlockEntityRef, ItemResource, ItemStack, Overanswered, PlaceProvider, ServerHost,
    TransactionContext, TransactionError,
};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

/// The provider name used by null entries in a machine menu's `block_slots` mapping.
pub const MACHINE_SLOT_PROVIDER: &str = "mekanism:machine_slots";

/// The handler indices visible on one relative face, in the holder's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineItemFace {
    pub slots: &'static [usize],
    pub can_insert: bool,
    pub can_extract: bool,
}

impl MachineItemFace {
    pub const CLOSED: Self = Self::new(&[], false, false);

    pub const fn input(slots: &'static [usize]) -> Self {
        Self::new(slots, true, false)
    }

    pub const fn output(slots: &'static [usize]) -> Self {
        Self::new(slots, false, true)
    }

    pub const fn both(slots: &'static [usize]) -> Self {
        Self::new(slots, true, true)
    }

    /// AttachedSideConfig.LightConfigInfo.create: input unless this is the output, extra or energy side.
    pub const fn machine(input: Self, output: Self, back: Self, bottom: Self) -> [Self; 6] {
        [input, input, output, back, input, bottom]
    }

    pub const fn io(
        inputs: &'static [usize],
        outputs: &'static [usize],
        energy: &'static [usize],
        always_allow: bool,
    ) -> [Self; 6] {
        let input = Self::new(inputs, true, always_allow);
        Self::machine(
            input,
            Self::new(outputs, always_allow, true),
            Self::both(energy),
            input,
        )
    }

    pub const fn io_extra(
        input: &'static [usize],
        output: &'static [usize],
        extra: &'static [usize],
        energy: &'static [usize],
    ) -> [Self; 6] {
        Self::machine(
            Self::input(input),
            Self::output(output),
            Self::both(energy),
            Self::both(extra),
        )
    }

    /// Chemical infuser and pigment mixer: front output, independent left/right inputs.
    pub const TWO_INPUT: [Self; 6] = [
        Self::both(&[2]),
        Self::both(&[0]),
        Self::both(&[1]),
        Self::both(&[3]),
        Self::CLOSED,
        Self::CLOSED,
    ];

    pub const fn new(slots: &'static [usize], can_insert: bool, can_extract: bool) -> Self {
        Self {
            slots,
            can_insert,
            can_extract,
        }
    }
}

/// A machine's menu/container correspondence. Menu positions with `None` are backed through the
/// provider; `Some(index)` names the engine container's persistent slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MachineStorageLayout {
    pub block_slots: &'static [Option<usize>],
    pub inputs: &'static [usize],
    pub outputs: &'static [usize],
    transient_slots: usize,
    faces: Option<&'static [MachineItemFace; 6]>,
}

impl MachineStorageLayout {
    pub const fn new(
        block_slots: &'static [Option<usize>],
        inputs: &'static [usize],
        outputs: &'static [usize],
    ) -> Self {
        Self {
            block_slots,
            inputs,
            outputs,
            faces: None,
            transient_slots: 0,
        }
    }

    /// Select a sided holder. Faces follow `RelativeSide::ALL` (front, left, right, back, top, bottom).
    pub const fn with_faces(mut self, faces: &'static [MachineItemFace; 6]) -> Self {
        self.faces = Some(faces);
        self
    }

    /// Handler slots following the persisted inventory, never written to the engine container.
    pub const fn with_transient_slots(mut self, count: usize) -> Self {
        self.transient_slots = count;
        self
    }

    /// Whether a sided ITEMS handler resolves this layout's faces ([`Self::with_faces`]). The
    /// engine container then declares no static face, so a side the handler declines exposes
    /// nothing; a layout without projected faces reaches every slot from every side.
    pub const fn has_projected_faces(self) -> bool {
        self.faces.is_some()
    }

    fn handler_count(self) -> usize {
        self.container_slots() + self.transient_slots
    }

    pub const fn container_slots(self) -> usize {
        let mut max = 0;
        let mut index = 0;
        while index < self.block_slots.len() {
            if let Some(slot) = self.block_slots[index]
                && slot + 1 > max
            {
                max = slot + 1;
            }
            index += 1;
        }
        max
    }
}

pub(crate) struct MachineSession {
    layout: MachineStorageLayout,
    handlers: Vec<Arc<BasicInventorySlot>>,
    window: Vec<(u64, Arc<BasicInventorySlot>)>,
}

impl MachineSession {
    /// Refresh the host-free recipe queries before a tick or a packet accesses this tile.
    pub(crate) fn refresh(&self, host: &dyn mod_api::Host) -> bool {
        self.handlers[..self.handlers.len() - self.layout.transient_slots]
            .iter()
            .all(|slot| {
                slot.refresh_container(host)
                    .reported("refresh machine container")
                    .is_some()
            })
    }

    fn menu_slot(&self, slot: usize) -> Option<&BasicInventorySlot> {
        match *self.layout.block_slots.get(slot)? {
            Some(handler) => self.handlers.get(handler).map(AsRef::as_ref),
            None => {
                let ordinal = self.layout.block_slots[..slot]
                    .iter()
                    .filter(|s| s.is_none())
                    .count();
                self.window.get(ordinal).map(|(_, slot)| slot.as_ref())
            }
        }
    }

    pub(crate) fn places(&self) -> Vec<mod_api::MenuSlotPlace> {
        self.window
            .iter()
            .map(|(key, _)| mod_api::MenuSlotPlace::Mod {
                provider: mod_api::MenuPlaceProvider::new(MACHINE_SLOT_PROVIDER),
                key: *key,
            })
            .collect()
    }
}

#[derive(Default)]
struct StorageIndex {
    next: u64,
    machines: HashMap<BlockEntityRef, Arc<MachineSession>>,
    slots: HashMap<u64, Arc<BasicInventorySlot>>,
}

impl StorageIndex {
    fn remove(&mut self, entity: BlockEntityRef) {
        if let Some(session) = self.machines.remove(&entity) {
            for (key, _) in &session.window {
                self.slots.remove(key);
            }
        }
    }
}

static STORAGE: LazyLock<Mutex<StorageIndex>> = LazyLock::new(Mutex::default);

/// Binds the engine's declared handler indices and gives only the component slots provider keys.
pub fn register_machine(
    entity: BlockEntityRef,
    layout: MachineStorageLayout,
    handlers: Vec<Arc<BasicInventorySlot>>,
    contents: &[Option<ItemStack>],
    upgrades: Option<mekanism_tile::component::upgrade::TileComponentUpgrade>,
) -> bool {
    let mut index = STORAGE.lock().expect("machine storage index poisoned");
    index.remove(entity);
    if layout.handler_count() != handlers.len() || contents.len() != layout.container_slots() {
        return false;
    }
    let private_slots = layout
        .block_slots
        .iter()
        .filter(|slot| slot.is_none())
        .count();
    let slots = match (private_slots, upgrades) {
        (0, _) => Vec::new(),
        (2, Some(component)) => vec![
            component.input_slot().base().clone(),
            component.output_slot().base().clone(),
        ],
        _ => return false,
    };
    for (i, (handler, stack)) in handlers.iter().zip(contents).enumerate() {
        handler.bind_container_slot(entity, i as u32, stack.as_ref());
    }
    let mut window = Vec::with_capacity(slots.len());
    for slot in slots {
        slot.bind_component_owner(entity);
        index.next = index
            .next
            .checked_add(1)
            .expect("machine place key exhausted");
        let key = index.next;
        index.slots.insert(key, slot.clone());
        window.push((key, slot));
    }
    index.machines.insert(
        entity,
        Arc::new(MachineSession {
            layout,
            handlers,
            window,
        }),
    );
    true
}

pub(crate) fn session(entity: BlockEntityRef) -> Option<Arc<MachineSession>> {
    STORAGE
        .lock()
        .expect("machine storage index poisoned")
        .machines
        .get(&entity)
        .cloned()
}

/// Returns the upgrade window's output slot (`index 1`) for a registered machine session.
pub fn upgrade_output_slot(entity: BlockEntityRef) -> Option<Arc<BasicInventorySlot>> {
    session(entity)?
        .window
        .get(1)
        .map(|(_, slot)| Arc::clone(slot))
}

pub fn remove_machine(entity: BlockEntityRef) {
    STORAGE
        .lock()
        .expect("machine storage index poisoned")
        .remove(entity);
}

pub fn clear() {
    let mut index = STORAGE.lock().expect("machine storage index poisoned");
    index.machines.clear();
    index.slots.clear();
}

fn private_slot(key: u64) -> Option<Arc<BasicInventorySlot>> {
    STORAGE
        .lock()
        .expect("machine storage index poisoned")
        .slots
        .get(&key)
        .cloned()
}

/// A null menu position reaches the very same slot the upgrade component saves.
pub struct MachineSlotProvider;

impl PlaceProvider for MachineSlotProvider {
    fn stack(&self, _host: &mut dyn ServerHost, key: u64) -> Option<ItemStack> {
        private_slot(key)?.as_item_stack()
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        key: u64,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let slot = private_slot(key).ok_or(TransactionError::Unavailable)?;
        let moved = slot
            .insert(
                resource,
                amount.min(i32::MAX as u32) as i32,
                host,
                tx,
                AutomationType::Manual,
            )
            .map_err(mekanism_api::resource::TransferError::into_transaction_error)?;
        Ok(moved as u32)
    }

    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        key: u64,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let slot = private_slot(key).ok_or(TransactionError::Unavailable)?;
        let moved = slot
            .extract(
                resource,
                amount.min(i32::MAX as u32) as i32,
                host,
                tx,
                AutomationType::Manual,
            )
            .map_err(mekanism_api::resource::TransferError::into_transaction_error)?;
        Ok(moved as u32)
    }
}

/// Declares automation in handler coordinates, beside the family's menu-coordinate JSON.
pub fn declare_container(
    registrar: &mut dyn mod_api::Registrar,
    menu: &super::MachineMenu,
    layout: MachineStorageLayout,
) {
    declare_menu_container(registrar, menu, layout);
    automation::register(registrar, menu, layout);
}

/// The engine container and slot rules behind a machine's menu, without the automation
/// handlers [`declare_container`] adds. A block that exposes its items through its own Parts
/// (the quantum entangloporter's frequency inventory, package P20) declares only this.
pub fn declare_menu_container(
    registrar: &mut dyn mod_api::Registrar,
    menu: &super::MachineMenu,
    layout: MachineStorageLayout,
) {
    assert_eq!(layout.block_slots.len(), menu.slots, "mapped menu width");
    let slots = layout.container_slots();
    let block = registrar.block_key(menu.block);
    registrar.block_container(
        &block,
        mod_api::ModContainer {
            items_path: Vec::new(),
            slots,
            // A projected layout's sides are the automation handler's to resolve
            // (storage/automation.rs); the static faces stay empty so that no side the
            // handler declines reaches these slots another way.
            faces: std::array::from_fn(|_| {
                if layout.has_projected_faces() {
                    Vec::new()
                } else {
                    (0..slots).collect()
                }
            }),
            inputs: layout.inputs.to_vec(),
            outputs: layout.outputs.to_vec(),
            insert_rules: Vec::new(),
            menu: Some(super::menu_id(menu)),
        },
    );
    registrar.menu_part(menu.block, MachineSlotRules);
}

impl MachineSession {
    pub(crate) fn back_menu(
        &self,
        host: &mut dyn ServerHost,
        menu: mod_api::MenuRef,
        layout: MachineStorageLayout,
        level: mod_api::LevelRef,
        pos: [i32; 3],
    ) -> bool {
        use mod_api::MenuSlotBacking;
        if self.layout != layout {
            return false;
        }
        for (index, expected) in layout.block_slots.iter().enumerate() {
            match (expected, menu.slot_backing(host, index)) {
                (None, Some(MenuSlotBacking::Native(slot))) if slot == index => (),
                (
                    Some(expected),
                    Some(MenuSlotBacking::BlockEntity {
                        level: at,
                        pos: p,
                        slot,
                    }),
                ) if at == level && p == pos && slot == *expected => (),
                _ => return false,
            }
        }
        self.window.is_empty()
            || menu
                .back_slots(host, self.places())
                .reported("bind machine component slots")
                .is_some()
    }
}

struct MachineSlotRules;

#[mod_api::sunrise_part]
impl mod_api::MenuPart for MachineSlotRules {
    fn menu_slot_rules(
        &self,
        host: &dyn mod_api::Host,
        event: &mut mod_api::MenuSlotRulesEvent<'_>,
    ) {
        if event.container != mod_api::MenuContainer::Main {
            return;
        }
        let resident = event
            .context
            .player
            .zip(event.context.pos)
            .and_then(|(uuid, pos)| {
                let level = host.player(uuid)?.level(host)?;
                session(host.block_entity(level, pos)?)
            });
        let Some(slot) = resident
            .as_ref()
            .filter(|s| s.refresh(host))
            .and_then(|s| s.menu_slot(event.slot))
        else {
            if !host.is_client_side() {
                event.may_place = false;
                event.may_pickup = false;
            }
            return;
        };
        let resource = ItemResource::of(event.stack);
        event.may_place &= slot.is_valid_for_insertion(host, &resource, AutomationType::Manual);
        event.may_pickup &= slot.may_extract(&resource, AutomationType::Manual);
        event.max_stack = event.max_stack.min(slot.raw_capacity() as u32);
    }
}
