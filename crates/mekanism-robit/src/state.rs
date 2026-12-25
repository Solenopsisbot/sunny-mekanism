// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Robit's saved and synced fields, and the accessors another system reads them through.
//!
//! Java keeps them in three places: seven `SynchedEntityData` entries (owner UUID, owner name,
//! security mode, follow, drop pickup, whether the base skin was chosen by hand, and the skin),
//! three NBT fields written by `addAdditionalSaveData` (the same owner, mode, flags and skin plus
//! the home location), and the two containers (`ContainerType.ITEM` and `ContainerType.ENERGY`).
//!
//! Here they are one [`RobitState`] attachment, saved with the entity through its codec. The
//! containers are not part of it: the items live in [`crate::inventory`], and the energy is the
//! scalar [`RobitState::energy`] the container's own save format writes under
//! `mekanism_api::serialization_constants::ENERGY`.

use crate::skin::{
    DEFAULT_SECURITY_MODE, RobitSkinLookup, SkinChange, base_skin, plan_skin_change,
};
use crate::smelting::SmeltingErrors;
use mekanism_api::robit::BASE_SKIN_ID;
use mekanism_api::security::{OwnerObject, SecurityMode, SecurityObject};
use mekanism_components::nbt_codec::{encode_uuid_tag, uuid_from_int_array};
use mekanism_menus::recipes_used::{AwardedRecipe, RecipesUsed};
use mod_api::{
    AttachmentCodec, AttachmentDescriptor, AttachmentError, AttachmentKey, AttachmentSyncCodec,
    BlockPos, Compound, EntityRef, GlobalPos, Holder, Host, Identifier, JavaString, Tag,
};

/// The attachment the Robit's fields live in (`mekanism:robit_state`).
pub const ROBIT_STATE_ATTACHMENT_ID: &str = "mekanism:robit_state";

/// The datapack registry Robit skins load from (`MekanismRegistries.Keys.ROBIT_SKINS`).
pub const ROBIT_SKIN_REGISTRY: &str = "mekanism:robit_skin";

/// The NBT keys the Robit's fields are saved under
/// (`SerializationConstants`, as `addAdditionalSaveData`/`readAdditionalSaveData` write them).
pub mod keys {
    pub use mekanism_api::serialization_constants::{
        ENERGY, FOLLOW, HOME_LOCATION, OWNER_UUID, PICKUP_DROPS, PROGRESS, SECURITY_MODE, SKIN,
    };
}

/// Everything a Robit remembers (`EntityRobit`'s fields).
#[derive(Clone, Debug, PartialEq)]
pub struct RobitState {
    /// The owner's UUID, or `None` while unclaimed.
    pub owner: Option<u128>,
    /// The owner's last known name (`OWNER_NAME`, synced but not saved).
    pub owner_name: String,
    /// The security mode (`SECURITY`).
    pub security_mode: SecurityMode,
    /// Whether it follows its owner (`FOLLOW`).
    pub follow: bool,
    /// Whether it picks drops up (`PICKUP_DROPS`).
    pub drop_pickup: bool,
    /// Whether the player chose the base skin by hand (`DEFAULT_SKIN_MANUALLY_SELECTED`), which
    /// stops the holiday manager from changing it.
    pub default_skin_manually_selected: bool,
    /// The skin it wears (`SKIN`).
    pub skin: Identifier,
    /// The chargepad it calls home (`HOME_LOCATION`).
    pub home: Option<GlobalPos>,
    /// The energy it holds (`ContainerType.ENERGY`).
    pub energy: i64,
    /// Inventory and other carried item components. Entity-owned fields are written from live state.
    pub item_components: Compound,
    /// The smelting operation's progress in ticks (`ProgressRecipeCacheLookupMonitor.operatingTicks`).
    pub progress: i32,
    /// Used recipes and experience tracking (`ProgressRecipeCacheLookupMonitor` with `hasItemOutput = true`).
    pub recipes_used: RecipesUsed,
    /// The four runtime tracked smelting errors (`EntityRobit.trackedErrors`, synced to the smelting menu).
    pub tracked_errors: SmeltingErrors,
}

impl Default for RobitState {
    fn default() -> Self {
        Self {
            owner: None,
            owner_name: String::new(),
            security_mode: DEFAULT_SECURITY_MODE,
            follow: crate::entity::DEFAULT_FOLLOW,
            drop_pickup: crate::entity::DEFAULT_DROP_PICKUP,
            default_skin_manually_selected: false,
            skin: base_skin(),
            home: None,
            energy: 0,
            item_components: Compound::new(),
            progress: 0,
            recipes_used: RecipesUsed::new(true),
            tracked_errors: SmeltingErrors::new(),
        }
    }
}

impl RobitState {
    /// A fresh Robit's state: unowned, public, not following, not picking up, base skin, no home.
    pub fn new() -> Self {
        Self::default()
    }

    /// The state saved in `compound` (`readAdditionalSaveData`), or a fresh state when a field is
    /// missing.
    pub fn from_compound(compound: &Compound) -> Self {
        let mut recipes_used = RecipesUsed::new(true);
        recipes_used.load(compound);
        Self {
            owner: compound.get(&keys::OWNER_UUID.into()).and_then(read_owner),
            // EntityRobit.java:490 uses read(SecurityMode.CODEC).orElse(PUBLIC).
            // A missing value or an unrecognized enum name leaves the read empty.
            security_mode: match compound.get(&keys::SECURITY_MODE.into()) {
                Some(Tag::String(mode)) => {
                    SecurityMode::from_serialized_name(&mode.to_string_lossy())
                        .unwrap_or(DEFAULT_SECURITY_MODE)
                }
                _ => DEFAULT_SECURITY_MODE,
            },
            follow: matches!(compound.get(&keys::FOLLOW.into()), Some(Tag::Byte(1))),
            drop_pickup: matches!(compound.get(&keys::PICKUP_DROPS.into()), Some(Tag::Byte(1))),
            default_skin_manually_selected: matches!(
                compound.get(&"default_manually_selected".into()),
                Some(Tag::Byte(1))
            ),
            item_components: match compound.get(&"components".into()) {
                Some(Tag::Compound(patch)) => patch.clone(),
                _ => Compound::new(),
            },
            skin: match compound.get(&keys::SKIN.into()) {
                Some(Tag::String(skin)) => Identifier::parse(&skin.to_string_lossy())
                    .unwrap_or_else(|e| {
                        log::error!("invalid saved Robit skin: {e:?}");
                        base_skin()
                    }),
                _ => base_skin(),
            },
            energy: match compound.get(&keys::ENERGY.into()) {
                Some(Tag::Long(energy)) => *energy,
                Some(Tag::Int(energy)) => i64::from(*energy),
                _ => 0,
            },
            home: read_home(compound),
            progress: match compound.get(&keys::PROGRESS.into()) {
                Some(Tag::Int(progress)) => *progress,
                _ => 0,
            },
            recipes_used,
            ..Default::default()
        }
    }

    /// The state's saved form (`addAdditionalSaveData`).
    pub fn to_compound(&self) -> Compound {
        let mut compound = Compound::new();
        if let Some(owner) = self.owner {
            compound.insert(keys::OWNER_UUID.into(), encode_uuid_tag(owner));
        }
        compound.insert(
            keys::SECURITY_MODE.into(),
            Tag::String(JavaString::from(self.security_mode.serialized_name())),
        );
        compound.insert(
            "default_manually_selected".into(),
            Tag::Byte(i8::from(self.default_skin_manually_selected)),
        );
        if !self.item_components.is_empty() {
            compound.insert(
                "components".into(),
                Tag::Compound(self.item_components.clone()),
            );
        }
        compound.insert(keys::FOLLOW.into(), Tag::Byte(i8::from(self.follow)));
        compound.insert(
            keys::PICKUP_DROPS.into(),
            Tag::Byte(i8::from(self.drop_pickup)),
        );
        compound.insert(
            keys::SKIN.into(),
            Tag::String(JavaString::from(self.skin.as_str())),
        );
        compound.insert(keys::ENERGY.into(), Tag::Long(self.energy));
        if let Some(home) = &self.home {
            compound.insert(
                keys::HOME_LOCATION.into(),
                Tag::Compound(home_compound(home)),
            );
        }
        compound.insert(keys::PROGRESS.into(), Tag::Int(self.progress));
        self.recipes_used.save(&mut compound);
        compound
    }

    /// The seven `SynchedEntityData` fields (`EntityRobit.java:153-161, 268-278`) sent to
    /// tracking clients: owner, cached owner name, security mode, follow, drop pickup, manual
    /// base-skin selection and active skin. Server-only cargo, home, energy, progress and used
    /// recipes are omitted.
    pub fn to_sync_compound(&self) -> Compound {
        let mut compound = Compound::new();
        if let Some(owner) = self.owner {
            compound.insert(keys::OWNER_UUID.into(), encode_uuid_tag(owner));
        }
        compound.insert(
            "owner_name".into(),
            Tag::String(JavaString::from(self.owner_name.as_str())),
        );
        compound.insert(
            keys::SECURITY_MODE.into(),
            Tag::String(JavaString::from(self.security_mode.serialized_name())),
        );
        compound.insert(keys::FOLLOW.into(), Tag::Byte(i8::from(self.follow)));
        compound.insert(
            keys::PICKUP_DROPS.into(),
            Tag::Byte(i8::from(self.drop_pickup)),
        );
        compound.insert(
            "default_manually_selected".into(),
            Tag::Byte(i8::from(self.default_skin_manually_selected)),
        );
        compound.insert(
            keys::SKIN.into(),
            Tag::String(JavaString::from(self.skin.as_str())),
        );
        compound
    }

    /// Decodes a synced client replica from [`Self::to_sync_compound`].
    pub fn from_sync_compound(compound: &Compound) -> Self {
        Self {
            owner: compound.get(&keys::OWNER_UUID.into()).and_then(read_owner),
            owner_name: match compound.get(&"owner_name".into()) {
                Some(Tag::String(name)) => name.to_string_lossy(),
                _ => String::new(),
            },
            security_mode: match compound.get(&keys::SECURITY_MODE.into()) {
                Some(Tag::String(mode)) => {
                    SecurityMode::from_serialized_name(&mode.to_string_lossy())
                        .unwrap_or(DEFAULT_SECURITY_MODE)
                }
                _ => DEFAULT_SECURITY_MODE,
            },
            follow: matches!(compound.get(&keys::FOLLOW.into()), Some(Tag::Byte(1))),
            drop_pickup: matches!(compound.get(&keys::PICKUP_DROPS.into()), Some(Tag::Byte(1))),
            default_skin_manually_selected: matches!(
                compound.get(&"default_manually_selected".into()),
                Some(Tag::Byte(1))
            ),
            skin: match compound.get(&keys::SKIN.into()) {
                Some(Tag::String(skin)) => Identifier::parse(&skin.to_string_lossy())
                    .unwrap_or_else(|e| {
                        log::error!("invalid synced Robit skin: {e:?}");
                        base_skin()
                    }),
                _ => base_skin(),
            },
            ..Default::default()
        }
    }

    /// The home's position, unchanged (`getHome`).
    pub fn home(&self) -> Option<GlobalPos> {
        self.home.clone()
    }

    /// Whether the Robit still wears the base skin (`getSkinId() == MekanismRobitSkins.BASE`).
    pub fn wears_base_skin(&self) -> bool {
        self.skin.as_str() == BASE_SKIN_ID
    }

    /// Applies a decided skin change (`setSkin`'s writes): the skin, and the manual-selection flag
    /// when the base skin was chosen.
    pub fn apply_skin_change(&mut self, change: &SkinChange) -> bool {
        match change {
            SkinChange::Unchanged { .. } => true,
            SkinChange::Refused { .. } => false,
            SkinChange::Applied {
                skin,
                default_selected,
                ..
            } => {
                self.skin = skin.clone();
                if *default_selected {
                    self.default_skin_manually_selected = true;
                }
                true
            }
        }
    }
}

/// The Robit's state attachment (`AttachmentDescriptor`), saved with the entity and synced to
/// tracking clients for rendering and screen state (`EntityRobit.java:153-161, 268-278`).
pub fn robit_state_descriptor() -> AttachmentDescriptor<RobitState> {
    AttachmentDescriptor::new(ROBIT_STATE_ATTACHMENT_ID, RobitState::new)
        .serialize(robit_state_codec())
        .sync(robit_state_sync_codec())
}

/// The codec that saves [`RobitState`] as [`RobitState::to_compound`] writes it.
pub fn robit_state_codec() -> AttachmentCodec<RobitState> {
    AttachmentCodec {
        encode: |state, _| Ok(Some(state.to_compound())),
        decode: |compound, _| Ok(RobitState::from_compound(compound)),
    }
}

/// The codec that syncs [`RobitState`]'s client-visible fields (`SynchedEntityData`).
pub fn robit_state_sync_codec() -> AttachmentSyncCodec<RobitState> {
    AttachmentSyncCodec {
        encode: |state, _, _| Ok(Some(state.to_sync_compound())),
        decode: |compound, _| Ok(RobitState::from_sync_compound(compound)),
    }
}

/// A Robit's state, reached through the entity it belongs to.
///
/// Every accessor reads or writes the attachment through the host, as a handle's own methods do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RobitStateHandle {
    entity: EntityRef,
    key: AttachmentKey<RobitState>,
}

impl RobitStateHandle {
    /// The state of `entity`, stored under `key`.
    pub fn new(entity: EntityRef, key: AttachmentKey<RobitState>) -> Self {
        Self { entity, key }
    }

    /// The entity the state belongs to.
    pub fn entity(&self) -> EntityRef {
        self.entity
    }

    fn holder(&self) -> Holder {
        Holder::Entity(self.entity.id().get())
    }

    /// A copy of the state, or the default when the entity carries none yet.
    pub fn state(&self, host: &mut dyn Host) -> Result<RobitState, AttachmentError> {
        self.key.get(host, self.holder(), Clone::clone)
    }

    /// Whether the entity carries a state value at all.
    pub fn has_state(&self, host: &mut dyn Host) -> Result<bool, AttachmentError> {
        self.key.has(host, self.holder())
    }

    /// Projects the existing state without inserting a default.
    pub fn read<R>(&self, host: &dyn Host, read: impl FnOnce(&RobitState) -> R) -> Option<R> {
        self.key
            .read(host, self.holder(), |state| state.map(read))
            .inspect_err(|error| log::error!("reading Robit state: {error:?}"))
            .ok()
            .flatten()
    }

    /// Replaces the state, or edits it in place through `edit` on a copy.
    pub fn edit<R>(
        &self,
        host: &mut dyn Host,
        edit: impl FnOnce(&mut RobitState) -> R,
    ) -> Result<R, AttachmentError> {
        let mut state = self.key.get(host, self.holder(), Clone::clone)?;
        let answer = edit(&mut state);
        self.key.set(host, self.holder(), state)?;
        Ok(answer)
    }

    /// The owner's UUID (`getOwnerUUID`).
    pub fn owner(&self, host: &dyn Host) -> Option<u128> {
        self.read(host, |state| state.owner).flatten()
    }

    /// The owner's cached name (`getOwnerName`).
    pub fn owner_name(&self, host: &dyn Host) -> String {
        self.read(host, |state| state.owner_name.clone())
            .unwrap_or_default()
    }

    /// The owner the level can resolve, from the UUID (`getOwner`): `None` while offline or in
    /// another level.
    pub fn owner_entity(&self, host: &dyn Host) -> Option<EntityRef> {
        let uuid = self.owner(host)?;
        Some(host.player(uuid)?.body(host)?.entity())
    }

    /// Writes the owner and its cached name (`setOwnerUUID`), answering what it wrote.
    pub fn set_owner(
        &self,
        host: &mut dyn Host,
        owner: Option<u128>,
        last_known_name: impl FnOnce(u128) -> String,
    ) -> Result<OwnerUpdate, AttachmentError> {
        let update = owner_update(owner, last_known_name);
        self.edit(host, |state| {
            state.owner = update.owner;
            state.owner_name = update.name.clone();
        })?;
        Ok(update)
    }

    /// The security mode (`getSecurityMode`).
    pub fn security_mode(&self, host: &dyn Host) -> SecurityMode {
        self.read(host, |state| state.security_mode)
            .unwrap_or(DEFAULT_SECURITY_MODE)
    }

    /// Writes the security mode, answering the mode it held before (`setSecurityMode`): the
    /// caller runs `EntitySecurityUtils.securityChanged` when it changed, because closing the
    /// menus of the players using the Robit needs a server host.
    pub fn set_security_mode(
        &self,
        host: &mut dyn Host,
        mode: SecurityMode,
    ) -> Result<Option<SecurityMode>, AttachmentError> {
        self.edit(host, |state| {
            let previous = state.security_mode;
            if previous == mode {
                return None;
            }
            state.security_mode = mode;
            Some(previous)
        })
    }

    /// Whether the Robit follows its owner (`getFollowing`).
    pub fn following(&self, host: &dyn Host) -> bool {
        self.read(host, |state| state.follow).unwrap_or(false)
    }

    /// Sets whether the Robit follows its owner (`setFollowing`).
    pub fn set_following(&self, host: &mut dyn Host, follow: bool) -> Result<(), AttachmentError> {
        self.edit(host, |state| state.follow = follow).map(|_| ())
    }

    /// Whether the Robit picks drops up (`getDropPickup`).
    pub fn drop_pickup(&self, host: &dyn Host) -> bool {
        self.read(host, |state| state.drop_pickup).unwrap_or(false)
    }

    /// Sets whether the Robit picks drops up (`setDropPickup`).
    pub fn set_drop_pickup(
        &self,
        host: &mut dyn Host,
        pickup: bool,
    ) -> Result<(), AttachmentError> {
        self.edit(host, |state| state.drop_pickup = pickup)
            .map(|_| ())
    }

    /// The skin it wears (`getSkinId`).
    pub fn skin(&self, host: &dyn Host) -> Identifier {
        self.read(host, |state| state.skin.clone())
            .unwrap_or_else(base_skin)
    }

    /// Whether the player chose the base skin by hand (`isDefaultSkinManuallySelected`).
    pub fn default_skin_manually_selected(&self, host: &dyn Host) -> bool {
        self.read(host, |state| state.default_skin_manually_selected)
            .unwrap_or(false)
    }

    /// Sets `isDefaultSkinManuallySelected`.
    pub fn set_default_skin_manually_selected(
        &self,
        host: &mut dyn Host,
        value: bool,
    ) -> Result<(), AttachmentError> {
        self.edit(host, |state| state.default_skin_manually_selected = value)
            .map(|_| ())
    }

    /// The chargepad it calls home (`getHome`).
    pub fn home(&self, host: &dyn Host) -> Option<GlobalPos> {
        self.read(host, |state| state.home.clone()).flatten()
    }

    /// Sets the home (`setHome`).
    pub fn set_home(
        &self,
        host: &mut dyn Host,
        home: Option<GlobalPos>,
    ) -> Result<(), AttachmentError> {
        self.edit(host, |state| state.home = home).map(|_| ())
    }

    /// The energy it holds.
    pub fn energy(&self, host: &dyn Host) -> i64 {
        self.read(host, |state| state.energy).unwrap_or(0)
    }

    /// Sets the energy it holds.
    pub fn set_energy(&self, host: &mut dyn Host, energy: i64) -> Result<(), AttachmentError> {
        self.edit(host, |state| state.energy = energy).map(|_| ())
    }

    /// The smelting progress in ticks.
    pub fn progress(&self, host: &dyn Host) -> i32 {
        self.read(host, |state| state.progress).unwrap_or(0)
    }

    /// Sets the smelting progress in ticks.
    pub fn set_progress(&self, host: &mut dyn Host, progress: i32) -> Result<(), AttachmentError> {
        self.edit(host, |state| state.progress = progress)
            .map(|_| ())
    }

    /// The four runtime smelting error flags (`EntityRobit.trackedErrors`).
    pub fn tracked_errors(&self, host: &dyn Host) -> SmeltingErrors {
        self.read(host, |state| state.tracked_errors)
            .unwrap_or_default()
    }

    /// Replaces the four runtime smelting error flags.
    pub fn set_tracked_errors(
        &self,
        host: &mut dyn Host,
        errors: SmeltingErrors,
    ) -> Result<(), AttachmentError> {
        self.edit(host, |state| state.tracked_errors = errors)
            .map(|_| ())
    }

    /// Snapshot of the used-recipe bookkeeping (`ProgressRecipeCacheLookupMonitor.getRecipesUsed`).
    pub fn recipes_used(&self, host: &dyn Host) -> RecipesUsed {
        self.read(host, |state| state.recipes_used.clone())
            .unwrap_or_else(|| RecipesUsed::new(true))
    }

    /// Records `operations` completed executions of `recipe_id` (`setRecipeUsed`).
    pub fn record_recipe_used(
        &self,
        host: &mut dyn Host,
        recipe_id: &str,
        operations: i32,
    ) -> Result<(), AttachmentError> {
        self.edit(host, |state| {
            state
                .recipes_used
                .set_recipe_used_operations(Some(recipe_id), operations);
        })
    }

    /// Takes every accumulated used recipe and clears `recipes_used`
    /// (`EntityRobit.popExperience` -> `RecipeCacheLookupMonitor.awardUsedRecipesAndPopExperience` /
    /// `popExperienceAndClearUsed`; a Robit always has XP containment per `SupportsXpContainment.java:8-10`).
    pub fn take_awarded_recipes(
        &self,
        host: &mut dyn Host,
    ) -> Result<Vec<AwardedRecipe>, AttachmentError> {
        self.edit(host, |state| {
            let awarded = state.recipes_used.recipes_to_award();
            state.recipes_used.clear_recipes_used();
            awarded
        })
    }

    /// `setSkin` with a player: the security check, the fallback and the unlock check, then the
    /// write. Answers `true` when the Robit ends up wearing the skin.
    ///
    /// `can_access` is `IEntitySecurityUtils.canAccess(player, this)` and `unlocked` the skin's
    /// own [`RobitSkin::is_unlocked`] for the player; both need the caller's host, so the caller
    /// asks them and passes the answers.
    pub fn set_skin(
        &self,
        host: &mut dyn Host,
        requested: &Identifier,
        player: Option<(bool, bool)>,
        exists: impl Fn(&Identifier) -> bool,
    ) -> Result<SkinChange, AttachmentError> {
        let current = self.skin(host);
        let change = plan_skin_change(&current, requested, player, exists);
        self.edit(host, |state| state.apply_skin_change(&change))?;
        Ok(change)
    }
}

impl OwnerObject for RobitStateHandle {
    fn owner_uuid(&self, host: &dyn Host) -> Option<u128> {
        self.owner(host)
    }

    fn owner_name(&self, host: &dyn Host) -> Option<String> {
        self.read(host, |state| state.owner.map(|_| state.owner_name.clone()))
            .flatten()
    }

    fn set_owner_uuid(
        &self,
        host: &mut dyn mod_api::ServerHost,
        owner: Option<u128>,
        _: Option<&mod_api::TransactionContext>,
    ) {
        let name = mekanism_util::mekanism::get_last_known_username(host, owner);
        if let Err(error) = self.set_owner(host, owner, |_| name) {
            log::error!("mekanism: setting Robit owner: {error:?}");
        }
    }
}

impl SecurityObject for RobitStateHandle {
    fn security_mode(&self, host: &dyn Host) -> SecurityMode {
        self.security_mode(host)
    }

    fn set_security_mode(
        &self,
        host: &mut dyn mod_api::ServerHost,
        mode: SecurityMode,
        _: Option<&mod_api::TransactionContext>,
    ) {
        if let Err(error) = RobitStateHandle::set_security_mode(self, host, mode) {
            log::error!("mekanism: setting Robit security: {error:?}");
        }
    }
}

/// `setOwnerUUID`: an unknown owner restores the initial fake-player id and an empty name, and a
/// known one stores the UUID and the last known name.
pub fn owner_update(
    owner: Option<u128>,
    last_known_name: impl FnOnce(u128) -> String,
) -> OwnerUpdate {
    match owner {
        None => OwnerUpdate {
            owner: None,
            name: String::new(),
        },
        Some(uuid) => OwnerUpdate {
            owner: Some(uuid),
            name: last_known_name(uuid),
        },
    }
}

/// What `setOwnerUUID` writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnerUpdate {
    /// The owner UUID.
    pub owner: Option<u128>,
    /// The cached name.
    pub name: String,
}

/// The skin registry's answer for `skin` in `level`: whether it exists, and its lookup
/// (`MekanismRobitSkins.lookup`).
///
/// Reads the `mekanism:robit_skin` datapack registry through `level`; a missing entry falls back
/// to the base skin, as Java's lookup does.
pub fn resolve_skin(
    host: &dyn Host,
    level: mod_api::LevelRef,
    skin: &Identifier,
) -> RobitSkinLookup {
    let entry = read_skin(host, level, skin);
    let mut lookup = RobitSkinLookup {
        name: if entry.is_some() {
            skin.clone()
        } else {
            base_skin()
        },
        textures: Vec::new(),
        custom_model: None,
    };
    let source = if entry.is_some() {
        skin.clone()
    } else {
        base_skin()
    };
    if let Some(skin_data) = read_skin(host, level, &source) {
        lookup.textures = skin_data.textures;
        lookup.custom_model = skin_data.custom_model;
    }
    lookup
}

/// A skin's decoded textures and custom model, before it is a [`RobitSkin`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkinData {
    /// Its textures.
    pub textures: Vec<Identifier>,
    /// Its custom model.
    pub custom_model: Option<Identifier>,
}

/// Reads `skin` from `level`'s `mekanism:robit_skin` registry, decoding it with package A3's
/// decoder.
pub fn read_skin(host: &dyn Host, level: mod_api::LevelRef, skin: &Identifier) -> Option<SkinData> {
    with_skin(host, level, skin, |skin| SkinData {
        textures: skin.textures().to_vec(),
        custom_model: skin.custom_model().cloned(),
    })
}

/// Project a skin through the serializer registered for its type.
pub fn with_skin<T>(
    host: &dyn Host,
    level: mod_api::LevelRef,
    skin: &Identifier,
    read: impl FnOnce(&dyn mekanism_api::robit::RobitSkin) -> T,
) -> Option<T> {
    let mut decoded = None;
    level
        .datapack_read(host, ROBIT_SKIN_REGISTRY, skin.as_str(), &mut |entry| {
            decoded = mekanism_api::robit::decode_registered_robit_skin(host, entry)
                .inspect_err(|error| log::error!("decoding Robit skin {skin}: {error:?}"))
                .ok();
        })
        .inspect_err(|error| log::error!("reading Robit skin {skin}: {error:?}"))
        .ok()?;
    decoded.as_deref().map(read)
}

fn home_compound(home: &GlobalPos) -> Compound {
    let mut compound = Compound::new();
    compound.insert(
        "dimension".into(),
        Tag::String(JavaString::from(home.dimension().as_str())),
    );
    compound.insert("pos".into(), Tag::Long(home.pos().pack()));
    compound
}

/// EntityRobit.java:489 reads UUIDUtil.CODEC. TagValueInput keeps the first four
/// words of an overlong numeric stream when the codec returns a partial UUID.
fn read_owner(tag: &Tag) -> Option<u128> {
    fn words(values: impl Iterator<Item = Option<i32>>) -> Option<[i32; 4]> {
        let mut result = [0; 4];
        let mut values = values;
        for word in &mut result {
            *word = values.next()??;
        }
        values.all(|word| word.is_some()).then_some(result)
    }
    let value = match tag {
        Tag::IntArray(values) => *values.first_chunk::<4>()?,
        Tag::ByteArray(values) => words(values.iter().map(|&n| Some(i32::from(n as i8))))?,
        Tag::LongArray(values) => words(values.iter().map(|&n| Some(n as i32)))?,
        Tag::List(values) => words(values.iter().map(|tag| match *tag {
            Tag::Byte(n) => Some(i32::from(n)),
            Tag::Short(n) => Some(i32::from(n)),
            Tag::Int(n) => Some(n),
            Tag::Long(n) => Some(n as i32),
            Tag::Float(n) => Some(f32::from_bits(n) as i32),
            Tag::Double(n) => Some(f64::from_bits(n) as i32),
            _ => None,
        }))?,
        _ => return None,
    };
    Some(uuid_from_int_array(value))
}

fn read_home(compound: &Compound) -> Option<GlobalPos> {
    let Some(Tag::Compound(home)) = compound.get(&keys::HOME_LOCATION.into()) else {
        return None;
    };
    let dimension = match home.get(&"dimension".into()) {
        // EntityRobit.java:493 reads an optional home coordinate.
        Some(Tag::String(dimension)) => Identifier::parse(&dimension.to_string_lossy()).ok()?,
        _ => return None,
    };
    let packed = match home.get(&"pos".into()) {
        Some(Tag::Long(packed)) => *packed,
        _ => return None,
    };
    Some(GlobalPos::new(dimension, BlockPos::unpack(packed)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_robit_state_matches_the_entity_defaults() {
        let state = RobitState::new();
        assert_eq!(state.owner, None);
        assert_eq!(state.owner_name, String::new());
        assert_eq!(state.security_mode, SecurityMode::Public);
        assert!(!state.follow);
        assert!(!state.drop_pickup);
        assert!(!state.default_skin_manually_selected);
        assert_eq!(state.skin.as_str(), BASE_SKIN_ID);
        assert_eq!(state.home, None);
        assert_eq!(state.energy, 0);
        assert!(state.wears_base_skin());
    }

    #[test]
    fn saved_owner_and_security_follow_the_java_codecs() {
        let mut saved: Compound = [
            (keys::OWNER_UUID.into(), Tag::Long(17)),
            (keys::SECURITY_MODE.into(), Tag::String("unknown".into())),
        ]
        .into();
        let state = RobitState::from_compound(&saved);
        assert_eq!(
            (state.owner, state.security_mode),
            (None, SecurityMode::Public)
        );

        saved.insert(keys::OWNER_UUID.into(), Tag::IntArray(vec![1, 2, -1, 4, 5]));
        saved.remove(&keys::SECURITY_MODE.into());
        let state = RobitState::from_compound(&saved);
        assert_eq!(state.owner, Some(0x00000001_00000002_ffffffff_00000004));
        assert_eq!(state.security_mode, SecurityMode::Public);
    }

    #[test]
    fn the_saved_fields_round_trip_under_mekanisms_keys() {
        let mut state = RobitState::new();
        state.owner = Some(0x1234_5678_9abc_def0);
        state.security_mode = SecurityMode::Trusted;
        state.follow = true;
        state.drop_pickup = true;
        state.skin = Identifier::parse("mekanism:pride").unwrap();
        state.energy = 512;
        state.home = Some(GlobalPos::new(
            Identifier::parse("minecraft:the_nether").unwrap(),
            mod_api::BlockPos::new(10, 64, -5),
        ));

        let compound = state.to_compound();
        // The keys are Mekanism's own `SerializationConstants` names.
        assert!(compound.get(&"owner".into()).is_some());
        assert!(compound.get(&"security_mode".into()).is_some());
        assert!(compound.get(&"follow".into()).is_some());
        assert!(compound.get(&"pickup_drops".into()).is_some());
        assert!(compound.get(&"skin".into()).is_some());
        assert!(compound.get(&"energy".into()).is_some());
        assert!(compound.get(&"home_location".into()).is_some());

        let back = RobitState::from_compound(&compound);
        assert_eq!(back, state);
    }

    #[test]
    fn smelting_progress_and_recipes_used_round_trip_on_disk() {
        // EntityRobit.java:483,497 -> ProgressRecipeCacheLookupMonitor.java:27-36,
        // RecipeCacheLookupMonitor.java:137-155.
        let mut state = RobitState::new();
        state.progress = 47;
        state
            .recipes_used
            .set_recipe_used_operations(Some("minecraft:/mekanism_generated/iron_ingot"), 3);
        let compound = state.to_compound();
        assert_eq!(compound.get(&keys::PROGRESS.into()), Some(&Tag::Int(47)));
        let back = RobitState::from_compound(&compound);
        assert_eq!(back.progress, 47);
        assert_eq!(
            back.recipes_used.recipes_used().get("minecraft:iron_ingot"),
            Some(&3)
        );
        assert_eq!(
            back.recipes_used.last_recipe_used(),
            Some("minecraft:iron_ingot")
        );
        assert_eq!(back.recipes_used.last_recipe_crafted_amount(), 3);
    }

    #[test]
    fn sync_codec_carries_only_the_seven_synched_entity_data_fields() {
        // EntityRobit.java:153-161, 268-278: owner, owner_name, security, follow, drop_pickup,
        // default_skin_manually_selected, skin sync; cargo/home/energy/progress/recipes_used stay server-only.
        let descriptor = robit_state_descriptor();
        assert!(descriptor.has_codec());
        assert!(descriptor.is_synced());

        let mut state = RobitState::new();
        state.owner = Some(0x1122_3344_5566_7788_99aa_bbcc_ddee_ff00);
        state.owner_name = String::from("Alex");
        state.security_mode = SecurityMode::Private;
        state.follow = true;
        state.drop_pickup = true;
        state.default_skin_manually_selected = true;
        state.skin = Identifier::parse("mekanism:trans").unwrap();
        state.energy = 999;
        state.progress = 55;
        state.home = Some(GlobalPos::new(
            Identifier::parse("minecraft:overworld").unwrap(),
            BlockPos::new(1, 64, 2),
        ));
        state
            .item_components
            .insert("mekanism:items".into(), Tag::Compound(Compound::new()));
        state
            .recipes_used
            .set_recipe_used_operations(Some("minecraft:iron_ingot"), 2);

        let sync = state.to_sync_compound();
        assert!(sync.get(&keys::HOME_LOCATION.into()).is_none());
        assert!(sync.get(&keys::ENERGY.into()).is_none());
        assert!(sync.get(&keys::PROGRESS.into()).is_none());
        assert!(sync.get(&"components".into()).is_none());
        assert!(sync.get(&"recipes_used".into()).is_none());

        let replica = RobitState::from_sync_compound(&sync);
        assert_eq!(replica.owner, state.owner);
        assert_eq!(replica.owner_name, "Alex");
        assert_eq!(replica.security_mode, SecurityMode::Private);
        assert!(replica.follow);
        assert!(replica.drop_pickup);
        assert!(replica.default_skin_manually_selected);
        assert_eq!(replica.skin, state.skin);
        assert_eq!(replica.energy, 0);
        assert_eq!(replica.progress, 0);
        assert_eq!(replica.home, None);
        assert!(replica.item_components.is_empty());
        assert!(replica.recipes_used.recipes_used().is_empty());
    }

    #[test]
    fn a_block_position_packs_like_vanillas_as_long() {
        for (x, y, z) in [(0, 0, 0), (10, 64, -5), (-1, -64, 1), (1023, 255, -1023)] {
            let packed = BlockPos::new(x, y, z).pack();
            assert_eq!(
                BlockPos::unpack(packed),
                BlockPos::new(x, y, z),
                "{x} {y} {z}"
            );
        }
        // `BlockPos.asLong(1, 0, 0)` is 1 << 38 in 26.3's packing.
        assert_eq!(BlockPos::new(1, 0, 0).pack(), 1 << 38);
        assert_eq!(BlockPos::new(0, 1, 0).pack(), 1);
        assert_eq!(BlockPos::new(0, 0, 1).pack(), 1 << 12);
    }

    #[test]
    fn an_unknown_owner_clears_the_cached_name() {
        let cleared = owner_update(None, |_| String::from("unused"));
        assert_eq!(cleared.owner, None);
        assert_eq!(cleared.name, String::new());

        let named = owner_update(Some(7), |uuid| format!("player{uuid}"));
        assert_eq!(named.owner, Some(7));
        assert_eq!(named.name, "player7");
    }
}
