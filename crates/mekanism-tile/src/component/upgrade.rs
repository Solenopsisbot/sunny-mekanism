// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The upgrade component (`TileComponentUpgrade`): the two-slot upgrade window, the installed
//! counts and the one-second install it runs each server tick.
//!
//! A machine that supports upgrades owns one of these. Its input slot only accepts items the
//! machine's support tag names, its output slot only lets a player take upgrades out, and
//! `tickServer` installs the fitting part of the input stack after twenty ticks of progress
//! (`UPGRADE_TICKS_REQUIRED = 20`), up to the datapack's max for that upgrade. Every change tells the
//! tile to recalculate the upgrade's effect (`TileEntityMekanism.recalculateUpgrades`), which is where
//! a machine applies it: the energy buffer, the operation time, the muffling volume.
//!
//! [`MachineUpgrades`] is the owner a machine builds: it holds the component and the tile answers
//! Java's component calls on a `TileEntityMekanism`, so a machine family asks
//! `Upgrades::for_block(block_type)` and never builds a component itself
//! (`docs/briefs/wiring-10.md` § W50).
//!
//! # What is saved
//!
//! | Key | Field |
//! |---|---|
//! | `upgrades` | the installed counts (`UpgradeAware.UPGRADES_CODEC`) |
//! | `items` | the two slots, one list entry each with its `container` index |
//! | `muffling` | the muffling count, in the reduced client tag only |
//!
//! [`MachineUpgrades::save_with_host`] uses the save hook's item-id lookup to write both slots
//! alongside the installed counts. Loading uses the machine's regular host.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use mekanism_api::automation_type::AutomationType;
use mekanism_api::inventory::ItemResourceCodec;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::serialization_constants;
use mekanism_api::upgrade::ids as upgrade_ids;
use mekanism_blocks::attribute::types::AttributeUpgradeSupport;
use mekanism_blocks::content::blocktype::BlockType;
use mekanism_components::containers::container_type::{read_list_from_nbt, save_list_to_nbt};
use mekanism_components::registry::descriptors;
use mekanism_components::side_config::UpgradeAware;
use mekanism_inventory::UpgradeInventorySlot;
use mekanism_inventory::slot::UpgradesLookup;
use mekanism_menus::sync::{Syncable, TrackedList};
use mod_api::{
    Component, ComponentId, Compound, Direction, Host, HostTransaction, Identifier, ItemIdLookup,
    ItemPlace, ItemResource, JavaString, Overanswered, ServerHost, SnapshotJournal, Tag,
    TransactionContext, TransactionError,
};

use super::TileComponent;
use super::host::ComponentHost;

/// How long it takes this machine to install an upgrade
/// (`TileComponentUpgrade.UPGRADE_TICKS_REQUIRED = SharedConstants.TICKS_PER_SECOND`).
pub const UPGRADE_TICKS_REQUIRED: i32 = 20;

/// The datapack's upgrade definitions, as much as a machine needs them.
///
/// Mekanism reaches them through a `HolderGetter<Upgrade>` (the `max` count) and
/// `IUpgradeHelper.asResource` (the item an upgrade is carried as). Sunrise's host API has no lookup
/// into a mod's own datapack registry yet (`docs/gaps/port-c4.md`), so the machine supplies both.
pub trait UpgradeTable: Send + Sync {
    /// `upgrade.value().max()`; `1` for an upgrade with no definition, the codec's default.
    fn max(&self, upgrade: &Identifier) -> u32;

    /// The item that installs `upgrade` (`IUpgradeHelper.INSTANCE.asResource(upgrade)`), when the
    /// table knows it.
    fn item_of(&self, _upgrade: &Identifier) -> Option<ItemResource> {
        None
    }
}

/// A table holding Mekanism's built-in maxima, for a machine built outside a datapack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BuiltinUpgrades;

impl BuiltinUpgrades {
    /// Mekanism's datapack maxima for the built-in upgrades
    /// (`data/mekanism/mekanism/upgrade/*.json`), each row citing its file's `"max"`.
    pub fn max_of(id: &str) -> u32 {
        match id {
            // `speed.json`, `energy.json`, `chemical.json`: `"max": 8`.
            upgrade_ids::SPEED | upgrade_ids::ENERGY | upgrade_ids::CHEMICAL => 8,
            // `muffling.json`: `"max": 1`; one muffle silences the machine
            // (`TileEntityMekanism.getVolumeFactor` divides by it).
            upgrade_ids::MUFFLING => 1,
            // `anchor.json`: `"max": 1`.
            upgrade_ids::ANCHOR => 1,
            // `filter.json`: `"max": 1`.
            upgrade_ids::FILTER => 1,
            // `stone_generator.json`, `xp_containment.json`: `"max": 1`.
            upgrade_ids::STONE_GENERATOR | upgrade_ids::XP_CONTAINMENT => 1,
            _ => 1,
        }
    }
}

impl UpgradeTable for BuiltinUpgrades {
    fn max(&self, upgrade: &Identifier) -> u32 {
        Self::max_of(upgrade.as_str())
    }
}

/// A saved count which cannot be applied to the unsigned installed-upgrade state.
#[derive(Debug, PartialEq, Eq)]
pub enum UpgradeDecodeError {
    NegativeCount { upgrade: String, count: i64 },
    InvalidCount,
    MissingRegistryContext,
}

/// A machine's upgrade window and installed counts (`TileComponentUpgrade`).
pub struct TileComponentUpgrade {
    host: Arc<dyn ComponentHost>,
    lookup: Arc<dyn UpgradesLookup>,
    table: Arc<dyn UpgradeTable>,
    supported_tag: &'static str,
    upgrade_slot: Arc<UpgradeInventorySlot>,
    output_slot: Arc<UpgradeInventorySlot>,
    state: Arc<Mutex<UpgradeState>>,
    hand_installs: Arc<HandInstallJournal>,
}

struct UpgradeState {
    /// `upgrades`: how many of each upgrade are installed.
    upgrades: BTreeMap<Identifier, u32>,
    /// Capacity reserved by debits awaiting the outer transaction.
    reserved: BTreeMap<Identifier, u32>,
    /// `upgradeTicks`: how far the one-second install has got.
    upgrade_ticks: i32,
    /// `canCheckUpgrades`: the input slot changed, so the next tick looks at it.
    can_check: bool,
}

/// Outcome of using a held upgrade on this component (ItemUpgrade.useOn).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandInstall {
    /// The hand has no applicable upgrade.
    Refused,
    /// The held upgrade is supported, but the machine already has its maximum.
    Full,
    /// This many upgrades will be installed if the enclosing transaction commits.
    Staged(u32),
}

struct HandInstallJournal {
    host: Arc<dyn ComponentHost>,
    state: Arc<Mutex<UpgradeState>>,
}

impl SnapshotJournal for HandInstallJournal {
    type Snapshot = BTreeMap<Identifier, u32>;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.state.lock().expect("upgrade state").reserved.clone()
    }

    fn revert_to_snapshot(&self, reserved: Self::Snapshot) {
        self.state.lock().expect("upgrade state").reserved = reserved;
    }

    fn on_root_commit(&self, _: Self::Snapshot, _: &mut dyn ServerHost) {
        let mut state = self.state.lock().expect("upgrade state");
        let mut installed = std::mem::take(&mut state.reserved);
        for (id, count) in &mut installed {
            let total = state.upgrades.entry(id.clone()).or_default();
            *total += *count;
            *count = *total;
        }
        drop(state);
        for (id, count) in installed {
            notify_installed(&*self.host, &id, count);
        }
    }
}

fn notify_installed(host: &dyn ComponentHost, upgrade: &Identifier, count: u32) {
    host.recalculate_upgrades(upgrade.as_str(), count);
    if upgrade.as_str() == upgrade_ids::MUFFLING {
        host.send_update_packet();
    }
    host.mark_for_save();
}

impl Clone for TileComponentUpgrade {
    fn clone(&self) -> Self {
        Self {
            host: Arc::clone(&self.host),
            lookup: Arc::clone(&self.lookup),
            table: Arc::clone(&self.table),
            supported_tag: self.supported_tag,
            upgrade_slot: Arc::clone(&self.upgrade_slot),
            output_slot: Arc::clone(&self.output_slot),
            state: Arc::clone(&self.state),
            hand_installs: Arc::clone(&self.hand_installs),
        }
    }
}

impl TileComponentUpgrade {
    /// The upgrade component of a machine whose support tag is `supported_tag`
    /// (`new(tile)` with `tile.getSupportedUpgrade()`).
    pub fn new(
        host: Arc<dyn ComponentHost>,
        lookup: Arc<dyn UpgradesLookup>,
        table: Arc<dyn UpgradeTable>,
        supported_tag: &'static str,
    ) -> Self {
        let state = Arc::new(Mutex::new(UpgradeState {
            upgrades: BTreeMap::new(),
            reserved: BTreeMap::new(),
            upgrade_ticks: 0,
            can_check: true,
        }));
        // `UpgradeInventorySlot.input(..., () -> { tile.onContentsChanged(); canCheckUpgrades = true; })`:
        // a change in the input slot saves the tile and makes the next tick look at it again.
        let check = Arc::clone(&state);
        let save_host = Arc::clone(&host);
        let upgrade_slot = UpgradeInventorySlot::input(
            Arc::clone(&lookup),
            supported_tag,
            Some(Arc::new(move || {
                save_host.mark_for_save();
                check
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .can_check = true;
            })),
        );
        let output_slot = UpgradeInventorySlot::output(Arc::clone(&lookup), None);
        Self {
            hand_installs: Arc::new(HandInstallJournal {
                host: Arc::clone(&host),
                state: Arc::clone(&state),
            }),
            upgrade_slot,
            output_slot,
            lookup,
            table,
            supported_tag,
            state,
            host,
        }
    }

    fn lock(&self) -> MutexGuard<'_, UpgradeState> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// The input slot of the upgrade window (`getUpgradeSlot`).
    pub fn input_slot(&self) -> &Arc<UpgradeInventorySlot> {
        &self.upgrade_slot
    }

    /// The slot a removed upgrade is put in (`getUpgradeOutputSlot`).
    pub fn output_slot(&self) -> &Arc<UpgradeInventorySlot> {
        &self.output_slot
    }

    /// The two slots in save order (`getSlots`).
    pub fn slot_containers(&self) -> [Arc<dyn ResourceContainer<ItemResource>>; 2] {
        [
            Arc::clone(self.upgrade_slot.base()) as Arc<dyn ResourceContainer<ItemResource>>,
            Arc::clone(self.output_slot.base()) as Arc<dyn ResourceContainer<ItemResource>>,
        ]
    }

    /// How far the current install has got, as a fraction (`getScaledUpgradeProgress`).
    pub fn scaled_upgrade_progress(&self) -> f32 {
        self.lock().upgrade_ticks as f32 / UPGRADE_TICKS_REQUIRED as f32
    }

    /// How many of `upgrade` are installed (`getUpgrades`).
    pub fn upgrades(&self, upgrade: &Identifier) -> u32 {
        self.lock().upgrades.get(upgrade).copied().unwrap_or(0)
    }

    /// How many of the upgrade `id` names are installed, for `UpgradeAwareTile`.
    pub fn upgrades_of(&self, id: &str) -> u32 {
        let state = self.lock();
        state
            .upgrades
            .iter()
            .find(|(upgrade, _)| upgrade.as_str() == id)
            .map_or(0, |(_, count)| *count)
    }

    /// The upgrades installed, in identifier order (`getInstalledTypes`).
    pub fn installed_types(&self) -> Vec<Identifier> {
        self.lock().upgrades.keys().cloned().collect()
    }

    /// The support tag this machine declares (`getSupportedTypes`).
    pub const fn supported_types(&self) -> &'static str {
        self.supported_tag
    }

    /// Whether `upgrade` is in the machine's support tag (`supports`).
    pub fn supports(&self, host: &dyn Host, upgrade: &Identifier) -> bool {
        self.lookup
            .upgrade_in_tag(host, upgrade, self.supported_tag)
    }

    /// Installs up to `max_available` of `upgrade`, answering how many went in (`addUpgrades`).
    ///
    /// Call from the server; the caller has checked that the machine supports `upgrade`.
    pub fn add_upgrades(&self, upgrade: &Identifier, max_available: u32) -> u32 {
        let installed = self.upgrades(upgrade);
        let to_add = self.upgrades_to_add(upgrade, installed, max_available);
        if to_add > 0 {
            self.set_upgrades(upgrade, installed + to_add);
        }
        to_add
    }

    /// Debits the player's live hand in `tx`. Installed counts, recalculation and saves become
    /// visible on root commit. A creative player's hand handles infinite materials itself.
    pub fn install_from_hand(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        hand: &ItemPlace,
    ) -> Result<HandInstall, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let Some(stack) = hand.with_stack(host, |view| view.project()).flatten() else {
            return Ok(HandInstall::Refused);
        };
        let resource = ItemResource::of(&stack);
        let Some(upgrade) = self
            .lookup
            .upgrade_of(host, &resource)
            .filter(|id| self.supports(host, id))
        else {
            return Ok(HandInstall::Refused);
        };
        let count = self.upgrades_to_add(&upgrade, self.upgrades(&upgrade), stack.count());
        if count == 0 {
            return Ok(HandInstall::Full);
        }
        self.hand_installs
            .update_snapshots(host, tx)
            .map_err(|_| TransactionError::InvalidContext)?;
        let taken = hand.extract(host, tx, &resource, count)?;
        if taken == 0 {
            return Ok(HandInstall::Refused);
        }
        *self.lock().reserved.entry(upgrade).or_default() += taken;
        Ok(HandInstall::Staged(taken))
    }

    /// Removes one (or every) `upgrade`, putting it in the output slot (`removeUpgrade`).
    pub fn remove_upgrade(&self, host: &mut dyn ServerHost, upgrade: &Identifier, all: bool) {
        let installed = self.upgrades(upgrade);
        if installed == 0 {
            return;
        }
        let Some(resource) = self.table.item_of(upgrade) else {
            return;
        };
        let amount = if all { installed as i32 } else { 1 };
        let removed = match host.transaction(|host, tx| {
            self.output_slot
                .base()
                .insert(&resource, amount, host, tx, AutomationType::Internal)
        }) {
            Ok(amount) => amount,
            Err(error) => {
                log::error!("Upgrade slot insert failed: {error:?}");
                return;
            }
        };
        if removed <= 0 {
            return;
        }
        let remaining = installed.saturating_sub(removed as u32);
        if remaining == 0 {
            self.lock().upgrades.remove(upgrade);
        } else {
            self.lock().upgrades.insert(upgrade.clone(), remaining);
        }
        self.host.recalculate_upgrades(upgrade.as_str(), remaining);
        // A removal may have made room for the input slot's contents to move in.
        let empty = self.upgrade_slot.base().is_empty();
        let mut state = self.lock();
        state.can_check = !empty;
    }

    /// `setUpgrades`: record the new count, tell the tile and save.
    fn set_upgrades(&self, upgrade: &Identifier, count: u32) {
        self.lock().upgrades.insert(upgrade.clone(), count);
        notify_installed(&*self.host, upgrade, count);
    }

    /// `getUpgradesToAdd`.
    fn upgrades_to_add(&self, upgrade: &Identifier, installed: u32, max_available: u32) -> u32 {
        let reserved = self.lock().reserved.get(upgrade).copied().unwrap_or(0);
        let max = self.table.max(upgrade).saturating_sub(reserved);
        if installed < max {
            (max - installed).min(max_available)
        } else {
            0
        }
    }

    /// `TileComponentUpgrade.tickServer`: advance the delay, then install the fitting stack.
    pub fn tick_server(&self, host: &mut dyn ServerHost) {
        if !self.lock().can_check {
            return;
        }
        let upgrade = self
            .upgrade_slot
            .base()
            .resource()
            .and_then(|resource| self.lookup.upgrade_of(host, &resource))
            .filter(|upgrade| self.supports(host, upgrade))
            .filter(|upgrade| self.upgrades(upgrade) < self.table.max(upgrade));
        let Some(upgrade) = upgrade else {
            // Nothing to install: forget the input slot until it changes.
            let mut state = self.lock();
            state.upgrade_ticks = 0;
            state.can_check = false;
            return;
        };
        {
            let mut state = self.lock();
            if state.upgrade_ticks < UPGRADE_TICKS_REQUIRED {
                state.upgrade_ticks += 1;
                return;
            }
            // The install's extraction changes the input slot, and the slot's listener re-arms the
            // check; Java's own tail clears both after the tick, and the deferred change notification
            // puts `canCheckUpgrades` back. Sunrise's slots fire the listener immediately, so the
            // tail runs first for the same effect.
            state.upgrade_ticks = 0;
            state.can_check = false;
        }
        let Some(resource) = self.upgrade_slot.base().resource() else {
            return;
        };
        let installed = self.upgrades(&upgrade);
        let available = self.upgrade_slot.base().amount_as_int() as u32;
        let to_add = self.upgrades_to_add(&upgrade, installed, available);
        if to_add == 0 {
            return;
        }
        let extracted = match host.transaction(|host, tx| {
            self.upgrade_slot.base().extract(
                &resource,
                to_add as i32,
                host,
                tx,
                AutomationType::Internal,
            )
        }) {
            Ok(amount) => amount,
            Err(error) => {
                log::error!("Upgrade slot extract failed: {error:?}");
                return;
            }
        };
        if extracted > 0 {
            self.set_upgrades(&upgrade, installed + extracted as u32);
        }
    }

    /// `deserialize`: the installed counts and the two slots. Needs a host for the slots; the
    /// component walk's [`read_upgrades`](Self::read_upgrades) is the half that does not.
    pub fn deserialize(&self, host: &dyn Host, tag: &Compound) -> Result<(), UpgradeDecodeError> {
        self.read_upgrades(tag)?;
        self.load_slots(host, tag);
        Ok(())
    }

    /// The installed counts out of `tag`, telling the tile what each moved to.
    pub fn read_upgrades(&self, tag: &Compound) -> Result<(), UpgradeDecodeError> {
        let entries = tag.get(&JavaString::from(serialization_constants::UPGRADES));
        if let Some(Tag::Compound(entries)) = entries {
            for (key, value) in entries {
                let count = match value {
                    Tag::Byte(value) => i64::from(*value),
                    Tag::Short(value) => i64::from(*value),
                    Tag::Int(value) => i64::from(*value),
                    Tag::Long(value) => *value,
                    _ => continue,
                };
                if count < 0 {
                    return Err(UpgradeDecodeError::NegativeCount {
                        upgrade: key.to_string_lossy(),
                        count,
                    });
                }
            }
        }
        let stored = entries
            .and_then(UpgradeAware::decode_upgrades_map)
            .unwrap_or_default();
        let previous = std::mem::replace(&mut self.lock().upgrades, stored.clone());
        // `deserialize` recalculates every supported upgrade so the machine starts from the saved
        // counts; here every count that moved, in identifier order.
        let mut touched: Vec<Identifier> = previous.keys().chain(stored.keys()).cloned().collect();
        touched.sort();
        touched.dedup();
        for upgrade in touched {
            let count = stored.get(&upgrade).copied().unwrap_or(0);
            self.host.recalculate_upgrades(upgrade.as_str(), count);
        }
        Ok(())
    }

    /// `serialize`: the installed counts only; the slots are [`save_slots`](Self::save_slots).
    pub fn serialize(&self, tag: &mut Compound) {
        let upgrades = self.lock().upgrades.clone();
        if !upgrades.is_empty() {
            tag.insert(
                JavaString::from(serialization_constants::UPGRADES),
                UpgradeAware::encode_upgrades_map(&upgrades),
            );
        }
    }

    /// Saves the upgrade window's two slots
    /// (`ContainerType.ITEM.saveTo(upgradeOutput, getSlots())`).
    pub fn save_slots(&self, lookup: &(impl ItemIdLookup + ?Sized), tag: &mut Compound) {
        let slots = self.slot_containers();
        tag.remove(&JavaString::from(serialization_constants::ITEMS));
        save_list_to_nbt(tag, serialization_constants::ITEMS, &slots, |slot, out| {
            let stack = slot.as_stack();
            if let Some(item) = stack.resource().and_then(|r| r.as_stack().to_nbt(lookup)) {
                out.insert(
                    JavaString::from(serialization_constants::STORED),
                    Tag::compound([
                        (serialization_constants::TYPE, Tag::Compound(item)),
                        (serialization_constants::AMOUNT, Tag::Long(stack.amount())),
                    ]),
                );
            }
        });
    }

    /// Reads the upgrade window's two slots
    /// (`ContainerType.ITEM.readFrom(upgradeInput, getSlots())`).
    pub fn load_slots(&self, host: &dyn Host, tag: &Compound) {
        let slots = self.slot_containers();
        let codec = ItemResourceCodec;
        read_list_from_nbt(
            tag,
            serialization_constants::ITEMS,
            &slots,
            |slot, input| slot.deserialize_tag(host, &codec, input),
        );
        self.lock().can_check = true;
    }

    /// `addToUpdateTag`: the muffling count, which is all the client needs from the upgrade list.
    pub fn add_to_update_tag(&self, tag: &mut Compound) {
        let state = self.lock();
        for (upgrade, count) in &state.upgrades {
            if upgrade.as_str() == upgrade_ids::MUFFLING {
                let Ok(count) = i32::try_from(*count) else {
                    log::error!(
                        "Muffling upgrade count {count} exceeds the signed update tag range"
                    );
                    return;
                };
                tag.insert(
                    JavaString::from(serialization_constants::MUFFLING_COUNT),
                    mod_api::Tag::Int(count),
                );
                break;
            }
        }
    }

    /// Resolves the registered muffling key and its support tag in the receiving host's generation.
    pub fn read_from_update_tag(
        &self,
        host: &dyn Host,
        tag: &Compound,
    ) -> Result<(), UpgradeDecodeError> {
        if let Some(entry) = host.registry_entry(
            mekanism_api::registries::keys::UPGRADES,
            upgrade_ids::MUFFLING,
        ) && host.registry_entry_in_tag(&entry, self.supported_tag) == Some(true)
        {
            self.apply_muffling(entry.id, tag)?;
        }
        Ok(())
    }

    fn apply_muffling(
        &self,
        muffling: Identifier,
        tag: &Compound,
    ) -> Result<(), UpgradeDecodeError> {
        let count = match tag.get(&JavaString::from(serialization_constants::MUFFLING_COUNT)) {
            Some(Tag::Int(count)) => {
                u32::try_from(*count).map_err(|_| UpgradeDecodeError::NegativeCount {
                    upgrade: muffling.to_string(),
                    count: i64::from(*count),
                })?
            }
            None => 0,
            Some(_) => return Err(UpgradeDecodeError::InvalidCount),
        };
        if count == 0 {
            self.lock().upgrades.remove(&muffling);
        } else {
            self.lock().upgrades.insert(muffling, count);
        }
        Ok(())
    }
}

impl TileComponent for TileComponentUpgrade {
    fn component_key(&self) -> &str {
        serialization_constants::COMPONENT_UPGRADE
    }

    fn save(&self, tag: &mut Compound) {
        self.serialize(tag);
    }

    fn load_tag(&mut self, tag: &Compound) {
        // The slot contents need a host; the machine calls `deserialize` with one.
        if let Err(error) = self.read_upgrades(tag) {
            log::error!("Invalid saved upgrade data: {error:?}");
        }
    }

    fn save_update_tag(&self, tag: &mut Compound) {
        self.add_to_update_tag(tag);
    }

    fn load_update_tag(&mut self, tag: &Compound) {
        // This component walk receives no host. It can update a previously resolved entry.
        let muffling = self
            .lock()
            .upgrades
            .keys()
            .find(|id| id.as_str() == upgrade_ids::MUFFLING)
            .cloned();
        let result = if let Some(id) = muffling {
            self.apply_muffling(id, tag)
        } else if tag.contains_key(&JavaString::from(serialization_constants::MUFFLING_COUNT)) {
            Err(UpgradeDecodeError::MissingRegistryContext)
        } else {
            Ok(())
        };
        if let Err(error) = result {
            log::error!("Cannot load muffling update: {error:?}");
        }
    }

    fn track(&self, tracked: &mut TrackedList) {
        let state = Arc::clone(&self.state);
        let read = Arc::clone(&self.state);
        tracked.track(Syncable::create(
            0,
            move || {
                read.lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .upgrade_ticks
            },
            move |value| {
                state
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .upgrade_ticks = value
            },
        ));
    }
}

/// The upgrade component a machine owns, with the tile answers Java's component asks its tile for
/// (`TileEntityMekanism.upgradeComponent`, `TileEntityMekanism.java:325-327`).
///
/// Java builds one per tile whose block declares an upgrade-support attribute, in the base class:
/// `supportsUpgrades = Attribute.has(block, AttributeUpgradeSupport.class)` and then
/// `upgradeComponent = new TileComponentUpgrade(this)` (`TileEntityMekanism.java:334`, `:325-327`).
/// This is that construction for the port: [`new`](Self::new) answers `None` for a block without
/// the attribute, so a machine with no upgrade slots behaves exactly as before.
///
/// The tile answers live in a private `UpgradeHost` over the one flag Java's `recalculateUpgrades`
/// leaves behind: the machine's own tick reads [`take_recalculated`](Self::take_recalculated) and
/// re-derives its numbers. That is the component's one deliberate deviation from Java
/// (`docs/gaps/port-w50.md`): Java recalculates inside `setUpgrades`
/// (`TileComponentUpgrade.java:146-152`), the port sets the flag and the machine recalculates in
/// the same tick, step 3 of C3's order before step 7's recipe loop.
pub struct MachineUpgrades {
    component: Arc<TileComponentUpgrade>,
    recalculated: Arc<AtomicBool>,
}

impl MachineUpgrades {
    /// The upgrade component of `block_type`, or `None` for a block that declares no
    /// `AttributeUpgradeSupport` (`supportsUpgrades()`).
    pub fn new(block_type: &BlockType) -> Option<Self> {
        let supported_tag = block_type
            .get::<AttributeUpgradeSupport>()?
            .supported_upgrades;
        let recalculated = Arc::new(AtomicBool::new(false));
        let host: Arc<dyn ComponentHost> = Arc::new(UpgradeHost {
            recalculated: Arc::clone(&recalculated),
        });
        let component = Arc::new(TileComponentUpgrade::new(
            host,
            Arc::new(HostUpgrades),
            Arc::new(BuiltinUpgrades),
            supported_tag,
        ));
        Some(Self {
            component,
            recalculated,
        })
    }

    /// The component itself (`getComponent`).
    pub fn component(&self) -> &Arc<TileComponentUpgrade> {
        &self.component
    }

    /// The support tag the block declared (`getSupportedTypes`).
    pub fn supported_tag(&self) -> &'static str {
        self.component.supported_types()
    }

    /// The installed counts as the query a machine's `Upgrades` reads (`getUpgrades`).
    pub fn query(&self) -> Arc<dyn Fn(&str) -> u32 + Send + Sync> {
        let component = Arc::clone(&self.component);
        Arc::new(move |id: &str| component.upgrades_of(id))
    }

    /// `TileComponentUpgrade.tickServer`: advance the component’s install delay.
    pub fn tick_server(&self, host: &mut dyn ServerHost) {
        self.component.tick_server(host);
    }

    /// Whether an upgrade changed since the last read, clearing the flag
    /// (`TileEntityMekanism.recalculateUpgrades`'s call).
    pub fn take_recalculated(&self) -> bool {
        self.recalculated.swap(false, Ordering::Relaxed)
    }

    /// Writes the installed counts and occupied window slots using the block entity save hook's
    /// item-id lookup (`TileComponentUpgrade.serialize`).
    pub fn save_with_host(&self, lookup: &(impl ItemIdLookup + ?Sized), tag: &mut Compound) {
        self.write_child(Some(lookup), tag);
    }

    /// Families that have yet to forward the save hook's host can still save installed counts.
    pub fn save(&self, host: Option<&dyn Host>, tag: &mut Compound) {
        self.write_child(host, tag);
    }

    fn write_child(&self, lookup: Option<&(impl ItemIdLookup + ?Sized)>, tag: &mut Compound) {
        let mut child = Compound::new();
        self.component.serialize(&mut child);
        if let Some(lookup) = lookup {
            self.component.save_slots(lookup, &mut child);
        }
        let key = JavaString::from(serialization_constants::COMPONENT_UPGRADE);
        if child.is_empty() {
            tag.remove(&key);
        } else {
            tag.insert(key, Tag::Compound(child));
        }
    }

    /// Restores the installed counts and both window slots with the machine's load host.
    pub fn load_with_host(&self, host: &dyn Host, tag: &Compound) {
        self.load(Some(host), tag);
    }

    /// Reads the child compound: the installed counts always, the two slots when a host is given
    /// (`deserialize`). The counts tell the flag, so the machine's own tick applies them.
    pub fn load(&self, host: Option<&dyn Host>, tag: &Compound) {
        let Some(mod_api::Tag::Compound(child)) = tag.get(&JavaString::from(
            serialization_constants::COMPONENT_UPGRADE,
        )) else {
            return;
        };
        let result = match host {
            Some(host) => self.component.deserialize(host, child),
            None => self.component.read_upgrades(child),
        };
        if let Err(error) = result {
            log::error!("Invalid saved machine upgrade data: {error:?}");
        }
    }
}

/// The tile behind [`MachineUpgrades`]: what Java's component asks `TileEntityMekanism` for.
struct UpgradeHost {
    /// `recalculateUpgrades` happened; the machine's tick re-derives its numbers from it.
    recalculated: Arc<AtomicBool>,
}

impl ComponentHost for UpgradeHost {
    /// `getDirection`: this component never asks, so the answer is any one direction.
    fn facing(&self) -> Direction {
        Direction::North
    }

    /// `markForSave`: nothing, because a machine's state is written from its attachment when the
    /// chunk saves (the same answer the core mod's `MachineComponentHost` documents).
    fn mark_for_save(&self) {}

    /// `sendUpdatePacket`: nothing. Java sends the muffling count to the client so the machine's
    /// volume follows; the port's sound handler takes that factor as an argument and does not read
    /// a tile's tag (`crates/mekanism-client/src/sound/handler.rs`), so there is no client value to
    /// update (`docs/gaps/port-w50.md`).
    fn send_update_packet(&self) {}

    /// `recalculateUpgrades`: the machine's own numbers follow at its next tick.
    fn recalculate_upgrades(&self, _upgrade: &str, _amount: u32) {
        self.recalculated.store(true, Ordering::Relaxed);
    }
}

/// The upgrade slots' item predicate and the support-tag test, as a component asks them
/// (`IUpgradeHelper.INSTANCE.dataComponent()` and `Holder#is(TagKey<Upgrade>)`).
struct HostUpgrades;

impl UpgradesLookup for HostUpgrades {
    /// `stack.get(IUpgradeHelper.INSTANCE.dataComponent())`: the item's `mekanism:upgrade_type`
    /// (`ItemUpgrade.upgrade_of`, `crates/mekanism-items/src/item/upgrade.rs:59-60`).
    fn upgrade_of(&self, host: &dyn Host, resource: &ItemResource) -> Option<Identifier> {
        static KEY: LazyLock<ComponentId> = LazyLock::new(|| {
            ComponentId::new(descriptors::UPGRADE_TYPE.id()).expect("valid upgrade type key")
        });
        descriptors::UPGRADE_TYPE.decode(&resource.value(host, &KEY)?)
    }

    /// `upgrade.is(supported)`: asks the host's current `mekanism:upgrade` registry and its merged
    /// tags, so a `/reload` that overrides `upgrade_support/*.json` changes the answer. An
    /// unknown entry or an absent tag holds nothing.
    fn upgrade_in_tag(&self, host: &dyn Host, upgrade: &Identifier, tag: &str) -> bool {
        host.registry_entry(mekanism_api::registries::keys::UPGRADES, upgrade.as_str())
            .and_then(|entry| host.registry_entry_in_tag(&entry, tag))
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::{DimensionKey, Hand, LevelRef, WorldEpoch, testing::FakeHost};

    fn chamber() -> MachineUpgrades {
        MachineUpgrades::new(
            mekanism_blocks::content::blocktype::block_type("mekanism:enrichment_chamber").unwrap(),
        )
        .unwrap()
    }

    /// TileComponentUpgrade.java:231–253,278–286 and UpgradeAware.java:28–30. Saved positive
    /// counts survive even above the install limit. A negative update must preserve prior state.
    #[test]
    fn signed_upgrade_data_is_checked_before_applying() {
        let machine = chamber();
        let component = machine.component();
        let id = Identifier::parse(upgrade_ids::MUFFLING).unwrap();
        let tag = |count| {
            [(
                serialization_constants::MUFFLING_COUNT.into(),
                Tag::Int(count),
            )]
            .into()
        };
        let mut host = mekanism_test_host::TestHost::default();
        component.read_from_update_tag(&host, &tag(2)).unwrap();
        assert_eq!(component.upgrades(&id), 0);
        let registry = mekanism_api::registries::keys::UPGRADES;
        host.registry_entry_tags
            .entry(registry.into())
            .or_default()
            .entry(id.to_string())
            .or_default();
        component.read_from_update_tag(&host, &tag(2)).unwrap();
        assert_eq!(component.upgrades(&id), 0);
        host.registry_entry_tags
            .get_mut(registry)
            .unwrap()
            .get_mut(id.as_str())
            .unwrap()
            .insert(machine.supported_tag().into());
        component.read_from_update_tag(&host, &tag(2)).unwrap();
        assert_eq!(component.upgrades(&id), 2);
        assert_eq!(component.add_upgrades(&id, 1), 0);
        let error = UpgradeDecodeError::NegativeCount {
            upgrade: upgrade_ids::MUFFLING.into(),
            count: -1,
        };
        assert_eq!(component.read_from_update_tag(&host, &tag(-1)), Err(error));
        assert_eq!(component.upgrades(&id), 2);
        let bad = [(
            serialization_constants::UPGRADES.into(),
            Tag::compound([
                (upgrade_ids::MUFFLING, Tag::Int(1)),
                (upgrade_ids::SPEED, Tag::Int(-4)),
            ]),
        )]
        .into();
        assert_eq!(
            component.deserialize(&FakeHost::new(), &bad),
            Err(UpgradeDecodeError::NegativeCount {
                upgrade: upgrade_ids::SPEED.into(),
                count: -4
            })
        );
        assert_eq!(component.upgrades(&id), 2);
        assert!(!machine.take_recalculated());
        component
            .read_from_update_tag(&host, &Compound::new())
            .unwrap();
        assert_eq!(component.upgrades(&id), 0);
    }

    /// ItemUpgrade.java:35–42 installs only the amount fitting the machine and consumes that
    /// amount from the hand. The enclosing Sunrise transaction owns both changes.
    #[test]
    fn held_install_settles_with_the_hand() {
        let machine = chamber();
        let component = machine.component();
        let speed = Identifier::parse(upgrade_ids::SPEED).unwrap();
        component.add_upgrades(&speed, 5);
        assert!(machine.take_recalculated());

        // The hand install filters through the live `mekanism:upgrade` tags
        // (`TileComponentUpgrade.java:213`); the chamber's shipped `default_machine.json`
        // lists `mekanism:speed`.
        let mut host = mekanism_test_host::TestHost::default();
        host.fake.players.join(
            31,
            1,
            LevelRef::new(WorldEpoch::new(1), DimensionKey::OVERWORLD),
        );
        let mut stack = crate::tests::stack("minecraft:stone", 5);
        stack
            .set(&descriptors::UPGRADE_TYPE, speed.clone())
            .unwrap();
        host.fake
            .players
            .get_mut(31)
            .unwrap()
            .slots
            .insert(0, stack);
        host.registry_entry_tags
            .entry(mekanism_api::registries::keys::UPGRADES.to_owned())
            .or_default()
            .entry(upgrade_ids::SPEED.to_owned())
            .or_default()
            .insert(machine.supported_tag().to_owned());
        let hand = ItemPlace::PlayerHand {
            player: 31,
            hand: Hand::Main,
        };

        let aborted = host.transaction(|host, tx| {
            assert_eq!(
                component.install_from_hand(host, tx, &hand).unwrap(),
                HandInstall::Staged(3)
            );
            assert_eq!(hand.amount(host), 2);
            assert_eq!(component.upgrades(&speed), 5);
            assert!(!machine.take_recalculated());
            Err::<(), _>("abort")
        });
        assert_eq!(aborted, Err(TransactionError::Aborted("abort")));
        assert_eq!(hand.amount(&mut host), 5);
        assert_eq!(component.upgrades(&speed), 5);
        assert!(!machine.take_recalculated());

        host.transaction(|host, tx| {
            assert_eq!(
                component.install_from_hand(host, tx, &hand)?,
                HandInstall::Staged(3)
            );
            assert_eq!(
                component.install_from_hand(host, tx, &hand)?,
                HandInstall::Full
            );
            Ok::<_, TransactionError<Overanswered>>(())
        })
        .unwrap();
        assert_eq!(hand.amount(&mut host), 2);
        assert_eq!(component.upgrades(&speed), 8);
        assert!(machine.take_recalculated());
    }
}
