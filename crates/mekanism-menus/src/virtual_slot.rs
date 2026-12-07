// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `VirtualInventoryContainerSlot` and `VirtualCraftingOutputSlot` — the slots inside a popup window.
//!
//! A Mekanism menu's popup windows (side configuration, upgrade, transporter configuration, the QIO
//! crafting windows) hold slots that are only *there* while their window is selected: a slot whose
//! window is closed does not exist for the server (no shift-click target, no merge target) and is
//! hidden on the client. Their position is a supplier rather than a constant, because a window can
//! be dragged.
//!
//! The crafting window's output slot is a fake slot: nothing may be put in, a take returns a copy of
//! the result and asks the window to craft, and a shift-click crafts as much as the window allows
//! rather than as much as vanilla's loop would.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use mekanism_api::AutomationType;
use mekanism_api::resource::ResourceContainer;
use mekanism_inventory::{BasicInventorySlot, ContainerSlotType, SlotOverlay};
use mod_api::{Host, ItemResource, ItemStack, ServerHost, TransactionContext};

use crate::selected_window::SelectedWindowData;

/// The QIO crafting window a virtual output slot crafts in (`QIOCraftingWindow`).
///
/// It is the QIO package's (E16): the window owns the crafting grid, the result and the shift-click
/// policy, and the slot is its face in the menu. The port keeps the two questions the slot asks.
pub trait CraftingWindow: Send + Sync {
    /// Whether `player` may see and take this window's result (`canViewRecipe`).
    fn can_view_recipe(&self, host: &dyn Host, player: u128) -> bool;

    /// Crafts one menu take of `amount` into the player's inventory and returns what it made, or
    /// `None` when the craft failed (`performCraft(player, stack, amountCrafted)`).
    fn perform_craft(
        &self,
        host: &mut dyn ServerHost,
        player: u128,
        amount: i32,
    ) -> Option<ItemStack>;

    /// Crafts as much as the window allows into the given player inventory (`performCraft(player,
    /// hotBarSlots, mainInventorySlots)`): a shift-click on the output.
    fn perform_craft_into_inventory(&self, host: &mut dyn ServerHost, player: u128) -> bool;
}

/// A window's slot (`VirtualInventoryContainerSlot`): a machine slot whose existence and position
/// follow a selected window.
#[derive(Clone)]
pub struct VirtualSlot {
    slot: Arc<BasicInventorySlot>,
    window: SelectedWindowData,
    position: [i32; 2],
    overlay: Option<SlotOverlay>,
    slot_type: ContainerSlotType,
    can_merge: bool,
    crafting: Option<Arc<dyn CraftingWindow>>,
    /// The client's cached "can craft" answer (`canCraft`), which the server answers live.
    can_craft_cache: Arc<AtomicBool>,
    /// Stacks the crafting window has crafted since the last take (`amountCrafted`).
    amount_crafted: Arc<std::sync::atomic::AtomicI32>,
}

impl VirtualSlot {
    /// A window slot over a machine slot (`VirtualInventoryContainerSlot`'s constructor).
    pub fn new(
        slot: Arc<BasicInventorySlot>,
        window: SelectedWindowData,
        position: [i32; 2],
        overlay: Option<SlotOverlay>,
    ) -> Self {
        Self {
            slot,
            window,
            position,
            overlay,
            slot_type: ContainerSlotType::Ignored,
            can_merge: true,
            crafting: None,
            can_craft_cache: Arc::new(AtomicBool::new(false)),
            amount_crafted: Arc::new(std::sync::atomic::AtomicI32::new(0)),
        }
    }

    /// A crafting window's output slot (`VirtualCraftingOutputSlot`'s constructor): nothing may be
    /// put in, nothing may be merged into it, and a take asks the window to craft.
    pub fn crafting_output(
        slot: Arc<BasicInventorySlot>,
        window: SelectedWindowData,
        overlay: Option<SlotOverlay>,
        crafting: Arc<dyn CraftingWindow>,
    ) -> Self {
        Self {
            crafting: Some(crafting),
            can_merge: false,
            ..Self::new(slot, window, [0, 0], overlay)
        }
    }

    /// Moves the slot, as a dragged window does (`updatePosition`).
    pub fn set_position(&mut self, position: [i32; 2]) {
        self.position = position;
    }

    /// The slot's window.
    pub fn window(&self) -> SelectedWindowData {
        self.window
    }

    /// The machine slot behind it.
    pub fn inventory_slot(&self) -> &Arc<BasicInventorySlot> {
        &self.slot
    }

    /// The slot's GUI position, which follows its window.
    pub fn position(&self) -> [i32; 2] {
        self.position
    }

    /// The slot's role in the menu, which a window slot has as `IGNORED`.
    pub fn slot_type(&self) -> ContainerSlotType {
        self.slot_type
    }

    /// The overlay the client draws.
    pub fn slot_overlay(&self) -> Option<SlotOverlay> {
        self.overlay
    }

    /// Whether the slot exists for `window` (`exists`): only while its own window is the selected
    /// one.
    pub fn exists(&self, window: Option<&SelectedWindowData>) -> bool {
        window == Some(&self.window)
    }

    /// Whether a double-click may merge into the slot (`canMergeWith`); never for a crafting result.
    pub fn can_merge_with(&self) -> bool {
        self.can_merge
    }

    /// The stack the slot shows, which a crafting output hides from a player who cannot craft.
    pub fn stack(&self, host: &dyn Host) -> Option<ItemStack> {
        if self.is_crafting_output() && !self.can_craft(host, None) {
            return None;
        }
        self.slot.as_item_stack()
    }

    /// Whether the slot accepts `resource` (`mayPlace`); a crafting output accepts nothing.
    pub fn may_place(&self, host: &dyn Host, resource: &ItemResource) -> bool {
        if self.is_crafting_output() {
            return false;
        }
        if let Some(current) = self.slot.resource()
            && current != *resource
            && !self
                .slot
                .is_current_valid_for_extraction(AutomationType::Manual)
        {
            return false;
        }
        self.slot
            .is_valid_for_insertion(host, resource, AutomationType::Manual)
    }

    /// Whether a player may take from the slot (`mayPickup`).
    pub fn may_pickup(&self, host: &dyn Host) -> bool {
        if self.is_crafting_output() {
            return self.can_craft(host, None)
                && !self.slot.is_empty()
                && self
                    .slot
                    .is_current_valid_for_extraction(AutomationType::Manual);
        }
        !self.slot.is_empty()
            && self
                .slot
                .is_current_valid_for_extraction(AutomationType::Manual)
    }

    /// The stack limit for `resource` (`getMaxStackSize`).
    pub fn max_stack_size(&self, host: &dyn Host, resource: &ItemResource) -> i32 {
        self.slot.capacity_as_int(host, Some(resource))
    }

    /// Inserts inside `tx`; a crafting output takes nothing.
    pub fn insert(
        &self,
        host: &mut dyn ServerHost,
        resource: &ItemResource,
        amount: i32,
        tx: &TransactionContext,
    ) -> Result<i32, mekanism_api::resource::TransferError> {
        if self.is_crafting_output() {
            return Ok(0);
        }
        self.slot
            .insert(resource, amount, host, tx, AutomationType::Manual)
    }

    /// Extracts inside `tx`. A crafting output answers how many whole recipes `amount` covers,
    /// without changing the slot: the take (`remove`) is what crafts.
    pub fn extract(
        &self,
        host: &mut dyn ServerHost,
        resource: &ItemResource,
        amount: i32,
        tx: &TransactionContext,
    ) -> Result<i32, mekanism_api::resource::TransferError> {
        if self.is_crafting_output() {
            let Some(current) = self.slot.resource() else {
                return Ok(0);
            };
            if current != *resource {
                return Ok(0);
            }
            let per_recipe = self.slot.amount_as_int();
            if per_recipe <= 0 {
                return Ok(0);
            }
            return Ok((amount / per_recipe) * per_recipe);
        }
        self.slot
            .extract(resource, amount, host, tx, AutomationType::Manual)
    }

    /// Takes the crafting output (`remove`): a copy of the slot's stack, without crafting, and the
    /// amount that left is remembered so `on_take` can craft it.
    pub fn take_crafted(&self, amount: i32) -> Option<ItemStack> {
        if amount == 0 {
            return None;
        }
        let stack = self.slot.as_item_stack()?;
        self.amount_crafted
            .fetch_add(stack.count() as i32, Ordering::Relaxed);
        Some(stack)
    }

    /// The window crafts what was taken (`onTake`). Returns whether it crafted.
    pub fn on_take(&self, host: &mut dyn ServerHost, player: u128) -> bool {
        let Some(crafting) = self.crafting.clone() else {
            return false;
        };
        let amount = self.amount_crafted.swap(0, Ordering::Relaxed);
        crafting.perform_craft(host, player, amount).is_some()
    }

    /// A shift-click on the crafting output crafts as much as the window allows and reports that the
    /// move is finished (`shiftClickSlot`): vanilla's loop must not craft again for the stack that
    /// is left.
    pub fn shift_click(&self, host: &mut dyn ServerHost, player: u128) -> bool {
        let Some(crafting) = self.crafting.clone() else {
            return false;
        };
        crafting.perform_craft_into_inventory(host, player)
    }

    /// Whether the slot is a crafting window's output.
    pub fn is_crafting_output(&self) -> bool {
        self.crafting.is_some()
    }

    /// Whether `player` can craft here (`canCraft`): asked of the window on the server, and of the
    /// cached value the window's tracker synchronised on the client.
    pub fn can_craft(&self, host: &dyn Host, player: Option<u128>) -> bool {
        match (&self.crafting, player) {
            (Some(crafting), Some(player)) => crafting.can_view_recipe(host, player),
            _ => self.can_craft_cache.load(Ordering::Relaxed),
        }
    }

    /// Sets the client's cached answer, which the window's tracker writes (`addTrackers`).
    pub fn set_can_craft(&self, can_craft: bool) {
        self.can_craft_cache.store(can_craft, Ordering::Relaxed);
    }

    /// The cached answer, which the client's tracker reads.
    pub fn can_craft_cache(&self) -> bool {
        self.can_craft_cache.load(Ordering::Relaxed)
    }

    /// The stacks crafted since the last take (`amountCrafted`), for the take notice.
    pub fn amount_crafted(&self) -> i32 {
        self.amount_crafted.load(Ordering::Relaxed)
    }
}
