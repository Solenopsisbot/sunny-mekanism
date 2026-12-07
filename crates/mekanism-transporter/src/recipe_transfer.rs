// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Moving a recipe's items into a machine's input slots (`mekanism.common.lib.recipetransfer`).
//!
//! A recipe viewer's "transfer" button asks a machine to fill its inputs from the player's
//! inventory. [`RecipeIngredientResolver::solve_for`] decides *what* each input slot should hold —
//! which items are already there and valid, which can be pulled in, and how much — and
//! [`PlaceRecipe::try_transfer`] actually moves them, returning whatever the slots held in excess
//! to the player.
//!
//! The whole of it runs in the caller's transaction, so a transfer that cannot be completed leaves
//! the inventory and the machine exactly as they were.
//!
//! Package B6/B9's menus own the other half: the `PostPlaceAction` a vanilla recipe book expects,
//! the recipe-kind dispatch (which recipe's item inputs a machine has) and vanilla's
//! `PlayerInventoryWrapper`. They call [`PlaceRecipe::place_recipe`] with the ingredients and slots
//! they resolved. See `docs/gaps/port-e7.md`.

use mekanism_api::AutomationType;
use mekanism_api::inventory::InventorySlot;
use mekanism_inventory::transit::ItemHandler;
use mekanism_recipes::ingredient::InputIngredient;
use mekanism_recipes::ingredient::ItemStackIngredient;
use mod_api::{HostTransaction, ItemResource, ServerHost, TransactionContext, TransactionError};
use std::collections::HashMap;
use std::sync::Arc;

/// One input slot's target contents (`Int2ObjectMap<ResourceStack<ItemResource>>`'s value).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Solution {
    /// The index of the input slot it belongs to.
    pub slot: usize,
    /// The item that slot should hold.
    pub item: ItemResource,
    /// How many of it.
    pub amount: i32,
}

/// What a recipe placement's outcome is, and where a "no action" answer differs from a success
/// (`RecipePlacementHelper`).
///
/// Java's `RESULT` is vanilla's `RecipeBookMenu.PostPlaceAction` for the recipe book; the port
/// leaves it generic so the menu package can use its own answer and a machine its own return type.
pub trait RecipePlacementHelper<R> {
    /// The player's inventory, as the handler items are taken from and returned to
    /// (`itemHandler`).
    fn item_handler(&self) -> &ItemHandler;

    /// Returns `amount` of `resource` to the player (`sendItemsToPlayerInventory`).
    ///
    /// The default puts it in the inventory and answers whether all of it fit
    /// (`ResourceHandlerUtil.insertStacking`); a menu that may drop items on the floor overrides
    /// it.
    fn send_items_to_player_inventory(
        &self,
        host: &mut dyn ServerHost,
        resource: &ItemResource,
        amount: i32,
        tx: &TransactionContext,
    ) -> bool {
        if amount <= 0 {
            return true;
        }
        let inserted = match self
            .item_handler()
            .insert(host, tx, resource, amount as u32)
        {
            Ok(moved) => moved,
            Err(error) => {
                log::error!("Recipe placement insert failed: {error:?}");
                return false;
            }
        };
        inserted == amount as u32
    }

    /// The answer for a transfer that had nothing to do (`successNoAction`).
    fn success_no_action(&self) -> R
    where
        R: Sized,
    {
        self.success()
    }

    /// The answer for a transfer that moved something (`success`).
    fn success(&self) -> R;

    /// The answer for a transfer that failed (`error`).
    fn error(&self) -> R;

    /// An input slot lacks what its ingredient needs (`missingItems`).
    fn missing_items(&self, _slot: usize) -> R
    where
        R: Sized,
    {
        self.error()
    }

    /// There is no room for what the input slots held (`notEnoughRoom`).
    fn not_enough_room(&self) -> R
    where
        R: Sized,
    {
        self.error()
    }

    /// An input slot holds something that cannot be extracted (`unableToClearInput`).
    fn unable_to_clear_input(&self, _slot: usize) -> R
    where
        R: Sized,
    {
        self.error()
    }

    /// Records that `slot`'s contents came from `resource` (`markInputUsed`).
    fn mark_input_used(&self, _slot: usize, _resource: &ItemResource, _amount: i32) {}

    /// Whether the whole available amount is moved rather than just enough for the recipe
    /// (`useMaxItems`).
    fn use_max_items(&self) -> bool;
}

/// What one item type can fill (`ResourceInfo`).
struct ResourceInfo {
    /// How much of it is available (`available`).
    available: i32,
    /// The input slots it is valid for (`ingredientsValidFor`).
    valid_for: Vec<usize>,
}

/// Works out what each input slot should hold (`RecipeIngredientResolver`).
pub struct RecipeIngredientResolver;

impl RecipeIngredientResolver {
    /// The item each input slot should hold, or nothing when the transfer cannot be made
    /// (`solveFor`).
    ///
    /// `item_ingredients` and `slots` must be the same length, as Mekanism requires. The whole
    /// search runs inside a simulation nested in `tx`, so nothing it extracts to see what fits
    /// actually moves unless the caller commits.
    pub fn solve_for<R>(
        helper: &dyn RecipePlacementHelper<R>,
        item_ingredients: &[ItemStackIngredient],
        slots: &[Arc<dyn InventorySlot>],
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> Vec<Solution> {
        assert_eq!(
            item_ingredients.len(),
            slots.len(),
            "Item ingredients and number of slots must be the same size."
        );
        if !host.transaction_matches(Some(tx)) {
            helper.error();
            return Vec::new();
        }
        // RecipeIngredientResolver.java:44 opens a simulation and never commits it.
        match host.transaction(|host, sim| -> Result<(), Option<Vec<Solution>>> {
            Err(solve_in_simulation(
                helper,
                item_ingredients,
                slots,
                host,
                sim,
                automation_type,
            ))
        }) {
            Err(TransactionError::Aborted(answer)) => answer.unwrap_or_default(),
            Err(error) => {
                log::error!("Opening recipe placement simulation failed: {error:?}");
                helper.error();
                Vec::new()
            }
            Ok(()) => unreachable!("the simulation always aborts"),
        }
    }
}

/// `solveFor`'s body, inside the simulation it runs in.
fn solve_in_simulation<R>(
    helper: &dyn RecipePlacementHelper<R>,
    item_ingredients: &[ItemStackIngredient],
    slots: &[Arc<dyn InventorySlot>],
    host: &mut dyn ServerHost,
    sim: &TransactionContext,
    automation_type: AutomationType,
) -> Option<Vec<Solution>> {
    let ingredient_count = item_ingredients.len();
    let player_inventory = helper.item_handler().clone();

    // 1. Empty every input slot that holds something it may give up, remembering what was there so
    //    that an item already in the machine counts towards what the recipe needs.
    let mut previous_items: HashMap<ItemResource, i32> = HashMap::new();
    for index in 0..ingredient_count {
        let slot = &slots[index];
        let Some(current) = slot.resource() else {
            continue;
        };
        let stored = slot.amount_as_int();
        let mut extractable = 0;
        let mut empty_after = false;
        let mut failed = false;
        let kept = host.transaction(|host, sub| -> Result<(), ()> {
            extractable = match slot.extract(&current, stored, host, sub, automation_type) {
                Ok(extracted) => extracted,
                Err(_) => {
                    failed = true;
                    return Err(());
                }
            };
            empty_after = slot.resource().is_none();
            if extractable >= stored && empty_after {
                Ok(())
            } else {
                // Roll the partial extraction back; the caller decides what it means.
                Err(())
            }
        });
        match kept {
            Ok(()) => {
                *previous_items.entry(current).or_insert(0) += stored;
            }
            Err(TransactionError::Aborted(())) if !failed => {
                if item_ingredients[index].test_type(&current.to_stack(1)) {
                    // The item is valid as it is and cannot be extracted: keep it as the slot's
                    // type.
                    continue;
                }
                helper.unable_to_clear_input(index);
                return None;
            }
            Err(_) => {
                // `InvalidContext`/`Unavailable`/`CommitRefused`, or the extraction itself failing:
                // the transfer cannot happen, which is Mekanism's `error()`.
                helper.error();
                return None;
            }
        }
    }

    // 2. For every item the player holds, how much of it can be used and for which slots.
    let mut valid_ingredients: Vec<(ItemResource, ResourceInfo)> = Vec::new();
    let mut seen_types: Vec<ItemResource> = Vec::new();
    let size = player_inventory.size(host);
    for index in 0..size {
        let Some(resource) = player_inventory.resource(host, index) else {
            continue;
        };
        if seen_types.contains(&resource) {
            continue;
        }
        seen_types.push(resource.clone());
        let mut max = 0;
        let mut valid_for: Vec<usize> = Vec::new();
        for slot_index in 0..ingredient_count {
            let slot = &slots[slot_index];
            match slot.resource() {
                Some(current) => {
                    if current == resource {
                        valid_for.push(slot_index);
                        max += slot.needed_as_int(host, Some(&resource));
                    }
                }
                None => {
                    if item_ingredients[slot_index].test_type(&resource.to_stack(1)) {
                        valid_for.push(slot_index);
                        max += slot.capacity_as_int(host, Some(&resource));
                    }
                }
            }
        }
        if max <= 0 {
            continue;
        }
        let previous = previous_items.get(&resource).copied().unwrap_or(0);
        if previous >= max {
            valid_ingredients.push((
                resource.clone(),
                ResourceInfo {
                    available: previous,
                    valid_for,
                },
            ));
        } else {
            // Reduce how much more is needed by what the machine already held.
            let wanted = max - previous;
            let extracted =
                match player_inventory.extract(host, sim, &resource, wanted.max(0) as u32) {
                    Ok(extracted) => extracted as i32,
                    Err(_) => {
                        helper.error();
                        return None;
                    }
                };
            let extractable = extracted + previous;
            if extractable > 0 {
                valid_ingredients.push((
                    resource.clone(),
                    ResourceInfo {
                        available: extractable,
                        valid_for,
                    },
                ));
            }
        }
        // It no longer needs to be in the earlier map: it is now in the valid set.
        previous_items.remove(&resource);
    }

    // 3. Fill the slots only one item can fill, until nothing more can be placed.
    let mut remaining: Vec<usize> = (0..ingredient_count).collect();
    let mut result: Vec<Solution> = Vec::new();
    loop {
        let mut removed_single = false;
        let mut handled: Vec<usize> = Vec::new();
        for (resource, info) in &valid_ingredients {
            if info.valid_for.len() != 1 {
                continue;
            }
            let ingredient_index = info.valid_for[0];
            let slot = &slots[ingredient_index];
            let ingredient = &item_ingredients[ingredient_index];
            let to_transfer = if helper.use_max_items() {
                info.available
            } else {
                let stored = slot.amount_as_int();
                let wanted = ingredient.count() - stored;
                if wanted <= 0 {
                    // Already valid as stored: keep it.
                    result.push(Solution {
                        slot: ingredient_index,
                        item: resource.clone(),
                        amount: stored,
                    });
                    helper.mark_input_used(ingredient_index, resource, stored);
                    remaining.retain(|index| *index != ingredient_index);
                    handled.push(ingredient_index);
                    removed_single = true;
                    continue;
                }
                wanted
            };
            let mut inserted = 0;
            let mut stored = 0;
            let mut enough = false;
            let mut failed = false;
            let kept = host.transaction(|host, sub| -> Result<(), ()> {
                inserted = match slot.insert(resource, to_transfer, host, sub, automation_type) {
                    Ok(inserted) => inserted,
                    Err(_) => {
                        failed = true;
                        return Err(());
                    }
                };
                stored = slot.amount_as_int();
                enough = inserted >= to_transfer || stored >= ingredient.count();
                if enough { Ok(()) } else { Err(()) }
            });
            if kept.is_err() || !enough {
                if failed {
                    helper.error();
                    return None;
                }
                // Not enough could be inserted for this ingredient: try the next.
                continue;
            }
            result.push(Solution {
                slot: ingredient_index,
                item: resource.clone(),
                amount: stored,
            });
            helper.mark_input_used(ingredient_index, resource, stored);
            remaining.retain(|index| *index != ingredient_index);
            handled.push(ingredient_index);
            removed_single = true;
            if remaining.is_empty() {
                break;
            }
        }
        // A resource that filled a slot is no longer a candidate for any other.
        valid_ingredients
            .retain(|(_, info)| !info.valid_for.iter().any(|index| handled.contains(index)));
        if !removed_single || remaining.is_empty() || valid_ingredients.is_empty() {
            break;
        }
    }

    // 4. Whatever is left must already hold enough of its ingredient.
    let mut error = false;
    for remaining_index in remaining {
        let slot = &slots[remaining_index];
        let ingredient = &item_ingredients[remaining_index];
        let stored = slot.amount_as_int();
        if stored < ingredient.count() {
            error = true;
            helper.missing_items(remaining_index);
        } else if let Some(resource) = slot.resource() {
            result.push(Solution {
                slot: remaining_index,
                item: resource.clone(),
                amount: stored,
            });
            helper.mark_input_used(remaining_index, &resource, stored);
        }
    }
    if error { None } else { Some(result) }
}

/// Places a recipe into input slots (`PlaceMekanismRecipe`).
pub struct PlaceRecipe;

impl PlaceRecipe {
    /// Works out the target contents and moves them into place (`placeRecipe`).
    pub fn place_recipe<R>(
        helper: &dyn RecipePlacementHelper<R>,
        item_ingredients: &[ItemStackIngredient],
        slots: &[Arc<dyn InventorySlot>],
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        automation_type: AutomationType,
    ) -> R {
        let result_state = RecipeIngredientResolver::solve_for(
            helper,
            item_ingredients,
            slots,
            host,
            tx,
            automation_type,
        );
        if result_state.is_empty() {
            return helper.error();
        }
        Self::try_transfer(helper, slots, &result_state, host, tx)
    }

    /// Moves the solved contents into the slots, returning whatever was in them (`tryTransfer`).
    pub fn try_transfer<R>(
        helper: &dyn RecipePlacementHelper<R>,
        input_slots: &[Arc<dyn InventorySlot>],
        result_state: &[Solution],
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
    ) -> R {
        let mut move_needed = false;
        let mut resources_to_return: HashMap<ItemResource, i32> = HashMap::new();
        // 1. Take out what does not belong, keeping what leaves in limbo for the second pass.
        for solution in result_state {
            if solution.slot >= input_slots.len() {
                return helper.error();
            }
            let slot = &input_slots[solution.slot];
            let Some(current_type) = slot.resource() else {
                continue;
            };
            let stored = slot.amount_as_int();
            if current_type == solution.item {
                let target = solution.amount;
                if stored == target {
                    continue;
                } else if stored > target {
                    let to_extract = stored - target;
                    let extracted = match slot.extract(
                        &current_type,
                        to_extract,
                        host,
                        tx,
                        AutomationType::Manual,
                    ) {
                        Ok(moved) => moved,
                        Err(error) => {
                            log::error!("Recipe placement extraction failed: {error:?}");
                            return helper.error();
                        }
                    };
                    if to_extract <= 0 || extracted < to_extract {
                        return helper.error();
                    }
                    move_needed = true;
                    *resources_to_return.entry(current_type).or_insert(0) += to_extract;
                }
            } else {
                // A different item: take it all out.
                let extracted =
                    match slot.extract(&current_type, stored, host, tx, AutomationType::Manual) {
                        Ok(moved) => moved,
                        Err(error) => {
                            log::error!("Recipe placement extraction failed: {error:?}");
                            return helper.error();
                        }
                    };
                if extracted < stored || slot.resource().is_some() {
                    return helper.error();
                }
                move_needed = true;
                *resources_to_return.entry(current_type).or_insert(0) += stored;
            }
        }
        // 2. Put the solved contents in, from the limbo first and then from the player.
        for solution in result_state {
            let slot = &input_slots[solution.slot];
            let mut amount_to_transfer = solution.amount - slot.amount_as_int();
            if amount_to_transfer <= 0 {
                continue;
            }
            move_needed = true;
            if let Some(in_limbo) = resources_to_return.get(&solution.item).copied() {
                let available = in_limbo.min(amount_to_transfer);
                let inserted = match slot.insert(
                    &solution.item,
                    available,
                    host,
                    tx,
                    AutomationType::Manual,
                ) {
                    Ok(moved) => moved,
                    Err(error) => {
                        log::error!("Recipe placement insert failed: {error:?}");
                        return helper.error();
                    }
                };
                if inserted != available {
                    return helper.error();
                }
                if amount_to_transfer < in_limbo {
                    resources_to_return
                        .insert(solution.item.clone(), in_limbo - amount_to_transfer);
                    continue;
                }
                resources_to_return.remove(&solution.item);
                if amount_to_transfer == in_limbo {
                    continue;
                }
                amount_to_transfer -= in_limbo;
            }
            let extracted = match helper.item_handler().extract(
                host,
                tx,
                &solution.item,
                amount_to_transfer.max(0) as u32,
            ) {
                Ok(moved) => moved as i32,
                Err(error) => {
                    log::error!("Recipe placement extraction failed: {error:?}");
                    return helper.error();
                }
            };
            if extracted < amount_to_transfer {
                return helper.error();
            }
            let inserted = match slot.insert(
                &solution.item,
                amount_to_transfer,
                host,
                tx,
                AutomationType::Manual,
            ) {
                Ok(moved) => moved,
                Err(error) => {
                    log::error!("Recipe placement insert failed: {error:?}");
                    return helper.error();
                }
            };
            if inserted != amount_to_transfer {
                return helper.error();
            }
        }
        // 3. Whatever is left over goes back to the player.
        for (resource, to_insert) in resources_to_return {
            if !helper.send_items_to_player_inventory(host, &resource, to_insert, tx) {
                return helper.not_enough_room();
            }
        }
        if move_needed {
            helper.success()
        } else {
            helper.success_no_action()
        }
    }
}
