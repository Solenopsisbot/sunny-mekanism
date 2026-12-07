// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What a viewer's "+" does for Mekanism's menus (`RVTransferUtils`, `QIOCraftingTransferHandler`).
//!
//! Three pieces:
//!
//! - [`PendingTransfers`]: a transfer the server answers later. JEI's transfer callback runs after
//!   the server replies, so Java keeps one completion per transfer id (`RVTransferUtils`).
//! - [`formulaic_input_slots`]/[`formulaic_crafting_slots`]: which slots of the Formulaic
//!   Assemblicator a vanilla crafting recipe fills (`RVTransferUtils`).
//! - [`plan_transfer`]: whether the QIO dashboard's crafting grid can make a recipe, which of its
//!   inputs are missing, and how many sets fit (`QIOCraftingTransferHandler.transferRecipe`).
//!
//! Sunrise's own transfer path is `RecipesClientHost::transfer_recipe_id`, whose answer is a
//! [`RecipeTransferResult`] (`Moves`, `Missing`, `NoRoom`, `NotIntoMenu`): the game asks the open
//! mod menu's `menu_transfer` part first and then makes its own grid transfer. The QIO plan maps
//! onto it, see [`QioDecision::result`].
//!
//! **Not ported**: `hasRoomToShuffle` (the client-side estimate of whether the player's inventory
//! and the frequency have room for the items the grid already holds), which Java answers `NoRoom`
//! from, and the UUID-based second matching pass, which exists to compare items that differ only
//! in server-side NBT. `docs/gaps/port-e12a.md` and `PORTING.md` record both.

use mekanism_api::AutomationType;
use mekanism_api::resource::ResourceContainer;
use mekanism_inventory::slot::ContainerSlotType;
use mekanism_menus::container::{MenuLayout, RecipeMenuHandler};
use mekanism_menus::quick_move::MenuSlots;
use mekanism_menus::slot::MenuSlot;
use mekanism_qio::transfer::{ItemTypeSource, SingularItemTypeSource};
use mod_api::{
    Host, HostTransaction, ItemResource, RecipeTransferResult, ResourceHandler, ServerHost,
};
use std::collections::{HashMap, HashSet};

/// One completed transfer's callback, run with whether it succeeded
/// (`RVTransferUtils.registerTransfer`).
pub type TransferCompletion = Box<dyn FnOnce(bool) + Send>;

/// The transfers waiting for the server's answer, by transfer id (`RVTransferUtils`'s
/// `pendingTransfers`).
///
/// A viewer that asks for a completion number hands the id to the server and registers the
/// callback here; the answer completes it once. An id registered again replaces the earlier
/// callback, as Java's `Int2ObjectOpenHashMap.put` does.
#[derive(Default)]
pub struct PendingTransfers {
    pending: std::collections::BTreeMap<i32, TransferCompletion>,
}

impl PendingTransfers {
    /// No transfers waiting.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `completion` for `transfer_id` (`registerTransfer`).
    pub fn register(&mut self, transfer_id: i32, completion: TransferCompletion) {
        self.pending.insert(transfer_id, completion);
    }

    /// Runs and forgets the callback for `transfer_id` (`completeTransfer`), answering whether
    /// there was one.
    pub fn complete(&mut self, transfer_id: i32, successful: bool) -> bool {
        match self.pending.remove(&transfer_id) {
            Some(completion) => {
                completion(successful);
                true
            }
            None => false,
        }
    }

    /// Forgets every waiting transfer without running it (`clearPendingTransfers`).
    pub fn clear(&mut self) {
        self.pending.clear();
    }

    /// How many transfers are waiting.
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// Whether none is waiting.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
}

/// Live viewer requests. A reply may arrive in any order. Never hold the store lock
/// across a transport call or a completion: either may immediately start another request.
static LIVE: std::sync::LazyLock<std::sync::Mutex<PendingTransfers>> =
    std::sync::LazyLock::new(Default::default);
static NEXT_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn request(send: impl FnOnce(i32) -> bool, completion: TransferCompletion) {
    let id = {
        let mut pending = LIVE.lock().unwrap_or_else(|e| e.into_inner());
        let id = loop {
            let next = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) as i32;
            if next != -1 && !pending.pending.contains_key(&next) {
                break next;
            }
        };
        pending.register(id, completion);
        id
    };
    if !send(id) {
        complete_transfer(id, false);
    }
}

pub fn complete_transfer(id: i32, successful: bool) -> bool {
    let callback = LIVE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .pending
        .remove(&id);
    if let Some(callback) = callback {
        callback(successful);
        true
    } else {
        false
    }
}

pub fn clear_pending() {
    LIVE.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// The Formulaic Assemblicator's input slots: the player's inventory and every input slot
/// (`RVTransferUtils.getFormulaicInputSlots`).
///
/// Java lists the player's slots first, then the container's input slots, which is the order the
/// recipe's ingredients are filled in.
pub fn formulaic_input_slots(slots: &MenuSlots) -> Vec<MenuSlot> {
    let mut inputs: Vec<MenuSlot> = slots
        .all()
        .iter()
        .filter(|slot| matches!(slot, MenuSlot::Player(_)))
        .cloned()
        .collect();
    inputs.extend(
        slots
            .container()
            .into_iter()
            .filter(|slot| slot.slot_type() == ContainerSlotType::Input),
    );
    inputs
}

/// The Formulaic Assemblicator's nine crafting slots (`RVTransferUtils.getFormulaicCraftingSlots`):
/// the container slots whose contents only say whether the formula is valid.
pub fn formulaic_crafting_slots(slots: &MenuSlots) -> Vec<MenuSlot> {
    slots
        .container()
        .into_iter()
        .filter(|slot| slot.slot_type() == ContainerSlotType::Validity)
        .collect()
}

/// The Formulaic Assemblicator's input and crafting slots, from its menu
/// (`FormulaicAssemblicatorContainer`).
pub fn formulaic_slots(menu: &MenuLayout) -> (Vec<MenuSlot>, Vec<MenuSlot>) {
    (
        formulaic_input_slots(menu.slots()),
        formulaic_crafting_slots(menu.slots()),
    )
}

/// One input of the recipe the viewer shows (`RVRecipeSlot`): what a slot accepts and what the
/// viewer currently displays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QioInput {
    /// Every item the slot accepts, in the viewer's order (`itemStacks`).
    pub valid: Vec<ItemResource>,
    /// The item the viewer shows in the slot (`displayedIngredient`), which is tried first.
    pub displayed: Option<ItemResource>,
}

/// Where one input's items come from (`QIOCraftingTransferHandler`'s `sources` map).
#[derive(Clone, Debug, PartialEq)]
pub struct QioInputPlan {
    /// The input's index in the recipe.
    pub slot: usize,
    /// The item chosen for it.
    pub item: ItemResource,
    /// How many and from where: each grid or network source and its amount.
    pub sources: Vec<SingularItemTypeSource>,
}

/// What the QIO dashboard's crafting grid would do with a recipe
/// (`QIOCraftingTransferHandler.transferRecipe`'s answer).
#[derive(Clone, Debug, PartialEq)]
pub enum QioDecision {
    /// The grid already makes the recipe, so there is nothing to move
    /// (`transferRecipe`'s early return).
    Matches,
    /// The recipe can be made: how many sets would fit, and, when executing, where each input
    /// comes from.
    Moves {
        /// How many sets of the recipe to make (`toTransfer`).
        sets: i32,
        /// One entry per filled input, in recipe order; empty when only checking.
        inputs: Vec<QioInputPlan>,
    },
    /// These inputs (indices into the recipe's inputs) have no available item.
    Missing(Vec<usize>),
    /// The transfer cannot start: no crafting grid is shown, the amount is below one, or the
    /// recipe has more inputs than the grid holds.
    InternalError,
}

impl QioDecision {
    /// The answer Sunrise's transfer channel takes (`RecipeTransferResult`).
    ///
    /// `Matches` is [`RecipeTransferResult::Moves`]: the channel has no "already fine" answer and
    /// nothing is an error. `NoRoom` is never answered here: the server's fill decides it (see this
    /// module's note).
    pub const fn result(&self) -> RecipeTransferResult {
        match self {
            Self::Moves { .. } | Self::Matches => RecipeTransferResult::Moves,
            Self::Missing(_) => RecipeTransferResult::Missing,
            Self::InternalError => RecipeTransferResult::NotIntoMenu,
        }
    }

    /// The recipe's cells nothing fills, for `RecipeTransferCheck::missing_cells`.
    pub fn missing_cells(&self) -> Vec<u32> {
        match self {
            Self::Missing(cells) => cells.iter().map(|cell| *cell as u32).collect(),
            _ => Vec::new(),
        }
    }
}

/// The grid's input capacity, one set of a crafting recipe (`QIOCraftingWindow.SLOTS_PER_WINDOW`).
pub const GRID_SLOTS: usize = mekanism_qio::crafting::SLOTS_PER_WINDOW;

/// Plans (and, when `execute`, consumes from) a QIO transfer of one recipe into the dashboard's
/// grid (`QIOCraftingTransferHandler.transferRecipe`).
///
/// `available` is the network's, the grid's and the player's items per item form, exactly what
/// `CraftingTransferHelper::reverse_lookup` holds; the plan consumes from it when `execute` is set,
/// so a check followed by an execution needs a fresh map, as Java's helper is rebuilt per call.
/// `grid_matches` says whether the crafting window already makes the recipe, which Java only asks
/// when not executing.
///
/// Java's `nonEmptyCraftingSlots` argument feeds only `hasRoomToShuffle`, which is not ported, so
/// the port always computes the amount a check would move.
pub fn plan_transfer(
    host: &dyn Host,
    available: &mut HashMap<ItemResource, ItemTypeSource>,
    inputs: &[QioInput],
    transfer_amount: i32,
    grid_selected: bool,
    grid_matches: impl FnOnce() -> bool,
    execute: bool,
) -> QioDecision {
    if transfer_amount < 1 {
        // `transferAmount < 1`: the caller asked for an invalid amount.
        return QioDecision::InternalError;
    }
    if !grid_selected {
        // No crafting grid is shown, so the plus button is hidden.
        return QioDecision::InternalError;
    }
    if !execute && grid_matches() {
        return QioDecision::Matches;
    }
    if inputs.len() > GRID_SLOTS {
        return QioDecision::InternalError;
    }
    // Each filled input's item forms, the displayed one first, in the viewer's order.
    let mut tracked: Vec<(usize, Vec<ItemResource>)> = Vec::with_capacity(inputs.len());
    for (index, input) in inputs.iter().enumerate() {
        if input.valid.is_empty() && input.displayed.is_none() {
            continue;
        }
        let mut forms: Vec<ItemResource> = Vec::with_capacity(input.valid.len() + 1);
        if let Some(displayed) = &input.displayed {
            forms.push(displayed.clone());
        }
        for valid in &input.valid {
            if !forms.contains(valid) {
                forms.push(valid.clone());
            }
        }
        tracked.push((index, forms));
    }
    // Match each input to one item form that still has something left.
    let mut matched: Vec<(ItemResource, Vec<usize>)> = Vec::with_capacity(tracked.len());
    let mut missing: Vec<usize> = Vec::new();
    for (index, forms) in &tracked {
        let mut found = None;
        for form in forms {
            let Some(source) = available.get_mut(form) else {
                continue;
            };
            if source.has_more_remaining() {
                source.match_found();
                found = Some(form.clone());
                break;
            }
        }
        match found {
            Some(form) => match matched.iter_mut().find(|(item, _)| item == &form) {
                Some((_, slots)) => slots.push(*index),
                None => matched.push((form, vec![*index])),
            },
            None => missing.push(*index),
        }
    }
    if !missing.is_empty() {
        // Java reports the slots in its map's iteration order; the port reports them in recipe
        // order, which is the order a viewer draws them in.
        missing.sort_unstable();
        return QioDecision::Missing(missing);
    }
    let mut sets = transfer_amount;
    if sets > 1 {
        for (item, slots) in &matched {
            let Some(source) = available.get_mut(item) else {
                return QioDecision::InternalError;
            };
            let max_stack = mekanism_qio::menu::stack_size(host, item);
            // An item that stacks to one, such as a bucket, does not cap the other items' sets.
            let max = if max_stack <= 1 {
                sets
            } else {
                sets.min(max_stack)
            };
            sets = max.min((source.available() / slots.len() as i64) as i32);
            if sets == 1 {
                break;
            }
        }
    }
    if !execute {
        return QioDecision::Moves {
            sets,
            inputs: Vec::new(),
        };
    }
    let mut plans = Vec::with_capacity(matched.len());
    for (item, slots) in &matched {
        let Some(source) = available.get_mut(item) else {
            return QioDecision::InternalError;
        };
        let per_slot = sets.min(mekanism_qio::menu::stack_size(host, item));
        for slot in slots {
            let sources = source.use_amount(per_slot);
            if sources.is_empty() {
                return QioDecision::InternalError;
            }
            plans.push(QioInputPlan {
                slot: *slot,
                item: item.clone(),
                sources,
            });
        }
    }
    plans.sort_by_key(|plan| plan.slot);
    QioDecision::Moves {
        sets,
        inputs: plans,
    }
}

/// One solved destination slot inside a chosen machine or factory process lane
/// (`PacketTransferMekanismRecipe`'s `resultState`, `TileEntitySawingFactory.java:171`).
#[derive(Clone, Debug, PartialEq)]
pub struct ProcessSlotTarget {
    /// Index into `RecipeContainers::inputs` for the chosen process lane.
    pub slot: usize,
    /// Item resource to place into that slot.
    pub item: ItemResource,
    /// Required positive stack count for that slot.
    pub amount: i32,
}

/// Result of an atomic per-process recipe transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessTransferOutcome {
    /// At least one item moved and the transaction committed.
    Transferred,
    /// Every target slot already held the requested item and count; no items moved.
    AlreadyMatched,
}

/// Why a per-process recipe transfer failed atomically (rolling back every slot and inventory
/// change inside the root transaction).
#[derive(Clone, Debug, PartialEq)]
pub enum ProcessTransferError {
    /// No recipe containers exist for the requested factory process index `0..N`.
    InvalidProcess(usize),
    /// The transfer request named no slots.
    EmptyTransfer,
    /// A target requested a non-positive count.
    InvalidAmount { slot: usize, amount: i32 },
    /// A target slot index fell outside `RecipeContainers::inputs`.
    InvalidSlot { slot: usize, available: usize },
    /// Two targets named the same slot index.
    DuplicateSlot(usize),
    /// Existing contents of a destination slot could not be extracted.
    ExtractionFailed(usize),
    /// Target items could not be inserted into the destination slot.
    InsertionFailed(usize),
    /// Player inventory lacked enough of an item to satisfy the lane.
    InsufficientInventory {
        item: ItemResource,
        needed: i32,
        extracted: i32,
    },
    /// Player inventory had no room to take back displaced items from the destination lane.
    ReturnFailed { item: ItemResource, amount: i32 },
    /// The host's transaction commit itself failed.
    TransactionFailed,
}

/// Transfers solved recipe ingredients into a chosen factory process lane `process` (`0..N`,
/// `TileEntitySawingFactory.java:171` / `MekanismContainer.getRecipeContainers(cacheIndex)`),
/// matching `PacketTransferMekanismRecipe` and P76's `transfer_recipe_for_process`.
///
/// The entire move runs inside one root transaction: on any refusal (out-of-range lane, short
/// player stock, unextractable slot, rejected item, or full return inventory), Sunrise rolls back
/// the transaction so player inventory, the target lane, and every other factory lane remain
/// completely unchanged.
pub fn transfer_recipe_for_process(
    host: &mut dyn ServerHost,
    inventory: &dyn ResourceHandler<ItemResource>,
    handler: &dyn RecipeMenuHandler,
    process: usize,
    targets: &[ProcessSlotTarget],
) -> Result<ProcessTransferOutcome, ProcessTransferError> {
    let containers = handler
        .recipe_containers(process)
        .ok_or(ProcessTransferError::InvalidProcess(process))?;
    if targets.is_empty() {
        return Err(ProcessTransferError::EmptyTransfer);
    }
    let mut seen_slots = HashSet::with_capacity(targets.len());
    for target in targets {
        if target.amount <= 0 {
            return Err(ProcessTransferError::InvalidAmount {
                slot: target.slot,
                amount: target.amount,
            });
        }
        if target.slot >= containers.inputs.len() {
            return Err(ProcessTransferError::InvalidSlot {
                slot: target.slot,
                available: containers.inputs.len(),
            });
        }
        if !seen_slots.insert(target.slot) {
            return Err(ProcessTransferError::DuplicateSlot(target.slot));
        }
    }

    match host.transaction(
        |host, tx| -> Result<ProcessTransferOutcome, ProcessTransferError> {
            let mut move_needed = false;
            let mut limbo: HashMap<ItemResource, i32> = HashMap::new();

            // 1. Extract displaced or excess items from the target lane's slots into limbo.
            for target in targets {
                let slot = &containers.inputs[target.slot];
                let Some(current) = slot.resource() else {
                    continue;
                };
                let stored = slot.amount_as_int();
                if current == target.item {
                    if stored == target.amount {
                        continue;
                    }
                    if stored > target.amount {
                        let excess = stored - target.amount;
                        let extracted = slot
                            .extract(&current, excess, host, tx, AutomationType::Manual)
                            .map_err(|_| ProcessTransferError::ExtractionFailed(target.slot))?;
                        if extracted < excess {
                            return Err(ProcessTransferError::ExtractionFailed(target.slot));
                        }
                        move_needed = true;
                        *limbo.entry(current).or_insert(0) += excess;
                    }
                } else {
                    let extracted = slot
                        .extract(&current, stored, host, tx, AutomationType::Manual)
                        .map_err(|_| ProcessTransferError::ExtractionFailed(target.slot))?;
                    if extracted < stored || slot.resource().is_some() {
                        return Err(ProcessTransferError::ExtractionFailed(target.slot));
                    }
                    move_needed = true;
                    *limbo.entry(current).or_insert(0) += stored;
                }
            }

            // 2. Fill each target slot from limbo first, then from the player's inventory.
            for target in targets {
                let slot = &containers.inputs[target.slot];
                let mut needed = target.amount - slot.amount_as_int();
                if needed <= 0 {
                    continue;
                }
                move_needed = true;
                if let Some(in_limbo) = limbo.get(&target.item).copied() {
                    let take = in_limbo.min(needed);
                    let inserted = slot
                        .insert(&target.item, take, host, tx, AutomationType::Manual)
                        .map_err(|_| ProcessTransferError::InsertionFailed(target.slot))?;
                    if inserted != take {
                        return Err(ProcessTransferError::InsertionFailed(target.slot));
                    }
                    if take < in_limbo {
                        limbo.insert(target.item.clone(), in_limbo - take);
                        continue;
                    }
                    limbo.remove(&target.item);
                    needed -= take;
                    if needed == 0 {
                        continue;
                    }
                }
                let extracted = inventory
                    .extract(host, tx, &target.item, needed as u32)
                    .map_err(|_| ProcessTransferError::InsufficientInventory {
                        item: target.item.clone(),
                        needed,
                        extracted: 0,
                    })? as i32;
                if extracted < needed {
                    return Err(ProcessTransferError::InsufficientInventory {
                        item: target.item.clone(),
                        needed,
                        extracted,
                    });
                }
                let inserted = slot
                    .insert(&target.item, needed, host, tx, AutomationType::Manual)
                    .map_err(|_| ProcessTransferError::InsertionFailed(target.slot))?;
                if inserted != needed {
                    return Err(ProcessTransferError::InsertionFailed(target.slot));
                }
            }

            // 3. Return any remaining displaced items to the player's inventory.
            for (item, amount) in limbo {
                let inserted = inventory
                    .insert(host, tx, &item, amount as u32)
                    .map_err(|_| ProcessTransferError::ReturnFailed {
                        item: item.clone(),
                        amount,
                    })? as i32;
                if inserted != amount {
                    return Err(ProcessTransferError::ReturnFailed { item, amount });
                }
            }

            Ok(if move_needed {
                ProcessTransferOutcome::Transferred
            } else {
                ProcessTransferOutcome::AlreadyMatched
            })
        },
    ) {
        Ok(outcome) => Ok(outcome),
        Err(mod_api::TransactionError::Aborted(error)) => Err(error),
        Err(_) => Err(ProcessTransferError::TransactionFailed),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn replies_complete_the_request_that_was_sent() {
        use std::sync::{Arc, Mutex};
        let replies = Arc::new(Mutex::new(Vec::new()));
        let mut sent = Vec::new();
        for label in ["first", "second"] {
            let replies = replies.clone();
            request(
                |id| {
                    sent.push(id);
                    true
                },
                Box::new(move |ok| replies.lock().unwrap().push((label, ok))),
            );
        }
        // RVTransferUtils.completeTransfer removes the callback for the packet's own id.
        assert!(complete_transfer(sent[1], false));
        assert!(complete_transfer(sent[0], true));
        assert!(!complete_transfer(sent[1], true));
        assert_eq!(
            *replies.lock().unwrap(),
            [("second", false), ("first", true)]
        );
    }

    use super::*;
    use crate::test_support::host_with;
    use mekanism_menus::slot::{MenuSlot, PlayerSlot};
    use mod_api::ItemStack;
    use std::sync::Arc;

    fn stack(host: &dyn Host, id: &str) -> ItemStack {
        let key = host
            .item_key(&mod_api::Identifier::parse(id).unwrap())
            .expect("a resolved item");
        ItemStack::new(key, 1).expect("a one-item stack")
    }

    fn source_with(slot: i8, count: i32) -> ItemTypeSource {
        let mut source = ItemTypeSource::default();
        source.add_slot(slot, count);
        source
    }

    /// `registerTransfer`/`completeTransfer`: the callback runs once, with the server's answer,
    /// and an unknown id completes nothing. `clearPendingTransfers` drops the rest.
    #[test]
    fn a_transfer_completes_once_with_its_answer() {
        let mut pending = PendingTransfers::new();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        for (id, _answer) in [(7, true), (8, false)] {
            let seen = Arc::clone(&seen);
            pending.register(id, Box::new(move |ok| seen.lock().unwrap().push((id, ok))));
        }
        assert_eq!(pending.len(), 2);
        assert!(pending.complete(8, false));
        assert_eq!(*seen.lock().unwrap(), vec![(8, false)]);
        assert_eq!(pending.len(), 1);
        // A second answer for the same transfer has no callback left.
        assert!(!pending.complete(8, true));
        pending.clear();
        assert!(pending.is_empty());
        assert!(!pending.complete(7, true));
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    /// `getFormulaicInputSlots`/`getFormulaicCraftingSlots`: the player's slots and the input
    /// slots take ingredients, the nine validity slots are the crafting grid, and an ordinary
    /// container slot is neither.
    #[test]
    fn the_formulaic_assembler_fills_its_inputs_and_its_grid() {
        use mekanism_inventory::slot::{BasicInventorySlot, InputInventorySlot};
        let input = InputInventorySlot::at(None, 10, 10).base().clone();
        let validity =
            mekanism_inventory::slot::FormulaicCraftingSlot::at(Arc::new(|| false), None, 10, 40)
                .base()
                .clone();
        let plain = BasicInventorySlot::create(
            64,
            |_: &ItemResource, _: mekanism_api::AutomationType| true,
            |_: &ItemResource, _: mekanism_api::AutomationType| true,
            |_: &dyn Host, _: &ItemResource| true,
            None,
            None,
            None,
            0,
            0,
        );
        let mut slots = MenuSlots::new();
        slots.add(MenuSlot::Player(PlayerSlot::hot_bar(0, [8, 140])));
        slots.add(MenuSlot::container(input));
        slots.add(MenuSlot::container(validity));
        slots.add(MenuSlot::container(plain));
        let inputs = formulaic_input_slots(&slots);
        assert_eq!(inputs.len(), 2);
        assert!(matches!(inputs[0], MenuSlot::Player(_)));
        assert_eq!(inputs[1].slot_type(), ContainerSlotType::Input);
        let crafting = formulaic_crafting_slots(&slots);
        assert_eq!(crafting.len(), 1);
        assert_eq!(crafting[0].slot_type(), ContainerSlotType::Validity);
    }

    /// `transferRecipe`: every input matched gives the full amount, and the answer is `Moves`.
    #[test]
    fn a_matched_recipe_moves() {
        let host = host_with(&["minecraft:stone", "minecraft:diamond"]);
        let stone = ItemResource::of(&stack(&host, "minecraft:stone"));
        let diamond = ItemResource::of(&stack(&host, "minecraft:diamond"));
        let mut available = HashMap::from([
            (stone.clone(), source_with(9, 3)),
            (diamond.clone(), source_with(10, 2)),
        ]);
        let decision = plan_transfer(
            &host,
            &mut available,
            &[
                QioInput {
                    valid: vec![stone.clone()],
                    displayed: Some(stone),
                },
                QioInput {
                    valid: vec![diamond.clone()],
                    displayed: None,
                },
            ],
            1,
            true,
            || false,
            false,
        );
        assert_eq!(
            decision,
            QioDecision::Moves {
                sets: 1,
                inputs: Vec::new()
            }
        );
        assert_eq!(decision.result(), RecipeTransferResult::Moves);
    }

    /// `transferRecipe`: an input with nothing available names its cell, and the answer is
    /// `Missing` with that cell (`createMissingSlotsError`).
    #[test]
    fn a_missing_input_names_its_cell() {
        let host = host_with(&["minecraft:stone", "minecraft:diamond"]);
        let stone = ItemResource::of(&stack(&host, "minecraft:stone"));
        let diamond = ItemResource::of(&stack(&host, "minecraft:diamond"));
        let mut available = HashMap::from([(stone.clone(), source_with(9, 3))]);
        let decision = plan_transfer(
            &host,
            &mut available,
            &[
                QioInput {
                    valid: vec![stone],
                    displayed: None,
                },
                QioInput {
                    valid: vec![diamond],
                    displayed: None,
                },
            ],
            1,
            true,
            || false,
            false,
        );
        assert_eq!(decision, QioDecision::Missing(vec![1]));
        assert_eq!(decision.result(), RecipeTransferResult::Missing);
        assert_eq!(decision.missing_cells(), vec![1]);
    }

    /// `transferRecipe`'s amount: a form used by two slots only stretches to half its count, and
    /// the amount never exceeds the request.
    #[test]
    fn the_amount_is_capped_by_what_is_available() {
        let host = host_with(&["minecraft:stone"]);
        let stone = ItemResource::of(&stack(&host, "minecraft:stone"));
        let input = QioInput {
            valid: vec![stone.clone()],
            displayed: None,
        };
        let mut available = HashMap::from([(stone.clone(), source_with(9, 5))]);
        let decision = plan_transfer(
            &host,
            &mut available,
            &[input.clone(), input.clone()],
            3,
            true,
            || false,
            false,
        );
        // Five available for two slots is two sets, not three.
        assert_eq!(
            decision,
            QioDecision::Moves {
                sets: 2,
                inputs: Vec::new()
            }
        );
        // One slot with plenty of items gives the whole request.
        let mut available = HashMap::from([(stone, source_with(9, 64))]);
        assert_eq!(
            plan_transfer(&host, &mut available, &[input], 3, true, || false, false),
            QioDecision::Moves {
                sets: 3,
                inputs: Vec::new()
            }
        );
    }

    /// `transferRecipe`'s stack-size rule: an item that stacks to one, such as a bucket, must not
    /// cap the recipe at one set.
    #[test]
    fn a_single_stack_item_does_not_cap_the_sets() {
        let mut host = host_with(&["minecraft:water_bucket"]);
        host.registries.item_component(
            "minecraft:water_bucket",
            "minecraft:max_stack_size",
            mod_api::Tag::Int(1),
        );
        let bucket = ItemResource::of(&stack(&host, "minecraft:water_bucket"));
        let mut available = HashMap::from([(bucket.clone(), source_with(9, 10))]);
        let decision = plan_transfer(
            &host,
            &mut available,
            &[QioInput {
                valid: vec![bucket],
                displayed: None,
            }],
            3,
            true,
            || false,
            false,
        );
        assert_eq!(
            decision,
            QioDecision::Moves {
                sets: 3,
                inputs: Vec::new()
            }
        );
    }

    /// `transferRecipe` with `execute`: the sources are consumed and named, one per input.
    #[test]
    fn executing_a_transfer_names_the_sources_it_took() {
        let host = host_with(&["minecraft:stone"]);
        let stone = ItemResource::of(&stack(&host, "minecraft:stone"));
        let mut available = HashMap::from([(stone.clone(), source_with(9, 4))]);
        let decision = plan_transfer(
            &host,
            &mut available,
            &[QioInput {
                valid: vec![stone.clone()],
                displayed: None,
            }],
            1,
            true,
            || false,
            true,
        );
        let QioDecision::Moves { sets, inputs } = decision else {
            panic!("expected a transfer");
        };
        assert_eq!(sets, 1);
        assert_eq!(inputs.len(), 1);
        assert_eq!(inputs[0].slot, 0);
        assert_eq!(inputs[0].item, stone);
        assert_eq!(inputs[0].sources.len(), 1);
        assert_eq!(inputs[0].sources[0].used(), 1);
    }

    /// `transferRecipe`: a grid that already makes the recipe needs no transfer; no grid, no
    /// amount, or a recipe with more inputs than the grid holds is an internal error.
    #[test]
    fn a_grid_that_matches_and_an_impossible_transfer_are_told_apart() {
        let host = host_with(&[]);
        let mut available = HashMap::new();
        assert_eq!(
            plan_transfer(&host, &mut available, &[], 1, true, || true, false),
            QioDecision::Matches
        );
        assert_eq!(
            plan_transfer(&host, &mut available, &[], 1, false, || false, false),
            QioDecision::InternalError
        );
        assert_eq!(
            plan_transfer(&host, &mut available, &[], 0, true, || false, false),
            QioDecision::InternalError
        );
        let ten = vec![QioInput::default(); GRID_SLOTS + 1];
        assert_eq!(
            plan_transfer(&host, &mut available, &ten, 1, true, || false, false),
            QioDecision::InternalError
        );
        assert_eq!(
            QioDecision::InternalError.result(),
            RecipeTransferResult::NotIntoMenu
        );
    }

    /// `TileEntitySawingFactory.java:171` (`getRecipeContainers(cacheIndex)`) and
    /// `PlaceMekanismRecipe.java:225-320`: transferring into process lane 2 of a 3-lane sawing
    /// factory fills lane 2 from player inventory, returns displaced items, and leaves lanes 0 and
    /// 1 untouched; any failure (short stock, full return inventory, out-of-range process) rolls
    /// back atomically.
    #[test]
    fn per_process_factory_transfer_targets_chosen_lane_and_fails_atomically() {
        use mekanism_inventory::slot::{BasicInventorySlot, InputInventorySlot};
        use mekanism_menus::container::RecipeContainers;
        use mod_api::{Overanswered, ResourceHandler, TransactionContext, TransactionError};

        struct SawingFactoryLanes {
            lanes: Vec<RecipeContainers>,
        }

        impl SawingFactoryLanes {
            fn new(processes: usize) -> Self {
                let lanes = (0..processes)
                    .map(|idx| {
                        let input = InputInventorySlot::at(None, 55 + idx as i32 * 38, 13)
                            .base()
                            .clone();
                        let output = InputInventorySlot::at(None, 55 + idx as i32 * 38, 57)
                            .base()
                            .clone();
                        RecipeContainers::pair(input, output)
                    })
                    .collect();
                Self { lanes }
            }
        }

        impl RecipeMenuHandler for SawingFactoryLanes {
            fn recipe_containers(&self, cache_index: usize) -> Option<RecipeContainers> {
                self.lanes.get(cache_index).cloned()
            }
        }

        struct TestInventory(Vec<Arc<BasicInventorySlot>>);

        impl TestInventory {
            fn new(slots: usize) -> Self {
                Self(
                    (0..slots)
                        .map(|i| {
                            InputInventorySlot::at(None, i as i32 * 18, 0)
                                .base()
                                .clone()
                        })
                        .collect(),
                )
            }
        }

        impl ResourceHandler<ItemResource> for TestInventory {
            fn size(&self, _host: &mut dyn ServerHost) -> usize {
                self.0.len()
            }

            fn resource(&self, _host: &mut dyn ServerHost, index: usize) -> Option<ItemResource> {
                self.0.get(index).and_then(|slot| slot.resource())
            }

            fn amount(&self, _host: &mut dyn ServerHost, index: usize) -> u64 {
                self.0
                    .get(index)
                    .map_or(0, |slot| slot.amount_as_int().max(0) as u64)
            }

            fn capacity(
                &self,
                host: &mut dyn ServerHost,
                index: usize,
                resource: Option<&ItemResource>,
            ) -> u64 {
                self.0
                    .get(index)
                    .map_or(0, |slot| slot.capacity_as_int(host, resource).max(0) as u64)
            }

            fn is_valid(
                &self,
                host: &mut dyn ServerHost,
                index: usize,
                resource: &ItemResource,
            ) -> bool {
                self.0
                    .get(index)
                    .is_some_and(|slot| slot.is_valid(host, resource))
            }

            fn insert_at(
                &self,
                host: &mut dyn ServerHost,
                tx: &TransactionContext,
                index: usize,
                resource: &ItemResource,
                amount: u32,
            ) -> Result<u32, TransactionError<Overanswered>> {
                let Some(slot) = self.0.get(index) else {
                    return Ok(0);
                };
                match slot.insert(resource, amount as i32, host, tx, AutomationType::Manual) {
                    Ok(moved) => Ok(moved as u32),
                    Err(_) => Err(TransactionError::InvalidContext),
                }
            }

            fn extract_at(
                &self,
                host: &mut dyn ServerHost,
                tx: &TransactionContext,
                index: usize,
                resource: &ItemResource,
                amount: u32,
            ) -> Result<u32, TransactionError<Overanswered>> {
                let Some(slot) = self.0.get(index) else {
                    return Ok(0);
                };
                match slot.extract(resource, amount as i32, host, tx, AutomationType::Manual) {
                    Ok(moved) => Ok(moved as u32),
                    Err(_) => Err(TransactionError::InvalidContext),
                }
            }
        }

        let mut host = mekanism_test_host::TestHost::from(host_with(&[
            "minecraft:oak_log",
            "minecraft:birch_log",
            "minecraft:cobblestone",
        ]));
        let oak = ItemResource::of(&stack(&host, "minecraft:oak_log"));
        let birch = ItemResource::of(&stack(&host, "minecraft:birch_log"));
        let cobble = ItemResource::of(&stack(&host, "minecraft:cobblestone"));

        // Seed player inventory: slot 0 = 5 oak logs, slot 1 = empty.
        let seed = |slot: &BasicInventorySlot, item: &ItemResource, count: i64| {
            slot.set_contents(
                mekanism_api::resource::LargeResourceStack::of(item.clone(), count).unwrap(),
                None,
            )
            .unwrap();
        };
        let player_slots = Arc::new(TestInventory::new(2));
        seed(&player_slots.0[0], &oak, 5);

        // 3-lane basic sawing factory: lane 0 holds 3 birch, lane 2 holds 2 cobble.
        let factory = SawingFactoryLanes::new(3);
        seed(&factory.lanes[0].inputs[0], &birch, 3);
        seed(&factory.lanes[2].inputs[0], &cobble, 2);

        let inventory: &dyn ResourceHandler<ItemResource> = player_slots.as_ref();

        // 1. Out-of-range process index refuses cleanly without touching any lane.
        assert_eq!(
            transfer_recipe_for_process(
                &mut host,
                inventory,
                &factory,
                3,
                &[ProcessSlotTarget {
                    slot: 0,
                    item: oak.clone(),
                    amount: 2,
                }],
            ),
            Err(ProcessTransferError::InvalidProcess(3))
        );
        assert_eq!(factory.lanes[0].inputs[0].amount_as_int(), 3);
        assert_eq!(factory.lanes[2].inputs[0].amount_as_int(), 2);

        // 2. Transfer 2 oak logs into lane 2: displaces 2 cobble back into player slot 1,
        //    takes 2 oak from player slot 0, and leaves lanes 0 and 1 untouched.
        assert_eq!(
            transfer_recipe_for_process(
                &mut host,
                inventory,
                &factory,
                2,
                &[ProcessSlotTarget {
                    slot: 0,
                    item: oak.clone(),
                    amount: 2,
                }],
            ),
            Ok(ProcessTransferOutcome::Transferred)
        );
        assert_eq!(factory.lanes[0].inputs[0].resource(), Some(birch.clone()));
        assert_eq!(factory.lanes[0].inputs[0].amount_as_int(), 3);
        assert_eq!(factory.lanes[1].inputs[0].resource(), None);
        assert_eq!(factory.lanes[2].inputs[0].resource(), Some(oak.clone()));
        assert_eq!(factory.lanes[2].inputs[0].amount_as_int(), 2);
        assert_eq!(player_slots.0[0].resource(), Some(oak.clone()));
        assert_eq!(player_slots.0[0].amount_as_int(), 3);
        assert_eq!(player_slots.0[1].resource(), Some(cobble.clone()));
        assert_eq!(player_slots.0[1].amount_as_int(), 2);

        // 3. Repeating the exact same transfer reports AlreadyMatched with no move.
        assert_eq!(
            transfer_recipe_for_process(
                &mut host,
                inventory,
                &factory,
                2,
                &[ProcessSlotTarget {
                    slot: 0,
                    item: oak.clone(),
                    amount: 2,
                }],
            ),
            Ok(ProcessTransferOutcome::AlreadyMatched)
        );

        // 4. Atomic rollback on insufficient player stock: asking lane 2 for 10 birch logs fails
        //    and leaves lane 2's 2 oak logs AND player's slots completely intact!
        assert_eq!(
            transfer_recipe_for_process(
                &mut host,
                inventory,
                &factory,
                2,
                &[ProcessSlotTarget {
                    slot: 0,
                    item: birch.clone(),
                    amount: 10,
                }],
            ),
            Err(ProcessTransferError::InsufficientInventory {
                item: birch.clone(),
                needed: 10,
                extracted: 0,
            })
        );
        assert_eq!(factory.lanes[2].inputs[0].resource(), Some(oak.clone()));
        assert_eq!(factory.lanes[2].inputs[0].amount_as_int(), 2);
        assert_eq!(player_slots.0[0].amount_as_int(), 3);
        assert_eq!(player_slots.0[1].amount_as_int(), 2);

        // 5. Atomic rollback when player inventory has no room for displaced items:
        //    fill both player slots to 64 (slot 0 = 64 oak, slot 1 = 64 cobble), try displacing
        //    lane 0's 3 birch logs with 1 oak -> ReturnFailed rolls back BOTH lane 0 and slot 0!
        seed(&player_slots.0[0], &oak, 64);
        seed(&player_slots.0[1], &cobble, 64);
        assert_eq!(
            transfer_recipe_for_process(
                &mut host,
                inventory,
                &factory,
                0,
                &[ProcessSlotTarget {
                    slot: 0,
                    item: oak.clone(),
                    amount: 1,
                }],
            ),
            Err(ProcessTransferError::ReturnFailed {
                item: birch.clone(),
                amount: 3,
            })
        );
        assert_eq!(factory.lanes[0].inputs[0].resource(), Some(birch));
        assert_eq!(factory.lanes[0].inputs[0].amount_as_int(), 3);
        assert_eq!(player_slots.0[0].amount_as_int(), 64);
        assert_eq!(player_slots.0[1].amount_as_int(), 64);
    }
}
