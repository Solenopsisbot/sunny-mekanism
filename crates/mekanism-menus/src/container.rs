// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `MekanismContainer` — the shared half of every Mekanism menu: the player inventory it shows, the
//! popup windows a player can have open, the access and validity answers, and the recipe book it
//! belongs to.
//!
//! What a menu *does* on each of those moments is a `MenuPart` hook on Sunrise (`menu_clicked`,
//! `menu_quick_move`, `menu_slot_rules`, `menu_slot_changed`, `menu_button`, `menu_removed`,
//! `menu_still_valid`, `menu_pick_all`, `menu_transfer`), and the slots are declared in the menu
//! type's data file. So there is no class to inherit: a menu is a [`MenuLayout`] the part builds
//! once, plus the answers this module computes from it.

use std::sync::Arc;

use mekanism_api::resource::TransferError;
use mekanism_inventory::BasicInventorySlot;
use mod_api::{ItemResource, ItemStack, ServerHost};

use crate::quick_move::MenuSlots;
use crate::selected_window::{SelectedWindowData, SelectedWindows};
use crate::slot::{ArmorSlot, MenuSlot, PlayerInventory, PlayerSlot};

/// Where a menu starts its player inventory (`MekanismContainer.BASE_Y_OFFSET`).
pub const BASE_Y_OFFSET: i32 = 84;
/// How far right a menu starts its player inventory (`getInventoryXOffset`).
pub const INVENTORY_X_OFFSET: i32 = 8;
/// The hotbar's distance below the main inventory (`getInventoryYOffset`'s `yOffset += 58`).
pub const HOT_BAR_Y_OFFSET: i32 = 58;
/// The vanilla main inventory's first index (`Inventory.getSelectionSize()`; the hotbar is 0..9).
pub const MAIN_INVENTORY_START: usize = 9;

/// Where a menu lays its player inventory out (`getInventoryXOffset`/`getInventoryYOffset`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InventoryOffsets {
    /// The left edge of the player inventory (`getInventoryXOffset`).
    pub x: i32,
    /// The top edge of the main inventory (`getInventoryYOffset`).
    pub y: i32,
}

impl InventoryOffsets {
    /// The offsets every menu starts from.
    pub const BASE: Self = Self {
        x: INVENTORY_X_OFFSET,
        y: BASE_Y_OFFSET,
    };
}

impl Default for InventoryOffsets {
    fn default() -> Self {
        Self::BASE
    }
}

/// Adds the player's three main inventory rows and its hotbar (`MekanismContainer.addInventorySlots`).
///
/// The main inventory is 3×9 at the offsets; the hotbar is 58 pixels below the main inventory's
/// top, which is `addInventorySlots`' `yOffset += 58`. Slots are added main inventory first, so
/// they precede the hotbar in menu order.
pub fn add_player_inventory(slots: &mut MenuSlots, offsets: InventoryOffsets) {
    for slot_y in 0..3 {
        for slot_x in 0..9 {
            slots.add(MenuSlot::Player(PlayerSlot::main(
                MAIN_INVENTORY_START + slot_x + slot_y * 9,
                [
                    offsets.x + slot_x as i32 * 18,
                    offsets.y + slot_y as i32 * 18,
                ],
            )));
        }
    }
    let hot_bar_y = offsets.y + HOT_BAR_Y_OFFSET;
    for slot_x in 0..9 {
        slots.add(MenuSlot::Player(PlayerSlot::hot_bar(
            slot_x,
            [offsets.x + slot_x as i32 * 18, hot_bar_y],
        )));
    }
}

/// Adds the four armour slots and, when `offhand_offset` is not `-1`, the offhand slot
/// (`MekanismContainer.addArmorSlots`).
///
/// The armour slots run from the helmet down, which is the order Java's
/// `EquipmentSlot.VALUES.get(2 + 4 - index - 1)` produces, 18 pixels apart; the offhand slot sits
/// `offhand_offset` below the boots.
pub fn add_armor_slots(slots: &mut MenuSlots, x: i32, y: i32, offhand_offset: i32) {
    let mut y = y;
    for armor in ArmorSlot::TOP_DOWN {
        slots.add(MenuSlot::Player(PlayerSlot::armor(armor, [x, y])));
        y += 18;
    }
    if offhand_offset != -1 {
        slots.add(MenuSlot::Player(PlayerSlot::offhand([
            x,
            y + offhand_offset,
        ])));
    }
}

/// A recipe's inputs and outputs, which a menu hands to a viewer's transfer and marks as recipe
/// slots (`IRecipeLookupHandler.RecipeContainers`).
///
/// Java allows any `IResourceContainer`; the menu and the transfer only read the item slots, so the
/// port names those. A tank or an energy container is not part of a recipe *placement*. The slots
/// are handles, so the struct compares by length and identity only where a caller asks.
#[derive(Clone, Default)]
pub struct RecipeContainers {
    /// The containers a recipe reads (`inputs`).
    pub inputs: Vec<Arc<BasicInventorySlot>>,
    /// The containers a recipe writes (`outputs`).
    pub outputs: Vec<Arc<BasicInventorySlot>>,
}

impl RecipeContainers {
    /// Inputs and outputs together.
    pub fn new(
        inputs: Vec<Arc<BasicInventorySlot>>,
        outputs: Vec<Arc<BasicInventorySlot>>,
    ) -> Self {
        let containers = Self { inputs, outputs };
        containers.mark_recipe_slots();
        containers
    }

    /// One input and one output.
    pub fn pair(input: Arc<BasicInventorySlot>, output: Arc<BasicInventorySlot>) -> Self {
        Self::new(vec![input], vec![output])
    }

    /// Marks every container as a recipe slot, which is how a menu tells a viewer which slots a
    /// recipe may use (`RecipeContainers`' compact constructor).
    pub fn mark_recipe_slots(&self) {
        for slot in self.inputs.iter().chain(self.outputs.iter()) {
            slot.set_recipe_crafting_slot(true);
        }
    }
}

/// What a menu asks the object behind it about recipes (`IRecipeLookupHandler`'s menu-facing half).
///
/// A machine implements this for its own slots; a menu never owns recipe state, which is why the
/// inner classes of `IRecipeLookupHandler` that only forward to a cache are not part of it.
pub trait RecipeMenuHandler {
    /// The containers that pertain to recipe processing at `cache_index` (`getRecipeContainers`).
    fn recipe_containers(&self, cache_index: usize) -> Option<RecipeContainers>;

    /// The recipe book type the machine's recipes are listed under (`getRecipeBookType`); `None`
    /// when the object has no recipe book, which Java answers with vanilla's crafting book.
    fn recipe_book_type(&self) -> Option<&'static str> {
        None
    }
}

/// How a menu answers whether a player may still use it (`stillValid`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Validity {
    /// The menu stays open.
    Valid,
    /// The menu closes, as walking out of reach does.
    Invalid,
}

/// A menu: its slots, its selected window and which object it belongs to (`MekanismContainer`).
pub struct MenuLayout {
    slots: MenuSlots,
    windows: SelectedWindows,
}

impl MenuLayout {
    /// A menu with no slots yet.
    pub fn new() -> Self {
        Self {
            slots: MenuSlots::new(),
            windows: SelectedWindows::new(),
        }
    }

    /// The menu's slots.
    pub fn slots(&self) -> &MenuSlots {
        &self.slots
    }

    /// The menu's slots, for a part that adds more (`addSlot`).
    pub fn slots_mut(&mut self) -> &mut MenuSlots {
        &mut self.slots
    }

    /// Adds one of the machine's slots (`addSlot(new InventoryContainerSlot(...))`).
    pub fn add_slot(&mut self, slot: Arc<BasicInventorySlot>) -> usize {
        self.slots.add_container(slot)
    }

    /// Appends an already-built menu slot, which a popup window's slots and the player's use.
    pub fn add_menu_slot(&mut self, slot: MenuSlot) -> usize {
        self.slots.add(slot)
    }

    /// Adds the player inventory and opens the menu (`addSlotsAndOpen`'s second and third steps).
    ///
    /// The first step, `addSlots(player)`, is the menu's own: a machine adds its slots, a
    /// frequencies item adds none, a config menu adds the machine's config slots. `empty` is Java's
    /// `IEmptyContainer`: a menu that shows no player inventory at all.
    pub fn add_slots_and_open(&mut self, offsets: InventoryOffsets, empty: bool) {
        if !empty {
            add_player_inventory(&mut self.slots, offsets);
        }
    }

    /// The selected windows of this menu, client and per player.
    pub fn windows(&self) -> &SelectedWindows {
        &self.windows
    }

    /// The selected windows, for the client's window select or the server's window write.
    pub fn windows_mut(&mut self) -> &mut SelectedWindows {
        &mut self.windows
    }

    /// Whether a double click's gather may take from `slot` (`canTakeItemForPickAll`).
    ///
    /// A slot that refuses the merge (a crafting window's output) or that does not exist for the
    /// selected window stays out of the gather.
    pub fn can_take_for_pick_all(
        &self,
        slot: &MenuSlot,
        resource: &ItemResource,
        window: Option<&SelectedWindowData>,
    ) -> bool {
        if !slot.can_merge_with(resource) {
            return false;
        }
        slot.exists(window)
    }

    /// Marks the slots a recipe viewer may fill (`getRecipeContainers`), which is the menu's half of
    /// a recipe transfer; the transfer itself is E7's `PlaceMekanismRecipe` behind the
    /// `menu_transfer` hook.
    pub fn recipe_containers(&self, handler: &dyn RecipeMenuHandler) -> Option<RecipeContainers> {
        // Java asks cache index 0: a menu shows one recipe at a time.
        handler.recipe_containers(0)
    }
}

impl Default for MenuLayout {
    fn default() -> Self {
        Self::new()
    }
}

/// A menu's access check (`ISecurityContainer.canPlayerAccess`).
///
/// A tile menu asks the block's security (B3's `IBlockSecurityUtils.canAccess`), an item menu the
/// item's, and an entity menu the entity's. The port keeps the question here and lets the owner
/// answer it, because each needs a different piece of the world.
pub trait SecurityContainer {
    /// Whether `player` may use the menu, asked on the server (`canPlayerAccess`).
    fn can_player_access(&self, host: &dyn ServerHost, player: u128) -> bool;
}

/// What a menu's owner is told when the menu opens and closes (`open`/`close`).
///
/// A tile tells its container that a player started looking at it, which is what stops it from
/// being picked up, and an item tells its container tracker.
pub trait MenuOwner {
    /// A player opened the menu (`openInventory`, i.e. `tile.open(player)`).
    fn menu_opened(&self, host: &mut dyn ServerHost, player: u128);

    /// A player closed the menu (`closeInventory`, i.e. `tile.close(player)`).
    fn menu_closed(&self, host: &mut dyn ServerHost, player: u128);

    /// Whether the menu is still valid for `player` (`stillValid`).
    fn menu_still_valid(&self, host: &dyn ServerHost, player: u128) -> Validity;
}

/// A menu that shows an item's contents tracks the player's hands, because the item it was opened
/// from can change under the menu (`MekanismItemContainer.addInventorySlots`).
///
/// Returns the extra tracked values the menu should add: the offhand's stack when the menu shows no
/// offhand slot, the main hand's stack when it shows no hotbar slot, and every other hotbar slot so
/// their durability bars follow their energy. The values are the vanilla stacks themselves, so a
/// menu tracker holds them as an item stack payload (see `docs/gaps/port-b9.md`: an item stack needs
/// package C5's payload).
pub fn item_container_tracked_hands(
    inventory: &dyn PlayerInventory,
    host: &dyn mod_api::Host,
    has_offhand_slot: bool,
    has_hot_bar_slot: bool,
    selected_slot: usize,
) -> Vec<(usize, Option<ItemStack>)> {
    let mut tracked = Vec::new();
    if !has_offhand_slot {
        tracked.push((40, inventory.stack(host, 40)));
    }
    if !has_hot_bar_slot {
        for index in 0..9 {
            // The selected main-hand slot is not tracked when the menu was opened from it.
            if index == selected_slot {
                continue;
            }
            tracked.push((index, inventory.stack(host, index)));
        }
    }
    tracked
}

/// Moves a stack the player dropped back into `slots`, which is what a closed crafting window does
/// with what it was holding (`menu_removed`'s `owned_slots`).
///
/// Returns what did not fit, which the caller drops or keeps.
pub fn return_to_inventory(
    inventory: &dyn PlayerInventory,
    host: &mut dyn ServerHost,
    slots: &[MenuSlot],
    stack: &ItemStack,
    window: Option<&SelectedWindowData>,
    tx: &mod_api::TransactionContext,
) -> Result<Option<ItemStack>, TransferError> {
    let resource = ItemResource::of(stack);
    let inserted = crate::quick_move::insert_item(
        inventory,
        host,
        slots,
        &resource,
        stack.count() as i32,
        window,
        tx,
    )?;
    let left = stack.count() as i32 - inserted;
    Ok(resource.to_stack(left.max(0) as u32))
}
