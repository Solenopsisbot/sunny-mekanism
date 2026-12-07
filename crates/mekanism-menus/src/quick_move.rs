// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `MekanismContainer.quickMoveStack` and its insertion helpers — where a shift-clicked stack goes.
//!
//! The order is the whole behaviour, and Mekanism's is not vanilla's:
//!
//! - **From one of the machine's own slots** into the player's inventory: armour, then hotbar, then
//!   main inventory, filling matching stacks first and empty ones second.
//! - **From the player's inventory** into the machine's slots, matching stacks first; if nothing
//!   moved, again allowing empty ones; and only if the machine will not take any of it, on to the
//!   rest of the player's inventory: armour and offhand send it to the hotbar then the main
//!   inventory, a main slot sends it to the armour slots then the hotbar, and a hotbar slot sends it
//!   to the armour slots then the main inventory.
//!
//! Sunrise asks a mod menu this through `menu_quick_move`, which hands the part the clicked slot,
//! a copy of its stack and the menu's container slot count. This module is the body such a part
//! runs: it takes the menu's [`MenuSlots`], the player's inventory and the click's transaction, and
//! answers what moved.

use mekanism_api::resource::TransferError;
use mod_api::{ItemResource, ItemStack, ServerHost, TransactionContext};

use crate::selected_window::SelectedWindowData;
use crate::slot::{MenuSlot, PlayerInventory};

/// A menu's slots in menu order, with the role lists `quickMoveStack` moves between
/// (`MekanismContainer`'s `inventoryContainerSlots`, `armorSlots`, `mainInventorySlots`,
/// `hotBarSlots` and `offhandSlots`, over vanilla's slot list).
///
/// A slot joins the list its [`MenuSlot`] is: a machine slot is a container slot, a player slot is
/// the armour, main, hotbar or offhand slot its index names. The order inside each list is the
/// order the slots were added, which is what the two-pass insert walks.
#[derive(Default, Clone)]
pub struct MenuSlots {
    slots: Vec<MenuSlot>,
    container: Vec<usize>,
    armor: Vec<usize>,
    main: Vec<usize>,
    hot_bar: Vec<usize>,
    offhand: Vec<usize>,
}

impl MenuSlots {
    /// An empty menu.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a slot and classifies it (`MekanismContainer.addSlot`), returning its menu index.
    pub fn add(&mut self, slot: MenuSlot) -> usize {
        let index = self.slots.len();
        match &slot {
            MenuSlot::Container(_) | MenuSlot::Virtual(_) => self.container.push(index),
            MenuSlot::Player(player) => match player.kind {
                crate::slot::PlayerSlotKind::HotBar => self.hot_bar.push(index),
                crate::slot::PlayerSlotKind::Main => self.main.push(index),
                crate::slot::PlayerSlotKind::Armor(_) => self.armor.push(index),
                crate::slot::PlayerSlotKind::Offhand => self.offhand.push(index),
            },
        }
        self.slots.push(slot);
        index
    }

    /// Appends one of the machine's own slots (`addSlot(new InventoryContainerSlot(...))`).
    pub fn add_container(
        &mut self,
        slot: std::sync::Arc<mekanism_inventory::BasicInventorySlot>,
    ) -> usize {
        self.add(MenuSlot::container(slot))
    }

    /// The menu's slots in menu index order.
    pub fn all(&self) -> &[MenuSlot] {
        &self.slots
    }

    /// The slot at menu index `index`.
    pub fn get(&self, index: usize) -> Option<&MenuSlot> {
        self.slots.get(index)
    }

    /// How many slots the menu has.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Whether the menu has no slots.
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// The machine's own slots, in add order (`inventoryContainerSlots`).
    pub fn container(&self) -> Vec<MenuSlot> {
        self.pick(&self.container)
    }

    /// The armour slots, in add order (`armorSlots`).
    pub fn armor(&self) -> Vec<MenuSlot> {
        self.pick(&self.armor)
    }

    /// The main inventory slots, in add order (`mainInventorySlots`).
    pub fn main(&self) -> Vec<MenuSlot> {
        self.pick(&self.main)
    }

    /// The hotbar slots, in add order (`hotBarSlots`).
    pub fn hot_bar(&self) -> Vec<MenuSlot> {
        self.pick(&self.hot_bar)
    }

    /// The offhand slot, if the menu shows one (`offhandSlots`).
    pub fn offhand(&self) -> Vec<MenuSlot> {
        self.pick(&self.offhand)
    }

    /// The hotbar then the main inventory (`playerSlots`), which is where an armour or offhand slot
    /// sends a shift-clicked stack.
    pub fn player_slots(&self) -> Vec<MenuSlot> {
        let mut slots = self.hot_bar();
        slots.extend(self.main());
        slots
    }

    /// How many player inventory slots the menu shows (`getNumPlayerSlots`).
    pub fn num_player_slots(&self) -> usize {
        self.hot_bar.len() + self.main.len()
    }

    /// The player slot at player index `index`, hotbar first (`getPlayerSlot`).
    pub fn player_slot(&self, index: usize) -> Option<MenuSlot> {
        let hot_bar = self.hot_bar.len();
        let position = if index < hot_bar {
            self.hot_bar.get(index)
        } else {
            self.main.get(index - hot_bar)
        }?;
        self.slots.get(*position).cloned()
    }

    fn pick(&self, indices: &[usize]) -> Vec<MenuSlot> {
        indices
            .iter()
            .filter_map(|index| self.slots.get(*index).cloned())
            .collect()
    }
}

/// Inserts `resource` into `slots`, matching stacks first and empty slots second
/// (`MekanismContainer.insertItem`'s two-argument form).
#[allow(clippy::too_many_arguments)]
pub fn insert_item(
    inventory: &dyn PlayerInventory,
    host: &mut dyn ServerHost,
    slots: &[MenuSlot],
    resource: &ItemResource,
    amount: i32,
    window: Option<&SelectedWindowData>,
    tx: &TransactionContext,
) -> Result<i32, TransferError> {
    let mut inserted =
        insert_item_matching(inventory, host, slots, resource, amount, true, window, tx)?;
    inserted += insert_item_matching(
        inventory,
        host,
        slots,
        resource,
        amount - inserted,
        false,
        window,
        tx,
    )?;
    Ok(inserted)
}

/// Inserts `resource` into `slots` in one pass (`MekanismContainer.insertItem`).
///
/// `ignore_empty` is Java's flag with its name: `true` skips the slots that hold nothing, so the
/// pass only tops up stacks of the same item; `false` skips the slots that hold something, so the
/// pass only fills empty ones. A slot that does not exist for the selected window is skipped either
/// way. Each slot gets what is still left to insert, so a slot that takes part of it leaves the rest
/// for the ones after it.
#[allow(clippy::too_many_arguments)]
pub fn insert_item_matching(
    inventory: &dyn PlayerInventory,
    host: &mut dyn ServerHost,
    slots: &[MenuSlot],
    resource: &ItemResource,
    amount: i32,
    ignore_empty: bool,
    window: Option<&SelectedWindowData>,
    tx: &TransactionContext,
) -> Result<i32, TransferError> {
    let mut inserted = 0;
    if amount <= 0 {
        return Ok(0);
    }
    for slot in slots {
        let has_item = slot.has_item(inventory, &*host);
        if ignore_empty != has_item {
            // `ignoreEmpty != slot.hasItem()`: an empty slot is skipped when `ignore_empty` is set,
            // and a slot that holds something is skipped when it is not.
            continue;
        }
        if !slot.exists(window) {
            continue;
        }
        inserted += slot.insert(inventory, host, resource, amount - inserted, tx)?;
        if inserted == amount {
            break;
        }
    }
    Ok(inserted)
}

/// A shift-click on menu slot `index` (`MekanismContainer.quickMoveStack`).
///
/// Returns the stack that left the clicked slot, `None` when nothing moved. The caller has already
/// asked the clicked slot [`MenuSlot::may_pickup`], as vanilla does before `quickMoveStack`; a slot
/// that does not exist for the selected window moves nothing, which is how a closed popup window's
/// slots stay out of a shift-click.
///
/// The writes happen in `tx`, which the caller commits: a quick move that fails half way leaves
/// nothing behind, which is what Mekanism's `Transaction.openRoot()` around the whole move is for.
pub fn quick_move_stack(
    inventory: &dyn PlayerInventory,
    host: &mut dyn ServerHost,
    menu: &MenuSlots,
    index: usize,
    window: Option<&SelectedWindowData>,
    tx: &TransactionContext,
) -> Result<Option<ItemStack>, TransferError> {
    let Some(current) = menu.get(index) else {
        return Ok(None);
    };
    let Some(stack) = current.stack(inventory, &*host) else {
        return Ok(None);
    };
    if !current.exists(window) {
        return Ok(None);
    }
    if !current.may_pickup(inventory, &*host) {
        // Vanilla asks `mayPickup` before `quickMoveStack`; the port asks it again here because the
        // move inserts before it removes, so a slot that would refuse the removal afterwards would
        // duplicate its stack (see `docs/gaps/port-b9.md`).
        return Ok(None);
    }
    let resource = ItemResource::of(&stack);
    let amount = stack.count() as i32;

    let inserted = if current.is_container_slot() {
        // From one of the machine's own slots: armour, then hotbar, then main inventory, matching
        // stacks first and empty ones second.
        let mut targets = menu.armor();
        targets.extend(menu.hot_bar());
        targets.extend(menu.main());
        insert_item(inventory, host, &targets, &resource, amount, window, tx)?
    } else {
        // From the player's inventory: the machine's slots take it if it fits.
        let container = menu.container();
        let mut inserted = insert_item_matching(
            inventory, host, &container, &resource, amount, true, window, tx,
        )?;
        if inserted == 0 {
            inserted = insert_item_matching(
                inventory, host, &container, &resource, amount, false, window, tx,
            )?;
            if inserted == 0 {
                match current.player_slot().map(|slot| slot.kind) {
                    Some(crate::slot::PlayerSlotKind::Armor(_))
                    | Some(crate::slot::PlayerSlotKind::Offhand) => {
                        let targets = menu.player_slots();
                        inserted =
                            insert_item(inventory, host, &targets, &resource, amount, window, tx)?;
                    }
                    Some(crate::slot::PlayerSlotKind::Main) => {
                        inserted = insert_item(
                            inventory,
                            host,
                            &menu.armor(),
                            &resource,
                            amount,
                            window,
                            tx,
                        )?;
                        inserted += insert_item(
                            inventory,
                            host,
                            &menu.hot_bar(),
                            &resource,
                            amount - inserted,
                            window,
                            tx,
                        )?;
                    }
                    Some(crate::slot::PlayerSlotKind::HotBar) => {
                        inserted = insert_item(
                            inventory,
                            host,
                            &menu.armor(),
                            &resource,
                            amount,
                            window,
                            tx,
                        )?;
                        inserted += insert_item(
                            inventory,
                            host,
                            &menu.main(),
                            &resource,
                            amount - inserted,
                            window,
                            tx,
                        )?;
                    }
                    // A menu slot that is neither the machine's nor a player's does not exist.
                    None => {}
                }
            }
        }
        inserted
    };

    if inserted == 0 {
        return Ok(None);
    }
    // `transferSuccess`: the moved amount leaves the clicked slot, and the click's take notice
    // hears about it.
    let removed = current.remove(inventory, host, inserted, tx)?;
    Ok(removed)
}

#[cfg(test)]
mod tests;
