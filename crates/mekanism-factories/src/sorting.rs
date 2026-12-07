// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The factory's automatic sorting (`TileEntityFactory.sortInventory`).
//!
//! A factory has one input slot per process, and a hopper may fill them unevenly: three of an item
//! in the first slot, sixty in the last. With sorting on, the factory re-spreads every slot's
//! contents once the inputs change, so that the same item is spread across the fewest processes it
//! can feed *and* each process gets a whole number of operations' worth:
//!
//! 1. Group the non-empty slots by item (`processes`).
//! 2. For each group, `minPerSlot` is how many of that item one operation needs
//!    (`getNeededInput`), taken from the process's cached recipe when that recipe still fits, else
//!    looked up. It is at least one (`getMinPerSlot` clamps with `Math.max(1, …)`).
//! 3. Hand an empty process to a group when the group has more whole operations than processes and
//!    the item would still produce what that empty process's output slots hold
//!    (`addEmptySlotsAsTargets`) — so a factory spreads a stack over more arrows only when the
//!    output holes allow it.
//! 4. Spread each group's total over its processes (`distributeItems`), in whole `minPerSlot`
//!    chunks where it can, with the remainder given to the earlier processes.
//!
//! Everything the sort needs from the machine — the cached recipe, the type's lookup, the item's
//! stack size — is asked through [`SortLookup`], so the algorithm itself is testable without a
//! recipe table.

use std::collections::HashMap;
use std::sync::Arc;

use mekanism_api::resource::LargeResourceStack;
use mekanism_inventory::slot::BasicInventorySlot;
use mekanism_machines::base::ProcessSlots;
use mod_api::{Host, HostTransaction, ItemResource, ItemStack, ServerHost, TransactionContext};

/// One process as the sort sees it: the input slot it writes, and the output slots that decide
/// whether an item may be added to it (`ProcessInfo`).
#[derive(Clone)]
pub struct SortProcess {
    /// Which recipe cache the process is (`processInfo.process()`).
    pub process: i32,
    /// The slot the sort rewrites (`inputSlot`).
    pub input: Arc<BasicInventorySlot>,
    /// The process's output slot (`outputSlot`).
    pub output: Arc<BasicInventorySlot>,
    /// A sawing factory's chance output (`secondaryOutputSlot`).
    pub secondary_output: Option<Arc<BasicInventorySlot>>,
}

impl SortProcess {
    /// The process `slots` belongs to, as cache index `process`.
    pub fn new(process: i32, slots: &ProcessSlots) -> Self {
        Self {
            process,
            input: Arc::clone(&slots.input),
            output: Arc::clone(&slots.output),
            secondary_output: slots.secondary_output.clone(),
        }
    }

    /// The item the process's input slot holds, if any.
    pub fn item(&self) -> Option<ItemResource> {
        self.input.resource()
    }

    /// How many of it the slot holds (`amountAsLong`).
    pub fn amount(&self) -> i64 {
        self.input.amount_as_long()
    }

    /// The output slot's contents (`outputSlot.resource()`), for the "would this still produce what
    /// is here" test.
    pub fn output_stack(&self) -> Option<ItemStack> {
        self.output.as_item_stack()
    }

    /// The chance output slot's contents, if the process has one.
    pub fn secondary_output_stack(&self) -> Option<ItemStack> {
        self.secondary_output
            .as_ref()
            .and_then(|slot| slot.as_item_stack())
    }
}

/// What the sort asks the machine (`TileEntityFactory`'s own helpers).
///
/// The three lookups are Java's three: the process's cached recipe (`isCachedRecipeValid` plus
/// `getNeededInput`), the type's lookup for a candidate input (`getRecipeForInput` plus
/// `getNeededInput`), and the insertion test (`inputProducesOutput`).
pub trait SortLookup {
    /// `isCachedRecipeValid(getCachedRecipe(process), item)`: the items one operation needs, when
    /// the process already has a recipe for this item.
    fn cached_min_per_slot(&mut self, process: i32, item: &ItemResource) -> Option<i64>;

    /// `getRecipeForInput(process, item, output, secondary, skipCacheLookup = true,
    /// updateCache = true)`'s `getNeededInput`, or one when the type has no recipe for `item`.
    fn looked_up_min_per_slot(&mut self, process: i32, item: &ItemResource) -> i64;

    /// `inputProducesOutput(process, item, output, secondary, updateCache = true)`: whether the
    /// item would produce something the process's output slots can still take.
    fn produces_output(&mut self, process: i32, item: &ItemResource) -> bool;

    /// `item.getMaxStackSize()`.
    fn max_stack_size(&self, host: &dyn Host, item: &ItemResource) -> Option<i64>;
}

/// One item's processes, its total count and its lazily computed `minPerSlot`
/// (`RecipeProcessInfo`).
struct Group {
    item: ItemResource,
    /// The processes holding this item, in process order (`processes`).
    processes: Vec<usize>,
    /// How many of the item those processes hold (`totalCount`).
    total: i64,
    /// `minPerSlot`, cached once computed (`getMinPerSlot`'s memo), and whether it came from a
    /// cached recipe rather than the lazy lookup.
    min_per_slot: Option<i64>,
    /// Whether the group still needs the lazy lookup (no process had a valid cached recipe).
    lazy_lookup: bool,
}

impl Group {
    fn new(item: ItemResource) -> Self {
        Self {
            item,
            processes: Vec::new(),
            total: 0,
            min_per_slot: None,
            lazy_lookup: true,
        }
    }

    /// `getMinPerSlot(factory)`: at least one, taken from a cached recipe when one fits and from
    /// the type's lookup otherwise.
    fn min_per_slot(&mut self, processes: &[SortProcess], lookup: &mut dyn SortLookup) -> i64 {
        if let Some(min) = self.min_per_slot {
            return min;
        }
        let min = if self.lazy_lookup {
            let process = self
                .processes
                .first()
                .map_or(0, |index| processes[*index].process);
            lookup
                .looked_up_min_per_slot(process, &self.item)
                .clamp(1, i64::MAX)
        } else {
            1
        };
        self.min_per_slot = Some(min);
        min
    }
}

/// `sortInventory`: re-spread every process's input over the processes that hold the same item.
pub fn sort_inventory(
    processes: &[SortProcess],
    lookup: &mut dyn SortLookup,
    host: &mut dyn ServerHost,
) -> bool {
    let mut groups: Vec<Group> = Vec::new();
    let mut index_by_item: HashMap<ItemResource, usize> = HashMap::new();
    let mut empty: Vec<usize> = Vec::new();
    for (index, process) in processes.iter().enumerate() {
        let Some(item) = process.item() else {
            empty.push(index);
            continue;
        };
        let group = match index_by_item.get(&item) {
            Some(group) => *group,
            None => {
                index_by_item.insert(item.clone(), groups.len());
                groups.push(Group::new(item.clone()));
                groups.len() - 1
            }
        };
        let group = &mut groups[group];
        group.processes.push(index);
        group.total += process.amount();
        if group.lazy_lookup
            && let Some(min) = lookup.cached_min_per_slot(process.process, &item)
        {
            group.lazy_lookup = false;
            group.min_per_slot = Some(min.clamp(1, i64::MAX));
        }
    }
    if groups.is_empty() {
        // Every input slot is empty: nothing to spread.
        return true;
    }
    if !empty.is_empty() {
        add_empty_slots_as_targets(&mut groups, processes, &empty, lookup);
    }
    host.transaction(|host, tx| distribute_items(&mut groups, processes, lookup, host, tx))
        .is_ok()
}

/// `addEmptySlotsAsTargets`: give an empty process to a group that has more whole operations than
/// processes, provided the item still produces what the empty process's output slots hold.
fn add_empty_slots_as_targets(
    groups: &mut [Group],
    processes: &[SortProcess],
    empty: &[usize],
    lookup: &mut dyn SortLookup,
) {
    let mut empty: Vec<usize> = empty.to_vec();
    for group in groups.iter_mut() {
        let min_per_slot = group.min_per_slot(processes, lookup);
        let max_slots = group.total / min_per_slot;
        if max_slots <= 1 {
            // Not enough to fill even one slot's worth of the recipe.
            continue;
        }
        let process_count = group.processes.len();
        if max_slots <= process_count as i64 {
            // Not enough spare to fill another process.
            continue;
        }
        let empty_to_add = max_slots - process_count as i64;
        let mut added = 0i64;
        let mut index = 0;
        while index < empty.len() {
            let candidate = empty[index];
            if lookup.produces_output(processes[candidate].process, &group.item) {
                group.processes.push(candidate);
                empty.remove(index);
                added += 1;
                if added >= empty_to_add {
                    break;
                }
            } else {
                index += 1;
            }
        }
        if empty.is_empty() {
            // Every empty process found a home; no other group can take one.
            break;
        }
    }
}

/// `distributeItems`: rewrite each group's slots to an even share, in whole `minPerSlot` chunks.
fn distribute_items(
    groups: &mut [Group],
    processes: &[SortProcess],
    lookup: &mut dyn SortLookup,
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
) -> Result<(), ()> {
    for group in groups.iter_mut() {
        let process_count = group.processes.len() as i64;
        if process_count == 1 {
            // One process holds the item: there is nothing to balance.
            continue;
        }
        let max_stack_size = lookup
            .max_stack_size(host, &group.item)
            .ok_or_else(|| log::error!("Unknown item stack size while sorting a factory"))?;
        let mut number_per_slot = group.total / process_count;
        if number_per_slot == max_stack_size {
            // Every slot is already full.
            continue;
        }
        let mut remainder = group.total % process_count;
        let mut min_per_slot = group.min_per_slot(processes, lookup);
        if min_per_slot > 1 {
            let per_slot_remainder = number_per_slot % min_per_slot;
            if per_slot_remainder > 0 {
                // Keep each slot on a whole operation's worth, and push what is left over into the
                // remainder so the extra goes somewhere instead of being dropped.
                number_per_slot -= per_slot_remainder;
                remainder += per_slot_remainder * process_count;
            }
            if number_per_slot + min_per_slot > max_stack_size {
                // Filling a slot to a whole operation would overflow it, so only what fits is the
                // unit to add.
                min_per_slot = max_stack_size - number_per_slot;
            }
        }
        for index in group.processes.clone() {
            let mut size_for_slot = number_per_slot;
            if remainder > 0 {
                if remainder > min_per_slot {
                    size_for_slot += min_per_slot;
                    remainder -= min_per_slot;
                } else {
                    size_for_slot += remainder;
                    remainder = 0;
                }
            }
            let contents = if size_for_slot <= 0 {
                LargeResourceStack::empty()
            } else {
                LargeResourceStack::of(group.item.clone(), size_for_slot).map_err(|_| ())?
            };
            processes[index]
                .input
                .set_contents(contents, Some((host, tx)))
                .map_err(|_| ())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use mekanism_api::resource::LargeResourceStack;
    use mekanism_inventory::slot::BasicInventorySlot;
    use mod_api::ItemResource;

    use super::*;

    use crate::test_support::item;

    /// A slot holding `count` of `id`.
    fn slot(id: &str, count: i64) -> Arc<BasicInventorySlot> {
        let slot = BasicInventorySlot::at(None, 0, 0);
        if count > 0 {
            let _ = slot.set_contents(
                LargeResourceStack::of(ItemResource::of(&item(id, 1)), count)
                    .expect("a positive count"),
                None,
            );
        }
        slot
    }

    /// A process over two slots.
    fn process(
        index: i32,
        input: Arc<BasicInventorySlot>,
        output: Arc<BasicInventorySlot>,
    ) -> SortProcess {
        SortProcess {
            process: index,
            input,
            output,
            secondary_output: None,
        }
    }

    /// A lookup whose every answer is fixed: the cached `min` is `None`, the looked-up `min` is
    /// `min`, the output test is `true`, and every stack size is 64.
    struct Fixed {
        min: i64,
        max_stack: i64,
        produces: bool,
        looked_up: Vec<i32>,
    }

    impl SortLookup for Fixed {
        fn cached_min_per_slot(&mut self, _process: i32, _item: &ItemResource) -> Option<i64> {
            None
        }
        fn looked_up_min_per_slot(&mut self, process: i32, _item: &ItemResource) -> i64 {
            self.looked_up.push(process);
            self.min
        }
        fn produces_output(&mut self, _process: i32, _item: &ItemResource) -> bool {
            self.produces
        }
        fn max_stack_size(&self, _host: &dyn Host, _item: &ItemResource) -> Option<i64> {
            Some(self.max_stack)
        }
    }

    fn amounts(processes: &[SortProcess]) -> Vec<i64> {
        processes.iter().map(|process| process.amount()).collect()
    }

    /// `distributeItems`: 64 cobblestone over three processes becomes 22, 21, 21 — the balance is
    /// even and the remainder goes to the first slot — and a slot's worth that an operation needs
    /// several of is kept whole.
    #[test]
    fn a_stack_is_spread_evenly_with_the_remainder_first() {
        let processes = vec![
            process(
                0,
                slot("minecraft:cobblestone", 64),
                slot("minecraft:stone", 0),
            ),
            process(
                1,
                slot("minecraft:cobblestone", 0),
                slot("minecraft:stone", 0),
            ),
            process(
                2,
                slot("minecraft:cobblestone", 0),
                slot("minecraft:stone", 0),
            ),
        ];
        // The empty slots only join when the output test passes.
        let mut lookup = Fixed {
            min: 1,
            max_stack: 64,
            produces: true,
            looked_up: Vec::new(),
        };
        sort_inventory(&processes, &mut lookup, &mut crate::test_support::host());
        assert_eq!(amounts(&processes), [22, 21, 21]);
    }

    /// With `minPerSlot` 3 the share is reduced to whole operations and the leftover is handed out:
    /// 8 cobblestone over three processes is 2 each (6), and the remaining 2 both go to the first
    /// slot, which then holds less than one operation and makes no progress — Java's own rule.
    #[test]
    fn the_share_is_a_whole_number_of_operations() {
        let processes = vec![
            process(
                0,
                slot("minecraft:cobblestone", 8),
                slot("minecraft:stone", 0),
            ),
            process(
                1,
                slot("minecraft:cobblestone", 0),
                slot("minecraft:stone", 0),
            ),
            process(
                2,
                slot("minecraft:cobblestone", 0),
                slot("minecraft:stone", 0),
            ),
        ];
        let mut lookup = Fixed {
            min: 3,
            max_stack: 64,
            produces: true,
            looked_up: Vec::new(),
        };
        sort_inventory(&processes, &mut lookup, &mut crate::test_support::host());
        // The second process joins the group (8 / 3 = 2 whole operations to share), the third
        // does not; then over two processes: 4 each, which is not a whole 3, so 3 each (6) and the
        // remaining 2 go to the first slot: 5 and 3.
        assert_eq!(amounts(&processes), [5, 3, 0]);
    }

    /// Two item kinds never mix: the gravel stays in its own slot and only the cobblestone is
    /// spread.
    #[test]
    fn each_item_is_sorted_on_its_own() {
        let processes = vec![
            process(
                0,
                slot("minecraft:cobblestone", 10),
                slot("minecraft:stone", 0),
            ),
            process(1, slot("minecraft:gravel", 10), slot("minecraft:stone", 0)),
            process(
                2,
                slot("minecraft:cobblestone", 0),
                slot("minecraft:stone", 0),
            ),
        ];
        let mut lookup = Fixed {
            min: 1,
            max_stack: 64,
            produces: true,
            looked_up: Vec::new(),
        };
        sort_inventory(&processes, &mut lookup, &mut crate::test_support::host());
        assert_eq!(amounts(&processes), [5, 10, 5]);
        assert_eq!(
            processes[1].item(),
            Some(ItemResource::of(&item("minecraft:gravel", 1)))
        );
    }

    /// A slot is only given to a group the group has whole operations for, and only when the
    /// output test passes: with 2 cobblestone and three processes and `minPerSlot` 1 the second
    /// slot joins (2 whole operations), but a refused output test leaves it empty.
    #[test]
    fn an_empty_slot_joins_only_with_enough_and_a_matching_output() {
        let processes = vec![
            process(
                0,
                slot("minecraft:cobblestone", 2),
                slot("minecraft:stone", 0),
            ),
            process(
                1,
                slot("minecraft:cobblestone", 0),
                slot("minecraft:stone", 0),
            ),
        ];
        let mut lookup = Fixed {
            min: 1,
            max_stack: 64,
            produces: true,
            looked_up: Vec::new(),
        };
        sort_inventory(&processes, &mut lookup, &mut crate::test_support::host());
        assert_eq!(amounts(&processes), [1, 1]);

        let refused = vec![
            process(
                0,
                slot("minecraft:cobblestone", 2),
                slot("minecraft:stone", 0),
            ),
            process(
                1,
                slot("minecraft:cobblestone", 0),
                slot("minecraft:stone", 0),
            ),
        ];
        let mut lookup = Fixed {
            min: 1,
            max_stack: 64,
            produces: false,
            looked_up: Vec::new(),
        };
        sort_inventory(&refused, &mut lookup, &mut crate::test_support::host());
        // The item stays where it was, in the one process the number is left in.
        assert_eq!(amounts(&refused), [2, 0]);
    }

    /// All the input slots empty is a no-op, and a single process with the item is left alone.
    #[test]
    fn nothing_to_sort() {
        let processes = vec![
            process(
                0,
                slot("minecraft:cobblestone", 0),
                slot("minecraft:stone", 0),
            ),
            process(
                1,
                slot("minecraft:cobblestone", 0),
                slot("minecraft:stone", 0),
            ),
        ];
        let mut lookup = Fixed {
            min: 1,
            max_stack: 64,
            produces: true,
            looked_up: Vec::new(),
        };
        sort_inventory(&processes, &mut lookup, &mut crate::test_support::host());
        assert_eq!(amounts(&processes), [0, 0]);

        let single = vec![process(
            0,
            slot("minecraft:cobblestone", 7),
            slot("minecraft:stone", 0),
        )];
        let mut lookup = Fixed {
            min: 1,
            max_stack: 64,
            produces: true,
            looked_up: Vec::new(),
        };
        sort_inventory(&single, &mut lookup, &mut crate::test_support::host());
        assert_eq!(amounts(&single), [7]);
    }
}
