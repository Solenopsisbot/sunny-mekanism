// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A QIO dashboard's crafting grid (`mekanism.common.content.qio.QIOCraftingWindow`).
//!
//! A container has [`MAX_CRAFTING_WINDOWS`] windows of [`SLOTS_PER_WINDOW`] input slots and one
//! output slot. Filling the grid finds the crafting recipe, shows its result, and shift-clicking
//! the result crafts repeatedly: each craft takes one item from every slot (from the network when
//! the slot's last item is used up), returns the recipe's remaining items to their slots first,
//! then the player's inventory and finally the network, and crafts until the player's inventory
//! cannot take another result.
//!
//! [`LevelCraftingRecipes`] matches ordinary grids against the dashboard's server level.
//!
//! # Slot change notices
//!
//! Java recalculates the output the moment an input changes. A slot's change hook gets no host
//! here, so the window records that its grid changed and recalculates on its next
//! [`QioCraftingWindow::tick`], which its owner (the dashboard tile or the portable dashboard's
//! items) runs each server tick.

mod level;
pub use level::{LevelCraftingRecipes, RecipeIntrospectionRefusal};

use crate::frequency::QioStore;
use mekanism_api::AutomationType;
use mekanism_api::ContentsListener;
use mekanism_api::resource::{ResourceContainer, TransferError};
use mekanism_inventory::{ABSOLUTE_MAX_STACK_SIZE, BasicInventorySlot, OutputInventorySlot};
use mekanism_menus::quick_move::insert_item;
use mekanism_menus::selected_window::{SelectedWindowData, WindowType};
use mekanism_menus::slot::{MenuSlot, PlayerInventory};
use mod_api::{
    Host, HostTransaction, InvalidTransactionContext, ItemPlace, ItemResource, ItemStack,
    PlayerRef, RootCommitJournal, ServerHost, SnapshotJournal, TransactionContext,
    TransactionError,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The number of input slots of one window (`QIOCraftingWindow.SLOTS_PER_WINDOW`).
pub const SLOTS_PER_WINDOW: usize = 9;
/// How many windows a dashboard has (`IQIOCraftingWindowHolder.MAX_CRAFTING_WINDOWS`).
pub const MAX_CRAFTING_WINDOWS: usize = 3;
/// A window's side, which is also the crafting grid's side (`CraftingInput.of(3, 3, ...)`).
const GRID_SIDE: usize = 3;

/// The crafting grid's contents, one resource per slot in menu order (`CraftingInput`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CraftingInput {
    items: [Option<ItemResource>; SLOTS_PER_WINDOW],
}

impl CraftingInput {
    /// An empty grid.
    pub fn empty() -> Self {
        Self {
            items: Default::default(),
        }
    }

    /// The grid a window's slots hold (`QIOCraftingWindow#asCraftingInput`).
    pub fn of_slots(slots: &[Arc<BasicInventorySlot>; SLOTS_PER_WINDOW]) -> Self {
        let mut items: [Option<ItemResource>; SLOTS_PER_WINDOW] = Default::default();
        for (index, slot) in slots.iter().enumerate() {
            items[index] = slot.resource();
        }
        Self { items }
    }

    /// Whether every slot is empty (`CraftingInput#isEmpty`).
    pub fn is_empty(&self) -> bool {
        self.items.iter().all(Option::is_none)
    }

    /// The resource in grid position `index`.
    pub fn get(&self, index: usize) -> Option<&ItemResource> {
        self.items.get(index).and_then(Option::as_ref)
    }

    /// Sets grid position `index` to `item`, which the remainder helper does while it tests a
    /// candidate (`RemainderHelper#isStackStillValid`).
    pub fn set(&mut self, index: usize, item: Option<ItemResource>) {
        if let Some(slot) = self.items.get_mut(index) {
            *slot = item;
        }
    }

    /// The grid's width and height, which for a window is 3 by 3.
    pub const fn size(&self) -> (usize, usize) {
        (GRID_SIDE, GRID_SIDE)
    }

    /// The menu index of remaining-item `sub_index` in a `width` by `height` recipe placed at
    /// `(left, top)` of the 3 by 3 grid (`getIndexFromRemaining`).
    ///
    /// For a dashboard's unpositioned grid this is the identity.
    pub fn index_from_remaining(
        sub_index: usize,
        width: usize,
        height: usize,
        left: usize,
        top: usize,
    ) -> usize {
        let width = width.max(1);
        let row = top + (sub_index / width) % height.max(1);
        let column = left + sub_index % width;
        3 * row + column
    }
}

/// One level lookup, including empty remainder slots in grid order.
pub struct WindowMatch {
    pub recipe: u64,
    pub output: ItemStack,
    pub remainders: [Option<ItemStack>; SLOTS_PER_WINDOW],
}

fn window_remainders(
    items: Vec<Option<ItemStack>>,
) -> Option<[Option<ItemStack>; SLOTS_PER_WINDOW]> {
    match items.try_into() {
        Ok(grid) => Some(grid),
        Err(items) => {
            log::error!(
                "QIO crafting recipe returned {} remainder slots for a nine-slot grid",
                items.len()
            );
            None
        }
    }
}

/// The recipe answers a dashboard's crafting window needs
/// (`RecipeType.CRAFTING`, `CraftingRecipe`).
///
/// A recipe is a token the implementation owns; the window only remembers it and hands it back.
pub trait CraftingRecipes: Send + Sync {
    /// Resolves the result and all nine remainders together before consuming any inputs.
    fn resolve(&self, host: &mut dyn ServerHost, input: &CraftingInput) -> Option<WindowMatch> {
        let recipe = self.find(host, input)?;
        Some(WindowMatch {
            recipe,
            output: self.assemble(host, recipe, input)?,
            remainders: window_remainders(self.remaining(host, recipe, input))?,
        })
    }

    /// The recipe the grid matches (`MekanismRecipeType.getRecipeFor(RecipeType.CRAFTING, ...)`).
    fn find(&self, host: &dyn Host, input: &CraftingInput) -> Option<u64>;

    /// Whether `recipe` matches `input` (`CraftingRecipe#matches`).
    fn matches(&self, host: &dyn Host, recipe: u64, input: &CraftingInput) -> bool;

    /// The recipe's result for `input` (`CraftingRecipe#assemble`, and recipe stages'
    /// `tryAssembleRecipe` when that is installed).
    fn assemble(
        &self,
        host: &mut dyn ServerHost,
        recipe: u64,
        input: &CraftingInput,
    ) -> Option<ItemStack>;

    /// The items left over per grid slot (`CraftingRecipe#getRemainingItems`), empty slots included.
    fn remaining(
        &self,
        host: &mut dyn ServerHost,
        recipe: u64,
        input: &CraftingInput,
    ) -> Vec<Option<ItemStack>>;

    /// Whether the recipe is special, so its ingredients cannot be inspected (`isSpecial`).
    fn is_special(&self, host: &dyn Host, recipe: u64) -> bool;

    /// The resources that may replace the input in grid slot `index`
    /// (`usedIngredient.display().resolve(...)`), empty when they cannot be resolved.
    fn slot_candidates(&self, host: &dyn Host, recipe: u64, index: usize) -> Vec<ItemResource>;

    /// Whether `player` may use the recipe: recipe stages, the `doLimitedCrafting` game rule and
    /// the player's recipe book (`canViewRecipe`, `validateAndUnlockRecipe`).
    fn player_can_use(&self, host: &dyn Host, player: PlayerRef, recipe: u64) -> bool;

    /// Unlocks the recipe for the player (`player.awardRecipes`).
    fn award(&self, host: &mut dyn ServerHost, player: PlayerRef, recipe: u64);
}

/// The last recipe a window found, journaled so an aborted craft restores it (`LastRecipeJournal`).
#[derive(Default)]
struct LastRecipe {
    recipe: Mutex<Option<u64>>,
}

impl LastRecipe {
    fn get(&self) -> Option<u64> {
        *self.recipe.lock().expect("recipe poisoned")
    }

    fn set(&self, recipe: Option<u64>) {
        *self.recipe.lock().expect("recipe poisoned") = recipe;
    }
}

impl SnapshotJournal for LastRecipe {
    type Snapshot = Option<u64>;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.get()
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        self.set(snapshot);
    }
}

/// The network a dashboard's crafting windows and its viewer draw from
/// (`QIOCraftingWindowHolder#getFrequency`).
///
/// Java builds the windows in the tile's constructor, when the tile's frequency is not known yet,
/// and every window reads the network through its holder. The port's windows are built before the
/// first tick for the same reason (the block entity's menu needs them at load, `W58`), so the
/// network arrives later: the dashboard fills the handle at its first tick that has one (W59).
pub struct StoreHandle(Mutex<Option<Arc<QioStore>>>);

impl StoreHandle {
    /// A handle with no network yet.
    pub fn empty() -> Arc<Self> {
        Arc::new(Self(Mutex::new(None)))
    }

    /// A handle that already has its network, for a window built over a known one.
    pub fn fixed(store: Arc<QioStore>) -> Arc<Self> {
        Arc::new(Self(Mutex::new(Some(store))))
    }

    /// Sets the network (`QIOCraftingWindowHolder.getFrequency` answering a frequency).
    pub fn set(&self, store: Arc<QioStore>) {
        *self.0.lock().unwrap_or_else(|poison| poison.into_inner()) = Some(store);
    }

    /// Forgets the network: the frequency was unset or its lookup answered nothing.
    pub fn clear(&self) {
        *self.0.lock().unwrap_or_else(|poison| poison.into_inner()) = None;
    }

    /// The network, `None` before the dashboard resolved one.
    pub fn get(&self) -> Option<Arc<QioStore>> {
        self.0
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }
}

/// Journal for [`QioCraftingWindow`]'s `dirty` flag so clearing it inside a transaction that later
/// aborts restores `dirty = true` alongside the rolled-back `output_slot` and `last_recipe`.
struct DirtyJournal(Arc<AtomicBool>);

impl SnapshotJournal for DirtyJournal {
    type Snapshot = bool;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.0.load(Ordering::Acquire)
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        if snapshot {
            self.0.store(true, Ordering::Release);
        }
    }
}

/// One crafting window of a dashboard (`QIOCraftingWindow`).
pub struct QioCraftingWindow {
    index: u8,
    store: Arc<StoreHandle>,
    recipes: Arc<dyn CraftingRecipes>,
    input_slots: [Arc<BasicInventorySlot>; SLOTS_PER_WINDOW],
    output_slot: Arc<OutputInventorySlot>,
    last_recipe: Arc<LastRecipe>,
    /// Set by a slot change, cleared by [`Self::tick`] (`onContentsChanged`).
    dirty: Arc<AtomicBool>,
    dirty_journal: Arc<DirtyJournal>,
}

/// The window's slot-change listener: records the change, which the owner's next tick applies
/// (`onContentsChanged`; see the module docs for why the host-free hook defers).
struct WindowListener {
    dirty: Arc<AtomicBool>,
}

impl ContentsListener for WindowListener {
    fn on_contents_changed(&self) {
        self.dirty.store(true, Ordering::Release);
    }
}

impl QioCraftingWindow {
    /// A window of a dashboard (`QIOCraftingWindow(IQIOCraftingWindowHolder, byte)`).
    ///
    /// The inputs accept any insertion and allow manual or internal extraction. The output
    /// slot only gives, as `CraftingWindowInventorySlot.input` and
    /// `CraftingWindowOutputInventorySlot.create` do. Slot positions are the menu's: the caller
    /// passes the 9 input positions and the output's.
    pub fn new(
        index: u8,
        store: Arc<StoreHandle>,
        recipes: Arc<dyn CraftingRecipes>,
        input_positions: [[i32; 2]; SLOTS_PER_WINDOW],
        output_position: [i32; 2],
    ) -> Arc<Self> {
        let dirty = Arc::new(AtomicBool::new(false));
        let listener = Arc::new(WindowListener {
            dirty: Arc::clone(&dirty),
        });
        let input_slots = input_positions.map(|position| {
            BasicInventorySlot::at_predicates(
                |_, automation| !automation.is_external(),
                |_, _| true,
                Some(listener.clone()),
                position[0],
                position[1],
            )
        });
        let output_slot = OutputInventorySlot::at(None, output_position[0], output_position[1]);
        let dirty_journal = Arc::new(DirtyJournal(Arc::clone(&dirty)));
        Arc::new(Self {
            index,
            store,
            recipes,
            input_slots,
            output_slot,
            last_recipe: Arc::default(),
            dirty,
            dirty_journal,
        })
    }

    /// The window's index in its holder (`getWindowIndex`).
    pub const fn index(&self) -> u8 {
        self.index
    }

    /// The window the menu shows when this one is selected (`getWindowData`).
    pub fn window_data(&self) -> SelectedWindowData {
        SelectedWindowData::new(WindowType::Crafting, self.index as i8)
    }

    /// The input slots, in grid order (`getInputSlot`).
    pub const fn input_slots(&self) -> &[Arc<BasicInventorySlot>; SLOTS_PER_WINDOW] {
        &self.input_slots
    }

    /// One input slot (`getInputSlot(slot)`).
    ///
    /// # Panics
    /// When `slot` is not in `0..SLOTS_PER_WINDOW`, as Java throws `IllegalArgumentException`.
    pub fn input_slot(&self, slot: usize) -> &Arc<BasicInventorySlot> {
        assert!(slot < SLOTS_PER_WINDOW, "Input slot out of range");
        &self.input_slots[slot]
    }

    /// The output slot (`getOutputSlot`).
    pub const fn output_slot(&self) -> &Arc<OutputInventorySlot> {
        &self.output_slot
    }

    /// Whether `resource` is what the window is showing (`isOutput`).
    pub fn is_output(&self, resource: &ItemResource) -> bool {
        self.output_slot.base().resource().as_ref() == Some(resource)
    }

    /// The grid's contents (`asCraftingInput`).
    pub fn as_crafting_input(&self) -> CraftingInput {
        CraftingInput::of_slots(&self.input_slots)
    }

    /// The network this window draws from, `None` until the dashboard resolved one
    /// (`QIOCraftingWindowHolder#getFrequency`).
    pub fn store(&self) -> Option<Arc<QioStore>> {
        self.store.get()
    }

    /// The handle the dashboard fills when it joins a network.
    pub fn store_handle(&self) -> Arc<StoreHandle> {
        Arc::clone(&self.store)
    }

    /// The window's own data changed since the last tick (`onContentsChanged`).
    pub fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Acquire)
    }

    /// Applies a pending change: recalculates the output on the server (`onContentsChanged`).
    pub fn tick(&self, host: &mut dyn ServerHost) {
        if self.dirty.load(Ordering::Acquire) {
            self.update_output_slot(host);
        }
    }

    /// Drops the cached recipe and the output, then rechecks on the server (`invalidateRecipe`).
    pub fn invalidate_recipe(&self, host: &mut dyn ServerHost) {
        self.update_output_slot(host);
    }

    fn update_output_slot(&self, host: &mut dyn ServerHost) {
        let input = self.as_crafting_input();
        let found = (!input.is_empty())
            .then(|| self.recipes.resolve(host, &input))
            .flatten();
        let recipe = found.as_ref().map(|matched| matched.recipe);
        let stack = found.map_or_else(empty_stack, |matched| {
            mekanism_api::resource::LargeResourceStack::of(
                ItemResource::of(&matched.output),
                i64::from(matched.output.count()),
            )
            .expect("a recipe result is a nonempty stack")
        });
        if host
            .transaction(|host, tx| {
                self.dirty_journal.update_snapshots(host, tx)?;
                self.dirty.store(false, Ordering::Release);
                self.output_slot
                    .base()
                    .set_contents(stack, Some((host, tx)))?;
                self.last_recipe.update_snapshots(host, tx)?;
                self.last_recipe.set(recipe);
                Ok::<_, InvalidTransactionContext>(())
            })
            .is_err()
        {
            self.dirty.store(true, Ordering::Release);
        }
    }

    /// Whether the player may see the recipe in the output slot (`canViewRecipe`).
    pub fn can_view_recipe(&self, host: &dyn Host, player: PlayerRef) -> bool {
        match self.last_recipe.get() {
            None => false,
            Some(recipe) => self.recipes.player_can_use(host, player, recipe),
        }
    }

    /// The most the window may craft in one go (`calculateMaxCraftAmount`).
    ///
    /// With more than one item in the grid, it is the smallest stack times the recipe's output
    /// (four stacks of stone make four stacks of stone bricks). Otherwise it is one craft's worth,
    /// unless the network can keep the grid supplied: then it is the largest multiple of the
    /// output that fits one stack.
    pub fn max_craft_amount(
        &self,
        host: &dyn Host,
        item: &ItemResource,
        output_size: i32,
        has_frequency: bool,
    ) -> i32 {
        let mut input_size = ABSOLUTE_MAX_STACK_SIZE;
        for slot in &self.input_slots {
            let count = slot.amount_as_long();
            if count > 0 && count < input_size {
                input_size = count;
                if input_size == 1 {
                    break;
                }
            }
        }
        if input_size > 1 {
            return saturated_i64_to_i32(input_size * i64::from(output_size));
        }
        if !has_frequency {
            // No network to keep the grid supplied: one craft's worth (`calculateMaxCraftAmount`).
            return output_size;
        }
        let mut max_to_craft = crate::menu::stack_size(host, item);
        if output_size < max_to_craft {
            // Round the "stack" we produce down to stay under one stack.
            max_to_craft -= max_to_craft % output_size;
        }
        max_to_craft
    }

    /// Empties the grid: into the player's inventory, or into the network when `to_player_inv` is
    /// false (`emptyTo`).
    pub fn empty_to(
        &self,
        host: &mut dyn ServerHost,
        to_player_inv: bool,
        inventory: &dyn PlayerInventory,
        player_slots: &[MenuSlot],
        _tx: Option<&TransactionContext>,
    ) -> Result<(), TransferError> {
        let window = self.window_data();
        // Read once per call: a window with no network cannot take the grid (`QIOItemViewerContainer`
        // exists only over a frequency).
        let store = self.store();
        for slot in &self.input_slots {
            let Some(resource) = slot.resource() else {
                continue;
            };
            let amount = slot.amount_as_int();
            if amount <= 0 {
                continue;
            }
            let outcome = host.transaction(|host, sub| -> Result<(), Rollback> {
                // QIOCraftingWindow.java:280: when no frequency is bound, clearing falls back to
                // the player's inventory instead of silently doing nothing.
                let inserted = if let Some(store) = store.as_ref().filter(|_| !to_player_inv) {
                    store.add_item(host, sub, &resource, amount)?
                } else {
                    insert_item(
                        inventory,
                        host,
                        player_slots,
                        &resource,
                        amount,
                        Some(&window),
                        sub,
                    )?
                };
                if inserted > 0
                    && slot.extract(&resource, inserted, host, sub, AutomationType::Internal)?
                        == inserted
                {
                    // Committed: the items moved.
                    Ok(())
                } else {
                    // Nothing moved (or only part did): roll the sub-transaction back.
                    Err(Rollback::Nothing)
                }
            });
            match outcome {
                Ok(()) | Err(TransactionError::Aborted(Rollback::Nothing)) => {}
                Err(TransactionError::Aborted(Rollback::Failed(error))) => return Err(error),
                Err(_) => return Err(TransferError::InvalidTransaction),
            }
        }
        Ok(())
    }

    /// Takes one complete result onto the player's open menu cursor.
    pub fn take_result(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        inventory: &dyn PlayerInventory,
        player_slots: &[MenuSlot],
    ) -> bool {
        self.craft(host, player, inventory, player_slots, None) > 0
    }

    /// Shift-clicks the result into the player's hotbar and main inventory.
    pub fn perform_craft(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        inventory: &dyn PlayerInventory,
        player_slots: &[MenuSlot],
        hot_bar: &[MenuSlot],
        main: &[MenuSlot],
    ) {
        self.craft(host, player, inventory, player_slots, Some((hot_bar, main)));
    }

    fn craft(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        inventory: &dyn PlayerInventory,
        player_slots: &[MenuSlot],
        shift: Option<(&[MenuSlot], &[MenuSlot])>,
    ) -> i32 {
        let Some(recipe) = self.last_recipe.get() else {
            return 0;
        };
        let Some(shown) = self.output_slot.base().as_item_stack() else {
            return 0;
        };
        let Some(menu) = player.container_menu(host) else {
            return 0;
        };
        if !self.recipes.player_can_use(host, player, recipe) {
            return 0;
        }
        let store = self.store();
        let amount = shown.count() as i32;
        let limit = if shift.is_some() {
            self.max_craft_amount(host, &ItemResource::of(&shown), amount, store.is_some())
        } else {
            amount
        };
        let recipes = Arc::clone(&self.recipes);
        let award = RootCommitJournal::new(move |host| recipes.award(host, player, recipe));
        let mut target = LastInsertTarget::default();
        let mut crafted = 0;
        while crafted < limit {
            let outcome = host.transaction(|host, tx| {
                let input = self.as_crafting_input();
                let matched = self
                    .recipes
                    .resolve(host, &input)
                    .ok_or(Rollback::Nothing)?;
                if matched.recipe != recipe || matched.output != shown {
                    return Err(Rollback::Nothing);
                }
                let cursor = menu.cursor();
                // Process the new stack by itself: onCraftedBy may change its components. A
                // shift-click may have an unrelated stack on the cursor. Restore it in this tx.
                let carried = menu.carried(host).ok_or(Rollback::Nothing)?;
                if let Some(stack) = &carried {
                    extract_held(host, tx, &cursor, stack)?;
                }
                insert_cursor(host, tx, menu, &shown)?;
                cursor
                    .on_crafted_by(host, tx, amount)
                    .map_err(|_| Rollback::Nothing)?;
                let processed = menu.carried(host).flatten().ok_or(Rollback::Nothing)?;
                if let Some((hot_bar, main)) = shift {
                    extract_held(host, tx, &cursor, &processed)?;
                    if let Some(stack) = &carried {
                        insert_cursor(host, tx, menu, stack)?;
                    }
                    if target.insert(
                        inventory,
                        host,
                        hot_bar,
                        main,
                        &self.window_data(),
                        &ItemResource::of(&processed),
                        amount,
                        tx,
                    )? != amount
                    {
                        return Err(Rollback::Nothing);
                    }
                } else if let Some(stack) = &carried {
                    insert_cursor(host, tx, menu, stack)?;
                }
                let stop = self.consume_inputs(
                    host,
                    inventory,
                    player_slots,
                    store.as_ref(),
                    input,
                    &matched,
                    tx,
                )?;
                if crafted == 0 {
                    award.update_snapshots(host, tx)?;
                }
                Ok(stop)
            });
            let Ok(stop) = outcome else { break };
            crafted += amount;
            if stop {
                break;
            }
        }
        crafted
    }

    #[allow(clippy::too_many_arguments)]
    fn consume_inputs(
        &self,
        host: &mut dyn ServerHost,
        inventory: &dyn PlayerInventory,
        player_slots: &[MenuSlot],
        store: Option<&Arc<QioStore>>,
        input: CraftingInput,
        matched: &WindowMatch,
        tx: &TransactionContext,
    ) -> Result<bool, Rollback> {
        let mut remainder = RemainderHelper {
            grid: input.clone(),
        };
        let mut replacement = ReplacementHelper::default();
        let mut stop = false;
        for (index, leftover) in matched.remainders.iter().enumerate() {
            let slot = &self.input_slots[index];
            if slot.resource().as_ref() != input.get(index) {
                return Err(Rollback::Nothing);
            }
            if let Some(current) = input.get(index) {
                let refill = slot.amount_as_long() == 1
                    && store.is_some()
                    && !remainder.is_still_valid(
                        host,
                        self.recipes.as_ref(),
                        matched.recipe,
                        leftover.as_ref().map(ItemResource::of).as_ref(),
                        index,
                    );
                let supplied = if let Some(store) = store.filter(|_| refill) {
                    store.mass_extract(host, tx, current, 1)? == 1
                } else {
                    false
                };
                if !supplied {
                    if slot.extract(current, 1, host, tx, AutomationType::Manual)? != 1 {
                        return Err(Rollback::Nothing);
                    }
                    if refill {
                        replacement.find_equivalent_item(
                            self,
                            host,
                            self.recipes.as_ref(),
                            matched.recipe,
                            &mut remainder,
                            index,
                            current,
                            tx,
                        )?;
                        stop = true;
                    }
                }
            }
            if let Some(leftover) = leftover {
                add_remaining_item(host, inventory, player_slots, slot, leftover, store, tx)?;
            }
        }
        Ok(stop)
    }
}

fn extract_held(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    place: &ItemPlace,
    stack: &ItemStack,
) -> Result<(), Rollback> {
    if place
        .extract(host, tx, &ItemResource::of(stack), stack.count())
        .map_err(|error| {
            log::error!("extract held QIO crafting item: {error:?}");
            Rollback::Nothing
        })?
        == stack.count()
    {
        Ok(())
    } else {
        Err(Rollback::Nothing)
    }
}

// PlayerCursor.insert may send overflow to inventory or the ground. Refuse a partial cursor
// transfer by checking what actually landed while all those writes can still be rolled back.
fn insert_cursor(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    menu: mod_api::MenuRef,
    stack: &ItemStack,
) -> Result<(), Rollback> {
    let held = menu.carried(host).ok_or(Rollback::Nothing)?;
    let resource = ItemResource::of(stack);
    if held.as_ref().is_some_and(|held| !resource.matches(held)) {
        return Err(Rollback::Nothing);
    }
    let count = held
        .as_ref()
        .map_or(0, ItemStack::count)
        .checked_add(stack.count())
        .ok_or(Rollback::Nothing)?;
    let cursor = menu.cursor();
    if cursor
        .insert(host, tx, &resource, stack.count())
        .map_err(|error| {
            log::error!("insert QIO craft into cursor: {error:?}");
            Rollback::Nothing
        })?
        == stack.count()
        && menu
            .carried(host)
            .flatten()
            .is_some_and(|held| held.count() == count && resource.matches(&held))
    {
        Ok(())
    } else {
        Err(Rollback::Nothing)
    }
}

fn empty_stack() -> mekanism_api::resource::LargeResourceStack<ItemResource> {
    mekanism_api::resource::LargeResourceStack::empty()
}

fn saturated_i64_to_i32(value: i64) -> i32 {
    value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// Why a transaction was deliberately rolled back, so a caller can tell "nothing moved" from a
/// real failure (`Transaction.open(...)` that is never committed).
pub(crate) enum Rollback {
    /// The move was refused: nothing moved, and that is not an error.
    Nothing,
    /// A real failure.
    Failed(TransferError),
}

impl From<TransferError> for Rollback {
    fn from(error: TransferError) -> Self {
        Self::Failed(error)
    }
}

impl From<InvalidTransactionContext> for Rollback {
    fn from(_: InvalidTransactionContext) -> Self {
        Self::Failed(TransferError::InvalidTransaction)
    }
}

/// Commits or rolls back the transaction a closure like [`Rollback`]-returning one opened.
///
/// `Ok(Some(value))` when it committed, `Ok(None)` when the closure asked to roll back or the host
/// refused, and `Err` for a real failure.
pub(crate) fn commit<T>(
    outcome: Result<T, TransactionError<Rollback>>,
) -> Result<Option<T>, TransferError> {
    match outcome {
        Ok(value) => Ok(Some(value)),
        Err(TransactionError::Aborted(Rollback::Nothing)) => Ok(None),
        Err(TransactionError::Aborted(Rollback::Failed(error))) => Err(error),
        Err(TransactionError::InvalidContext) => Err(TransferError::InvalidTransaction),
        Err(TransactionError::Unavailable | TransactionError::CommitRefused) => Ok(None),
    }
}

/// Where the last insertion went, so the next craft resumes there (`LastInsertTarget`).
#[derive(Default)]
struct LastInsertTarget {
    was_hot_bar: bool,
    last_index: usize,
}

impl LastInsertTarget {
    /// Tries to put `amount` of `resource` into the player's inventory, hotbar first, filled
    /// stacks before empty ones, resuming where the last craft left off (`tryInserting`).
    #[allow(clippy::too_many_arguments)]
    fn insert(
        &mut self,
        inventory: &dyn PlayerInventory,
        host: &mut dyn ServerHost,
        hot_bar: &[MenuSlot],
        main: &[MenuSlot],
        window: &SelectedWindowData,
        resource: &ItemResource,
        amount: i32,
        tx: &TransactionContext,
    ) -> Result<i32, TransferError> {
        let mut inserted = insert_tracked(
            self, inventory, host, hot_bar, resource, amount, true, true, window, tx,
        )?;
        inserted += insert_tracked(
            self,
            inventory,
            host,
            main,
            resource,
            amount - inserted,
            true,
            false,
            window,
            tx,
        )?;
        inserted += insert_tracked(
            self,
            inventory,
            host,
            hot_bar,
            resource,
            amount - inserted,
            false,
            true,
            window,
            tx,
        )?;
        inserted += insert_tracked(
            self,
            inventory,
            host,
            main,
            resource,
            amount - inserted,
            false,
            false,
            window,
            tx,
        )?;
        Ok(inserted)
    }
}

/// `LastInsertTarget#insertItem`: like B9's `insert_item`, but resuming from the last target and
/// keeping it.
#[allow(clippy::too_many_arguments)]
fn insert_tracked(
    target: &mut LastInsertTarget,
    inventory: &dyn PlayerInventory,
    host: &mut dyn ServerHost,
    slots: &[MenuSlot],
    resource: &ItemResource,
    amount: i32,
    ignore_empty: bool,
    is_hot_bar: bool,
    window: &SelectedWindowData,
    tx: &TransactionContext,
) -> Result<i32, TransferError> {
    if amount <= 0 {
        return Ok(0);
    }
    let start = if ignore_empty && target.was_hot_bar == is_hot_bar {
        target.last_index
    } else {
        0
    };
    let mut inserted = 0;
    for (index, slot) in slots.iter().enumerate().skip(start) {
        let has_item = slot.has_item(inventory, &*host);
        if ignore_empty != has_item {
            continue;
        }
        if !slot.exists(Some(window)) {
            continue;
        }
        let placed = slot.insert(inventory, host, resource, amount - inserted, tx)?;
        inserted += placed;
        if inserted == amount {
            target.was_hot_bar = is_hot_bar;
            target.last_index = index;
            break;
        }
    }
    Ok(inserted)
}

/// Puts a recipe's remaining item back (`addRemainingItem`): into its own slot first, then the
/// player's inventory, then the network, and only then does Java drop it as the player.
#[allow(clippy::too_many_arguments)]
fn add_remaining_item(
    host: &mut dyn ServerHost,
    inventory: &dyn PlayerInventory,
    player_slots: &[MenuSlot],
    slot: &Arc<BasicInventorySlot>,
    leftover: &ItemStack,
    store: Option<&Arc<QioStore>>,
    tx: &TransactionContext,
) -> Result<(), Rollback> {
    let resource = ItemResource::of(leftover);
    let mut to_insert = i32::try_from(leftover.count()).map_err(|error| {
        log::error!("QIO crafting remainder count: {error}");
        Rollback::Nothing
    })?;
    to_insert -= slot.insert(&resource, to_insert, host, tx, AutomationType::Internal)?;
    if to_insert == 0 {
        return Ok(());
    }
    for menu_slot in player_slots {
        let placed = menu_slot.insert(inventory, host, &resource, to_insert, tx)?;
        to_insert -= placed;
        if to_insert == 0 {
            return Ok(());
        }
    }
    if let Some(store) = store {
        to_insert -= store.add_item(host, tx, &resource, to_insert)?;
        if to_insert == 0 {
            return Ok(());
        }
    }
    // A refused take preserves the input if none of the transactional destinations fits.
    Err(Rollback::Nothing)
}

/// Keeps the grid as it was before a craft so a remainder can be tested in its slot
/// (`RemainderHelper`).
#[derive(Default)]
struct RemainderHelper {
    grid: CraftingInput,
}

impl RemainderHelper {
    /// Whether `item` in slot `index` still lets the recipe match (`isStackStillValid`).
    fn is_still_valid(
        &mut self,
        host: &dyn Host,
        recipes: &dyn CraftingRecipes,
        recipe: u64,
        item: Option<&ItemResource>,
        index: usize,
    ) -> bool {
        let previous = self.grid.get(index).cloned();
        self.grid.set(index, item.cloned());
        if recipes.matches(host, recipe, &self.grid) {
            true
        } else {
            self.grid.set(index, previous);
            false
        }
    }
}

/// Finds another stored form the recipe accepts for an emptied slot (`ReplacementHelper`).
#[derive(Default)]
struct ReplacementHelper {
    mapped: bool,
    invalid: bool,
}

impl ReplacementHelper {
    /// Puts a stored replacement into slot `index` when the recipe accepts one (`findEquivalentItem`).
    #[allow(clippy::too_many_arguments)]
    fn find_equivalent_item(
        &mut self,
        window: &QioCraftingWindow,
        host: &mut dyn ServerHost,
        recipes: &dyn CraftingRecipes,
        recipe: u64,
        remainder: &mut RemainderHelper,
        index: usize,
        used: &ItemResource,
        tx: &TransactionContext,
    ) -> Result<(), Rollback> {
        if !self.mapped {
            self.mapped = true;
            if recipes.is_special(host, recipe) {
                // A special recipe has no ingredients we can inspect.
                self.invalid = true;
                return Ok(());
            }
        }
        if self.invalid {
            return Ok(());
        }
        let Some(store) = window.store() else {
            // No network to draw a replacement from.
            return Ok(());
        };
        let mut candidates = recipes.slot_candidates(host, recipe, index);
        // The forms that differ only by components, as Java tries after the ingredient's own
        // items.
        candidates.extend(store.types_for_item(used.item()));
        for candidate in candidates {
            if candidate == *used || !store.is_storing(&candidate) {
                continue;
            }
            if !remainder.is_still_valid(host, recipes, recipe, Some(&candidate), index) {
                continue;
            }
            let slot = &window.input_slots[index];
            let inserted = slot.insert(&candidate, 1, host, tx, AutomationType::Internal)?;
            if inserted > 0 {
                if store.mass_extract(host, tx, &candidate, i64::from(inserted))?
                    != i64::from(inserted)
                {
                    return Err(Rollback::Nothing);
                }
                return Ok(());
            }
        }
        Ok(())
    }
}

/// A transfer of the whole grid would ask for at most this many of one item
/// (`QIOServerCraftingTransferHandler.MAX_NEEDED`).
pub const MAX_NEEDED: i32 = SLOTS_PER_WINDOW as i32 * ABSOLUTE_MAX_STACK_SIZE as i32;

/// Runs a recipe fill in the network's transaction, returning whether it committed
/// (`QIOServerCraftingTransferHandler.transferItems`).
///
/// The caller (the `fill_qio` handler) supplies what the packet carried: the target grid slot per
/// source list, and whether leftovers go to the player first.
#[allow(clippy::too_many_arguments)]
pub fn transfer_items(
    host: &mut dyn ServerHost,
    window: &QioCraftingWindow,
    inventory: &dyn PlayerInventory,
    player_slots: &[MenuSlot],
    recipes: &dyn CraftingRecipes,
    recipe: u64,
    targets: &[(u8, Vec<crate::transfer::SingularItemTypeSource>)],
    reject_to_inventory: bool,
    tx: &TransactionContext,
) -> Result<bool, TransferError> {
    crate::transfer::server_fill(
        host,
        window,
        inventory,
        player_slots,
        recipes,
        recipe,
        targets,
        reject_to_inventory,
        tx,
    )
}

/// A slot's amount as the "remaining item" index, for a 3 by 3 grid (used by the tests and by
/// the fill path).
pub fn remaining_index(sub_index: usize) -> usize {
    CraftingInput::index_from_remaining(sub_index, 3, 3, 0, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::{QioDriveKey, QioDriveSlot, drive_stack_with};
    use crate::menu::{QioItemViewer, ViewerInventory};
    use mekanism_api::resource::LargeResourceStack;
    use mekanism_components::qio::{DriveCapacity, DriveContents, DriveMetadata};
    use mod_api::prelude::*;
    use mod_api::{GameRuleValue, Identifier, ModMenuOpen, RecipeMatch, StatType, Tag, Text};

    static MENU_LOCK: Mutex<()> = Mutex::new(());

    struct CraftingFixture {
        _menu_lock: std::sync::MutexGuard<'static, ()>,
        host: mekanism_test_host::TestHost,
        player: PlayerRef,
        menu: mod_api::MenuRef,
        store: Arc<QioStore>,
        viewer: QioItemViewer,
        honey: ItemResource,
        sugar: ItemResource,
        bottle: ItemResource,
        log: ItemResource,
        stone: ItemResource,
    }

    impl CraftingFixture {
        fn new() -> Self {
            let _menu_lock = MENU_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let mut host = mekanism_test_host::TestHost::default();
            let honey_id = Identifier::parse("minecraft:honey_bottle").unwrap();
            let sugar_id = Identifier::parse("minecraft:sugar").unwrap();
            let bottle_id = Identifier::parse("minecraft:glass_bottle").unwrap();
            let log_id = Identifier::parse("minecraft:oak_log").unwrap();
            let stone_id = Identifier::parse("minecraft:stone").unwrap();
            host.fake
                .registries
                .resolve_items([
                    honey_id.clone(),
                    sugar_id.clone(),
                    bottle_id.clone(),
                    log_id.clone(),
                    stone_id.clone(),
                ])
                .unwrap();
            for (id, max) in [
                ("minecraft:honey_bottle", 16),
                ("minecraft:sugar", 64),
                ("minecraft:glass_bottle", 64),
                ("minecraft:oak_log", 64),
                ("minecraft:stone", 64),
            ] {
                host.fake
                    .registries
                    .item_component(id, "minecraft:max_stack_size", Tag::Int(max));
            }
            let honey_key = host.fake.item_key(&honey_id).unwrap();
            let sugar_key = host.fake.item_key(&sugar_id).unwrap();
            let bottle_key = host.fake.item_key(&bottle_id).unwrap();
            let log_key = host.fake.item_key(&log_id).unwrap();
            let stone_key = host.fake.item_key(&stone_id).unwrap();

            let level = host.fake.level.level();
            assert!(level.set_game_rule(
                &mut host,
                "minecraft:limited_crafting",
                GameRuleValue::Bool(false)
            ));

            // Vanilla sugar_from_honey_bottle.json placed at grid slot 7.
            let mut pattern = [None; 9];
            pattern[7] = Some(honey_key);
            let mut remainders = vec![None; 9];
            remainders[7] = ItemStack::new(bottle_key, 1);
            host.crafting_recipes.insert(
                ("minecraft:crafting".to_owned(), 3, 3, pattern.to_vec()),
                RecipeMatch::new(
                    Identifier::parse("minecraft:sugar_from_honey_bottle").unwrap(),
                    ItemStack::new(sugar_key, 3).unwrap(),
                    remainders,
                    0.0,
                    0,
                ),
            );

            host.fake.join(42, 100);
            host.fake.resolve_entity_types().unwrap();
            let player = host.player(42).unwrap();
            let menu_key = host
                .fake
                .registries
                .menu_type("mekanism:qio_dashboard", 0)
                .expect("menu key");
            let menu = player
                .open_mod_menu(&mut host, ModMenuOpen::new(menu_key, Text::literal("QIO")))
                .expect("open menu")
                .expect("live menu");
            host.menu_player_slot_base.insert(menu, 30);

            let store = QioStore::new(Arc::new(crate::global_lookup::QioGlobalItemLookup::new()));
            let stone = ItemResource::of(&ItemStack::of(stone_key));
            let drive_res = drive_stack_with(
                &stone,
                DriveContents::EMPTY,
                DriveMetadata {
                    count: 0,
                    types: 0,
                    capacity: DriveCapacity {
                        count: 1_000,
                        types: 16,
                    },
                },
            )
            .unwrap();
            let drive_slot = QioDriveSlot::new(0, 0, 0);
            drive_slot
                .slot()
                .set_contents(LargeResourceStack::of(drive_res.clone(), 1).unwrap(), None)
                .unwrap();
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

            let recipes: Arc<dyn CraftingRecipes> = Arc::new(LevelCraftingRecipes::new(level));
            let handle = StoreHandle::fixed(Arc::clone(&store));
            let windows = (0..MAX_CRAFTING_WINDOWS)
                .map(|index| {
                    QioCraftingWindow::new(
                        index as u8,
                        Arc::clone(&handle),
                        Arc::clone(&recipes),
                        [[0, 0]; SLOTS_PER_WINDOW],
                        [0, 0],
                    )
                })
                .collect();
            let viewer = QioItemViewer::new(handle, windows, true);
            Self {
                _menu_lock,
                host,
                player,
                menu,
                store,
                viewer,
                honey: ItemResource::of(&ItemStack::of(honey_key)),
                sugar: ItemResource::of(&ItemStack::of(sugar_key)),
                bottle: ItemResource::of(&ItemStack::of(bottle_key)),
                log: ItemResource::of(&ItemStack::of(log_key)),
                stone,
            }
        }
    }

    /// QIOCraftingWindow.java:190-228, 439-578: crafting with remainders from grid 2 commits
    /// output, ingredient debit, remainder, crafted stat, and recipe unlock exactly once while
    /// leaving grids 0 and 1 independent and rolling back cleanly on abort.
    #[test]
    fn crafting_with_remainders_from_one_of_three_grids_commits_once_and_rolls_back_on_abort() {
        let mut f = CraftingFixture::new();
        // Seed all three grids independently: grid 0 has oak_log, grid 1 has stone, grid 2 has honey_bottle.
        f.viewer
            .window(0)
            .unwrap()
            .input_slot(0)
            .set_contents(LargeResourceStack::of(f.log.clone(), 2).unwrap(), None)
            .unwrap();
        f.viewer
            .window(1)
            .unwrap()
            .input_slot(3)
            .set_contents(LargeResourceStack::of(f.stone.clone(), 4).unwrap(), None)
            .unwrap();
        f.viewer
            .window(2)
            .unwrap()
            .input_slot(7)
            .set_contents(LargeResourceStack::of(f.honey.clone(), 1).unwrap(), None)
            .unwrap();
        for idx in 0..MAX_CRAFTING_WINDOWS {
            f.viewer.window(idx).unwrap().tick(&mut f.host);
        }

        let grid2 = f.viewer.window(2).unwrap();
        assert_eq!(
            grid2.output_slot().base().as_item_stack(),
            f.sugar.to_stack(3)
        );
        let inv = ViewerInventory::new(&f.host, f.menu).expect("viewer inventory");
        let selected = Some(grid2.window_data());

        // Aborted outer transaction must roll back output, input debit, remainder, stat, and recipe discovery.
        let aborted = f.host.transaction(|host, _| -> Result<(), ()> {
            assert!(
                f.viewer
                    .take_crafting_result(host, f.player, selected, &inv, &inv.slots)
            );
            Err(())
        });
        assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
        assert_eq!(f.menu.carried(&f.host), Some(None));
        assert_eq!(grid2.input_slot(7).resource(), Some(f.honey.clone()));
        assert_eq!(
            f.player.stat(&f.host, StatType::Crafted, "minecraft:sugar"),
            Some(0)
        );
        assert_eq!(
            f.player
                .has_discovered_recipe(&f.host, "minecraft:sugar_from_honey_bottle"),
            Some(false)
        );
        assert!(f.host.awarded_experience.is_empty());

        // Committed take commits output, debit, remainder, crafted stat, and recipe unlock once.
        assert!(
            f.viewer
                .take_crafting_result(&mut f.host, f.player, selected, &inv, &inv.slots)
        );
        assert!(
            !f.viewer
                .take_crafting_result(&mut f.host, f.player, selected, &inv, &inv.slots),
            "second click before tick must not repeat the craft"
        );
        assert_eq!(f.menu.carried(&f.host), Some(f.sugar.to_stack(3)));
        assert_eq!(grid2.input_slot(7).resource(), Some(f.bottle.clone()));
        assert_eq!(grid2.input_slot(7).amount_as_int(), 1);
        assert_eq!(
            f.player.stat(&f.host, StatType::Crafted, "minecraft:sugar"),
            Some(3)
        );
        assert_eq!(
            f.player
                .has_discovered_recipe(&f.host, "minecraft:sugar_from_honey_bottle"),
            Some(true)
        );
        assert!(f.host.awarded_experience.is_empty());

        // Grids 0 and 1 remain completely untouched.
        assert_eq!(f.viewer.window(0).unwrap().input_slot(0).amount_as_int(), 2);
        assert_eq!(f.viewer.window(1).unwrap().input_slot(3).amount_as_int(), 4);
    }

    /// QIOCraftingWindow.java:503-578: when the frequency refills the grid input, the remainder
    /// routes to player inventory first, then to the QIO frequency, and rolls back if nowhere fits.
    #[test]
    fn remainder_routes_from_full_source_cell_to_player_then_frequency_and_rolls_back_when_full() {
        let mut f = CraftingFixture::new();
        f.host
            .transaction(|host, tx| -> Result<(), InvalidTransactionContext> {
                assert_eq!(f.store.mass_insert(host, tx, &f.honey, 2)?, 2);
                Ok(())
            })
            .unwrap();
        let grid1 = f.viewer.window(1).unwrap();
        grid1
            .input_slot(7)
            .set_contents(LargeResourceStack::of(f.honey.clone(), 1).unwrap(), None)
            .unwrap();
        grid1.tick(&mut f.host);
        let inv = ViewerInventory::new(&f.host, f.menu).expect("viewer inventory");
        let selected = Some(grid1.window_data());

        // Craft 1: frequency supplies the honey bottle so cell 7 stays occupied; glass bottle goes
        // into player inventory slot 0.
        assert!(
            f.viewer
                .take_crafting_result(&mut f.host, f.player, selected, &inv, &inv.slots)
        );
        assert_eq!(f.store.stored(&f.honey), 1);
        assert_eq!(grid1.input_slot(7).resource(), Some(f.honey.clone()));
        assert_eq!(
            f.host
                .fake
                .players
                .get(f.player.uuid())
                .unwrap()
                .slots
                .get(&0),
            f.bottle.to_stack(1).as_ref()
        );

        // Fill all 36 player slots with stone so player inventory cannot take another bottle;
        // clear cursor and craft again -> bottle routes into the QIO frequency.
        f.host.menu_carried.insert(f.menu, None);
        for slot in 0..36_i32 {
            f.host
                .fake
                .players
                .get_mut(f.player.uuid())
                .unwrap()
                .slots
                .insert(slot, f.stone.to_stack(64).unwrap());
        }
        assert!(
            f.viewer
                .take_crafting_result(&mut f.host, f.player, selected, &inv, &inv.slots)
        );
        assert_eq!(f.store.stored(&f.honey), 0);
        assert_eq!(f.store.stored(&f.bottle), 1);
        assert_eq!(
            f.player.stat(&f.host, StatType::Crafted, "minecraft:sugar"),
            Some(6)
        );

        // Craft 3: fill the QIO drive to capacity (1_000 total items) while keeping 1 honey in
        // slot 7 and 36 full player slots; remainder now has nowhere to go -> craft rolls back!
        let remaining_cap = f.store.total_count_capacity() - f.store.total_count();
        f.host
            .transaction(|host, tx| -> Result<(), InvalidTransactionContext> {
                assert_eq!(
                    f.store.mass_insert(host, tx, &f.stone, remaining_cap)?,
                    remaining_cap
                );
                Ok(())
            })
            .unwrap();
        // Put 2 honey in grid cell 7 so the cell stays occupied after consuming 1 honey.
        grid1
            .input_slot(7)
            .set_contents(LargeResourceStack::of(f.honey.clone(), 2).unwrap(), None)
            .unwrap();
        grid1.tick(&mut f.host);
        f.host.menu_carried.insert(f.menu, None);
        assert!(
            !f.viewer
                .take_crafting_result(&mut f.host, f.player, selected, &inv, &inv.slots),
            "craft must roll back when no transactional destination can accept the remainder"
        );
        assert_eq!(grid1.input_slot(7).amount_as_int(), 2);
        assert_eq!(f.menu.carried(&f.host), Some(None));
        assert_eq!(
            f.player.stat(&f.host, StatType::Crafted, "minecraft:sugar"),
            Some(6)
        );
    }
}
