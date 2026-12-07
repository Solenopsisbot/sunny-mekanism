// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Radiation manager, source, and entity/shielding capability API (`mekanism.api.radiation`).

use crate::chemical::{ChemicalResource, ChemicalTank};
use mod_api::{
    BlockPos, Capability, DamageTypeKey, EntityRef, Host, Identifier, ItemPlace, LevelRef,
    LivingRef, Registrar, ResourceHandler, ServerHost, TransactionContext,
};
use std::sync::atomic::{AtomicBool, Ordering};

/// Baseline world radiation level in Sv/h (`100 nSv/h`, `RadiationManager.BASELINE`).
pub const BASELINE_RADIATION: f64 = 0.000_000_100;

/// Minimum radiation level in Sv/h with a noticeable effect on entities (`10 uSv/h`, `RadiationManager.MIN_MAGNITUDE`).
pub const MIN_RADIATION_MAGNITUDE: f64 = 0.000_010;

/// Canonical damage type ID used for radiation damage (`MekanismDamageTypes.RADIATION`).
pub const RADIATION_DAMAGE_TYPE_ID: &str = "mekanism:radiation";

/// Canonical entity attachment ID storing per-entity radiation dose (`MekanismAttachmentTypes.RADIATION`).
pub const RADIATION_ATTACHMENT_ID: &str = "mekanism:radiation";

/// Canonical level attachment ID storing per-level radiation sources (`MekanismAttachmentTypes.RADIATION_LEVEL_DATA`).
pub const RADIATION_LEVEL_DATA_ATTACHMENT_ID: &str = "mekanism:radiation_data";

static RADIATION_ENABLED: AtomicBool = AtomicBool::new(true);

#[cfg(test)]
pub(crate) static RADIATION_ENABLED_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Returns whether Mekanism's radiation system is currently enabled
/// (`IRadiationManager#isRadiationEnabled`).
///
/// Shared directly with [`crate::datamaps::chemical::attribute::ChemicalRadioactivity`] so
/// chemical validation and tooltips observe the active radiation setting.
pub fn is_radiation_enabled() -> bool {
    RADIATION_ENABLED.load(Ordering::Relaxed)
}

/// Updates whether Mekanism's radiation system is enabled.
///
/// Called by config/radiation implementations (A4/B4) on startup and config reload; immediately
/// reflected in [`crate::datamaps::chemical::attribute::ChemicalRadioactivity`].
pub fn set_radiation_enabled(enabled: bool) {
    RADIATION_ENABLED.store(enabled, Ordering::Relaxed);
}

/// Returns the parsed [`Identifier`] for [`RADIATION_DAMAGE_TYPE_ID`] (`mekanism:radiation`).
pub fn radiation_damage_type_identifier() -> Identifier {
    Identifier::parse(RADIATION_DAMAGE_TYPE_ID)
        .expect("radiation damage type ID must be a valid Identifier")
}

/// Radiation entity and shielding capabilities (`mekanism.api.radiation.capability`).
pub mod capability {
    use mod_api::{EntityCapabilityKey, Host, ItemCapabilityKey, ServerHost};

    /// Canonical entity capability name for [`RadiationEntity`] (`Capabilities.RADIATION_ENTITY`).
    pub const RADIATION_ENTITY_ID: &str = "mekanism:radiation";

    /// Canonical item capability name for [`RadiationShielding`] (`Capabilities.RADIATION_SHIELDING`).
    pub const RADIATION_SHIELDING_ID: &str = "mekanism:radiation_shielding";

    /// Entity capability key for [`RadiationEntity`] (`mekanism:radiation`).
    pub const RADIATION_ENTITY: EntityCapabilityKey<dyn RadiationEntity> =
        EntityCapabilityKey::new(RADIATION_ENTITY_ID);

    /// Item capability key for [`RadiationShielding`] (`mekanism:radiation_shielding`).
    pub const RADIATION_SHIELDING: ItemCapabilityKey<dyn RadiationShielding> =
        ItemCapabilityKey::new(RADIATION_SHIELDING_ID);

    /// Entity capability tracking and updating radiation dose in Sv
    /// (`mekanism.api.radiation.capability.IRadiationEntity`).
    ///
    /// Built-in implementations back this with the `mekanism:radiation` entity attachment.
    pub trait RadiationEntity: Send + Sync {
        /// Returns the entity's accumulated radiation dosage in Sv.
        fn radiation(&self, host: &dyn Host) -> f64;

        /// Applies an additional radiation dosage (Sv) to the entity.
        fn radiate(&self, host: &mut dyn ServerHost, magnitude: f64);

        /// Decays the entity's accumulated radiation dosage by one step.
        fn decay(&self, host: &mut dyn ServerHost);

        /// Applies radiation effects to the entity and syncs if changed.
        fn update(&self, host: &mut dyn ServerHost);

        /// Sets the entity's radiation dosage (Sv) directly.
        fn set(&self, host: &mut dyn ServerHost, magnitude: f64);
    }

    /// Item capability providing radiation shielding percentage (e.g. hazmat suit or MekaSuit)
    /// (`mekanism.api.radiation.capability.IRadiationShielding`).
    pub trait RadiationShielding: Send + Sync {
        /// Returns the shielding ratio provided by this item in `[0.0, 1.0]`.
        fn radiation_shielding(&self, host: &dyn Host) -> f64;
    }
}

/// Looks up the [`capability::RADIATION_ENTITY`] capability on `entity`.
pub fn radiation_entity(
    host: &mut dyn ServerHost,
    entity: EntityRef,
) -> Option<Capability<dyn capability::RadiationEntity>> {
    entity.capability(host, &capability::RADIATION_ENTITY, ())
}

/// Looks up the [`capability::RADIATION_SHIELDING`] capability on the item at `place`.
pub fn radiation_shielding(
    host: &mut dyn ServerHost,
    place: &ItemPlace,
) -> Option<Capability<dyn capability::RadiationShielding>> {
    place.capability(host, &capability::RADIATION_SHIELDING)
}

/// A point radiation source stored in a level (`mekanism.api.radiation.IRadiationSource`).
pub trait RadiationSource: Send + Sync {
    /// Block position of this radiation source.
    fn position(&self) -> BlockPos;

    /// Radiation level of this source in Sv/h.
    fn magnitude(&self) -> f64;

    /// Adds `magnitude` (Sv) to this source.
    fn radiate(&mut self, magnitude: f64);

    /// Decays this source's radiation level; returns `true` if the source has decayed away and
    /// should be removed.
    fn decay(&mut self) -> bool;
}

/// Callback clearing a chemical handler slot whose radioactive contents were dumped
/// (`IRadiationManager.HandlerRadiationClearer`).
pub trait HandlerRadiationClearer {
    /// Clears slot `index` in `handler` after its radioactive contents were dumped.
    fn clear(
        &mut self,
        host: &mut dyn ServerHost,
        handler: &dyn ResourceHandler<ChemicalResource>,
        index: usize,
        tx: Option<&TransactionContext>,
    );
}

impl<F> HandlerRadiationClearer for F
where
    F: FnMut(
        &mut dyn ServerHost,
        &dyn ResourceHandler<ChemicalResource>,
        usize,
        Option<&TransactionContext>,
    ),
{
    fn clear(
        &mut self,
        host: &mut dyn ServerHost,
        handler: &dyn ResourceHandler<ChemicalResource>,
        index: usize,
        tx: Option<&TransactionContext>,
    ) {
        self(host, handler, index, tx);
    }
}

/// World-wide radiation manager contract implemented by B4 (`mekanism.api.radiation.IRadiationManager`).
///
/// Exposure levels use *sieverts* (Sv) and accumulation rates use *sieverts per hour* (Sv/h).
pub trait RadiationManager: Send + Sync {
    /// Returns whether Mekanism's radiation system is enabled in config.
    fn is_radiation_enabled(&self) -> bool {
        is_radiation_enabled()
    }

    /// Synchronizes [`Self::is_radiation_enabled`] into the crate-wide atomic flag consulted by
    /// [`crate::datamaps::chemical::attribute::ChemicalRadioactivity`].
    fn sync_radiation_enabled(&self) {
        set_radiation_enabled(self.is_radiation_enabled());
    }

    /// Baseline radiation level (inclusive) of the world (`100 nSv/h`).
    fn baseline_radiation(&self) -> f64 {
        BASELINE_RADIATION
    }

    /// Minimum radiation level that has a noticeable effect on entities (`10 uSv/h`).
    fn min_radiation_magnitude(&self) -> f64 {
        MIN_RADIATION_MAGNITUDE
    }

    /// Canonical damage type ID used for radiation damage (`mekanism:radiation`).
    fn radiation_damage_type_id(&self) -> &'static str {
        RADIATION_DAMAGE_TYPE_ID
    }

    /// Requests a Sunrise [`DamageTypeKey`] for Mekanism's radiation damage type during registration.
    fn register_radiation_damage_type(&self, r: &mut dyn Registrar) -> DamageTypeKey {
        r.damage_type_key(self.radiation_damage_type_id())
    }

    /// Returns the ambient radiation level (Sv/h) at `pos` in `level`.
    fn radiation_level_at(&self, host: &dyn Host, level: LevelRef, pos: BlockPos) -> f64;

    /// Returns the ambient radiation level (Sv/h) at `entity`'s current block position.
    ///
    /// To read the entity's accumulated personal dose instead, query
    /// [`capability::RadiationEntity::radiation`].
    fn radiation_level_for_entity(&self, host: &dyn Host, entity: EntityRef) -> f64 {
        let Some(level) = entity.level(host) else {
            return self.baseline_radiation();
        };
        let Some([x, y, z]) = entity.block_position(host) else {
            return self.baseline_radiation();
        };
        self.radiation_level_at(host, level, BlockPos::new(x, y, z))
    }

    /// Returns all radiation sources located in chunk `(chunk_x, chunk_z)` of `level`.
    fn radiation_sources(
        &self,
        host: &dyn Host,
        level: LevelRef,
        chunk_x: i32,
        chunk_z: i32,
    ) -> Vec<Box<dyn RadiationSource>>;

    /// Removes all radiation sources in chunk `(chunk_x, chunk_z)` of `level`.
    fn remove_radiation_sources(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        chunk_x: i32,
        chunk_z: i32,
    );

    /// Removes the radiation source at `pos` in `level`, if present.
    fn remove_radiation_source(&self, host: &mut dyn ServerHost, level: LevelRef, pos: BlockPos);

    /// Releases a radiation source of `magnitude` (Sv) at `pos` in `level`.
    fn radiate_pos(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        magnitude: f64,
    );

    /// Applies `magnitude` (Sv) of radiation to `entity` after accounting for armor shielding.
    ///
    /// Creative and spectator players receive no radiation.
    fn radiate_entity(&self, host: &mut dyn ServerHost, entity: LivingRef, magnitude: f64);

    /// Dumps any radioactive chemicals stored in `chemical_handler` at `pos`, invoking `clearer`
    /// for every slot whose contents were dumped.
    ///
    /// Note: radiation released into the environment cannot be rolled back by `tx`; `tx` is
    /// forwarded only so `clearer` can clear slots inside the active transaction.
    fn dump_radiation_handler(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        chemical_handler: &dyn ResourceHandler<ChemicalResource>,
        tx: Option<&TransactionContext>,
        clearer: &mut dyn HandlerRadiationClearer,
    );

    /// Dumps any radioactive chemicals stored in `chemical_tanks` at `pos`, optionally clearing
    /// each radioactive tank inside `tx`.
    fn dump_radiation_tanks(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        chemical_tanks: &[&dyn ChemicalTank],
        clear_radioactive: bool,
        tx: Option<&TransactionContext>,
    );

    /// Dumps proportionate radiation at `pos` if `chemical` carries radioactivity (`amount >= 0`).
    ///
    /// Returns `true` if `chemical` was radioactive (may still return `true` when radiation is
    /// disabled, matching `IRadiationManager#dumpRadiation`).
    fn dump_radiation_chemical(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        chemical: &ChemicalResource,
        amount: i64,
    ) -> bool;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datamaps::chemical::attribute::{ChemicalAttribute, ChemicalRadioactivity};

    #[test]
    fn radiation_constants_and_ids_match_mekanism() {
        assert_eq!(BASELINE_RADIATION, 1e-7);
        assert_eq!(MIN_RADIATION_MAGNITUDE, 1e-5);
        assert_eq!(
            BASELINE_RADIATION,
            crate::datamaps::chemical::attribute::BASELINE_RADIATION
        );
        assert_eq!(RADIATION_DAMAGE_TYPE_ID, "mekanism:radiation");
        assert_eq!(
            radiation_damage_type_identifier().as_str(),
            "mekanism:radiation"
        );
        assert_eq!(RADIATION_ATTACHMENT_ID, "mekanism:radiation");
        assert_eq!(
            RADIATION_LEVEL_DATA_ATTACHMENT_ID,
            "mekanism:radiation_data"
        );
        assert_eq!(capability::RADIATION_ENTITY.name, "mekanism:radiation");
        assert_eq!(
            capability::RADIATION_SHIELDING.name,
            "mekanism:radiation_shielding"
        );
    }

    #[test]
    fn radiation_enablement_wires_directly_into_chemical_radioactivity() {
        let _guard = RADIATION_ENABLED_TEST_LOCK.lock().unwrap();
        let rad = ChemicalRadioactivity::new(0.05).unwrap();

        set_radiation_enabled(true);
        assert!(is_radiation_enabled());
        assert!(crate::datamaps::chemical::attribute::is_radiation_enabled());
        assert!(rad.needs_validation());

        set_radiation_enabled(false);
        assert!(!is_radiation_enabled());
        assert!(!crate::datamaps::chemical::attribute::is_radiation_enabled());
        assert!(!rad.needs_validation());

        // Restore default true so subsequent tests see the standard Mekanism default.
        set_radiation_enabled(true);
        assert!(rad.needs_validation());
    }
}
