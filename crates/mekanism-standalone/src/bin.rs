// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The bin (`TileEntityBin`): a large slot holding one item type, optionally locked to it, that
//! pushes a stack at a time into the inventory below while it is active.
//!
//! Java's tilt: `onUpdateServer` counts `addTicks`/`removeTicks`/`delayTicks` down, and every time
//! `delayTicks` reaches zero with the bin active and non-empty, it ejects **one stack** of the
//! stored item downwards and arms `delayTicks` to `TICKS_PER_HALF_SECOND` (10). Sneak-right-click
//! toggles the bin's active flag; the lock is the slot's own.
//!
//! The slot is package B8's [`BinInventorySlot`] — it owns the capacity, the lock journal, the
//! creative void and the stack-limit exemption — so this module owns only the tick and the two
//! toggle results. The eject itself is C4's ejector (`component::ejector`) or a direct neighbour
//! insert: [`BinTile::tick`] answers *what* to send and the part sends it, exactly as Java asks
//! the tile's own item handler for a [`HandlerTransitRequest`].

use std::sync::{Arc, Mutex, MutexGuard};

use mekanism_api::resource::ResourceContainer;
use mekanism_inventory::slot::BinInventorySlot;
use mekanism_tile::component::TileComponent;
use mekanism_util::mekanism::TICKS_PER_HALF_SECOND;
use mod_api::{Host, ItemResource, ServerHost};

use crate::tier::BinTier;

/// What one server tick of the bin asks the part to do (`onUpdateServer`'s result).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BinTick {
    /// The stack to eject downwards: the stored resource and how much of it, at most one stack
    /// (`Math.min(binSlot.amountAsInt(), storedType.getMaxStackSize())`).
    pub eject: Option<(ItemResource, i32)>,
    /// Whether the client needs the update tag (`needsSync`, or a changed scale).
    pub send_update_packet: bool,
}

/// The bin's own counters (`TileEntityBin`'s fields).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BinCounters {
    /// Ticks left of the add-animation (`addTicks`).
    pub add_ticks: i32,
    /// Ticks left of the remove-animation (`removeTicks`).
    pub remove_ticks: i32,
    /// Ticks left until the next push (`delayTicks`).
    pub delay_ticks: i32,
    /// A change the client has not been told about yet (`needsSync`).
    pub needs_sync: bool,
}

/// A bin (`TileEntityBin`).
pub struct BinTile {
    tier: BinTier,
    slot: Arc<BinInventorySlot>,
    counters: Mutex<BinCounters>,
}

impl BinTile {
    /// A bin of `tier` holding `slot` (`TileEntityBin`'s constructor with `getInitialInventory`).
    pub fn new(tier: BinTier, slot: Arc<BinInventorySlot>) -> Self {
        Self {
            tier,
            slot,
            counters: Mutex::new(BinCounters::default()),
        }
    }

    /// A bin of `tier` with the slot Mekanism creates for it (`BinInventorySlot.create(listener,
    /// tier)`, a creative bin voiding what it stores).
    pub fn create(tier: BinTier) -> Self {
        let slot = BinInventorySlot::create(None, tier.capacity(), tier.is_creative(), |_| false);
        Self::new(tier, slot)
    }

    /// The bin's tier (`getTier`).
    pub const fn tier(&self) -> &BinTier {
        &self.tier
    }

    /// The bin's slot (`getBinSlot`).
    pub const fn slot(&self) -> &Arc<BinInventorySlot> {
        &self.slot
    }

    fn state(&self) -> MutexGuard<'_, BinCounters> {
        self.counters
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// The live counters.
    pub fn counters(&self) -> BinCounters {
        *self.state()
    }

    /// `onUpdateServer`: count the animations down, then push a stack if the bin is active, is not
    /// empty and its delay elapsed.
    ///
    /// `max_stack` is the stored item's maximum stack size (`storedType.getMaxStackSize()`); it
    /// is a parameter because finding it needs a host and the tick has none. Java caps the push at
    /// one stack even though the bin holds thousands.
    pub fn tick(&self, active: bool, max_stack: u32) -> BinTick {
        let mut counters = self.state();
        counters.add_ticks = (counters.add_ticks - 1).max(0);
        counters.remove_ticks = (counters.remove_ticks - 1).max(0);
        counters.delay_ticks = (counters.delay_ticks - 1).max(0);
        let mut eject = None;
        if counters.delay_ticks == 0 && active && !self.slot.base().is_empty() {
            if let Some(stored) = self.slot.base().resource() {
                let amount = self
                    .slot
                    .amount_as_int()
                    .min(max_stack.min(i32::MAX as u32) as i32);
                eject = Some((stored, amount));
            }
            // `delayTicks = MekanismUtils.TICKS_PER_HALF_SECOND` whether or not anything left.
            counters.delay_ticks = TICKS_PER_HALF_SECOND;
        }
        // The `else` half of Java's branch only decrements, which the clamp above already did.
        let mut send_update_packet = false;
        if counters.needs_sync {
            send_update_packet = true;
            counters.needs_sync = false;
        }
        BinTick {
            eject,
            send_update_packet,
        }
    }

    /// Clears the pending client sync (`needsSync = true` on a server-side contents change, then
    /// reported by the next tick).
    pub fn mark_needs_sync(&self) {
        self.state().needs_sync = true;
    }

    /// `toggleLock`: flips the slot's lock and answers whether it changed.
    pub fn toggle_lock(&self, host: Option<&mut dyn ServerHost>) -> bool {
        self.set_locked(!self.slot.is_locked(), host)
    }

    /// `setLocked`: the slot decides (`BinInventorySlot#setLocked` refuses a creative bin, an
    /// unchanged lock and locking an empty bin); a change marks the tile dirty, tells the client
    /// and plays the button click.
    ///
    /// The sound and `markForSave` are the part's: this answers `true` when it should do them.
    pub fn set_locked(&self, locked: bool, host: Option<&mut dyn ServerHost>) -> bool {
        match self.slot.set_locked(locked, host, None) {
            Ok(true) => {
                self.state().needs_sync = true;
                true
            }
            _ => false,
        }
    }

    /// `getLock` as the computer integration and the GUI show it: the locked type, or the stored
    /// one when unlocked, or none.
    pub fn item_type(&self) -> Option<ItemResource> {
        self.slot.bin_item_type()
    }

    /// `getCapacity` for the computer integration (`binSlot.capacityAsLong(binSlot.resource())`).
    pub fn capacity(&self, host: &dyn Host) -> i64 {
        self.slot
            .capacity_as_long(host, self.slot.base().resource().as_ref())
    }

    /// The comparator signal of the stored contents (`TileEntityMekanism.getRedstoneLevel`,
    /// `TileEntityMekanism.java:1138-1146`): the bin overrides no contents for a comparator, so
    /// the base tile reads its inventory through `ContainerType.ITEM
    /// .getRedstoneSignalFromContainers(getInventorySlots())`, which is the one bin slot's fill
    /// ratio over its capacity.
    pub fn redstone_level(&self, host: &dyn Host) -> i32 {
        let capacity = self
            .slot
            .capacity_as_long(host, self.slot.base().resource().as_ref());
        mekanism_util::mekanism::redstone_level_from_contents(
            i64::from(self.slot.amount_as_int()),
            capacity,
        )
    }
}

impl TileComponent for BinTile {
    fn component_key(&self) -> &str {
        // The bin is not a component in Java either; it is here so a machine's part can hold it
        // beside the components it does save, and it saves nothing itself.
        "bin"
    }

    fn save(&self, tag: &mut mod_api::Compound) {
        // `writeReducedUpdatedTag` stores the slot, not the save: `BinInventorySlot` holds a
        // component-backed large stack whose NBT needs a host, so the part writes it.
        let _ = tag;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::tier::BaseTier;
    use mekanism_config::MekanismConfig;
    use mod_api::HostTransaction;
    use mod_api::prelude::*;
    use mod_api::testing::FakeHost;
    use mod_api::{Identifier, ItemStack};

    fn bin() -> BinTile {
        // Every test starts from the basic tier, whose capacity is 4,096.
        BinTile::create(BinTier::from_config(
            BaseTier::Basic,
            MekanismConfig::tiers(),
        ))
    }

    fn host_with(items: &[&str]) -> (FakeHost, Vec<ItemResource>) {
        let mut host = FakeHost::new();
        let ids = items
            .iter()
            .map(|id| Identifier::parse(id).unwrap())
            .collect::<Vec<_>>();
        let _ = host.registries.resolve_items(ids.iter().cloned());
        let resources = ids
            .iter()
            .map(|id| {
                let key = host
                    .item_key(id)
                    .unwrap_or_else(|| panic!("resolved item {id}"));
                ItemResource::of(&ItemStack::new(key, 1).unwrap())
            })
            .collect();
        (host, resources)
    }

    fn fill(bin: &BinTile, host: &mut FakeHost, resource: &ItemResource, amount: i32) {
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                bin.slot().insert(
                    resource,
                    amount,
                    host,
                    tx,
                    mekanism_api::AutomationType::Internal
                ),
                Ok(amount)
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn an_empty_bin_pushes_nothing_and_does_not_arm_the_delay() {
        let bin = bin();
        assert_eq!(bin.tier().capacity(), 4_096);
        let tick = bin.tick(true, 64);
        assert_eq!(tick, BinTick::default());
        assert_eq!(bin.counters().delay_ticks, 0);
    }

    #[test]
    fn an_inactive_bin_pushes_nothing() {
        let bin = bin();
        let (mut host, r) = host_with(&["minecraft:iron_ingot"]);
        fill(&bin, &mut host, &r[0], 100);
        let tick = bin.tick(false, 64);
        assert_eq!(tick.eject, None);
    }

    #[test]
    fn the_push_is_capped_at_one_stack_and_waits_half_a_second() {
        // `Math.min(binSlot.amountAsInt(), storedType.getMaxStackSize())`: a bin holding four
        // thousand items still sends at most one stack and is not asked again for ten ticks.
        let bin = bin();
        let (mut host, r) = host_with(&["minecraft:iron_ingot"]);
        fill(&bin, &mut host, &r[0], 4_096);
        let tick = bin.tick(true, 64);
        assert_eq!(tick.eject, Some((r[0].clone(), 64)));
        assert_eq!(bin.counters().delay_ticks, TICKS_PER_HALF_SECOND);
        // Nothing until the counter reaches zero again: ticks 9..1 push nothing.
        for _ in 1..TICKS_PER_HALF_SECOND {
            assert_eq!(bin.tick(true, 64).eject, None);
        }
        assert_eq!(bin.tick(true, 64).eject, Some((r[0].clone(), 64)));
    }

    #[test]
    fn a_small_store_pushes_only_what_it_holds() {
        let bin = bin();
        let (mut host, r) = host_with(&["minecraft:ender_pearl"]);
        fill(&bin, &mut host, &r[0], 5);
        assert_eq!(bin.tick(true, 16).eject, Some((r[0].clone(), 5)));
    }

    #[test]
    fn locking_reports_only_a_change() {
        let bin = bin();
        // Locking an empty bin is refused (the slot's own rule), and nothing is marked dirty.
        assert!(!bin.set_locked(true, None));
        assert!(!bin.counters().needs_sync);

        let (mut host, r) = host_with(&["minecraft:iron_ingot"]);
        fill(&bin, &mut host, &r[0], 5);
        assert!(bin.set_locked(true, None));
        assert!(bin.slot().is_locked());
        assert_eq!(bin.item_type(), Some(r[0].clone()));
        // Locking again changes nothing; unlocking does, and clears the type.
        assert!(!bin.set_locked(true, None));
        assert!(bin.toggle_lock(None));
        assert!(!bin.slot().is_locked());
        assert!(bin.counters().needs_sync);

        // A creative bin never locks.
        let creative = BinTile::create(BinTier::from_config(
            BaseTier::Creative,
            MekanismConfig::tiers(),
        ));
        fill(&creative, &mut host, &r[0], 5);
        assert!(!creative.set_locked(true, None));
    }

    #[test]
    fn the_comparator_reads_the_stored_share_of_the_bins_capacity() {
        // `TileEntityMekanism.getRedstoneLevel` (`TileEntityMekanism.java:1138-1146`) over the
        // bin's one slot at the basic tier's 4,096: `Mth.lerpDiscrete(fill, 0, 15)` is
        // `floor(fill * 14) + 1` once there is anything stored.
        let one = bin();
        let (mut host, r) = host_with(&["minecraft:iron_ingot"]);
        assert_eq!(one.redstone_level(&host), 0);
        fill(&one, &mut host, &r[0], 2_048);
        assert_eq!(one.redstone_level(&host), 8);
        fill(&one, &mut host, &r[0], 2_048);
        assert_eq!(one.redstone_level(&host), 15);
        // A single item is already one signal level, as vanilla's formula says.
        let nearly_empty = bin();
        fill(&nearly_empty, &mut host, &r[0], 1);
        assert_eq!(nearly_empty.redstone_level(&host), 1);
    }
}
