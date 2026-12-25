// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The radioactive waste barrel (`TileEntityRadioactiveWasteBarrel`): a tank that only takes
//! radioactive chemicals, decays them slowly, pushes what it holds down into the barrel below,
//! and dumps its radioactive contents into the level's radiation service when broken.
//!
//! Rules (`TileEntityRadioactiveWasteBarrel.java:39-164`, `BlockRadioactiveWasteBarrel.java:29-48`,
//! `TileEntityMekanism.java:691-701`):
//!
//! - **decay**: every `radioactiveWasteBarrelProcessTicks` server ticks (20 by default, i.e.
//!   `SharedConstants.TICKS_PER_SECOND`) the barrel loses `radioactiveWasteBarrelDecayAmount` mB
//!   of its chemical (1 by default). A chemical on `mekanism:waste_barrel_decay_blacklist` never
//!   decays, and a barrel only acts once per game tick (`level.game_time > lastProcessTick`), so
//!   a tick accelerator cannot multiply the decay.
//! - **stacking**: the tank is package B2's [`StackedWasteBarrel`], whose insertion overflows into
//!   a barrel directly above; external capability access is restricted to `TOP` and `BOTTOM`.
//! - **the downward push**: while active, it gives the barrel below at most what that barrel can
//!   still take (`below.needed_as_int`), so the chemical cannot be pushed up the stack and back.
//! - **deactivation delay**: `NO_DELAY` (`0`, `TileEntityRadioactiveWasteBarrel.java:54`).
//! - **radiation on break**: `TileEntityMekanism.preRemoveSideEffects` dumps radioactive tank
//!   contents through `RadiationManager::dump_radiation_tanks` when radiation is enabled.
//! - **interactions**: shift-right-click inspects contents (`BlockRadioactiveWasteBarrel`), and
//!   configurator shift-right-click toggles active mode with `minecraft:ui.button.click`.

use std::sync::{Arc, Mutex};

use mekanism_api::capabilities::Configurable;
use mekanism_api::chemical::{self, ChemicalResource, ChemicalTank};
use mekanism_api::lang::MekanismLang;
use mekanism_api::radiation::{RadiationManager, is_radiation_enabled};
use mekanism_api::resource::ResourceContainer;
use mekanism_api::text::{EnumColor, LangEntry, TextArg};
use mekanism_api::{registries, serialization_constants, tags};
use mekanism_config::MekanismConfig;
use mekanism_containers::chemical::{StackedWasteBarrel, WasteBarrelTile};
use mekanism_util::text::text_utils;
use mod_api::{
    BlockPos, BlockUpdateFlags, Compound, DimensionKey, Direction, Host, HostSide,
    InteractionResult, JavaString, LevelRef, PlayerRef, ServerHost, SoundSource, Tag, Text,
    TransactionContext,
};

use crate::part::{StandaloneKind, StandalonePart, lock_tile};

/// Ticks between decays (`general.radioactiveWasteBarrelProcessTicks`, 20 by default:
/// `SharedConstants.TICKS_PER_SECOND`, `GeneralConfig.java:202`).
pub const DEFAULT_PROCESS_TICKS: i32 = 20;
/// mB lost per decay (`general.radioactiveWasteBarrelDecayAmount`, 1 by default).
pub const DEFAULT_DECAY_AMOUNT: i32 = 1;
/// Deactivation delay for a radioactive waste barrel (`delaySupplier = NO_DELAY`,
/// `TileEntityRadioactiveWasteBarrel.java:54`).
pub const DEACTIVATION_DELAY: i32 = 0;
/// Sound played when a configurator toggles the barrel's active state
/// (`SoundEvents.UI_BUTTON_CLICK`, `TileEntityRadioactiveWasteBarrel.java:122`).
pub const TOGGLE_SOUND: &str = "minecraft:ui.button.click";
/// Volume of the toggle click (`0.3F`, `TileEntityRadioactiveWasteBarrel.java:122`).
pub const TOGGLE_SOUND_VOLUME: f32 = 0.3;
/// Pitch of the toggle click (`1.0F`, `TileEntityRadioactiveWasteBarrel.java:122`).
pub const TOGGLE_SOUND_PITCH: f32 = 1.0;

/// Error returned when loading a waste barrel's saved state or contents rejects malformed NBT.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WasteBarrelLoadError {
    /// `progress` was present with a non-int tag or a negative counter.
    InvalidProgress,
    /// `chemical_tanks` (or `components.mekanism:chemicals`) had an invalid container structure.
    InvalidTankTag,
    /// A saved chemical id was not a valid identifier.
    InvalidChemicalId(String),
    /// A saved chemical amount was negative.
    NegativeAmount(i64),
    /// The tank rejected restoring the validated stack.
    ContainerRefused(String),
}

/// The barrel's own saved state (`lastProcessTick` is not saved; `processTicks` is).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WasteBarrelState {
    last_process_tick: i64,
    /// The counter toward the next decay, saved as `SerializationConstants.PROGRESS`.
    pub process_ticks: i32,
}

/// What one server tick of the barrel does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WasteBarrelTick {
    /// The mB of chemical to extract this tick (the decay).
    pub decay: i32,
    /// Whether the counter changed, so the tile is marked dirty (Java saves it every tick it moves).
    pub process_ticks_changed: bool,
    /// Whether this tick ran (`game_time > last_process_tick`), gating the downward push too
    /// (`TileEntityRadioactiveWasteBarrel.java:68-95`).
    pub processed: bool,
}

impl WasteBarrelState {
    /// A barrel that has not acted yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// The tick the barrel last acted on (`lastProcessTick`).
    pub const fn last_process_tick(&self) -> i64 {
        self.last_process_tick
    }

    /// `onUpdateServer`'s decay half (`TileEntityRadioactiveWasteBarrel.java:67-82`).
    ///
    /// `empty` is `chemicalTank.isEmpty()`, `blacklisted` whether the chemical is on
    /// `MekanismAPITags.Chemicals.WASTE_BARREL_DECAY_BLACKLIST`. Answers what to extract this
    /// tick; the caller extracts it in a transaction.
    pub fn tick(&mut self, game_time: i64, empty: bool, blacklisted: bool) -> WasteBarrelTick {
        if game_time <= self.last_process_tick {
            // Anti tick-accelerator protection: once per game tick.
            return WasteBarrelTick::default();
        }
        self.last_process_tick = game_time;
        let general = MekanismConfig::general();
        let decay_amount = general
            .radioactive_waste_barrel_decay_amount
            .get_or_default();
        let process_ticks = general
            .radioactive_waste_barrel_process_ticks
            .get_or_default();
        let mut tick = WasteBarrelTick {
            processed: true,
            ..WasteBarrelTick::default()
        };
        if empty {
            return tick;
        }
        if decay_amount > 0 && !blacklisted {
            let previous = self.process_ticks;
            self.process_ticks += 1;
            tick.process_ticks_changed = self.process_ticks != previous;
            if self.process_ticks >= process_ticks {
                self.process_ticks = 0;
                tick.decay = decay_amount;
            }
        }
        tick
    }

    /// The default decay amount and interval, from the config.
    pub fn config() -> (i32, i32) {
        let general = MekanismConfig::general();
        (
            general
                .radioactive_waste_barrel_decay_amount
                .get_or_default(),
            general
                .radioactive_waste_barrel_process_ticks
                .get_or_default(),
        )
    }

    /// `saveAdditional`: the decay counter under `SerializationConstants.PROGRESS`
    /// (`TileEntityRadioactiveWasteBarrel.java:140`).
    pub fn write(&self, tag: &mut Compound) {
        tag.insert(
            JavaString::from(serialization_constants::PROGRESS),
            Tag::Int(self.process_ticks),
        );
    }

    /// `loadAdditional` (`TileEntityRadioactiveWasteBarrel.java:134`): reads `progress`,
    /// defaulting to `0` if absent.
    pub fn read(&mut self, tag: &Compound) {
        if let Ok(()) = self.try_read(tag) {
            return;
        }
        self.process_ticks = 0;
    }

    /// Fallible `loadAdditional`: validates `progress` before writing so a malformed tag retains
    /// the previous `process_ticks` unchanged.
    pub fn try_read(&mut self, tag: &Compound) -> Result<(), WasteBarrelLoadError> {
        let Some(value) = tag.get(&JavaString::from(serialization_constants::PROGRESS)) else {
            self.process_ticks = 0;
            return Ok(());
        };
        match value {
            Tag::Int(ticks) if *ticks >= 0 => {
                self.process_ticks = *ticks;
                Ok(())
            }
            _ => Err(WasteBarrelLoadError::InvalidProgress),
        }
    }
}

/// Tests whether `chemical` belongs to `MekanismAPITags.Chemicals.WASTE_BARREL_DECAY_BLACKLIST`
/// (`TileEntityRadioactiveWasteBarrel.java:74`).
pub fn is_decay_blacklisted(host: &dyn Host, chemical: &ChemicalResource) -> bool {
    let id = chemical.id().as_str();
    host.registry_entry(registries::keys::CHEMICAL, id)
        .and_then(|entry| {
            host.registry_entry_in_tag(&entry, tags::chemicals::WASTE_BARREL_DECAY_BLACKLIST.id())
        })
        .unwrap_or(false)
}

/// Whether `side` exposes the barrel's chemical capability
/// (`TileEntityRadioactiveWasteBarrel.java:60`: `RelativeSide.TOP, RelativeSide.BOTTOM`).
///
/// The barrel has horizontal facing, so `RelativeSide::Top` is always `Direction::Up` and
/// `RelativeSide::Bottom` is always `Direction::Down`. An unsided (`None`) lookup is permitted
/// as a read-only view.
pub const fn accepts_chemical_side(side: Option<Direction>) -> bool {
    matches!(side, None | Some(Direction::Up | Direction::Down))
}

/// Encodes the barrel's chemical tank into `tag` under `SerializationConstants.CHEMICAL_TANKS`
/// (`ContainerType.CHEMICAL.saveTo`).
pub fn save_tank_nbt(tank: &dyn ResourceContainer<ChemicalResource>, tag: &mut Compound) {
    let stack = tank.as_stack();
    let Some(resource) = stack.resource() else {
        return;
    };
    let entry = Tag::compound([
        (serialization_constants::CONTAINER, Tag::Byte(0)),
        (
            serialization_constants::TYPE,
            Tag::String(JavaString::from(resource.id().as_str())),
        ),
        (serialization_constants::AMOUNT, Tag::Long(stack.amount())),
    ]);
    tag.insert(
        JavaString::from(serialization_constants::CHEMICAL_TANKS),
        Tag::List(vec![entry]),
    );
}

/// Validates and decodes the barrel's chemical tank from `CHEMICAL_TANKS` (chunk save) or
/// `components.mekanism:chemicals` (item placement when radiation is disabled).
///
/// Returns `Err` without mutating `tank` on any malformed entry so prior contents survive a
/// rejected load.
pub fn try_read_tank_nbt(
    tank: &dyn ResourceContainer<ChemicalResource>,
    tag: &Compound,
) -> Result<(), WasteBarrelLoadError> {
    if let Some(raw) = tag.get(&JavaString::from(serialization_constants::CHEMICAL_TANKS)) {
        let parsed = parse_tank_list(raw)?;
        return apply_tank_contents(tank, parsed);
    }
    if let Some(Tag::Compound(components)) =
        tag.get(&JavaString::from(serialization_constants::COMPONENTS))
        && let Some(raw) = components.get(&JavaString::from("mekanism:chemicals"))
    {
        let Tag::Compound(map) = raw else {
            return Err(WasteBarrelLoadError::InvalidTankTag);
        };
        let Some(list) = map.get(&JavaString::from(serialization_constants::CONTAINERS)) else {
            return Err(WasteBarrelLoadError::InvalidTankTag);
        };
        let parsed = parse_tank_list(list)?;
        return apply_tank_contents(tank, parsed);
    }
    Ok(())
}

fn parse_tank_list(raw: &Tag) -> Result<Option<(ChemicalResource, i64)>, WasteBarrelLoadError> {
    let Tag::List(entries) = raw else {
        return Err(WasteBarrelLoadError::InvalidTankTag);
    };
    let Some(first) = entries.first() else {
        return Ok(None);
    };
    let Tag::Compound(slot) = first else {
        return Err(WasteBarrelLoadError::InvalidTankTag);
    };
    if slot.is_empty() {
        return Ok(None);
    }
    let amount = match slot.get(&JavaString::from(serialization_constants::AMOUNT)) {
        Some(Tag::Long(v)) => *v,
        Some(Tag::Int(v)) => i64::from(*v),
        Some(Tag::Short(v)) => i64::from(*v),
        Some(Tag::Byte(v)) => i64::from(*v),
        _ => return Err(WasteBarrelLoadError::InvalidTankTag),
    };
    if amount < 0 {
        return Err(WasteBarrelLoadError::NegativeAmount(amount));
    }
    if amount == 0 {
        return Ok(None);
    }
    let Some(Tag::String(id)) = slot.get(&JavaString::from(serialization_constants::TYPE)) else {
        return Err(WasteBarrelLoadError::InvalidTankTag);
    };
    let id_str = id.to_string_lossy();
    let resource =
        ChemicalResource::parse(&id_str).ok_or(WasteBarrelLoadError::InvalidChemicalId(id_str))?;
    Ok(Some((resource, amount)))
}

fn apply_tank_contents(
    tank: &dyn ResourceContainer<ChemicalResource>,
    parsed: Option<(ChemicalResource, i64)>,
) -> Result<(), WasteBarrelLoadError> {
    match parsed {
        Some((resource, amount)) => tank
            .set_contents_parts(Some(resource), amount, None)
            .map_err(|err| WasteBarrelLoadError::ContainerRefused(err.to_string())),
        None => tank
            .set_contents_parts(None, 0, None)
            .map_err(|err| WasteBarrelLoadError::ContainerRefused(err.to_string())),
    }
}

/// The barrel's fill fraction (`getChemicalScale`, `TileEntityRadioactiveWasteBarrel.java:115`).
///
/// The tank's capacity is variable (it grows with the chemical's radioactivity), so the caller
/// passes the capacity for the barrel's current resource, as Java's `capacityAsLong(resource)`
/// answers.
pub fn chemical_scale(amount: i64, capacity: i64) -> f64 {
    if capacity <= 0 {
        0.0
    } else {
        amount as f64 / capacity as f64
    }
}

/// How much the active barrel gives the barrel below (`onUpdateServer`'s emit half,
/// `TileEntityRadioactiveWasteBarrel.java:87-94`).
///
/// `below_needed` is the tank below's `getNeededAsInt`; `None` there means the whole tank is
/// offered, as Java passes `chemicalTank.amountAsInt()`. A barrel below caps the offer at what it
/// can still take so chemical is not pushed back up the stack.
pub fn to_emit(stored: i32, below_needed: Option<i32>) -> i32 {
    match below_needed {
        Some(needed) => needed.min(stored),
        None => stored,
    }
}

/// Formats the status message sent when a sneaking player right-clicks the waste barrel
/// (`BlockRadioactiveWasteBarrel.useWithoutItem`, `BlockRadioactiveWasteBarrel.java:37-45`).
pub fn inspect_message(host: &dyn Host, tank: &dyn ChemicalTank) -> Text {
    let Some(resource) = tank.resource() else {
        return MekanismLang::NoChemical.translate_colored(EnumColor::Gray);
    };
    let amount = tank.amount_as_long();
    let capacity = tank.capacity_as_long(host, Some(&resource));
    let scale = chemical_scale(amount, capacity);
    let chem_key = chemical::translation_key(Some(resource.id()));
    MekanismLang::StoredMbPercentage.translate_colored_args(
        EnumColor::Orange,
        &[
            TextArg::EnumColor(EnumColor::Orange),
            TextArg::Text(Box::new(Text::translate(chem_key, vec![]))),
            TextArg::EnumColor(EnumColor::Gray),
            TextArg::from(text_utils::format_int(amount)),
            TextArg::Text(Box::new(text_utils::get_percent(scale))),
        ],
    )
}

/// Dumps radioactive chemical stored in `tank` into the level's radiation service when a waste
/// barrel is broken (`TileEntityMekanism.preRemoveSideEffects`, `TileEntityMekanism.java:696-700`).
///
/// Returns `true` when radiation is enabled and a non-empty tank was forwarded to `manager`.
pub fn dump_radiation_on_break(
    host: &mut dyn ServerHost,
    manager: &dyn RadiationManager,
    level: LevelRef,
    pos: BlockPos,
    tank: &dyn ChemicalTank,
    clear_radioactive: bool,
    tx: Option<&TransactionContext>,
) -> bool {
    if !is_radiation_enabled() || tank.is_empty() {
        return false;
    }
    manager.dump_radiation_tanks(host, level, pos, &[tank], clear_radioactive, tx);
    true
}

/// A radioactive waste barrel break observed during `BlockEntityPart::pre_remove_side_effects`
/// (which lends `&mut dyn LevelRandomHost`, not `&mut dyn ServerHost`), queued for immediate
/// flush to [`RadiationManager::dump_radiation_chemical`] on the next `&mut dyn ServerHost` hook.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingRadiationDump {
    pub dimension: DimensionKey,
    pub pos: BlockPos,
    pub chemical: ChemicalResource,
    pub amount: i64,
}

static PENDING_RADIATION_DUMPS: Mutex<Vec<PendingRadiationDump>> = Mutex::new(Vec::new());

/// Records a broken waste barrel's radioactive contents for flushing to [`RadiationManager`].
pub fn enqueue_pending_radiation_dump(dump: PendingRadiationDump) {
    if dump.amount <= 0 || !is_radiation_enabled() {
        return;
    }
    PENDING_RADIATION_DUMPS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .push(dump);
}

/// Flushes every queued waste-barrel break dump to `manager` via `&mut dyn ServerHost`, returning
/// the number of radioactive dumps emitted.
pub fn flush_pending_radiation_dumps(
    host: &mut dyn ServerHost,
    manager: &dyn RadiationManager,
) -> usize {
    let queued = std::mem::take(
        &mut *PENDING_RADIATION_DUMPS
            .lock()
            .unwrap_or_else(|p| p.into_inner()),
    );
    let mut emitted = 0;
    for dump in queued {
        if !is_radiation_enabled() {
            continue;
        }
        let Some(dimension_id) = dump.dimension.id(host as &dyn Host).map(str::to_owned) else {
            log::warn!(
                "mekanism-standalone: cannot dump waste barrel radiation at {:?}: unknown dimension {:?}",
                dump.pos,
                dump.dimension
            );
            continue;
        };
        let Some(level) = host.level(&dimension_id) else {
            log::warn!(
                "mekanism-standalone: cannot dump waste barrel radiation at {:?}: dimension '{}' not open",
                dump.pos,
                dimension_id
            );
            continue;
        };
        if manager.dump_radiation_chemical(host, level, dump.pos, &dump.chemical, dump.amount) {
            emitted += 1;
        }
    }
    emitted
}

/// Clears any pending radiation dumps (for server shutdown / test isolation).
pub fn clear_pending_radiation_dumps() {
    PENDING_RADIATION_DUMPS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clear();
}

/// The lookup a barrel uses for the tank above it (`WorldUtils.getTileEntity` on `pos.above()`).
pub type BarrelAboveLookup =
    dyn Fn(&mut dyn ServerHost) -> Option<Arc<dyn ChemicalTank>> + Send + Sync;

/// The barrel's tank contract for package B2's [`StackedWasteBarrel`] (`WasteBarrelTile`).
pub struct WasteBarrelTileState {
    above: Box<BarrelAboveLookup>,
}

impl WasteBarrelTileState {
    /// A barrel whose `above` answers the tank directly above it (`pos.above()`).
    pub fn new(
        above: impl Fn(&mut dyn ServerHost) -> Option<Arc<dyn ChemicalTank>> + Send + Sync + 'static,
    ) -> Self {
        Self {
            above: Box::new(above),
        }
    }

    /// A barrel with nothing above it.
    pub fn isolated() -> Self {
        Self::new(|_| None)
    }

    /// Creates the barrel's chemical tank (`StackedWasteBarrel.create`).
    pub fn tank(self: &Arc<Self>) -> StackedWasteBarrel {
        let tile: Arc<dyn WasteBarrelTile> = self.clone();
        StackedWasteBarrel::create(tile, None)
    }
}

impl WasteBarrelTile for WasteBarrelTileState {
    fn tank_above(&self, host: &mut dyn ServerHost) -> Option<Arc<dyn ChemicalTank>> {
        (self.above)(host)
    }
}

/// Block Part for `mekanism:radioactive_waste_barrel` (`BlockRadioactiveWasteBarrel.useWithoutItem`,
/// `BlockRadioactiveWasteBarrel.java:29-48`): shift-right-click prints stored chemical and fill
/// percentage to the player.
#[derive(Clone, Debug)]
pub struct WasteBarrelBlockPart(pub StandalonePart);

#[mod_api::sunrise_part]
impl mod_api::BlockPart for WasteBarrelBlockPart {
    fn use_without_item(
        &self,
        host: HostSide<'_>,
        event: &mut mod_api::UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        if !event.click.sneaking {
            return Some(InteractionResult::Pass);
        }
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let Some(player) = host.player(event.click.player) else {
            return Some(InteractionResult::Pass);
        };
        let Some(level) = player.level(host) else {
            return Some(InteractionResult::Pass);
        };
        let Some(entity) = host.block_entity(level, event.click.pos) else {
            return Some(InteractionResult::Pass);
        };
        let Some(handle) = self.0.value(host as &dyn Host, entity) else {
            return Some(InteractionResult::Pass);
        };
        let tank = {
            let guard = lock_tile(&handle);
            if guard.kind() != StandaloneKind::WasteBarrel {
                return Some(InteractionResult::Pass);
            }
            guard.waste().cloned()
        };
        let Some(tank) = tank else {
            return Some(InteractionResult::Pass);
        };
        let message = inspect_message(host as &dyn Host, tank.as_ref());
        if let Err(error) = player.tell(host, message) {
            log::warn!(
                "mekanism-standalone: sending waste barrel inspect message failed: {error:?}"
            );
        }
        Some(InteractionResult::Success)
    }
}

/// `IConfigurable` capability for `mekanism:radioactive_waste_barrel`
/// (`TileEntityRadioactiveWasteBarrel.onSneakRightClick` / `onRightClick`,
/// `TileEntityRadioactiveWasteBarrel.java:120-129`).
#[derive(Clone, Debug)]
pub struct WasteBarrelConfigurable {
    part: StandalonePart,
    pos: [i32; 3],
}

impl WasteBarrelConfigurable {
    /// Builds the configurator capability for the barrel at `pos`.
    pub const fn new(part: StandalonePart, pos: [i32; 3]) -> Self {
        Self { part, pos }
    }
}

impl Configurable for WasteBarrelConfigurable {
    fn on_sneak_right_click(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        _player: PlayerRef,
    ) -> InteractionResult {
        let Some(entity) = host.block_entity(level, self.pos) else {
            return InteractionResult::Pass;
        };
        let Some(handle) = self.part.value(host as &dyn Host, entity) else {
            return InteractionResult::Pass;
        };
        let next_active = {
            let mut tile = lock_tile(&handle);
            if tile.kind() != StandaloneKind::WasteBarrel {
                return InteractionResult::Pass;
            }
            tile.toggle_waste_barrel_active()
        };
        if let Err(error) = level.set_block_property(
            host,
            self.pos,
            "active",
            if next_active { "true" } else { "false" },
            BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
        ) {
            log::error!(
                "Updating radioactive waste barrel active={next_active} at {:?}: {error:?}",
                self.pos
            );
        }
        let at = [
            f64::from(self.pos[0]),
            f64::from(self.pos[1]),
            f64::from(self.pos[2]),
        ];
        // `play_sound` returns whether a sound was queued; false on a silent/unopened level is non-fatal.
        let _queued = level.play_sound(
            host,
            TOGGLE_SOUND,
            at,
            SoundSource::Blocks,
            TOGGLE_SOUND_VOLUME,
            TOGGLE_SOUND_PITCH,
            None,
        );
        InteractionResult::SuccessServer
    }

    fn on_right_click(
        &self,
        _host: &mut dyn ServerHost,
        _level: LevelRef,
        _player: PlayerRef,
    ) -> InteractionResult {
        InteractionResult::Pass
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    use mekanism_api::chemical::{BasicChemicalTank, ids as chem_ids};
    use mekanism_api::radiation::{HandlerRadiationClearer, RadiationSource};
    use mod_api::__private::game::BackendMutRefOf;
    use mod_api::testing::{FakeHost, FakeJournal};
    use mod_api::{
        Backend, BackendMut, BackendMutRef, BackendRef, BlockPos, Identifier, LevelRef,
        RegistryEntry, ServerHost, TransactionScopeError,
    };

    /// Recording `RadiationManager` test double capturing every dumped radioactive chemical.
    #[derive(Default)]
    struct RecordingRadiation {
        dumps: Mutex<Vec<(LevelRef, BlockPos, ChemicalResource, i64)>>,
    }

    impl RadiationManager for RecordingRadiation {
        fn radiation_level_at(&self, _: &dyn Host, _: LevelRef, _: BlockPos) -> f64 {
            mekanism_api::radiation::BASELINE_RADIATION
        }
        fn radiation_sources(
            &self,
            _: &dyn Host,
            _: LevelRef,
            _: i32,
            _: i32,
        ) -> Vec<Box<dyn RadiationSource>> {
            Vec::new()
        }
        fn remove_radiation_sources(&self, _: &mut dyn ServerHost, _: LevelRef, _: i32, _: i32) {}
        fn remove_radiation_source(&self, _: &mut dyn ServerHost, _: LevelRef, _: BlockPos) {}
        fn radiate_pos(&self, _: &mut dyn ServerHost, _: LevelRef, _: BlockPos, _: f64) {}
        fn radiate_entity(&self, _: &mut dyn ServerHost, _: mod_api::LivingRef, _: f64) {}
        fn dump_radiation_handler(
            &self,
            _: &mut dyn ServerHost,
            _: LevelRef,
            _: BlockPos,
            _: &dyn mod_api::ResourceHandler<ChemicalResource>,
            _: Option<&TransactionContext>,
            _: &mut dyn HandlerRadiationClearer,
        ) {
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
                if self.dump_radiation_chemical(host, level, pos, &chemical, amount)
                    && clear_radioactive
                {
                    if let Some(tx) = tx {
                        tank.set_contents_parts(None, 0, Some((host, tx)))
                            .expect("clear tank in tx");
                    } else {
                        tank.set_contents_parts(None, 0, None).expect("clear tank");
                    }
                }
            }
        }
        fn dump_radiation_chemical(
            &self,
            _: &mut dyn ServerHost,
            level: LevelRef,
            pos: BlockPos,
            chemical: &ChemicalResource,
            amount: i64,
        ) -> bool {
            self.dumps
                .lock()
                .unwrap()
                .push((level, pos, chemical.clone(), amount));
            true
        }
    }

    /// Minimal `ServerHost` wrapper over `FakeHost` supplying chemical tag membership for
    /// `WASTE_BARREL_DECAY_BLACKLIST`.
    struct TagTestHost {
        fake: FakeHost,
        blacklisted_chemicals: HashSet<String>,
    }

    impl TagTestHost {
        fn new() -> Self {
            Self {
                fake: FakeHost::new(),
                blacklisted_chemicals: HashSet::new(),
            }
        }
    }

    impl Host for TagTestHost {
        fn is_client_side(&self) -> bool {
            false
        }
        fn backend(&self) -> Option<BackendRef<'_>> {
            Some(mod_api::__private::backend_ref(self))
        }
    }
    impl Backend for TagTestHost {}
    impl BackendMut for TagTestHost {}
    mod_api::impl_host_areas!(TagTestHost, except(keys));
    mod_api::impl_backend_areas!(TagTestHost, except());
    mod_api::impl_server_host_areas!(TagTestHost, except());
    mod_api::impl_backend_mut_areas!(TagTestHost, except());

    impl mod_api::prelude::KeysHost for TagTestHost {
        fn registry_entry(&self, registry: &str, id: &str) -> Option<RegistryEntry> {
            (registry == registries::keys::CHEMICAL).then(|| {
                RegistryEntry::new(
                    Identifier::parse(registry).unwrap(),
                    Identifier::parse(id).unwrap(),
                )
            })
        }
        fn registry_entry_in_tag(&self, entry: &RegistryEntry, tag: &str) -> Option<bool> {
            if entry.registry.as_str() == registries::keys::CHEMICAL
                && tag == tags::chemicals::WASTE_BARREL_DECAY_BLACKLIST.id()
            {
                Some(self.blacklisted_chemicals.contains(entry.id.as_str()))
            } else {
                Some(false)
            }
        }
    }
    impl ServerHost for TagTestHost {
        fn backend_mut(&mut self) -> Option<BackendMutRef<'_>> {
            Some(BackendMutRef::of(self))
        }
        fn with_current_transaction_scope(
            &mut self,
            callback: &mut dyn for<'loan> FnMut(
                &'loan mut dyn ServerHost,
                &'loan TransactionContext,
            ),
        ) -> Result<(), mod_api::TransactionUnavailable> {
            FakeJournal::with_current_scope(self, |h| &h.fake.journal, callback)
        }
        fn with_transaction_scope(
            &mut self,
            callback: &mut dyn for<'loan> FnMut(
                &'loan mut dyn ServerHost,
                &'loan TransactionContext,
            ) -> bool,
        ) -> Result<bool, TransactionScopeError> {
            FakeJournal::with_scope(
                self,
                |h| &mut h.fake.journal,
                |h| {
                    (
                        h.fake.players.clone(),
                        h.fake.level.clone(),
                        h.fake.menus.clone(),
                        h.fake.payloads.clone(),
                        h.fake.attachments.clone(),
                        h.fake.level_attachments.clone(),
                    )
                },
                |h, (players, level, menus, payloads, attachments, level_attachments)| {
                    h.fake.players = players;
                    h.fake.level = level;
                    h.fake.payloads = payloads;
                    h.fake.menus = menus;
                    h.fake.attachments.replace_contents(attachments);
                    h.fake.level_attachments = level_attachments;
                },
                callback,
            )
        }
        fn transaction_matches(&self, tx: Option<&TransactionContext>) -> bool {
            self.fake.transaction_matches(tx)
        }
        fn enlist_snapshot_journal(
            &mut self,
            tx: &TransactionContext,
            id: mod_api::__private::SnapshotJournalId,
            capture: &mut dyn FnMut() -> mod_api::__private::SnapshotEntry,
        ) -> Result<(), mod_api::InvalidTransactionContext> {
            self.fake.enlist_snapshot_journal(tx, id, capture)
        }
    }

    #[test]
    fn the_config_defaults_are_mekanisms() {
        let (decay, process_ticks) = WasteBarrelState::config();
        assert_eq!(decay, DEFAULT_DECAY_AMOUNT);
        assert_eq!(process_ticks, DEFAULT_PROCESS_TICKS);
        assert_eq!(DEACTIVATION_DELAY, 0);
    }

    #[test]
    fn the_barrel_decays_once_a_second() {
        let mut state = WasteBarrelState::new();
        for tick in 1..DEFAULT_PROCESS_TICKS as i64 {
            assert_eq!(state.tick(tick, false, false).decay, 0, "tick {tick}");
        }
        assert_eq!(
            state.tick(DEFAULT_PROCESS_TICKS as i64, false, false).decay,
            DEFAULT_DECAY_AMOUNT
        );
        assert_eq!(state.process_ticks, 0);
        // Same game tick is ignored (anti tick-accelerator).
        let before = state.process_ticks;
        let dup = state.tick(DEFAULT_PROCESS_TICKS as i64, false, false);
        assert_eq!(dup, WasteBarrelTick::default());
        assert!(!dup.processed);
        assert_eq!(state.process_ticks, before);
    }

    #[test]
    fn an_empty_barrel_does_not_count() {
        let mut state = WasteBarrelState::new();
        for tick in 1..=250 {
            let res = state.tick(tick, true, false);
            assert!(!res.process_ticks_changed);
            assert!(res.processed);
        }
        assert_eq!(state.process_ticks, 0);
    }

    #[test]
    fn a_blacklisted_chemical_never_decays_and_host_tag_check_honors_blacklist() {
        let mut host = TagTestHost::new();
        let waste = ChemicalResource::parse(chem_ids::NUCLEAR_WASTE).unwrap();
        let plutonium = ChemicalResource::parse(chem_ids::PLUTONIUM).unwrap();
        host.blacklisted_chemicals
            .insert(chem_ids::PLUTONIUM.to_owned());

        assert!(!is_decay_blacklisted(&host, &waste));
        assert!(is_decay_blacklisted(&host, &plutonium));

        let mut state = WasteBarrelState::new();
        for tick in 1..=250 {
            let result = state.tick(tick, false, is_decay_blacklisted(&host, &plutonium));
            assert_eq!(result.decay, 0);
            assert!(!result.process_ticks_changed);
        }
        assert_eq!(state.process_ticks, 0);
    }

    #[test]
    fn the_scale_is_the_fill_fraction_and_the_push_is_capped_below() {
        assert_eq!(chemical_scale(500, 1_000), 0.5);
        assert_eq!(chemical_scale(0, 1_000), 0.0);
        assert_eq!(chemical_scale(5, 0), 0.0);
        assert_eq!(to_emit(1_000, None), 1_000);
        assert_eq!(to_emit(1_000, Some(150)), 150);
        assert_eq!(to_emit(40, Some(150)), 40);
        assert!(accepts_chemical_side(Some(Direction::Up)));
        assert!(accepts_chemical_side(Some(Direction::Down)));
        assert!(accepts_chemical_side(None));
        assert!(!accepts_chemical_side(Some(Direction::North)));
        assert!(!accepts_chemical_side(Some(Direction::East)));
    }

    #[test]
    fn the_decay_counter_and_contents_save_load_and_retain_on_rejected_load() {
        let mut state = WasteBarrelState::new();
        for tick in 1..=7 {
            state.tick(tick, false, false);
        }
        let tank = BasicChemicalTank::create_all_valid(512_000, None).unwrap();
        let waste = ChemicalResource::parse(chem_ids::NUCLEAR_WASTE).unwrap();
        tank.set_contents_parts(Some(waste.clone()), 42_000, None)
            .unwrap();

        let mut tag = Compound::new();
        state.write(&mut tag);
        save_tank_nbt(&tank, &mut tag);

        let mut read = WasteBarrelState::new();
        read.try_read(&tag).expect("valid progress");
        assert_eq!(read.process_ticks, 7);

        let restored = BasicChemicalTank::create_all_valid(512_000, None).unwrap();
        try_read_tank_nbt(&restored, &tag).expect("valid tank");
        assert_eq!(restored.resource(), Some(waste.clone()));
        assert_eq!(restored.amount_as_long(), 42_000);

        // Malformed progress or negative tank amount rejects without overwriting prior state.
        let mut bad_progress = Compound::new();
        bad_progress.insert(
            JavaString::from(serialization_constants::PROGRESS),
            Tag::Int(-3),
        );
        assert_eq!(
            read.try_read(&bad_progress),
            Err(WasteBarrelLoadError::InvalidProgress)
        );
        assert_eq!(read.process_ticks, 7, "prior progress retained");

        let mut bad_tank = Compound::new();
        bad_tank.insert(
            JavaString::from(serialization_constants::CHEMICAL_TANKS),
            Tag::List(vec![Tag::compound([
                (
                    serialization_constants::TYPE,
                    Tag::String(JavaString::from(chem_ids::NUCLEAR_WASTE)),
                ),
                (serialization_constants::AMOUNT, Tag::Long(-10)),
            ])]),
        );
        assert_eq!(
            try_read_tank_nbt(&restored, &bad_tank),
            Err(WasteBarrelLoadError::NegativeAmount(-10))
        );
        assert_eq!(restored.resource(), Some(waste));
        assert_eq!(restored.amount_as_long(), 42_000, "prior tank retained");
    }

    #[test]
    fn breaking_a_filled_waste_barrel_dumps_radiation_through_the_service() {
        let mut host = FakeHost::new();
        let level = host.level.level();
        let pos = BlockPos::new(10, 64, -5);
        let tank = BasicChemicalTank::create_all_valid(512_000, None).unwrap();
        let waste = ChemicalResource::parse(chem_ids::NUCLEAR_WASTE).unwrap();
        tank.set_contents_parts(Some(waste.clone()), 1_200, None)
            .unwrap();

        let rad = RecordingRadiation::default();
        assert!(dump_radiation_on_break(
            &mut host, &rad, level, pos, &tank, false, None
        ));
        let dumps = rad.dumps.lock().unwrap();
        assert_eq!(dumps.len(), 1);
        assert_eq!(dumps[0], (level, pos, waste.clone(), 1_200));
        drop(dumps);

        // Pending queue flush also emits through the radiation service.
        clear_pending_radiation_dumps();
        enqueue_pending_radiation_dump(PendingRadiationDump {
            dimension: DimensionKey::OVERWORLD,
            pos,
            chemical: waste.clone(),
            amount: 350,
        });
        assert_eq!(flush_pending_radiation_dumps(&mut host, &rad), 1);
        assert_eq!(rad.dumps.lock().unwrap().len(), 2);
        assert_eq!(rad.dumps.lock().unwrap()[1].3, 350);
    }

    #[test]
    fn inspect_message_reports_empty_or_stored_amount_and_percent() {
        let host = FakeHost::new();
        let tank = BasicChemicalTank::create_all_valid(1_000, None).unwrap();
        let empty = inspect_message(&host, &tank);
        assert!(format!("{empty:?}").contains("tooltip.mekanism.no_chemical"));

        let waste = ChemicalResource::parse(chem_ids::NUCLEAR_WASTE).unwrap();
        tank.set_contents_parts(Some(waste), 250, None).unwrap();
        let filled = inspect_message(&host, &tank);
        let debug = format!("{filled:?}");
        assert!(debug.contains("tooltip.mekanism.stored_mb_percentage"));
        assert!(debug.contains("250"));
    }
}
