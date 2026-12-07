// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Where a level's radiation sources live while the world runs, how they decay, and how a dose
//! reaches an entity (`mekanism.common.lib.radiation.RadiationManager`, `PlayerExposure`).

use crate::exposure::PreviousRadiationData;
use crate::level::{
    LevelAndMaxMagnitude, LevelRadiationData, RadiationSourceData, configured_block_range,
};
use crate::scale::RadiationScale;
use crate::util::{radiation_resistance, shielded_dose};
use mekanism_api::chemical::{ChemicalInstance, ChemicalResource, ChemicalTank};
use mekanism_api::radiation::{
    BASELINE_RADIATION, HandlerRadiationClearer, RADIATION_DAMAGE_TYPE_ID, RadiationManager,
    RadiationSource, radiation_entity, set_radiation_enabled,
};
use mekanism_config::MekanismConfig;
use mod_api::{
    AttachmentError, AttachmentKey, BlockPos, EntityRef, GameMode, Holder, Host, HostTransaction,
    LegacyRandomSource, LevelRef, LivingRef, PlayerRef, RandomSource, ResourceHandler, ServerHost,
    TransactionContext,
};
use std::fmt;
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// Vanilla's `SharedConstants.TICKS_PER_SECOND`: both of Mekanism's per-tick chances divide by it.
pub const TICKS_PER_SECOND: i32 = 20;

/// Typed refusal for radiation source queries (`RadiationManager.java:63-69, 97-149`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RadiationReadError {
    /// The radiation manager has not been registered yet.
    NotRegistered,
    /// B9 (`docs/gaps/port-p59.md`): Sunrise exposes named-level attachments only through
    /// `&mut dyn ServerHost` (`LevelRef::get_existing_attachment`), whereas `&dyn Host`
    /// (`AttachmentKey::read(..., Holder::Level, ...)`) addresses only the level currently in
    /// place. Refused rather than substituting baseline or empty data for a parked dimension.
    ParkedLevelImmutableReadUnavailable { level: LevelRef },
    /// The host refused the attachment read.
    Attachment(AttachmentError),
}

impl fmt::Display for RadiationReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotRegistered => write!(f, "radiation manager is not registered"),
            Self::ParkedLevelImmutableReadUnavailable { level } => write!(
                f,
                "GAP(B9): immutable radiation read for parked level {level:?} is unavailable; \
                 use a mutable ServerHost named-level read instead"
            ),
            Self::Attachment(error) => write!(f, "radiation attachment read failed: {error:?}"),
        }
    }
}

impl std::error::Error for RadiationReadError {}

/// Typed error for living-entity radiation dose reads, writes, decay, and sync
/// (`RadiationEntity.java:27-37, 81-91`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DoseError {
    /// The radiation manager has not been registered yet.
    NotRegistered,
    /// The entity is not a living entity (`Capabilities.java:84-87`).
    NotLiving(EntityRef),
    /// The requested magnitude was NaN or infinite.
    NonFiniteMagnitude,
    /// The host refused the attachment read, write, or sync.
    Attachment(AttachmentError),
}

impl fmt::Display for DoseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotRegistered => write!(f, "radiation manager is not registered"),
            Self::NotLiving(entity) => {
                write!(
                    f,
                    "entity {entity:?} is not a living entity and holds no radiation dose"
                )
            }
            Self::NonFiniteMagnitude => write!(f, "radiation dose magnitude must be finite"),
            Self::Attachment(error) => write!(f, "radiation dose attachment error: {error:?}"),
        }
    }
}

impl std::error::Error for DoseError {}

/// Typed B9 refusal for owner-only (`player == holder`) attachment sync filtering
/// (`MekanismAttachmentTypes.java:30`, Sunrise issue `#1212`).
///
/// Sunrise's `AttachmentDescriptor::sync` (`sunrise-mod-vocab/src/parts/attachment_types.rs:65`)
/// accepts no recipient predicate; `AttachmentKey::sync_data` queues delivery to every client
/// tracking `holder` (`sunrise-gameplay/src/game/modding/attachment_sync.rs:198-205`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrivateDoseSyncUnavailable {
    /// The entity whose personal dose would have been restricted to its owning player.
    pub entity: EntityRef,
}

impl fmt::Display for PrivateDoseSyncUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "GAP(B9/#1212): Sunrise AttachmentDescriptor::sync has no owner-only recipient \
             predicate for entity {:?}; dose attachment syncs to all tracking clients",
            self.entity
        )
    }
}

impl std::error::Error for PrivateDoseSyncUnavailable {}

/// The network package's sender for `PacketEnvironmentalRadiationData`. Returns whether
/// the player's connection accepted the packet.
pub type ReadingSender = fn(&mut dyn ServerHost, PlayerRef, LevelAndMaxMagnitude) -> bool;

/// Mekanism's radiation manager. Sources and doses are owned by the world's attachments.
pub struct RadiationManagerImpl {
    level_data: AttachmentKey<LevelRadiationData>,
    dose: AttachmentKey<f64>,
    last_reading: AttachmentKey<PreviousRadiationData>,
    sender: OnceLock<ReadingSender>,
    rand: Mutex<LegacyRandomSource>,
    should_decay_this_tick: AtomicBool,
}

impl std::fmt::Debug for RadiationManagerImpl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RadiationManagerImpl")
            .field("level_data", &self.level_data.id())
            .field("dose", &self.dose.id())
            .finish()
    }
}

impl RadiationManagerImpl {
    /// The manager over the attachments the package registered and the generator it draws the
    /// decay chance from (`RadiationManager.RAND`).
    pub fn new(
        level_data: AttachmentKey<LevelRadiationData>,
        dose: AttachmentKey<f64>,
        last_reading: AttachmentKey<PreviousRadiationData>,
        rand: LegacyRandomSource,
    ) -> Self {
        Self {
            level_data,
            dose,
            last_reading,
            sender: OnceLock::new(),
            rand: Mutex::new(rand),
            should_decay_this_tick: AtomicBool::new(false),
        }
    }

    /// The level attachment key the sources are saved under.
    pub fn level_data_key(&self) -> &AttachmentKey<LevelRadiationData> {
        &self.level_data
    }

    /// The entity attachment key a dose is saved under.
    pub fn dose_key(&self) -> &AttachmentKey<f64> {
        &self.dose
    }

    /// Apply a change to this level's attachment. Only radiation releases create a table.
    fn change_sources(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        create: bool,
        change: impl FnOnce(&mut LevelRadiationData) -> bool,
    ) {
        let Ok(existing) = level
            .get_existing_attachment(host, &self.level_data, |data| data.cloned())
            .inspect_err(|e| log::error!("loading radiation sources for update: {e:?}"))
        else {
            return;
        };
        let mut data = match existing {
            Some(data) => data,
            None if create => LevelRadiationData::new(),
            None => return,
        };
        if !change(&mut data) {
            return;
        }
        let written = if data.is_empty() {
            level
                .remove_attachment(host, &self.level_data)
                .inspect_err(|e| log::error!("removing radiation sources: {e:?}"))
                .is_ok()
        } else {
            level
                .set_attachment(host, &self.level_data, data)
                .inspect_err(|e| log::error!("saving radiation sources: {e:?}"))
                .is_ok()
        };
        if written {
            self.update_players(host, Some(level));
        }
    }

    /// A borrowed host exposes only the current level's attachment map (`GAP(B9)`,
    /// `docs/gaps/port-p59.md`). Parked levels refuse explicitly instead of substituting empty
    /// data.
    fn read_sources_immutable<R>(
        &self,
        host: &dyn Host,
        level: LevelRef,
        read: impl FnOnce(&LevelRadiationData) -> R,
    ) -> Result<Option<R>, RadiationReadError> {
        let current = if host.is_client_side() {
            host.level(host.dimension()) == Some(level)
        } else {
            level.in_place(host)
        };
        if !current {
            // GAP(B9): Sunrise's immutable `AttachmentKey::read(..., Holder::Level, ...)` reads
            // only the in-place level. Named-level reads require `&mut dyn ServerHost`
            // (`LevelRef::get_existing_attachment`). See docs/gaps/port-p59.md.
            return Err(RadiationReadError::ParkedLevelImmutableReadUnavailable { level });
        }
        self.level_data
            .read(host, Holder::Level, |data| data.map(read))
            .map_err(RadiationReadError::Attachment)
    }

    /// Reads the radiation table of any open level — active or parked — through Sunrise's named
    /// mutable level attachment read (`LevelRef::get_existing_attachment`).
    fn read_sources_in<R>(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        read: impl FnOnce(&LevelRadiationData) -> R,
    ) -> Result<Option<R>, RadiationReadError> {
        level
            .get_existing_attachment(host, &self.level_data, |data| data.map(read))
            .map_err(RadiationReadError::Attachment)
    }

    /// Fallible cross-dimension radiation level read (`RadiationManager.java:137-143`) using
    /// Sunrise's named mutable level attachment read (`LevelRef::get_existing_attachment`).
    pub fn try_radiation_level_in(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
    ) -> Result<f64, RadiationReadError> {
        Ok(self.try_level_and_max_magnitude_in(host, level, pos)?.level)
    }

    /// Fallible cross-dimension level and max-magnitude read (`RadiationManager.java:145-151`).
    pub fn try_level_and_max_magnitude_in(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
    ) -> Result<LevelAndMaxMagnitude, RadiationReadError> {
        Ok(self
            .read_sources_in(host, level, |data| data.level_and_max_magnitude(pos))?
            .unwrap_or(LevelAndMaxMagnitude::BASELINE))
    }

    /// Fallible cross-dimension chunk source listing (`RadiationManager.java:98-112`).
    pub fn try_radiation_sources_in(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        chunk_x: i32,
        chunk_z: i32,
    ) -> Result<Vec<RadiationSourceData>, RadiationReadError> {
        Ok(self
            .read_sources_in(host, level, |data| data.sources_in_chunk(chunk_x, chunk_z))?
            .unwrap_or_default())
    }

    /// Fallible immutable-host radiation level read. Succeeds for the level in place; refuses
    /// parked levels with [`RadiationReadError::ParkedLevelImmutableReadUnavailable`] (`B9`).
    pub fn try_radiation_level_at(
        &self,
        host: &dyn Host,
        level: LevelRef,
        pos: BlockPos,
    ) -> Result<f64, RadiationReadError> {
        Ok(self
            .read_sources_immutable(host, level, |data| data.level_and_max_magnitude(pos).level)?
            .unwrap_or(BASELINE_RADIATION))
    }

    /// Fallible immutable-host chunk source listing. Refuses parked levels (`B9`).
    pub fn try_radiation_sources(
        &self,
        host: &dyn Host,
        level: LevelRef,
        chunk_x: i32,
        chunk_z: i32,
    ) -> Result<Vec<RadiationSourceData>, RadiationReadError> {
        Ok(self
            .read_sources_immutable(host, level, |data| data.sources_in_chunk(chunk_x, chunk_z))?
            .unwrap_or_default())
    }

    /// Fallible immutable-host level and max-magnitude read at `entity`'s position. Refuses
    /// entities in parked levels (`B9`).
    pub fn try_level_and_max_magnitude_for(
        &self,
        host: &dyn Host,
        entity: EntityRef,
    ) -> Result<LevelAndMaxMagnitude, RadiationReadError> {
        let Some(level) = entity.level(host) else {
            return Ok(LevelAndMaxMagnitude::BASELINE);
        };
        let Some([x, y, z]) = entity.block_position(host) else {
            return Ok(LevelAndMaxMagnitude::BASELINE);
        };
        Ok(self
            .read_sources_immutable(host, level, |data| {
                data.level_and_max_magnitude(BlockPos::new(x, y, z))
            })?
            .unwrap_or(LevelAndMaxMagnitude::BASELINE))
    }

    /// A server command may inspect any open dimension, including a parked level.
    pub fn radiation_level_in(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
    ) -> f64 {
        match self.try_radiation_level_in(host, level, pos) {
            Ok(level) => level,
            Err(error) => {
                log::error!("reading radiation level: {error}");
                BASELINE_RADIATION
            }
        }
    }

    /// The level and strongest source at an entity's block position
    /// (`RadiationManager#getRadiationLevelAndMaxMagnitude`).
    ///
    /// On a `&dyn Host`, reads of a parked dimension cannot resolve under Sunrise (`B9`) and log
    /// the refusal before returning baseline; prefer [`Self::try_level_and_max_magnitude_in`] when
    /// a `&mut dyn ServerHost` is available.
    pub fn level_and_max_magnitude_for(
        &self,
        host: &dyn Host,
        entity: EntityRef,
    ) -> LevelAndMaxMagnitude {
        match self.try_level_and_max_magnitude_for(host, entity) {
            Ok(reading) => reading,
            Err(error) => {
                log::warn!("{error}");
                LevelAndMaxMagnitude::BASELINE
            }
        }
    }

    /// Connect the environmental radiation payload registered by the root mod.
    pub fn set_reading_sender(&self, send: ReadingSender) -> Result<(), ReadingSender> {
        self.sender.set(send)
    }

    fn update_players(&self, host: &mut dyn ServerHost, level: Option<LevelRef>) {
        if self.sender.get().is_none() {
            return;
        }
        for player in host.players().server_players() {
            if level.is_none() || player.level(host) == level {
                self.update_client_radiation(host, player);
            }
        }
    }

    /// Send a player's new ambient reading when its visible digits change.
    pub fn update_client_radiation(&self, host: &mut dyn ServerHost, player: PlayerRef) {
        let Some(send) = self.sender.get() else {
            return;
        };
        let Some(level) = player.level(host) else {
            return;
        };
        let Some([x, y, z]) = player.entity().block_position(host) else {
            return;
        };
        let Ok(reading) = level
            .get_existing_attachment(host, &self.level_data, |data| {
                data.map_or(LevelAndMaxMagnitude::BASELINE, |data| {
                    data.level_and_max_magnitude(BlockPos::new(x, y, z))
                })
            })
            .inspect_err(|e| log::error!("loading ambient radiation reading: {e:?}"))
        else {
            return;
        };
        self.send_reading(host, player, reading, *send);
    }

    fn send_reading(
        &self,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        reading: LevelAndMaxMagnitude,
        send: impl FnOnce(&mut dyn ServerHost, PlayerRef, LevelAndMaxMagnitude) -> bool,
    ) {
        let holder = Holder::Player(player.uuid());
        if let Ok(Some(next)) = self
            .last_reading
            .read(host, holder, |previous| {
                PreviousRadiationData::compare_to(previous, reading.level)
            })
            .inspect_err(|e| log::error!("loading last radiation reading: {e:?}"))
            && send(host, player, reading)
            && let Err(e) = self.last_reading.set(host, holder, next)
        {
            log::error!("saving sent radiation reading: {e:?}");
        }
    }

    /// Forget the last environmental packet when a player leaves or changes dimension
    /// (`PlayerExposure.resetPlayer`). Their persisted dose is independent of this reading.
    pub fn reset_player(&self, host: &mut dyn ServerHost, uuid: u128) {
        if let Err(e) = self.last_reading.remove(host, Holder::Player(uuid)) {
            log::error!("resetting player {uuid} radiation reading: {e:?}");
        }
    }

    /// Whether radiation is enabled, mirrored into the crate-wide flag the chemical attributes
    /// read (`RadiationManager#isGlobalRadiationEnabled`).
    pub fn enabled() -> bool {
        let enabled = MekanismConfig::general().radiation_enabled.get_or_default();
        set_radiation_enabled(enabled);
        enabled
    }

    /// `RadiationManager#onTickPre` (`RadiationManager.java:230-235`): whether this tick is the
    /// one in twenty that decays sources.
    ///
    /// Matches Java's short-circuit order: when radiation is disabled or the server tick rate is
    /// frozen (`!world_running`), `RAND.nextInt(20)` is not drawn and `should_decay_this_tick` is
    /// cleared. The chance is drawn from the manager's own generator (`RadiationManager.RAND`), so
    /// no level's stream is touched.
    pub fn tick_pre_with_running(&self, world_running: bool) {
        let decays = if Self::enabled() && world_running {
            let mut rand = self
                .rand
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            rand.next_int_bound(TICKS_PER_SECOND) == 0
        } else {
            false
        };
        self.should_decay_this_tick.store(decays, Ordering::Relaxed);
    }

    /// [`Self::tick_pre_with_running`] assuming the world is running normally.
    pub fn tick_pre(&self) {
        self.tick_pre_with_running(true);
    }

    /// `RadiationManager#tickServerWorld`: decays the level's sources when this tick drew the
    /// chance, then saves them.
    pub fn tick_level(&self, host: &mut dyn ServerHost, level: LevelRef) {
        if self.decays_this_tick() {
            self.change_sources(host, level, false, |data| {
                data.decay();
                true
            });
        }
    }

    /// Whether this tick is a decay tick, for a caller that ticks levels through
    /// [`Self::tick_level`] itself.
    pub fn decays_this_tick(&self) -> bool {
        self.should_decay_this_tick.load(Ordering::Relaxed)
    }

    /// Fallible read of an entity's accumulated dose in Sv (`RadiationEntity.java:28-30`).
    pub fn try_dose(&self, host: &dyn ServerHost, entity: EntityRef) -> Result<f64, DoseError> {
        let holder = Self::holder_of(host, entity).ok_or(DoseError::NotLiving(entity))?;
        Ok(self
            .dose
            .read(host, holder, |value| value.copied())
            .map_err(DoseError::Attachment)?
            .unwrap_or(BASELINE_RADIATION))
    }

    /// The entity's accumulated dose in Sv (`RadiationEntity.getRadiation`).
    pub fn dose(&self, host: &dyn ServerHost, entity: EntityRef) -> f64 {
        match self.try_dose(host, entity) {
            Ok(value) => value,
            Err(DoseError::NotLiving(_)) => BASELINE_RADIATION,
            Err(error) => {
                log::error!("{error}");
                BASELINE_RADIATION
            }
        }
    }

    /// Sets a living entity's dose (clamped at [`BASELINE_RADIATION`]) and requests its attachment
    /// sync (`RadiationEntity.java:82-85`), returning the stored dose or a typed error.
    pub fn try_set_dose(
        &self,
        host: &mut dyn ServerHost,
        entity: EntityRef,
        magnitude: f64,
    ) -> Result<f64, DoseError> {
        if !magnitude.is_finite() {
            return Err(DoseError::NonFiniteMagnitude);
        }
        let holder = Self::holder_of(host, entity).ok_or(DoseError::NotLiving(entity))?;
        let clamped = magnitude.max(BASELINE_RADIATION);
        self.dose
            .set(host, holder, clamped)
            .map_err(DoseError::Attachment)?;
        self.dose
            .sync_data(host, holder)
            .map_err(DoseError::Attachment)?;
        Ok(clamped)
    }

    /// Decays a living entity's dose by Java's configured multiplier
    /// (`RadiationEntity.java:88-90`: `getRadiation() * general.radiationTargetDecayRate.get()`),
    /// clamping at [`BASELINE_RADIATION`] and requesting attachment sync.
    pub fn try_decay_dose(
        &self,
        host: &mut dyn ServerHost,
        entity: EntityRef,
    ) -> Result<f64, DoseError> {
        let current = self.try_dose(host, entity)?;
        let rate = MekanismConfig::general().radiation_target_decay_rate.get();
        self.try_set_dose(host, entity, current * rate)
    }

    /// Explicitly refuses owner-only (`player == holder`) private attachment sync (`B9` / `#1212`).
    ///
    /// Sunrise's `AttachmentDescriptor::sync` accepts no recipient predicate, so callers requiring
    /// strictly private dose delivery cannot rely on `AttachmentKey::sync_data` to hide the value
    /// from other tracking players.
    pub fn require_private_dose_sync(
        &self,
        entity: EntityRef,
    ) -> Result<(), PrivateDoseSyncUnavailable> {
        Err(PrivateDoseSyncUnavailable { entity })
    }

    /// Sets a living entity's dose and requests its attachment sync (`RadiationEntity.set`).
    pub fn set_dose(&self, host: &mut dyn ServerHost, entity: EntityRef, magnitude: f64) {
        match self.try_set_dose(host, entity, magnitude) {
            Ok(_) | Err(DoseError::NotLiving(_)) => {}
            Err(error) => log::error!("updating radiation dose: {error}"),
        }
    }

    pub(crate) fn holder_of(host: &dyn ServerHost, entity: EntityRef) -> Option<Holder> {
        let living = host.living(entity)?;
        Some(match living.player(host) {
            Some(player) => Holder::Player(player.uuid()),
            None => Holder::Entity(entity.id()),
        })
    }

    /// `PlayerExposure#updateEntityRadiation`: one tick of exposure for a living entity.
    ///
    /// Every twentieth tick the entity takes the ambient dose (Sv/h turned into Sv/s) and its
    /// accumulated dose decays; every tick it may feel what it carries. Uses Sunrise's named
    /// mutable level read (`try_level_and_max_magnitude_in`) so entities in parked dimensions read
    /// their own dimension's sources.
    pub fn tick_living(&self, host: &mut dyn ServerHost, entity: EntityRef) {
        if !Self::enabled() {
            return;
        }
        let Some(living) = host.living(entity) else {
            return;
        };
        let Some(level) = entity.level(host) else {
            return;
        };
        let capability = radiation_entity(host, entity);
        let draw = level.with_random(host, |rng| rng.next_int_bound(TICKS_PER_SECOND));
        if draw == Some(0) {
            if let Some([x, y, z]) = entity.block_position(host) {
                match self.try_level_and_max_magnitude_in(host, level, BlockPos::new(x, y, z)) {
                    Ok(reading) => {
                        if reading.level > BASELINE_RADIATION && self.may_be_radiated(host, entity)
                        {
                            // Sv/h to Sv/s.
                            self.radiate_entity(host, living, reading.level / 3_600.0);
                        }
                    }
                    Err(error) => {
                        log::error!("reading ambient radiation for {entity:?}: {error}");
                    }
                }
            }
            if let Some(capability) = &capability {
                capability.decay(host);
            }
        }
        if let Some(capability) = capability {
            capability.update(host);
        }
    }

    /// Whether radiation may touch this entity: any mob, and a player in survival or adventure
    /// (`MekanismUtils.isPlayingMode`).
    pub fn may_be_radiated(&self, host: &mut dyn ServerHost, entity: EntityRef) -> bool {
        self.is_playing_mode(host, entity).unwrap_or(true)
    }

    /// `Some` of whether `entity` is a player in survival or adventure, `None` for a mob.
    fn is_playing_mode(&self, host: &mut dyn ServerHost, entity: EntityRef) -> Option<bool> {
        let living = host.living(entity)?;
        let player = living.player(host)?;
        Some(matches!(
            player.game_mode(host),
            Some(GameMode::Survival | GameMode::Adventure)
        ))
    }

    /// `RadiationEntity#update`: hurts and exhausts the entity according to how severe its dose
    /// is, drawing the level's random in Mekanism's order.
    pub fn update_dose_effects(&self, host: &mut dyn ServerHost, entity: EntityRef) {
        let Some(level) = entity.level(host) else {
            return;
        };
        let Some(living) = host.living(entity) else {
            return;
        };
        if living.alive(host) != Some(true) || !self.may_be_radiated(host, entity) {
            return;
        }
        let radiation = self.dose(host, entity);
        let severity = RadiationScale::scaled_dose_severity(radiation);
        if severity <= BASELINE_RADIATION {
            // `RadiationEntity#update` compares the 0..1 severity against the baseline level,
            // which is Mekanism's own (very small) threshold.
            return;
        }
        let min_severity = MekanismConfig::general()
            .radiation_negative_effects_min_severity
            .get();
        let roll = level.with_random(host, |rng| {
            let chance = min_severity + rng.next_double() * (1.0 - min_severity);
            if severity > chance {
                Some(rng.next_boolean())
            } else {
                None
            }
        });
        let Some(Some(hurt_roll)) = roll else {
            return;
        };
        // `Math.max(1, (float) Math.log1p(radiation))`.
        let strength = (radiation.ln_1p() as f32).max(1.0);
        if hurt_roll {
            // RadiationEntity.update ignores the damage outcome.
            let _ = entity.hurt(host, RADIATION_DAMAGE_TYPE_ID, strength, None, None);
        }
        if let Some(player) = living.player(host) {
            // Exhaustion is independent of whether damage changed health.
            player.add_exhaustion(host, strength);
        }
    }

    /// Releases `magnitude` Sv at `pos`, adding to the source already there
    /// (`RadiationManager#radiate(Level, BlockPos, double)`).
    pub fn radiate_pos(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        magnitude: f64,
    ) {
        if !Self::enabled() {
            return;
        }
        let block_range = configured_block_range();
        self.change_sources(host, level, true, |data| {
            data.radiate(pos, magnitude, block_range);
            true
        });
    }

    /// `RadiationManager#removeRadiationSources`.
    pub fn remove_sources_in_chunk(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        chunk_x: i32,
        chunk_z: i32,
    ) {
        self.change_sources(host, level, false, |data| {
            data.remove_radiation_sources(chunk_x, chunk_z)
        });
    }

    /// `RadiationManager#removeRadiationSource`.
    pub fn remove_source(&self, host: &mut dyn ServerHost, level: LevelRef, pos: BlockPos) {
        self.change_sources(host, level, false, |data| data.remove_radiation_source(pos));
    }

    /// `RadiationManager#clearSources`: clear the source attachment on every open level.
    pub fn clear_sources(&self, host: &mut dyn ServerHost) {
        let mut levels = Vec::new();
        if let Err(e) = host.levels().visit_levels(&mut |level| {
            levels.push(level);
            ControlFlow::Continue(())
        }) {
            log::error!("enumerating levels to clear radiation: {e:?}");
            return;
        }
        let mut changed = false;
        for level in levels {
            changed |= matches!(
                level
                    .remove_attachment(host, &self.level_data)
                    .inspect_err(|e| log::error!("clearing level radiation: {e:?}")),
                Ok(Some(_))
            );
        }
        if changed {
            self.update_players(host, None);
        }
    }
}

impl RadiationManager for RadiationManagerImpl {
    fn is_radiation_enabled(&self) -> bool {
        Self::enabled()
    }

    fn radiation_level_at(&self, host: &dyn Host, level: LevelRef, pos: BlockPos) -> f64 {
        match self.try_radiation_level_at(host, level, pos) {
            Ok(level) => level,
            Err(error) => {
                log::warn!("{error}");
                BASELINE_RADIATION
            }
        }
    }

    fn radiation_level_for_entity(&self, host: &dyn Host, entity: EntityRef) -> f64 {
        self.level_and_max_magnitude_for(host, entity).level
    }

    fn radiation_sources(
        &self,
        host: &dyn Host,
        level: LevelRef,
        chunk_x: i32,
        chunk_z: i32,
    ) -> Vec<Box<dyn RadiationSource>> {
        match self.try_radiation_sources(host, level, chunk_x, chunk_z) {
            Ok(sources) => sources
                .into_iter()
                .map(|source| Box::new(source) as Box<dyn RadiationSource>)
                .collect(),
            Err(error) => {
                log::warn!("{error}");
                Vec::new()
            }
        }
    }

    fn remove_radiation_sources(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        chunk_x: i32,
        chunk_z: i32,
    ) {
        self.remove_sources_in_chunk(host, level, chunk_x, chunk_z);
    }

    fn remove_radiation_source(&self, host: &mut dyn ServerHost, level: LevelRef, pos: BlockPos) {
        self.remove_source(host, level, pos);
    }

    fn radiate_pos(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        magnitude: f64,
    ) {
        RadiationManagerImpl::radiate_pos(self, host, level, pos, magnitude);
    }

    fn radiate_entity(&self, host: &mut dyn ServerHost, entity: LivingRef, magnitude: f64) {
        if !Self::enabled() {
            return;
        }
        let entity_ref = entity.entity();
        if !self.may_be_radiated(host, entity_ref) {
            return;
        }
        if let Some(capability) = radiation_entity(host, entity_ref) {
            let resistance = radiation_resistance(host, entity);
            capability.radiate(host, shielded_dose(magnitude, resistance));
        }
    }

    fn dump_radiation_handler(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        chemical_handler: &dyn ResourceHandler<ChemicalResource>,
        tx: Option<&TransactionContext>,
        clearer: &mut dyn HandlerRadiationClearer,
    ) {
        for tank in 0..chemical_handler.size(host) {
            let Some(chemical) = chemical_handler.resource(host, tank) else {
                continue;
            };
            let raw = chemical_handler.amount(host, tank);
            let Ok(amount) = i64::try_from(raw) else {
                log::error!("tank {tank} amount {raw} exceeds the chemical long range");
                continue;
            };
            if self.dump_radiation_chemical(host, level, pos, &chemical, amount) {
                clearer.clear(host, chemical_handler, tank, tx);
            }
        }
    }

    fn dump_radiation_tanks(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        chemical_tanks: &[&dyn ChemicalTank],
        clear_radioactive: bool,
        tx: Option<&TransactionContext>,
    ) {
        for tank in chemical_tanks {
            let Some(chemical) = tank.resource() else {
                continue;
            };
            let amount = tank.amount_as_long();
            if !self.dump_radiation_chemical(host, level, pos, &chemical, amount) {
                continue;
            }
            if !clear_radioactive {
                continue;
            }
            match tx {
                Some(tx) => {
                    if let Err(e) = tank.set_contents_parts(None, 0, Some((host, tx))) {
                        log::error!("clearing radioactive tank: {e:?}");
                    }
                }
                None => {
                    if let Err(e) = host
                        .transaction(|host, tx| tank.set_contents_parts(None, 0, Some((host, tx))))
                    {
                        log::error!("committing radioactive tank clear: {e:?}");
                    }
                }
            }
        }
    }

    fn dump_radiation_chemical(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: BlockPos,
        chemical: &ChemicalResource,
        amount: i64,
    ) -> bool {
        // Mekanism only releases (and so only reports) radiation while the system is enabled, so
        // a radioactive substance survives in its tank while radiation is off.
        if !Self::enabled() || chemical.is_empty_chemical() || amount <= 0 {
            return false;
        }
        let radioactivity = chemical.radioactivity(host);
        if radioactivity > 0.0 {
            self.radiate_pos(host, level, pos, radioactivity * amount as f64);
            return true;
        }
        false
    }
}

/// The manager behind an `Arc`, as the hooks and capability providers hold it.
pub type SharedRadiationManager = Arc<RadiationManagerImpl>;

#[cfg(test)]
mod tests;
