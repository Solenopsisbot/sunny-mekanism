// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Entity type registration and synced entity data helpers (`EntityTypeDeferredRegister` and
//! `DataSerializerDeferredRegister`).
//!
//! Wraps Sunrise's [`Registrar::declare_general_entity`], [`Registrar::declare_entity_attributes`],
//! [`Registrar::modify_entity_attributes`], [`Registrar::register_spawn_placement`],
//! [`Registrar::entity_part`], and synced [`AttachmentDescriptor`] registrations (which replace
//! NeoForge's `EntityDataSerializer` registry for custom synced entity fields).

use crate::entry::{MEKANISM_MODID, NamedEntry, RegistryId};
use mod_api::{
    AttachmentDescriptor, AttachmentKey, EntityAttributeError, EntityPart, EntityTypeKey,
    FeatureFlag, GeneralEntityCategory, GeneralEntityRegistrationError, GeneralSavePolicy,
    Heightmap, PushReaction, Registrar, SpawnPlacementError, SpawnPlacementOperation,
    SpawnPlacementPredicate, SpawnPlacementType, Text,
};
use std::sync::Arc;

/// Compile-time typed handle for an entity type (`EntityTypeDeferredRegister`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EntityEntry {
    id: RegistryId,
}

impl EntityEntry {
    /// Creates an entity type handle in an explicit `namespace`.
    pub const fn new(namespace: &'static str, path: &'static str) -> Self {
        Self {
            id: RegistryId::new(namespace, path),
        }
    }

    /// Creates an entity type handle in the `"mekanism"` namespace.
    pub const fn mekanism(path: &'static str) -> Self {
        Self::new(MEKANISM_MODID, path)
    }

    /// Returns the underlying [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Requests the startup-validated [`EntityTypeKey`] in `Hooks::register`.
    pub fn request(self, r: &mut dyn Registrar) -> ResolvedEntity {
        let key = r.entity_type_key(&self.id_string());
        ResolvedEntity { id: self.id, key }
    }

    /// Owned translation key `entity.<ns>.<path>`.
    pub fn entity_translation_key(self) -> String {
        self.language_key("entity")
    }

    /// Translatable display name (`entity.<ns>.<path>`).
    pub fn translated_name(self) -> Text {
        Text::translate(self.entity_translation_key(), Vec::new())
    }
}

impl NamedEntry for EntityEntry {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Startup-resolved entity type handle wrapping Sunrise's [`EntityTypeKey`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ResolvedEntity {
    id: RegistryId,
    key: EntityTypeKey,
}

impl ResolvedEntity {
    /// Creates a resolved handle from a [`RegistryId`] and [`EntityTypeKey`].
    pub const fn new(id: RegistryId, key: EntityTypeKey) -> Self {
        Self { id, key }
    }

    /// Returns the compile-time [`RegistryId`].
    pub const fn registry_id(self) -> RegistryId {
        self.id
    }

    /// Returns the resolved Sunrise [`EntityTypeKey`].
    pub const fn key(self) -> EntityTypeKey {
        self.key
    }

    /// Returns `true` if `other` matches this entity type's key.
    pub fn is(self, other: EntityTypeKey) -> bool {
        self.key == other
    }
}

impl NamedEntry for ResolvedEntity {
    fn namespace(&self) -> &str {
        self.id.namespace()
    }

    fn name(&self) -> &str {
        self.id.name()
    }
}

/// Builder parameters for declaring a non-living general entity type via
/// [`Registrar::declare_general_entity`].
#[derive(Clone, Debug, PartialEq)]
pub struct GeneralEntitySpec {
    /// Spawn category (Sunrise general entities use `GeneralEntityCategory::Misc`).
    pub category: GeneralEntityCategory,
    /// Bounding-box width in blocks.
    pub width: f64,
    /// Bounding-box height in blocks.
    pub height: f64,
    /// Optional local passenger seat `[x, y, z]`.
    pub passenger_attachment: Option<[f64; 3]>,
    /// Persistence policy (`Save` or `NoSave`).
    pub save_policy: GeneralSavePolicy,
    /// Whether `/summon` may create this entity.
    pub summonable: bool,
    /// Whether the client crosshair can target this entity.
    pub pickable: bool,
    /// Whether instances are immune to fire (`EntityType.Builder.fireImmune`).
    pub fire_immune: bool,
    /// Optional piston push reaction override (defaults to `PushPull`).
    pub piston_push_reaction: Option<PushReaction>,
    /// Tracking distance in chunks (`0` = server-only).
    pub tracking_chunks: i32,
    /// Network update interval in ticks.
    pub update_interval: i32,
    /// Payload schema version.
    pub payload_version: u16,
    /// Required Minecraft feature flags.
    pub required_features: Vec<FeatureFlag>,
}

impl Default for GeneralEntitySpec {
    fn default() -> Self {
        Self {
            category: GeneralEntityCategory::Misc,
            width: 0.6,
            height: 1.8,
            passenger_attachment: None,
            save_policy: GeneralSavePolicy::Save,
            summonable: true,
            pickable: false,
            fire_immune: false,
            piston_push_reaction: None,
            tracking_chunks: 5,
            update_interval: 3,
            payload_version: 1,
            required_features: Vec::new(),
        }
    }
}

impl GeneralEntitySpec {
    /// Starts a general entity spec with `width` and `height` in blocks.
    pub fn sized(width: f64, height: f64) -> Self {
        Self {
            width,
            height,
            ..Self::default()
        }
    }

    /// Marks the entity as non-persistent (`EntityType.Builder.noSave`).
    pub fn no_save(mut self) -> Self {
        self.save_policy = GeneralSavePolicy::NoSave;
        self
    }

    /// Marks the entity as fire-immune (`EntityType.Builder.fireImmune`).
    pub fn fire_immune(mut self) -> Self {
        self.fire_immune = true;
        self
    }

    /// Marks the entity as crosshair-pickable.
    pub fn pickable(mut self) -> Self {
        self.pickable = true;
        self
    }

    /// Sets client tracking range (in chunks) and update interval (in ticks).
    pub fn tracking(mut self, chunks: i32, update_interval: i32) -> Self {
        self.tracking_chunks = chunks;
        self.update_interval = update_interval;
        self
    }
}

/// Entity registration helpers over [`mod_api::Registrar`] (`EntityTypeDeferredRegister` and
/// `DataSerializerDeferredRegister`).
pub struct EntityTypeRegister;

impl EntityTypeRegister {
    /// Declares a general entity type during `Hooks::register`, returning its [`ResolvedEntity`].
    pub fn declare_general(
        r: &mut dyn Registrar,
        entry: EntityEntry,
        spec: &GeneralEntitySpec,
    ) -> Result<ResolvedEntity, GeneralEntityRegistrationError> {
        let key = r.declare_general_entity(
            &entry.id_string(),
            spec.category,
            spec.width,
            spec.height,
            // Eye height and pick item (#7829): None keeps the engine's defaults, which is what every Mekanism general
            // entity used before the parameters existed.
            None,
            spec.passenger_attachment,
            spec.save_policy,
            spec.summonable,
            spec.pickable,
            None,
            spec.fire_immune,
            spec.piston_push_reaction,
            spec.tracking_chunks,
            spec.update_interval,
            spec.payload_version,
            &spec.required_features,
        )?;
        Ok(ResolvedEntity { id: entry.id, key })
    }

    /// Declares initial attributes for a living entity type (`EntityAttributeCreationEvent`,
    /// `EntityTypeDeferredRegister.java:68-79`).
    pub fn declare_attributes(
        r: &mut dyn Registrar,
        entry: EntityEntry,
        template: &str,
        attributes: Vec<(String, f64)>,
    ) -> Result<(), EntityAttributeError> {
        r.declare_entity_attributes(&entry.id_string(), template, attributes)
    }

    /// Modifies default attributes on an existing entity type (`EntityAttributeModificationEvent`).
    pub fn modify_attributes(
        r: &mut dyn Registrar,
        entity_id: &str,
        attributes: Vec<(String, Option<f64>)>,
    ) -> Result<(), EntityAttributeError> {
        r.modify_entity_attributes(entity_id, attributes)
    }

    /// Registers a basic on-ground spawn placement matching
    /// `EntityTypeDeferredRegister.registerBasicPlacement` (lines 36-40):
    /// `OnGround`, `MotionBlockingNoLeaves`, `Operation::And`.
    pub fn register_basic_placement(
        r: &mut dyn Registrar,
        entity: ResolvedEntity,
        predicate: Arc<dyn SpawnPlacementPredicate>,
    ) -> Result<(), SpawnPlacementError> {
        r.register_spawn_placement(
            entity.key,
            Some(SpawnPlacementType::OnGround),
            Some(Heightmap::MotionBlockingNoLeaves),
            predicate,
            SpawnPlacementOperation::And,
        )
    }

    /// Registers an explicit spawn placement rule (`EntityTypeDeferredRegister.register`, lines 42-48).
    pub fn register_placement(
        r: &mut dyn Registrar,
        entity: ResolvedEntity,
        placement: Option<SpawnPlacementType>,
        heightmap: Option<Heightmap>,
        predicate: Arc<dyn SpawnPlacementPredicate>,
        operation: SpawnPlacementOperation,
    ) -> Result<(), SpawnPlacementError> {
        r.register_spawn_placement(entity.key, placement, heightmap, predicate, operation)
    }

    /// Attaches an [`EntityPart`] to `entry` during `Hooks::register`.
    pub fn attach_part<P: EntityPart>(r: &mut dyn Registrar, entry: EntityEntry, part: P) {
        r.entity_part(&entry.id_string(), part);
    }

    /// Registers a typed attachment used for synced per-entity state, replacing NeoForge's
    /// `EntityDataSerializer` (`DataSerializerDeferredRegister`).
    pub fn register_synced_data<T: Send + Sync + 'static>(
        r: &mut dyn Registrar,
        descriptor: AttachmentDescriptor<T>,
    ) -> Result<AttachmentKey<T>, String> {
        r.register_attachment_type(descriptor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_entry_formats_id_and_translation_key() {
        const ROBIT: EntityEntry = EntityEntry::mekanism("robit");
        assert_eq!(ROBIT.id_string(), "mekanism:robit");
        assert_eq!(ROBIT.entity_translation_key(), "entity.mekanism.robit");

        let flame = GeneralEntitySpec::sized(0.2, 0.2).no_save().fire_immune();
        assert_eq!(flame.width, 0.2);
        assert_eq!(flame.height, 0.2);
        assert_eq!(flame.save_policy, GeneralSavePolicy::NoSave);
        assert!(flame.fire_immune);
    }
}
