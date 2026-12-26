// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The server half of the QIO item viewer (`mekanism.common.inventory.container.QIOItemViewerContainer`
//! and the `qio_*` packets' handlers).
//!
//! Everything a player does in the viewer is a server-side item move:
//!
//! | Action | Java | Here |
//! |---|---|---|
//! | left/right/middle click a stored entry | `PacketQIOItemViewerSlotTake` | [`take`] |
//! | click with a held stack | `PacketQIOItemViewerSlotPlace` | [`place`] |
//! | shift-click a stored entry | `PacketQIOItemViewerSlotShiftTake` | [`shift_take`] |
//! | shift-click an inventory stack | `quickMoveStack` | [`quick_move`] |
//! | double-click a slot | `doDoubleClickTransfer` | [`double_click_transfer`] |
//! | clear a crafting window | `PacketQIOClearCraftingWindow` | [`clear_crafting_window`] |
//!
//! The viewer is a model, not a menu class: package B9 declares the menu type and its slots, and
//! the content crate's `MenuPart` calls these functions with the player's inventory and the
//! window the player has open. The mouse-button policy (left takes a stack, right half, middle
//! one) is the *client*'s ([`take_amount`] is the calculation both sides share).

use crate::crafting::{CraftingRecipes, MAX_CRAFTING_WINDOWS, QioCraftingWindow, StoreHandle};
use crate::crafting::{Rollback, commit};
use crate::frequency::QioStore;
use mekanism_api::resource::TransferError;
use mekanism_menus::quick_move::insert_item;
use mekanism_menus::selected_window::{SelectedWindowData, WindowType};
use mekanism_menus::slot::{MenuSlot, PlayerInventory};
use mod_api::{
    HostTransaction, ItemResource, ItemStack, PlayerRef, ServerHost, TransactionContext,
};
use std::sync::{Arc, Mutex};

/// ItemInstance.java:16 reads the resource's effective MAX_STACK_SIZE and defaults to one.
pub fn stack_size(host: &dyn mod_api::Host, resource: &ItemResource) -> i32 {
    static KEY: std::sync::OnceLock<Option<mod_api::ComponentId>> = std::sync::OnceLock::new();
    let value = KEY
        .get_or_init(|| mod_api::ComponentId::new("minecraft:max_stack_size"))
        .as_ref()
        .and_then(|key| resource.value(host, key));
    match value {
        Some(mod_api::Tag::Int(size)) if size > 0 => size,
        None => 1,
        Some(value) => {
            log::error!("invalid QIO item stack size {value:?}");
            0
        }
    }
}

/// The viewers' open/close and the stored item moves of one QIO network
/// (`QIOItemViewerContainer`'s server half).
pub struct QioItemViewer {
    /// The dashboard's network handle: Java's holder answers `getFrequency`, and a dashboard with
    /// no network has no viewer (`QIODashboardContainer` opens only with one).
    store: Arc<StoreHandle>,
    /// The network this viewer registered its player with (`openInventory`'s `getFrequency`), so
    /// the matching close retires that subscriber even when the dashboard has changed networks.
    registered: Mutex<Option<Arc<QioStore>>>,
    /// The dashboard's crafting windows, in window order.
    windows: Vec<Arc<QioCraftingWindow>>,
    shift_click_into_frequency: bool,
}

impl QioItemViewer {
    /// A viewer over the dashboard's `store` handle and `windows`
    /// (`QIOItemViewerContainer(..., craftingWindowHolder)`).
    pub fn new(
        store: Arc<StoreHandle>,
        windows: Vec<Arc<QioCraftingWindow>>,
        shift_click_into_frequency: bool,
    ) -> Self {
        assert_eq!(windows.len(), MAX_CRAFTING_WINDOWS);
        Self {
            store,
            registered: Mutex::new(None),
            windows,
            shift_click_into_frequency,
        }
    }

    /// The network it shows (`getFrequency`), `None` before the dashboard joined one.
    pub fn store(&self) -> Option<Arc<QioStore>> {
        self.store.get()
    }

    /// The window at `index` (`getCraftingWindow`).
    pub fn window(&self, index: usize) -> Option<&Arc<QioCraftingWindow>> {
        self.windows.get(index)
    }

    /// Registers `player` as watching the network (`openInventory`).
    pub fn open(&self, player: PlayerRef) {
        let Some(store) = self.store.get() else {
            return;
        };
        // One opening watches one network: an earlier registration on another network is retired.
        if let Some(previous) = self
            .registered
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace(Arc::clone(&store))
        {
            previous.close_item_viewer(player);
        }
        store.open_item_viewer(player);
    }

    /// Unregisters `player` from the network it opened on (`closeInventory`). A dashboard that
    /// changed networks in between must not retire the player from the new one.
    pub fn close(&self, player: PlayerRef) {
        let store = self
            .registered
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(store) = store {
            store.close_item_viewer(player);
        }
    }

    /// Which crafting window a selected window names, `None` when it is not a crafting window
    /// (`getSelectedCraftingGrid`).
    pub fn selected_crafting_grid(window: Option<SelectedWindowData>) -> Option<usize> {
        let window = window?;
        if window.window_type != WindowType::Crafting {
            return None;
        }
        let index = window.extra_data;
        (index >= 0 && (index as usize) < MAX_CRAFTING_WINDOWS).then_some(index as usize)
    }

    /// Takes up to `requested` of the network's `uuid` into the carried stack
    /// (`PacketQIOItemViewerSlotTake`).
    ///
    /// Nothing moves when the carried stack is another item or is already full, which is what
    /// keeps several packets sent before the first answer from voiding items.
    pub fn take(
        &self,
        host: &mut dyn ServerHost,
        carried: &mut Option<ItemStack>,
        uuid: u128,
        requested: i32,
    ) -> Result<(), TransferError> {
        let Some(store) = self.store() else {
            return Ok(());
        };
        let Some(item_type) = store.lookup().resolved_type_by_uuid(uuid) else {
            return Ok(());
        };
        let carried_count = carried.as_ref().map_or(0, ItemStack::count);
        let max_stack = stack_size(host, &item_type) as u32;
        let room = max_stack.saturating_sub(carried_count) as i32;
        let to_remove = requested.min(room);
        if to_remove <= 0 {
            return Ok(());
        }
        if let Some(stack) = carried.as_ref()
            && !item_type.matches(stack)
        {
            return Ok(());
        }
        let outcome = host.transaction(|host, tx| -> Result<(), Rollback> {
            let extracted = store.remove_by_type(host, tx, &item_type, to_remove)?;
            if extracted <= 0 {
                return Err(Rollback::Nothing);
            }
            match carried {
                Some(stack) => stack
                    .grow(extracted as u32)
                    .map_err(|_| Rollback::Nothing)?,
                None => {
                    *carried = item_type.to_stack(extracted as u32);
                    if carried.is_none() {
                        return Err(Rollback::Nothing);
                    }
                }
            }
            Ok(())
        });
        commit(outcome).map(|_| ())
    }

    /// Puts up to `count` of the carried stack into the network
    /// (`PacketQIOItemViewerSlotPlace`).
    pub fn place(
        &self,
        host: &mut dyn ServerHost,
        carried: &mut Option<ItemStack>,
        count: i32,
    ) -> Result<(), TransferError> {
        let Some(store) = self.store() else {
            return Ok(());
        };
        let Some(stack) = carried.clone() else {
            return Ok(());
        };
        if count <= 0 {
            return Ok(());
        }
        let item_type = ItemResource::of(&stack);
        let to_add = count.min(stack.count() as i32);
        let outcome = host.transaction(|host, tx| -> Result<(), Rollback> {
            let placed = store.add_item(host, tx, &item_type, to_add)?;
            if placed <= 0 {
                return Err(Rollback::Nothing);
            }
            *carried = stack.clone().shrink(placed as u32);
            Ok(())
        });
        commit(outcome).map(|_| ())
    }

    /// Shift-clicks a stored entry into the player's inventory
    /// (`PacketQIOItemViewerSlotShiftTake`): as much as fits, in menu slot order.
    pub fn shift_take(
        &self,
        host: &mut dyn ServerHost,
        inventory: &dyn PlayerInventory,
        player_slots: &[MenuSlot],
        window: Option<&SelectedWindowData>,
        uuid: u128,
    ) -> Result<(), TransferError> {
        let Some(store) = self.store() else {
            return Ok(());
        };
        Self::shift_take_from(&store, host, inventory, player_slots, window, uuid)
    }

    /// Transfers directly into player slots without requiring a writable crafting grid.
    pub fn shift_take_from(
        store: &Arc<QioStore>,
        host: &mut dyn ServerHost,
        inventory: &dyn PlayerInventory,
        player_slots: &[MenuSlot],
        window: Option<&SelectedWindowData>,
        uuid: u128,
    ) -> Result<(), TransferError> {
        let Some(item_type) = store.lookup().resolved_type_by_uuid(uuid) else {
            return Ok(());
        };
        let max_stack = stack_size(host, &item_type);
        let outcome = host.transaction(|host, tx| -> Result<(), Rollback> {
            let available = store.stored(&item_type).clamp(0, i64::from(max_stack)) as i32;
            let inserted = insert_item(
                inventory,
                host,
                player_slots,
                &item_type,
                available,
                window,
                tx,
            )?;
            if inserted > 0 && store.remove_by_type(host, tx, &item_type, inserted)? == inserted {
                Ok(())
            } else {
                Err(Rollback::Nothing)
            }
        });
        commit(outcome).map(|_| ())
    }

    /// Shift-clicks a menu slot (`quickMoveStack`'s "into the GUI" half).
    ///
    /// With `shift_click_into_frequency` set, the network is tried first and the open crafting
    /// window second; otherwise the window goes first. A stack that is the window's own output
    /// always goes to the network, never back into the grid.
    ///
    /// Returns the slot's new stack, `None` when nothing moved.
    pub fn quick_move(
        &self,
        host: &mut dyn ServerHost,
        inventory: &dyn PlayerInventory,
        _player_slots: &[MenuSlot],
        slot: &MenuSlot,
        window: Option<SelectedWindowData>,
    ) -> Result<Option<ItemStack>, TransferError> {
        let Some(store) = self.store() else {
            return Ok(None);
        };
        let Some(stack) = slot.stack(inventory, host) else {
            return Ok(None);
        };
        let resource = ItemResource::of(&stack);
        let crafting_grid = Self::selected_crafting_grid(window);
        let outcome = host.transaction(|host, tx| -> Result<Option<ItemStack>, Rollback> {
            for to_frequency in [
                self.shift_click_into_frequency,
                !self.shift_click_into_frequency,
            ] {
                let inserted = if to_frequency {
                    store.add_item(host, tx, &resource, stack.count() as i32)?
                } else {
                    self.try_transfer_to_window(
                        host,
                        inventory,
                        stack.count() as i32,
                        &resource,
                        crafting_grid,
                        window,
                        tx,
                    )?
                };
                if inserted > 0 {
                    return Ok(slot_after_take(&stack, inserted));
                }
            }
            Err(Rollback::Nothing)
        });
        commit(outcome).map(Option::flatten)
    }

    #[allow(clippy::too_many_arguments)]
    fn try_transfer_to_window(
        &self,
        host: &mut dyn ServerHost,
        inventory: &dyn PlayerInventory,
        held: i32,
        resource: &ItemResource,
        crafting_grid: Option<usize>,
        window: Option<SelectedWindowData>,
        tx: &TransactionContext,
    ) -> Result<i32, TransferError> {
        let Some(crafting_grid) = crafting_grid else {
            return Ok(0);
        };
        let Some(crafting_window) = self.window(crafting_grid) else {
            return Ok(0);
        };
        if crafting_window.is_output(resource) {
            // Shift-clicking the output sends it to the network, not back into the grid.
            return Ok(0);
        }
        let grid_slots: Vec<MenuSlot> = (0..crate::crafting::SLOTS_PER_WINDOW)
            .map(|index| MenuSlot::container(Arc::clone(crafting_window.input_slot(index))))
            .collect();
        insert_item(
            inventory,
            host,
            &grid_slots,
            resource,
            held,
            window.as_ref(),
            tx,
        )
    }

    /// Double-click transfer: every stack of the last clicked item in the main inventory then the
    /// hotbar goes into the network (`doDoubleClickTransfer`).
    pub fn double_click_transfer(
        &self,
        host: &mut dyn ServerHost,
        inventory: &dyn PlayerInventory,
        main: &[MenuSlot],
        hot_bar: &[MenuSlot],
        last_stack: &ItemStack,
    ) -> Result<(), TransferError> {
        let Some(store) = self.store() else {
            return Ok(());
        };
        let resource = ItemResource::of(last_stack);
        let outcome = host.transaction(|host, tx| -> Result<(), Rollback> {
            for slot in main.iter().chain(hot_bar.iter()) {
                if let Some(stack) = slot.stack(inventory, host)
                    && resource.matches(&stack)
                {
                    store.add_item(host, tx, &resource, stack.count() as i32)?;
                }
            }
            Ok(())
        });
        commit(outcome).map(|_| ())
    }

    /// Handles a result click in the selected crafting window, before the engine moves its
    /// displayed output. The window delivers one whole craft to the player's live cursor.
    pub fn take_crafting_result(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        selected: Option<SelectedWindowData>,
        inventory: &dyn PlayerInventory,
        player_slots: &[MenuSlot],
    ) -> bool {
        Self::selected_crafting_grid(selected)
            .and_then(|index| self.window(index))
            .is_some_and(|window| window.take_result(host, player, inventory, player_slots))
    }

    /// Empties a crafting window (`PacketQIOClearCraftingWindow`).
    pub fn clear_crafting_window(
        &self,
        host: &mut dyn ServerHost,
        window: usize,
        to_player_inv: bool,
        inventory: &dyn PlayerInventory,
        player_slots: &[MenuSlot],
    ) -> Result<(), TransferError> {
        let Some(crafting_window) = self.window(window) else {
            return Ok(());
        };
        crafting_window.empty_to(host, to_player_inv, inventory, player_slots, None)
    }

    /// Whether a shift-click goes into the network first (`shiftClickIntoFrequency`).
    pub const fn shift_click_into_frequency(&self) -> bool {
        self.shift_click_into_frequency
    }

    /// Runs a recipe fill (`fill_qio`): see [`crate::crafting::transfer_items`].
    #[allow(clippy::too_many_arguments)]
    pub fn fill(
        &self,
        host: &mut dyn ServerHost,
        crafting_grid: usize,
        inventory: &dyn PlayerInventory,
        player_slots: &[MenuSlot],
        recipes: &dyn CraftingRecipes,
        recipe: u64,
        targets: &[(u8, Vec<crate::transfer::SingularItemTypeSource>)],
        reject_to_inventory: bool,
    ) -> Result<bool, TransferError> {
        let Some(window) = self.window(crafting_grid) else {
            return Ok(false);
        };
        let outcome = host.transaction(|host, tx| -> Result<(), Rollback> {
            let committed = crate::crafting::transfer_items(
                host,
                window,
                inventory,
                player_slots,
                recipes,
                recipe,
                targets,
                reject_to_inventory,
                tx,
            )?;
            if committed {
                Ok(())
            } else {
                Err(Rollback::Nothing)
            }
        });
        commit(outcome).map(|value| value.is_some())
    }
}

/// What is left in a slot after `taken` of its stack moved (`transferSuccess`).
fn slot_after_take(stack: &ItemStack, taken: i32) -> Option<ItemStack> {
    stack.clone().shrink(taken as u32)
}

/// How much one click takes from a stored entry (`onClick`'s left/right/middle policy).
///
/// Left takes a stack, right half of one (at least one), middle a single item; the amount is
/// capped at the item's stack size, with at least one when anything is stored.
pub fn take_amount(stored: i64, max_stack: i32, button: MouseButton) -> i32 {
    let max = stored.clamp(0, i64::from(i32::MAX)) as i32;
    if max <= 0 {
        return 0;
    }
    let cap = max.min(max_stack.max(1));
    match button {
        MouseButton::Left => cap,
        MouseButton::Middle => 1,
        MouseButton::Right => (cap / 2).max(1),
    }
}

/// The mouse button a take is for (`InputConstants.MOUSE_BUTTON_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    /// Button 0.
    Left,
    /// Button 1.
    Right,
    /// Button 2.
    Middle,
}

/// The appended player slots in this opening. Use their menu places so the engine checks
/// the same backing and pickup/placement rules as an ordinary click.
pub struct ViewerInventory {
    menu: mod_api::MenuRef,
    indices: [Option<usize>; 36],
    pub slots: Vec<MenuSlot>,
}

impl ViewerInventory {
    pub fn new(host: &dyn mod_api::Host, menu: mod_api::MenuRef) -> Option<Self> {
        use mekanism_menus::slot::PlayerSlot;
        let mut indices = [None; 36];
        let mut slots = Vec::new();
        for slot in 0..menu.slot_count(host)? {
            if let Some(mod_api::MenuSlotBacking::Player(index)) = menu.slot_backing(host, slot)
                && let Some(at) = indices.get_mut(index)
            {
                *at = Some(slot);
                slots.push(MenuSlot::Player(if index < 9 {
                    PlayerSlot::hot_bar(index, [0, 0])
                } else {
                    PlayerSlot::main(index, [0, 0])
                }));
            }
        }
        Some(Self {
            menu,
            indices,
            slots,
        })
    }
}

impl PlayerInventory for ViewerInventory {
    fn stack(&self, host: &dyn mod_api::Host, index: usize) -> Option<ItemStack> {
        self.menu
            .slot(host, self.indices.get(index).copied().flatten()?)
            .flatten()
    }

    fn may_place(
        &self,
        host: &dyn mod_api::Host,
        slot: &mekanism_menus::slot::PlayerSlot,
        item: &ItemResource,
    ) -> bool {
        self.indices[slot.inventory_index]
            .and_then(|i| self.menu.slot_holds(host, i, item.as_stack()))
            .is_some_and(|limit| limit > 0)
    }

    fn may_pickup(
        &self,
        host: &dyn mod_api::Host,
        slot: &mekanism_menus::slot::PlayerSlot,
    ) -> bool {
        self.indices[slot.inventory_index].and_then(|i| self.menu.slot_gives(host, i)) == Some(true)
    }

    fn set_stack(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        stack: Option<ItemStack>,
    ) -> Result<(), TransferError> {
        let slot = self
            .indices
            .get(index)
            .copied()
            .flatten()
            .ok_or(TransferError::InvalidTransaction)?;
        let before = self
            .menu
            .slot(host, slot)
            .ok_or(TransferError::InvalidTransaction)?;
        let place = mod_api::ItemPlace::MenuSlot {
            menu: self.menu,
            slot,
        };
        let before_count = before.as_ref().map_or(0, ItemStack::count);
        let after_count = stack.as_ref().map_or(0, ItemStack::count);
        if let (Some(old), Some(new)) = (&before, &stack)
            && !ItemResource::of(old).matches(new)
        {
            return Err(TransferError::InvalidTransaction);
        }
        let (moved, wanted) = if before_count > after_count {
            let n = before_count - after_count;
            (
                place.extract(host, tx, &ItemResource::of(before.as_ref().unwrap()), n),
                n,
            )
        } else if after_count > before_count {
            let n = after_count - before_count;
            (
                place.insert(host, tx, &ItemResource::of(stack.as_ref().unwrap()), n),
                n,
            )
        } else {
            return Ok(());
        };
        match moved {
            Ok(actual) if actual == wanted => Ok(()),
            _ => Err(TransferError::InvalidTransaction),
        }
    }
}
