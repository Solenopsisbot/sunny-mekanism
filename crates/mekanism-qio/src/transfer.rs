// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The sources a QIO crafting fill can draw on (`mekanism.common.content.qio.QIOCraftingTransferHelper`)
//! and the server side of `fill_qio` (`QIOServerCraftingTransferHandler`).
//!
//! A recipe viewer ("+" button) knows, for each grid slot, which items to put there and how many:
//! some from the network (by UUID), some from the window's own grid, some from the player's
//! inventory. [`ItemTypeSource`] collects those per item form so the client can decide, and
//! [`server_fill`] performs the transfer the packet describes, with Java's exact fallback order
//! for anything that does not fit: the player's inventory (first when `reject_to_inventory`),
//! then the grid again by type, then the network, and a failed insert aborts the whole fill.
//!
//! Slot numbers on the wire are Java's compact form: `0..9` is the crafting grid, `-1` means "from
//! the network" (with the UUID following), and anything else is an index into the player's
//! inventory plus [`SLOTS_PER_WINDOW`](crate::crafting::SLOTS_PER_WINDOW).

use crate::crafting::{CraftingRecipes, MAX_NEEDED, QioCraftingWindow, SLOTS_PER_WINDOW};
use mekanism_api::AutomationType;
use mekanism_api::resource::{ResourceContainer, TransferError};
use mekanism_inventory::UUIDItemResource;
use mekanism_menus::quick_move::insert_item;
use mekanism_menus::slot::{MenuSlot, PlayerInventory};
use mod_api::{HostTransaction, ItemResource, ServerHost, TransactionContext};
use std::collections::HashMap;

/// One item form's sources for a fill (`ItemTypeSource`).
#[derive(Clone, Debug, Default)]
pub struct ItemTypeSource {
    /// Network sources: the form's UUID to how much of it is stored there.
    qio_sources: Vec<(u128, i64)>,
    /// Grid and inventory sources: the wire slot to how much it holds.
    slots: Vec<(i8, i32)>,
    available: i64,
    matches: i64,
}

impl ItemTypeSource {
    /// How many of the form there are to draw on (`getAvailable`).
    pub const fn available(&self) -> i64 {
        self.available
    }

    /// Records that the recipe asked for one more of it (`matchFound`).
    pub fn match_found(&mut self) {
        self.matches += 1;
    }

    /// Whether more were needed than matched (`hasMoreRemaining`).
    pub const fn has_more_remaining(&self) -> bool {
        self.available > self.matches
    }

    /// Adds a network source (`addQIOSlot`).
    pub fn add_qio_slot(&mut self, uuid: u128, stored: i64) {
        if let Some(entry) = self.qio_sources.iter_mut().find(|(id, _)| *id == uuid) {
            entry.1 += stored;
        } else {
            self.qio_sources.push((uuid, stored));
        }
        self.available += stored;
    }

    /// Adds a grid or inventory source (`addSlot`).
    pub fn add_slot(&mut self, slot: i8, count: i32) {
        if let Some(entry) = self.slots.iter_mut().find(|(index, _)| *index == slot) {
            entry.1 += count;
        } else {
            self.slots.push((slot, count));
        }
        self.available += i64::from(count);
    }

    /// How much grid or inventory slot `slot` still has (`getSlotRemaining`).
    pub fn slot_remaining(&self, slot: i8) -> i32 {
        self.slots
            .iter()
            .find_map(|(index, count)| (*index == slot).then_some(*count))
            .unwrap_or(0)
    }

    /// How much the network source `uuid` still has (`getQIORemaining`).
    pub fn qio_remaining(&self, uuid: u128) -> i64 {
        self.qio_sources
            .iter()
            .find_map(|(id, count)| (*id == uuid).then_some(*count))
            .unwrap_or(0)
    }

    /// Whether it has any network source (`hasQIOSources`).
    pub fn has_qio_sources(&self) -> bool {
        !self.qio_sources.is_empty()
    }

    /// Takes `to_use` from the grid and inventory sources first, then the network, returning
    /// which source gave how much (`use`).
    ///
    /// Empty when there are not that many available.
    pub fn use_amount(&mut self, to_use: i32) -> Vec<SingularItemTypeSource> {
        if i64::from(to_use) > self.available {
            return Vec::new();
        }
        let mut remaining = to_use;
        let mut sources = Vec::new();
        let index = 0;
        while index < self.slots.len() {
            let (slot, stored) = self.slots[index];
            if stored > remaining {
                self.slots[index].1 = stored - remaining;
                self.available -= i64::from(remaining);
                sources.push(SingularItemTypeSource::slot(slot, remaining));
                self.matches -= 1;
                return sources;
            }
            self.available -= i64::from(stored);
            sources.push(SingularItemTypeSource::slot(slot, stored));
            remaining -= stored;
            self.slots.remove(index);
            if remaining == 0 {
                self.matches -= 1;
                return sources;
            }
        }
        let index = 0;
        while index < self.qio_sources.len() {
            let (uuid, stored) = self.qio_sources[index];
            if stored > i64::from(remaining) {
                self.qio_sources[index].1 = stored - i64::from(remaining);
                self.available -= i64::from(remaining);
                sources.push(SingularItemTypeSource::network(uuid, remaining));
                self.matches -= 1;
                return sources;
            }
            self.available -= stored;
            sources.push(SingularItemTypeSource::network(uuid, stored as i32));
            remaining -= stored as i32;
            self.qio_sources.remove(index);
            if remaining == 0 {
                self.matches -= 1;
                return sources;
            }
        }
        // More was asked for than is available.
        Vec::new()
    }
}

/// One source of a form (`SingularItemTypeSource`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SingularItemTypeSource {
    /// The network UUID, when the source is the network (`None` for a slot).
    qio_source: Option<u128>,
    /// The wire slot, `-1` for a network source.
    slot: i8,
    used: i32,
}

impl SingularItemTypeSource {
    /// A source in `slot` of the grid or inventory (`SingularItemTypeSource(byte, int)`).
    pub const fn slot(slot: i8, used: i32) -> Self {
        Self {
            qio_source: None,
            slot,
            used,
        }
    }

    /// A source in the network (`SingularItemTypeSource(UUID, int)`), which carries slot `-1`.
    pub const fn network(uuid: u128, used: i32) -> Self {
        Self {
            qio_source: Some(uuid),
            slot: -1,
            used,
        }
    }

    /// How much of it this source gives (`getUsed`).
    pub const fn used(&self) -> i32 {
        self.used
    }

    /// Lowers how much it gives, never raising it (`setUsed`).
    pub fn set_used(&mut self, used: i32) {
        assert!(
            used >= 0 && used <= self.used,
            "Used must be a lower amount than currently being used if getting updated."
        );
        self.used = used;
    }

    /// The wire slot (`getSlot`), `-1` for the network.
    pub const fn slot_index(&self) -> i8 {
        self.slot
    }

    /// The network UUID (`getQioSource`), when this is a network source.
    pub const fn qio_source(&self) -> Option<u128> {
        self.qio_source
    }
}

/// Collects the sources a container can offer for a fill (`QIOCraftingTransferHelper`).
///
/// Java builds it from the viewer's cached item list, the crafting grid and the player's
/// inventory; the port takes those three as data. `cached` is the network's contents as the
/// viewer last saw them, `(uuid, form, count)` per row with a positive count.
pub struct CraftingTransferHelper {
    /// Per form, where it can come from (`reverseLookup`).
    pub reverse_lookup: HashMap<ItemResource, ItemTypeSource>,
    empty_inventory_slots: i32,
    valid: bool,
}

impl CraftingTransferHelper {
    /// Builds the helper (`QIOCraftingTransferHelper(...)`), or an invalid one when the grid
    /// cannot be emptied.
    ///
    /// `cached` is `(uuid, form, count)` for every stored form the viewer shows, `grid` the
    /// window, and `inventory` the player's stacks in menu order (hotbar, main, armour, offhand),
    /// `None` for an empty slot.
    pub fn new(
        host: &mut dyn ServerHost,
        cached: &[(UUIDItemResource, i64)],
        window: &QioCraftingWindow,
        inventory: &[(Option<ItemResource>, i32)],
        can_pickup: impl Fn(usize) -> bool,
    ) -> Self {
        let mut helper = Self {
            reverse_lookup: HashMap::new(),
            empty_inventory_slots: 0,
            valid: true,
        };
        for (entry, count) in cached {
            if *count > 0 {
                helper
                    .reverse_lookup
                    .entry(entry.item_type.clone())
                    .or_default()
                    .add_qio_slot(entry.uuid, *count);
            }
        }
        for index in 0..SLOTS_PER_WINDOW {
            let slot = window.input_slot(index);
            let Some(stored) = slot.resource() else {
                continue;
            };
            // Simulate taking one, as Java does with a root transaction that it never commits.
            // Simulate taking one: a transaction that only tests the answer and never commits.
            let extractable = matches!(
                host.transaction(|host, tx| -> Result<(), bool> {
                    match slot.extract(&stored, 1, host, tx, AutomationType::Manual) {
                        Ok(taken) => Err(taken > 0),
                        Err(_) => Err(false),
                    }
                }),
                Err(mod_api::TransactionError::Aborted(true))
            );
            if !extractable {
                helper.valid = false;
                return helper;
            }
            helper
                .reverse_lookup
                .entry(stored)
                .or_default()
                .add_slot(index as i8, slot.amount_as_int());
        }
        for (index, (resource, count)) in inventory.iter().enumerate() {
            let wire_slot = SLOTS_PER_WINDOW as i8 + index as i8;
            match resource {
                Some(resource) if can_pickup(index) => {
                    helper
                        .reverse_lookup
                        .entry(resource.clone())
                        .or_default()
                        .add_slot(wire_slot, *count);
                }
                None => helper.empty_inventory_slots += 1,
                _ => {}
            }
        }
        helper
    }

    /// Whether the helper could not build (`isInvalid`).
    pub const fn is_invalid(&self) -> bool {
        !self.valid
    }

    /// How many player inventory slots were empty (`getEmptyInventorySlots`).
    pub const fn empty_inventory_slots(&self) -> i32 {
        self.empty_inventory_slots
    }

    /// The sources for `item` (`getSource`).
    pub fn source(&self, item: &ItemResource) -> Option<&ItemTypeSource> {
        self.reverse_lookup.get(item)
    }
}

/// Performs the fill `fill_qio` describes, inside `tx` (`QIOServerCraftingTransferHandler.transferItems`).
///
/// Returns `Ok(true)` when the items were moved and the grid matches the recipe, `Ok(false)` when
/// the request was refused (and rolled back), and `Err` when a slot operation failed.
#[allow(clippy::too_many_arguments)]
pub fn server_fill(
    host: &mut dyn ServerHost,
    window: &QioCraftingWindow,
    inventory: &dyn PlayerInventory,
    player_slots: &[MenuSlot],
    recipes: &dyn CraftingRecipes,
    recipe: u64,
    targets: &[(u8, Vec<SingularItemTypeSource>)],
    reject_to_inventory: bool,
    tx: &TransactionContext,
) -> Result<bool, TransferError> {
    let Some(store) = window.store() else {
        // No network yet: a fill reads its sources from one (`QIOItemViewerContainer` needs a
        // frequency), so there is nothing to draw from.
        return Ok(false);
    };
    let store = &store;
    let window_data = window.window_data();
    let mut shuffling: Vec<(ItemResource, i32)> = Vec::new();
    let mut target_contents: Vec<(u8, ItemResource, i32)> = Vec::new();
    for (target_slot, sources) in targets {
        if usize::from(*target_slot) >= SLOTS_PER_WINDOW {
            return Ok(false);
        }
        for source in sources {
            let to_use = source.used();
            if to_use <= 0 || to_use > MAX_NEEDED {
                // An invalid packet: refuse the whole transfer.
                return Ok(false);
            }
            let item_type;
            let extracted;
            if source.slot_index() == -1 {
                let Some(uuid) = source.qio_source() else {
                    return Ok(false);
                };
                let Some(item) = store.lookup().resolved_type_by_uuid(uuid) else {
                    return Ok(false);
                };
                item_type = item;
                extracted = store.remove_by_type(host, tx, &item_type, to_use)?;
                if extracted == 0 {
                    return Ok(false);
                }
            } else if (source.slot_index() as usize) < SLOTS_PER_WINDOW {
                let slot = window.input_slot(source.slot_index() as usize);
                let Some(current) = slot.resource() else {
                    return Ok(false);
                };
                item_type = current;
                extracted = slot.extract(&item_type, to_use, host, tx, AutomationType::Manual)?;
                if extracted == 0 {
                    return Ok(false);
                }
            } else {
                let index = source.slot_index() as usize - SLOTS_PER_WINDOW;
                let Some(slot) = player_slots.get(index) else {
                    return Ok(false);
                };
                let Some(stack) = slot.stack(inventory, host) else {
                    return Ok(false);
                };
                item_type = ItemResource::of(&stack);
                extracted = slot.extract(inventory, host, &item_type, to_use, tx)?;
                if extracted == 0 {
                    return Ok(false);
                }
            }
            // Add what we took to the target slot's planned contents.
            match target_contents
                .iter_mut()
                .find(|(slot, _, _)| *slot == *target_slot)
            {
                Some((_, existing, existing_count)) if *existing == item_type => {
                    *existing_count += extracted;
                }
                Some(_) => {
                    // The target slot cannot take this form: give it back and continue, as Java
                    // skips committing this source's extraction. Roll back the target's own
                    // sources by refusing instead of keeping a half-filled slot.
                    return Ok(false);
                }
                None => target_contents.push((*target_slot, item_type, extracted)),
            }
        }
    }
    // Empty the grid, then put the planned contents in.
    for slot_index in 0..SLOTS_PER_WINDOW {
        let slot = window.input_slot(slot_index);
        if let Some(resource) = slot.resource() {
            let stored = slot.amount_as_int();
            let taken = slot.extract(&resource, stored, host, tx, AutomationType::Manual)?;
            if taken < stored {
                return Ok(false);
            }
            add_to(&mut shuffling, &resource, stored);
        }
        if let Some((_, resource, count)) = target_contents
            .iter()
            .find(|(slot, _, _)| *slot as usize == slot_index)
        {
            let inserted = slot.insert(resource, *count, host, tx, AutomationType::Manual)?;
            if inserted < *count {
                add_to(&mut shuffling, resource, *count - inserted);
            }
        }
    }
    // Find homes for everything being shuffled, in Java's order.
    for (resource, mut remaining) in shuffling {
        if reject_to_inventory {
            remaining -= insert_item(
                inventory,
                host,
                player_slots,
                &resource,
                remaining,
                Some(&window_data),
                tx,
            )?;
            if remaining == 0 {
                continue;
            }
        }
        for slot_index in 0..SLOTS_PER_WINDOW {
            let slot = window.input_slot(slot_index);
            if slot.resource().as_ref() == Some(&resource) {
                remaining -= slot.insert(&resource, remaining, host, tx, AutomationType::Manual)?;
                if remaining == 0 {
                    break;
                }
            }
        }
        if remaining == 0 {
            continue;
        }
        remaining -= store.add_item(host, tx, &resource, remaining)?;
        if remaining == 0 {
            continue;
        }
        if !reject_to_inventory {
            remaining -= insert_item(
                inventory,
                host,
                player_slots,
                &resource,
                remaining,
                Some(&window_data),
                tx,
            )?;
        }
        if remaining > 0 {
            // Abort the fill: some item has nowhere to go.
            return Ok(false);
        }
    }
    // The grid must match the recipe that asked for the fill.
    let input = window.as_crafting_input();
    Ok(recipes.matches(host, recipe, &input))
}

fn add_to(list: &mut Vec<(ItemResource, i32)>, resource: &ItemResource, amount: i32) {
    if let Some(entry) = list.iter_mut().find(|(item, _)| item == resource) {
        entry.1 += amount;
    } else {
        list.push((resource.clone(), amount));
    }
}

/// A player's inventory while a fill is planned (`BaseSimulatedInventory`): the counts it holds
/// and each slot's limit, so the shuffle can be tested without moving anything.
pub struct SimulatedInventory {
    items: Vec<Option<ItemResource>>,
    counts: Vec<i32>,
    limits: Vec<i32>,
}

impl SimulatedInventory {
    /// A simulation of `slots` slots, whose current contents `remaining` reports per index
    /// (`BaseSimulatedInventory`).
    pub fn new(
        slots: usize,
        mut contents: impl FnMut(usize) -> (Option<ItemResource>, i32),
        mut limit: impl FnMut(usize, Option<&ItemResource>) -> i32,
    ) -> Self {
        let mut items = Vec::with_capacity(slots);
        let mut counts = Vec::with_capacity(slots);
        let mut limits = Vec::with_capacity(slots);
        for index in 0..slots {
            let (resource, remaining) = contents(index);
            let (resource, remaining) = if remaining == 0 {
                (None, 0)
            } else {
                (resource, remaining)
            };
            limits.push(limit(index, resource.as_ref()));
            items.push(resource);
            counts.push(remaining);
        }
        Self {
            items,
            counts,
            limits,
        }
    }

    /// Tries to fit `amount` of `resource` into the simulated inventory, returning what did not
    /// fit (`shuffleItem`).
    pub fn shuffle_item(&mut self, resource: &ItemResource, amount: i32) -> i32 {
        if amount == 0 {
            return 0;
        }
        let mut amount = amount;
        for slot in 0..self.items.len() {
            let max = self.limits[slot];
            if self.counts[slot] < max && self.items[slot].as_ref() == Some(resource) {
                let placed = (max - self.counts[slot]).min(amount);
                self.counts[slot] += placed;
                amount -= placed;
                if amount == 0 {
                    return 0;
                }
            }
        }
        for slot in 0..self.items.len() {
            if self.items[slot].is_none() {
                let max = self.limits[slot];
                if max > 0 {
                    self.items[slot] = Some(resource.clone());
                    let placed = amount.min(max);
                    self.counts[slot] = placed;
                    amount -= placed;
                    if amount == 0 {
                        return 0;
                    }
                }
            }
        }
        amount
    }

    /// Shuffles every leftover into the simulation, returning what still needs the network
    /// (`shuffleInputs`); `None` when something does not fit and there is no network.
    pub fn shuffle_inputs(
        &mut self,
        leftovers: &[(ItemResource, i32)],
        has_frequency: bool,
    ) -> Option<Vec<(ItemResource, i32)>> {
        let mut still_left = Vec::new();
        for (resource, amount) in leftovers {
            let remaining = self.shuffle_item(resource, *amount);
            if remaining > 0 {
                if !has_frequency {
                    return None;
                }
                still_left.push((resource.clone(), remaining));
            }
        }
        Some(still_left)
    }
}

/// A source as the wire carries it: `(slot, used, uuid)` (`PacketQIOFillCraftingWindow`).
pub fn source_wire_form(source: &SingularItemTypeSource) -> (i8, i32, Option<u128>) {
    (source.slot_index(), source.used(), source.qio_source())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crafting::{CraftingInput, StoreHandle};
    use crate::drive::{QioDriveKey, QioDriveSlot, drive_stack_with};
    use crate::frequency::QioStore;
    use mekanism_api::resource::LargeResourceStack;
    use mekanism_components::qio::{DriveCapacity, DriveContents, DriveMetadata};
    use mod_api::prelude::*;
    use mod_api::{Identifier, ItemStack, Tag};
    use std::sync::Arc;

    struct AlwaysMatch;
    impl CraftingRecipes for AlwaysMatch {
        fn find(&self, _: &dyn mod_api::Host, _: &CraftingInput) -> Option<u64> {
            Some(1)
        }
        fn matches(&self, _: &dyn mod_api::Host, _: u64, _: &CraftingInput) -> bool {
            true
        }
        fn assemble(&self, _: &mut dyn ServerHost, _: u64, _: &CraftingInput) -> Option<ItemStack> {
            None
        }
        fn remaining(
            &self,
            _: &mut dyn ServerHost,
            _: u64,
            _: &CraftingInput,
        ) -> Vec<Option<ItemStack>> {
            vec![None; 9]
        }
        fn is_special(&self, _: &dyn mod_api::Host, _: u64) -> bool {
            false
        }
        fn slot_candidates(&self, _: &dyn mod_api::Host, _: u64, _: usize) -> Vec<ItemResource> {
            Vec::new()
        }
        fn player_can_use(&self, _: &dyn mod_api::Host, _: mod_api::PlayerRef, _: u64) -> bool {
            true
        }
        fn award(&self, _: &mut dyn ServerHost, _: mod_api::PlayerRef, _: u64) {}
    }

    struct EmptyPlayerInv;
    impl PlayerInventory for EmptyPlayerInv {
        fn stack(&self, _: &dyn mod_api::Host, _: usize) -> Option<ItemStack> {
            None
        }
        fn set_stack(
            &self,
            _: &mut dyn ServerHost,
            _: &TransactionContext,
            _: usize,
            _: Option<ItemStack>,
        ) -> Result<(), TransferError> {
            Ok(())
        }
    }

    #[test]
    fn server_fill_rejects_out_of_range_target_slot_and_nonpositive_counts_without_losing_items() {
        let mut host = mekanism_test_host::TestHost::default();
        let stone_id = Identifier::parse("minecraft:stone").unwrap();
        host.fake
            .registries
            .resolve_items([stone_id.clone()])
            .unwrap();
        host.fake.registries.item_component(
            "minecraft:stone",
            "minecraft:max_stack_size",
            Tag::Int(64),
        );
        let stone = ItemResource::of(&ItemStack::of(host.fake.item_key(&stone_id).unwrap()));

        let store = QioStore::new(Arc::new(crate::global_lookup::QioGlobalItemLookup::new()));
        let drive_res = drive_stack_with(
            &stone,
            DriveContents::EMPTY,
            DriveMetadata {
                count: 0,
                types: 0,
                capacity: DriveCapacity {
                    count: 100,
                    types: 4,
                },
            },
        )
        .unwrap();
        let drive_slot = QioDriveSlot::new(0, 0, 0);
        drive_slot
            .slot()
            .set_contents(LargeResourceStack::of(drive_res.clone(), 1).unwrap(), None)
            .unwrap();
        let level = host.fake.level.level();
        host.fake.level.block_entity([0, 64, 0]);
        let entity = host.block_entity(level, [0, 64, 0]).unwrap();
        store
            .add_drive(
                &mut host,
                QioDriveKey::new(entity, 0),
                drive_slot,
                &drive_res,
            )
            .unwrap();
        host.transaction(
            |host, tx| -> Result<(), mod_api::InvalidTransactionContext> {
                assert_eq!(store.mass_insert(host, tx, &stone, 10)?, 10);
                Ok(())
            },
        )
        .unwrap();
        let uuid = store.lookup().uuid_for_type(&stone).expect("stone uuid");

        let recipes = Arc::new(AlwaysMatch);
        let window = QioCraftingWindow::new(
            0,
            StoreHandle::fixed(Arc::clone(&store)),
            recipes.clone(),
            [[0, 0]; SLOTS_PER_WINDOW],
            [0, 0],
        );

        // Out-of-range target slot 9 must return Ok(false) and preserve all 10 stone in QIO.
        let bad_target = [(9_u8, vec![SingularItemTypeSource::network(uuid, 2)])];
        let result = host
            .transaction(|host, tx| -> Result<bool, TransferError> {
                let ok = server_fill(
                    host,
                    &window,
                    &EmptyPlayerInv,
                    &[],
                    recipes.as_ref(),
                    1,
                    &bad_target,
                    false,
                    tx,
                )?;
                Ok(ok)
            })
            .unwrap();
        assert!(!result);
        assert_eq!(store.stored(&stone), 10);

        // Negative source count must also refuse cleanly.
        let bad_count = [(0_u8, vec![SingularItemTypeSource::network(uuid, -1)])];
        let result = host
            .transaction(|host, tx| -> Result<bool, TransferError> {
                server_fill(
                    host,
                    &window,
                    &EmptyPlayerInv,
                    &[],
                    recipes.as_ref(),
                    1,
                    &bad_count,
                    false,
                    tx,
                )
            })
            .unwrap();
        assert!(!result);
        assert_eq!(store.stored(&stone), 10);
    }
}
