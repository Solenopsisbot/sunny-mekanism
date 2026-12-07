// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Robit's inventory: its 30 slots, which menu shows which of them, and collecting drops.
//!
//! `EntityRobit`'s constructor fills one list of `IInventorySlot`s: 27 general slots, the energy
//! slot and the smelting input and output. The three menus show slices of that list — the
//! inventory menu shows the 27, the main menu the energy slot, the smelting menu the two smelting
//! slots — and the pickup path inserts into all of them through the direct handler.
//!
//! Java's slots are `BasicInventorySlot` objects with validators and a position. Here the layout is
//! data ([`RobitSlotLayout`]), the slots are a plain vector ([`RobitInventory`]), and the rules a
//! slot applies are the caller's predicates, so this package does not restate the energy item's or
//! the smelting recipe's own rules.

use crate::RobitStateHandle;
use mekanism_api::{
    inventory::ItemResourceCodec,
    resource::{LargeResourceStack, ResourceTagCodec},
};
use mekanism_menus::container_type::ids;
use mod_api::{
    Compound, Host, ItemResource, ItemStack, Overanswered, ResourceHandler, ServerHost, StackError,
    Tag, TransactionContext, TransactionError,
};

/// What a Robit inventory slot is for (`EntityRobit`'s slot construction).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SlotKind {
    /// One of the 27 general slots (`BasicInventorySlot.at`).
    General,
    /// The energy slot (`EnergyInventorySlot.fillOrConvert`).
    Energy,
    /// The smelting input (`InputInventorySlot.at`).
    SmeltingInput,
    /// The smelting output (`OutputInventorySlot.at`).
    SmeltingOutput,
}

/// The Robit's 30 slots: their count, their menu position and which menu shows them
/// (`EntityRobit`'s constructor and `getContainerInventorySlots`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RobitSlotLayout;

impl RobitSlotLayout {
    /// The 27 general slots.
    pub const GENERAL_SLOTS: usize = 27;

    /// The energy slot's index (`energySlot`).
    pub const ENERGY_SLOT: usize = Self::GENERAL_SLOTS;

    /// The smelting input slot's index (`smeltingInputSlot`).
    pub const SMELTING_INPUT_SLOT: usize = Self::ENERGY_SLOT + 1;

    /// The smelting output slot's index (`smeltingOutputSlot`).
    pub const SMELTING_OUTPUT_SLOT: usize = Self::SMELTING_INPUT_SLOT + 1;

    /// Every slot the Robit holds (`inventorySlots.size()`).
    pub const SLOT_COUNT: usize = Self::SMELTING_OUTPUT_SLOT + 1;

    /// What slot `index` is for, or `None` past the end.
    pub const fn kind(index: usize) -> Option<SlotKind> {
        match index {
            0..Self::GENERAL_SLOTS => Some(SlotKind::General),
            Self::ENERGY_SLOT => Some(SlotKind::Energy),
            Self::SMELTING_INPUT_SLOT => Some(SlotKind::SmeltingInput),
            Self::SMELTING_OUTPUT_SLOT => Some(SlotKind::SmeltingOutput),
            _ => None,
        }
    }

    /// Where slot `index` sits in the menu, `(x, y)` in the screen's pixels, as the slot's own
    /// constructor passes it.
    ///
    /// The general slots are a 9×3 grid at `(8 + x * 18, 18 + y * 18)`, the energy slot at
    /// `(153, 17)`, the smelting input at `(51, 35)` and the output at `(116, 35)`.
    pub const fn position(index: usize) -> Option<(i32, i32)> {
        match index {
            0..Self::GENERAL_SLOTS => {
                let slot_x = (index % 9) as i32;
                let slot_y = (index / 9) as i32;
                Some((8 + slot_x * 18, 18 + slot_y * 18))
            }
            Self::ENERGY_SLOT => Some((153, 17)),
            Self::SMELTING_INPUT_SLOT => Some((51, 35)),
            Self::SMELTING_OUTPUT_SLOT => Some((116, 35)),
            _ => None,
        }
    }

    /// The 27 general slots (`inventoryContainerSlots`).
    pub fn general_range() -> std::ops::Range<usize> {
        0..Self::GENERAL_SLOTS
    }
}

/// The slots a menu shows (`EntityRobit.getContainerInventorySlots`): the inventory menu's 27, the
/// main menu's energy slot, the smelting menu's input and output, and nothing for any other menu.
pub fn menu_slots(menu: &str) -> Vec<usize> {
    if menu == ids::INVENTORY_ROBIT {
        (0..RobitSlotLayout::GENERAL_SLOTS).collect()
    } else if menu == ids::MAIN_ROBIT {
        vec![RobitSlotLayout::ENERGY_SLOT]
    } else if menu == ids::SMELTING_ROBIT {
        vec![
            RobitSlotLayout::SMELTING_INPUT_SLOT,
            RobitSlotLayout::SMELTING_OUTPUT_SLOT,
        ]
    } else {
        Vec::new()
    }
}

/// `getContainerInventorySlots`: the slot indices a menu of `menu`'s type shows.
pub fn container_slots(menu: &str) -> Vec<usize> {
    menu_slots(menu)
}

/// The largest stack a general slot holds (vanilla's 64 for the items a Robit carries).
pub const MAX_STACK_SIZE: u32 = 64;

/// The Robit's items, by slot, with the rules its slots apply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RobitInventory {
    slots: Vec<Option<ItemStack>>,
}

impl Default for RobitInventory {
    fn default() -> Self {
        Self::new()
    }
}

impl RobitInventory {
    /// An empty inventory of [`RobitSlotLayout::SLOT_COUNT`] slots.
    pub fn new() -> Self {
        Self {
            slots: vec![None; RobitSlotLayout::SLOT_COUNT],
        }
    }

    /// The stack in `index`, if the slot is in range and holds one.
    pub fn slot(&self, index: usize) -> Option<&ItemStack> {
        self.slots.get(index).and_then(Option::as_ref)
    }

    /// The stack's count in `index`, `0` for an empty or out-of-range slot.
    pub fn count(&self, index: usize) -> u32 {
        self.slot(index).map_or(0, ItemStack::count)
    }

    /// The number of slots.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Whether every slot is empty.
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }

    /// Puts up to `amount` of `stack` in `index`, merging into the stack already there: how much
    /// went in.
    ///
    /// The slot's rules are `accepts(index, stack)`, which the caller supplies from the slot's own
    /// validator (an energy item for the energy slot, a smeltable for the smelting input, none for
    /// the output, anything for a general slot).
    pub fn insert_at(
        &mut self,
        index: usize,
        stack: &ItemStack,
        amount: u32,
        accepts: impl Fn(usize, &ItemStack) -> bool,
    ) -> Result<u32, StackError> {
        let Some(slot) = self.slots.get_mut(index) else {
            return Ok(0);
        };
        if amount == 0 || !accepts(index, stack) {
            return Ok(0);
        }
        let Some((replacement, moved)) = Self::merge(slot.as_ref(), stack, amount)? else {
            return Ok(0);
        };
        *slot = Some(replacement);
        Ok(moved)
    }

    fn merge(
        existing: Option<&ItemStack>,
        stack: &ItemStack,
        amount: u32,
    ) -> Result<Option<(ItemStack, u32)>, StackError> {
        if existing.is_some_and(|held| !held.is_stackable_with(stack)) {
            return Ok(None);
        }
        let room = MAX_STACK_SIZE.saturating_sub(existing.map_or(0, ItemStack::count));
        let moved = amount.min(room).min(stack.count());
        if moved == 0 {
            return Ok(None);
        }
        let mut replacement = existing.unwrap_or(stack).clone();
        if existing.is_some() {
            replacement.grow(moved)?;
        } else {
            replacement.set_count(moved)?;
        }
        Ok(Some((replacement, moved)))
    }

    /// Puts up to `amount` of `stack` into the first slots that take it: matching stacks first, in
    /// slot order, then empty slots — the order Mekanism's item handler inserts in.
    pub fn insert(
        &mut self,
        stack: &ItemStack,
        amount: u32,
        accepts: impl Fn(usize, &ItemStack) -> bool,
    ) -> Result<u32, StackError> {
        let requested = amount.min(stack.count());
        let mut left = requested;
        let mut edits = Vec::new();
        // Prepare each slot before publishing any changes to this inventory.
        for empty in [false, true] {
            for (index, slot) in self.slots.iter().enumerate() {
                if left == 0 {
                    break;
                }
                if slot.is_none() != empty
                    || slot
                        .as_ref()
                        .is_some_and(|held| !held.is_stackable_with(stack))
                    || !accepts(index, stack)
                {
                    continue;
                }
                if let Some((replacement, moved)) = Self::merge(slot.as_ref(), stack, left)? {
                    edits.push((index, replacement));
                    left -= moved;
                }
            }
        }
        for (index, replacement) in edits {
            self.slots[index] = Some(replacement);
        }
        Ok(requested - left)
    }

    /// Takes up to `amount` out of `index`: how many were taken.
    pub fn extract_at(&mut self, index: usize, amount: u32) -> u32 {
        let Some(slot) = self.slots.get_mut(index) else {
            return 0;
        };
        let Some(held) = slot.as_ref() else {
            return 0;
        };
        let held_count = held.count();
        let taken = amount.min(held_count);
        if taken > 0 {
            *slot = slot.take().and_then(|held| held.shrink(taken));
        }
        taken
    }

    /// The slots holding something, in slot order.
    pub fn occupied(&self) -> Vec<usize> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| slot.as_ref().map(|_| index))
            .collect()
    }
}

/// Direct inventory capability. Its entries are the carried component in the entity attachment,
/// so menu edits, saving and configurator pickup all read the same stacks.
pub struct RobitItems {
    pub state: RobitStateHandle,
    /// The core mod supplies live energy and smelting recipe lookups.
    pub accepts_special:
        fn(&mut dyn ServerHost, &RobitStateHandle, SlotKind, &ItemResource) -> bool,
}

impl RobitItems {
    /// Reads the current stack in slot `index` (`0..30`), or `None` if out of bounds or corrupt.
    pub fn slot_stack(
        &self,
        host: &dyn Host,
        index: usize,
    ) -> Option<LargeResourceStack<ItemResource>> {
        self.stack(host, index)
    }

    /// Inserts into slot `index` as internal automation (`AutomationType::Internal`), bypassing
    /// external slot-kind insertion predicates so the smelting monitor can place results in slot 29.
    pub fn insert_internal_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        if amount == 0 || RobitSlotLayout::kind(index).is_none() {
            return Ok(0);
        }
        let Some(stack) = self.stack(host, index) else {
            return Ok(0);
        };
        if stack.resource().is_some_and(|r| r != resource) {
            return Ok(0);
        }
        let moved = u64::from(amount).min(
            self.capacity(host, index, Some(resource))
                .saturating_sub(stack.amount() as u64),
        ) as u32;
        Ok(
            if moved > 0 && self.write(host, index, resource, stack.amount() + i64::from(moved)) {
                moved
            } else {
                0
            },
        )
    }

    fn stack(&self, host: &dyn Host, index: usize) -> Option<LargeResourceStack<ItemResource>> {
        RobitSlotLayout::kind(index)?;
        self.state.read(host, |s| {
            let Some(component) = s.item_components.get(&"mekanism:items".into()) else {
                return Some(LargeResourceStack::empty());
            };
            let Tag::Compound(component) = component else {
                return None;
            };
            let Tag::List(entries) = component.get(&"containers".into())? else {
                return None;
            };
            match entries.get(index) {
                None => Some(LargeResourceStack::empty()),
                Some(Tag::Compound(empty)) if empty.is_empty() => Some(LargeResourceStack::empty()),
                Some(entry) => ItemResourceCodec.decode_stack(host, entry),
            }
        })?
    }

    fn write(
        &self,
        host: &mut dyn ServerHost,
        index: usize,
        resource: &ItemResource,
        count: i64,
    ) -> bool {
        let Ok(stack) = LargeResourceStack::of(resource.clone(), count) else {
            return false;
        };
        let Some(tag) = mekanism_components::nbt_codec::encode_optional_large_stack(
            host,
            &ItemResourceCodec,
            &stack,
        ) else {
            return false;
        };
        self.state
            .edit(host, |s| {
                let patch = &mut s.item_components;
                let Tag::Compound(component) = patch
                    .entry("mekanism:items".into())
                    .or_insert_with(|| Tag::Compound(Compound::new()))
                else {
                    return false;
                };
                let Tag::List(entries) = component
                    .entry("containers".into())
                    .or_insert_with(|| Tag::List(Vec::new()))
                else {
                    return false;
                };
                if entries.len() <= index {
                    entries.resize_with(RobitSlotLayout::SLOT_COUNT, || {
                        Tag::Compound(Compound::new())
                    });
                }
                entries[index] = tag;
                patch.remove(&"!mekanism:items".into());
                true
            })
            .inspect_err(|error| log::error!("writing Robit slot {index}: {error:?}"))
            .unwrap_or(false)
    }
}

impl ResourceHandler<ItemResource> for RobitItems {
    fn size(&self, _: &mut dyn ServerHost) -> usize {
        RobitSlotLayout::SLOT_COUNT
    }
    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<ItemResource> {
        self.stack(host, index)?.into_resource()
    }
    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> u64 {
        self.stack(host, index).map_or(0, |s| s.amount() as u64)
    }
    fn capacity(
        &self,
        host: &mut dyn ServerHost,
        index: usize,
        item: Option<&ItemResource>,
    ) -> u64 {
        if RobitSlotLayout::kind(index).is_none() {
            return 0;
        }
        u64::from(item.map_or(MAX_STACK_SIZE, |r| {
            match r.component(
                &mod_api::ComponentId::new("minecraft:max_stack_size").expect("stack size id"),
            ) {
                Some(Tag::Int(limit)) => limit.clamp(1, MAX_STACK_SIZE as i32) as u32,
                _ => match host.max_stack_size(r.item()) {
                    Some(limit) => limit.min(MAX_STACK_SIZE),
                    None => {
                        log::error!("cannot determine item stack size for Robit slot {index}");
                        0
                    }
                },
            }
        }))
    }
    fn is_valid(&self, host: &mut dyn ServerHost, index: usize, resource: &ItemResource) -> bool {
        match RobitSlotLayout::kind(index) {
            Some(SlotKind::General) => true,
            Some(kind @ (SlotKind::Energy | SlotKind::SmeltingInput)) => {
                (self.accepts_special)(host, &self.state, kind, resource)
            }
            _ => false,
        }
    }
    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        if amount == 0 || !self.is_valid(host, index, resource) {
            return Ok(0);
        }
        let Some(stack) = self.stack(host, index) else {
            return Ok(0);
        };
        if stack.resource().is_some_and(|r| r != resource) {
            return Ok(0);
        }
        let moved = u64::from(amount).min(
            self.capacity(host, index, Some(resource))
                .saturating_sub(stack.amount() as u64),
        ) as u32;
        Ok(
            if moved > 0 && self.write(host, index, resource, stack.amount() + i64::from(moved)) {
                moved
            } else {
                0
            },
        )
    }
    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let Some(stack) = self.stack(host, index) else {
            return Ok(0);
        };
        if stack.resource() != Some(resource) {
            return Ok(0);
        }
        let moved = i64::from(amount).min(stack.amount()) as u32;
        Ok(
            if moved > 0 && self.write(host, index, resource, stack.amount() - i64::from(moved)) {
                moved
            } else {
                0
            },
        )
    }
}

/// What one tick of the pickup path did (`EntityRobit.collectItems`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CollectResult {
    /// The slot the items went into, if any went in.
    pub slot: Option<usize>,
    /// How many items went in.
    pub inserted: u32,
}

impl CollectResult {
    /// Whether an item was picked up, which is when Java commits the transaction and plays the
    /// pickup sound.
    pub const fn picked_up(&self) -> bool {
        self.inserted > 0
    }
}

/// One tick of `collectItems`: the first dropped item inside the Robit's pickup box that the
/// inventory takes, put into it.
///
/// Java walks the item entities in the box in the level's own order and stops at the first one
/// whose items go in. `items` is that order: each entry is what the item entity holds.
pub fn collect_items(
    inventory: &mut RobitInventory,
    items: impl IntoIterator<Item = ItemStack>,
    accepts: impl Fn(usize, &ItemStack) -> bool,
) -> Result<CollectResult, StackError> {
    for stack in items {
        let amount = stack.count();
        if amount == 0 {
            continue;
        }
        let before = inventory.occupied();
        let moved = inventory.insert(&stack, amount, &accepts)?;
        if moved > 0 {
            let slot = inventory
                .occupied()
                .into_iter()
                .find(|index| !before.contains(index))
                .or_else(|| inventory.occupied().first().copied());
            return Ok(CollectResult {
                slot,
                inserted: moved,
            });
        }
    }
    Ok(CollectResult::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::testing::FakeHost;
    use mod_api::{Identifier, ItemKey, ItemStack};

    const TEST_ITEMS: [&str; 2] = ["minecraft:stone", "minecraft:dirt"];

    fn ensure_items() {
        let mut host = FakeHost::new();
        let ids = TEST_ITEMS
            .iter()
            .map(|id| Identifier::parse(id).expect("a valid test item id"));
        host.registries
            .resolve_items(ids)
            .expect("test items resolve");
    }

    fn item_key(id: &str) -> ItemKey {
        use mod_api::prelude::ItemsHost;
        ensure_items();
        let id = Identifier::parse(id).expect("a valid item id");
        FakeHost::new()
            .item_key(&id)
            .expect("the item is in the resolved test table")
    }

    fn stack(id: &str, count: u32) -> ItemStack {
        ItemStack::new(item_key(id), count).expect("a positive count")
    }

    fn any_slot(_index: usize, _stack: &ItemStack) -> bool {
        true
    }

    #[test]
    fn live_menu_transfers_preserve_the_carried_stack_and_roll_back_with_the_click() {
        // EntityRobit.java:221–240,431–446: the menu edits the same inventory carried by the item.
        use mod_api::{HostTransaction, prelude::EntitiesHost};
        let key = mod_api::testing::install_attachment_fixture(
            "mekanism",
            crate::robit_state_descriptor(),
        );
        let mut host = FakeHost::new();
        host.level.entity(33, "mekanism:robit");
        let entity = host.entity(33).unwrap();
        let items = RobitItems {
            state: RobitStateHandle::new(entity, key),
            accepts_special: |_, _, _, _| false,
        };
        items.state.edit(&mut host, |s| s.owner = Some(77)).unwrap();
        let mut named = stack("minecraft:stone", 1);
        named
            .set_components([("other:calibration".into(), Tag::Long(23))].into())
            .unwrap();
        let resource = ItemResource::of(&named);
        host.transaction(|host, tx| {
            assert_eq!(items.insert_at(host, tx, 26, &resource, 7)?, 7);
            assert_eq!(items.insert_at(host, tx, 29, &resource, 1)?, 0);
            Ok::<_, TransactionError<Overanswered>>(())
        })
        .unwrap();
        let aborted = host.transaction(|host, tx| {
            assert_eq!(items.extract_at(host, tx, 26, &resource, 5).unwrap(), 5);
            Err::<(), _>(())
        });
        assert!(aborted.is_err());
        assert_eq!(items.amount(&mut host, 26), 7);
        assert_eq!(items.resource(&mut host, 26), Some(resource.clone()));
        assert_eq!(items.amount(&mut host, 25), 0);
        let saved = items.state.state(&mut host).unwrap();
        let dropped = crate::item_variant(named.item(), None, &saved).unwrap();
        let cargo = dropped.components().unwrap();
        let entry = cargo
            .as_nbt()
            .get(&"mekanism:items".into())
            .unwrap()
            .get("containers")
            .unwrap();
        let Tag::List(slots) = entry else {
            panic!("expected item list")
        };
        assert_eq!(slots[26].get("amount"), Some(&Tag::Long(7)));
        assert_eq!(
            slots[26]
                .get("type")
                .unwrap()
                .get("components")
                .unwrap()
                .get("other:calibration"),
            Some(&Tag::Long(23))
        );
    }

    #[test]
    fn the_slots_sit_where_entity_robits_slots_sit() {
        // 27 general slots in a 9 by 3 grid at (8 + x * 18, 18 + y * 18).
        assert_eq!(RobitSlotLayout::SLOT_COUNT, 30);
        assert_eq!(RobitSlotLayout::position(0), Some((8, 18)));
        assert_eq!(RobitSlotLayout::position(8), Some((152, 18)));
        assert_eq!(RobitSlotLayout::position(9), Some((8, 36)));
        assert_eq!(RobitSlotLayout::position(26), Some((152, 54)));
        // Then the energy slot at (153, 17), the smelting input at (51, 35) and its output at
        // (116, 35).
        assert_eq!(
            RobitSlotLayout::position(RobitSlotLayout::ENERGY_SLOT),
            Some((153, 17))
        );
        assert_eq!(
            RobitSlotLayout::position(RobitSlotLayout::SMELTING_INPUT_SLOT),
            Some((51, 35))
        );
        assert_eq!(
            RobitSlotLayout::position(RobitSlotLayout::SMELTING_OUTPUT_SLOT),
            Some((116, 35))
        );
        assert_eq!(RobitSlotLayout::position(30), None);
        assert_eq!(
            RobitSlotLayout::kind(RobitSlotLayout::ENERGY_SLOT),
            Some(SlotKind::Energy)
        );
        assert_eq!(RobitSlotLayout::kind(0), Some(SlotKind::General));
    }

    #[test]
    fn each_menu_shows_its_own_slice_of_the_slots() {
        // getContainerInventorySlots: the inventory menu the 27, the main menu the energy slot, the
        // smelting menu the input and the output, and nothing for anything else.
        assert_eq!(menu_slots(ids::INVENTORY_ROBIT).len(), 27);
        assert_eq!(menu_slots(ids::INVENTORY_ROBIT)[26], 26);
        assert_eq!(menu_slots(ids::MAIN_ROBIT), vec![27]);
        assert_eq!(menu_slots(ids::SMELTING_ROBIT), vec![28, 29]);
        assert!(menu_slots(ids::CRAFTING_ROBIT).is_empty());
        assert!(menu_slots("mekanism:not_a_robit_menu").is_empty());
        // The crafting and repair menus keep their own slots (D5's screens).
        assert!(container_slots(ids::REPAIR_ROBIT).is_empty());
    }

    #[test]
    fn items_merge_into_matching_stacks_before_empty_slots() {
        let mut inventory = RobitInventory::new();
        assert!(inventory.is_empty());
        assert_eq!(
            inventory
                .insert(&stack("minecraft:stone", 10), 10, any_slot)
                .unwrap(),
            10
        );
        assert_eq!(inventory.count(0), 10);
        // A second stack of the same item fills the first slot to 64 and spills six into the next;
        // the handler answers everything it took (EntityRobit.java:369).
        assert_eq!(
            inventory
                .insert(&stack("minecraft:stone", 60), 60, any_slot)
                .unwrap(),
            60
        );
        assert_eq!(inventory.count(0), 64);
        // The rest overflows into the next empty slot.
        assert_eq!(inventory.count(1), 6);
        // A different item goes to its own slot.
        assert_eq!(
            inventory
                .insert(&stack("minecraft:dirt", 1), 1, any_slot)
                .unwrap(),
            1
        );
        assert_eq!(inventory.count(2), 1);
    }

    #[test]
    fn a_refusing_slot_takes_nothing() {
        let mut inventory = RobitInventory::new();
        let stone = stack("minecraft:stone", 4);
        // Only the smelting input accepts, so the general slots take nothing.
        let result = inventory
            .insert(&stone, 4, |index, _| {
                index == RobitSlotLayout::SMELTING_INPUT_SLOT
            })
            .unwrap();
        assert_eq!(result, 4);
        assert_eq!(inventory.count(RobitSlotLayout::SMELTING_INPUT_SLOT), 4);
        assert!(inventory.slot(0).is_none());

        // Nothing accepts at all.
        let refused = inventory.insert(&stone, 4, |_, _| false).unwrap();
        assert_eq!(refused, 0);
    }

    #[test]
    fn collecting_takes_one_pile_a_tick_and_reports_where_it_went() {
        let mut inventory = RobitInventory::new();
        let pile = stack("minecraft:stone", 12);
        let result = collect_items(
            &mut inventory,
            vec![pile.clone(), stack("minecraft:dirt", 3)],
            any_slot,
        )
        .unwrap();
        assert!(result.picked_up());
        assert_eq!(result.inserted, 12);
        assert_eq!(result.slot, Some(0));
        assert_eq!(inventory.count(0), 12);
        // The second pile was not touched this tick: Java returns after the first success.
        assert!(inventory.slot(1).is_none());

        // A pile no slot takes is skipped, and the next one is tried.
        let mut full = RobitInventory::new();
        for index in 0..RobitSlotLayout::GENERAL_SLOTS {
            full.insert_at(index, &stack("minecraft:dirt", 64), 64, any_slot)
                .unwrap();
        }
        let result = collect_items(&mut full, vec![stack("minecraft:stone", 1)], |index, _| {
            index == RobitSlotLayout::SMELTING_INPUT_SLOT
        })
        .unwrap();
        assert_eq!(result.inserted, 1);
        assert_eq!(result.slot, Some(RobitSlotLayout::SMELTING_INPUT_SLOT));

        // Nothing in reach: nothing happens.
        let none = collect_items(&mut RobitInventory::new(), Vec::new(), any_slot).unwrap();
        assert_eq!(none, CollectResult::default());
        assert!(!none.picked_up());
    }

    #[test]
    fn extracting_takes_from_one_slot() {
        let mut inventory = RobitInventory::new();
        let mut input = stack("minecraft:stone", 20);
        input.set_damage(3);
        assert_eq!(inventory.insert_at(3, &input, 20, any_slot).unwrap(), 20);
        assert_eq!(inventory.extract_at(3, 5), 5);
        assert_eq!(inventory.count(3), 15);
        assert_eq!(inventory.slot(3).unwrap().damage(), 3);
        assert_eq!(inventory.extract_at(3, 15), 15);
        assert!(inventory.slot(3).is_none());
        assert_eq!(inventory.extract_at(3, 1), 0);
        assert_eq!(inventory.extract_at(99, 1), 0);
    }
}
