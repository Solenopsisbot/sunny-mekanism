// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `common/inventory/container/slot` — the slots a Mekanism menu is made of.
//!
//! Mekanism subclasses vanilla's `Slot` three ways. `TransactionalSlot` is a plain slot whose writes
//! are journaled so a failed multi-slot move rolls back, and it has three marker subclasses
//! (`MainInventorySlot`, `HotBarSlot`, `OffhandSlot`) plus `ArmorSlot`, so `quickMoveStack` can tell
//! where a shift-clicked stack came from. `InventoryContainerSlot` wraps one of the machine's own
//! [`BasicInventorySlot`]s, with the slot type, overlay and warnings B8 keeps on that slot, and
//! `InventoryContainerResultSlot` adds the take bookkeeping vanilla's `ResultSlot` has.
//!
//! The port keeps those shapes as one enum, [`MenuSlot`], because a menu's slot list mixes them and
//! `quickMoveStack` needs to ask any of them the same questions. A slot is the storage it shows:
//! writes go through the machine's slot (or the player's inventory) inside the click's transaction,
//! so a move that fails half way rolls back with the click.

use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

use mekanism_api::AutomationType;
use mekanism_api::resource::{LargeResourceStack, ResourceContainer, TransferError};
use mekanism_inventory::{BasicInventorySlot, ContainerSlotType, SlotOverlay};
use mod_api::{Host, ItemResource, ItemStack, ServerHost, TransactionContext};

use crate::selected_window::SelectedWindowData;
use crate::virtual_slot::VirtualSlot;

pub use mekanism_inventory::WarningAdder;

/// Which piece of armour a menu's armour slot shows (`EquipmentSlot` order, feet to head, is the
/// vanilla inventory's order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmorSlot {
    /// The boots slot, inventory index 36.
    Feet,
    /// The leggings slot, inventory index 37.
    Legs,
    /// The chestplate slot, inventory index 38.
    Chest,
    /// The helmet slot, inventory index 39.
    Head,
}

impl ArmorSlot {
    /// The armour slots from the helmet down, which is the order a menu lays them out
    /// (`MekanismContainer.addArmorSlots`'s loop).
    pub const TOP_DOWN: [Self; 4] = [Self::Head, Self::Chest, Self::Legs, Self::Feet];

    /// The vanilla inventory index the slot shows (`Inventory`'s armour range is 36..40, feet first).
    pub const fn inventory_index(self) -> usize {
        match self {
            Self::Feet => 36,
            Self::Legs => 37,
            Self::Chest => 38,
            Self::Head => 39,
        }
    }

    /// The empty-slot texture name the client draws (`InventoryMenu.EMPTY_ARMOR_SLOT_*`).
    pub const fn empty_texture(self) -> &'static str {
        match self {
            Self::Feet => "minecraft:container/slot/boots",
            Self::Legs => "minecraft:container/slot/leggings",
            Self::Chest => "minecraft:container/slot/chestplate",
            Self::Head => "minecraft:container/slot/helmet",
        }
    }
}

/// A player inventory slot a menu shows (`MainInventorySlot`, `HotBarSlot`, `ArmorSlot`,
/// `OffhandSlot`).
///
/// The kind is what `quickMoveStack` reads to decide where a shift-clicked stack may go next; the
/// index is the vanilla `Inventory` index the slot shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerSlotKind {
    /// A hotbar slot, `0..9`.
    HotBar,
    /// A main inventory slot, `9..36`.
    Main,
    /// An armour slot, `36..40`.
    Armor(ArmorSlot),
    /// The offhand slot, `40`.
    Offhand,
}

impl PlayerSlotKind {
    /// The vanilla inventory index this kind is at, ignoring the exact hotbar or main slot.
    pub const fn inventory_index(self) -> usize {
        match self {
            Self::HotBar => 0,
            Self::Main => 9,
            Self::Armor(armor) => armor.inventory_index(),
            Self::Offhand => 40,
        }
    }
}

/// One of the player's inventory slots, as a menu shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerSlot {
    /// What the slot is, which decides its quick-move targets.
    pub kind: PlayerSlotKind,
    /// Its vanilla `Inventory` index.
    pub inventory_index: usize,
    /// Its GUI position in the menu (`Slot.x`/`Slot.y`).
    pub position: [i32; 2],
}

impl PlayerSlot {
    /// A hotbar slot showing inventory index `index` at `position` (`HotBarSlot`).
    pub const fn hot_bar(index: usize, position: [i32; 2]) -> Self {
        Self {
            kind: PlayerSlotKind::HotBar,
            inventory_index: index,
            position,
        }
    }

    /// A main inventory slot showing inventory index `index` at `position` (`MainInventorySlot`).
    pub const fn main(index: usize, position: [i32; 2]) -> Self {
        Self {
            kind: PlayerSlotKind::Main,
            inventory_index: index,
            position,
        }
    }

    /// An armour slot at `position` (`ArmorSlot`).
    pub const fn armor(armor: ArmorSlot, position: [i32; 2]) -> Self {
        Self {
            kind: PlayerSlotKind::Armor(armor),
            inventory_index: armor.inventory_index(),
            position,
        }
    }

    /// The offhand slot at `position` (`OffhandSlot`).
    pub const fn offhand(position: [i32; 2]) -> Self {
        Self {
            kind: PlayerSlotKind::Offhand,
            inventory_index: 40,
            position,
        }
    }

    /// Whether the slot is one of the player's own (rather than the machine's), which is what
    /// `quickMoveStack` branches on.
    pub const fn is_player_slot(self) -> bool {
        true
    }
}

/// The player's inventory as a menu's player slots see it (vanilla's `Inventory`).
///
/// Sunrise's player inventory is not an object a menu holds: it is reached through the host's
/// `ENTITY_ITEMS`, and the menu's player slots are the engine's. The port still needs the shape,
/// because a Mekanism menu's `quickMoveStack` moves stacks into it and its player slots' rules
/// (armour placement, the hotbar lock a personal storage adds) are part of the move.
pub trait PlayerInventory: Send + Sync {
    /// The stack in inventory index `index` (vanilla indices: `0..9` hotbar, `9..36` main,
    /// `36..40` armour from feet to head, `40` offhand).
    fn stack(&self, host: &dyn Host, index: usize) -> Option<ItemStack>;

    /// Replaces the stack in inventory index `index`; `None` empties it.
    fn set_stack(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        stack: Option<ItemStack>,
    ) -> Result<(), TransferError>;

    /// The slot's limit for `resource` (`Slot.getMaxStackSize`), which for the player's inventory is
    /// the item's own stack size.
    fn max_stack_size(&self, host: &dyn Host, _slot: &PlayerSlot, resource: &ItemResource) -> i32 {
        static MAX_STACK_SIZE: std::sync::LazyLock<Option<mod_api::ComponentId>> =
            std::sync::LazyLock::new(|| mod_api::ComponentId::new("minecraft:max_stack_size"));
        // TransactionalSlot.java:37–47 reads the effective component of the stack being inserted.
        match MAX_STACK_SIZE
            .as_ref()
            .and_then(|id| resource.value(host, id))
        {
            Some(mod_api::Tag::Int(size)) if size > 0 => size,
            None if resource.item().id(host).is_some() => 1, // ItemStack.getMaxStackSize with the component removed.
            _ => {
                log::error!(
                    "mekanism: unavailable or invalid stack limit for {:?}",
                    resource.item()
                );
                0
            }
        }
    }

    /// Whether the slot accepts `resource` (`Slot.mayPlace`): the player's inventory accepts
    /// anything, which is what a plain `TransactionalSlot` does. An armour slot overrides this with
    /// vanilla's `ItemStack.canEquip`, which is why the slot is passed.
    fn may_place(&self, _host: &dyn Host, _slot: &PlayerSlot, _resource: &ItemResource) -> bool {
        true
    }

    /// Whether the slot lets its stack go (`Slot.mayPickup`), which a menu can refuse to lock a
    /// slot, as the personal storage menu does for the hotbar slot it was opened from.
    fn may_pickup(&self, _host: &dyn Host, _slot: &PlayerSlot) -> bool {
        true
    }
}

/// A hook that runs after a player took a stack out of a result slot
/// (`InventoryContainerResultSlot`'s `onTakeCheck`).
pub type OnTakeCheck = Arc<dyn Fn(&mut dyn ServerHost, u128) + Send + Sync>;

/// The menu's own slot wrapping one of its inventory slots (`InventoryContainerSlot`).
///
/// The slot type, overlay, recipe flag and warnings are the [`BasicInventorySlot`]'s own, which is
/// where B8 keeps the menu metadata Java keeps on the container slot.
#[derive(Clone)]
pub struct ContainerSlot {
    slot: Arc<BasicInventorySlot>,
    /// Runs when the last stack leaves this slot (`onTakeCheck`), on result slots only.
    on_take_check: Option<OnTakeCheck>,
    /// Stacks removed since the last take notice (`removeCount`), for the crafted-count bookkeeping.
    remove_count: Arc<AtomicI32>,
}

impl ContainerSlot {
    /// Wraps a menu slot's inventory slot (`InventoryContainerSlot`'s constructor, i.e. a
    /// `BasicInventorySlot`'s `createContainerSlot`).
    pub fn new(slot: Arc<BasicInventorySlot>) -> Self {
        Self {
            slot,
            on_take_check: None,
            remove_count: Arc::new(AtomicI32::new(0)),
        }
    }

    /// A result slot: same storage rules, plus the take notice
    /// (`InventoryContainerResultSlot`'s constructor).
    pub fn result(slot: Arc<BasicInventorySlot>, on_take_check: Option<OnTakeCheck>) -> Self {
        Self {
            slot,
            on_take_check,
            remove_count: Arc::new(AtomicI32::new(0)),
        }
    }

    /// The machine's inventory slot behind the menu slot (`getInventorySlot`).
    pub fn inventory_slot(&self) -> &Arc<BasicInventorySlot> {
        &self.slot
    }

    /// The slot's role in the menu (`getSlotType`).
    pub fn slot_type(&self) -> ContainerSlotType {
        self.slot.slot_type()
    }

    /// The overlay the client draws over the empty slot (`getSlotOverlay`).
    pub fn slot_overlay(&self) -> Option<SlotOverlay> {
        self.slot.slot_overlay()
    }

    /// Whether the slot feeds a recipe (`isRecipeCraftingSlot`), which the menu uses to answer a
    /// recipe viewer's transfer.
    pub fn is_recipe_crafting_slot(&self) -> bool {
        self.slot.is_recipe_crafting_slot()
    }

    /// The warnings this slot raises (`addWarnings`), if it tracks any.
    pub fn warning_adder(&self) -> Option<WarningAdder> {
        self.slot.warning_adder()
    }

    /// The slot's GUI position (`x`/`y`).
    pub fn position(&self) -> [i32; 2] {
        [self.slot.gui_x(), self.slot.gui_y()]
    }

    /// The stack the slot shows.
    pub fn stack(&self, _host: &dyn Host) -> Option<ItemStack> {
        self.slot.as_item_stack()
    }

    /// Whether the slot's contents could be put into `resource`'s place (`mayPlace`): an empty slot
    /// accepts anything it may be filled with, and a slot holding something else only if the
    /// current contents may be taken out first.
    pub fn may_place(&self, host: &dyn Host, resource: &ItemResource) -> bool {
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

    /// Whether a player may take from the slot (`mayPickup`): it holds something that manual
    /// extraction allows.
    pub fn may_pickup(&self, _host: &dyn Host) -> bool {
        !self.slot.is_empty()
            && self
                .slot
                .is_current_valid_for_extraction(AutomationType::Manual)
    }

    /// The stack limit for `resource` (`getMaxStackSize`), which is the slot's capacity capped at
    /// the item's own stack size.
    pub fn max_stack_size(&self, host: &dyn Host, resource: &ItemResource) -> i32 {
        self.slot.capacity_as_int(host, Some(resource))
    }

    /// The slot's contents as a large resource stack (`asStack`), for a menu that reads the whole
    /// amount rather than a vanilla stack.
    pub fn large_stack(&self) -> LargeResourceStack<ItemResource> {
        self.slot.as_stack()
    }

    /// Inserts inside `tx` (`insert`, with `AutomationType.MANUAL`).
    pub fn insert(
        &self,
        host: &mut dyn ServerHost,
        resource: &ItemResource,
        amount: i32,
        tx: &TransactionContext,
    ) -> Result<i32, TransferError> {
        self.slot
            .insert(resource, amount, host, tx, AutomationType::Manual)
    }

    /// Extracts inside `tx` (`extract`, with `AutomationType.MANUAL`).
    ///
    /// Java does not call `mayPickup` here; it trusts the caller, which vanilla's click always
    /// checks first.
    pub fn extract(
        &self,
        host: &mut dyn ServerHost,
        resource: &ItemResource,
        amount: i32,
        tx: &TransactionContext,
    ) -> Result<i32, TransferError> {
        self.slot
            .extract(resource, amount, host, tx, AutomationType::Manual)
    }

    /// Notes that `amount` left the slot (`remove`'s counter).
    pub fn note_removed(&self, amount: i32) -> i32 {
        let amount = amount.max(0);
        self.remove_count.fetch_add(amount, Ordering::Relaxed) + amount
    }

    /// The stacks removed since the last take (`removeCount` before a reset).
    pub fn removed_count(&self) -> i32 {
        self.remove_count.load(Ordering::Relaxed)
    }

    /// Runs the take notice (`checkTakeAchievements`): a result slot's own hook, then the counter
    /// resets. Vanilla's `ItemStack.onCraftedBy`, which awards the item statistics and the recipe
    /// advancement, is the caller's: it needs the player's advancement and statistic handles, which
    /// are not menu state (see `docs/gaps/port-b9.md`).
    pub fn check_take_achievements(&self, host: &mut dyn ServerHost, player: u128) {
        if let Some(check) = self.on_take_check.clone() {
            check(host, player);
        }
        self.remove_count.store(0, Ordering::Relaxed);
    }
}

/// A slot of a Mekanism menu (`ITransactionalSlot`, plus the player inventory markers).
#[derive(Clone)]
pub enum MenuSlot {
    /// One of the menu's own slots (`InventoryContainerSlot`).
    Container(ContainerSlot),
    /// A window's slot whose position and existence follow the selected window
    /// (`VirtualInventoryContainerSlot`).
    Virtual(VirtualSlot),
    /// A player inventory slot.
    Player(PlayerSlot),
}

impl MenuSlot {
    /// A menu slot wrapping its inventory slot (`IInventorySlot.createContainerSlot`), `None` for a
    /// slot that never appears in a menu (`ContainerSlotType.IGNORED` is a menu type, not a
    /// reason to hide one; this is for the slots Java's `createContainerSlot` refuses).
    pub fn container(slot: Arc<BasicInventorySlot>) -> Self {
        Self::Container(ContainerSlot::new(slot))
    }

    /// Whether this is one of the machine's own slots (`instanceof InventoryContainerSlot`), which
    /// is where a shift-clicked stack came from if it did not come from the player's inventory.
    pub const fn is_container_slot(&self) -> bool {
        matches!(self, Self::Container(_) | Self::Virtual(_))
    }

    /// The player slot's kind, for a slot that is one.
    pub const fn player_slot(&self) -> Option<PlayerSlot> {
        match self {
            Self::Player(slot) => Some(*slot),
            _ => None,
        }
    }

    /// The menu's GUI position of the slot.
    pub fn position(&self) -> [i32; 2] {
        match self {
            Self::Container(slot) => slot.position(),
            Self::Virtual(slot) => slot.position(),
            Self::Player(slot) => slot.position,
        }
    }

    /// The slot's role in the menu.
    pub fn slot_type(&self) -> ContainerSlotType {
        match self {
            Self::Container(slot) => slot.slot_type(),
            Self::Virtual(slot) => slot.slot_type(),
            Self::Player(_) => ContainerSlotType::Normal,
        }
    }

    /// The overlay drawn over an empty slot, if any.
    pub fn slot_overlay(&self) -> Option<SlotOverlay> {
        match self {
            Self::Container(slot) => slot.slot_overlay(),
            Self::Virtual(slot) => slot.slot_overlay(),
            Self::Player(_) => None,
        }
    }

    /// Whether the slot exists for the currently selected popup window (`exists`).
    ///
    /// Every slot but a window's own exists always; a window slot exists only while its window is
    /// the selected one, which is why a shift-click skips the slots of a closed window.
    pub fn exists(&self, window: Option<&SelectedWindowData>) -> bool {
        match self {
            Self::Container(_) | Self::Player(_) => true,
            Self::Virtual(slot) => slot.exists(window),
        }
    }

    /// Whether a double-click's gather may merge into this slot (`canMergeWith`). A crafting
    /// window's output refuses it, so a double-click never crafts.
    pub fn can_merge_with(&self, _resource: &ItemResource) -> bool {
        match self {
            Self::Container(_) | Self::Player(_) => true,
            Self::Virtual(slot) => slot.can_merge_with(),
        }
    }

    /// The stack the slot shows.
    pub fn stack(&self, inventory: &dyn PlayerInventory, host: &dyn Host) -> Option<ItemStack> {
        match self {
            Self::Container(slot) => slot.stack(host),
            Self::Virtual(slot) => slot.stack(host),
            Self::Player(slot) => inventory.stack(host, slot.inventory_index),
        }
    }

    /// Whether the slot holds anything.
    pub fn has_item(&self, inventory: &dyn PlayerInventory, host: &dyn Host) -> bool {
        self.stack(inventory, host).is_some()
    }

    /// Whether `resource` may be put into the slot (`mayPlace`).
    pub fn may_place(
        &self,
        inventory: &dyn PlayerInventory,
        host: &dyn Host,
        resource: &ItemResource,
    ) -> bool {
        match self {
            Self::Container(slot) => slot.may_place(host, resource),
            Self::Virtual(slot) => slot.may_place(host, resource),
            Self::Player(slot) => inventory.may_place(host, slot, resource),
        }
    }

    /// Whether a player may take from the slot (`mayPickup`).
    pub fn may_pickup(&self, inventory: &dyn PlayerInventory, host: &dyn Host) -> bool {
        match self {
            Self::Container(slot) => slot.may_pickup(host),
            Self::Virtual(slot) => slot.may_pickup(host),
            Self::Player(slot) => inventory.may_pickup(host, slot),
        }
    }

    /// The stack limit for `resource` (`getMaxStackSize`).
    pub fn max_stack_size(
        &self,
        inventory: &dyn PlayerInventory,
        host: &dyn Host,
        resource: &ItemResource,
    ) -> i32 {
        match self {
            Self::Container(slot) => slot.max_stack_size(host, resource),
            Self::Virtual(slot) => slot.max_stack_size(host, resource),
            Self::Player(slot) => inventory.max_stack_size(host, slot, resource),
        }
    }

    /// Inserts inside `tx` (`ITransactionalSlot.insert`).
    pub fn insert(
        &self,
        inventory: &dyn PlayerInventory,
        host: &mut dyn ServerHost,
        resource: &ItemResource,
        amount: i32,
        tx: &TransactionContext,
    ) -> Result<i32, TransferError> {
        match self {
            Self::Container(slot) => slot.insert(host, resource, amount, tx),
            Self::Virtual(slot) => slot.insert(host, resource, amount, tx),
            Self::Player(slot) => insert_player(inventory, host, *slot, resource, amount, tx),
        }
    }

    /// Extracts inside `tx` (`ITransactionalSlot.extract`).
    pub fn extract(
        &self,
        inventory: &dyn PlayerInventory,
        host: &mut dyn ServerHost,
        resource: &ItemResource,
        amount: i32,
        tx: &TransactionContext,
    ) -> Result<i32, TransferError> {
        match self {
            Self::Container(slot) => slot.extract(host, resource, amount, tx),
            Self::Virtual(slot) => slot.extract(host, resource, amount, tx),
            Self::Player(slot) => extract_player(inventory, host, *slot, resource, amount, tx),
        }
    }

    /// Takes up to `amount` out of the slot and returns what left (`Slot.remove`), which a
    /// shift-click's success path does after moving the stack.
    ///
    /// Vanilla's `remove` does not re-check the slot's rules; Mekanism's slots refuse a manual
    /// extraction the same way, so a caller that already asked [`Self::may_pickup`] gets what it
    /// moved, and the extract's own rule is the last word.
    pub fn remove(
        &self,
        inventory: &dyn PlayerInventory,
        host: &mut dyn ServerHost,
        amount: i32,
        tx: &TransactionContext,
    ) -> Result<Option<ItemStack>, TransferError> {
        if amount <= 0 {
            return Ok(None);
        }
        let Some(stack) = self.stack(inventory, host) else {
            return Ok(None);
        };
        let resource = ItemResource::of(&stack);
        let wanted = amount.min(stack.count() as i32);
        let removed = self.extract(inventory, host, &resource, wanted, tx)?;
        if removed <= 0 {
            return Ok(None);
        }
        Ok(resource.to_stack(removed as u32))
    }
}

/// A player slot's insert, which is vanilla `Slot`'s own rule (`TransactionalSlot.insert`): only up
/// to the slot's limit, and only into an empty slot or a matching stack.
fn insert_player(
    inventory: &dyn PlayerInventory,
    host: &mut dyn ServerHost,
    slot: PlayerSlot,
    resource: &ItemResource,
    amount: i32,
    tx: &TransactionContext,
) -> Result<i32, TransferError> {
    if amount <= 0 || !inventory.may_place(&*host, &slot, resource) {
        return Ok(0);
    }
    let current = inventory.stack(&*host, slot.inventory_index);
    let max = inventory.max_stack_size(&*host, &slot, resource);
    let (current_amount, matches) = match &current {
        None => (0, true),
        Some(stack) => (stack.count(), resource.matches(stack)),
    };
    let needed = max - current_amount as i32;
    if needed <= 0 || !matches {
        return Ok(0);
    }
    let to_add = amount.min(needed);
    let Some(stack) = resource.to_stack((current_amount as i32 + to_add) as u32) else {
        return Ok(0);
    };
    inventory.set_stack(host, tx, slot.inventory_index, Some(stack))?;
    Ok(to_add)
}

/// A player slot's extract, which is vanilla `Slot`'s other half (`TransactionalSlot.extract`).
fn extract_player(
    inventory: &dyn PlayerInventory,
    host: &mut dyn ServerHost,
    slot: PlayerSlot,
    resource: &ItemResource,
    amount: i32,
    tx: &TransactionContext,
) -> Result<i32, TransferError> {
    if amount <= 0 || !inventory.may_pickup(&*host, &slot) {
        return Ok(0);
    }
    let Some(current) = inventory.stack(&*host, slot.inventory_index) else {
        return Ok(0);
    };
    if !resource.matches(&current) {
        return Ok(0);
    }
    let to_remove = amount.min(current.count() as i32);
    let left = current.count() as i32 - to_remove;
    let replacement = if left > 0 {
        resource.to_stack(left as u32)
    } else {
        None
    };
    inventory.set_stack(host, tx, slot.inventory_index, replacement)?;
    Ok(to_remove)
}
