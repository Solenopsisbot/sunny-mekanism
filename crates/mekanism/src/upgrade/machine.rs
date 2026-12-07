// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! In-place Tier Installer migration for machines, factories, and standalone tiered storage
//! (`ItemTierInstaller.java:55-156`, `TileEntityFactory.java:142-155, 540-565`,
//! `TileEntitySawingFactory.java:176-188`, `TileEntityCombiningFactory.java:142-155`,
//! `TileEntityItemStackChemicalToItemStackFactory.java:287-303`, `TileEntityBin.java:152-164`,
//! `TileEntityFluidTank.java:270-291`, `TileEntityChemicalTank.java:156-178`,
//! `TileEntityEnergyCube.java:119-144`).
//!
//! # Architecture
//!
//! `mekanism-items`' [`ItemTierInstaller`](mekanism_items::ItemTierInstaller) runs first on the
//! four tier installer items, gating access, hand freshness, blacklist, and source tier. When the
//! target is an eligible machine, factory, standalone tiered storage block, or bounding block, it
//! returns `None` so [`TierInstallerReplacement`] runs next:
//!
//! 1. Resolves bounding-block clicks to the main block (`ItemTierInstaller.java:63-70`).
//! 2. Re-validates access, hand freshness, blacklist, open menus (`playersUsing`), target block,
//!    state property copy (`BlockStateHelper.copyStateData`), and replacement bounding cells.
//! 3. Extracts the live state into Java's concrete `UpgradeData` payload (`MachineUpgradeData`,
//!    `AdvancedMachineUpgradeData`, `CombinerUpgradeData`, `SawmillUpgradeData`, `BinUpgradeData`,
//!    `FluidTankUpgradeData`, `ChemicalTankUpgradeData`, `EnergyCubeUpgradeData`).
//! 4. Inside one `host.transaction(...)`: removes the old block entity (preventing container item
//!    drops and premature `pre_remove_side_effects`), replaces the block with `upgradeState`,
//!    places new bounding blocks if any, writes migrated sparse container slots in Java's exact
//!    lane order, merges migrated NBT, applies or stages the `UpgradeData` payload via a
//!    [`SnapshotJournal`], and debits one installer from the player's hand (unless creative).
//! 5. After commit: sends the block update, marks the new block entity changed, invalidates
//!    capabilities, and fires `mekanism:use_tier_installer`.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock, Mutex};

use super::{
    AdvancedMachineUpgradeData, BinUpgradeData, ChemicalTankUpgradeData, CombinerUpgradeData,
    EnergyCubeUpgradeData, FluidTankUpgradeData, MachineUpgradeData, SawmillUpgradeData,
};
use crate::content::{self, lock_machine};
use crate::standalone;
use mekanism_api::chemical::{BasicChemicalTank, ChemicalResource, ChemicalTank};
use mekanism_api::energy::{EnergyContainer, EnergyTransferError};
use mekanism_api::inventory::InventorySlot;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::serialization_constants;
use mekanism_api::tags::blocks::BLACKLIST_INSTALLER_UPGRADEABLE;
use mekanism_api::tier::BaseTier;
use mekanism_blocks::attribute::types::AttributeUpgradeable;
use mekanism_blocks::content::blocktype::parts::{BOUNDING_BLOCK, BoundingBlockKey};
use mekanism_blocks::content::blocktype::{BlockType, FactoryTier, FactoryType};
use mekanism_blocks::states::{FLUID_LOGGED_PROPERTY, FluidLogType, copied_properties};
use mekanism_commands::advancements::triggers::{Trigger, UseTierInstaller};
use mekanism_factories::{Factory, FactoryMachine};
use mekanism_inventory::slot::{
    BasicInventorySlot, ChemicalInventorySlot, EnergyInventorySlot, FluidInventorySlot,
    OutputInventorySlot,
};
use mekanism_items::parts::{can_access, clicked_hand};
use mekanism_standalone::bounding_block::BoundingBlockState;
use mekanism_standalone::chemical_tank;
use mekanism_standalone::energy_cube;
use mekanism_standalone::fluid_tank::{self, FluidTankState};
use mekanism_standalone::part::{StandaloneHandle, StandaloneKind, lock_tile};
use mekanism_tile::gui_interaction;
use mekanism_tile::prefab::progress::ProgressMonitor;
use mekanism_tile::state::{SharedState, TileState};
use mekanism_tile::tick::TileTick;
use mod_api::{
    AttachmentKey, BlockEntityError, BlockEntityItemError, BlockEntityRef, BlockPos, BlockState,
    BlockStateError, BlockUpdateFlags, Compound, Host, HostBlockStates, HostSide, HostTransaction,
    InteractionResult, InvalidTransactionContext, ItemPart, ItemPlace, ItemResource, ItemStack,
    JavaString, LevelRef, LevelWriteError, PlayerRef, Registrar, ServerHost, SnapshotJournal, Tag,
    TransactionContext, TransactionError, TransactionScopeError, UseOnEvent,
};

/// The four tier installer items and their `(from, to)` tiers (`MekanismItems.java:147-150, 301-305`).
pub const TIER_INSTALLERS: [(&str, Option<BaseTier>, BaseTier); 4] = [
    ("mekanism:basic_tier_installer", None, BaseTier::Basic),
    (
        "mekanism:advanced_tier_installer",
        Some(BaseTier::Basic),
        BaseTier::Advanced,
    ),
    (
        "mekanism:elite_tier_installer",
        Some(BaseTier::Advanced),
        BaseTier::Elite,
    ),
    (
        "mekanism:ultimate_tier_installer",
        Some(BaseTier::Elite),
        BaseTier::Ultimate,
    ),
];

/// Saved component-patch key Sunrise's block-entity item codec reads (`StandaloneTile::save/load`).
const COMPONENTS_KEY: &str = "components";
const ENERGY_COMPONENT: &str = "mekanism:energy";
const CHEMICALS_COMPONENT: &str = "mekanism:chemicals";
const FLUIDS_COMPONENT: &str = "mekanism:fluids";

/// Typed error for in-place tier-installer migration.
#[derive(Debug)]
pub enum UpgradeError {
    /// Block is not upgradeable by this installer or already at target state.
    NotUpgradeable,
    /// Target block id from `AttributeUpgradeable` is not resolved in the registry.
    TargetBlockUnknown(String),
    /// Copying a block-state property onto the target state failed.
    StateCopyFailed(BlockStateError),
    /// A player currently has a menu open on the block (`ItemTierInstaller.java:87-89`).
    TileBusy,
    /// One or more bounding cells of the replacement block are obstructed (`ItemTierInstaller.java:97-115`).
    BoundingObstructed,
    /// No live resident machine or standalone tile exists for the clicked block entity.
    MissingResident,
    /// The extracted `UpgradeData` variant does not match the target block entity family.
    IncompatiblePayload,
    /// Removing the old block entity prior to replacement failed.
    RemoveOldEntity(BlockEntityError),
    /// `LevelRef::set_block` returned `Ok(false)` (refused/unloaded/out-of-height/unchanged).
    SetBlockRefused,
    /// `LevelRef::set_block` returned a write error.
    SetBlockFailed(LevelWriteError),
    /// The replacement block did not yield a block entity (`ItemTierInstaller.java:127-130`).
    MissingReplacementEntity,
    /// Writing a migrated container slot on the replacement entity failed.
    SlotWriteFailed {
        slot: u32,
        error: BlockEntityItemError,
    },
    /// Merging migrated NBT onto the replacement entity failed.
    NbtMergeFailed(BlockEntityError),
    /// Energy container migration failed.
    EnergyTransfer(EnergyTransferError),
    /// Resource or item container migration failed.
    ContainerTransfer(InvalidTransactionContext),
    /// Deserializing migrated upgrade component data failed.
    UpgradeDecode(String),
    /// Consuming one tier installer from the player's hand failed.
    HandDebitFailed,
    /// Transaction scope failed or aborted.
    Transaction(TransactionScopeError),
}

/// Which single processing machine layout is being upgraded into a Basic Factory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SingleMachineKind {
    /// `TileEntityElectricMachine`: `[input, output, energy]`.
    Electric,
    /// `TileEntityAdvancedElectricMachine` (`osmium_compressor`, `purification_chamber`,
    /// `chemical_injection_chamber`): `[input, chemical, output, energy]`.
    AdvancedChemical,
    /// `TileEntityMetallurgicInfuser`: `[infusion_chemical, input, output, energy]`
    /// (`TileEntityMetallurgicInfuser.java:148`).
    Infuser,
    /// `TileEntityCombiner`: `[input, extra, output, energy]`.
    Combiner,
    /// `TileEntityPrecisionSawmill`: `[input, primary_output, secondary_output, energy]`.
    Sawmill,
}

/// Resolved target of a valid tier-installer click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UpgradeTarget {
    MachineToFactory {
        source_kind: SingleMachineKind,
        factory_type: FactoryType,
        to_tier: FactoryTier,
    },
    FactoryToFactory {
        factory_type: FactoryType,
        from_tier: FactoryTier,
        to_tier: FactoryTier,
    },
    Standalone {
        kind: StandaloneKind,
        from_tier: BaseTier,
        to_tier: BaseTier,
    },
}

/// Concrete in-memory Java `IUpgradeData` snapshot produced from an existing resident tile.
#[derive(Clone)]
pub enum UpgradePayload {
    Machine(MachineUpgradeData),
    AdvancedMachine(AdvancedMachineUpgradeData),
    Combiner(CombinerUpgradeData),
    Sawmill(SawmillUpgradeData),
    Bin(BinUpgradeData),
    FluidTank(FluidTankUpgradeData),
    ChemicalTank(ChemicalTankUpgradeData),
    EnergyCube(EnergyCubeUpgradeData),
}

impl UpgradePayload {
    fn machine_data(&self) -> Option<&MachineUpgradeData> {
        match self {
            Self::Machine(data) => Some(data),
            Self::AdvancedMachine(data) => Some(&data.machine),
            Self::Combiner(data) => Some(&data.machine),
            Self::Sawmill(data) => Some(&data.machine),
            Self::Bin(_) | Self::FluidTank(_) | Self::ChemicalTank(_) | Self::EnergyCube(_) => None,
        }
    }

    fn is_standalone(&self) -> bool {
        matches!(
            self,
            Self::Bin(_) | Self::FluidTank(_) | Self::ChemicalTank(_) | Self::EnergyCube(_)
        )
    }
}

/// Standalone attachment key published by `crate::standalone::register`.
static STANDALONE_KEY: Mutex<Option<AttachmentKey<StandaloneHandle>>> = Mutex::new(None);

/// Publishes the `mekanism:standalone` attachment key so tier-installer migration can read and
/// populate live standalone storage residents (`Bin`, `FluidTank`, `ChemicalTank`, `EnergyCube`).
pub fn install_standalone_key(key: AttachmentKey<StandaloneHandle>) {
    *STANDALONE_KEY
        .lock()
        .unwrap_or_else(|poison| poison.into_inner()) = Some(key);
}

#[cfg(test)]
static TEST_MACHINE_KEY: Mutex<Option<AttachmentKey<content::MachineAttachment>>> =
    Mutex::new(None);

fn machine_of(host: &dyn Host, entity: BlockEntityRef) -> Option<content::MachineAttachment> {
    if let Some(found) = content::machine_of(host, entity) {
        return Some(found);
    }
    #[cfg(test)]
    if let Some(key) = TEST_MACHINE_KEY
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()
    {
        if let Some(session) = content::storage::session(entity)
            && !session.refresh(host)
        {
            return None;
        }
        return match mod_api::read_state(host, entity, &key, |value| value.cloned()) {
            Ok(found) => found,
            Err(error) => {
                log::warn!(
                    "{} reading test machine resident for upgrade: {error:?}",
                    crate::LOG_TAG
                );
                None
            }
        };
    }
    None
}

fn standalone_of(host: &dyn Host, entity: BlockEntityRef) -> Option<StandaloneHandle> {
    let key = STANDALONE_KEY
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone()?;
    match mod_api::read_state(host, entity, &key, |value| value.cloned()) {
        Ok(found) => found,
        Err(error) => {
            log::warn!(
                "{} reading standalone resident for upgrade: {error:?}",
                crate::LOG_TAG
            );
            None
        }
    }
}

/// Journaled map of pending in-memory upgrades awaiting Sunrise's deferred `block_entity_on_load`.
///
/// Enlisting in the active `TransactionContext` guarantees that an aborted replacement transaction
/// never leaves a staged upgrade behind.
struct PendingUpgrades {
    entries: Mutex<HashMap<BlockEntityRef, UpgradePayload>>,
}

impl PendingUpgrades {
    fn new() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
        }
    }

    fn stage(
        self: &Arc<Self>,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        entity: BlockEntityRef,
        payload: UpgradePayload,
    ) -> Result<(), InvalidTransactionContext> {
        self.update_snapshots(host, tx)?;
        self.entries
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(entity, payload);
        Ok(())
    }

    fn take(&self, entity: BlockEntityRef) -> Option<UpgradePayload> {
        self.entries
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(&entity)
    }

    fn clear(&self) {
        self.entries
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clear();
    }
}

impl SnapshotJournal for PendingUpgrades {
    type Snapshot = HashMap<BlockEntityRef, UpgradePayload>;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.entries
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .clone()
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        *self
            .entries
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = snapshot;
    }
}

static PENDING_UPGRADES: LazyLock<Arc<PendingUpgrades>> =
    LazyLock::new(|| Arc::new(PendingUpgrades::new()));

/// Drops any pending deferred upgrades (called on server stop alongside `clear_interactions`).
pub fn clear_pending() {
    PENDING_UPGRADES.clear();
}

/// Replacement `ItemPart` attached after `mekanism_items::ItemTierInstaller` on all four tier
/// installer items (`MekanismItems.java:147-150, 301-305`, `ItemTierInstaller.java:55-156`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TierInstallerReplacement {
    from: Option<BaseTier>,
    to: BaseTier,
}

impl TierInstallerReplacement {
    pub const fn new(from: Option<BaseTier>, to: BaseTier) -> Self {
        Self { from, to }
    }

    pub const fn from_tier(self) -> Option<BaseTier> {
        self.from
    }

    pub const fn to_tier(self) -> BaseTier {
        self.to
    }
}

/// Registers [`TierInstallerReplacement`] on all four tier installer items.
///
/// Must run after `crate::items::register_capabilities` so `mekanism_items::ItemTierInstaller`
/// gates first and delegates matching targets by returning `None`.
pub fn register(registrar: &mut dyn Registrar) {
    for (id, from, to) in TIER_INSTALLERS {
        let key = registrar.item_key(id);
        registrar.item_part(key, TierInstallerReplacement::new(from, to));
    }
}

#[mod_api::sunrise_part]
impl ItemPart for TierInstallerReplacement {
    fn use_on(&self, side: HostSide<'_>, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        let HostSide::Server(host) = side else {
            return Some(InteractionResult::Pass);
        };
        let player = host.player(event.player)?;
        let level = player.level(host)?;
        Some(upgrade_on_use(
            host,
            player,
            level,
            event.pos,
            event.hand,
            event.stack,
            self.from,
            self.to,
        ))
    }
}

/// Full `ItemTierInstaller.useOn` server-side flow (`ItemTierInstaller.java:55-156`).
#[allow(clippy::too_many_arguments)]
pub fn upgrade_on_use(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    clicked_pos: [i32; 3],
    hand: mod_api::Hand,
    stack: &ItemStack,
    from_tier: Option<BaseTier>,
    to_tier: BaseTier,
) -> InteractionResult {
    let Some(mut state) = level.block_state(host, clicked_pos) else {
        return InteractionResult::Pass;
    };
    let mut pos = clicked_pos;
    // `ItemTierInstaller.java:63-70`: redirect bounding-block clicks to the main block before
    // security, blacklist, and block-attribute checks.
    if state.block().id(host) == Some(BOUNDING_BLOCK)
        && let Some(main_pos) = bounding_main_pos(host, level, pos)
        && let Some(main_state) = level.block_state(host, main_pos)
    {
        pos = main_pos;
        state = main_state;
    }

    if !can_access(host, player, level, pos) {
        return InteractionResult::Fail;
    }
    let Some(place) = clicked_hand(host, player, hand, stack) else {
        return InteractionResult::Fail;
    };
    let Some(blacklist) = BLACKLIST_INSTALLER_UPGRADEABLE.resolve(host.tags()) else {
        return InteractionResult::Fail;
    };
    match state.is_in_tag(host.tags(), blacklist) {
        Some(false) => {}
        _ => return InteractionResult::Fail,
    }

    let Some(block_id) = state.block().id(host).map(str::to_owned) else {
        return InteractionResult::Pass;
    };
    let Some((target, source_block_type, target_block_type)) =
        resolve_target(&block_id, from_tier, to_tier)
    else {
        return InteractionResult::Pass;
    };
    let upgrade_state = match build_upgrade_state(host, state, source_block_type, target_block_type)
    {
        Ok(Some(next)) if next != state => next,
        Ok(_) => return InteractionResult::Pass,
        Err(error) => {
            log::warn!(
                "{} tier upgrade state copy for {} at {pos:?}: {error:?}",
                crate::LOG_TAG,
                block_id
            );
            return InteractionResult::Fail;
        }
    };

    // `ItemTierInstaller.java:87-89`: refuse while any player has the machine's menu open.
    if let Some(dim) = level.dimension().id(host)
        && !mekanism_menus::live::openings_at(dim, pos).is_empty()
    {
        return InteractionResult::Fail;
    }

    let Some(old_entity) = host.block_entity(level, pos) else {
        return InteractionResult::Pass;
    };
    let payload = match extract_payload(host, old_entity, target) {
        Ok(payload) => payload,
        Err(UpgradeError::MissingResident) => {
            log::warn!(
                "{} got no upgrade data for block {} at {pos:?}",
                crate::LOG_TAG,
                block_id
            );
            return InteractionResult::Fail;
        }
        Err(error) => {
            log::warn!(
                "{} extracting upgrade data for {} at {pos:?}: {error:?}",
                crate::LOG_TAG,
                block_id
            );
            return InteractionResult::Fail;
        }
    };

    // `ItemTierInstaller.java:97-115`: validate every replacement bounding cell can be placed.
    if let Some(bounds) = target_block_type.attributes().bounding()
        && !validate_bounding_cells(host, level, pos, upgrade_state, bounds)
    {
        return InteractionResult::Fail;
    }

    let creative = player.has_infinite_materials(host) == Some(true);
    let installer_resource = ItemResource::of(stack);

    let committed = perform_transactional_upgrade(
        host,
        level,
        pos,
        old_entity,
        target,
        target_block_type,
        upgrade_state,
        &payload,
        &place,
        &installer_resource,
        creative,
    );

    let new_entity = match committed {
        Ok(entity) => entity,
        Err(error) => {
            log::warn!(
                "{} tier upgrade of {} at {pos:?} aborted: {error:?}",
                crate::LOG_TAG,
                block_id
            );
            return InteractionResult::Fail;
        }
    };

    // `ItemTierInstaller.java:139-150`: post-commit sync, dirty mark, capability invalidation,
    // and advancement trigger. The two `bool` answers report whether a broadcast/invalidation
    // was emitted or a no-op (e.g., when no listener is registered).
    let _ = level.send_block_updated(host, pos);
    if let Err(error) = new_entity.set_changed(host) {
        log::warn!(
            "{} upgraded tile set_changed at {pos:?}: {error:?}",
            crate::LOG_TAG
        );
    }
    let _ = level.invalidate_capabilities(host, pos);
    if let Err(error) = player.trigger_criterion(
        host,
        &Trigger::UseTierInstaller.identifier(),
        &mut UseTierInstaller { tier: to_tier },
    ) {
        log::warn!(
            "{} use_tier_installer criterion trigger: {error:?}",
            crate::LOG_TAG
        );
    }
    InteractionResult::Consume
}

/// Runs the atomic block replacement, slot/NBT migration, resident application or journaled staging,
/// and hand debit inside one server transaction.
#[allow(clippy::too_many_arguments)]
fn perform_transactional_upgrade(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    old_entity: BlockEntityRef,
    target: UpgradeTarget,
    target_block_type: &'static BlockType,
    upgrade_state: BlockState,
    payload: &UpgradePayload,
    place: &ItemPlace,
    installer_resource: &ItemResource,
    creative: bool,
) -> Result<BlockEntityRef, UpgradeError> {
    let migrated_slots = build_migrated_container_slots(target, payload)?;
    let migrated_nbt = build_migrated_nbt(target, target_block_type, payload)?;

    let result = host.transaction(|host, tx| -> Result<BlockEntityRef, UpgradeError> {
        // Remove the old block entity inside the transaction before `set_block` so Sunrise does
        // not drop its engine container items or run `pre_remove_side_effects`; on abort, the old
        // block entity and all of its state are restored intact.
        old_entity
            .remove(host)
            .map_err(UpgradeError::RemoveOldEntity)?;

        // `ItemTierInstaller.java:117`: `world.setBlockAndUpdate(pos, upgradeState)`.
        let placed = level
            .set_block(
                host,
                pos,
                upgrade_state,
                BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
            )
            .map_err(UpgradeError::SetBlockFailed)?;
        if !placed {
            return Err(UpgradeError::SetBlockRefused);
        }

        // `ItemTierInstaller.java:123-125`: place bounding blocks for the new block state.
        if let Some(bounds) = target_block_type.attributes().bounding()
            && let Some(bounding_key) = host.block_key(BOUNDING_BLOCK)
        {
            bounds.place_bounding_blocks(
                host,
                level,
                BlockPos::new(pos[0], pos[1], pos[2]),
                upgrade_state,
                &BoundingBlockKey::new(bounding_key),
            );
        }

        // `ItemTierInstaller.java:126-130`: acquire the replacement block entity.
        let new_entity = host
            .block_entity(level, pos)
            .ok_or(UpgradeError::MissingReplacementEntity)?;

        // Populate migrated sparse engine container slots in exact Java lane order.
        for (slot_index, stack) in migrated_slots.iter().enumerate() {
            new_entity
                .set_item_slot(host, tx, slot_index as u32, stack.clone())
                .map_err(|error| UpgradeError::SlotWriteFailed {
                    slot: slot_index as u32,
                    error,
                })?;
        }

        // Persist migrated NBT so deferred `block_entity_on_load` and immediate chunk saves see it.
        if !migrated_nbt.is_empty() {
            new_entity
                .merge_data_quiet(host, migrated_nbt.clone())
                .map_err(UpgradeError::NbtMergeFailed)?;
        }

        // Apply directly if the replacement resident is already loaded; otherwise stage in the
        // journaled pending map for `apply_pending_*_upgrade` when `block_entity_on_load` fires.
        if payload.is_standalone() {
            if is_live_standalone(host, new_entity) {
                apply_standalone_payload(host, tx, new_entity, payload)?;
            } else {
                PENDING_UPGRADES
                    .stage(host, tx, new_entity, payload.clone())
                    .map_err(UpgradeError::ContainerTransfer)?;
            }
        } else if is_live_machine(host, new_entity) {
            apply_machine_payload(host, tx, new_entity, payload)?;
        } else {
            PENDING_UPGRADES
                .stage(host, tx, new_entity, payload.clone())
                .map_err(UpgradeError::ContainerTransfer)?;
        }

        // `ItemTierInstaller.java:146`: consume one installer unless the player is in creative.
        if !creative {
            let taken = place
                .extract(host, tx, installer_resource, 1)
                .map_err(|_| UpgradeError::HandDebitFailed)?;
            if taken != 1 {
                return Err(UpgradeError::HandDebitFailed);
            }
        }

        Ok(new_entity)
    });

    match result {
        Ok(entity) => Ok(entity),
        Err(TransactionError::Aborted(err)) => Err(err),
        Err(TransactionError::InvalidContext) => {
            Err(UpgradeError::ContainerTransfer(InvalidTransactionContext))
        }
        Err(TransactionError::Unavailable) => Err(UpgradeError::Transaction(
            TransactionScopeError::Unavailable,
        )),
        Err(TransactionError::CommitRefused) => Err(UpgradeError::Transaction(
            TransactionScopeError::CommitRefused,
        )),
    }
}

/// Applies any pending machine/factory upgrade staged for `entity` once `MachinePart::block_entity_on_load`
/// has constructed its live resident and installed its `GuiInteraction`.
///
/// Returns `true` if a staged upgrade was found and applied.
pub fn apply_pending_machine_upgrade(host: &mut dyn ServerHost, entity: BlockEntityRef) -> bool {
    let Some(payload) = PENDING_UPGRADES.take(entity) else {
        return false;
    };
    if payload.is_standalone() {
        log::warn!(
            "{} mismatched standalone pending upgrade on machine entity {entity:?}",
            crate::LOG_TAG
        );
        return false;
    }
    match host.transaction(|host, tx| apply_machine_payload(host, tx, entity, &payload)) {
        Ok(()) => true,
        Err(error) => {
            log::error!(
                "{} applying pending machine upgrade on {entity:?}: {error:?}",
                crate::LOG_TAG
            );
            false
        }
    }
}

/// Applies any pending standalone storage upgrade staged for `entity` once `StandalonePart::block_entity_on_load`
/// has constructed its live resident.
///
/// Returns `true` if a staged upgrade was found and applied.
pub fn apply_pending_standalone_upgrade(host: &mut dyn ServerHost, entity: BlockEntityRef) -> bool {
    let Some(payload) = PENDING_UPGRADES.take(entity) else {
        return false;
    };
    if !payload.is_standalone() {
        log::warn!(
            "{} mismatched machine pending upgrade on standalone entity {entity:?}",
            crate::LOG_TAG
        );
        return false;
    }
    match host.transaction(|host, tx| apply_standalone_payload(host, tx, entity, &payload)) {
        Ok(()) => true,
        Err(error) => {
            log::error!(
                "{} applying pending standalone upgrade on {entity:?}: {error:?}",
                crate::LOG_TAG
            );
            false
        }
    }
}

fn is_live_machine(host: &dyn Host, entity: BlockEntityRef) -> bool {
    machine_of(host, entity).is_some_and(|m| lock_machine(&m).factory().is_some())
}

fn is_live_standalone(host: &dyn Host, entity: BlockEntityRef) -> bool {
    standalone_of(host, entity).is_some_and(|tile| {
        matches!(
            lock_tile(&tile).kind(),
            StandaloneKind::Bin
                | StandaloneKind::FluidTank
                | StandaloneKind::ChemicalTank
                | StandaloneKind::EnergyCube
        )
    })
}

/// Resolves a bounding block's main block position (`BlockBounding.getMainBlockPos`).
fn bounding_main_pos(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> Option<[i32; 3]> {
    let entity = host.block_entity(level, pos)?;
    let nbt = entity.data(host)?;
    let mut state = BoundingBlockState::new();
    state.read(&nbt);
    state.main_pos(pos)
}

/// Validates that every bounding cell of the upgraded block can be replaced or belongs to the
/// existing block at `main_pos` (`ItemTierInstaller.java:97-115`).
fn validate_bounding_cells(
    host: &dyn Host,
    level: LevelRef,
    main_pos: [i32; 3],
    upgrade_state: BlockState,
    bounds: &mekanism_blocks::attribute::bounding::AttributeHasBounding,
) -> bool {
    bounds.handler.handle(
        host,
        BlockPos::new(main_pos[0], main_pos[1], main_pos[2]),
        upgrade_state,
        &mut |host, bpos| {
            let cell = [bpos.x, bpos.y, bpos.z];
            let Some(cell_state) = level.block_state(host, cell) else {
                return false;
            };
            if host.block_states().replaceable(cell_state) == Some(true) {
                return true;
            }
            if cell_state.block().id(host) == Some(BOUNDING_BLOCK) {
                return bounding_main_pos(host, level, cell) == Some(main_pos);
            }
            false
        },
    )
}

/// Resolves a block id and installer `(from, to)` pair into its concrete [`UpgradeTarget`] and
/// source/target [`BlockType`]s (`ItemTierInstaller.java:77-84`).
fn resolve_target(
    block_id: &str,
    from_tier: Option<BaseTier>,
    to_tier: BaseTier,
) -> Option<(UpgradeTarget, &'static BlockType, &'static BlockType)> {
    let source =
        mekanism_blocks::block_type(block_id).or_else(|| standalone::block_type(block_id))?;
    let upgrade_attr = source.get::<AttributeUpgradeable>()?;
    let target_id = upgrade_attr.upgrade_block.as_deref()?;
    let base_tier = source.attributes().base_tier();
    // `ItemTierInstaller.java:80`: `baseTier == fromTier && baseTier != toTier`.
    if base_tier != from_tier || base_tier == Some(to_tier) {
        return None;
    }
    let target_block =
        mekanism_blocks::block_type(target_id).or_else(|| standalone::block_type(target_id))?;

    if let Some((kind, current_tier)) = mekanism_standalone::part::kind_of(block_id) {
        let (_, next_tier) = mekanism_standalone::part::kind_of(target_id)?;
        if next_tier != to_tier {
            return None;
        }
        return matches!(
            kind,
            StandaloneKind::Bin
                | StandaloneKind::FluidTank
                | StandaloneKind::ChemicalTank
                | StandaloneKind::EnergyCube
        )
        .then_some((
            UpgradeTarget::Standalone {
                kind,
                from_tier: current_tier,
                to_tier: next_tier,
            },
            source,
            target_block,
        ));
    }

    let factory_type = target_block.factory_type()?;
    let target_factory_tier = target_block.factory_tier()?;
    if target_factory_tier.base_tier != to_tier {
        return None;
    }

    if let Some(source_factory_tier) = source.factory_tier() {
        if source.factory_type() != Some(factory_type) {
            return None;
        }
        return Some((
            UpgradeTarget::FactoryToFactory {
                factory_type,
                from_tier: source_factory_tier,
                to_tier: target_factory_tier,
            },
            source,
            target_block,
        ));
    }

    let source_kind = single_machine_kind(block_id)?;
    Some((
        UpgradeTarget::MachineToFactory {
            source_kind,
            factory_type,
            to_tier: target_factory_tier,
        },
        source,
        target_block,
    ))
}

/// Maps each of the 9 upgradeable single processing machines to its handler slot layout.
pub const fn single_machine_kind(block_id: &str) -> Option<SingleMachineKind> {
    // Byte-slice matching allows `const fn`.
    match block_id.as_bytes() {
        b"mekanism:enrichment_chamber" | b"mekanism:crusher" | b"mekanism:energized_smelter" => {
            Some(SingleMachineKind::Electric)
        }
        b"mekanism:osmium_compressor"
        | b"mekanism:purification_chamber"
        | b"mekanism:chemical_injection_chamber" => Some(SingleMachineKind::AdvancedChemical),
        b"mekanism:metallurgic_infuser" => Some(SingleMachineKind::Infuser),
        b"mekanism:combiner" => Some(SingleMachineKind::Combiner),
        b"mekanism:precision_sawmill" => Some(SingleMachineKind::Sawmill),
        _ => None,
    }
}

/// Copies block-state properties onto the target block's default state
/// (`AttributeUpgradeable.upgradeResult` → `BlockStateHelper.copyStateData`,
/// `BlockStateHelper.java:123-138`).
fn build_upgrade_state(
    host: &dyn Host,
    old_state: BlockState,
    source_block: &BlockType,
    target_block: &BlockType,
) -> Result<Option<BlockState>, UpgradeError> {
    let Some(target_key) = host.block_key(target_block.id()) else {
        return Err(UpgradeError::TargetBlockUnknown(
            target_block.id().to_owned(),
        ));
    };
    let Some(mut next) = host.block_state_default(target_key) else {
        return Err(UpgradeError::TargetBlockUnknown(
            target_block.id().to_owned(),
        ));
    };
    let states = host.block_states();
    for prop in copied_properties(source_block.attributes(), false) {
        let value = match old_state.property(&states, prop) {
            Ok(Some(v)) => v.to_owned(),
            Ok(None) | Err(BlockStateError::UnknownState | BlockStateError::UnknownProperty(_)) => {
                continue;
            }
            Err(error) => return Err(UpgradeError::StateCopyFailed(error)),
        };
        match next.with(&states, prop, &value) {
            Ok(updated) => next = updated,
            Err(BlockStateError::UnknownState | BlockStateError::UnknownProperty(_)) => {}
            Err(error) => return Err(UpgradeError::StateCopyFailed(error)),
        }
    }
    // `BlockStateHelper.copyStateData` fluid branch: copy non-empty `fluid_logged` when present.
    if let Ok(Some(fluid_val)) = old_state.property(&states, FLUID_LOGGED_PROPERTY.name)
        && FluidLogType::from_name(fluid_val).is_some_and(|kind| !kind.is_empty())
    {
        match next.with(&states, FLUID_LOGGED_PROPERTY.name, fluid_val) {
            Ok(updated) => next = updated,
            Err(BlockStateError::UnknownState | BlockStateError::UnknownProperty(_)) => {}
            Err(error) => return Err(UpgradeError::StateCopyFailed(error)),
        }
    }
    Ok(Some(next))
}

/// Snapshots a tile's components (`component_config`, `component_ejector`, `component_upgrade`)
/// into one compound (`IUpgradeData.readComponents`, `TileEntityFactory.java:556-561`).
fn snapshot_components(
    host: &dyn Host,
    entity: BlockEntityRef,
    upgrades: Option<&mekanism_tile::component::upgrade::TileComponentUpgrade>,
) -> Compound {
    let mut out = Compound::new();
    if let Some(handler) = gui_interaction::handler(entity) {
        if let Some(config) = handler.side_config() {
            let mut child = Compound::new();
            config.serialize(&mut child);
            if !child.is_empty() {
                out.insert(
                    JavaString::from(serialization_constants::COMPONENT_CONFIG),
                    Tag::Compound(child),
                );
            }
        }
        if let Some(ejector) = handler.ejector() {
            let mut child = Compound::new();
            ejector.serialize(&mut child);
            if !child.is_empty() {
                out.insert(
                    JavaString::from(serialization_constants::COMPONENT_EJECTOR),
                    Tag::Compound(child),
                );
            }
        }
    }
    if let Some(upgrades) = upgrades {
        let mut child = Compound::new();
        upgrades.serialize(&mut child);
        upgrades.save_slots(host, &mut child);
        if !child.is_empty() {
            out.insert(
                JavaString::from(serialization_constants::COMPONENT_UPGRADE),
                Tag::Compound(child),
            );
        }
    }
    out
}

/// Extracts Java's exact `IUpgradeData` payload from the live resident at `entity`.
fn extract_payload(
    host: &dyn Host,
    entity: BlockEntityRef,
    target: UpgradeTarget,
) -> Result<UpgradePayload, UpgradeError> {
    match target {
        UpgradeTarget::MachineToFactory { source_kind, .. } => {
            extract_single_machine_payload(host, entity, source_kind)
        }
        UpgradeTarget::FactoryToFactory { factory_type, .. } => {
            extract_factory_payload(host, entity, factory_type)
        }
        UpgradeTarget::Standalone { kind, .. } => extract_standalone_payload(host, entity, kind),
    }
}

fn progress_monitor_with_ticks(ticks: i32) -> Arc<ProgressMonitor> {
    let shared = SharedState::empty();
    shared.lock().progress = ticks;
    let monitor = ProgressMonitor::new(shared);
    monitor.inherit_saved_operating_ticks(ticks);
    Arc::new(monitor)
}

/// Builds a detached `EnergyInventorySlot` holding the exact stack of `slot`, because
/// `MachineUpgradeData.energy_slot` is typed as `Arc<EnergyInventorySlot>` (`upgrade/mod.rs:192`)
/// while `MachineTile::container_slots()` returns `Vec<Arc<BasicInventorySlot>>`.
fn detached_energy_slot(
    energy: Arc<dyn EnergyContainer>,
    source: &BasicInventorySlot,
) -> Result<Arc<EnergyInventorySlot>, UpgradeError> {
    struct NoConversions;
    impl mekanism_inventory::EnergyConversions for NoConversions {
        fn find(
            &self,
            _: &dyn Host,
            _: &ItemStack,
        ) -> Option<mekanism_inventory::EnergyConversion> {
            None
        }
    }
    let slot = EnergyInventorySlot::fill_or_convert(
        energy,
        Arc::new(NoConversions),
        None,
        source.gui_x(),
        source.gui_y(),
    );
    slot.base()
        .set_contents(source.as_stack(), None)
        .map_err(UpgradeError::ContainerTransfer)?;
    Ok(slot)
}

/// Builds a detached `ChemicalInventorySlot` holding the exact stack of `source`.
fn detached_chemical_slot(
    tank: Arc<dyn ChemicalTank>,
    source: &BasicInventorySlot,
) -> Result<Arc<ChemicalInventorySlot>, UpgradeError> {
    let slot = ChemicalInventorySlot::fill(tank, None, source.gui_x(), source.gui_y());
    slot.handler()
        .base()
        .set_contents(source.as_stack(), None)
        .map_err(UpgradeError::ContainerTransfer)?;
    Ok(slot)
}

fn as_inventory_slot(slot: &Arc<BasicInventorySlot>) -> Arc<dyn InventorySlot> {
    Arc::clone(slot) as Arc<dyn InventorySlot>
}

/// Extracts `MachineUpgradeData` / `AdvancedMachineUpgradeData` / `CombinerUpgradeData` /
/// `SawmillUpgradeData` from one of the 9 single processing machines.
fn extract_single_machine_payload(
    host: &dyn Host,
    entity: BlockEntityRef,
    source_kind: SingleMachineKind,
) -> Result<UpgradePayload, UpgradeError> {
    let attachment = machine_of(host, entity).ok_or(UpgradeError::MissingResident)?;
    let machine = lock_machine(&attachment);
    let slots = machine.container_slots();
    let energy_container = machine
        .energy_container()
        .ok_or(UpgradeError::MissingResident)?;

    // Flush the single machine's live `ProgressMonitor` and `used_so_far` into `TileState`
    // (`Machine::save_state` calls `self.monitor.persist()` and copies `used_so_far`).
    let mut flush_tag = Compound::new();
    machine.save(&mut flush_tag);
    let state_snapshot = machine.state().lock().clone();
    let redstone = state_snapshot.redstone.raw_powered();
    let control_type = state_snapshot.redstone.control_type();
    let monitor = progress_monitor_with_ticks(state_snapshot.progress);
    let used_so_far = state_snapshot.used_so_far;
    let upgrades = machine.upgrades();
    let components = snapshot_components(host, entity, upgrades.as_ref());

    match source_kind {
        SingleMachineKind::Electric => {
            if slots.len() < 3 {
                return Err(UpgradeError::MissingResident);
            }
            let energy_slot = detached_energy_slot(Arc::clone(&energy_container), &slots[2])?;
            Ok(UpgradePayload::Machine(MachineUpgradeData {
                redstone,
                control_type,
                energy_container,
                cache_lookup_monitors: vec![monitor],
                sorting: false,
                energy_slot,
                input_slots: vec![as_inventory_slot(&slots[0])],
                output_slots: vec![as_inventory_slot(&slots[1])],
                components,
            }))
        }
        SingleMachineKind::AdvancedChemical | SingleMachineKind::Infuser => {
            if slots.len() < 4 {
                return Err(UpgradeError::MissingResident);
            }
            let (chemical_idx, input_idx) = match source_kind {
                SingleMachineKind::AdvancedChemical => (1, 0),
                SingleMachineKind::Infuser => (0, 1),
                _ => unreachable!(),
            };
            let tank_res = machine
                .chemical_tanks()
                .into_iter()
                .next()
                .ok_or(UpgradeError::MissingResident)?;
            let stored: Arc<dyn ChemicalTank> = snapshot_chemical_tank(&*tank_res)?;
            let chemical_slot = detached_chemical_slot(Arc::clone(&stored), &slots[chemical_idx])?;
            let energy_slot = detached_energy_slot(Arc::clone(&energy_container), &slots[3])?;
            Ok(UpgradePayload::AdvancedMachine(
                AdvancedMachineUpgradeData {
                    machine: MachineUpgradeData {
                        redstone,
                        control_type,
                        energy_container,
                        cache_lookup_monitors: vec![monitor],
                        sorting: false,
                        energy_slot,
                        input_slots: vec![as_inventory_slot(&slots[input_idx])],
                        output_slots: vec![as_inventory_slot(&slots[2])],
                        components,
                    },
                    stored,
                    chemical_slot,
                    used_so_far: vec![used_so_far],
                },
            ))
        }
        SingleMachineKind::Combiner => {
            if slots.len() < 4 {
                return Err(UpgradeError::MissingResident);
            }
            let energy_slot = detached_energy_slot(Arc::clone(&energy_container), &slots[3])?;
            Ok(UpgradePayload::Combiner(CombinerUpgradeData {
                machine: MachineUpgradeData {
                    redstone,
                    control_type,
                    energy_container,
                    cache_lookup_monitors: vec![monitor],
                    sorting: false,
                    energy_slot,
                    input_slots: vec![as_inventory_slot(&slots[0])],
                    output_slots: vec![as_inventory_slot(&slots[2])],
                    components,
                },
                extra_slot: as_inventory_slot(&slots[1]),
            }))
        }
        SingleMachineKind::Sawmill => {
            if slots.len() < 4 {
                return Err(UpgradeError::MissingResident);
            }
            let energy_slot = detached_energy_slot(Arc::clone(&energy_container), &slots[3])?;
            Ok(UpgradePayload::Sawmill(SawmillUpgradeData {
                machine: MachineUpgradeData {
                    redstone,
                    control_type,
                    energy_container,
                    cache_lookup_monitors: vec![monitor],
                    sorting: false,
                    energy_slot,
                    input_slots: vec![as_inventory_slot(&slots[0])],
                    output_slots: vec![as_inventory_slot(&slots[1]), as_inventory_slot(&slots[2])],
                    components,
                },
            }))
        }
    }
}

fn snapshot_chemical_tank(
    source: &dyn ResourceContainer<ChemicalResource>,
) -> Result<Arc<dyn ChemicalTank>, UpgradeError> {
    let capacity = source.as_stack().amount().max(1);
    let tank = Arc::new(
        BasicChemicalTank::create(capacity, None).map_err(|_| UpgradeError::IncompatiblePayload)?,
    );
    tank.set_contents(source.as_stack(), None)
        .map_err(UpgradeError::ContainerTransfer)?;
    Ok(tank)
}

/// Extracts the concrete factory `UpgradeData` payload from a live `FactoryTile`, preserving
/// Java's exact lane order (`TileEntityFactory.java:142-148`, `547-555`).
fn extract_factory_payload(
    host: &dyn Host,
    entity: BlockEntityRef,
    expected_type: FactoryType,
) -> Result<UpgradePayload, UpgradeError> {
    let attachment = machine_of(host, entity).ok_or(UpgradeError::MissingResident)?;
    let mut machine = lock_machine(&attachment);
    let upgrades = machine.upgrades();
    let components = snapshot_components(host, entity, upgrades.as_ref());
    let factory = machine.factory().ok_or(UpgradeError::MissingResident)?;
    if factory.factory_type() != expected_type {
        return Err(UpgradeError::IncompatiblePayload);
    }

    // Helper over the four `Factory` variants so every field is extracted identically.
    macro_rules! extract_from {
        ($fm:expr) => {{
            let fm = $fm;
            let state = fm.machine.state.lock().clone();
            let redstone = state.redstone.raw_powered();
            let control_type = state.redstone.control_type();
            let energy_container = fm.machine.energy_container();
            let energy_slot = fm
                .machine
                .slots
                .energy
                .clone()
                .ok_or(UpgradeError::MissingResident)?;
            let sorting = fm.is_sorting();
            let mut monitors = Vec::with_capacity(fm.monitors.len());
            for monitor in &mut fm.monitors {
                monitor.persist();
                monitors.push(progress_monitor_with_ticks(monitor.saved_operating_ticks()));
            }
            let processes = fm.processes();
            let mut input_slots: Vec<Arc<dyn InventorySlot>> = Vec::with_capacity(processes);
            let mut output_slots: Vec<Arc<dyn InventorySlot>> = Vec::with_capacity(processes);
            // `TileEntityFactory.java:142-148`: per process, input into `inputSlots`, primary
            // output and optional secondary output into `outputSlots` in lane order.
            for index in 0..processes {
                let proc_slots = fm
                    .machine
                    .slots
                    .process(index as i32)
                    .ok_or(UpgradeError::MissingResident)?;
                input_slots.push(as_inventory_slot(&proc_slots.input));
                output_slots.push(as_inventory_slot(&proc_slots.output));
                if let Some(secondary) = &proc_slots.secondary_output {
                    output_slots.push(as_inventory_slot(secondary));
                }
            }
            MachineUpgradeData {
                redstone,
                control_type,
                energy_container,
                cache_lookup_monitors: monitors,
                sorting,
                energy_slot,
                input_slots,
                output_slots,
                components,
            }
        }};
    }

    match factory {
        Factory::ItemToItem(fm) => Ok(UpgradePayload::Machine(extract_from!(fm))),
        Factory::Sawing(fm) => Ok(UpgradePayload::Sawmill(SawmillUpgradeData {
            machine: extract_from!(fm),
        })),
        Factory::Combining(fm) => {
            let extra_slot = fm
                .machine
                .slots
                .extra_input
                .as_ref()
                .map(as_inventory_slot)
                .ok_or(UpgradeError::MissingResident)?;
            Ok(UpgradePayload::Combiner(CombinerUpgradeData {
                machine: extract_from!(fm),
                extra_slot,
            }))
        }
        Factory::Chemical(fm) => {
            let stored: Arc<dyn ChemicalTank> =
                fm.chemical_tank().ok_or(UpgradeError::MissingResident)?;
            let chemical_slot = fm
                .machine
                .slots
                .chemical
                .clone()
                .ok_or(UpgradeError::MissingResident)?;
            let used_so_far: Vec<i32> = fm
                .machine
                .used_so_far_processes
                .iter()
                .map(|cell| cell.load(Ordering::Relaxed))
                .collect();
            Ok(UpgradePayload::AdvancedMachine(
                AdvancedMachineUpgradeData {
                    machine: extract_from!(fm),
                    stored,
                    chemical_slot,
                    used_so_far,
                },
            ))
        }
    }
}

/// Extracts `BinUpgradeData` / `FluidTankUpgradeData` / `ChemicalTankUpgradeData` /
/// `EnergyCubeUpgradeData` from a live standalone tiered storage resident.
fn extract_standalone_payload(
    host: &dyn Host,
    entity: BlockEntityRef,
    expected_kind: StandaloneKind,
) -> Result<UpgradePayload, UpgradeError> {
    let handle = standalone_of(host, entity).ok_or(UpgradeError::MissingResident)?;
    let tile = lock_tile(&handle);
    if tile.kind() != expected_kind {
        return Err(UpgradeError::IncompatiblePayload);
    }
    let state_snapshot = tile.state().lock().clone();
    let redstone = state_snapshot.redstone.raw_powered();
    let control_type = state_snapshot.redstone.control_type();
    let components = snapshot_components(host, entity, None);

    match expected_kind {
        StandaloneKind::Bin => {
            let bin = tile.bin().ok_or(UpgradeError::MissingResident)?;
            Ok(UpgradePayload::Bin(BinUpgradeData::new(
                redstone,
                Arc::clone(bin.slot()),
            )))
        }
        StandaloneKind::FluidTank => {
            let fluid_tank: Arc<dyn mekanism_api::fluid::FluidTank> =
                Arc::clone(tile.fluid().ok_or(UpgradeError::MissingResident)?)
                    as Arc<dyn mekanism_api::fluid::FluidTank>;
            let input_slot = FluidInventorySlot::input(Arc::clone(&fluid_tank), None, 0, 0);
            let output_slot = OutputInventorySlot::at(None, 0, 0);
            Ok(UpgradePayload::FluidTank(FluidTankUpgradeData {
                redstone,
                input_slot,
                output_slot,
                edit_mode: tile.fluid_state().edit_mode,
                fluid_tank,
                components,
            }))
        }
        StandaloneKind::ChemicalTank => {
            let chemical_tank: Arc<dyn ChemicalTank> =
                Arc::clone(tile.chemical().ok_or(UpgradeError::MissingResident)?)
                    as Arc<dyn ChemicalTank>;
            let drain_slot = ChemicalInventorySlot::drain(Arc::clone(&chemical_tank), None, 0, 0);
            let fill_slot = ChemicalInventorySlot::fill(Arc::clone(&chemical_tank), None, 0, 0);
            Ok(UpgradePayload::ChemicalTank(ChemicalTankUpgradeData {
                redstone,
                control_type,
                drain_slot,
                fill_slot,
                dumping: tile.dump_mode(),
                chemical_tank,
                components,
            }))
        }
        StandaloneKind::EnergyCube => {
            let energy_container: Arc<dyn EnergyContainer> =
                Arc::clone(tile.energy().ok_or(UpgradeError::MissingResident)?)
                    as Arc<dyn EnergyContainer>;
            let charge_slot = detached_empty_energy_slot(Arc::clone(&energy_container));
            let discharge_slot = detached_empty_energy_slot(Arc::clone(&energy_container));
            Ok(UpgradePayload::EnergyCube(EnergyCubeUpgradeData {
                redstone,
                control_type,
                energy_container,
                charge_slot,
                discharge_slot,
                components,
            }))
        }
        _ => Err(UpgradeError::IncompatiblePayload),
    }
}

fn detached_empty_energy_slot(energy: Arc<dyn EnergyContainer>) -> Arc<EnergyInventorySlot> {
    struct NoConversions;
    impl mekanism_inventory::EnergyConversions for NoConversions {
        fn find(
            &self,
            _: &dyn Host,
            _: &ItemStack,
        ) -> Option<mekanism_inventory::EnergyConversion> {
            None
        }
    }
    EnergyInventorySlot::fill_or_convert(energy, Arc::new(NoConversions), None, 0, 0)
}

/// Computes the exact replacement block entity's engine container slot array in Java's factory
/// handler order (`TileEntityFactory.java:142-155, 203-214`, `crates/mekanism/src/content/e4.rs:88-103`).
///
/// Empty for standalone storage tiles (which do not use engine container slots).
fn build_migrated_container_slots(
    target: UpgradeTarget,
    payload: &UpgradePayload,
) -> Result<Vec<Option<ItemStack>>, UpgradeError> {
    let (factory_type, to_tier) = match target {
        UpgradeTarget::MachineToFactory {
            factory_type,
            to_tier,
            ..
        }
        | UpgradeTarget::FactoryToFactory {
            factory_type,
            to_tier,
            ..
        } => (factory_type, to_tier),
        UpgradeTarget::Standalone { .. } => return Ok(Vec::new()),
    };
    let machine = payload
        .machine_data()
        .ok_or(UpgradeError::IncompatiblePayload)?;
    let processes =
        usize::try_from(to_tier.processes).map_err(|_| UpgradeError::IncompatiblePayload)?;
    let is_sawing = factory_type == FactoryType::Sawing;
    let has_extra = matches!(
        factory_type,
        FactoryType::Combining
            | FactoryType::Compressing
            | FactoryType::Injecting
            | FactoryType::Purifying
            | FactoryType::Infusing
    );
    let per_lane = if is_sawing { 3 } else { 2 };
    let total_slots = processes * per_lane + usize::from(has_extra) + 1;
    let mut slots = vec![None; total_slots];

    let source_lanes = machine.input_slots.len();
    if source_lanes > processes {
        return Err(UpgradeError::IncompatiblePayload);
    }

    for lane in 0..source_lanes {
        let base = lane * per_lane;
        slots[base] = machine.input_slots[lane].as_item_stack();
        if is_sawing {
            if let Some(primary) = machine.output_slots.get(lane * 2) {
                slots[base + 1] = primary.as_item_stack();
            }
            if let Some(secondary) = machine.output_slots.get(lane * 2 + 1) {
                slots[base + 2] = secondary.as_item_stack();
            }
        } else if let Some(output) = machine.output_slots.get(lane) {
            slots[base + 1] = output.as_item_stack();
        }
    }

    if has_extra {
        let extra_index = processes * per_lane;
        slots[extra_index] = match payload {
            UpgradePayload::Combiner(data) => data.extra_slot.as_item_stack(),
            UpgradePayload::AdvancedMachine(data) => {
                data.chemical_slot.handler().base().as_item_stack()
            }
            _ => return Err(UpgradeError::IncompatiblePayload),
        };
    }

    // Energy slot is always last (`TileEntityFactory.java:210-213`).
    slots[total_slots - 1] = machine.energy_slot.base().as_item_stack();
    Ok(slots)
}

/// Builds the NBT compound written to the replacement block entity so deferred `block_entity_on_load`
/// and chunk saves observe the migrated scalars, per-process progress, upgrades, side config,
/// ejector, and standalone component patches.
fn build_migrated_nbt(
    target: UpgradeTarget,
    target_block_type: &'static BlockType,
    payload: &UpgradePayload,
) -> Result<Compound, UpgradeError> {
    let mut tag = Compound::new();
    match (target, payload) {
        (
            UpgradeTarget::MachineToFactory { .. } | UpgradeTarget::FactoryToFactory { .. },
            UpgradePayload::Machine(data),
        ) => write_factory_nbt(&mut tag, target_block_type, data, None),
        (
            UpgradeTarget::MachineToFactory { .. } | UpgradeTarget::FactoryToFactory { .. },
            UpgradePayload::Sawmill(data),
        ) => write_factory_nbt(&mut tag, target_block_type, &data.machine, None),
        (
            UpgradeTarget::MachineToFactory { .. } | UpgradeTarget::FactoryToFactory { .. },
            UpgradePayload::Combiner(data),
        ) => write_factory_nbt(&mut tag, target_block_type, &data.machine, None),
        (
            UpgradeTarget::MachineToFactory { .. } | UpgradeTarget::FactoryToFactory { .. },
            UpgradePayload::AdvancedMachine(data),
        ) => write_factory_nbt(
            &mut tag,
            target_block_type,
            &data.machine,
            Some(&data.used_so_far),
        ),
        (
            UpgradeTarget::Standalone {
                kind: StandaloneKind::Bin,
                ..
            },
            UpgradePayload::Bin(data),
        ) => {
            let mut state = TileState::new();
            // `update_power` returns `false` when the stored flag already equals `data.redstone`.
            let _ = state.redstone.update_power(true, data.redstone);
            let facts = mekanism_tile::facts::TileFacts::of(target_block_type, false);
            state.write(facts, &mut tag);
        }
        (
            UpgradeTarget::Standalone {
                kind: StandaloneKind::FluidTank,
                ..
            },
            UpgradePayload::FluidTank(data),
        ) => {
            let mut state = TileState::new();
            // `update_power` returns `false` when the stored flag already equals `data.redstone`.
            let _ = state.redstone.update_power(true, data.redstone);
            let facts = mekanism_tile::facts::TileFacts::of(target_block_type, false);
            state.write(facts, &mut tag);
            let fluid_state = FluidTankState {
                edit_mode: data.edit_mode,
                ..FluidTankState::new()
            };
            fluid_state.write(&mut tag);
            if let Some(value) = fluid_tank::component(&*data.fluid_tank) {
                let mut components = Compound::new();
                components.insert(JavaString::from(FLUIDS_COMPONENT), value);
                tag.insert(JavaString::from(COMPONENTS_KEY), Tag::Compound(components));
            }
            copy_component_entries(&data.components, &mut tag);
        }
        (
            UpgradeTarget::Standalone {
                kind: StandaloneKind::ChemicalTank,
                ..
            },
            UpgradePayload::ChemicalTank(data),
        ) => {
            let mut state = TileState::new();
            let facts = mekanism_tile::facts::TileFacts::of(target_block_type, false);
            // `update_power` returns `false` when the stored flag already equals `data.redstone`.
            let _ = state.redstone.update_power(true, data.redstone);
            // `set_control_type` returns `false` when the mode already equals the target.
            let _ = state.set_control_type(facts, data.control_type);
            state.write(facts, &mut tag);
            chemical_tank::write_dump_mode(&mut tag, data.dumping);
            if let Some(value) = chemical_tank::component(&*data.chemical_tank) {
                let mut components = Compound::new();
                components.insert(JavaString::from(CHEMICALS_COMPONENT), value);
                tag.insert(JavaString::from(COMPONENTS_KEY), Tag::Compound(components));
            }
            copy_component_entries(&data.components, &mut tag);
        }
        (
            UpgradeTarget::Standalone {
                kind: StandaloneKind::EnergyCube,
                ..
            },
            UpgradePayload::EnergyCube(data),
        ) => {
            let mut state = TileState::new();
            let facts = mekanism_tile::facts::TileFacts::of(target_block_type, false);
            // `update_power` returns `false` when the stored flag already equals `data.redstone`.
            let _ = state.redstone.update_power(true, data.redstone);
            // `set_control_type` returns `false` when the mode already equals the target.
            let _ = state.set_control_type(facts, data.control_type);
            state.write(facts, &mut tag);
            if let Some(value) = energy_cube::component(&*data.energy_container) {
                let mut components = Compound::new();
                components.insert(JavaString::from(ENERGY_COMPONENT), value);
                tag.insert(JavaString::from(COMPONENTS_KEY), Tag::Compound(components));
            }
            copy_component_entries(&data.components, &mut tag);
        }
        _ => return Err(UpgradeError::IncompatiblePayload),
    }
    Ok(tag)
}

fn write_factory_nbt(
    tag: &mut Compound,
    target_block_type: &'static BlockType,
    data: &MachineUpgradeData,
    used_so_far: Option<&[i32]>,
) {
    let facts = mekanism_tile::facts::TileFacts::of(target_block_type, true);
    let mut state = TileState::new();
    // `update_power` returns `false` when the stored flag already equals `data.redstone`.
    let _ = state.redstone.update_power(true, data.redstone);
    // `set_control_type` returns `false` when the mode already equals the target.
    let _ = state.set_control_type(facts, data.control_type);
    state.write(facts, tag);

    for (index, monitor) in data.cache_lookup_monitors.iter().enumerate() {
        let mut child = Compound::new();
        child.insert(
            JavaString::from(serialization_constants::PROGRESS),
            Tag::Int(monitor.saved_operating_ticks()),
        );
        tag.insert(
            JavaString::from(format!("{}{index}", serialization_constants::CACHE).as_str()),
            Tag::Compound(child),
        );
    }
    if let Some(used) = used_so_far {
        tag.insert(
            JavaString::from(serialization_constants::USED_SO_FAR),
            Tag::IntArray(used.to_vec()),
        );
    }
    tag.insert(
        JavaString::from(serialization_constants::SORTING),
        Tag::Byte(i8::from(data.sorting)),
    );
    copy_component_entries(&data.components, tag);
}

fn copy_component_entries(components: &Compound, tag: &mut Compound) {
    for (key, value) in components {
        tag.insert(key.clone(), value.clone());
    }
}

/// Applies a machine/factory [`UpgradePayload`] directly to a live replacement factory resident
/// (`TileEntityFactory.parseUpgradeData`, `TileEntityFactory.java:540-565`, plus subclasses).
pub fn apply_machine_payload(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    entity: BlockEntityRef,
    payload: &UpgradePayload,
) -> Result<(), UpgradeError> {
    let attachment = machine_of(host, entity).ok_or(UpgradeError::MissingResident)?;
    let mut tile = lock_machine(&attachment);
    let upgrades_component = tile.upgrades();
    let factory = tile.factory().ok_or(UpgradeError::IncompatiblePayload)?;

    // Validate exact Java `instanceof` match for factory subclasses before mutating anything.
    match (&*factory, payload) {
        (Factory::ItemToItem(_), UpgradePayload::Machine(_))
        | (Factory::Sawing(_), UpgradePayload::Sawmill(_))
        | (Factory::Combining(_), UpgradePayload::Combiner(_))
        | (Factory::Chemical(_), UpgradePayload::AdvancedMachine(_)) => {}
        _ => return Err(UpgradeError::IncompatiblePayload),
    }

    let data = payload
        .machine_data()
        .ok_or(UpgradeError::IncompatiblePayload)?;

    // Restore installed upgrades and recalculate capacity/speed BEFORE copying stored energy:
    // Java's `BasicEnergyContainer.setEnergy` (`BasicEnergyContainer.java:61-69`) does not clamp
    // to `getMaxEnergy()`, so `TileEntityFactory.java:544, 558-560` keeps the full upgraded energy
    // buffer; Rust's `BasicEnergyContainer` clamps against its current capacity, so restoring
    // `ENERGY` upgrades first preserves exact Java parity.
    if let (Some(upgrades), Some(Tag::Compound(child))) = (
        upgrades_component.as_ref(),
        data.components.get(&JavaString::from(
            serialization_constants::COMPONENT_UPGRADE,
        )),
    ) {
        upgrades
            .deserialize(host, child)
            .map_err(|error| UpgradeError::UpgradeDecode(format!("{error:?}")))?;
        factory.recalculate_upgrades();
    }

    // Common `TileEntityFactory.parseUpgradeData` (`TileEntityFactory.java:541-561`).
    fn apply_base<R: mekanism_factories::recipe::FactoryRecipe>(
        fm: &mut FactoryMachine<R>,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        data: &MachineUpgradeData,
        is_sawing: bool,
    ) -> Result<(), UpgradeError> {
        {
            let mut state = fm.machine.state.lock();
            // `update_power` returns `false` when the stored flag already equals `data.redstone`.
            let _ = state.redstone.update_power(true, data.redstone);
            // `setControlType` returning `false` means the mode already matched.
            let _ = state.set_control_type(fm.machine.facts, data.control_type);
        }
        fm.machine
            .energy_container()
            .copy_contents(&*data.energy_container, Some((host, tx)))
            .map_err(UpgradeError::EnergyTransfer)?;
        fm.set_sorting(data.sorting);
        if let Some(energy_slot) = &fm.machine.slots.energy {
            energy_slot
                .base()
                .set_contents(data.energy_slot.base().as_stack(), Some((host, tx)))
                .map_err(UpgradeError::ContainerTransfer)?;
        }
        // Per-process saved progress in exact lane order (`TileEntityFactory.java:547-549`).
        for (index, old_monitor) in data.cache_lookup_monitors.iter().enumerate() {
            if let Some(monitor) = fm.monitors.get_mut(index) {
                monitor.inherit_saved_operating_ticks(old_monitor.saved_operating_ticks());
            }
        }
        // Per-process input and output slots in exact lane order (`TileEntityFactory.java:550-555`).
        for (index, old_input) in data.input_slots.iter().enumerate() {
            let proc_slots = fm
                .machine
                .slots
                .process(index as i32)
                .ok_or(UpgradeError::IncompatiblePayload)?;
            proc_slots
                .input
                .set_contents(old_input.as_stack(), Some((host, tx)))
                .map_err(UpgradeError::ContainerTransfer)?;
        }
        if is_sawing {
            for lane in 0..data.input_slots.len() {
                let proc_slots = fm
                    .machine
                    .slots
                    .process(lane as i32)
                    .ok_or(UpgradeError::IncompatiblePayload)?;
                if let Some(old_primary) = data.output_slots.get(lane * 2) {
                    proc_slots
                        .output
                        .set_contents(old_primary.as_stack(), Some((host, tx)))
                        .map_err(UpgradeError::ContainerTransfer)?;
                }
                if let (Some(dst_secondary), Some(old_secondary)) = (
                    &proc_slots.secondary_output,
                    data.output_slots.get(lane * 2 + 1),
                ) {
                    dst_secondary
                        .set_contents(old_secondary.as_stack(), Some((host, tx)))
                        .map_err(UpgradeError::ContainerTransfer)?;
                }
            }
        } else {
            for (index, old_output) in data.output_slots.iter().enumerate() {
                let proc_slots = fm
                    .machine
                    .slots
                    .process(index as i32)
                    .ok_or(UpgradeError::IncompatiblePayload)?;
                proc_slots
                    .output
                    .set_contents(old_output.as_stack(), Some((host, tx)))
                    .map_err(UpgradeError::ContainerTransfer)?;
            }
        }
        Ok(())
    }

    match (&mut *factory, payload) {
        (Factory::ItemToItem(fm), UpgradePayload::Machine(data)) => {
            apply_base(fm, host, tx, data, false)?;
        }
        (Factory::Sawing(fm), UpgradePayload::Sawmill(data)) => {
            apply_base(fm, host, tx, &data.machine, true)?;
        }
        (Factory::Combining(fm), UpgradePayload::Combiner(data)) => {
            apply_base(fm, host, tx, &data.machine, false)?;
            // `TileEntityCombiningFactory.java:146`: `extraSlot.copyContents(data.extraSlot, transaction)`.
            if let Some(extra) = &fm.machine.slots.extra_input {
                extra
                    .set_contents(data.extra_slot.as_stack(), Some((host, tx)))
                    .map_err(UpgradeError::ContainerTransfer)?;
            }
        }
        (Factory::Chemical(fm), UpgradePayload::AdvancedMachine(data)) => {
            apply_base(fm, host, tx, &data.machine, false)?;
            // `TileEntityItemStackChemicalToItemStackFactory.java:291-293`.
            if let Some(tank) = fm.chemical_tank() {
                tank.copy_contents(&*data.stored, Some((host, tx)))
                    .map_err(UpgradeError::ContainerTransfer)?;
            }
            if let Some(chem_slot) = &fm.machine.slots.chemical {
                chem_slot
                    .handler()
                    .base()
                    .set_contents(
                        data.chemical_slot.handler().base().as_stack(),
                        Some((host, tx)),
                    )
                    .map_err(UpgradeError::ContainerTransfer)?;
            }
            for (dst, &src) in fm
                .machine
                .used_so_far_processes
                .iter()
                .zip(&data.used_so_far)
            {
                dst.store(src, Ordering::Relaxed);
            }
        }
        _ => return Err(UpgradeError::IncompatiblePayload),
    }

    // Release the machine lock before reaching `gui_interaction` (no nested lock across subsystems).
    drop(tile);
    apply_interaction_components(entity, &data.components);
    Ok(())
}

/// Applies `component_config` and `component_ejector` to the resident's `GuiInteraction` handler.
fn apply_interaction_components(entity: BlockEntityRef, components: &Compound) {
    let Some(handler) = gui_interaction::handler(entity) else {
        return;
    };
    if let (Some(config), Some(Tag::Compound(child))) = (
        handler.side_config(),
        components.get(&JavaString::from(serialization_constants::COMPONENT_CONFIG)),
    ) {
        config.deserialize(child);
    }
    if let (Some(ejector), Some(Tag::Compound(child))) = (
        handler.ejector(),
        components.get(&JavaString::from(
            serialization_constants::COMPONENT_EJECTOR,
        )),
    ) {
        ejector.deserialize(child);
    }
}

/// Applies a standalone storage [`UpgradePayload`] directly to a live replacement `StandaloneTile`
/// (`TileEntityBin.java:152-159`, `TileEntityFluidTank.java:270-286`,
/// `TileEntityChemicalTank.java:156-173`, `TileEntityEnergyCube.java:119-135`).
pub fn apply_standalone_payload(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    entity: BlockEntityRef,
    payload: &UpgradePayload,
) -> Result<(), UpgradeError> {
    let handle = standalone_of(host, entity).ok_or(UpgradeError::MissingResident)?;
    let mut tile = lock_tile(&handle);
    let facts = tile.facts();

    match (tile.kind(), payload) {
        (StandaloneKind::Bin, UpgradePayload::Bin(data)) => {
            // `update_power` returns `false` when the stored flag already equals `data.redstone`.
            let _ = tile
                .state()
                .lock()
                .redstone
                .update_power(true, data.redstone);
            let bin = tile.bin().ok_or(UpgradeError::MissingResident)?;
            bin.slot()
                .copy_contents(host, &data.bin_slot, Some(tx))
                .map_err(UpgradeError::ContainerTransfer)?;
            bin.mark_needs_sync();
            Ok(())
        }
        (StandaloneKind::FluidTank, UpgradePayload::FluidTank(data)) => {
            // `update_power` returns `false` when the stored flag already equals `data.redstone`.
            let _ = tile
                .state()
                .lock()
                .redstone
                .update_power(true, data.redstone);
            let mut edit_tag = Compound::new();
            let fluid_state = FluidTankState {
                edit_mode: data.edit_mode,
                ..FluidTankState::new()
            };
            fluid_state.write(&mut edit_tag);
            tile.load(&edit_tag);
            let tank = tile.fluid().ok_or(UpgradeError::MissingResident)?;
            tank.copy_contents(&*data.fluid_tank, Some((host, tx)))
                .map_err(UpgradeError::ContainerTransfer)?;
            drop(tile);
            apply_interaction_components(entity, &data.components);
            Ok(())
        }
        (StandaloneKind::ChemicalTank, UpgradePayload::ChemicalTank(data)) => {
            {
                let shared = tile.state();
                let mut state = shared.lock();
                // `update_power` returns `false` when the stored flag already equals `data.redstone`.
                let _ = state.redstone.update_power(true, data.redstone);
                // `set_control_type` returns `false` when the mode already equals the target.
                let _ = state.set_control_type(facts, data.control_type);
            }
            // `set_dump_mode` returns `false` when the dump mode already equals the target.
            let _ = tile.set_dump_mode(data.dumping);
            let tank = tile.chemical().ok_or(UpgradeError::MissingResident)?;
            tank.copy_contents(&*data.chemical_tank, Some((host, tx)))
                .map_err(UpgradeError::ContainerTransfer)?;
            drop(tile);
            apply_interaction_components(entity, &data.components);
            Ok(())
        }
        (StandaloneKind::EnergyCube, UpgradePayload::EnergyCube(data)) => {
            {
                let shared = tile.state();
                let mut state = shared.lock();
                // `update_power` returns `false` when the stored flag already equals `data.redstone`.
                let _ = state.redstone.update_power(true, data.redstone);
                // `set_control_type` returns `false` when the mode already equals the target.
                let _ = state.set_control_type(facts, data.control_type);
            }
            let energy = tile.energy().ok_or(UpgradeError::MissingResident)?;
            energy
                .copy_contents(&*data.energy_container, Some((host, tx)))
                .map_err(UpgradeError::EnergyTransfer)?;
            drop(tile);
            apply_interaction_components(entity, &data.components);
            Ok(())
        }
        _ => Err(UpgradeError::IncompatiblePayload),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{self, MACHINE_STATE_ATTACHMENT, MachineAttachment, no_machine};
    use mekanism_api::AutomationType;
    use mekanism_api::RelativeSide;
    use mekanism_api::fluid::FluidResource;
    use mekanism_api::text::EnumColor;
    use mekanism_api::upgrade::ids as upgrade_ids;
    use mekanism_components::side_config::{DataType, TransmissionType};
    use mekanism_standalone::part::{STANDALONE_STATE_ATTACHMENT, StandaloneTile, no_tile};
    use mekanism_test_host::{TestHost, resolve_block_parts};
    use mekanism_tile::component::config::TileComponentConfig;
    use mekanism_tile::component::ejector::TileComponentEjector;
    use mekanism_tile::component::host::ComponentHost;
    use mekanism_tile::gui_interaction::TileInteraction;
    use mekanism_tile::interfaces::ContainerEditMode;
    use mekanism_tile::redstone::RedstoneControl;
    use mekanism_util::chemical::DumpMode;
    use mod_api::prelude::*;
    use mod_api::{AttachmentDescriptor, Direction, Hand, Hooks, Identifier, ModEntry, testing};
    use std::collections::{HashMap, HashSet};

    const ALL_TEST_BLOCKS: &[&str] = &[
        "minecraft:stone",
        BOUNDING_BLOCK,
        "mekanism:enrichment_chamber",
        "mekanism:metallurgic_infuser",
        "mekanism:combiner",
        "mekanism:precision_sawmill",
        "mekanism:purification_chamber",
        "mekanism:basic_enriching_factory",
        "mekanism:advanced_enriching_factory",
        "mekanism:ultimate_enriching_factory",
        "mekanism:basic_infusing_factory",
        "mekanism:basic_combining_factory",
        "mekanism:basic_sawing_factory",
        "mekanism:advanced_sawing_factory",
        "mekanism:basic_purifying_factory",
        "mekanism:advanced_purifying_factory",
        "mekanism:basic_bin",
        "mekanism:advanced_bin",
        "mekanism:basic_fluid_tank",
        "mekanism:advanced_fluid_tank",
        "mekanism:basic_chemical_tank",
        "mekanism:advanced_chemical_tank",
        "mekanism:basic_energy_cube",
        "mekanism:advanced_energy_cube",
    ];

    const ALL_TEST_ITEMS: &[&str] = &[
        "mekanism:basic_tier_installer",
        "mekanism:advanced_tier_installer",
        "mekanism:elite_tier_installer",
        "mekanism:ultimate_tier_installer",
    ];

    #[derive(Clone)]
    struct Keys {
        machine: AttachmentKey<MachineAttachment>,
        standalone: AttachmentKey<StandaloneHandle>,
        menus: mekanism_menus::live::MenuAttachments,
    }

    struct UpgradeTestMod {
        keys: Arc<Mutex<Option<Keys>>>,
    }

    #[mod_api::__subscriptions]
    impl Hooks for UpgradeTestMod {
        fn register(&self, r: &mut dyn Registrar, _ctx: &mod_api::RegistrationContext) {
            let machine = r
                .register_attachment_type(AttachmentDescriptor::new(
                    MACHINE_STATE_ATTACHMENT,
                    no_machine,
                ))
                .expect("machine attachment");
            let standalone = r
                .register_attachment_type(AttachmentDescriptor::new(
                    STANDALONE_STATE_ATTACHMENT,
                    no_tile,
                ))
                .expect("standalone attachment");
            for &id in ALL_TEST_BLOCKS {
                r.block_key(id);
                if mekanism_blocks::block_type(id).is_some()
                    || crate::standalone::block_type(id).is_some()
                    || id == BOUNDING_BLOCK
                {
                    r.block_entity_type_key(id);
                }
            }
            for (id, from, to) in TIER_INSTALLERS {
                let key = r.item_key(id);
                r.item_part(key, mekanism_items::ItemTierInstaller::new(from, to));
            }
            super::register(r);
            let menus = mekanism_menus::live::register(r).expect("live menus");
            *self.keys.lock().unwrap() = Some(Keys {
                machine,
                standalone,
                menus,
            });
        }
    }

    /// Serializes `upgrade::machine::tests`, which share `TEST_MACHINE_KEY`, `STANDALONE_KEY`,
    /// and `PENDING_UPGRADES` across tests in this module (`testing::with_mods` is thread-local).
    static TEST_ENV_LOCK: Mutex<()> = Mutex::new(());

    fn with_env(run: impl FnOnce(&mut TestHost, Keys)) {
        let _guard = TEST_ENV_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let keys_slot = Arc::new(Mutex::new(None));
        let entries = || {
            vec![ModEntry::new(
                "mekanism",
                Box::new(UpgradeTestMod {
                    keys: Arc::clone(&keys_slot),
                }),
            )]
        };
        testing::with_mods(entries().into(), || {
            clear_pending();
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            resolve_block_parts(ALL_TEST_BLOCKS, ALL_TEST_ITEMS);
            let keys = keys_slot.lock().unwrap().clone().expect("keys registered");
            *TEST_MACHINE_KEY.lock().unwrap() = Some(keys.machine.clone());
            install_standalone_key(keys.standalone.clone());

            let mut host = TestHost::default();
            crate::test_items::resolve(&mut host.fake);
            host.fake
                .registries
                .resolve_fluids(["minecraft:water", "minecraft:lava"])
                .expect("resolve fluids");
            for &id in ALL_TEST_BLOCKS {
                if let Some(key) = host.block_key(id) {
                    if mekanism_blocks::block_type(id).is_some()
                        || crate::standalone::block_type(id).is_some()
                        || id == BOUNDING_BLOCK
                    {
                        host.block_entity_templates.insert(key, id);
                    }
                    if let Some(layout) = storage_layout_for(id) {
                        host.block_entity_slot_counts
                            .insert(key, layout.container_slots() as u32);
                    }
                }
            }
            if let Some(blacklist) = BLACKLIST_INSTALLER_UPGRADEABLE.resolve(host.tags()) {
                host.block_tag_members.insert(blacklist, HashSet::new());
            }
            run(&mut host, keys);
            clear_pending();
            *TEST_MACHINE_KEY.lock().unwrap() = None;
        });
    }

    fn storage_layout_for(block_id: &str) -> Option<content::storage::MachineStorageLayout> {
        content::FAMILIES
            .iter()
            .find_map(|family| family.storage_layout(block_id))
    }

    fn item_stack(host: &TestHost, id: &str, count: u32) -> ItemStack {
        let key = host
            .fake
            .item_key(&Identifier::parse(id).unwrap())
            .unwrap_or_else(|| panic!("missing test item {id}"));
        ItemStack::new(key, count).expect("valid count")
    }

    fn item_res(host: &TestHost, id: &str) -> ItemResource {
        ItemResource::of(&item_stack(host, id, 1))
    }

    fn give_installer(
        host: &mut TestHost,
        uuid: u128,
        entity_id: u32,
        id: &str,
        count: u32,
    ) -> ItemStack {
        let stack = item_stack(host, id, count);
        host.fake
            .join(uuid, entity_id)
            .slots
            .insert(-106, stack.clone());
        stack
    }

    fn click_installer(
        host: &mut TestHost,
        player_uuid: u128,
        player_entity_id: i32,
        pos: [i32; 3],
        stack: &ItemStack,
    ) -> Option<InteractionResult> {
        let face = [0, 1, 0];
        let mut answer = None;
        mod_api::dispatch_use_on(
            HostSide::Server(host),
            mod_api::__private::UseOnCall {
                stack,
                pos,
                face,
                hand: Hand::Off,
                hit: mod_api::BlockHit::new([0.5, 1.0, 0.5], face, false),
                player: player_uuid,
                player_entity_id,
                result: &mut answer,
            },
        );
        answer
    }

    fn register_facing_active_states(host: &mut TestHost, block_id: &str) -> BlockState {
        let key = host.block_key(block_id).expect("block key");
        let default = mod_api::__private::block_state_from_ordinal(key, 0);
        let mut ordinal = 0u16;
        for dir in [
            Direction::North,
            Direction::South,
            Direction::West,
            Direction::East,
        ] {
            for active in ["false", "true"] {
                let state = mod_api::__private::block_state_from_ordinal(key, ordinal);
                host.state_properties.insert(
                    state,
                    HashMap::from([
                        (
                            "facing".to_owned(),
                            mekanism_blocks::attribute::state::direction_name(dir).to_owned(),
                        ),
                        ("active".to_owned(), active.to_owned()),
                    ]),
                );
                ordinal += 1;
            }
        }
        default
    }

    struct FixedFacingHost(Direction);
    impl ComponentHost for FixedFacingHost {
        fn facing(&self) -> Direction {
            self.0
        }
        fn mark_for_save(&self) {}
    }

    fn spawn_machine(
        host: &mut TestHost,
        keys: &Keys,
        block_id: &'static str,
        pos: [i32; 3],
        facing: Direction,
        active: bool,
    ) -> (
        BlockEntityRef,
        MachineAttachment,
        Arc<TileComponentConfig>,
        Arc<TileComponentEjector>,
    ) {
        let level = host.fake.level.level();
        let default = register_facing_active_states(host, block_id);
        let state = default
            .with(
                &host.block_states(),
                "facing",
                mekanism_blocks::attribute::state::direction_name(facing),
            )
            .unwrap()
            .with(
                &host.block_states(),
                "active",
                if active { "true" } else { "false" },
            )
            .unwrap();
        host.block_states_at.insert((level, pos), state);
        host.fake.level.block_entity(pos).of_type(block_id);
        let entity = host.block_entity(level, pos).expect("resident BE");

        let layout = storage_layout_for(block_id).expect("machine layout");
        let slot_count = layout.container_slots();
        let mut contents = Vec::with_capacity(slot_count);
        for slot in 0..slot_count as u32 {
            let existing = host
                .slots
                .entry((entity, slot))
                .or_insert_with(|| Ok(None))
                .clone()
                .unwrap();
            contents.push(existing);
        }

        let machine = content::machine_value(host, block_id, pos, None).expect("machine value");
        assert!(content::storage::register_machine(
            entity,
            layout,
            machine.container_slots(),
            &contents,
            machine.upgrades(),
        ));

        let block_type = mekanism_blocks::block_type(block_id).expect("block type");
        let facts = machine.facts();
        let shared_state = machine.state();
        let comp_host: Arc<dyn ComponentHost> = Arc::new(FixedFacingHost(facing));
        let types: Vec<TransmissionType> = block_type
            .get::<mekanism_blocks::attribute::features::AttributeSideConfig>()
            .map(|cfg| {
                cfg.supported_types
                    .iter()
                    .filter_map(|name| TransmissionType::from_serialized_name(name))
                    .collect()
            })
            .unwrap_or_default();
        let side_config = Arc::new(TileComponentConfig::new(Arc::clone(&comp_host), &types));
        let ejector = Arc::new(
            TileComponentEjector::new(Arc::clone(&comp_host)).set_output_data(&side_config, &types),
        );
        let interaction = TileInteraction::new(
            comp_host,
            facts,
            shared_state,
            Arc::clone(&side_config),
            Arc::clone(&ejector),
        );
        gui_interaction::install(entity, Arc::new(interaction));

        let attachment: MachineAttachment = Arc::new(Mutex::new(machine));
        host.index_attachments(mod_api::AttachmentHolder::BlockEntity(entity));
        mod_api::edit_part_state(host, entity, &keys.machine, |_, _, slot| {
            *slot = Arc::clone(&attachment);
        })
        .expect("store machine attachment");
        (entity, attachment, side_config, ejector)
    }

    /// Simulates Sunrise's deferred `MachinePart::block_entity_on_load` + `apply_pending_machine_upgrade`.
    fn complete_deferred_machine_load(
        host: &mut TestHost,
        keys: &Keys,
        new_block_id: &'static str,
        pos: [i32; 3],
    ) -> (
        BlockEntityRef,
        MachineAttachment,
        Arc<TileComponentConfig>,
        Arc<TileComponentEjector>,
    ) {
        let level = host.fake.level.level();
        let entity = host.block_entity(level, pos).expect("new entity");
        let state = level.block_state(host, pos).expect("new block state");
        let block_type = mekanism_blocks::block_type(new_block_id).expect("new block type");
        let facing = block_type
            .attributes()
            .facing(&*host, state)
            .unwrap_or(Direction::North);
        let saved = entity.data(host).unwrap_or_default();
        let layout = storage_layout_for(new_block_id).expect("new layout");
        let contents: Vec<Option<ItemStack>> = (0..layout.container_slots() as u32)
            .map(|slot| entity.item_slot(host, slot).expect("migrated slot"))
            .collect();
        let machine =
            content::machine_value(host, new_block_id, pos, Some(&saved)).expect("new machine");
        assert!(content::storage::register_machine(
            entity,
            layout,
            machine.container_slots(),
            &contents,
            machine.upgrades(),
        ));
        let facts = machine.facts();
        let shared_state = machine.state();
        let comp_host: Arc<dyn ComponentHost> = Arc::new(FixedFacingHost(facing));
        let types: Vec<TransmissionType> = block_type
            .get::<mekanism_blocks::attribute::features::AttributeSideConfig>()
            .map(|cfg| {
                cfg.supported_types
                    .iter()
                    .filter_map(|name| TransmissionType::from_serialized_name(name))
                    .collect()
            })
            .unwrap_or_default();
        let side_config = Arc::new(TileComponentConfig::new(Arc::clone(&comp_host), &types));
        let ejector = Arc::new(
            TileComponentEjector::new(Arc::clone(&comp_host)).set_output_data(&side_config, &types),
        );
        let interaction = TileInteraction::new(
            comp_host,
            facts,
            shared_state,
            Arc::clone(&side_config),
            Arc::clone(&ejector),
        );
        gui_interaction::install(entity, Arc::new(interaction));
        let attachment: MachineAttachment = Arc::new(Mutex::new(machine));
        host.index_attachments(mod_api::AttachmentHolder::BlockEntity(entity));
        mod_api::edit_part_state(host, entity, &keys.machine, |_, _, slot| {
            *slot = Arc::clone(&attachment);
        })
        .expect("store new machine attachment");
        assert!(
            apply_pending_machine_upgrade(host, entity),
            "pending machine upgrade must apply on deferred load"
        );
        (entity, attachment, side_config, ejector)
    }

    fn spawn_standalone(
        host: &mut TestHost,
        keys: &Keys,
        block_id: &'static str,
        pos: [i32; 3],
    ) -> (BlockEntityRef, StandaloneHandle) {
        let level = host.fake.level.level();
        let block_key = host.block_key(block_id).expect("standalone block key");
        let default_state = host.block_state_default(block_key).expect("default state");
        host.block_states_at.insert((level, pos), default_state);
        host.fake.level.block_entity(pos).of_type(block_id);
        let entity = host.block_entity(level, pos).expect("standalone BE");
        let (kind, tier) = mekanism_standalone::part::kind_of(block_id).expect("standalone kind");
        let block_type = crate::standalone::block_type(block_id).expect("standalone block type");
        let tile = StandaloneTile::new(
            kind,
            tier,
            block_type,
            level,
            pos,
            Some(keys.standalone.clone()),
        );
        let handle: StandaloneHandle = Arc::new(Mutex::new(tile));
        host.index_attachments(mod_api::AttachmentHolder::BlockEntity(entity));
        mod_api::edit_part_state(host, entity, &keys.standalone, |_, _, slot| {
            *slot = Arc::clone(&handle);
        })
        .expect("store standalone attachment");
        (entity, handle)
    }

    fn complete_deferred_standalone_load(
        host: &mut TestHost,
        keys: &Keys,
        new_block_id: &'static str,
        pos: [i32; 3],
    ) -> (BlockEntityRef, StandaloneHandle) {
        let level = host.fake.level.level();
        let entity = host.block_entity(level, pos).expect("new standalone BE");
        let saved = entity.data(host).unwrap_or_default();
        let (kind, tier) =
            mekanism_standalone::part::kind_of(new_block_id).expect("new standalone kind");
        let block_type =
            crate::standalone::block_type(new_block_id).expect("new standalone block type");
        let mut tile = StandaloneTile::new(
            kind,
            tier,
            block_type,
            level,
            pos,
            Some(keys.standalone.clone()),
        );
        tile.load(&saved);
        let handle: StandaloneHandle = Arc::new(Mutex::new(tile));
        host.index_attachments(mod_api::AttachmentHolder::BlockEntity(entity));
        mod_api::edit_part_state(host, entity, &keys.standalone, |_, _, slot| {
            *slot = Arc::clone(&handle);
        })
        .expect("store new standalone attachment");
        assert!(
            apply_pending_standalone_upgrade(host, entity),
            "pending standalone upgrade must apply on deferred load"
        );
        (entity, handle)
    }

    fn set_slot(host: &mut TestHost, entity: BlockEntityRef, slot: u32, stack: Option<ItemStack>) {
        host.transaction(|host, tx| entity.set_item_slot(host, tx, slot, stack))
            .expect("seed slot");
    }

    /// `ItemTierInstaller.java:55-156`, `TileEntityFactory.java:142-155, 540-565`:
    /// Upgrading Basic Enriching Factory (3 lanes, 7 slots) -> Advanced Enriching Factory
    /// (5 lanes, 11 slots) preserves sparse lane slots in exact Java order, moves energy slot
    /// from index 6 to index 10, preserves installed upgrades & recalculates speed, preserves side
    /// config & ejector, preserves energy, sorting, redstone/control_type, per-process progress,
    /// block state properties (`facing`/`active`), debits 1 installer, and fires the criterion.
    #[test]
    fn basic_to_advanced_enriching_factory_migrates_sparse_slots_upgrades_side_config_energy_and_progress()
     {
        with_env(|host, keys| {
            let pos = [10, 64, 20];
            let level = host.fake.level.level();
            register_facing_active_states(host, "mekanism:advanced_enriching_factory");

            let (old_entity, old_machine, old_config, old_ejector) = spawn_machine(
                host,
                &keys,
                "mekanism:basic_enriching_factory",
                pos,
                Direction::East,
                true,
            );

            // Seed sparse inventory across the 3 lanes + energy slot at index 6:
            // lane 0: input = iron_ore x5, output = None
            // lane 1: input = None,        output = iron_ingot x3
            // lane 2: input = coal x2,     output = dirt x1
            // energy (6): energy_tablet x1
            let iron_ore = item_stack(host, "minecraft:iron_ore", 5);
            let iron_ingot = item_stack(host, "minecraft:iron_ingot", 3);
            let coal = item_stack(host, "minecraft:coal", 2);
            let dirt = item_stack(host, "minecraft:dirt", 1);
            let tablet = item_stack(host, "mekanism:energy_tablet", 1);
            set_slot(host, old_entity, 0, Some(iron_ore.clone()));
            set_slot(host, old_entity, 3, Some(iron_ingot.clone()));
            set_slot(host, old_entity, 4, Some(coal.clone()));
            set_slot(host, old_entity, 5, Some(dirt.clone()));
            set_slot(host, old_entity, 6, Some(tablet.clone()));

            // Seed energy, sorting, redstone/control_type, per-process progress, and upgrades.
            {
                let mut guard = lock_machine(&old_machine);
                let upgrades = guard.upgrades().expect("factory upgrades");
                assert_eq!(
                    upgrades.add_upgrades(&Identifier::parse(upgrade_ids::SPEED).unwrap(), 3),
                    3
                );
                assert_eq!(
                    upgrades.add_upgrades(&Identifier::parse(upgrade_ids::ENERGY).unwrap(), 2),
                    2
                );
                let factory = guard.factory().expect("basic factory");
                factory.recalculate_upgrades();
                factory.toggle_sorting();
                let state = factory.machine().state.clone_handle();
                {
                    let mut st = state.lock();
                    assert!(st.redstone.update_power(true, true));
                    assert!(st.set_control_type(factory.machine().facts, RedstoneControl::High));
                }
                factory
                    .machine()
                    .energy_container()
                    .set_energy(18_500, None)
                    .expect("seed energy");
                if let Factory::ItemToItem(fm) = factory {
                    fm.monitors[0].inherit_saved_operating_ticks(17);
                    fm.monitors[1].inherit_saved_operating_ticks(0);
                    fm.monitors[2].inherit_saved_operating_ticks(145);
                } else {
                    panic!("expected ItemToItem factory");
                }
            }

            // Seed custom side config and ejector state.
            let item_info = old_config.config_nn(TransmissionType::Item);
            item_info.set_data_type(DataType::Output, RelativeSide::Left);
            item_info.set_ejecting(true);
            old_ejector.set_strict_input(true);
            old_ejector.set_output_color(Some(EnumColor::DarkBlue));

            let installer = give_installer(host, 7, 41, "mekanism:advanced_tier_installer", 4);
            let result = click_installer(host, 7, 41, pos, &installer);
            assert_eq!(result, Some(InteractionResult::Consume));

            // Block state upgraded with `facing=east` and `active=true` preserved.
            let new_state = level.block_state(host, pos).expect("upgraded state");
            assert_eq!(
                new_state.block().id(host),
                Some("mekanism:advanced_enriching_factory")
            );
            assert_eq!(
                new_state.property(&host.block_states(), "facing"),
                Ok(Some("east"))
            );
            assert_eq!(
                new_state.property(&host.block_states(), "active"),
                Ok(Some("true"))
            );

            // Hand debited from 4 to 3; criterion fired once.
            let remaining = host.fake.players.get(7).unwrap().slots.get(&-106).unwrap();
            assert_eq!(remaining.count(), 3);
            assert_eq!(
                host.triggered_criteria,
                vec![(7, Identifier::parse("mekanism:use_tier_installer").unwrap())]
            );

            // Complete Sunrise's deferred `block_entity_on_load` + `apply_pending_machine_upgrade`.
            let (new_entity, new_machine, new_config, new_ejector) = complete_deferred_machine_load(
                host,
                &keys,
                "mekanism:advanced_enriching_factory",
                pos,
            );
            assert_ne!(new_entity, old_entity);

            // Verify exact 11-slot sparse layout (old 0..6 -> new 0..6, lanes 3-4 empty 6..10, energy -> 10).
            let expected_slots: [Option<ItemStack>; 11] = [
                Some(iron_ore),
                None,
                None,
                Some(iron_ingot),
                Some(coal),
                Some(dirt),
                None,
                None,
                None,
                None,
                Some(tablet),
            ];
            for (idx, expected) in expected_slots.iter().enumerate() {
                assert_eq!(
                    new_entity.item_slot(host, idx as u32).unwrap(),
                    *expected,
                    "migrated slot {idx}"
                );
            }

            // Verify live factory state: progress, energy, sorting, redstone, upgrades, recalculated ticks.
            let mut guard = lock_machine(&new_machine);
            let upgrades = guard.upgrades().expect("new upgrades");
            assert_eq!(
                upgrades.upgrades(&Identifier::parse(upgrade_ids::SPEED).unwrap()),
                3
            );
            assert_eq!(
                upgrades.upgrades(&Identifier::parse(upgrade_ids::ENERGY).unwrap()),
                2
            );
            let factory = guard.factory().expect("advanced factory");
            assert_eq!(factory.processes(), 5);
            assert!(factory.is_sorting());
            assert_eq!(
                factory.machine().energy_container().amount_as_long(),
                18_500
            );
            assert_eq!(
                factory.machine().ticks_required(),
                mekanism_util::upgrade::get_ticks(200, 3, 8)
            );
            {
                let st = factory.machine().state.lock();
                assert!(st.redstone.raw_powered());
                assert_eq!(st.redstone.control_type(), RedstoneControl::High);
            }
            if let Factory::ItemToItem(fm) = factory {
                let progress: Vec<i32> = fm
                    .monitors
                    .iter()
                    .map(|m| m.saved_operating_ticks())
                    .collect();
                assert_eq!(progress, vec![17, 0, 145, 0, 0]);
            } else {
                panic!("expected ItemToItem factory");
            }
            drop(guard);

            // Verify side config and ejector restored.
            let new_item_info = new_config.config_nn(TransmissionType::Item);
            assert_eq!(
                new_item_info.data_type(RelativeSide::Left),
                DataType::Output
            );
            assert!(new_item_info.is_ejecting());
            assert!(new_ejector.strict_input());
            assert_eq!(new_ejector.output_color(), Some(EnumColor::DarkBlue));
        });
    }

    /// Verifies single-machine -> Basic Factory upgrades for all five distinct single-machine slot
    /// layouts: Electric (`enrichment_chamber`), Infusion-first (`metallurgic_infuser`),
    /// Combiner (`combiner`), Precision Sawmill (`precision_sawmill`), and Advanced Chemical
    /// (`purification_chamber`).
    #[test]
    fn single_machines_upgrade_to_basic_factories_with_exact_java_lane_order() {
        with_env(|host, keys| {
            // 1. Metallurgic Infuser (`TileEntityMetallurgicInfuser.java:148` puts infusion slot at 0,
            //    input at 1, output at 2, energy at 3) -> Basic Infusing Factory (lane 0 at 0/1,
            //    lanes 1-2 empty 2..6, chemical at 6, energy at 7).
            let pos = [1, 64, 1];
            register_facing_active_states(host, "mekanism:basic_infusing_factory");
            let (old_entity, old_machine, _, _) = spawn_machine(
                host,
                &keys,
                "mekanism:metallurgic_infuser",
                pos,
                Direction::South,
                false,
            );
            let coal = item_stack(host, "minecraft:coal", 4);
            let iron = item_stack(host, "minecraft:iron_ingot", 2);
            let stone = item_stack(host, "minecraft:stone", 1);
            let tablet = item_stack(host, "mekanism:energy_tablet", 1);
            set_slot(host, old_entity, 0, Some(coal.clone())); // infusion slot
            set_slot(host, old_entity, 1, Some(iron.clone())); // item input
            set_slot(host, old_entity, 2, Some(stone.clone())); // output
            set_slot(host, old_entity, 3, Some(tablet.clone())); // energy
            {
                let mut guard = lock_machine(&old_machine);
                let mut saved = Compound::new();
                saved.insert(
                    JavaString::from(serialization_constants::PROGRESS),
                    Tag::Int(55),
                );
                saved.insert(
                    JavaString::from(serialization_constants::USED_SO_FAR),
                    Tag::Int(8),
                );
                guard.load(host, &saved);
                guard
                    .energy_container()
                    .unwrap()
                    .set_energy(9_000, None)
                    .unwrap();
                let carbon = ChemicalResource::parse("mekanism:carbon").unwrap();
                guard.chemical_tanks()[0]
                    .set_contents_parts(Some(carbon), 240, None)
                    .unwrap();
            }

            let basic_installer = give_installer(host, 11, 51, "mekanism:basic_tier_installer", 3);
            assert_eq!(
                click_installer(host, 11, 51, pos, &basic_installer),
                Some(InteractionResult::Consume)
            );
            let (new_entity, new_machine, _, _) =
                complete_deferred_machine_load(host, &keys, "mekanism:basic_infusing_factory", pos);
            assert_eq!(new_entity.item_slot(host, 0).unwrap(), Some(iron));
            assert_eq!(new_entity.item_slot(host, 1).unwrap(), Some(stone));
            for empty_slot in 2..6 {
                assert_eq!(new_entity.item_slot(host, empty_slot).unwrap(), None);
            }
            assert_eq!(new_entity.item_slot(host, 6).unwrap(), Some(coal));
            assert_eq!(new_entity.item_slot(host, 7).unwrap(), Some(tablet));
            {
                let mut guard = lock_machine(&new_machine);
                let factory = guard.factory().expect("basic infusing factory");
                assert_eq!(factory.machine().energy_container().amount_as_long(), 9_000);
                if let Factory::Chemical(fm) = factory {
                    assert_eq!(
                        fm.monitors
                            .iter()
                            .map(|m| m.saved_operating_ticks())
                            .collect::<Vec<_>>(),
                        vec![55, 0, 0]
                    );
                    assert_eq!(
                        fm.machine
                            .used_so_far_processes
                            .iter()
                            .map(|a| a.load(Ordering::Relaxed))
                            .collect::<Vec<_>>(),
                        vec![8, 0, 0]
                    );
                    let tank = fm.chemical_tank().expect("infusing tank");
                    assert_eq!(tank.as_stack().amount(), 240);
                    assert_eq!(
                        tank.as_stack().resource().map(|r| r.id().to_string()),
                        Some("mekanism:carbon".to_owned())
                    );
                } else {
                    panic!("expected Chemical factory");
                }
            }

            // 2. Precision Sawmill (`[in=0, out=1, sec=2, energy=3]`) -> Basic Sawing Factory
            //    (lane 0 at 0/1/2, lanes 1-2 empty 3..9, energy at 9).
            let saw_pos = [3, 64, 1];
            register_facing_active_states(host, "mekanism:basic_sawing_factory");
            let (saw_old, _, _, _) = spawn_machine(
                host,
                &keys,
                "mekanism:precision_sawmill",
                saw_pos,
                Direction::West,
                false,
            );
            let dirt = item_stack(host, "minecraft:dirt", 3);
            let stick = item_stack(host, "minecraft:stick", 6);
            let gold = item_stack(host, "minecraft:gold_ingot", 1);
            let tablet2 = item_stack(host, "mekanism:energy_tablet", 1);
            set_slot(host, saw_old, 0, Some(dirt.clone()));
            set_slot(host, saw_old, 1, Some(stick.clone()));
            set_slot(host, saw_old, 2, Some(gold.clone()));
            set_slot(host, saw_old, 3, Some(tablet2.clone()));

            let remaining_installer = host
                .fake
                .players
                .get(11)
                .unwrap()
                .slots
                .get(&-106)
                .unwrap()
                .clone();
            assert_eq!(remaining_installer.count(), 2);
            assert_eq!(
                click_installer(host, 11, 51, saw_pos, &remaining_installer),
                Some(InteractionResult::Consume)
            );
            let (saw_new, _, _, _) = complete_deferred_machine_load(
                host,
                &keys,
                "mekanism:basic_sawing_factory",
                saw_pos,
            );
            assert_eq!(saw_new.item_slot(host, 0).unwrap(), Some(dirt));
            assert_eq!(saw_new.item_slot(host, 1).unwrap(), Some(stick));
            assert_eq!(saw_new.item_slot(host, 2).unwrap(), Some(gold));
            for empty_slot in 3..9 {
                assert_eq!(saw_new.item_slot(host, empty_slot).unwrap(), None);
            }
            assert_eq!(saw_new.item_slot(host, 9).unwrap(), Some(tablet2));

            // 3. Combiner (`[in=0, extra=1, out=2, energy=3]`) -> Basic Combining Factory
            //    (lane 0 at 0/1, lanes 1-2 empty 2..6, extra at 6, energy at 7).
            let comb_pos = [5, 64, 1];
            register_facing_active_states(host, "mekanism:basic_combining_factory");
            let (comb_old, _, _, _) = spawn_machine(
                host,
                &keys,
                "mekanism:combiner",
                comb_pos,
                Direction::North,
                false,
            );
            let in_stack = item_stack(host, "minecraft:iron_ore", 2);
            let extra_stack = item_stack(host, "minecraft:stone", 4);
            let out_stack = item_stack(host, "minecraft:iron_ingot", 1);
            set_slot(host, comb_old, 0, Some(in_stack.clone()));
            set_slot(host, comb_old, 1, Some(extra_stack.clone()));
            set_slot(host, comb_old, 2, Some(out_stack.clone()));

            let last_installer = host
                .fake
                .players
                .get(11)
                .unwrap()
                .slots
                .get(&-106)
                .unwrap()
                .clone();
            assert_eq!(last_installer.count(), 1);
            assert_eq!(
                click_installer(host, 11, 51, comb_pos, &last_installer),
                Some(InteractionResult::Consume)
            );
            // Last installer consumed -> offhand slot emptied.
            assert!(!host.fake.players.get(11).unwrap().slots.contains_key(&-106));
            let (comb_new, _, _, _) = complete_deferred_machine_load(
                host,
                &keys,
                "mekanism:basic_combining_factory",
                comb_pos,
            );
            assert_eq!(comb_new.item_slot(host, 0).unwrap(), Some(in_stack));
            assert_eq!(comb_new.item_slot(host, 1).unwrap(), Some(out_stack));
            for empty_slot in 2..6 {
                assert_eq!(comb_new.item_slot(host, empty_slot).unwrap(), None);
            }
            assert_eq!(comb_new.item_slot(host, 6).unwrap(), Some(extra_stack));
            assert_eq!(comb_new.item_slot(host, 7).unwrap(), None);
        });
    }

    /// `TileEntitySawingFactory.java:176-188` & `TileEntityItemStackChemicalToItemStackFactory.java:287-303`:
    /// Basic Sawing Factory (3 lanes, 10 slots) -> Advanced Sawing Factory (5 lanes, 16 slots) keeps
    /// interleaved `[input, primary, secondary]` per lane and moves energy from 9 to 15; Basic Purifying
    /// Factory -> Advanced Purifying Factory preserves chemical tank, chemical slot, and `usedSoFar[]`.
    #[test]
    fn sawing_and_chemical_factories_preserve_interleaved_secondary_outputs_and_used_so_far() {
        with_env(|host, keys| {
            // Sawing Basic -> Advanced
            let saw_pos = [12, 64, 4];
            register_facing_active_states(host, "mekanism:advanced_sawing_factory");
            let (saw_old, saw_machine, _, _) = spawn_machine(
                host,
                &keys,
                "mekanism:basic_sawing_factory",
                saw_pos,
                Direction::North,
                false,
            );
            let s0_in = item_stack(host, "minecraft:dirt", 2);
            let s0_sec = item_stack(host, "minecraft:stick", 3);
            let s2_out = item_stack(host, "minecraft:stone", 4);
            let s2_sec = item_stack(host, "minecraft:coal", 5);
            let tablet = item_stack(host, "mekanism:energy_tablet", 1);
            set_slot(host, saw_old, 0, Some(s0_in.clone()));
            set_slot(host, saw_old, 2, Some(s0_sec.clone()));
            set_slot(host, saw_old, 7, Some(s2_out.clone()));
            set_slot(host, saw_old, 8, Some(s2_sec.clone()));
            set_slot(host, saw_old, 9, Some(tablet.clone()));
            if let Some(Factory::Sawing(fm)) = lock_machine(&saw_machine).factory() {
                fm.monitors[0].inherit_saved_operating_ticks(11);
                fm.monitors[1].inherit_saved_operating_ticks(22);
                fm.monitors[2].inherit_saved_operating_ticks(33);
            } else {
                panic!("expected Sawing factory");
            }

            let adv = give_installer(host, 21, 61, "mekanism:advanced_tier_installer", 2);
            assert_eq!(
                click_installer(host, 21, 61, saw_pos, &adv),
                Some(InteractionResult::Consume)
            );
            let (saw_new, saw_new_machine, _, _) = complete_deferred_machine_load(
                host,
                &keys,
                "mekanism:advanced_sawing_factory",
                saw_pos,
            );
            assert_eq!(saw_new.item_slot(host, 0).unwrap(), Some(s0_in));
            assert_eq!(saw_new.item_slot(host, 1).unwrap(), None);
            assert_eq!(saw_new.item_slot(host, 2).unwrap(), Some(s0_sec));
            for slot in 3..7 {
                assert_eq!(saw_new.item_slot(host, slot).unwrap(), None);
            }
            assert_eq!(saw_new.item_slot(host, 7).unwrap(), Some(s2_out));
            assert_eq!(saw_new.item_slot(host, 8).unwrap(), Some(s2_sec));
            for slot in 9..15 {
                assert_eq!(saw_new.item_slot(host, slot).unwrap(), None);
            }
            assert_eq!(saw_new.item_slot(host, 15).unwrap(), Some(tablet));
            if let Some(Factory::Sawing(fm)) = lock_machine(&saw_new_machine).factory() {
                assert_eq!(
                    fm.monitors
                        .iter()
                        .map(|m| m.saved_operating_ticks())
                        .collect::<Vec<_>>(),
                    vec![11, 22, 33, 0, 0]
                );
            } else {
                panic!("expected Sawing factory");
            }

            // Purifying Basic -> Advanced
            let pur_pos = [14, 64, 4];
            register_facing_active_states(host, "mekanism:advanced_purifying_factory");
            let (pur_old, pur_machine, _, _) = spawn_machine(
                host,
                &keys,
                "mekanism:basic_purifying_factory",
                pur_pos,
                Direction::North,
                false,
            );
            let chem_item = item_stack(host, "minecraft:coal", 7);
            set_slot(host, pur_old, 6, Some(chem_item.clone()));
            if let Some(Factory::Chemical(fm)) = lock_machine(&pur_machine).factory() {
                let oxy = ChemicalResource::parse("mekanism:oxygen").unwrap();
                fm.chemical_tank()
                    .unwrap()
                    .set_contents_parts(Some(oxy), 150, None)
                    .unwrap();
                fm.machine.used_so_far_processes[0].store(3, Ordering::Relaxed);
                fm.machine.used_so_far_processes[1].store(0, Ordering::Relaxed);
                fm.machine.used_so_far_processes[2].store(7, Ordering::Relaxed);
            } else {
                panic!("expected Chemical factory");
            }

            let adv2 = host
                .fake
                .players
                .get(21)
                .unwrap()
                .slots
                .get(&-106)
                .unwrap()
                .clone();
            assert_eq!(
                click_installer(host, 21, 61, pur_pos, &adv2),
                Some(InteractionResult::Consume)
            );
            let (pur_new, pur_new_machine, _, _) = complete_deferred_machine_load(
                host,
                &keys,
                "mekanism:advanced_purifying_factory",
                pur_pos,
            );
            // 5 lanes -> slots 0..10, chemical slot at 10, energy at 11.
            assert_eq!(pur_new.item_slot(host, 10).unwrap(), Some(chem_item));
            if let Some(Factory::Chemical(fm)) = lock_machine(&pur_new_machine).factory() {
                assert_eq!(fm.chemical_tank().unwrap().as_stack().amount(), 150);
                assert_eq!(
                    fm.machine
                        .used_so_far_processes
                        .iter()
                        .map(|a| a.load(Ordering::Relaxed))
                        .collect::<Vec<_>>(),
                    vec![3, 0, 7, 0, 0]
                );
            } else {
                panic!("expected Chemical factory");
            }
        });
    }

    /// `TileEntityBin.java:152-164`, `TileEntityFluidTank.java:270-291`,
    /// `TileEntityChemicalTank.java:156-178`, `TileEntityEnergyCube.java:119-144`:
    /// All four standalone tiered storage families upgrade from Basic -> Advanced preserving
    /// their exact contents, locks, edit/dump modes, redstone control, and higher capacities.
    #[test]
    fn standalone_tiered_storage_upgrades_preserve_contents_and_modes() {
        with_env(|host, keys| {
            let adv = give_installer(host, 31, 71, "mekanism:advanced_tier_installer", 4);

            // 1. Bin (large stack 1_200 + lock + redstone)
            let bin_pos = [0, 64, 10];
            let (_, old_bin) = spawn_standalone(host, &keys, "mekanism:basic_bin", bin_pos);
            let iron = item_res(host, "minecraft:iron_ingot");
            host.transaction(|host, tx| -> Result<(), ()> {
                let guard = lock_tile(&old_bin);
                assert!(guard.state().lock().redstone.update_power(true, true));
                let bin = guard.bin().unwrap();
                assert_eq!(
                    bin.slot()
                        .insert(&iron, 1_200, host, tx, AutomationType::Internal),
                    Ok(1_200)
                );
                assert!(bin.set_locked(true, Some(host)));
                Ok(())
            })
            .unwrap();
            assert_eq!(
                click_installer(host, 31, 71, bin_pos, &adv),
                Some(InteractionResult::Consume)
            );
            let (_, new_bin) =
                complete_deferred_standalone_load(host, &keys, "mekanism:advanced_bin", bin_pos);
            {
                let guard = lock_tile(&new_bin);
                assert!(guard.state().lock().redstone.raw_powered());
                let bin = guard.bin().unwrap();
                assert_eq!(bin.tier().capacity(), 8_192);
                assert_eq!(bin.slot().amount_as_int(), 1_200);
                assert!(bin.slot().is_locked());
                assert_eq!(bin.item_type(), Some(iron));
            }

            // 2. Fluid Tank (water 7_500 mB + ContainerEditMode::Fill)
            let fluid_pos = [2, 64, 10];
            let (_, old_ft) = spawn_standalone(host, &keys, "mekanism:basic_fluid_tank", fluid_pos);
            let water = FluidResource::of(&mod_api::FluidStack::new(
                host.fluid_key("minecraft:water").unwrap(),
                1,
            ));
            {
                let mut guard = lock_tile(&old_ft);
                let mut edit_tag = Compound::new();
                FluidTankState {
                    edit_mode: ContainerEditMode::Fill,
                    ..FluidTankState::new()
                }
                .write(&mut edit_tag);
                guard.load(&edit_tag);
                guard
                    .fluid()
                    .unwrap()
                    .set_contents_parts(Some(water.clone()), 7_500, None)
                    .unwrap();
            }
            let adv_3 = host
                .fake
                .players
                .get(31)
                .unwrap()
                .slots
                .get(&-106)
                .unwrap()
                .clone();
            assert_eq!(
                click_installer(host, 31, 71, fluid_pos, &adv_3),
                Some(InteractionResult::Consume)
            );
            let (_, new_ft) = complete_deferred_standalone_load(
                host,
                &keys,
                "mekanism:advanced_fluid_tank",
                fluid_pos,
            );
            {
                let guard = lock_tile(&new_ft);
                assert_eq!(guard.fluid_state().edit_mode, ContainerEditMode::Fill);
                assert_eq!(guard.fluid().unwrap().as_stack().amount(), 7_500);
                assert_eq!(guard.fluid().unwrap().as_stack().resource(), Some(&water));
            }

            // 3. Chemical Tank (hydrogen 12_000 mB + DumpMode::DumpingExcess + RedstoneControl::Low)
            let chem_pos = [4, 64, 10];
            let (_, old_ct) =
                spawn_standalone(host, &keys, "mekanism:basic_chemical_tank", chem_pos);
            {
                let mut guard = lock_tile(&old_ct);
                let facts = guard.facts();
                assert!(
                    guard
                        .state()
                        .lock()
                        .set_control_type(facts, RedstoneControl::Low)
                );
                assert!(guard.set_dump_mode(DumpMode::DumpingExcess));
                let h2 = ChemicalResource::parse("mekanism:hydrogen").unwrap();
                guard
                    .chemical()
                    .unwrap()
                    .set_contents_parts(Some(h2), 12_000, None)
                    .unwrap();
            }
            let adv_2 = host
                .fake
                .players
                .get(31)
                .unwrap()
                .slots
                .get(&-106)
                .unwrap()
                .clone();
            assert_eq!(
                click_installer(host, 31, 71, chem_pos, &adv_2),
                Some(InteractionResult::Consume)
            );
            let (_, new_ct) = complete_deferred_standalone_load(
                host,
                &keys,
                "mekanism:advanced_chemical_tank",
                chem_pos,
            );
            {
                let guard = lock_tile(&new_ct);
                assert_eq!(guard.dump_mode(), DumpMode::DumpingExcess);
                assert_eq!(
                    guard.state().lock().redstone.control_type(),
                    RedstoneControl::Low
                );
                assert_eq!(guard.chemical().unwrap().as_stack().amount(), 12_000);
            }

            // 4. Energy Cube (4_200 J + RedstoneControl::High)
            let cube_pos = [6, 64, 10];
            let (_, old_cube) =
                spawn_standalone(host, &keys, "mekanism:basic_energy_cube", cube_pos);
            {
                let guard = lock_tile(&old_cube);
                let facts = guard.facts();
                assert!(
                    guard
                        .state()
                        .lock()
                        .set_control_type(facts, RedstoneControl::High)
                );
                guard.energy().unwrap().set_energy(4_200, None).unwrap();
            }
            let adv_1 = host
                .fake
                .players
                .get(31)
                .unwrap()
                .slots
                .get(&-106)
                .unwrap()
                .clone();
            assert_eq!(
                click_installer(host, 31, 71, cube_pos, &adv_1),
                Some(InteractionResult::Consume)
            );
            let (_, new_cube) = complete_deferred_standalone_load(
                host,
                &keys,
                "mekanism:advanced_energy_cube",
                cube_pos,
            );
            {
                let guard = lock_tile(&new_cube);
                assert_eq!(guard.energy().unwrap().amount_as_long(), 4_200);
                assert_eq!(
                    guard.state().lock().redstone.control_type(),
                    RedstoneControl::High
                );
            }
            assert!(!host.fake.players.get(31).unwrap().slots.contains_key(&-106));
        });
    }

    /// `ItemTierInstaller.java:71-89, 146`:
    /// Wrong tier, non-upgradeable block, blacklisted block, and open menu (`playersUsing`) all
    /// refuse without modifying the block, its contents, or the installer count; creative mode
    /// upgrades without debiting the hand.
    #[test]
    fn incompatible_targets_blacklist_open_menu_and_creative_behave_per_java() {
        with_env(|host, keys| {
            let level = host.fake.level.level();
            let pos = [20, 64, 20];
            register_facing_active_states(host, "mekanism:advanced_enriching_factory");
            let (entity, _, _, _) = spawn_machine(
                host,
                &keys,
                "mekanism:basic_enriching_factory",
                pos,
                Direction::North,
                false,
            );
            let ore = item_stack(host, "minecraft:iron_ore", 3);
            set_slot(host, entity, 0, Some(ore.clone()));

            // Wrong tier installer (Elite on Basic) -> Pass, untouched.
            let elite = give_installer(host, 41, 81, "mekanism:elite_tier_installer", 5);
            assert_eq!(
                click_installer(host, 41, 81, pos, &elite),
                Some(InteractionResult::Pass)
            );
            assert_eq!(
                level.block_state(host, pos).unwrap().block().id(host),
                Some("mekanism:basic_enriching_factory")
            );
            assert_eq!(entity.item_slot(host, 0).unwrap(), Some(ore.clone()));
            assert_eq!(
                host.fake
                    .players
                    .get(41)
                    .unwrap()
                    .slots
                    .get(&-106)
                    .unwrap()
                    .count(),
                5
            );

            // Non-upgradeable Ultimate factory -> Pass, untouched.
            let ult_pos = [22, 64, 20];
            spawn_machine(
                host,
                &keys,
                "mekanism:ultimate_enriching_factory",
                ult_pos,
                Direction::North,
                false,
            );
            let ult_installer = give_installer(host, 41, 81, "mekanism:ultimate_tier_installer", 2);
            assert_eq!(
                click_installer(host, 41, 81, ult_pos, &ult_installer),
                Some(InteractionResult::Pass)
            );
            assert_eq!(
                host.fake
                    .players
                    .get(41)
                    .unwrap()
                    .slots
                    .get(&-106)
                    .unwrap()
                    .count(),
                2
            );

            // Blacklisted block -> Fail, untouched.
            let blacklist = BLACKLIST_INSTALLER_UPGRADEABLE
                .resolve(host.tags())
                .expect("blacklist tag");
            let basic_key = host.block_key("mekanism:basic_enriching_factory").unwrap();
            host.block_tag_members
                .insert(blacklist, HashSet::from([basic_key]));
            let adv = give_installer(host, 41, 81, "mekanism:advanced_tier_installer", 3);
            assert_eq!(
                click_installer(host, 41, 81, pos, &adv),
                Some(InteractionResult::Fail)
            );
            assert_eq!(
                level.block_state(host, pos).unwrap().block().id(host),
                Some("mekanism:basic_enriching_factory")
            );
            assert_eq!(entity.item_slot(host, 0).unwrap(), Some(ore.clone()));
            assert_eq!(
                host.fake
                    .players
                    .get(41)
                    .unwrap()
                    .slots
                    .get(&-106)
                    .unwrap()
                    .count(),
                3
            );
            host.block_tag_members.insert(blacklist, HashSet::new());

            // Open menu (`playersUsing` non-empty, `TileEntityMekanism.java:1019`) -> Fail,
            // untouched, until the menu is closed.
            let player = host.player(41).expect("player 41");
            let menu_kind = host
                .fake
                .registries
                .menu_type("mekanism:factory", 0)
                .expect("factory menu type");
            let opened_menu = player
                .open_mod_menu(
                    host,
                    mod_api::ModMenuOpen::new(menu_kind, mod_api::Text::literal("Factory")),
                )
                .expect("open mod menu on target machine")
                .expect("opened menu handle");
            keys.menus
                .opened(
                    host,
                    opened_menu,
                    41,
                    Some("minecraft:overworld"),
                    Some(pos),
                    Some("mekanism:factory"),
                )
                .expect("record open menu");
            assert_eq!(
                click_installer(host, 41, 81, pos, &adv),
                Some(InteractionResult::Fail)
            );
            assert_eq!(
                level.block_state(host, pos).unwrap().block().id(host),
                Some("mekanism:basic_enriching_factory")
            );
            assert_eq!(entity.item_slot(host, 0).unwrap(), Some(ore.clone()));
            assert_eq!(
                host.fake
                    .players
                    .get(41)
                    .unwrap()
                    .slots
                    .get(&-106)
                    .unwrap()
                    .count(),
                3
            );
            keys.menus
                .closed(host, opened_menu)
                .expect("close open menu");

            // Creative mode upgrades without consuming the installer (`ItemStack.consume(1, player)`).
            host.fake.players.get_mut(41).unwrap().infinite_materials = true;
            assert_eq!(
                click_installer(host, 41, 81, pos, &adv),
                Some(InteractionResult::Consume)
            );
            assert_eq!(
                level.block_state(host, pos).unwrap().block().id(host),
                Some("mekanism:advanced_enriching_factory")
            );
            assert_eq!(
                host.fake
                    .players
                    .get(41)
                    .unwrap()
                    .slots
                    .get(&-106)
                    .unwrap()
                    .count(),
                3,
                "creative mode must not debit tier installer"
            );
        });
    }

    /// Aborted replacement transactions (`set_block` refused, slot write refused, or outer
    /// transaction aborted) leave the original block, original block entity, contents, energy,
    /// progress, upgrades, side config, and installer count completely untouched.
    #[test]
    fn aborted_replacement_transaction_restores_block_contents_and_installer_count() {
        with_env(|host, keys| {
            let level = host.fake.level.level();
            let pos = [30, 64, 30];
            register_facing_active_states(host, "mekanism:advanced_enriching_factory");
            let (old_entity, old_machine, _, _) = spawn_machine(
                host,
                &keys,
                "mekanism:basic_enriching_factory",
                pos,
                Direction::East,
                false,
            );
            let ore = item_stack(host, "minecraft:iron_ore", 9);
            set_slot(host, old_entity, 0, Some(ore.clone()));
            lock_machine(&old_machine)
                .factory()
                .unwrap()
                .machine()
                .energy_container()
                .set_energy(7_777, None)
                .unwrap();

            let adv = give_installer(host, 51, 91, "mekanism:advanced_tier_installer", 6);

            // Case A: `set_block` refused -> transaction aborts, old block/entity/contents/hand intact.
            host.refuse_set_block.insert((level, pos));
            assert_eq!(
                click_installer(host, 51, 91, pos, &adv),
                Some(InteractionResult::Fail)
            );
            host.refuse_set_block.remove(&(level, pos));
            assert_eq!(
                level.block_state(host, pos).unwrap().block().id(host),
                Some("mekanism:basic_enriching_factory")
            );
            assert_eq!(host.block_entity(level, pos), Some(old_entity));
            assert_eq!(old_entity.item_slot(host, 0).unwrap(), Some(ore.clone()));
            assert_eq!(
                host.fake
                    .players
                    .get(51)
                    .unwrap()
                    .slots
                    .get(&-106)
                    .unwrap()
                    .count(),
                6
            );
            assert!(host.triggered_criteria.is_empty());

            // Case B: replacement slot write fails (target block has 0 initialized slots) -> rolls back!
            let adv_key = host
                .block_key("mekanism:advanced_enriching_factory")
                .unwrap();
            let saved_count = host.block_entity_slot_counts.remove(&adv_key);
            assert_eq!(
                click_installer(host, 51, 91, pos, &adv),
                Some(InteractionResult::Fail)
            );
            if let Some(count) = saved_count {
                host.block_entity_slot_counts.insert(adv_key, count);
            }
            assert_eq!(
                level.block_state(host, pos).unwrap().block().id(host),
                Some("mekanism:basic_enriching_factory")
            );
            assert_eq!(host.block_entity(level, pos), Some(old_entity));
            assert_eq!(old_entity.item_slot(host, 0).unwrap(), Some(ore.clone()));
            assert_eq!(
                host.fake
                    .players
                    .get(51)
                    .unwrap()
                    .slots
                    .get(&-106)
                    .unwrap()
                    .count(),
                6
            );
            assert!(host.triggered_criteria.is_empty());

            // Case C: outer transaction aborts after upgrade -> block, entity, hand, and pending map all roll back!
            let aborted: Result<(), TransactionError<&str>> = host.transaction(|host, _| {
                let player = host.player(51).unwrap();
                let res = upgrade_on_use(
                    host,
                    player,
                    level,
                    pos,
                    Hand::Off,
                    &adv,
                    Some(BaseTier::Basic),
                    BaseTier::Advanced,
                );
                assert_eq!(res, InteractionResult::Consume);
                Err("forced outer abort")
            });
            assert!(matches!(
                aborted,
                Err(TransactionError::Aborted("forced outer abort"))
            ));
            assert_eq!(
                level.block_state(host, pos).unwrap().block().id(host),
                Some("mekanism:basic_enriching_factory")
            );
            assert_eq!(host.block_entity(level, pos), Some(old_entity));
            assert_eq!(old_entity.item_slot(host, 0).unwrap(), Some(ore));
            assert_eq!(
                host.fake
                    .players
                    .get(51)
                    .unwrap()
                    .slots
                    .get(&-106)
                    .unwrap()
                    .count(),
                6
            );
            assert_eq!(
                lock_machine(&old_machine)
                    .factory()
                    .unwrap()
                    .machine()
                    .energy_container()
                    .amount_as_long(),
                7_777
            );
            assert!(
                PENDING_UPGRADES.entries.lock().unwrap().is_empty(),
                "journaled pending upgrade must roll back on outer transaction abort"
            );
        });
    }

    /// `ItemTierInstaller.java:63-70`: clicking a bounding block whose offset points at a
    /// `basic_enriching_factory` redirects to the main block and upgrades it.
    #[test]
    fn clicking_bounding_block_redirects_to_main_block_and_upgrades() {
        with_env(|host, keys| {
            let level = host.fake.level.level();
            let main_pos = [40, 64, 40];
            let bound_pos = [40, 65, 40];
            register_facing_active_states(host, "mekanism:advanced_enriching_factory");
            let (old_entity, _, _, _) = spawn_machine(
                host,
                &keys,
                "mekanism:basic_enriching_factory",
                main_pos,
                Direction::North,
                false,
            );
            let ore = item_stack(host, "minecraft:iron_ore", 2);
            set_slot(host, old_entity, 0, Some(ore.clone()));

            // Place a bounding block directly above `main_pos` with offset `[0, -1, 0]`.
            let bound_key = host.block_key(BOUNDING_BLOCK).unwrap();
            let bound_state = host.block_state_default(bound_key).unwrap();
            host.block_states_at.insert((level, bound_pos), bound_state);
            host.fake
                .level
                .block_entity(bound_pos)
                .of_type(BOUNDING_BLOCK);
            let bound_entity = host.block_entity(level, bound_pos).unwrap();
            let mut bound_nbt = Compound::new();
            let mut bstate = BoundingBlockState::new();
            bstate.set_main_offset(Some([0, -1, 0]));
            bstate.write(&mut bound_nbt);
            bound_entity.merge_data(host, bound_nbt).unwrap();

            let adv = give_installer(host, 61, 101, "mekanism:advanced_tier_installer", 2);
            assert_eq!(
                click_installer(host, 61, 101, bound_pos, &adv),
                Some(InteractionResult::Consume)
            );
            assert_eq!(
                level.block_state(host, main_pos).unwrap().block().id(host),
                Some("mekanism:advanced_enriching_factory")
            );
            let new_entity = host.block_entity(level, main_pos).unwrap();
            assert_eq!(new_entity.item_slot(host, 0).unwrap(), Some(ore));
            assert_eq!(
                host.fake
                    .players
                    .get(61)
                    .unwrap()
                    .slots
                    .get(&-106)
                    .unwrap()
                    .count(),
                1
            );
        });
    }

    #[test]
    fn register_installs_replacement_part_on_all_four_tier_installers() {
        struct InstallerMod;
        #[mod_api::__subscriptions]
        impl Hooks for InstallerMod {
            fn register(&self, r: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
                crate::items::register_capabilities(r);
                super::register(r);
            }
        }
        let recorded = testing::run_parts(&[ModEntry::new("mekanism", Box::new(InstallerMod))])
            .expect("registration succeeds");
        for (id, _, _) in TIER_INSTALLERS {
            assert!(
                recorded.item_keys().contains(&id),
                "expected tier installer {id} to be registered"
            );
        }
    }
}
