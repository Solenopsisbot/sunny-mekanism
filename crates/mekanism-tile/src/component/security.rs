// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The security component (`TileComponentSecurity`): who owns a machine, and who may use it.
//!
//! The tile's security lives in two places, exactly as upstream: the *mode* (`SecurityMode`, public,
//! private or trusted) is this component's own field, and the *owner* is a security frequency — the
//! owner's `SecurityFrequency` in the world's frequency manager — whose trusted list is edited at the
//! security desk. Setting an owner selects that frequency (through the frequency component); clearing
//! it releases it. The access checks themselves are package B3's (`SecurityUtils`); this component only
//! carries the data they read and tells the tile when the mode changes.
//!
//! # What is saved
//!
//! | Key | Field | Written when |
//! |---|---|---|
//! | `security_mode` | [`TileComponentSecurity::mode`] | not public |
//! | `owner` | [`TileComponentSecurity::owner`] | always (nullable) |
//!
//! The reduced client tag also carries `owner_name`, which is a display lookup rather than state, so
//! it is not saved with the world.

use std::sync::{Arc, Mutex, MutexGuard};

use mekanism_api::security::SecurityMode;
use mekanism_api::serialization_constants;
use mekanism_components::nbt_codec::{decode_uuid_tag, encode_uuid_tag};
use mekanism_components::registry::descriptors::{OWNER, SECURITY};
use mekanism_menus::sync::{Syncable, TrackedList};
use mekanism_security::FrequencyType;
use mekanism_security::frequency::identity::{from_security_mode_name, to_security_mode_name};
use mekanism_security::security::SecurityFrequency;
use mod_api::{
    AttachmentKey, BlockEntityRef, Compound, Host, ItemStack, JavaString, LevelRef,
    OnBlockPlacedByEvent, PlayerRef, ServerHost, Tag,
};

use super::TileComponent;
use super::frequency::{ManagerBinding, TileComponentFrequency, Track, security_identity};
use super::host::ComponentHost;

/// A machine's owner and security mode (`TileComponentSecurity`).
pub struct TileComponentSecurity {
    host: Arc<dyn ComponentHost>,
    frequency: Arc<TileComponentFrequency>,
    state: Arc<Mutex<SecurityState>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct SecurityState {
    owner: Option<u128>,
    owner_name: Option<String>,
    mode: SecurityMode,
}

impl Clone for TileComponentSecurity {
    fn clone(&self) -> Self {
        Self {
            host: Arc::clone(&self.host),
            frequency: Arc::clone(&self.frequency),
            state: Arc::clone(&self.state),
        }
    }
}

impl TileComponentSecurity {
    /// The security component of a tile, which tracks the security frequency
    /// (`new(tile)` with `tile.getFrequencyComponent().track(FrequencyTypes.SECURITY, true, false, true)`).
    ///
    /// `frequency` is the tile's one frequency component, not a copy: the owner's security
    /// frequency is selected on it and re-checked by its `tick_server` (`Arc`, so the two handles
    /// are the same value).
    pub fn new(host: Arc<dyn ComponentHost>, frequency: Arc<TileComponentFrequency>) -> Self {
        // The GUI syncs the selected frequency; a change invalidates capabilities and tells the
        // neighbours; the list cache is the security desk's, not this tile's.
        frequency.track(FrequencyType::Security, Track::new(true, false, true));
        Self {
            host,
            frequency,
            state: Arc::new(Mutex::new(SecurityState::default())),
        }
    }

    fn lock(&self) -> MutexGuard<'_, SecurityState> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// The frequency component this component reads its owner's trusted list from
    /// (`getFrequencyComponent`).
    pub fn frequency(&self) -> &Arc<TileComponentFrequency> {
        &self.frequency
    }

    /// The owner's UUID (`getOwnerUUID`).
    pub fn owner_uuid(&self) -> Option<u128> {
        self.lock().owner
    }

    /// The owner's last known name, once the client has been told (`getOwnerName`).
    pub fn owner_name(&self) -> Option<String> {
        self.lock().owner_name.clone()
    }

    /// Sets the owner (`setOwnerUUID`), selecting or releasing the owner's security frequency.
    ///
    /// The client only stores the UUID: frequency lookups exist on the server, and the client learns
    /// the frequency through sync.
    pub fn set_owner_uuid(&self, host: &mut dyn ServerHost, owner: Option<u128>) {
        self.lock().owner = owner;
        if self.host.is_client_side() {
            return;
        }
        match owner {
            None => self
                .frequency
                .unset_frequency(host, FrequencyType::Security),
            Some(owner) => self.frequency.set_frequency_from_data(
                host,
                FrequencyType::Security,
                &security_identity(owner),
                Some(owner),
            ),
        }
    }

    /// Apply the item's implicit security components, then claim an unowned block for its placer.
    /// A dispenser supplies no placer. A missing item component leaves the tile field intact.
    pub fn apply_placement(
        &self,
        host: &mut dyn ServerHost,
        stack: &ItemStack,
        placer: Option<u128>,
    ) {
        if let Some(mode) = stack.get(&SECURITY) {
            self.lock().mode = from_security_mode_name(mode);
        }
        if let Some(owner) = stack
            .get(&OWNER)
            .or_else(|| placer.filter(|_| self.owner_uuid().is_none()))
        {
            self.set_owner_uuid(host, Some(owner));
        }
    }

    /// Collect the block's implicit components on a picked or dropped stack.
    pub fn collect_implicit(&self, stack: &mut ItemStack) -> bool {
        let state = self.lock();
        stack
            .set(&SECURITY, to_security_mode_name(state.mode))
            .is_ok()
            && state
                .owner
                .is_none_or(|owner| stack.set(&OWNER, owner).is_ok())
    }

    /// The machine's security mode (`getMode`).
    pub fn mode(&self) -> SecurityMode {
        self.lock().mode
    }

    /// Sets the mode, telling the tile so it can close menus that may no longer be opened
    /// (`setMode`).
    pub fn set_mode(&self, mode: SecurityMode) {
        let old = {
            let mut state = self.lock();
            if state.mode == mode {
                return;
            }
            let old = state.mode;
            state.mode = mode;
            old
        };
        self.host.on_security_changed(old, mode);
    }

    /// `deserialize`: the mode and the owner's UUID.
    ///
    /// The owner is taken as-is: the frequency data was already read by the frequency component (or
    /// cleared by an item's owner change, which the block's placement updates).
    pub fn deserialize(&self, tag: &Compound) {
        let mode = match tag.get(&JavaString::from(serialization_constants::SECURITY_MODE)) {
            Some(Tag::String(mode)) => SecurityMode::from_serialized_name(&mode.to_string_lossy())
                .unwrap_or(SecurityMode::Public),
            _ => SecurityMode::Public,
        };
        let owner = tag
            .get(&JavaString::from(serialization_constants::OWNER_UUID))
            .and_then(decode_uuid_tag);
        let mut state = self.lock();
        state.mode = mode;
        if let Some(owner) = owner {
            state.owner = Some(owner);
        }
    }

    /// `serialize`: the mode when it is not public, and the owner.
    pub fn serialize(&self, tag: &mut Compound) {
        let state = self.lock();
        if state.mode != SecurityMode::Public {
            tag.insert(
                JavaString::from(serialization_constants::SECURITY_MODE),
                Tag::String(JavaString::from(state.mode.serialized_name())),
            );
        }
        if let Some(owner) = state.owner {
            tag.insert(
                JavaString::from(serialization_constants::OWNER_UUID),
                encode_uuid_tag(owner),
            );
        }
    }

    /// `addToUpdateTag`: the owner, its name and a non-public mode.
    pub fn add_to_update_tag(&self, tag: &mut Compound) {
        let state = self.lock();
        if let Some(owner) = state.owner {
            tag.insert(
                JavaString::from(serialization_constants::OWNER_UUID),
                encode_uuid_tag(owner),
            );
            let name = self.host.last_known_username(Some(owner));
            tag.insert(
                JavaString::from(serialization_constants::OWNER_NAME),
                Tag::String(JavaString::from(name.as_str())),
            );
        }
        if state.mode != SecurityMode::Public {
            tag.insert(
                JavaString::from(serialization_constants::SECURITY_MODE),
                Tag::String(JavaString::from(state.mode.serialized_name())),
            );
        }
    }

    /// `readFromUpdateTag`: the mode, the owner and its name.
    pub fn read_from_update_tag(&self, tag: &Compound) {
        let mode = match tag.get(&JavaString::from(serialization_constants::SECURITY_MODE)) {
            Some(Tag::String(mode)) => SecurityMode::from_serialized_name(&mode.to_string_lossy())
                .unwrap_or(SecurityMode::Public),
            _ => SecurityMode::Public,
        };
        let mut state = self.lock();
        state.mode = mode;
        if let Some(owner) = tag
            .get(&JavaString::from(serialization_constants::OWNER_UUID))
            .and_then(decode_uuid_tag)
        {
            state.owner = Some(owner);
        }
        if let Some(Tag::String(name)) =
            tag.get(&JavaString::from(serialization_constants::OWNER_NAME))
        {
            state.owner_name = Some(name.to_string_lossy());
        }
    }
}

impl TileComponent for TileComponentSecurity {
    fn component_key(&self) -> &str {
        serialization_constants::COMPONENT_SECURITY
    }

    fn save(&self, tag: &mut Compound) {
        self.serialize(tag);
    }

    fn load_tag(&mut self, tag: &Compound) {
        self.deserialize(tag);
    }

    fn save_update_tag(&self, tag: &mut Compound) {
        self.add_to_update_tag(tag);
    }

    fn load_update_tag(&mut self, tag: &Compound) {
        self.read_from_update_tag(tag);
    }

    fn track(&self, tracked: &mut TrackedList) {
        // Java's `SyncableEnum.create(SecurityMode.BY_ID, PUBLIC, getMode, setMode)`. `SecurityMode`
        // has no `SyncOrdinal` in `mekanism-menus` (that crate's trait, so the impl belongs there), so
        // the ordinal travels as a plain `i32`, which is what the enum syncable sends anyway.
        tracked.track(Syncable::create(
            0,
            {
                let state = Arc::clone(&self.state);
                move || {
                    i32::try_from(
                        state
                            .lock()
                            .unwrap_or_else(|poison| poison.into_inner())
                            .mode
                            .ordinal(),
                    )
                    .unwrap_or(0)
                }
            },
            {
                let state = Arc::clone(&self.state);
                let host = Arc::clone(&self.host);
                move |ordinal| {
                    let mode = SecurityMode::by_id(ordinal);
                    let old = {
                        let mut state = state.lock().unwrap_or_else(|poison| poison.into_inner());
                        let old = state.mode;
                        state.mode = mode;
                        old
                    };
                    host.on_security_changed(old, mode);
                }
            },
        ));
    }
}

/// Security state for a placed machine that selects its owner's frequency in the world manager.
#[derive(Clone)]
pub struct PlacedSecurity {
    pub component: TileComponentSecurity,
    binding: Arc<ManagerBinding<SecurityFrequency>>,
}

impl PlacedSecurity {
    pub fn new(host: Arc<dyn ComponentHost>) -> Self {
        let owner_host = Arc::clone(&host);
        let binding = ManagerBinding::new(Arc::new(move || owner_host.owner()));
        let frequency = Arc::new(TileComponentFrequency::new(host.clone(), binding.clone()));
        Self {
            component: TileComponentSecurity::new(host, frequency),
            binding,
        }
    }

    /// Set the manager's location on placement or when loading a saved machine.
    pub fn set_place(&self, level: LevelRef, tile: BlockEntityRef) {
        self.binding.set_place(level, tile);
    }

    /// Item Part delegate. Release the attachment borrow before selecting the owner's frequency.
    pub fn on_block_placed_by<T: Send + Sync + 'static>(
        host: &mut dyn ServerHost,
        event: &OnBlockPlacedByEvent<'_>,
        key: &AttachmentKey<T>,
        security: impl FnOnce(&T) -> Option<Self>,
    ) {
        let Some(entity) = host.block_entity(event.level, event.pos) else {
            return;
        };
        if let Some(tile) = Self::read(host, entity, key, security) {
            tile.set_place(event.level, entity);
            tile.component
                .apply_placement(host, event.stack, event.placer.map(PlayerRef::uuid));
        }
    }

    /// Copy into the stack prepared by the block's clone_item_stack or drop handler.
    pub fn copy_components<T: Send + Sync + 'static>(
        host: &dyn Host,
        level: LevelRef,
        pos: [i32; 3],
        stack: &mut ItemStack,
        key: &AttachmentKey<T>,
        security: impl FnOnce(&T) -> Option<Self>,
    ) -> bool {
        host.block_entity(level, pos)
            .and_then(|entity| Self::read(host, entity, key, security))
            .is_some_and(|tile| tile.component.collect_implicit(stack))
    }

    fn read<T: Send + Sync + 'static>(
        host: &dyn Host,
        entity: BlockEntityRef,
        key: &AttachmentKey<T>,
        security: impl FnOnce(&T) -> Option<Self>,
    ) -> Option<Self> {
        match mod_api::read_state(host, entity, key, |data| data.and_then(security)) {
            Ok(security) => security,
            Err(error) => {
                log::error!("Failed to read security state for {entity:?}: {error:?}");
                None
            }
        }
    }
}

#[cfg(test)]
mod placement_tests {
    use super::*;
    use crate::component::host::DetachedHost;
    use mekanism_components::data::SecurityModeName;
    use mod_api::{Identifier, prelude::ItemsHost, testing::FakeHost};

    #[test]
    fn owner_and_mode_survive_collection_and_placement_by_another_player() {
        // BlockMekanism.java:188–194 claims only unowned blocks.
        // TileComponentSecurity.java:93–98,109–113 transfers both implicit components.
        let mut host = FakeHost::new();
        let ids = ["minecraft:stone", "minecraft:cobblestone", "minecraft:dirt"];
        let _ = host
            .registries
            .resolve_items(ids.map(|id| Identifier::parse(id).unwrap()));
        let item = host.item_key(&Identifier::parse(ids[0]).unwrap()).unwrap();
        let blank = ItemStack::of(item);
        let original = PlacedSecurity::new(Arc::new(DetachedHost::default())).component;
        original.apply_placement(&mut host, &blank, None);
        assert_eq!(original.owner_uuid(), None);
        original.apply_placement(&mut host, &blank, Some(7));
        assert_eq!(original.owner_uuid(), Some(7));
        original.set_mode(SecurityMode::Private);
        let mut collected = ItemStack::of(item);
        assert!(original.collect_implicit(&mut collected));
        assert_eq!(collected.get(&OWNER), Some(7));
        assert_eq!(collected.get(&SECURITY), Some(SecurityModeName::Private));

        let replacement = PlacedSecurity::new(Arc::new(DetachedHost::default())).component;
        replacement.apply_placement(&mut host, &collected, Some(9));
        assert_eq!(replacement.owner_uuid(), Some(7));
        assert_eq!(replacement.mode(), SecurityMode::Private);
    }
}
