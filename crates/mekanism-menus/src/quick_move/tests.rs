// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `MekanismContainer.quickMoveStack` and its insertion helpers, against Mekanism's own order.

use std::sync::{Arc, Mutex};

use mekanism_inventory::BasicInventorySlot;
use mod_api::testing::FakeHost;
use mod_api::{HostTransaction, ItemResource, ItemStack};

use super::*;
use crate::selected_window::{SelectedWindowData, WindowType};
use crate::slot::{ArmorSlot, MenuSlot, PlayerInventory, PlayerSlot};
use crate::test_support::{item, machine_slot, refusing_slot};

/// The player's inventory of a test menu, with nothing but stacks in it.
struct TestInventory {
    stacks: Mutex<Vec<Option<ItemStack>>>,
    /// Inventory indices whose slot refuses everything, which stands in for an armour slot that
    /// only accepts its own piece.
    refuses: Vec<usize>,
    /// Inventory indices whose slot lets nothing go (`mayPickup` false), as the personal storage
    /// menu's locked hotbar slot does.
    locked: Vec<usize>,
}

impl TestInventory {
    fn new() -> Self {
        Self {
            stacks: Mutex::new(vec![None; 41]),
            refuses: Vec::new(),
            locked: Vec::new(),
        }
    }

    fn get(&self, index: usize) -> Option<ItemStack> {
        self.stacks.lock().unwrap()[index].clone()
    }

    fn put(&self, index: usize, stack: Option<ItemStack>) {
        self.stacks.lock().unwrap()[index] = stack;
    }

    fn refusing(mut self, indices: impl IntoIterator<Item = usize>) -> Self {
        self.refuses.extend(indices);
        self
    }

    fn locked(mut self, indices: impl IntoIterator<Item = usize>) -> Self {
        self.locked.extend(indices);
        self
    }

    /// Refuses every inventory slot, the way a menu whose only slots are its own behaves.
    fn refusing_all() -> Self {
        Self::new().refusing(0..41)
    }

    fn count(&self, index: usize) -> Option<u32> {
        self.get(index).map(|stack| stack.count())
    }
}

impl PlayerInventory for TestInventory {
    fn stack(&self, _host: &dyn mod_api::Host, index: usize) -> Option<ItemStack> {
        self.get(index)
    }

    fn set_stack(
        &self,
        _host: &mut dyn mod_api::ServerHost,
        _tx: &mod_api::TransactionContext,
        index: usize,
        stack: Option<ItemStack>,
    ) -> Result<(), mekanism_api::resource::TransferError> {
        self.put(index, stack);
        Ok(())
    }

    fn may_place(
        &self,
        _host: &dyn mod_api::Host,
        slot: &PlayerSlot,
        _resource: &ItemResource,
    ) -> bool {
        !self.refuses.contains(&slot.inventory_index)
    }

    fn may_pickup(&self, _host: &dyn mod_api::Host, slot: &PlayerSlot) -> bool {
        !self.locked.contains(&slot.inventory_index)
    }
}

/// A menu with the given machine slots and the player's inventory, laid out like a machine's.
fn menu(container: Vec<Arc<BasicInventorySlot>>) -> MenuSlots {
    let mut slots = MenuSlots::new();
    for slot in container {
        slots.add(MenuSlot::container(slot));
    }
    crate::container::add_player_inventory(&mut slots, crate::container::InventoryOffsets::BASE);
    slots
}

/// The menu index of the player slot showing inventory index `index`.
fn index_of(slots: &MenuSlots, index: usize) -> usize {
    slots
        .all()
        .iter()
        .position(|slot| {
            slot.player_slot()
                .is_some_and(|player| player.inventory_index == index)
        })
        .expect("the menu shows that slot")
}

#[test]
fn player_slot_inserts_only_up_to_the_incoming_stacks_component_limit() {
    // TransactionalSlot.java:37–51 applies getMaxStackSize to the incoming stack.
    let mut host = FakeHost::new();
    let inventory = TestInventory::new();
    let id = mod_api::ComponentId::new("minecraft:max_stack_size").unwrap();
    let resource = ItemResource::of(&item("minecraft:iron_ingot", 1))
        .with_component(&host, &id, mod_api::Tag::Int(3))
        .unwrap();
    let slot = MenuSlot::Player(PlayerSlot::hot_bar(0, [0, 0]));
    let moved = host
        .transaction(|host, tx| slot.insert(&inventory, host, &resource, 9, tx))
        .unwrap();
    assert_eq!(moved, 3);
    assert_eq!(inventory.count(0), Some(3));
}

#[test]
fn a_machine_slot_sends_its_stack_to_the_first_empty_hotbar_slot() {
    let mut host = FakeHost::new();
    let source = machine_slot("minecraft:iron_ingot", 64);
    let slots = menu(vec![Arc::clone(&source)]);
    let inventory = TestInventory::new();
    let moved = host
        .transaction(|host, tx| quick_move_stack(&inventory, host, &slots, 0, None, tx))
        .expect("the move succeeds")
        .expect("something moved");
    // Everything moved, and the hotbar comes before the main inventory in
    // `armor ++ hotBar ++ main`.
    assert_eq!(moved.count(), 64);
    assert_eq!(inventory.count(0), Some(64));
    assert_eq!(inventory.get(9), None);
    assert!(source.is_empty());
}

#[test]
fn a_machine_slot_tops_up_a_matching_stack_before_filling_an_empty_one() {
    let mut host = FakeHost::new();
    let source = machine_slot("minecraft:iron_ingot", 64);
    let slots = menu(vec![Arc::clone(&source)]);
    let inventory = TestInventory::new();
    // A main inventory slot already holds ten of them, and every other slot is empty.
    inventory.put(9, Some(item("minecraft:iron_ingot", 10)));
    let moved = host
        .transaction(|host, tx| quick_move_stack(&inventory, host, &slots, 0, None, tx))
        .expect("the move succeeds")
        .expect("something moved");
    // The matching pass tops the main slot up to 64, and the empty pass puts the remaining ten in
    // the hotbar: Java's `insertItem` runs both passes and takes what the first left.
    assert_eq!(moved.count(), 64);
    assert_eq!(inventory.count(9), Some(64));
    assert_eq!(inventory.count(0), Some(10));
    assert!(source.is_empty());
}

#[test]
fn a_player_slot_fills_a_partial_machine_slot_before_the_next_one() {
    let mut host = FakeHost::new();
    // The machine's first slot takes only 32, so the rest goes to the next one: a slot that accepts
    // less than it is offered never stops the pass.
    let small = BasicInventorySlot::at_capacity(32, |_, _| true, None, 0, 0);
    let other = BasicInventorySlot::at(None, 0, 0);
    let slots = menu(vec![Arc::clone(&small), Arc::clone(&other)]);
    let inventory = TestInventory::new();
    inventory.put(12, Some(item("minecraft:iron_ingot", 64)));
    let index = index_of(&slots, 12);
    let moved = host
        .transaction(|host, tx| quick_move_stack(&inventory, host, &slots, index, None, tx))
        .expect("the move succeeds")
        .expect("something moved");
    assert_eq!(moved.count(), 64);
    assert_eq!(small.amount_as_int(), 32);
    assert_eq!(other.amount_as_int(), 32);
    assert_eq!(inventory.get(12), None);
}

#[test]
fn a_player_slot_sends_its_stack_into_the_machine_first() {
    let mut host = FakeHost::new();
    let input = BasicInventorySlot::at(None, 0, 0);
    let slots = menu(vec![Arc::clone(&input)]);
    let inventory = TestInventory::new();
    // Inventory index 12 is the main inventory's second row, fourth slot.
    inventory.put(12, Some(item("minecraft:iron_ingot", 64)));
    let index = index_of(&slots, 12);
    let moved = host
        .transaction(|host, tx| quick_move_stack(&inventory, host, &slots, index, None, tx))
        .expect("the move succeeds")
        .expect("something moved");
    assert_eq!(moved.count(), 64);
    assert_eq!(input.amount_as_int(), 64);
    assert_eq!(inventory.get(12), None);
}

#[test]
fn a_player_slot_the_machine_refuses_goes_to_the_armour_slots_then_the_hotbar() {
    let mut host = FakeHost::new();
    let mut slots = menu(vec![refusing_slot()]);
    // A menu with an armour sidebar is the only one whose shift-click can target an armour slot.
    crate::container::add_armor_slots(&mut slots, -20, 67, 0);
    let inventory = TestInventory::new();
    inventory.put(12, Some(item("minecraft:iron_ingot", 64)));
    let index = index_of(&slots, 12);
    let moved = host
        .transaction(|host, tx| quick_move_stack(&inventory, host, &slots, index, None, tx))
        .expect("the move succeeds")
        .expect("something moved");
    // A main inventory slot goes to the armour slots first, and this test inventory's armour slots
    // accept anything, so the helmet (the first armour slot) takes it.
    assert_eq!(moved.count(), 64);
    assert_eq!(inventory.count(ArmorSlot::Head.inventory_index()), Some(64));
    assert_eq!(inventory.get(0), None);
}

#[test]
fn a_hotbar_slot_the_machine_refuses_goes_to_the_armour_slots_then_the_main_inventory() {
    let mut host = FakeHost::new();
    let mut slots = menu(vec![refusing_slot()]);
    crate::container::add_armor_slots(&mut slots, -20, 67, 0);
    // The armour slots refuse, so a hotbar stack lands in the first main inventory slot.
    let inventory = TestInventory::new().refusing([
        ArmorSlot::Head.inventory_index(),
        ArmorSlot::Chest.inventory_index(),
        ArmorSlot::Legs.inventory_index(),
        ArmorSlot::Feet.inventory_index(),
    ]);
    inventory.put(3, Some(item("minecraft:iron_ingot", 64)));
    let index = index_of(&slots, 3);
    let moved = host
        .transaction(|host, tx| quick_move_stack(&inventory, host, &slots, index, None, tx))
        .expect("the move succeeds")
        .expect("something moved");
    assert_eq!(moved.count(), 64);
    // A hotbar slot goes to the main inventory, index 9 first.
    assert_eq!(inventory.count(9), Some(64));
    assert_eq!(inventory.get(3), None);
}

#[test]
fn an_armour_slot_the_machine_refuses_goes_to_the_hotbar_then_the_main_inventory() {
    let mut host = FakeHost::new();
    let mut slots = menu(vec![refusing_slot()]);
    // A menu that shows the armour slots is the only one that can have an armour slot clicked.
    crate::container::add_armor_slots(&mut slots, -20, 67, 0);
    let inventory = TestInventory::new();
    let chest = ArmorSlot::Chest.inventory_index();
    inventory.put(chest, Some(item("minecraft:iron_ingot", 64)));
    let index = index_of(&slots, chest);
    let moved = host
        .transaction(|host, tx| quick_move_stack(&inventory, host, &slots, index, None, tx))
        .expect("the move succeeds")
        .expect("something moved");
    assert_eq!(moved.count(), 64);
    // `playerSlots` is the hotbar then the main inventory, so the hotbar's first empty slot wins.
    assert_eq!(inventory.count(0), Some(64));
}

#[test]
fn a_slot_whose_window_is_closed_is_not_a_quick_move_target() {
    let mut host = FakeHost::new();
    let window_slot = Arc::new(BasicInventorySlot::at(None, 0, 0));
    let mut slots = MenuSlots::new();
    slots.add(MenuSlot::Virtual(crate::virtual_slot::VirtualSlot::new(
        Arc::clone(&window_slot),
        SelectedWindowData::of(WindowType::Upgrade),
        [0, 0],
        None,
    )));
    crate::container::add_player_inventory(&mut slots, crate::container::InventoryOffsets::BASE);
    // Only the window's slot can take anything: every player slot refuses it.
    let inventory = TestInventory::refusing_all();
    inventory.put(12, Some(item("minecraft:iron_ingot", 8)));
    let index = index_of(&slots, 12);
    // With no window selected, the window's slot does not exist, so the stack stays put.
    let moved = host
        .transaction(|host, tx| quick_move_stack(&inventory, host, &slots, index, None, tx))
        .expect("the move succeeds");
    assert!(moved.is_none());
    assert!(window_slot.is_empty());
    assert_eq!(inventory.count(12), Some(8));
    // With the upgrade window open it is the first target.
    let upgrade = SelectedWindowData::of(WindowType::Upgrade);
    let moved = host
        .transaction(|host, tx| {
            quick_move_stack(&inventory, host, &slots, index, Some(&upgrade), tx)
        })
        .expect("the move succeeds")
        .expect("something moved");
    assert_eq!(moved.count(), 8);
    assert_eq!(window_slot.amount_as_int(), 8);
}

#[test]
fn a_slot_that_may_not_be_picked_up_moves_nothing() {
    let mut host = FakeHost::new();
    let slots = menu(vec![BasicInventorySlot::at(None, 0, 0)]);
    let inventory = TestInventory::new().locked([3]);
    inventory.put(3, Some(item("minecraft:iron_ingot", 5)));
    let index = index_of(&slots, 3);
    // `quick_move_stack` asks `mayPickup` itself, so a locked slot moves nothing rather than being
    // inserted from and then failing to be emptied.
    let moved = host
        .transaction(|host, tx| quick_move_stack(&inventory, host, &slots, index, None, tx))
        .expect("the move succeeds");
    assert!(moved.is_none());
    assert_eq!(inventory.count(3), Some(5));
    assert!(slots.get(0).unwrap().stack(&inventory, &host).is_none());
}
