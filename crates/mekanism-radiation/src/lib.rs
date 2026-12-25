// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's radiation system (`mekanism.common.lib.radiation`,
//! `mekanism.common.capabilities.radiation`), ported to Sunrise's native mod API.
//!
//! Package B4 of the Mekanism → Sunrise port. Edition: package A3's
//! [`mekanism_api::radiation`] owns the manager, source and capability *contracts*; this crate
//! implements them and keeps the world's state:
//!
//! - [`level`]: the sources a level holds, what they add up to at a position, and their saved form.
//! - [`manager`]: [`manager::RadiationManagerImpl`], which updates each level's attachment,
//!   decays it, applies doses, and writes the radioactive contents of tanks into the world.
//! - [`exposure`]: an entity's dose as the `mekanism:radiation` entity capability, plus the
//!   change detector behind the client's reading.
//! - [`scale`]: the dose-rate scale, its colours and its Geiger clicks.
//! - [`client`]: what a client shows, and the particles that follow from it.
//! - [`meltdown`]: a broken reactor burning out, and its saved form.
//!
//! # Wiring
//!
//! [`RadiationPackage::register`] declares the two level attachments, the entity dose attachment
//! and the radiation damage type, and hands back the manager. The root mod forwards its hooks to
//! [`RadiationPackage::level_tick_pre`], [`RadiationPackage::level_tick_post`],
//! and [`RadiationPackage::entity_tick_post`].
//!
//! ```ignore
//! fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
//!     if let Err(error) = self.radiation.register(r) {
//!         log::error!("registering radiation: {error}");
//!     }
//! }
//!
//! fn level_tick_post(&self, host: HostSide, event: &mut LevelTickPostEvent<'_>) {
//!     if let HostSide::Server(host) = host {
//!         self.radiation.level_tick_post(host, event.level);
//!     }
//! }
//! ```

pub mod client;
pub mod exposure;
pub mod level;
pub mod manager;
pub mod meltdown;
pub mod nbt;
pub mod scale;
pub mod util;

use level::LevelRadiationData;
use manager::{RadiationManagerImpl, SharedRadiationManager};
use mekanism_api::radiation::{
    BASELINE_RADIATION, MIN_RADIATION_MAGNITUDE, RADIATION_ATTACHMENT_ID, RADIATION_DAMAGE_TYPE_ID,
    RADIATION_LEVEL_DATA_ATTACHMENT_ID, radiation_damage_type_identifier,
};
use mekanism_api::serialization_constants::RADIATION;
use meltdown::MeltdownLevelData;
use mod_api::{
    AttachmentCodec, AttachmentDescriptor, AttachmentKey, AttachmentSyncCodec, BlockPos, Compound,
    DamageTypeKey, JavaString, LegacyRandomSource, LevelRef, Registrar, ServerHost, Tag,
};
use std::sync::Mutex;
use std::sync::MutexGuard;

/// The level attachment a level's meltdowns are saved under
/// (`MekanismAttachmentTypes.MELTDOWN_DATA`).
pub const MELTDOWN_DATA_ATTACHMENT_ID: &str = "mekanism:meltdown_data";

/// How far a source reaches, in blocks (`RadiationLevelData.MAX_BLOCK_RANGE`, from
/// `general.radiation.chunkCheckRadius`).
pub fn block_range() -> i32 {
    level::configured_block_range()
}

fn codec_context_key(name: &'static str) -> JavaString {
    JavaString::from(name)
}

/// The attachment codec for a level's sources (`RadiationLevelData#serialize`/`#deserialize`).
pub fn level_data_codec() -> AttachmentCodec<LevelRadiationData> {
    AttachmentCodec::new(
        |data, _| Ok(data.encode()),
        |compound, _| Ok(LevelRadiationData::decode(compound, block_range())),
    )
}

/// The attachment codec for a level's meltdowns (`MeltdownLevelData#serialize`/`#deserialize`).
pub fn meltdown_data_codec() -> AttachmentCodec<MeltdownLevelData> {
    AttachmentCodec::new(
        |data, _| Ok(data.encode()),
        |compound, _| Ok(MeltdownLevelData::decode(compound)),
    )
}

/// `MekanismAttachmentTypes.RADIATION`'s codec: `{radiation: <double>}`, written only above the
/// baseline so a clean entity occupies nothing in the save.
pub fn dose_codec() -> AttachmentCodec<f64> {
    AttachmentCodec::new(
        |dose, _| {
            if *dose > BASELINE_RADIATION {
                if !dose.is_finite() {
                    return Err(mod_api::AttachmentError::Encode);
                }
                Ok(Some(Compound::from([(
                    codec_context_key(RADIATION),
                    Tag::Double(dose.to_bits()),
                )])))
            } else {
                Ok(None)
            }
        },
        |compound, _| {
            compound
                .get(&codec_context_key(RADIATION))
                .and_then(nbt::tag_as_f64)
                .filter(|v| (BASELINE_RADIATION..=f64::MAX).contains(v))
                .ok_or(mod_api::AttachmentError::Decode)
        },
    )
}

/// The sync codec for an entity's dose: Mekanism sends the raw double to the entity's owner.
pub fn dose_sync_codec() -> AttachmentSyncCodec<f64> {
    AttachmentSyncCodec::new(
        |dose, _, _| {
            Ok(Some(Compound::from([(
                codec_context_key(RADIATION),
                Tag::Double(dose.to_bits()),
            )])))
        },
        |compound, _| match compound.get(&codec_context_key(RADIATION)) {
            Some(Tag::Double(bits)) => Ok(f64::from_bits(*bits)),
            _ => Err(mod_api::AttachmentError::Decode),
        },
    )
}

/// The keys [`RadiationPackage::register`] resolved.
#[derive(Clone)]
pub struct RadiationHandles {
    /// `mekanism:radiation_data` on a level.
    pub level_data: AttachmentKey<LevelRadiationData>,
    /// `mekanism:meltdown_data` on a level.
    pub meltdown_data: AttachmentKey<MeltdownLevelData>,
    /// `mekanism:radiation` on an entity.
    pub dose: AttachmentKey<f64>,
    /// `mekanism:radiation`, the damage type radiation hurts with.
    pub damage_type: DamageTypeKey,
}

struct Installed {
    handles: RadiationHandles,
    manager: SharedRadiationManager,
    /// The level's meltdowns draw from the level's own stream in Mekanism
    /// (`Meltdown#update` uses `world.getRandom()`); Sunrise lends a level's stream only inside a
    /// `with_random` call, so the package keeps one generator for the meltdowns it ticks.
    meltdown_rand: Mutex<Option<LegacyRandomSource>>,
}

/// Mekanism's radiation package: its attachments, its manager, and its hook entry points.
///
/// The root mod owns one of these, forwards its hooks to the methods below, and gives the manager
/// to whatever else needs it (the Geiger counter, the hazmat suit, machines that dump radioactive
/// chemicals).
pub struct RadiationPackage {
    installed: Mutex<Option<Installed>>,
    seed: i64,
}

impl Default for RadiationPackage {
    fn default() -> Self {
        Self::new()
    }
}

/// The fixed seed used while Sunrise exposes no `RandomSupport.generateUniqueSeed()`
/// counterpart for [`LegacyRandomSource`] (`B3`, `docs/gaps/port-p59.md`).
///
/// `RadiationManager.java:47` uses `RandomSource.create()`. Sunrise's `next_unique_seed()` in
/// `sunrise-mod-vocab/src/world/random.rs:259` is private and only exposed for `WorldgenRandom`
/// (Xoroshiro). Deterministic tests should call [`RadiationPackage::with_seed`] directly rather
/// than relying on this stand-in.
pub const UNIQUE_SEED_STAND_IN: i64 = 0;

impl RadiationPackage {
    /// A package whose decay chance comes from its own legacy generator, as Mekanism's static `RAND` is
    /// (`RandomSource.create()`).
    pub fn new() -> Self {
        // GAP(B3: unique seed): RadiationManager.java:47 uses RandomSource.create().
        // Sunrise's `next_unique_seed()` (`sunrise-mod-vocab/src/world/random.rs:259`) is private
        // and only exposed for Xoroshiro (`WorldgenRandom::unique`). See docs/gaps/port-p59.md.
        Self::with_seed(UNIQUE_SEED_STAND_IN)
    }

    /// A package whose decay chance comes from `seed`, so a test can pin it.
    pub fn with_seed(seed: i64) -> Self {
        Self {
            installed: Mutex::new(None),
            seed,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Installed>> {
        self.installed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Declares the package's attachments and damage type and builds its manager.
    ///
    /// MekanismAttachmentTypes.java:26–31 and MeltdownLevelData.java:25 require these attachments.
    pub fn register(&self, r: &mut dyn Registrar) -> Result<SharedRadiationManager, String> {
        let level_data = r
            .register_attachment_type(
                AttachmentDescriptor::new(
                    RADIATION_LEVEL_DATA_ATTACHMENT_ID,
                    LevelRadiationData::new,
                )
                .serialize(level_data_codec()),
            )
            .map_err(|error| format!("registering radiation sources: {error}"))?;
        let meltdown_data = r
            .register_attachment_type(
                AttachmentDescriptor::new(MELTDOWN_DATA_ATTACHMENT_ID, MeltdownLevelData::new)
                    .serialize(meltdown_data_codec()),
            )
            .map_err(|error| format!("registering meltdown data: {error}"))?;
        // GAP(B9: #1212): MekanismAttachmentTypes.java:30 syncs `RADIATION` only to the entity's
        // owner (`(holder, player) -> player == holder`). Sunrise's `AttachmentDescriptor::sync`
        // (`sunrise-mod-vocab/src/parts/attachment_types.rs:65`) takes no recipient predicate and
        // broadcasts to every client tracking `holder`. See docs/gaps/port-p59.md.
        let dose = r
            .register_attachment_type(
                AttachmentDescriptor::new(RADIATION_ATTACHMENT_ID, || BASELINE_RADIATION)
                    .serialize(dose_codec())
                    .sync(dose_sync_codec()),
            )
            .map_err(|error| format!("registering radiation dose: {error}"))?;
        // Session-only: a reconnect always gets its first reading, even at the same position.
        let last_reading = r
            .register_attachment_type(AttachmentDescriptor::new(
                "mekanism:last_environmental_radiation",
                || exposure::PreviousRadiationData::of(BASELINE_RADIATION),
            ))
            .map_err(|error| format!("registering ambient radiation readings: {error}"))?;
        let damage_type = r.damage_type_key(RADIATION_DAMAGE_TYPE_ID);
        let manager = RadiationManagerImpl::new(
            level_data.clone(),
            dose.clone(),
            last_reading,
            LegacyRandomSource::new(self.seed),
        );
        let manager = std::sync::Arc::new(manager);
        let provider = manager.clone();
        r.entity_capability(
            &mekanism_api::radiation::capability::RADIATION_ENTITY,
            mod_api::LIVING_ENTITY_FAMILY,
            move |host, entity, ()| {
                let handler =
                    exposure::RadiationEntityHandler::open(provider.clone(), host, entity)?;
                Some(Box::new(handler))
            },
        );
        *self.lock() = Some(Installed {
            handles: RadiationHandles {
                level_data,
                meltdown_data,
                dose,
                damage_type,
            },
            manager: manager.clone(),
            meltdown_rand: Mutex::new(Some(LegacyRandomSource::new(self.seed ^ 0x5DEECE66D))),
        });
        Ok(manager)
    }

    /// The manager, once [`Self::register`] has run.
    pub fn manager(&self) -> Option<SharedRadiationManager> {
        self.lock()
            .as_ref()
            .map(|installed| installed.manager.clone())
    }

    /// The keys the package resolved.
    pub fn handles(&self) -> Option<RadiationHandles> {
        self.lock()
            .as_ref()
            .map(|installed| installed.handles.clone())
    }

    /// Whether [`Self::register`] has run.
    pub fn is_registered(&self) -> bool {
        self.lock().is_some()
    }

    /// `server_tick` (`ServerTickEvent.Pre`, `RadiationManager.java:230-235`): decides once per
    /// server tick whether this tick decays sources across all dimensions, skipping the random
    /// draw when radiation is disabled or the tick rate is frozen (`!world_running`).
    pub fn server_tick_pre(&self, world_running: bool) {
        if let Some(manager) = self.manager() {
            manager.tick_pre_with_running(world_running);
        }
    }

    /// `level_tick_pre`: convenience wrapper for callers ticking a single running level directly.
    /// Prefer [`Self::server_tick_pre`] from `Hooks::server_tick` (`ServerTickPhase::ServerTickStart`)
    /// so multi-dimension servers roll the 1/20 decay chance once per server tick as Java does.
    pub fn level_tick_pre(&self, _host: &mut dyn ServerHost) {
        self.server_tick_pre(true);
    }

    /// `level_tick_post` (`LevelTickEvent.Post`): decays this level's sources when the tick drew
    /// the chance, saves them, and ticks the level's meltdowns.
    pub fn level_tick_post(&self, host: &mut dyn ServerHost, level: LevelRef) {
        let Some(manager) = self.manager() else {
            return;
        };
        manager.tick_level(host, level);
        self.tick_meltdowns(host, level);
    }

    /// `entity_tick_post` (`EntityTickEvent.Post`, `PlayerExposure.java:36-44`): one tick of
    /// exposure for a non-player living entity. Players tick via `player_tick_post`
    /// (`CommonPlayerTickHandler.java:113`) so they are skipped here when already handled there.
    pub fn entity_tick_post(&self, host: &mut dyn ServerHost, entity: u32) {
        let Some(manager) = self.manager() else {
            return;
        };
        let Some(entity) = host.entity(entity) else {
            return;
        };
        if let Some(living) = host.living(entity)
            && living.player(host).is_some()
        {
            return;
        }
        manager.tick_living(host, entity);
    }

    /// `player_tick_post` (`PlayerTickEvent.Post`, `CommonPlayerTickHandler.java:113`,
    /// `PlayerExposure.java:31-33`): one tick of exposure for a server player.
    pub fn player_tick_post(&self, host: &mut dyn ServerHost, player: mod_api::PlayerRef) {
        let Some(manager) = self.manager() else {
            return;
        };
        if let Some(body) = player.body(host) {
            manager.tick_living(host, body.entity());
        }
    }

    /// The level's meltdowns, saved under `mekanism:meltdown_data`
    /// (`MeltdownLevelData`).
    pub fn meltdowns(&self, host: &mut dyn ServerHost, level: LevelRef) -> MeltdownLevelData {
        let Some(handles) = self.handles() else {
            return MeltdownLevelData::new();
        };
        level
            .get_existing_attachment(host, &handles.meltdown_data, |value| value.cloned())
            .inspect_err(|error| log::error!("loading level meltdowns: {error:?}"))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    /// Starts a meltdown in the reactor's level (`MeltdownLevelData#createMeltdown`).
    pub fn create_meltdown(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        meltdown: meltdown::Meltdown,
    ) {
        let Some(handles) = self.handles() else {
            return;
        };
        let Ok(mut data) = level
            .get_attachment(host, &handles.meltdown_data, Clone::clone)
            .inspect_err(|e| log::error!("loading meltdown data: {e:?}"))
        else {
            return;
        };
        data.create_meltdown(meltdown);
        if let Err(e) = level.set_attachment(host, &handles.meltdown_data, data) {
            log::error!("saving meltdown data: {e:?}");
        }
    }

    /// Ticks the level's meltdowns and saves what is left.
    fn tick_meltdowns(&self, host: &mut dyn ServerHost, level: LevelRef) {
        let Some(handles) = self.handles() else {
            return;
        };
        let mut data = self.meltdowns(host, level);
        if data.is_empty() {
            return;
        }
        let mut rand = {
            let installed = self.lock();
            let taken = installed.as_ref().and_then(|installed| {
                installed
                    .meltdown_rand
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take()
            });
            match taken {
                Some(rand) => rand,
                None => return,
            }
        };
        data.tick(host, level, &mut rand);
        if let Some(installed) = self.lock().as_ref() {
            *installed
                .meltdown_rand
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(rand);
        }
        let saved = if data.is_empty() {
            level
                .remove_attachment(host, &handles.meltdown_data)
                .map(|_| ())
        } else {
            level.set_attachment(host, &handles.meltdown_data, data)
        };
        if let Err(e) = saved {
            log::error!("saving ticked meltdowns: {e:?}");
        }
    }

    /// The radiation damage type's key, for a caller that registers content against it.
    pub fn damage_type(&self) -> Option<DamageTypeKey> {
        self.lock()
            .as_ref()
            .map(|installed| installed.handles.damage_type)
    }

    /// `mekanism:radiation`'s identifier, for a damage type table.
    pub fn damage_type_id() -> &'static str {
        RADIATION_DAMAGE_TYPE_ID
    }

    /// The parsed `mekanism:radiation` identifier.
    pub fn damage_type_identifier() -> mod_api::Identifier {
        radiation_damage_type_identifier()
    }

    /// The baseline level and the floor a source decays to, as Mekanism's manager reports them.
    pub const fn baseline_radiation() -> f64 {
        BASELINE_RADIATION
    }

    /// [`Self::baseline_radiation`]'s counterpart: the faintest level that still matters.
    pub const fn min_radiation_magnitude() -> f64 {
        MIN_RADIATION_MAGNITUDE
    }

    /// A position's ambient level, for a hook that has no manager handle yet.
    pub fn radiation_level_at(
        &self,
        host: &dyn mod_api::Host,
        level: LevelRef,
        pos: BlockPos,
    ) -> f64 {
        self.manager().map_or(BASELINE_RADIATION, |manager| {
            mekanism_api::radiation::RadiationManager::radiation_level_at(
                manager.as_ref(),
                host,
                level,
                pos,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_level_attachment_is_registered_and_names_mekanisms_file() {
        assert_eq!(
            RADIATION_LEVEL_DATA_ATTACHMENT_ID,
            "mekanism:radiation_data"
        );
        assert_eq!(RADIATION_ATTACHMENT_ID, "mekanism:radiation");
        assert_eq!(MELTDOWN_DATA_ATTACHMENT_ID, "mekanism:meltdown_data");
        assert_eq!(RADIATION_DAMAGE_TYPE_ID, "mekanism:radiation");
        assert_eq!(block_range(), 80, "general.radiation.chunkCheckRadius is 5");
    }

    #[test]
    fn the_dose_codec_writes_only_a_dirty_entity_and_reads_the_baseline_back() {
        let codec = dose_codec();
        let ctx = mod_api::CodecContext::empty();
        // MekanismAttachmentTypes.java:27-30 defaults an absent attachment; a present one requires the radiation field.
        assert_eq!(
            (codec.decode)(&Compound::default(), &ctx),
            Err(mod_api::AttachmentError::Decode)
        );
        let at_baseline = BASELINE_RADIATION;
        assert_eq!(
            (codec.encode)(&at_baseline, &ctx).expect("baseline encodes"),
            None,
            "a clean entity saves nothing"
        );
        let dirty = 0.25;
        let encoded = (codec.encode)(&dirty, &ctx)
            .expect("a dirty entity encodes")
            .expect("a dirty entity writes a compound");
        assert_eq!(
            encoded.get(&JavaString::from(RADIATION)),
            Some(&Tag::Double(0.25f64.to_bits()))
        );
        assert_eq!((codec.decode)(&encoded, &ctx), Ok(0.25));
    }

    #[test]
    fn the_sync_codec_always_sends_the_current_dose() {
        let codec = dose_sync_codec();
        let ctx = mod_api::CodecContext::empty();
        assert_eq!(
            (codec.decode)(&Compound::default(), &ctx),
            Err(mod_api::AttachmentError::Decode)
        );
        assert!(
            (codec.encode)(&BASELINE_RADIATION, &ctx, true)
                .expect("baseline syncs")
                .is_some(),
            "Mekanism sends the raw double, baseline included"
        );
    }
}
