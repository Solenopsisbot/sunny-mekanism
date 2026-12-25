// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Personal storage blocks (`mekanism:personal_barrel`, `mekanism:personal_chest`), held item
//! menus (`mekanism:personal_storage_item`), block menus (`mekanism:personal_storage_block`),
//! security, automation gating, and carried loot (package P51).
//!
//! | Upstream | Here |
//! |---|---|
//! | `TileEntityPersonalStorage`, `TileEntityPersonalBarrel`, `TileEntityPersonalChest` | [`PersonalStoragePart`], [`PersonalStorageResident`], [`PersonalStorageBlockItems`] |
//! | `BlockPersonalStorage.setPlacedBy` (`BlockPersonalStorage.java:34-43`) | [`PersonalStorageItemPart::on_block_placed_by`] |
//! | `ItemBlockPersonalStorage` (`ItemBlockPersonalStorage.java:46-111`) | [`PersonalStorageItemPart`], [`ItemSecurityObject`], [`open_held_storage`] |
//! | `PersonalStorageItemContainer` (`PersonalStorageItemContainer.java:23-87`) | [`PersonalStorageItemMenuPart`] |
//! | `PersonalStorageContentsLootFunction` (`PersonalStorageContentsLootFunction.java:43-69`) | [`PersonalLootSink`] wired into `mekanism_items::loot` |

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Weak};

use crate::ReportError as _;
use mekanism_api::AutomationType;
use mekanism_api::lang::MekanismLang;
use mekanism_api::security::{
    BLOCK_OWNER, BLOCK_SECURITY, BlockSecurityUtils as _, ITEM_OWNER, ITEM_SECURITY, OwnerObject,
    SecurityMode, SecurityObject, SecurityUtils as _,
};
use mekanism_api::serialization_constants::{COMPONENT_FREQUENCY, COMPONENT_SECURITY};
use mekanism_api::text::{EnumColor, LangEntry};
use mekanism_blocks::TileBehaviour;
use mekanism_blocks::content::blocktype::{BlockType, parts};
use mekanism_components::nbt_codec::encode_uuid_tag;
use mekanism_components::registry::descriptors::{OWNER, PERSONAL_STORAGE_ID, SECURITY};
use mekanism_inventory::personal_storage::{
    PERSONAL_STORAGE_SLOTS, PersonalStorageError, PersonalStorageItemHandler, lock_manager,
};
use mekanism_items::loot::{PersonalStorageLootSink, install_loot_sink};
use mekanism_items::parts::clicked_hand;
use mekanism_menus::container_type::{ContainerTarget, ids as menu_ids};
use mekanism_menus::item::{OFFHAND_SLOT, personal_storage_allows_swap};
use mekanism_registration::{BlockEntityRegister, menu::menu_key};
use mekanism_security::frequency::identity::{from_security_mode_name, to_security_mode_name};
use mekanism_security::security::{BlockSecurityUtils, ItemSecurityUtils, SecurityUtils};
use mekanism_standalone::part::StandalonePart;
use mekanism_standalone::personal_storage::{
    ChestLid, EVENT_SET_OPEN_COUNT, OpenersCounter, PersonalStorageKind, blocked_from_above,
    can_interact, should_validate_access,
};
use mekanism_tile::component::security::PlacedSecurity;
use mekanism_tile::component::{ComponentHost, TileComponent};
use mekanism_util::item_access::{exchange_all, player_hand_access};
use mod_api::{
    AttachmentDescriptor, AttachmentKey, BlockEntityOnLoadEvent, BlockEntityPart,
    BlockEntityPartState, BlockEntityRef, BlockEntitySaveAdditionalEvent, BlockEntitySideScope,
    BlockEntityTickEvent, BlockPos, BlockUpdateFlags, CanPlaceItemEvent,
    CanTakeItemThroughFaceEvent, CloneItemStackEvent, Component, ComponentId, Compound, Direction,
    Flow, Hand, Host, HostSide, HostTransaction, ITEM_ITEMS, ITEMS, InteractionResult,
    ItemDestroyedEvent, ItemPart, ItemPlace, ItemResource, ItemStack, JavaString, LevelHost,
    LevelRandomHost, LevelRef, MenuClickedEvent, MenuContainer, MenuPart, MenuRef, MenuSlotBacking,
    MenuSlotPlace, MenuSlotRulesEvent, MenuStillValidEvent, ModContainer, ModMenuOpen,
    OnBlockPlacedByEvent, OnChunkUnloadedEvent, Overanswered, PlayerContainerCloseEvent,
    PlayerContainerOpenEvent, PlayerRef, PreRemoveSideEffectsEvent, Registrar, ResourceHandler,
    ServerHost, SetRemovedEvent, SnapshotJournal, SoundSource, StatType, Tag, Text,
    TransactionContext, TransactionError, UseItemEvent, UseOnEvent,
};

/// Block menu type id (`MekanismContainerTypes.PERSONAL_STORAGE_BLOCK`, `:164`).
pub const PERSONAL_STORAGE_BLOCK_MENU: &str = "mekanism:personal_storage_block";

/// Item menu type id (`MekanismContainerTypes.PERSONAL_STORAGE_ITEM`, `:162`).
pub const PERSONAL_STORAGE_ITEM_MENU: &str = menu_ids::PERSONAL_STORAGE_ITEM;

/// Block/item ids of the two personal storage variants (`MekanismBlocks.java:441-442`).
pub const PERSONAL_STORAGE_IDS: [&str; 2] = ["mekanism:personal_barrel", "mekanism:personal_chest"];

/// `PersonalStorageItemContainer`: player main inventory (`9..36`) starts at menu slot `54`,
/// hotbar (`0..9`) starts at menu slot `54 + 27 = 81`.
const MENU_HOTBAR_START: usize = PERSONAL_STORAGE_SLOTS + 27;

// ============================================================================================
// UUID generation + loot sink bridge
// ============================================================================================

fn next_storage_uuid() -> Result<u128, PersonalStorageError> {
    mekanism_qio::global_lookup::random_uuid()
        .map_err(|error| PersonalStorageError::UuidGeneration(error.to_string()))
}

struct PersonalLootSink;

impl PersonalStorageLootSink for PersonalLootSink {
    fn next_storage_id(&self) -> Result<u128, String> {
        next_storage_uuid().map_err(|error| error.to_string())
    }

    fn store_slots(
        &self,
        owner: u128,
        storage_id: u128,
        slots: Vec<(usize, Compound)>,
    ) -> Result<(), String> {
        lock_manager().stage_loot_slots(owner, storage_id, slots);
        Ok(())
    }
}

// ============================================================================================
// Per-block resident state & security capability
// ============================================================================================

struct PersonalHost {
    security: Weak<PlacedSecurity>,
    dirty: Arc<AtomicBool>,
    pending_recheck: Arc<AtomicBool>,
}

impl ComponentHost for PersonalHost {
    fn facing(&self) -> Direction {
        Direction::North
    }

    fn owner(&self) -> Option<u128> {
        self.security.upgrade()?.component.owner_uuid()
    }

    fn mark_for_save(&self) {
        self.dirty.store(true, Ordering::Release);
    }

    fn on_security_changed(&self, old: SecurityMode, new: SecurityMode) {
        self.dirty.store(true, Ordering::Release);
        if should_validate_access(old, new) {
            self.pending_recheck.store(true, Ordering::Release);
        }
    }
}

/// Security capability object exposed as both `BLOCK_OWNER` and `BLOCK_SECURITY` on a placed
/// personal barrel or personal chest (`TileEntityPersonalStorage`).
#[derive(Clone)]
pub struct PersonalBlockSecurity {
    security: Arc<PlacedSecurity>,
    dirty: Arc<AtomicBool>,
    pending_recheck: Arc<AtomicBool>,
    level: LevelRef,
    pos: [i32; 3],
    entity: BlockEntityRef,
}

impl PersonalBlockSecurity {
    fn new(level: LevelRef, pos: [i32; 3], entity: BlockEntityRef) -> Self {
        let dirty = Arc::new(AtomicBool::new(false));
        let pending_recheck = Arc::new(AtomicBool::new(false));
        let security = Arc::new_cyclic(|weak| {
            PlacedSecurity::new(Arc::new(PersonalHost {
                security: weak.clone(),
                dirty: Arc::clone(&dirty),
                pending_recheck: Arc::clone(&pending_recheck),
            }))
        });
        security.set_place(level, entity);
        Self {
            security,
            dirty,
            pending_recheck,
            level,
            pos,
            entity,
        }
    }

    /// The effective security mode after applying the owner's security desk override
    /// (`ISecurityUtils.getEffectiveSecurityMode`, `TileEntityPersonalStorage.java:73`).
    pub fn effective_mode(&self, is_client: bool) -> SecurityMode {
        let owner = self.security.component.owner_uuid();
        let mode = self.security.component.mode();
        SecurityUtils::get()
            .get_final_data(owner, mode, is_client)
            .mode
    }

    fn write_components_compound(&self, components: &mut Compound) {
        let security = &self.security.component;
        if let Some(owner) = security.owner_uuid() {
            components.insert(OWNER.id().into(), OWNER.encode(owner));
        } else {
            components.remove(&OWNER.id().into());
        }
        components.insert(
            SECURITY.id().into(),
            SECURITY.encode(to_security_mode_name(security.mode())),
        );
    }

    fn save(&self, tag: &mut Compound) {
        let security = &self.security.component;
        for component in [
            security.frequency().as_ref() as &dyn TileComponent,
            security,
        ] {
            let mut child = Compound::new();
            component.save(&mut child);
            let key = component.component_key().into();
            if child.is_empty() {
                tag.remove(&key);
            } else {
                tag.insert(key, Tag::Compound(child));
            }
        }
        let components = tag
            .entry("components".into())
            .or_insert_with(|| Tag::Compound(Compound::new()));
        if let Tag::Compound(components) = components {
            self.write_components_compound(components);
        }
    }

    fn load(&self, tag: &Compound) {
        let security = &self.security.component;
        if let Some(Tag::Compound(child)) = tag.get(&COMPONENT_FREQUENCY.into()) {
            security.frequency().deserialize(child);
        }
        if let Some(Tag::Compound(child)) = tag.get(&COMPONENT_SECURITY.into()) {
            security.deserialize(child);
        }
        // When placed from an item without a prior save, Sunrise placed the item's component
        // patch under `components` before `block_entity_on_load`.
        if let Some(Tag::Compound(components)) = tag.get(&JavaString::from("components")) {
            if security.owner_uuid().is_none()
                && let Some(owner) = components
                    .get(&JavaString::from(OWNER.id()))
                    .and_then(|tag| OWNER.decode(tag))
            {
                let mut tmp = Compound::new();
                tmp.insert(
                    JavaString::from(mekanism_api::serialization_constants::OWNER_UUID),
                    encode_uuid_tag(owner),
                );
                security.deserialize(&tmp);
            }
            if let Some(mode) = components
                .get(&JavaString::from(SECURITY.id()))
                .and_then(|tag| SECURITY.decode(tag))
            {
                security.set_mode(from_security_mode_name(mode));
            }
        }
    }

    fn sync_components_nbt(&self, host: &mut dyn ServerHost) {
        let mut components = Compound::new();
        self.write_components_compound(&mut components);
        let mut patch = Compound::new();
        patch.insert(JavaString::from("components"), Tag::Compound(components));
        if let Err(error) = self.entity.merge_data(host, patch) {
            log::error!(
                "{} personal storage component sync at {:?}: {error:?}",
                crate::LOG_TAG,
                self.pos
            );
        }
    }
}

impl OwnerObject for PersonalBlockSecurity {
    fn owner_uuid(&self, _: &dyn Host) -> Option<u128> {
        self.security.component.owner_uuid()
    }

    fn owner_name(&self, _: &dyn Host) -> Option<String> {
        self.security.component.owner_name()
    }

    fn set_owner_uuid(
        &self,
        host: &mut dyn ServerHost,
        owner: Option<u128>,
        _: Option<&TransactionContext>,
    ) {
        self.security.component.set_owner_uuid(host, owner);
        self.dirty.store(true, Ordering::Release);
        self.sync_components_nbt(host);
    }
}

impl SecurityObject for PersonalBlockSecurity {
    fn security_mode(&self, _: &dyn Host) -> SecurityMode {
        self.security.component.mode()
    }

    fn set_security_mode(
        &self,
        host: &mut dyn ServerHost,
        mode: SecurityMode,
        _: Option<&TransactionContext>,
    ) {
        let old = self.security.component.mode();
        self.security.component.set_mode(mode);
        self.dirty.store(true, Ordering::Release);
        self.sync_components_nbt(host);
        if should_validate_access(old, mode) {
            recheck_block_viewers(host, self.entity, self.level, self.pos, old, mode);
        }
    }
}

struct PersonalStorageResident {
    kind: PersonalStorageKind,
    level: LevelRef,
    pos: [i32; 3],
    security: PersonalBlockSecurity,
    openers: Mutex<OpenersCounter>,
    lid: Mutex<ChestLid>,
}

type PersonalState = Option<Arc<PersonalStorageResident>>;

static PERSONAL_RESIDENTS: LazyLock<Mutex<HashMap<BlockEntityRef, Arc<PersonalStorageResident>>>> =
    LazyLock::new(Mutex::default);

/// Opaque per-registration handle carrying the `mekanism:personal_storage_state` attachment key
/// issued in the current `Hooks::register` pass (no process-wide static, so concurrent
/// registration passes never cross-contaminate keys).
#[derive(Clone)]
pub struct PersonalRegistration {
    key: AttachmentKey<PersonalState>,
}

/// Live per-player record of an open personal storage **block** menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BlockOpening {
    entity: BlockEntityRef,
    level: LevelRef,
    pos: [i32; 3],
    menu: MenuRef,
}

static BLOCK_OPENINGS: LazyLock<Mutex<HashMap<u128, BlockOpening>>> = LazyLock::new(Mutex::default);

/// Live per-player record of an open personal storage **item** menu (`PersonalStorageItemContainer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ItemOpening {
    menu: MenuRef,
    hand: Hand,
    locked_hotbar: Option<usize>,
}

static ITEM_OPENINGS: LazyLock<Mutex<HashMap<u128, ItemOpening>>> = LazyLock::new(Mutex::default);

/// Pending held-item open hand recorded before `open_mod_menu` installs and fires
/// `player_container_open`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PendingItemOpen {
    hand: Hand,
    locked_hotbar: Option<usize>,
}

static PENDING_ITEM_OPEN: LazyLock<Mutex<HashMap<u128, PendingItemOpen>>> =
    LazyLock::new(Mutex::default);

fn recheck_block_viewers(
    host: &mut dyn ServerHost,
    entity: BlockEntityRef,
    level: LevelRef,
    pos: [i32; 3],
    old: SecurityMode,
    new: SecurityMode,
) {
    let Some(resident) = PERSONAL_RESIDENTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&entity)
        .cloned()
    else {
        return;
    };
    let viewer_ids = resident
        .openers
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .viewers();
    let viewers: Vec<PlayerRef> = viewer_ids
        .into_iter()
        .filter_map(|uuid| host.player(uuid))
        .collect();
    let block_pos = BlockPos::new(pos[0], pos[1], pos[2]);
    BlockSecurityUtils::get().security_changed(host, &viewers, level, block_pos, old, new);
    // Prune closed viewers from the openers counter and play close effects if count dropped to 0.
    let change = resident
        .openers
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .recheck(|uuid| {
            let Some(player) = host.player(uuid) else {
                return false;
            };
            BLOCK_OPENINGS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&uuid)
                .is_some_and(|opening| {
                    opening.entity == entity && player.container_menu(host) == Some(opening.menu)
                })
        });
    apply_opener_change(host, &resident, change);
}

fn apply_opener_change(
    host: &mut dyn ServerHost,
    resident: &PersonalStorageResident,
    change: mekanism_standalone::personal_storage::OpenerChange,
) {
    if let Some(count) = change.new_count {
        resident
            .lid
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .should_be_open(count > 0);
        if let Some(block_key) = host.block_key(resident.kind.block_id()) {
            let _ = resident.level.block_event(
                host,
                resident.pos,
                block_key,
                EVENT_SET_OPEN_COUNT,
                count,
            );
        }
    }
    if !change.opened && !change.closed {
        return;
    }
    let facing = resident
        .level
        .block_state(host, resident.pos)
        .and_then(|state| {
            crate::standalone::block_type(resident.kind.block_id())
                .and_then(|block| block.attributes().facing(host, state))
        })
        .unwrap_or(Direction::North);
    let sound = if change.opened {
        resident.kind.open_sound()
    } else {
        resident.kind.close_sound()
    };
    let (at, volume, pitch) = resident.kind.sound_at(resident.pos, facing, 0.5);
    let _ = resident
        .level
        .play_sound(host, sound, at, SoundSource::Blocks, volume, pitch, None);
    if resident.kind == PersonalStorageKind::Barrel
        && let Err(error) = resident.level.set_block_property(
            host,
            resident.pos,
            "open",
            if change.opened { "true" } else { "false" },
            BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
        )
    {
        log::warn!(
            "{} personal barrel open state at {:?}: {error:?}",
            crate::LOG_TAG,
            resident.pos
        );
    }
}

// ============================================================================================
// Security-gated block ITEMS capability (`TileEntityPersonalStorage.java:72-73`)
// ============================================================================================

/// `ResourceHandler<ItemResource>` over a placed personal storage block's 54 engine container
/// slots, gating external automation on `effective_security_mode == SecurityMode::Public`
/// (`TileEntityPersonalStorage.getInitialInventory`, lines 65-76).
struct PersonalStorageBlockItems {
    entity: BlockEntityRef,
    resident: Arc<PersonalStorageResident>,
    automation: AutomationType,
}

impl PersonalStorageBlockItems {
    fn may_automate(&self) -> bool {
        can_interact(
            self.automation,
            self.resident.security.effective_mode(false),
        )
    }
}

impl ResourceHandler<ItemResource> for PersonalStorageBlockItems {
    fn size(&self, _host: &mut dyn ServerHost) -> usize {
        PERSONAL_STORAGE_SLOTS
    }

    fn resource(&self, host: &mut dyn ServerHost, index: usize) -> Option<ItemResource> {
        if index >= PERSONAL_STORAGE_SLOTS {
            return None;
        }
        match self.entity.item_slot(host, index as u32) {
            Ok(Some(stack)) => Some(ItemResource::of(&stack)),
            Ok(None) => None,
            Err(error) => {
                log::warn!(
                    "{} personal storage slot {index} read: {error:?}",
                    crate::LOG_TAG
                );
                None
            }
        }
    }

    fn amount(&self, host: &mut dyn ServerHost, index: usize) -> i64 {
        if index >= PERSONAL_STORAGE_SLOTS {
            return 0;
        }
        match self.entity.item_slot(host, index as u32) {
            Ok(Some(stack)) => i64::from(stack.count()),
            Ok(None) => 0,
            Err(error) => {
                log::warn!(
                    "{} personal storage slot {index} amount: {error:?}",
                    crate::LOG_TAG
                );
                0
            }
        }
    }

    fn capacity(
        &self,
        host: &mut dyn ServerHost,
        index: usize,
        resource: Option<&ItemResource>,
    ) -> i64 {
        if index >= PERSONAL_STORAGE_SLOTS {
            return 0;
        }
        let item_limit = resource
            .and_then(|res| host.max_stack_size(res.item()))
            .unwrap_or(64);
        i64::from(item_limit.min(64))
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
        if index >= PERSONAL_STORAGE_SLOTS || amount == 0 || !self.may_automate() {
            return Ok(0);
        }
        let max_stack = host.max_stack_size(resource.item()).unwrap_or(64).min(64);
        let current = match self.entity.item_slot(host, index as u32) {
            Ok(current) => current,
            Err(mod_api::BlockEntityItemError::Stale) => return Err(TransactionError::Unavailable),
            Err(error) => {
                log::error!("{} personal storage insert read: {error:?}", crate::LOG_TAG);
                return Err(TransactionError::Unavailable);
            }
        };
        let (existing_count, matches) = match &current {
            None => (0, true),
            Some(stack) => (stack.count(), resource.matches(stack)),
        };
        if !matches || existing_count >= max_stack {
            return Ok(0);
        }
        let room = max_stack - existing_count;
        let to_insert = amount.min(room);
        let Some(next) = resource.to_stack(existing_count + to_insert) else {
            return Ok(0);
        };
        match self
            .entity
            .set_item_slot(host, tx, index as u32, Some(next))
        {
            Ok(_) => Ok(to_insert),
            Err(mod_api::BlockEntityItemError::InvalidContext) => {
                Err(TransactionError::InvalidContext)
            }
            Err(error) => {
                log::error!(
                    "{} personal storage insert write: {error:?}",
                    crate::LOG_TAG
                );
                Err(TransactionError::Unavailable)
            }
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
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        if index >= PERSONAL_STORAGE_SLOTS || amount == 0 || !self.may_automate() {
            return Ok(0);
        }
        let current = match self.entity.item_slot(host, index as u32) {
            Ok(Some(stack)) => stack,
            Ok(None) => return Ok(0),
            Err(mod_api::BlockEntityItemError::Stale) => return Err(TransactionError::Unavailable),
            Err(error) => {
                log::error!(
                    "{} personal storage extract read: {error:?}",
                    crate::LOG_TAG
                );
                return Err(TransactionError::Unavailable);
            }
        };
        if !resource.matches(&current) {
            return Ok(0);
        }
        let to_extract = amount.min(current.count());
        if to_extract == 0 {
            return Ok(0);
        }
        let remaining = current.count() - to_extract;
        let next = if remaining == 0 {
            None
        } else {
            resource.to_stack(remaining)
        };
        match self.entity.set_item_slot(host, tx, index as u32, next) {
            Ok(_) => Ok(to_extract),
            Err(mod_api::BlockEntityItemError::InvalidContext) => {
                Err(TransactionError::InvalidContext)
            }
            Err(error) => {
                log::error!(
                    "{} personal storage extract write: {error:?}",
                    crate::LOG_TAG
                );
                Err(TransactionError::Unavailable)
            }
        }
    }
}

// ============================================================================================
// Block Entity Part (`PersonalStoragePart`)
// ============================================================================================

#[derive(Clone, Debug)]
struct PersonalStoragePart {
    base: StandalonePart,
    kind: PersonalStorageKind,
    key: AttachmentKey<PersonalState>,
}

impl PersonalStoragePart {
    fn resident(&self, host: &dyn Host, entity: BlockEntityRef) -> PersonalState {
        self.state_existing(host, entity, |state| state.cloned().flatten())
            .reported("read personal storage resident")
            .flatten()
    }

    fn resident_in(&self, level: &dyn LevelHost, entity: BlockEntityRef) -> PersonalState {
        self.state_existing_in(level, entity, |state| state.cloned().flatten())
            .reported("read personal storage resident in level")
            .flatten()
    }

    fn ensure_loaded(
        &self,
        host: &mut dyn ServerHost,
        entity: BlockEntityRef,
        level: LevelRef,
        pos: [i32; 3],
        saved: &Compound,
    ) -> Option<Arc<PersonalStorageResident>> {
        if let Some(existing) = self.resident(host, entity) {
            return Some(existing);
        }
        let security = PersonalBlockSecurity::new(level, pos, entity);
        security.load(saved);
        let resident = Arc::new(PersonalStorageResident {
            kind: self.kind,
            level,
            pos,
            security,
            openers: Mutex::new(OpenersCounter::new()),
            lid: Mutex::new(ChestLid::new()),
        });
        self.edit_state(host, entity, |_, _, slot| {
            *slot = Some(Arc::clone(&resident))
        })
        .reported("install personal storage resident")?;
        PERSONAL_RESIDENTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(entity, Arc::clone(&resident));
        Some(resident)
    }
}

#[mod_api::sunrise_part]
impl mod_api::BlockPart for PersonalStoragePart {}

impl BlockEntityPartState for PersonalStoragePart {
    type Data = PersonalState;

    fn state_key(&self) -> &AttachmentKey<Self::Data> {
        &self.key
    }
}

#[mod_api::sunrise_part]
impl BlockEntityPart for PersonalStoragePart {
    fn block_entity_on_load(&self, event: &mut BlockEntityOnLoadEvent<'_>) {
        self.base.block_entity_on_load(event);
        let BlockEntitySideScope::Server(scope) = &mut event.subject else {
            return;
        };
        let Some((entity, level, pos, saved)) = scope.with_view(|view| {
            (
                view.handle(),
                view.level(),
                view.position(),
                view.nbt().clone(),
            )
        }) else {
            return;
        };
        if let Some(resident) = self.ensure_loaded(scope.host(), entity, level, pos, &saved) {
            let mode = resident.security.effective_mode(false).ordinal() as i32;
            scope.with_view(|mut view| view.set_data_slots(&[mode]));
        }
    }

    fn block_entity_tick(&self, event: &mut BlockEntityTickEvent<'_>) {
        let Some((entity, level, pos)) = event
            .subject
            .with_view(|view| (view.handle(), view.level(), view.position()))
        else {
            return;
        };
        let host = event.subject.host();
        let Some(resident) = self.resident(host, entity) else {
            return;
        };
        let time = level.game_time(host).unwrap_or(0);
        resident
            .security
            .security
            .component
            .frequency()
            .tick_server(host, time);
        if resident
            .security
            .pending_recheck
            .swap(false, Ordering::AcqRel)
        {
            let mode = resident.security.security.component.mode();
            recheck_block_viewers(host, entity, level, pos, SecurityMode::Public, mode);
        }
        // Recheck openers each tick so a player who closed/disconnected updates lid & barrel state
        // (`TileEntityPersonalStorage.recheckOpen`, lines 94-98).
        let opener_change = resident
            .openers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .recheck(|uuid| {
                let Some(player) = host.player(uuid) else {
                    return false;
                };
                BLOCK_OPENINGS
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&uuid)
                    .is_some_and(|opening| {
                        opening.entity == entity
                            && player.container_menu(host) == Some(opening.menu)
                    })
            });
        apply_opener_change(host, &resident, opener_change);
        resident
            .lid
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tick();
        if resident.security.dirty.swap(false, Ordering::AcqRel)
            && let Err(error) = entity.set_changed(host)
        {
            resident.security.dirty.store(true, Ordering::Release);
            log::error!(
                "{} mark personal storage changed at {pos:?}: {error:?}",
                crate::LOG_TAG
            );
        }
        let mode = resident.security.effective_mode(false).ordinal() as i32;
        event
            .subject
            .with_view(|mut view| view.set_data_slots(&[mode]));
        self.base.block_entity_tick(event);
    }

    fn block_entity_save_additional(
        &self,
        host: &dyn LevelHost,
        event: &mut BlockEntitySaveAdditionalEvent<'_>,
    ) {
        self.base.block_entity_save_additional(host, event);
        // Note: during `encode_removed_block_entity` (loot roll), `host.block_entity(event.pos)`
        // may already be None while the retained entity's state is still readable by handle.
        if let Some(resident) = self.resident_in(host, event.entity).or_else(|| {
            PERSONAL_RESIDENTS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&event.entity)
                .cloned()
        }) {
            resident.security.save(event.tag);
        }
    }

    /// `TileEntityPersonalStorage`: contents ride the dropped item via
    /// `mekanism:personal_storage_contents`, NEVER scattered on the ground alongside the item!
    fn pre_remove_side_effects(
        &self,
        _level: &mut dyn LevelRandomHost,
        event: &mut PreRemoveSideEffectsEvent<'_>,
    ) {
        event.effects.set_keep_contents(true);
    }

    /// `WorldlyContainer.canPlaceItem` (`TileEntityPersonalStorage.java:72-73`): hoppers and
    /// droppers may insert only when the effective security mode is `PUBLIC`.
    fn can_place_item(&self, event: &mut CanPlaceItemEvent<'_>) -> Option<bool> {
        let mode = block_entity_security_mode(event.entity);
        Some(can_interact(AutomationType::External, mode))
    }

    /// `WorldlyContainer.canTakeItemThroughFace` (`TileEntityPersonalStorage.java:72-73`):
    /// external extraction requires effective security mode `PUBLIC`.
    fn can_take_item_through_face(
        &self,
        _host: &dyn Host,
        event: &mut CanTakeItemThroughFaceEvent<'_>,
    ) -> Option<bool> {
        let mode = block_entity_security_mode(event.entity);
        Some(can_interact(AutomationType::External, mode))
    }

    fn set_removed(&self, _: &mut dyn LevelRandomHost, event: &mut SetRemovedEvent) {
        PERSONAL_RESIDENTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&event.block_entity);
    }

    fn on_chunk_unloaded(&self, host: mod_api::HostSide<'_>, event: &mut OnChunkUnloadedEvent<'_>) {
        if matches!(host, mod_api::HostSide::Server(_)) {
            PERSONAL_RESIDENTS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&event.block_entity);
        }
    }
}

impl TileBehaviour for PersonalStoragePart {
    fn has_gui(&self) -> bool {
        true
    }

    /// `TileEntityPersonalStorage.openGui` (`TileEntityPersonalStorage.java:107-114`) and
    /// `TileEntityPersonalChest.openGui` (`TileEntityPersonalChest.java:61-68`).
    fn open_gui(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        player: PlayerRef,
    ) -> InteractionResult {
        if player.is_secondary_use_active(host) == Some(true) {
            return InteractionResult::TryWithEmptyHand;
        }
        let Some(entity) = host.block_entity(level, pos) else {
            return InteractionResult::Pass;
        };
        // `TileEntityPersonalChest.openGui` (`:62-66`): a solid redstone conductor above the
        // chest blocks opening and consumes the click.
        if self.kind == PersonalStorageKind::Chest {
            let above = [pos[0], pos[1] + 1, pos[2]];
            let blocked = level.is_redstone_conductor(host, above).unwrap_or(false);
            if blocked_from_above(blocked) {
                return InteractionResult::Consume;
            }
        }
        let block_pos = BlockPos::new(pos[0], pos[1], pos[2]);
        if !BlockSecurityUtils::get().can_access_or_display_error(host, player, level, block_pos) {
            return InteractionResult::Fail;
        }
        match player.open_menu(host, entity) {
            Ok(true) => {
                player.award_stat(host, StatType::Custom, self.kind.stat(), 1);
                // GAP(P51): `PiglinAi.angerNearbyPiglins(serverLevel, player, true)`
                // (`TileEntityPersonalStorage.java:111`) has no Sunrise mod-API call yet
                // (recorded in `docs/gaps/port-p51.md`).
                InteractionResult::Consume
            }
            Ok(false) => InteractionResult::Fail,
            Err(error) => {
                log::error!(
                    "{} open personal storage block at {pos:?}: {error:?}",
                    crate::LOG_TAG
                );
                InteractionResult::Fail
            }
        }
    }
}

/// Reads the effective security mode for `can_place_item` / `can_take_item_through_face`
/// (`TileEntityPersonalStorage.java:72-73`): prefers the synced `data_slots[0]` (which includes
/// security-desk overrides), falling back to `nbt["components"]["mekanism:security"]` before the
/// first server tick runs.
fn block_entity_security_mode(entity: &mod_api::ModBlockEntity) -> SecurityMode {
    if let Some(&ordinal) = entity.data.first() {
        return SecurityMode::by_id(ordinal);
    }
    if let Some(Tag::Compound(components)) = entity.nbt.get(&JavaString::from("components"))
        && let Some(mode) = components
            .get(&JavaString::from(SECURITY.id()))
            .and_then(|tag| SECURITY.decode(tag))
    {
        return from_security_mode_name(mode);
    }
    SecurityMode::Public
}

// ============================================================================================
// Item Security Capability (`SecurityObject.java`, `MekanismBlockItem.java:37-42`)
// ============================================================================================

struct ItemSecurityState {
    inner: Mutex<(Option<u128>, SecurityMode)>,
}

impl ItemSecurityState {
    fn new(owner: Option<u128>, mode: SecurityMode) -> Self {
        Self {
            inner: Mutex::new((owner, mode)),
        }
    }
}

impl SnapshotJournal for ItemSecurityState {
    type Snapshot = (Option<u128>, SecurityMode);

    fn create_snapshot(&self) -> Self::Snapshot {
        *self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn revert_to_snapshot(&self, state: Self::Snapshot) {
        *self.inner.lock().unwrap_or_else(|e| e.into_inner()) = state;
    }
}

fn owner_component_id() -> ComponentId {
    static ID: LazyLock<ComponentId> =
        LazyLock::new(|| ComponentId::new(OWNER.id()).expect("valid owner component id"));
    ID.clone()
}

fn security_component_id() -> ComponentId {
    static ID: LazyLock<ComponentId> =
        LazyLock::new(|| ComponentId::new(SECURITY.id()).expect("valid security component id"));
    ID.clone()
}

/// Component-backed `OwnerObject` + `SecurityObject` for a personal storage item at `place`
/// (`mekanism.common.capabilities.security.SecurityObject`, `MekanismBlockItem.java:37-42`).
///
/// Initialized from `place.resource(host)` when the capability is queried and enlisted in
/// `SnapshotJournal` so transactional mutations (`tryClaimItem`, security edits) both read live
/// state through `&dyn Host` and revert cleanly on transaction abort.
#[derive(Clone)]
pub struct ItemSecurityObject {
    place: ItemPlace,
    state: Arc<ItemSecurityState>,
}

impl ItemSecurityObject {
    /// Creates an item security capability reading the initial `OWNER` and `SECURITY` components
    /// from `place`.
    pub fn from_place(host: &mut dyn ServerHost, place: ItemPlace) -> Option<Self> {
        let resource = place.resource(host)?;
        let owner = resource
            .value(host, &owner_component_id())
            .and_then(|tag| OWNER.decode(&tag));
        let mode = resource
            .value(host, &security_component_id())
            .and_then(|tag| SECURITY.decode(&tag))
            .map(from_security_mode_name)
            .unwrap_or(SecurityMode::Public);
        Some(Self {
            place,
            state: Arc::new(ItemSecurityState::new(owner, mode)),
        })
    }

    /// Read-only view over a detached `ItemStack` (used by `item_destroyed` when the item entity
    /// is about to be discarded).
    fn from_stack(stack: &ItemStack) -> Self {
        let owner = stack.get(&OWNER);
        let mode = stack
            .get(&SECURITY)
            .map(from_security_mode_name)
            .unwrap_or(SecurityMode::Public);
        Self {
            place: ItemPlace::PlayerHand {
                player: 0,
                hand: Hand::Main,
            },
            state: Arc::new(ItemSecurityState::new(owner, mode)),
        }
    }
}

fn exchange_component(
    host: &mut dyn ServerHost,
    place: &ItemPlace,
    tx: Option<&TransactionContext>,
    update: impl FnOnce(&dyn Host, &ItemResource) -> Result<ItemResource, String>,
) -> bool {
    let Some(resource) = place.resource(host) else {
        return false;
    };
    let updated = match update(host, &resource) {
        Ok(updated) => updated,
        Err(error) => {
            log::error!("{} item security component edit: {error}", crate::LOG_TAG);
            return false;
        }
    };
    let result = match tx {
        Some(tx) => exchange_all(host, tx, place, &updated).map_err(|e| format!("{e:?}")),
        None => host
            .transaction(|host, tx| exchange_all(host, tx, place, &updated))
            .map_err(|e| format!("{e:?}")),
    };
    match result {
        Ok(changed) => changed,
        Err(error) => {
            log::error!("{} item security exchange failed: {error}", crate::LOG_TAG);
            false
        }
    }
}

impl OwnerObject for ItemSecurityObject {
    fn owner_uuid(&self, _host: &dyn Host) -> Option<u128> {
        self.state.inner.lock().unwrap_or_else(|e| e.into_inner()).0
    }

    fn owner_name(&self, host: &dyn Host) -> Option<String> {
        let owner = self.owner_uuid(host)?;
        host.player(owner)
            .and_then(|player| player.name(host))
            .map(str::to_owned)
    }

    fn set_owner_uuid(
        &self,
        host: &mut dyn ServerHost,
        owner: Option<u128>,
        tx: Option<&TransactionContext>,
    ) {
        if let Some(tx) = tx
            && let Err(error) = self.state.update_snapshots(host, tx)
        {
            log::error!(
                "{} item owner snapshot enlistment failed: {error:?}",
                crate::LOG_TAG
            );
            return;
        }
        let id = owner_component_id();
        if exchange_component(host, &self.place, tx, |host, resource| match owner {
            Some(uuid) => resource
                .with_component(host, &id, OWNER.encode(uuid))
                .map_err(|error| format!("{error:?}")),
            None => Ok(resource.without_component(host, &id)),
        }) {
            self.state.inner.lock().unwrap_or_else(|e| e.into_inner()).0 = owner;
        }
    }
}

impl SecurityObject for ItemSecurityObject {
    fn security_mode(&self, _host: &dyn Host) -> SecurityMode {
        self.state.inner.lock().unwrap_or_else(|e| e.into_inner()).1
    }

    /// `SecurityObject.setSecurityMode` (`SecurityObject.java:27-37`): removes the component when
    /// returning to `SecurityMode::Public`, otherwise writes the serialized mode name.
    fn set_security_mode(
        &self,
        host: &mut dyn ServerHost,
        mode: SecurityMode,
        tx: Option<&TransactionContext>,
    ) {
        if let Some(tx) = tx
            && let Err(error) = self.state.update_snapshots(host, tx)
        {
            log::error!(
                "{} item security snapshot enlistment failed: {error:?}",
                crate::LOG_TAG
            );
            return;
        }
        let id = security_component_id();
        if exchange_component(host, &self.place, tx, |host, resource| {
            if mode == SecurityMode::Public {
                Ok(resource.without_component(host, &id))
            } else {
                resource
                    .with_component(host, &id, SECURITY.encode(to_security_mode_name(mode)))
                    .map_err(|error| format!("{error:?}"))
            }
        }) {
            self.state.inner.lock().unwrap_or_else(|e| e.into_inner()).1 = mode;
        }
    }
}

// ============================================================================================
// Held-Item Personal Storage Opening & Slot Backing
// ============================================================================================

fn personal_storage_places(hand: Hand) -> Vec<MenuSlotPlace> {
    (0..PERSONAL_STORAGE_SLOTS)
        .map(|slot| MenuSlotPlace::HeldItem { hand, slot })
        .collect()
}

fn back_open_item_menu(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    menu: MenuRef,
    hand: Hand,
    locked_hotbar: Option<usize>,
) -> bool {
    // Idempotent: if `player_container_open` already bound this generation, skip re-backing.
    {
        let openings = ITEM_OPENINGS.lock().unwrap_or_else(|e| e.into_inner());
        if openings
            .get(&player.uuid())
            .is_some_and(|existing| existing.menu == menu)
        {
            return true;
        }
    }
    let places = personal_storage_places(hand);
    if let Err(error) = menu.back_slots(host, places) {
        log::warn!(
            "{} personal storage item menu backing refused for {}: {error:?}",
            crate::LOG_TAG,
            player.uuid()
        );
        return false;
    }
    ITEM_OPENINGS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            player.uuid(),
            ItemOpening {
                menu,
                hand,
                locked_hotbar,
            },
        );
    true
}

/// `ItemBlockPersonalStorage.use` (`ItemBlockPersonalStorage.java:47-55`):
/// claims an unowned item on first right-click, otherwise verifies security and stack size 1,
/// ensures its `PersonalStorageManager` backing inventory exists, opens `mekanism:personal_storage_item`,
/// backs all 54 slots against `MenuSlotPlace::HeldItem`, and awards the open stat.
pub fn open_held_storage(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    hand: Hand,
    stack: &ItemStack,
    kind: PersonalStorageKind,
) -> InteractionResult {
    if clicked_hand(host, player, hand, stack).is_none() {
        return InteractionResult::Pass;
    }
    let mut should_open = false;
    let mut access_failed = false;
    let result = ItemSecurityUtils::get().claim_or_open_gui(
        host,
        player,
        hand,
        |host, player, _hand, place, tx| {
            let owner = place
                .resource(host)
                .and_then(|res| res.value(host, &owner_component_id()))
                .and_then(|tag| OWNER.decode(&tag));
            let Some(owner) = owner else {
                access_failed = true;
                if let Err(error) = player.action_bar(
                    host,
                    MekanismLang::StorageAccessFail.translate_colored(EnumColor::Red),
                ) {
                    log::warn!(
                        "{} storage access fail overlay refused: {error:?}",
                        crate::LOG_TAG
                    );
                }
                return;
            };
            match lock_manager().get_inventory_for(host, place, owner, Some(tx), next_storage_uuid)
            {
                Ok(_) => {
                    should_open = true;
                }
                Err(error) => {
                    access_failed = true;
                    log::error!(
                        "{} personal storage inventory access failed: {error}",
                        crate::LOG_TAG
                    );
                    if let Err(overlay_err) = player.action_bar(
                        host,
                        MekanismLang::StorageAccessFail.translate_colored(EnumColor::Red),
                    ) {
                        log::warn!(
                            "{} storage access fail overlay refused: {overlay_err:?}",
                            crate::LOG_TAG
                        );
                    }
                }
            }
        },
    );
    if !should_open || access_failed || result != InteractionResult::SuccessServer {
        return if access_failed {
            InteractionResult::Fail
        } else {
            result
        };
    }

    // Outside `claim_or_open_gui`'s transaction so `open_mod_menu` returns a live `MenuRef`
    // that `back_slots` can bind immediately (matching `open_held_item_window`).
    let Some(place) = player_hand_access(host, player, hand) else {
        return InteractionResult::Fail;
    };
    if place.amount(host) != 1 {
        return InteractionResult::Pass;
    }
    let title = place
        .resource(host)
        .and_then(|res| res.to_stack(1))
        .and_then(|live_stack| match host.hover_name(&live_stack) {
            Ok(name) => Some(name),
            Err(error) => {
                log::warn!("{} personal storage hover name: {error:?}", crate::LOG_TAG);
                None
            }
        })
        .unwrap_or_else(|| {
            let key = match kind {
                PersonalStorageKind::Barrel => "block.mekanism.personal_barrel",
                PersonalStorageKind::Chest => "block.mekanism.personal_chest",
            };
            Text::translate(key, Vec::new())
        });
    let Some(menu_id) = menu_key(host, PERSONAL_STORAGE_ITEM_MENU) else {
        log::error!(
            "{} menu type {PERSONAL_STORAGE_ITEM_MENU} is not registered",
            crate::LOG_TAG
        );
        return InteractionResult::Fail;
    };
    let mut request = ModMenuOpen::new(menu_id, title);
    request.opening_hand = Some(hand);
    request.extra = ContainerTarget::Item { hand }.to_bytes();

    let locked_hotbar = match hand {
        Hand::Main => player.selected_slot(host),
        Hand::Off => None,
    };
    PENDING_ITEM_OPEN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            player.uuid(),
            PendingItemOpen {
                hand,
                locked_hotbar,
            },
        );

    let opened = match player.open_mod_menu(host, request) {
        Ok(Some(menu)) => menu,
        Ok(None) => {
            PENDING_ITEM_OPEN
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&player.uuid());
            return InteractionResult::Fail;
        }
        Err(error) => {
            PENDING_ITEM_OPEN
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&player.uuid());
            log::error!(
                "{} open personal storage item menu failed: {error:?}",
                crate::LOG_TAG
            );
            return InteractionResult::Fail;
        }
    };
    PENDING_ITEM_OPEN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&player.uuid());

    if !back_open_item_menu(host, player, opened, hand, locked_hotbar) {
        opened.close_container(host);
        return InteractionResult::Fail;
    }
    player.award_stat(host, StatType::Custom, kind.stat(), 1);
    InteractionResult::SuccessServer
}

// ============================================================================================
// ItemPart & BlockPart::clone_item_stack (`ItemBlockPersonalStorage`, `BlockPersonalStorage`)
// ============================================================================================

#[derive(Clone, Debug)]
struct PersonalStorageItemPart {
    part: PersonalStoragePart,
    kind: PersonalStorageKind,
}

#[mod_api::sunrise_part]
impl ItemPart for PersonalStorageItemPart {
    /// `ItemBlockPersonalStorage.useOn` & `canPlace` (`ItemBlockPersonalStorage.java:58-72`):
    /// sneaking players place the block (returning `None` so vanilla `BlockItem` places it);
    /// non-sneaking players open the held personal storage GUI instead of placing.
    fn use_on(&self, host: HostSide<'_>, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        match host {
            HostSide::Server(host) => {
                let player = host.player(event.player)?;
                if player.body(host)?.entity().is_shift_key_down(host) == Some(true) {
                    return None;
                }
                Some(open_held_storage(
                    host,
                    player,
                    event.hand,
                    event.stack,
                    self.kind,
                ))
            }
            HostSide::Client(host) => {
                let player = host.player(event.player)?;
                if player.body(host)?.entity().is_shift_key_down(host) == Some(true) {
                    return None;
                }
                Some(InteractionResult::SuccessServer)
            }
        }
    }

    /// `ItemBlockPersonalStorage.use` (`ItemBlockPersonalStorage.java:47-55`).
    fn use_item(
        &self,
        host: HostSide<'_>,
        event: &mut UseItemEvent<'_>,
    ) -> Option<InteractionResult> {
        match host {
            HostSide::Server(host) => {
                let player = host.player(event.player)?;
                Some(open_held_storage(
                    host,
                    player,
                    event.hand,
                    event.stack,
                    self.kind,
                ))
            }
            HostSide::Client(_) => Some(InteractionResult::SuccessServer),
        }
    }

    /// `TileEntityPersonalStorage.applyImplicitComponents` (`:117-134`) +
    /// `BlockPersonalStorage.setPlacedBy` (`:34-43`).
    fn on_block_placed_by(&self, host: &mut dyn ServerHost, event: &mut OnBlockPlacedByEvent<'_>) {
        let Some(entity) = host.block_entity(event.level, event.pos) else {
            return;
        };
        let saved = entity.data(host).unwrap_or_default();
        let Some(resident) = self
            .part
            .ensure_loaded(host, entity, event.level, event.pos, &saved)
        else {
            return;
        };
        resident.security.security.component.apply_placement(
            host,
            event.stack,
            event.placer.map(PlayerRef::uuid),
        );
        resident.security.sync_components_nbt(host);

        let owner = event.stack.get(&OWNER);
        let storage_id = event.stack.get(&PERSONAL_STORAGE_ID);
        if let (Some(owner), Some(storage_id)) = (owner, storage_id) {
            match lock_manager().get_inventory_for_unchecked(host, Some(storage_id), owner) {
                Ok(Some(inventory)) => {
                    let mut copied = Vec::new();
                    use mekanism_api::inventory::InventorySlot as _;
                    for (index, slot) in inventory.inner().slots().iter().enumerate() {
                        if let Some(stack) = slot.as_item_stack() {
                            copied.push((index as u32, stack));
                        }
                    }
                    if !copied.is_empty() {
                        let write_result = host.transaction(
                            |host, tx| -> Result<(), mod_api::BlockEntityItemError> {
                                for (index, stack) in copied {
                                    entity.set_item_slot(host, tx, index, Some(stack))?;
                                }
                                Ok(())
                            },
                        );
                        if let Err(error) = write_result {
                            log::error!(
                                "{} restore personal storage slots at {:?}: {error:?}",
                                crate::LOG_TAG,
                                event.pos
                            );
                        }
                    }
                    if let Err(error) = entity.set_changed(host) {
                        log::error!(
                            "{} mark restored personal storage changed at {:?}: {error:?}",
                            crate::LOG_TAG,
                            event.pos
                        );
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    log::error!(
                        "{} load personal storage contents on place at {:?}: {error}",
                        crate::LOG_TAG,
                        event.pos
                    );
                }
            }
            // `BlockPersonalStorage.setPlacedBy` (`:36-42`): delete the backing entry when the
            // single survival stack is consumed by placement; keep it in creative or stacked placement.
            let is_creative = event
                .placer
                .is_some_and(|player| player.is_creative(host) == Some(true));
            if event.stack.count() == 1
                && !is_creative
                && let Err(error) = lock_manager().delete_inventory_by_id(host, owner, storage_id)
            {
                log::error!(
                    "{} delete consumed personal storage entry at {:?}: {error}",
                    crate::LOG_TAG,
                    event.pos
                );
            }
        }
    }

    /// `ItemBlockPersonalStorage.onDestroyed` + `getDroppedSlots` + `getScalar`
    /// (`ItemBlockPersonalStorage.java:80-111`, `InventoryUtils.java:53-85`).
    fn item_destroyed(&self, host: &mut dyn ServerHost, event: &mut ItemDestroyedEvent<'_, '_>) {
        let Some(owner) = event.stack.get(&OWNER) else {
            return;
        };
        let Some(storage_id) = event.stack.get(&PERSONAL_STORAGE_ID) else {
            return;
        };
        let inventory =
            match lock_manager().get_inventory_for_unchecked(host, Some(storage_id), owner) {
                Ok(Some(inv)) => inv,
                Ok(None) => return,
                Err(error) => {
                    log::error!(
                        "{} read destroyed personal storage: {error}",
                        crate::LOG_TAG
                    );
                    return;
                }
            };
        if inventory.is_empty() {
            // Prune empty backing storage (`ItemBlockPersonalStorage.java:89-91`).
            if let Err(error) = lock_manager().delete_inventory_by_id(host, owner, storage_id) {
                log::error!(
                    "{} prune empty destroyed personal storage: {error}",
                    crate::LOG_TAG
                );
            }
            return;
        }
        // Non-empty inventories remain in `PersonalStorageManager` for admin recovery
        // (`ItemBlockPersonalStorage.java:85-86`). Spill contents if accessible to the damage
        // source (`InventoryUtils.java:58-61`; `scalar = 1` per `getScalar:107-111`).
        // GAP(P51): `ItemDestroyedEvent` passes `damage_type` without `DamageSource.getEntity()`,
        // so non-player access (`None`) is checked here (recorded in `docs/gaps/port-p51.md`).
        let security = ItemSecurityObject::from_stack(event.stack);
        if !SecurityUtils::get().can_access_uuid(host, None, Some(&security), None, false) {
            return;
        }
        for large in inventory.inner().non_empty_contents() {
            let Some(resource) = large.resource() else {
                continue;
            };
            let mut remaining = large.amount();
            let max_stack = i64::from(host.max_stack_size(resource.item()).unwrap_or(64).max(1));
            while remaining > 0 {
                let count = remaining.min(max_stack) as u32;
                if let Some(stack) = resource.to_stack(count)
                    && let Err(error) = event.drops.push(stack)
                {
                    log::error!(
                        "{} personal storage destroyed drop refused: {error:?}",
                        crate::LOG_TAG
                    );
                }
                remaining -= i64::from(count);
            }
        }
    }
}

#[mod_api::sunrise_part]
impl mod_api::BlockPart for PersonalStorageItemPart {
    fn clone_item_stack(
        &self,
        host: &dyn Host,
        event: &mut CloneItemStackEvent<'_>,
    ) -> Option<ItemStack> {
        if !event.include_data
            && !mekanism_config::MekanismConfig::local()
                .copy_block_data
                .get_or_default()
        {
            return None;
        }
        let level = host.level(&event.dimension.key().to_string())?;
        let mut stack = ItemStack::of(host.block_item(event.state.block())?);
        PlacedSecurity::copy_components(
            host,
            level,
            [event.pos.x, event.pos.y, event.pos.z],
            &mut stack,
            &self.part.key,
            |resident| {
                resident
                    .as_ref()
                    .map(|r| r.security.security.as_ref().clone())
            },
        )
        .then_some(stack)
    }
}

// ============================================================================================
// MenuParts (`PersonalStorageItemContainer`, `PERSONAL_STORAGE_BLOCK_MENU`)
// ============================================================================================

fn open_item_hand(
    host: &dyn Host,
    player: PlayerRef,
    menu: MenuRef,
) -> Option<(Hand, Option<usize>)> {
    if let Some(MenuSlotBacking::Place(MenuSlotPlace::HeldItem { hand, .. })) =
        menu.slot_backing(host, 0)
    {
        let selected = match hand {
            Hand::Main => player.selected_slot(host),
            Hand::Off => None,
        };
        return Some((hand, selected));
    }
    ITEM_OPENINGS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&player.uuid())
        .filter(|opening| opening.menu == menu)
        .map(|opening| (opening.hand, opening.locked_hotbar))
}

fn is_locked_player_slot(hand: Hand, selected: Option<usize>, player_slot: usize) -> bool {
    match hand {
        Hand::Main => selected == Some(player_slot),
        Hand::Off => player_slot == OFFHAND_SLOT as usize,
    }
}

/// `PersonalStorageItemContainer` (`PersonalStorageItemContainer.java:23-87`).
struct PersonalStorageItemMenuPart;

#[mod_api::sunrise_part]
impl MenuPart for PersonalStorageItemMenuPart {
    fn menu_still_valid(
        &self,
        _ctx: &dyn mod_api::LoopContext,
        event: &mut MenuStillValidEvent<'_>,
    ) {
        event.valid &= event.opening_item.is_some_and(|item| item.stack_matches);
    }

    /// `PersonalStorageItemContainer.createHotBarSlot` (`:60-71`) plus offhand slot lock so the
    /// held personal storage cannot be picked up or moved into itself.
    fn menu_slot_rules(&self, host: &dyn Host, event: &mut MenuSlotRulesEvent<'_>) {
        if host.is_client_side()
            || event.menu != PERSONAL_STORAGE_ITEM_MENU
            || event.container != MenuContainer::Player
        {
            return;
        }
        let Some(player) = event.context.player.and_then(|uuid| host.player(uuid)) else {
            return;
        };
        let Some(menu) = player.container_menu(host) else {
            return;
        };
        let Some((hand, selected)) = open_item_hand(host, player, menu) else {
            return;
        };
        if is_locked_player_slot(hand, selected, event.slot) {
            event.may_pickup = false;
            event.may_place = false;
        }
    }

    /// `PersonalStorageItemContainer.clicked` (`:74-87`): blocks number-key / F-key swaps and
    /// direct clicks that would move the owning personal storage hand onto its own inventory.
    fn menu_clicked(&self, host: &mut dyn ServerHost, event: &mut MenuClickedEvent<'_>) -> Flow {
        if event.menu != PERSONAL_STORAGE_ITEM_MENU {
            return Flow::Continue;
        }
        let Some(player) = host.player(event.uuid) else {
            return Flow::Cancel;
        };
        let Some(menu) = player.container_menu(host) else {
            return Flow::Cancel;
        };
        let Some((hand, selected)) = open_item_hand(host, player, menu) else {
            // An unbound personal storage item menu must never process clicks.
            return Flow::Cancel;
        };
        if event.mode == 2 && !personal_storage_allows_swap(hand, event.button, selected) {
            return Flow::Cancel;
        }
        if let Ok(slot) = usize::try_from(event.slot) {
            if hand == Hand::Main && selected.is_some_and(|sel| slot == MENU_HOTBAR_START + sel) {
                return Flow::Cancel;
            }
            if let Some(MenuSlotBacking::Player(player_slot)) = menu.slot_backing(host, slot)
                && is_locked_player_slot(hand, selected, player_slot)
            {
                return Flow::Cancel;
            }
        }
        Flow::Continue
    }
}

/// `MekanismTileContainer` validity for `mekanism:personal_storage_block`.
struct PersonalStorageBlockMenuPart;

#[mod_api::sunrise_part]
impl MenuPart for PersonalStorageBlockMenuPart {
    fn menu_still_valid(
        &self,
        _ctx: &dyn mod_api::LoopContext,
        event: &mut MenuStillValidEvent<'_>,
    ) {
        if !event.valid {
            return;
        }
        if event.pos.is_none() {
            event.valid = false;
        }
    }
}

// ============================================================================================
// Registration & Lifecycle Entry Points
// ============================================================================================

/// Called once per `Hooks::register` pass from `standalone::register`.
pub fn register_common(registrar: &mut dyn Registrar) -> Option<PersonalRegistration> {
    install_loot_sink(Arc::new(PersonalLootSink));
    registrar.menu_part(PERSONAL_STORAGE_ITEM_MENU, PersonalStorageItemMenuPart);
    registrar.menu_part(PERSONAL_STORAGE_BLOCK_MENU, PersonalStorageBlockMenuPart);
    match registrar.register_attachment_type(AttachmentDescriptor::new(
        "mekanism:personal_storage_state",
        || None::<Arc<PersonalStorageResident>>,
    )) {
        Ok(key) => Some(PersonalRegistration { key }),
        Err(error) => {
            log::error!(
                "{} personal storage attachment refused: {error}",
                crate::LOG_TAG
            );
            None
        }
    }
}

/// Called from `standalone::register_row` for `StandaloneKind::PersonalBarrel` and
/// `StandaloneKind::PersonalChest`.
pub fn register_block(
    registrar: &mut dyn Registrar,
    block: &'static BlockType,
    base: StandalonePart,
    registration: Option<&PersonalRegistration>,
) {
    let id = block.id();
    let Some(kind) = PersonalStorageKind::from_block_id(id) else {
        log::error!("{} unknown personal storage block {id}", crate::LOG_TAG);
        return;
    };
    let Some(registration) = registration else {
        log::error!(
            "{} personal storage attachment missing while registering {id}",
            crate::LOG_TAG
        );
        return;
    };
    let key = registration.key.clone();
    let part = PersonalStoragePart { base, kind, key };

    // Block-level interactions (`use_without_item` -> `TileBehaviour::open_gui`, facing, shapes).
    let model = parts::tile_part(
        block,
        &parts::MachineParts::request(registrar),
        Arc::new(part.clone()),
    );
    let block_key = registrar.block_key(id);
    registrar.block_part(block_key, model);

    // Item-level behaviour (`use_on`, `use_item`, `on_block_placed_by`, `item_destroyed`) and
    // block pick-block security cloning (`clone_item_stack`).
    let item_part = PersonalStorageItemPart {
        part: part.clone(),
        kind,
    };
    let item_key = registrar.item_key(id);
    registrar.item_part(item_key, item_part.clone());
    registrar.block_part(block_key, item_part);

    // 54-slot persisted block container backing `mekanism:personal_storage_block`.
    let all_slots: Vec<usize> = (0..PERSONAL_STORAGE_SLOTS).collect();
    registrar.block_container(
        &block_key,
        ModContainer {
            items_path: Vec::new(),
            slots: PERSONAL_STORAGE_SLOTS,
            faces: std::array::from_fn(|_| all_slots.clone()),
            inputs: all_slots.clone(),
            outputs: all_slots,
            insert_rules: Vec::new(),
            menu: Some(PERSONAL_STORAGE_BLOCK_MENU.to_owned()),
        },
    );

    // Block entity registration with `BLOCK_OWNER` + `BLOCK_SECURITY` capabilities.
    let owner_part = part.clone();
    let sec_part = part.clone();
    let tile = match BlockEntityRegister::for_block(registrar, block.entry())
        .server_ticker_only()
        .part_with_state(part.clone())
        .with_capability(&BLOCK_OWNER, move |level, _, _, entity, offer| {
            if let Some(resident) = owner_part.resident_in(level, entity) {
                offer.offer(|| Box::new(resident.security.clone()));
            }
        })
        .with_capability(&BLOCK_SECURITY, move |level, _, _, entity, offer| {
            if let Some(resident) = sec_part.resident_in(level, entity) {
                offer.offer(|| Box::new(resident.security.clone()));
            }
        })
        .build()
    {
        Ok(tile) => tile,
        Err(error) => {
            log::error!(
                "{} {id} personal storage block entity refused: {error:?}",
                crate::LOG_TAG
            );
            return;
        }
    };

    // Security-gated block ITEMS capability (`TileEntityPersonalStorage.java:72-73`), overriding
    // Sunrise's default `ModContainer` handler so private/trusted blocks refuse automation.
    let items_part = part;
    registrar.block_entity_capability_before_game(
        &ITEMS,
        &tile.key(),
        move |level, at, _state, entity, offer| {
            let Some(resident) = items_part.resident_in(level, entity) else {
                return;
            };
            let automation = if at.side.is_some() {
                AutomationType::External
            } else {
                AutomationType::Internal
            };
            offer.offer(|| {
                Box::new(PersonalStorageBlockItems {
                    entity,
                    resident,
                    automation,
                })
            });
        },
    );

    // Item capabilities (`MekanismBlockItem.java:39-40` + `ITEM_ITEMS` for `HeldItem` menu slots).
    registrar.item_capability(&ITEM_OWNER, id, |host, place| {
        ItemSecurityObject::from_place(host, place.clone())
            .map(|obj| Box::new(obj) as Box<dyn OwnerObject>)
    });
    registrar.item_capability(&ITEM_SECURITY, id, |host, place| {
        ItemSecurityObject::from_place(host, place.clone())
            .map(|obj| Box::new(obj) as Box<dyn SecurityObject>)
    });
    registrar.item_capability(&ITEM_ITEMS, id, |host, place| {
        let owner = place
            .resource(host)
            .and_then(|res| res.value(host, &owner_component_id()))
            .and_then(|tag| OWNER.decode(&tag))?;
        match lock_manager().get_inventory_if_present(host, place, owner) {
            Ok(Some(inventory)) => Some(Box::new(PersonalStorageItemHandler::new(inventory))
                as Box<dyn ResourceHandler<ItemResource>>),
            Ok(None) => None,
            Err(error) => {
                log::error!(
                    "{} personal storage ITEM_ITEMS lookup failed: {error}",
                    crate::LOG_TAG
                );
                None
            }
        }
    });
}

/// `Hooks::server_started`: bind `PersonalStorageManager` to the active world directory.
pub fn server_started(host: &dyn ServerHost) {
    mekanism_inventory::personal_storage::server_started(host);
}

/// `Hooks::world_save_start`: persist every dirty per-player personal storage file to disk.
pub fn world_save_start(host: &dyn ServerHost) {
    match mekanism_inventory::personal_storage::save_dirty(host) {
        Ok(saved) if saved > 0 => {
            log::debug!(
                "{} saved {saved} personal storage data files",
                crate::LOG_TAG
            );
        }
        Ok(_) => {}
        Err(errors) => {
            for (owner, error) in errors {
                log::error!(
                    "{} failed to save personal storage for {}: {error}",
                    crate::LOG_TAG,
                    mekanism_inventory::personal_storage::format_uuid(owner)
                );
            }
        }
    }
}

/// `Hooks::server_stopped` (`Mekanism.java:340`): clear live maps and reset `PersonalStorageManager`.
pub fn server_stopped() {
    PERSONAL_RESIDENTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    BLOCK_OPENINGS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    ITEM_OPENINGS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    PENDING_ITEM_OPEN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    mekanism_inventory::personal_storage::reset();
}

/// `Hooks::player_container_open`: tracks personal storage block viewers (`OpenersCounter`) and
/// backs held-item menus when opened through `PlayerRef::open_mod_menu`.
pub fn menu_opened(host: &mut dyn ServerHost, event: &PlayerContainerOpenEvent<'_>) {
    let Some(menu) = event.menu else {
        return;
    };
    match event.menu_type {
        PERSONAL_STORAGE_BLOCK_MENU => {
            let Some(pos) = event.pos else {
                return;
            };
            let Some(level) = host.level(event.dimension) else {
                return;
            };
            let Some(entity) = host.block_entity(level, pos) else {
                return;
            };
            let Some(resident) = PERSONAL_RESIDENTS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&entity)
                .cloned()
            else {
                return;
            };
            let is_spectator = host
                .player(event.player)
                .is_some_and(|player| player.is_spectator(host) == Some(true));
            BLOCK_OPENINGS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(
                    event.player,
                    BlockOpening {
                        entity,
                        level,
                        pos,
                        menu,
                    },
                );
            if !is_spectator {
                let change = resident
                    .openers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .open(event.player);
                apply_opener_change(host, &resident, change);
            }
        }
        PERSONAL_STORAGE_ITEM_MENU => {
            let Some(player) = host.player(event.player) else {
                return;
            };
            let pending = PENDING_ITEM_OPEN
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&event.player);
            if let Some(PendingItemOpen {
                hand,
                locked_hotbar,
            }) = pending
                && !back_open_item_menu(host, player, menu, hand, locked_hotbar)
            {
                menu.close_container(host);
            }
        }
        _ => {}
    }
}

/// `Hooks::player_container_close`: updates `OpenersCounter` on block menu close and clears
/// held-item opening tracking on item menu close.
pub fn menu_closed(host: &mut dyn ServerHost, event: &PlayerContainerCloseEvent<'_>) {
    let player_uuid = event.player.uuid();
    match event.menu_type {
        PERSONAL_STORAGE_BLOCK_MENU => {
            let removed = BLOCK_OPENINGS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&player_uuid);
            if let Some(opening) = removed
                && let Some(resident) = PERSONAL_RESIDENTS
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&opening.entity)
                    .cloned()
            {
                let change = resident
                    .openers
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .close(player_uuid);
                apply_opener_change(host, &resident, change);
            }
        }
        PERSONAL_STORAGE_ITEM_MENU => {
            ITEM_OPENINGS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&player_uuid);
            PENDING_ITEM_OPEN
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&player_uuid);
        }
        _ => {}
    }
}

#[cfg(test)]
pub(crate) static PERSONAL_TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MODID, Mekanism};
    use mekanism_components::data::SecurityModeName;
    use mekanism_items::loot::PersonalStorageContentsLoot;
    use mekanism_registration::NamedEntry as _;
    use mekanism_security::frequency::FrequencyType;
    use mekanism_security::frequency::manager as freq_manager;
    use mekanism_security::security::SecurityFrequency;
    use mekanism_test_host::TestHost;
    use mod_api::__private::game::RegistrationContextNew;
    use mod_api::prelude::{BlockEntitiesHost, ItemsHost, KeysHost, PlayersHost};
    use mod_api::{
        BlockFace, BlockHit, BlockState, GameMode, Identifier, ItemKey, LevelDimension, LoadedMods,
        LogicalSide, LoopContext, LoopSide, MenuOpeningItem, MenuSlotContext, ModEntry, TagKey,
    };

    const OWNER_ID: u128 = 0x1111_2222_3333_4444_5555_6666_7777_8888;
    const OTHER_ID: u128 = 0xAAAA_BBBB_CCCC_DDDD_EEEE_FFFF_0000_1111;
    const TRUSTED_ID: u128 = 0x9999_8888_7777_6666_5555_4444_3333_2222;

    struct ServerLoop;

    impl LoopContext for ServerLoop {
        fn side(&self) -> LoopSide {
            LoopSide::Server
        }
        fn is_in_tag(&self, _: ItemKey, _: TagKey<ItemKey>) -> Option<bool> {
            None
        }
        fn items_in_tag(&self, _: TagKey<ItemKey>) -> Option<&[ItemKey]> {
            None
        }
        fn mod_recipe_property_contains(&self, _: &str, _: ItemKey) -> bool {
            false
        }
        fn registry(&self, _: &str) -> Option<&[String]> {
            None
        }
        fn setting(&self, _: &str, _: &str) -> Option<&str> {
            None
        }
        fn mods(&self) -> &LoadedMods {
            unreachable!("unused in personal storage menu_still_valid")
        }
    }

    struct EmptyLevel;

    impl LevelHost for EmptyLevel {
        fn block_entity_data(&self, _: BlockEntityRef) -> Option<Compound> {
            None
        }
    }

    impl LevelRandomHost for EmptyLevel {}

    fn with_mekanism_personal_host<R>(
        tag: &str,
        f: impl FnOnce(&mut TestHost, std::path::PathBuf) -> R,
    ) -> R {
        let _guard = PERSONAL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let entries = || vec![ModEntry::new(MODID, Box::new(Mekanism))];
        mod_api::testing::with_mods(entries().into(), || {
            let mut declared_blocks: Vec<String> = Vec::new();
            {
                let _guard = mod_api::__private::RegistrationGuard::open();
                mod_api::dispatch_blocks(&mod_api::RegistrationContext::new(), &mut |listen| {
                    assert!(listen(&mut |declaration| {
                        declared_blocks.push(declaration.answer.id);
                        Ok(())
                    }));
                });
            }
            for fluid in crate::fluids::all() {
                let id = fluid.entry.block_entry().id_string();
                if !declared_blocks.iter().any(|existing| existing == &id) {
                    declared_blocks.push(id);
                }
            }
            for extra in [
                mekanism_blocks::content::blocktype::parts::BOUNDING_BLOCK,
                "mekanism:personal_barrel",
                "mekanism:personal_chest",
            ] {
                if !declared_blocks.iter().any(|id| id == extra) {
                    declared_blocks.push(extra.to_owned());
                }
            }
            mod_api::__private::part_tests::install_parts_fixture(&entries())
                .expect("Mekanism parts must register cleanly");
            mod_api::__private::resolve_block_entity_types(PERSONAL_STORAGE_IDS, |_| Some(()))
                .expect("Mekanism BE types resolve");
            let block_refs: Vec<&str> = declared_blocks.iter().map(String::as_str).collect();
            mekanism_test_host::resolve_all_block_parts(&block_refs);

            let mut host = TestHost::default();
            crate::test_items::resolve(&mut host.fake);
            host.fake
                .registries
                .menu_type(PERSONAL_STORAGE_BLOCK_MENU, 1)
                .expect("register block menu type");
            host.fake
                .registries
                .menu_type(PERSONAL_STORAGE_ITEM_MENU, 0)
                .expect("register item menu type");

            let world_dir = std::env::temp_dir().join(format!(
                "p51-personal-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = std::fs::remove_dir_all(&world_dir);
            std::fs::create_dir_all(&world_dir).expect("create temp world dir");
            host.world_dir = Some(world_dir.clone());

            server_stopped();
            server_started(&host);
            freq_manager::reset();
            freq_manager::server_load(&host);

            let out = f(&mut host, world_dir.clone());
            server_stopped();
            freq_manager::reset();
            let _ = std::fs::remove_dir_all(&world_dir);
            out
        })
    }

    fn item_stack(host: &TestHost, id: &str, count: u32) -> ItemStack {
        let key = host
            .fake
            .item_key(&Identifier::parse(id).expect("valid item id"))
            .unwrap_or_else(|| panic!("{id} not resolved"));
        ItemStack::new(key, count).expect("valid stack")
    }

    fn has_open_container(host: &TestHost, player: PlayerRef) -> bool {
        player
            .container_menu(host)
            .and_then(|menu| menu.container_id(host))
            .is_some_and(|window| window > 0)
    }

    fn click_block_empty_hand(
        host: &mut TestHost,
        state: BlockState,
        pos: [i32; 3],
        player: u128,
        entity_id: i32,
    ) -> Option<InteractionResult> {
        let click = mod_api::__private::parts_installation::block_click(
            LogicalSide::Server,
            LevelDimension::Overworld,
            pos,
            BlockHit::new(
                [
                    pos[0] as f64 + 0.5,
                    pos[1] as f64 + 1.0,
                    pos[2] as f64 + 0.5,
                ],
                [0, 1, 0],
                false,
            ),
            Hand::Main,
            None,
            (player, entity_id),
            false,
        );
        let mut result = None;
        mod_api::dispatch_use_without_item(HostSide::Server(host), state, &click, &mut result);
        result
    }

    fn place_personal_block(
        host: &mut TestHost,
        block_id: &'static str,
        pos: [i32; 3],
        placer: Option<PlayerRef>,
        stack: &ItemStack,
    ) -> (LevelRef, BlockEntityRef, BlockState) {
        let block_key = host
            .block_key(block_id)
            .unwrap_or_else(|| panic!("{block_id} block key missing"));
        let state = mod_api::__private::block_state_from_ordinal(block_key, 0);
        host.block_entity_templates.insert(block_key, block_id);
        let level = host.fake.level.level();
        assert_eq!(
            level.set_block(host, pos, state, BlockUpdateFlags::CLIENTS),
            Ok(true)
        );
        let entity = host
            .block_entity(level, pos)
            .expect("placed personal storage has a block entity");
        for slot in 0..PERSONAL_STORAGE_SLOTS as u32 {
            host.slots.insert((entity, slot), Ok(None));
        }
        host.index_attachments(mod_api::AttachmentHolder::BlockEntity(entity));
        mod_api::dispatch_on_block_placed_by(
            host,
            mod_api::__private::OnBlockPlacedByCall {
                stack,
                placer,
                level,
                pos,
                state,
                face: BlockFace::Up,
                click: [
                    pos[0] as f64 + 0.5,
                    pos[1] as f64 + 1.0,
                    pos[2] as f64 + 0.5,
                ],
            },
        );
        (level, entity, state)
    }

    #[test]
    fn owner_opens_block_and_item_while_other_player_is_denied_under_private_mode() {
        with_mekanism_personal_host("security-open", |host, _| {
            host.fake.join(OWNER_ID, 1);
            host.fake.join(OTHER_ID, 2);
            host.fake.join(TRUSTED_ID, 3);
            let owner = host.fake.player(OWNER_ID).unwrap();
            let other = host.fake.player(OTHER_ID).unwrap();
            let trusted = host.fake.player(TRUSTED_ID).unwrap();

            // --- Block form: Personal Barrel ---
            let mut placed_stack = item_stack(host, "mekanism:personal_barrel", 1);
            placed_stack.set(&OWNER, OWNER_ID).expect("set owner");
            placed_stack
                .set(&SECURITY, SecurityModeName::Private)
                .expect("set security");
            let pos = [4, 64, 4];
            let (level, entity, state) = place_personal_block(
                host,
                "mekanism:personal_barrel",
                pos,
                Some(owner),
                &placed_stack,
            );
            let block_pos = BlockPos::new(pos[0], pos[1], pos[2]);

            // Other player denied under Private mode.
            let resident = PERSONAL_RESIDENTS
                .lock()
                .unwrap()
                .get(&entity)
                .cloned()
                .expect("resident installed");
            let sec_cap = BlockSecurityUtils::get()
                .security_capability(host, level, block_pos)
                .expect("block security capability");
            assert_eq!(sec_cap.owner_uuid(host), Some(OWNER_ID));
            assert_eq!(sec_cap.security_mode(host), SecurityMode::Private);
            assert!(!BlockSecurityUtils::get().can_access_player(host, other, level, block_pos));
            assert!(BlockSecurityUtils::get().can_access_player(host, owner, level, block_pos));

            assert_eq!(
                click_block_empty_hand(host, state, pos, OTHER_ID, 2),
                Some(InteractionResult::Fail),
                "other player must be denied opening Private personal barrel"
            );
            assert!(!has_open_container(host, other));

            assert_eq!(
                click_block_empty_hand(host, state, pos, OWNER_ID, 1),
                Some(InteractionResult::Consume),
                "owner must open Private personal barrel"
            );
            assert!(has_open_container(host, owner));

            // Switch to Trusted, add TRUSTED_ID to owner's security frequency: trusted allowed, other denied.
            freq_manager::with_manager(|manager| {
                let mut freq = SecurityFrequency::new(OWNER_ID, SecurityMode::Public);
                freq.add_trusted(TRUSTED_ID, "Trusted");
                manager
                    .lookup_for_frequency::<SecurityFrequency>(
                        host,
                        FrequencyType::Security,
                        SecurityMode::Public,
                        None,
                    )
                    .expect("security lookup present")
                    .add_frequency(freq);
            });
            sec_cap.set_security_mode(host, SecurityMode::Trusted, None);
            assert!(BlockSecurityUtils::get().can_access_player(host, trusted, level, block_pos));
            assert!(!BlockSecurityUtils::get().can_access_player(host, other, level, block_pos));

            // Switch to Public -> other opens -> switch back to Private -> other is booted!
            sec_cap.set_security_mode(host, SecurityMode::Public, None);
            assert_eq!(
                click_block_empty_hand(host, state, pos, OTHER_ID, 2),
                Some(InteractionResult::Consume)
            );
            assert!(has_open_container(host, other));
            let other_menu = other
                .container_menu(host)
                .expect("other opened public barrel");
            mod_api::dispatch_player_container_open(
                host,
                OTHER_ID,
                "Other",
                "minecraft:overworld",
                PERSONAL_STORAGE_BLOCK_MENU,
                Some(pos),
                Some(other_menu),
            );
            assert_eq!(resident.openers.lock().unwrap().count(), 1);

            sec_cap.set_security_mode(host, SecurityMode::Private, None);
            assert!(
                !has_open_container(host, other),
                "unauthorized viewer must be booted when mode tightens to Private"
            );
            assert_eq!(resident.openers.lock().unwrap().count(), 0);

            // --- Held-item form: Personal Chest ---
            let mut held = item_stack(host, "mekanism:personal_chest", 1);
            held.set(&OWNER, OWNER_ID).expect("set owner");
            held.set(&SECURITY, SecurityModeName::Private)
                .expect("set security");
            host.fake
                .players
                .get_mut(OTHER_ID)
                .unwrap()
                .slots
                .insert(0, held.clone());
            host.fake
                .players
                .get_mut(OWNER_ID)
                .unwrap()
                .slots
                .insert(0, held.clone());

            // Other player denied opening Private held personal chest.
            let mut item_other_res = None;
            mod_api::dispatch_use_item(
                HostSide::Server(host),
                mod_api::__private::UseItemCall {
                    stack: &held,
                    hand: Hand::Main,
                    player: OTHER_ID,
                    player_entity_id: 2,
                    result: &mut item_other_res,
                },
            );
            assert_eq!(
                item_other_res,
                Some(InteractionResult::Fail),
                "other player must be denied opening Private held item"
            );
            assert!(!has_open_container(host, other));

            // Owner opens Private held personal chest -> assigns storage_id & backs 54 HeldItem slots!
            let mut item_owner_res = None;
            mod_api::dispatch_use_item(
                HostSide::Server(host),
                mod_api::__private::UseItemCall {
                    stack: &held,
                    hand: Hand::Main,
                    player: OWNER_ID,
                    player_entity_id: 1,
                    result: &mut item_owner_res,
                },
            );
            assert_eq!(item_owner_res, Some(InteractionResult::SuccessServer));
            assert!(has_open_container(host, owner));
            let item_menu = owner
                .container_menu(host)
                .expect("owner opened held personal storage menu");
            assert_eq!(
                item_menu.slot_backing(host, 0),
                Some(MenuSlotBacking::Place(MenuSlotPlace::HeldItem {
                    hand: Hand::Main,
                    slot: 0,
                }))
            );
            assert_eq!(
                item_menu.slot_backing(host, 53),
                Some(MenuSlotBacking::Place(MenuSlotPlace::HeldItem {
                    hand: Hand::Main,
                    slot: 53,
                }))
            );
            let live_held = host
                .fake
                .players
                .get(OWNER_ID)
                .unwrap()
                .main_hand()
                .expect("owner still holds chest");
            assert!(
                live_held.get(&PERSONAL_STORAGE_ID).is_some(),
                "opening held storage must assign mekanism:storage_id"
            );
        });
    }

    #[test]
    fn chest_blocked_from_above_refuses_open_while_barrel_opens() {
        with_mekanism_personal_host("chest-blocked", |host, _| {
            host.fake.join(OWNER_ID, 1);
            let owner = host.fake.player(OWNER_ID).unwrap();
            let chest_stack = item_stack(host, "mekanism:personal_chest", 1);
            let chest_pos = [10, 64, 10];
            let (level, _, chest_state) = place_personal_block(
                host,
                "mekanism:personal_chest",
                chest_pos,
                Some(owner),
                &chest_stack,
            );
            host.redstone_conductors
                .insert((level, [chest_pos[0], chest_pos[1] + 1, chest_pos[2]]));
            assert_eq!(
                click_block_empty_hand(host, chest_state, chest_pos, OWNER_ID, 1),
                Some(InteractionResult::Consume)
            );
            assert!(
                !has_open_container(host, owner),
                "solid redstone conductor above personal chest must block opening"
            );

            // Barrel with redstone conductor above still opens (`TileEntityPersonalBarrel`).
            let barrel_stack = item_stack(host, "mekanism:personal_barrel", 1);
            let barrel_pos = [12, 64, 10];
            let (_, _, barrel_state) = place_personal_block(
                host,
                "mekanism:personal_barrel",
                barrel_pos,
                Some(owner),
                &barrel_stack,
            );
            host.redstone_conductors
                .insert((level, [barrel_pos[0], barrel_pos[1] + 1, barrel_pos[2]]));
            assert_eq!(
                click_block_empty_hand(host, barrel_state, barrel_pos, OWNER_ID, 1),
                Some(InteractionResult::Consume)
            );
            assert!(
                has_open_container(host, owner),
                "personal barrel opens even with solid block above"
            );
        });
    }

    #[test]
    fn break_and_place_preserves_component_patched_stack_at_exact_index_without_duplication() {
        with_mekanism_personal_host("break-place", |host, _| {
            host.fake.join(OWNER_ID, 1);
            let owner = host.fake.player(OWNER_ID).unwrap();
            let mut placed_stack = item_stack(host, "mekanism:personal_barrel", 1);
            placed_stack.set(&OWNER, OWNER_ID).expect("set owner");
            placed_stack
                .set(&SECURITY, SecurityModeName::Private)
                .expect("set security");
            let pos = [20, 64, 20];
            let (level, entity, state) = place_personal_block(
                host,
                "mekanism:personal_barrel",
                pos,
                Some(owner),
                &placed_stack,
            );

            // Store a stack with a custom component patch at sparse index 37.
            let mut patched = item_stack(host, "minecraft:iron_ingot", 17);
            patched.set(&OWNER, OWNER_ID).expect("set owner");
            patched
                .set(&SECURITY, SecurityModeName::Trusted)
                .expect("set security");
            host.transaction(|host, tx| entity.set_item_slot(host, tx, 37, Some(patched.clone())))
                .expect("write slot 37");

            // 1) Breaking triggers `pre_remove_side_effects` -> MUST set `keep_contents = true`
            // so the engine does NOT scatter items alongside the dropped personal storage item!
            #[derive(Default)]
            struct RecordingEffects {
                keep: bool,
            }
            impl mod_api::BlockRemovalEffects for RecordingEffects {
                fn set_keep_contents(&mut self, keep: bool) {
                    self.keep = keep;
                }
                fn keep_contents(&self) -> bool {
                    self.keep
                }
                fn drop_slot(
                    &mut self,
                    _stack: Option<ItemStack>,
                ) -> Result<(), mod_api::BlockRemovalEffectError> {
                    Ok(())
                }
                fn spawn_item(
                    &mut self,
                    _stack: ItemStack,
                    _pos: [f64; 3],
                    _motion: Option<[f64; 3]>,
                ) -> Result<(), mod_api::BlockRemovalEffectError> {
                    Ok(())
                }
                fn award_experience(
                    &mut self,
                    _amount: u32,
                    _pos: [f64; 3],
                ) -> Result<(), mod_api::BlockRemovalEffectError> {
                    Ok(())
                }
            }
            let kind = entity.kind(&host.fake).unwrap();
            let mut effects = RecordingEffects::default();
            let empty_nbt = Compound::new();
            let detached =
                mod_api::DetachedBlockEntityData::new("mekanism:personal_barrel", &empty_nbt);
            let view = mod_api::BlockEntityDataView::new(&detached);
            mod_api::dispatch_pre_remove_side_effects(
                &mut EmptyLevel,
                BlockPos::new(pos[0], pos[1], pos[2]),
                state,
                view,
                |run| {
                    let _ = run(&mut effects);
                },
            );
            assert!(
                effects.keep,
                "personal storage must set keep_contents=true to prevent duplicate block-drop scatter"
            );

            // 2) `block_entity_save_additional` saves owner/security components; simulate engine's
            // `encode_removed_block_entity` tag (`id`, `components`, `Items`).
            let mut saved = Compound::new();
            mod_api::dispatch_block_entity_save_additional(
                &host.level_host(),
                kind,
                entity,
                pos,
                level,
                &mut saved,
            );
            saved.insert(
                JavaString::from("id"),
                Tag::String("mekanism:personal_barrel".into()),
            );
            let mut slot_tag = patched
                .to_nbt(&host.fake)
                .expect("patched stack encodes to NBT");
            slot_tag.insert(JavaString::from("Slot"), Tag::Byte(37));
            saved.insert(
                JavaString::from("Items"),
                Tag::List(vec![Tag::Compound(slot_tag)]),
            );

            // 3) Run `PersonalStorageContentsLoot` through the installed `PersonalLootSink` ->
            // assigns `mekanism:storage_id` and stages the exact slot list into `PersonalStorageManager`.
            let loot_be = Tag::Compound(saved);
            let mut patches = vec![
                (OWNER.id().to_owned(), Some(OWNER.encode(OWNER_ID))),
                (
                    SECURITY.id().to_owned(),
                    Some(SECURITY.encode(SecurityModeName::Private)),
                ),
            ];
            let storage_id = PersonalStorageContentsLoot::apply_to_patch_list(
                Some(&loot_be),
                &mut patches,
                &PersonalLootSink,
            )
            .expect("loot function succeeds")
            .expect("occupied personal storage must assign mekanism:storage_id");

            let mut dropped = item_stack(host, "mekanism:personal_barrel", 1);
            dropped.set(&OWNER, OWNER_ID).expect("set owner");
            dropped
                .set(&SECURITY, SecurityModeName::Private)
                .expect("set security");
            dropped
                .set(&PERSONAL_STORAGE_ID, storage_id)
                .expect("set storage_id");

            // 4) Place the dropped item back in survival (count == 1) -> slot 37 has exact
            // stack + component patch, all other 53 slots are empty, and `storage_id` is pruned!
            let pos2 = [25, 64, 20];
            let (_, entity2, _) = place_personal_block(
                host,
                "mekanism:personal_barrel",
                pos2,
                Some(owner),
                &dropped,
            );
            for slot in 0..PERSONAL_STORAGE_SLOTS {
                let got = entity2.item_slot(host, slot as u32).unwrap();
                if slot == 37 {
                    assert_eq!(
                        got.as_ref(),
                        Some(&patched),
                        "slot 37 must preserve item, count, and component patch verbatim"
                    );
                } else {
                    assert!(got.is_none(), "slot {slot} must remain empty");
                }
            }
            assert!(
                !lock_manager().has_inventory(OWNER_ID, storage_id),
                "survival single-stack placement must delete consumed storage_id entry"
            );

            // 5) Creative placement keeps `storage_id` intact (`BlockPersonalStorage.java:36`).
            let creative_id = 0xDEAD_BEEF_CAFE_0001_u128;
            let creative_slot = patched
                .to_nbt(&host.fake)
                .expect("patched stack encodes to NBT");
            lock_manager().stage_loot_slots(OWNER_ID, creative_id, vec![(12, creative_slot)]);
            let mut creative_drop = item_stack(host, "mekanism:personal_barrel", 1);
            creative_drop.set(&OWNER, OWNER_ID).expect("set owner");
            creative_drop
                .set(&PERSONAL_STORAGE_ID, creative_id)
                .expect("set storage_id");
            host.player_game_modes.insert(owner, GameMode::Creative);
            let (_, entity3, _) = place_personal_block(
                host,
                "mekanism:personal_barrel",
                [26, 64, 20],
                Some(owner),
                &creative_drop,
            );
            assert_eq!(entity3.item_slot(host, 12).unwrap(), Some(patched));
            assert!(
                lock_manager().has_inventory(OWNER_ID, creative_id),
                "creative placement must preserve storage_id entry"
            );
        });
    }

    #[test]
    fn held_item_menu_locks_owning_slot_and_refuses_self_move_and_swaps() {
        with_mekanism_personal_host("slot-lock", |host, _| {
            host.fake.join(OWNER_ID, 1);
            let owner = host.fake.player(OWNER_ID).unwrap();
            let selected = 3usize;
            host.fake.players.get_mut(OWNER_ID).unwrap().selected_slot = selected;

            let mut held = item_stack(host, "mekanism:personal_chest", 1);
            held.set(&OWNER, OWNER_ID).expect("set owner");
            host.fake
                .players
                .get_mut(OWNER_ID)
                .unwrap()
                .slots
                .insert(selected as i32, held.clone());

            let res = open_held_storage(host, owner, Hand::Main, &held, PersonalStorageKind::Chest);
            assert_eq!(res, InteractionResult::SuccessServer);
            let menu = owner.container_menu(host).expect("item menu open");
            let window = menu.container_id(host).unwrap_or(1);

            // 1) `menu_slot_rules`: owning hotbar slot (3) is locked; other hotbar slot (4) is unlocked.
            let empty_reader = |_: MenuContainer, _: usize| None;
            let ctx = MenuSlotContext::new(Some(OWNER_ID), None, &empty_reader);
            let (mut may_place, mut may_pickup, mut max_stack) = (true, true, 64);
            mod_api::dispatch_menu_slot_rules(
                host,
                mod_api::__private::MenuSlotRulesCall {
                    menu: PERSONAL_STORAGE_ITEM_MENU,
                    slot: selected,
                    container: MenuContainer::Player,
                    stack: &held,
                    context: &ctx,
                    may_place: &mut may_place,
                    may_pickup: &mut may_pickup,
                    max_stack: &mut max_stack,
                },
            );
            assert!(!may_pickup, "owning hotbar slot must refuse pickup");
            assert!(!may_place, "owning hotbar slot must refuse placement");

            let (mut other_place, mut other_pickup) = (true, true);
            mod_api::dispatch_menu_slot_rules(
                host,
                mod_api::__private::MenuSlotRulesCall {
                    menu: PERSONAL_STORAGE_ITEM_MENU,
                    slot: 4,
                    container: MenuContainer::Player,
                    stack: &held,
                    context: &ctx,
                    may_place: &mut other_place,
                    may_pickup: &mut other_pickup,
                    max_stack: &mut max_stack,
                },
            );
            assert!(
                other_pickup && other_place,
                "non-owning hotbar slot stays unlocked"
            );

            // 2) `menu_clicked`: hotbar swap (`mode == 2`, `button == selected`) and direct click on
            // owning menu slot (`54 + 27 + selected`) are cancelled; swapping another hotbar slot is allowed.
            let mut handled = false;
            mod_api::dispatch_menu_clicked(
                host,
                mod_api::__private::MenuClickedCall {
                    menu: PERSONAL_STORAGE_ITEM_MENU,
                    uuid: OWNER_ID,
                    window,
                    slot: 0,
                    button: selected as i32,
                    mode: 2,
                    handled: &mut handled,
                },
            );
            assert!(handled, "hotbar swap of owning slot must be blocked");

            let mut handled = false;
            mod_api::dispatch_menu_clicked(
                host,
                mod_api::__private::MenuClickedCall {
                    menu: PERSONAL_STORAGE_ITEM_MENU,
                    uuid: OWNER_ID,
                    window,
                    slot: (MENU_HOTBAR_START + selected) as i32,
                    button: 0,
                    mode: 0,
                    handled: &mut handled,
                },
            );
            assert!(
                handled,
                "direct click on owning hotbar slot must be blocked"
            );

            let mut handled = false;
            mod_api::dispatch_menu_clicked(
                host,
                mod_api::__private::MenuClickedCall {
                    menu: PERSONAL_STORAGE_ITEM_MENU,
                    uuid: OWNER_ID,
                    window,
                    slot: 0,
                    button: 4,
                    mode: 2,
                    handled: &mut handled,
                },
            );
            assert!(!handled, "hotbar swap with non-owning slot must be allowed");

            // 3) Offhand opening: F-swap (`mode == 2`, `button == 40`) is blocked; hotbar swaps allowed.
            menu.close_container(host);
            host.fake
                .players
                .get_mut(OWNER_ID)
                .unwrap()
                .slots
                .insert(-106, held.clone());
            let off_res =
                open_held_storage(host, owner, Hand::Off, &held, PersonalStorageKind::Chest);
            assert_eq!(off_res, InteractionResult::SuccessServer);

            let mut handled = false;
            mod_api::dispatch_menu_clicked(
                host,
                mod_api::__private::MenuClickedCall {
                    menu: PERSONAL_STORAGE_ITEM_MENU,
                    uuid: OWNER_ID,
                    window,
                    slot: 0,
                    button: OFFHAND_SLOT,
                    mode: 2,
                    handled: &mut handled,
                },
            );
            assert!(
                handled,
                "offhand F-swap must be blocked when opened from offhand"
            );

            let mut handled = false;
            mod_api::dispatch_menu_clicked(
                host,
                mod_api::__private::MenuClickedCall {
                    menu: PERSONAL_STORAGE_ITEM_MENU,
                    uuid: OWNER_ID,
                    window,
                    slot: 0,
                    button: selected as i32,
                    mode: 2,
                    handled: &mut handled,
                },
            );
            assert!(
                !handled,
                "main hotbar swap allowed when opened from offhand"
            );

            // 4) `menu_still_valid` closes when opening item no longer matches.
            let mut valid = true;
            mod_api::dispatch_menu_still_valid(
                &ServerLoop,
                OWNER_ID,
                PERSONAL_STORAGE_ITEM_MENU,
                None,
                [0.0; 3],
                Some(MenuOpeningItem::new(Hand::Off, false)),
                &mut valid,
            );
            assert!(!valid, "mismatched opening stack must invalidate item menu");
        });
    }

    #[test]
    fn external_automation_is_gated_by_effective_security_mode() {
        with_mekanism_personal_host("automation-security", |host, _| {
            host.fake.join(OWNER_ID, 1);
            let owner = host.fake.player(OWNER_ID).unwrap();
            let mut placed = item_stack(host, "mekanism:personal_barrel", 1);
            placed.set(&OWNER, OWNER_ID).expect("set owner");
            placed
                .set(&SECURITY, SecurityModeName::Private)
                .expect("set security");
            let pos = [30, 64, 30];
            let (level, entity, _) =
                place_personal_block(host, "mekanism:personal_barrel", pos, Some(owner), &placed);
            let block_pos = BlockPos::new(pos[0], pos[1], pos[2]);
            let stone = ItemResource::of(&item_stack(host, "minecraft:stone", 1));

            // Private mode: external ITEMS capability refuses insert; Public mode allows insert & extract.
            let items = level
                .capability(host, &ITEMS, pos, Some(Direction::Up))
                .expect("personal barrel exposes ITEMS capability");
            let inserted_private = host
                .transaction(|host, tx| items.insert_at(host, tx, 0, &stone, 5))
                .expect("tx ok");
            assert_eq!(
                inserted_private, 0,
                "Private mode must refuse external insert"
            );

            let sec = BlockSecurityUtils::get()
                .security_capability(host, level, block_pos)
                .unwrap();
            sec.set_security_mode(host, SecurityMode::Public, None);
            let inserted_public = host
                .transaction(|host, tx| items.insert_at(host, tx, 0, &stone, 5))
                .expect("tx ok");
            assert_eq!(inserted_public, 5, "Public mode must allow external insert");
            assert_eq!(
                entity.item_slot(host, 0).unwrap().map(|s| s.count()),
                Some(5)
            );

            let extracted_public = host
                .transaction(|host, tx| items.extract_at(host, tx, 0, &stone, 3))
                .expect("tx ok");
            assert_eq!(
                extracted_public, 3,
                "Public mode must allow external extract"
            );
            assert_eq!(
                entity.item_slot(host, 0).unwrap().map(|s| s.count()),
                Some(2)
            );

            // Tightening back to Private refuses external extraction of remaining items.
            sec.set_security_mode(host, SecurityMode::Private, None);
            let extracted_private = host
                .transaction(|host, tx| items.extract_at(host, tx, 0, &stone, 2))
                .expect("tx ok");
            assert_eq!(
                extracted_private, 0,
                "Private mode must refuse external extract"
            );
        });
    }
}
