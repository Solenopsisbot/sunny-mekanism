// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The block entity part E17's standalone tiles were waiting for (`docs/gaps/port-w4.md` row 13).
//!
//! [`crate`] writes each tile as *functions a part calls*: the tick, the saved scalars and the
//! containment rules take their world reads as parameters. This module is that part: it owns one
//! [`StandaloneTile`] per block entity of its type, keeps it in the block entity's attachment map
//! (package C3's `BlockEntityPartState`), and calls the tile's own functions from the moments the
//! game gives a block entity part:
//!
//! | Java | Here |
//! |---|---|
//! | `TileEntity*`'s constructor | [`StandalonePart::block_entity_on_load`] over [`StandaloneTile::new`] |
//! | `TileEntityMekanism.tickServer` | [`StandalonePart::block_entity_tick`] through `mekanism_tile::tick::run` |
//! | `TileEntityMekanism.saveAdditional` | [`StandalonePart::block_entity_save_additional`] |
//! | `Capabilities.ENERGY`/`CHEMICAL`/`FLUID` on the tile | [`EnergyCubeHandler`], [`TankHandler`] |
//!
//! # What is a value and what is a seam
//!
//! The tile's own scalars are this crate's `*State` values. The **containers** are package B1's
//! `EnergyCubeEnergyContainer` and package B2's `ChemicalTankChemicalTank`,
//! `FluidTankFluidTank` and `StackedWasteBarrel` over the tile seams those packages left open
//! (`EnergyCubeTile`, `ChemicalTankTile`, `FluidTankTile`, `WasteBarrelTile`, all implemented by
//! this crate), so no container is rebuilt here. A container is created once, when the block
//! entity loads, and shared by every read of it: a capability lookup hands out a handler over the
//! very container the tick fills.
//!
//! # What the part leaves to someone else
//!
//! `docs/gaps/port-w19.md` and `docs/gaps/port-p65.md` carry the rows. In short: a menu (the GUI
//! half of every one of these tiles) waits on `docs/gaps/port-w4.md` row 1, the laser's world
//! calls (its clip, hurt and break) belong to P79, and the security desk's edits wait on the
//! menu's packets. Chargepad entity charging, industrial alarm live redstone sync, waste barrel
//! decay/blacklist/radiation/downward-cap, and cardboard box state/update-tag are wired here.

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use mekanism_api::AutomationType;
use mekanism_api::chemical::{ChemicalResource, ChemicalTank};
use mekanism_api::energy::{EnergyContainer, EnergyTransferError};
use mekanism_api::fluid::FluidTank;
use mekanism_api::radiation::is_radiation_enabled;
use mekanism_api::resource::{ResourceContainer, TransferError};
use mekanism_api::tier::BaseTier;
use mekanism_blocks::AttributeSet;
use mekanism_blocks::attribute::types::AttributeStateActive;
use mekanism_blocks::content::blocktype::BlockType;
use mekanism_capabilities::CHEMICALS;
use mekanism_capabilities::FLUIDS;
use mekanism_capabilities::energy::EnergyCubeEnergyContainer;
use mekanism_capabilities::proxy::ProxyEnergyHandler;
use mekanism_containers::chemical::{ChemicalTankChemicalTank, StackedWasteBarrel};
use mekanism_containers::fluid::FluidTankFluidTank;
use mekanism_tile::active::ActiveUpdate;
use mekanism_tile::component::security::PlacedSecurity;
use mekanism_tile::facts::TileFacts;
use mekanism_tile::state::SharedState;
use mekanism_tile::tick::TileTick;
use mod_api::{
    AttachmentKey, BlockEntityLoadAdditionalEvent, BlockEntityOnLoadEvent, BlockEntityPartState,
    BlockEntitySaveAdditionalEvent, BlockEntitySideScope, BlockEntityTickEvent,
    BlockEntityUpdateTagEvent, BlockState, Compound, Direction, Host, HostTransaction,
    ItemResource, JavaString, LevelHost, LevelRandomHost, LevelRef, LevelWriteError, Overanswered,
    PreRemoveSideEffectsEvent, ServerHost, Tag, TransactionContext, TransactionError,
};

use crate::bin::BinTile;
use crate::cardboard_box::{CardboardBoxState, CardboardLoadError};
use crate::chargepad::{self, ChargepadEnergyContainer, ChargepadLoadError};
use crate::chemical_tank::{
    self, ChemicalTankTileState, GasMode, dump_tick, dumping_amount, read_dump_mode, should_dump,
    write_dump_mode,
};
use crate::energy_cube::{
    self, EnergyCubeTileState, energy_scale, redstone_level, scale_has_changed,
};
use crate::fluid_tank::{
    self, FluidTankState, FluidTankTileState, ValveJournal, fluid_scale, shared_valve,
    to_emit as fluid_to_emit,
};
use crate::industrial_alarm::{self, AlarmLoadError, AlarmState};
use crate::laser::amplifier::AmplifierState;
use crate::laser::tractor_beam::TractorBeamState;
use crate::laser::{Digging, LaserSettings, energy_scale as beam_scale};
use crate::personal_storage::{ChestLid, PersonalStorageKind};
use crate::security_desk::SecurityDesk;
use crate::tier::{BinTier, StorageTier};
use crate::waste_barrel::{
    self, PendingRadiationDump, WasteBarrelLoadError, WasteBarrelState, WasteBarrelTileState,
    to_emit as barrel_to_emit,
};

/// The attachment a standalone tile's live value is kept under. One key serves every kind: the
/// value names its own kind, and two kinds never share a block entity type.
pub const STANDALONE_STATE_ATTACHMENT: &str = "mekanism:standalone";

/// The saved compound's key for a block entity's component patch (`sunrise-sim`'s
/// `block_entity_item`), which the loot table's `copy_components` and placement merge read.
const COMPONENTS: &str = "components";

/// The energy cube's `mekanism:energy` component (`ContainerType.ENERGY`).
const ENERGY_COMPONENT: &str = "mekanism:energy";

/// A chemical tank's `mekanism:chemicals` component (`ContainerType.CHEMICAL`).
const CHEMICALS_COMPONENT: &str = "mekanism:chemicals";

/// A fluid tank's `mekanism:fluids` component (`ContainerType.FLUID`).
const FLUIDS_COMPONENT: &str = "mekanism:fluids";

/// Which standalone tile a block entity is (`MekanismBlocks`' E17 rows).
///
/// The tiered families (bin, energy cube, chemical and fluid tank) have one block entity type per
/// tier, so the kind is the family and the tier comes with the block id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StandaloneKind {
    /// `TileEntityBin`.
    Bin,
    /// `TileEntityEnergyCube`.
    EnergyCube,
    /// `TileEntityChemicalTank`.
    ChemicalTank,
    /// `TileEntityFluidTank`.
    FluidTank,
    /// `TileEntityRadioactiveWasteBarrel`.
    WasteBarrel,
    /// `TileEntityChargepad`.
    Chargepad,
    /// `TileEntityIndustrialAlarm`.
    IndustrialAlarm,
    /// `TileEntitySecurityDesk`.
    SecurityDesk,
    /// `TileEntityModificationStation`.
    ModificationStation,
    /// `TileEntityPersonalBarrel`.
    PersonalBarrel,
    /// `TileEntityPersonalChest`.
    PersonalChest,
    /// `TileEntityCardboardBox`.
    CardboardBox,
    /// `TileEntityLaser`.
    Laser,
    /// `TileEntityLaserAmplifier`.
    LaserAmplifier,
    /// `TileEntityLaserTractorBeam`.
    LaserTractorBeam,
}

/// The tiers' lower names in the block ids (`registerTieredBlock`'s prefix).
const TIERS: [(&str, BaseTier); 5] = [
    ("basic", BaseTier::Basic),
    ("advanced", BaseTier::Advanced),
    ("elite", BaseTier::Elite),
    ("ultimate", BaseTier::Ultimate),
    ("creative", BaseTier::Creative),
];

/// The tier families: the block id suffix and the kind it declares.
const TIERED_KINDS: [(&str, StandaloneKind); 4] = [
    ("bin", StandaloneKind::Bin),
    ("energy_cube", StandaloneKind::EnergyCube),
    ("chemical_tank", StandaloneKind::ChemicalTank),
    ("fluid_tank", StandaloneKind::FluidTank),
];

/// The untiered kinds: the block id suffix and the kind it declares.
const SINGLE_KINDS: [(&str, StandaloneKind); 9] = [
    ("radioactive_waste_barrel", StandaloneKind::WasteBarrel),
    ("chargepad", StandaloneKind::Chargepad),
    ("industrial_alarm", StandaloneKind::IndustrialAlarm),
    ("security_desk", StandaloneKind::SecurityDesk),
    ("modification_station", StandaloneKind::ModificationStation),
    ("personal_barrel", StandaloneKind::PersonalBarrel),
    ("personal_chest", StandaloneKind::PersonalChest),
    ("cardboard_box", StandaloneKind::CardboardBox),
    ("laser", StandaloneKind::Laser),
];

/// The two laser relatives, which are not `mekanism:<name>` of the kind alone.
const LASER_KINDS: [(&str, StandaloneKind); 2] = [
    ("laser_amplifier", StandaloneKind::LaserAmplifier),
    ("laser_tractor_beam", StandaloneKind::LaserTractorBeam),
];

/// The kind a block id declares, or `None` for a block this part does not run.
pub fn kind_of(block_id: &str) -> Option<(StandaloneKind, BaseTier)> {
    let path = block_id.strip_prefix("mekanism:")?;
    for (suffix, kind) in TIERED_KINDS {
        for (tier_name, tier) in TIERS {
            if path == format!("{tier_name}_{suffix}") {
                return Some((kind, tier));
            }
        }
    }
    for (suffix, kind) in LASER_KINDS {
        if path == suffix {
            return Some((kind, BaseTier::Basic));
        }
    }
    for (suffix, kind) in SINGLE_KINDS {
        if path == suffix {
            return Some((kind, BaseTier::Basic));
        }
    }
    None
}

/// Error returned when [`StandaloneTile::try_load`] rejects malformed saved NBT without
/// overwriting the tile's prior live state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StandaloneLoadError {
    /// Chargepad energy component failed validation.
    Chargepad(ChargepadLoadError),
    /// Industrial alarm saved state failed validation.
    IndustrialAlarm(AlarmLoadError),
    /// Radioactive waste barrel saved progress or tank contents failed validation.
    WasteBarrel(WasteBarrelLoadError),
    /// Cardboard box saved `mekanism:block_data` component failed validation.
    CardboardBox(CardboardLoadError),
}

/// Lookup closure returning the [`StackedWasteBarrel`] tank directly below a waste barrel
/// (`TileEntityRadioactiveWasteBarrel.belowTankCache`).
type WasteBarrelBelowLookup =
    Arc<dyn Fn(&mut dyn ServerHost) -> Option<Arc<dyn ChemicalTank>> + Send + Sync>;

/// One standalone tile's live value, as its block entity part sees it.
///
/// One struct for every kind, with the fields each family uses. The kind names which of them are
/// live: a bin has `bin`, an energy cube `energy` and a chemical tank `chemical`, and the rest
/// stay `None`, so the part needs no downcast and every field is still one plain value.
pub struct StandaloneTile {
    kind: StandaloneKind,
    tier: BaseTier,
    facts: TileFacts,
    attributes: &'static AttributeSet,
    state: SharedState,
    game_time: Arc<AtomicI64>,
    owner: Option<SecurityDesk>,
    bin: Option<BinTile>,
    energy: Option<Arc<EnergyCubeEnergyContainer>>,
    chargepad: Option<Arc<ChargepadEnergyContainer>>,
    chemical: Option<Arc<ChemicalTankChemicalTank>>,
    dump_mode: GasMode,
    fluid: Option<Arc<FluidTankFluidTank>>,
    fluid_state: FluidTankState,
    valve: Arc<Mutex<ValveJournal>>,
    waste: Option<Arc<StackedWasteBarrel>>,
    waste_below: Option<WasteBarrelBelowLookup>,
    waste_state: WasteBarrelState,
    alarm: AlarmState,
    cardboard: CardboardBoxState,
    lid: ChestLid,
    amplifier: AmplifierState,
    tractor: TractorBeamState,
    digging: Digging,
    /// The scale last sent to the client (`prevScale`).
    scale: f32,
    /// A client packet is owed (`needsPacket`).
    needs_packet: bool,
}

/// The value a block entity keeps: one per entity, shared with the capability handlers.
pub type StandaloneHandle = Arc<Mutex<StandaloneTile>>;

/// The empty state a block entity holds before it loads, so a read before
/// `block_entity_on_load` answers a value instead of refusing.
pub fn no_tile() -> StandaloneHandle {
    Arc::new(Mutex::new(StandaloneTile::empty()))
}

/// A locked value, with a poisoned lock read as the value it last wrote.
pub fn lock_tile(value: &Mutex<StandaloneTile>) -> MutexGuard<'_, StandaloneTile> {
    value.lock().unwrap_or_else(|poison| poison.into_inner())
}

impl StandaloneTile {
    /// A tile that does nothing, for [`no_tile`].
    fn empty() -> Self {
        static EMPTY: std::sync::LazyLock<AttributeSet> =
            std::sync::LazyLock::new(AttributeSet::new);
        Self::with_parts(
            StandaloneKind::CardboardBox,
            BaseTier::Basic,
            TileFacts::default(),
            &EMPTY,
        )
    }

    fn with_parts(
        kind: StandaloneKind,
        tier: BaseTier,
        facts: TileFacts,
        attributes: &'static AttributeSet,
    ) -> Self {
        Self {
            kind,
            tier,
            facts,
            attributes,
            state: SharedState::empty(),
            game_time: Arc::new(AtomicI64::new(0)),
            owner: None,
            bin: None,
            energy: None,
            chargepad: None,
            chemical: None,
            dump_mode: GasMode::Idle,
            fluid: None,
            fluid_state: FluidTankState::new(),
            valve: shared_valve(),
            waste: None,
            waste_below: None,
            waste_state: WasteBarrelState::new(),
            alarm: AlarmState::new(),
            cardboard: CardboardBoxState::new(),
            lid: ChestLid::new(),
            amplifier: AmplifierState::new(),
            tractor: TractorBeamState::new(),
            digging: Digging::new(),
            scale: 0.0,
            needs_packet: false,
        }
    }

    /// The tile `kind` of `tier` for the block entity at `at` in `level`, built the way Java's
    /// `TileEntity*` constructor builds it: its containers over the tier's live config, and the
    /// lookups its stacking rules need (`pos.above()`) read through the part's own attachment.
    pub fn new(
        kind: StandaloneKind,
        tier: BaseTier,
        block_type: &'static BlockType,
        level: LevelRef,
        at: [i32; 3],
        key: Option<AttachmentKey<StandaloneHandle>>,
    ) -> Self {
        let facts = TileFacts::of(block_type, false);
        let mut tile = Self::with_parts(kind, tier, facts, block_type.attributes());
        match kind {
            StandaloneKind::Bin => {
                tile.bin = Some(BinTile::create(BinTier::new(tier)));
            }
            StandaloneKind::EnergyCube => {
                let state = Arc::new(EnergyCubeTileState::new(
                    StorageTier::energy_cube(tier),
                    Arc::clone(&tile.game_time),
                ));
                tile.energy = EnergyCubeTileState::energy_container(Arc::clone(&state))
                    .inspect_err(|e| log::error!("Creating energy cube at {at:?}: {e:?}"))
                    .ok()
                    .map(Arc::new);
            }
            StandaloneKind::ChemicalTank => {
                let state = Arc::new(ChemicalTankTileState::new(
                    StorageTier::chemical_tank(tier),
                    Arc::clone(&tile.game_time),
                ));
                tile.chemical = Some(Arc::new(state.chemical_tank()));
            }
            StandaloneKind::FluidTank => {
                let above = fluid_tank_above(key.clone(), level, at);
                let state = Arc::new(FluidTankTileState::new(
                    StorageTier::fluid_tank(tier),
                    Arc::clone(&tile.game_time),
                    above,
                ));
                tile.fluid = Some(Arc::new(state.fluid_tank()));
            }
            StandaloneKind::WasteBarrel => {
                let above = waste_barrel_above(key.clone(), level, at);
                let state = Arc::new(WasteBarrelTileState::new(above));
                tile.waste = Some(Arc::new(state.tank()));
                tile.waste_below = Some(Arc::new(waste_barrel_below(key, level, at)));
            }
            StandaloneKind::Chargepad => match chargepad::create_energy_container() {
                Ok(container) => tile.chargepad = Some(Arc::new(container)),
                Err(error) => log::error!("Creating chargepad at {at:?}: {error:?}"),
            },
            _ => {}
        }
        tile
    }

    /// The tile `kind` of `tier` with nothing above it, for a test or a `TileEntity*` built
    /// outside a level.
    pub fn isolated(kind: StandaloneKind, tier: BaseTier, block_type: &'static BlockType) -> Self {
        let level = LevelRef::new(
            mod_api::WorldEpoch::new(1),
            mod_api::DimensionKey::OVERWORLD,
        );
        Self::new(kind, tier, block_type, level, [0, 0, 0], None)
    }

    /// The kind this value is.
    pub const fn kind(&self) -> StandaloneKind {
        self.kind
    }

    /// The tier this value's block declares.
    pub const fn tier(&self) -> BaseTier {
        self.tier
    }

    /// The owner capability and manager-backed selection of a resident security desk.
    pub fn security_desk(&self) -> Option<&SecurityDesk> {
        (self.kind == StandaloneKind::SecurityDesk)
            .then_some(self.owner.as_ref())
            .flatten()
    }

    /// The owner and frequency shared by secured standalone tiles.
    pub fn owner(&self) -> Option<&SecurityDesk> {
        self.owner.as_ref()
    }

    /// Update the station's redstone gate before its operation and end-of-tick bookkeeping.
    pub fn station_redstone(&self, powered: bool) -> (bool, [i32; 4]) {
        let mut state = self.state.lock();
        state.redstone.update_power(true, powered);
        let redstone = state.redstone;
        let mode = self
            .owner
            .as_ref()
            .map(|owner| owner.security.component.mode().ordinal() as i32)
            .unwrap_or_default();
        (
            redstone.is_redstone_activated(true),
            [
                mode,
                redstone.control_type() as i32,
                i32::from(powered),
                i32::from(redstone.was_powered(true)),
            ],
        )
    }

    /// The bin's value, for `TileEntityBin`'s own calls (`toggleLock`, the GUI).
    pub fn bin(&self) -> Option<&BinTile> {
        self.bin.as_ref()
    }

    /// The energy cube's container.
    pub fn energy(&self) -> Option<&Arc<EnergyCubeEnergyContainer>> {
        self.energy.as_ref()
    }

    /// The chargepad's energy container (`TileEntityChargepad.energyContainer`).
    pub fn chargepad_energy(&self) -> Option<&Arc<ChargepadEnergyContainer>> {
        self.chargepad.as_ref()
    }

    /// The chemical tank's container.
    pub fn chemical(&self) -> Option<&Arc<ChemicalTankChemicalTank>> {
        self.chemical.as_ref()
    }

    /// The fluid tank's container.
    pub fn fluid(&self) -> Option<&Arc<FluidTankFluidTank>> {
        self.fluid.as_ref()
    }

    /// The waste barrel's container.
    pub fn waste(&self) -> Option<&Arc<StackedWasteBarrel>> {
        self.waste.as_ref()
    }

    /// The cardboard box's stored [`BlockData`](mekanism_components::BlockData) state.
    pub const fn cardboard(&self) -> &CardboardBoxState {
        &self.cardboard
    }

    /// Mutable access to the cardboard box's stored state.
    pub fn cardboard_mut(&mut self) -> &mut CardboardBoxState {
        &mut self.cardboard
    }

    /// Applies live redstone power to an industrial alarm, updating both `SharedState` and
    /// `self.alarm` (`TileEntityIndustrialAlarm.onPowerChange`).
    pub fn apply_alarm_power(&mut self, powered: bool) -> ActiveUpdate {
        industrial_alarm::apply_power(
            powered,
            self.facts,
            self.attributes,
            &self.state,
            &mut self.alarm,
        )
    }

    /// Runs `TileEntityIndustrialAlarm.setLevel` → `onPowerChange` immediately after load.
    pub fn sync_alarm_on_load(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
    ) -> Result<bool, LevelWriteError> {
        industrial_alarm::sync_on_load(
            host,
            level,
            pos,
            self.facts,
            self.attributes,
            &self.state,
            &mut self.alarm,
        )
    }

    /// Toggles the radioactive waste barrel's active (downward-push) flag with zero deactivation
    /// delay (`TileEntityRadioactiveWasteBarrel.onSneakRightClick`).
    pub fn toggle_waste_barrel_active(&mut self) -> bool {
        let mut guard = self.state.lock();
        let next = !guard.active.current();
        let _update = guard.active.request(
            next,
            self.facts.is_activatable,
            self.attributes.has::<AttributeStateActive>(),
            waste_barrel::DEACTIVATION_DELAY,
        );
        guard.active.current()
    }

    /// The tank's dump mode (`TileEntityChemicalTank.getDumpMode`).
    pub const fn dump_mode(&self) -> GasMode {
        self.dump_mode
    }

    /// Sets the dump mode, answering whether it changed (`setDumpMode`).
    pub fn set_dump_mode(&mut self, mode: GasMode) -> bool {
        if self.dump_mode == mode {
            false
        } else {
            self.dump_mode = mode;
            true
        }
    }

    /// The fluid tank's own tick state (`TileEntityFluidTank`'s fields).
    pub const fn fluid_state(&self) -> &FluidTankState {
        &self.fluid_state
    }

    /// The fluid tank's valve journal.
    pub const fn valve(&self) -> &Arc<Mutex<ValveJournal>> {
        &self.valve
    }

    /// The barrel's decay counter (`TileEntityRadioactiveWasteBarrel`'s fields).
    pub const fn waste_state(&self) -> &WasteBarrelState {
        &self.waste_state
    }

    /// The barrel's decay counter, for the tick's own advance.
    pub fn waste_state_mut(&mut self) -> &mut WasteBarrelState {
        &mut self.waste_state
    }

    /// The alarm's active state.
    pub const fn alarm(&self) -> &AlarmState {
        &self.alarm
    }

    /// The chest lid's animation state (`TileEntityPersonalChest`).
    pub fn lid(&self) -> &ChestLid {
        &self.lid
    }

    /// The amplifier's counter and settings.
    pub fn amplifier_mut(&mut self) -> &mut AmplifierState {
        &mut self.amplifier
    }

    /// The tractor beam's collection.
    pub fn tractor_mut(&mut self) -> &mut TractorBeamState {
        &mut self.tractor
    }

    /// The laser's digging progress.
    pub fn digging_mut(&mut self) -> &mut Digging {
        &mut self.digging
    }

    /// The kind's personal-storage facts, for the two storage blocks.
    pub fn storage_kind(&self) -> Option<PersonalStorageKind> {
        match self.kind {
            StandaloneKind::PersonalBarrel => Some(PersonalStorageKind::Barrel),
            StandaloneKind::PersonalChest => Some(PersonalStorageKind::Chest),
            _ => None,
        }
    }

    /// `writeSustainedData` and `saveAdditional`: the saved scalars of this kind and its
    /// container as the block entity's **component patch**.
    ///
    /// Sunrise carries a mod block entity's components in the saved compound's `components`
    /// compound (`sunrise-sim`'s `block_entity_item::{collected_components, place}`): the loot
    /// table's `copy_components` with `source: block_entity` copies them onto the dropped item,
    /// and placing that item writes the item's patch back into a new block entity's `components`
    /// before `block_entity_on_load` runs. The bin's slot stays out: an item resource needs a host
    /// to name its item and this hook is a level view (`docs/gaps/port-p52.md`).
    pub fn save(&self, tag: &mut Compound) {
        if matches!(
            self.kind,
            StandaloneKind::ModificationStation
                | StandaloneKind::Chargepad
                | StandaloneKind::IndustrialAlarm
                | StandaloneKind::WasteBarrel
        ) {
            self.state.lock().write(self.facts, tag);
        }
        if let Some(desk) = &self.owner {
            desk.save(tag);
        }
        let mut components = match tag.get(&JavaString::from(COMPONENTS)) {
            Some(Tag::Compound(fields)) => fields.clone(),
            _ => Compound::new(),
        };
        match self.kind {
            StandaloneKind::EnergyCube => {
                if let Some(energy) = self.energy.as_deref()
                    && let Some(value) = energy_cube::component(energy)
                {
                    components.insert(JavaString::from(ENERGY_COMPONENT), value);
                }
            }
            StandaloneKind::Chargepad => {
                if let Some(energy) = self.chargepad.as_deref()
                    && let Some(value) = chargepad::energy_component(energy)
                {
                    components.insert(JavaString::from(ENERGY_COMPONENT), value);
                }
            }
            StandaloneKind::ChemicalTank => {
                write_dump_mode(tag, self.dump_mode);
                if let Some(tank) = self.chemical.as_deref()
                    && let Some(value) = chemical_tank::component(tank)
                {
                    components.insert(JavaString::from(CHEMICALS_COMPONENT), value);
                }
            }
            StandaloneKind::FluidTank => {
                self.fluid_state.write(tag);
                if let Some(tank) = self.fluid.as_deref()
                    && let Some(value) = fluid_tank::component(tank)
                {
                    components.insert(JavaString::from(FLUIDS_COMPONENT), value);
                }
            }
            StandaloneKind::WasteBarrel => {
                self.waste_state.write(tag);
                if let Some(tank) = self.waste.as_deref() {
                    waste_barrel::save_tank_nbt(tank, tag);
                }
            }
            StandaloneKind::CardboardBox => {
                self.cardboard.write_component(&mut components);
            }
            StandaloneKind::LaserAmplifier => {
                self.amplifier.write(tag);
            }
            StandaloneKind::LaserTractorBeam => self.tractor.write(tag),
            _ => {}
        }
        if !components.is_empty() {
            tag.insert(JavaString::from(COMPONENTS), Tag::Compound(components));
        } else if self.kind == StandaloneKind::CardboardBox {
            tag.remove(&JavaString::from(COMPONENTS));
        }
    }

    /// Validated `loadAdditional` / `readSustainedData`: rejects malformed NBT for the P65
    /// standalone kinds without overwriting their prior live state.
    pub fn try_load(&mut self, tag: &Compound) -> Result<(), StandaloneLoadError> {
        if self.kind == StandaloneKind::ModificationStation {
            self.state.lock().read(self.facts, tag);
        }
        if let Some(desk) = &self.owner {
            desk.load(tag);
        }
        let raw_components = tag.get(&JavaString::from(COMPONENTS));
        let components = match raw_components {
            Some(Tag::Compound(fields)) => Some(fields),
            _ => None,
        };
        let component =
            |key: &str| components.and_then(|fields| fields.get(&JavaString::from(key)));
        match self.kind {
            StandaloneKind::EnergyCube => {
                if let (Some(energy), Some(value)) =
                    (self.energy.as_deref(), component(ENERGY_COMPONENT))
                {
                    energy_cube::read_component(energy, value);
                }
            }
            StandaloneKind::Chargepad => {
                if raw_components.is_some() && components.is_none() {
                    return Err(StandaloneLoadError::Chargepad(
                        ChargepadLoadError::InvalidTagType,
                    ));
                }
                if let (Some(energy), Some(value)) =
                    (self.chargepad.as_deref(), component(ENERGY_COMPONENT))
                {
                    chargepad::try_read_energy(energy, value)
                        .map_err(StandaloneLoadError::Chargepad)?;
                }
                self.state.lock().read(self.facts, tag);
            }
            StandaloneKind::IndustrialAlarm => {
                industrial_alarm::try_read_state(self.facts, tag, &self.state, &mut self.alarm)
                    .map_err(StandaloneLoadError::IndustrialAlarm)?;
            }
            StandaloneKind::ChemicalTank => {
                self.dump_mode = read_dump_mode(tag);
                if let (Some(tank), Some(value)) =
                    (self.chemical.as_deref(), component(CHEMICALS_COMPONENT))
                {
                    chemical_tank::read_component(tank, value);
                }
            }
            StandaloneKind::FluidTank => {
                self.fluid_state.read(tag);
                if let (Some(tank), Some(value)) =
                    (self.fluid.as_deref(), component(FLUIDS_COMPONENT))
                {
                    fluid_tank::read_component(tank, value);
                }
            }
            StandaloneKind::WasteBarrel => {
                let mut next_state = self.waste_state;
                next_state
                    .try_read(tag)
                    .map_err(StandaloneLoadError::WasteBarrel)?;
                if let Some(tank) = self.waste.as_deref() {
                    waste_barrel::try_read_tank_nbt(tank, tag)
                        .map_err(StandaloneLoadError::WasteBarrel)?;
                }
                self.waste_state = next_state;
                self.state.lock().read(self.facts, tag);
            }
            StandaloneKind::CardboardBox => {
                self.cardboard
                    .try_load(tag)
                    .map_err(StandaloneLoadError::CardboardBox)?;
            }
            StandaloneKind::LaserAmplifier => {
                let capacity = mekanism_config::MekanismConfig::storage()
                    .laser_amplifier
                    .get_or_default()
                    .min(i64::from(i32::MAX)) as i32;
                self.amplifier.read(tag, capacity);
            }
            StandaloneKind::LaserTractorBeam => self.tractor.read(tag),
            _ => {}
        }
        Ok(())
    }

    /// `readSustainedData`: the same scalars and contents back out, the contents from the block
    /// entity's `components` compound. Malformed tags are logged and rejected without replacing
    /// prior state.
    pub fn load(&mut self, tag: &Compound) {
        if let Err(error) = self.try_load(tag) {
            log::warn!(
                "mekanism-standalone {:?}: rejected saved NBT (retaining prior state): {error:?}",
                self.kind
            );
        }
    }
}

/// The tile directly above `at`, read through this part's own attachment
/// (`WorldUtils.getTileEntity(level, pos.above())`).
fn tile_above(
    host: &mut dyn ServerHost,
    key: &AttachmentKey<StandaloneHandle>,
    level: LevelRef,
    at: [i32; 3],
) -> Option<StandaloneHandle> {
    let above = [at[0], at[1] + 1, at[2]];
    let entity = host.block_entity(level, above)?;
    mod_api::read_state(host as &dyn Host, entity, key, |value| value.cloned())
        .inspect_err(|e| log::error!("Reading tile above {at:?}: {e:?}"))
        .ok()
        .flatten()
}

/// The fluid tank above the tank at `at` (`TileEntityFluidTank.tankAbove`).
fn fluid_tank_above(
    key: Option<AttachmentKey<StandaloneHandle>>,
    level: LevelRef,
    at: [i32; 3],
) -> impl Fn(&mut dyn ServerHost) -> Option<Arc<dyn FluidTank>> + Send + Sync + 'static {
    move |host| {
        let value = tile_above(host, key.as_ref()?, level, at)?;
        let guard = lock_tile(&value);
        guard
            .fluid
            .as_ref()
            .map(|tank| Arc::clone(tank) as Arc<dyn FluidTank>)
    }
}

/// The tile directly below `at`, read through this part's own attachment
/// (`WorldUtils.getTileEntity(level, pos.below())`).
fn tile_below(
    host: &mut dyn ServerHost,
    key: &AttachmentKey<StandaloneHandle>,
    level: LevelRef,
    at: [i32; 3],
) -> Option<StandaloneHandle> {
    let below = [at[0], at[1] - 1, at[2]];
    let entity = host.block_entity(level, below)?;
    match mod_api::read_state(host as &dyn Host, entity, key, |value| value.cloned()) {
        Ok(value) => value,
        Err(error) => {
            log::error!("Reading tile below {at:?}: {error:?}");
            None
        }
    }
}

/// The chemical tank above the barrel at `at` (`TileEntityRadioactiveWasteBarrel.above`).
fn waste_barrel_above(
    key: Option<AttachmentKey<StandaloneHandle>>,
    level: LevelRef,
    at: [i32; 3],
) -> impl Fn(&mut dyn ServerHost) -> Option<Arc<dyn ChemicalTank>> + Send + Sync + 'static {
    move |host| {
        let value = tile_above(host, key.as_ref()?, level, at)?;
        let guard = lock_tile(&value);
        guard
            .waste
            .as_ref()
            .map(|tank| Arc::clone(tank) as Arc<dyn ChemicalTank>)
    }
}

/// The chemical tank below the barrel at `at` (`TileEntityRadioactiveWasteBarrel.belowTankCache`).
fn waste_barrel_below(
    key: Option<AttachmentKey<StandaloneHandle>>,
    level: LevelRef,
    at: [i32; 3],
) -> impl Fn(&mut dyn ServerHost) -> Option<Arc<dyn ChemicalTank>> + Send + Sync + 'static {
    move |host| {
        let value = tile_below(host, key.as_ref()?, level, at)?;
        let guard = lock_tile(&value);
        guard
            .waste
            .as_ref()
            .map(|tank| Arc::clone(tank) as Arc<dyn ChemicalTank>)
    }
}

/// The item capability of the block below `at`, which the bin pushes a stack into
/// (`Capabilities.ITEM.createCache(level, getBlockPos().below(), Direction.UP)`).
fn items_below(
    host: &mut dyn ServerHost,
    level: LevelRef,
    at: [i32; 3],
) -> Option<mod_api::Capability<dyn mod_api::ResourceHandler<ItemResource>>> {
    let below = [at[0], at[1] - 1, at[2]];
    level.in_place(host).then_some(())?;
    level.capability(host, &mod_api::ITEMS, below, Some(Direction::Up))
}

/// The fluid handler of the block below `at`, which an active tank gives its fluid to.
fn fluids_below(
    host: &mut dyn ServerHost,
    level: LevelRef,
    at: [i32; 3],
) -> Option<mod_api::Capability<dyn mod_api::ResourceHandler<mod_api::FluidResource>>> {
    let below = [at[0], at[1] - 1, at[2]];
    level.in_place(host).then_some(())?;
    level.capability(host, &FLUIDS, below, Some(Direction::Up))
}

/// The chemical handler of the block below `at`, which an active tank or barrel gives to.
fn chemicals_below(
    host: &mut dyn ServerHost,
    level: LevelRef,
    at: [i32; 3],
) -> Option<mod_api::Capability<dyn mod_api::ResourceHandler<ChemicalResource>>> {
    let below = [at[0], at[1] - 1, at[2]];
    level.in_place(host).then_some(())?;
    level.capability(host, &CHEMICALS, below, Some(Direction::Up))
}

impl TileTick for StandaloneTile {
    fn facts(&self) -> TileFacts {
        self.facts
    }

    fn state(&self) -> SharedState {
        self.state.clone_handle()
    }

    fn attributes(&self) -> &AttributeSet {
        self.attributes
    }

    /// `TileEntityIndustrialAlarm.tickServer`'s delay is three ticks,
    /// `TileEntityRadioactiveWasteBarrel` uses `NO_DELAY` (0), and the base tile uses sixty.
    fn deactivation_delay(&self) -> i32 {
        match self.kind {
            StandaloneKind::IndustrialAlarm => crate::industrial_alarm::DEACTIVATION_DELAY,
            StandaloneKind::WasteBarrel => crate::waste_barrel::DEACTIVATION_DELAY,
            _ => mekanism_tile::active::DEFAULT_BLOCK_DEACTIVATION_DELAY,
        }
    }

    /// The tile's own `onUpdateServer`, one arm per kind. `true` asks for an update packet.
    fn on_update_server(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        state: BlockState,
    ) -> bool {
        let game_time = match level.game_time(host as &dyn Host) {
            Some(time) => {
                self.game_time.store(time, Ordering::Relaxed);
                time
            }
            None => self.game_time.fetch_add(1, Ordering::Relaxed) + 1,
        };
        let active = self.attributes.is_active(host as &dyn Host, state);
        let mut packet = std::mem::take(&mut self.needs_packet);
        match self.kind {
            StandaloneKind::Bin => {
                let Some(bin) = self.bin.as_ref() else {
                    return packet;
                };
                let stored = bin.slot().base().resource();
                let max_stack = stored
                    .as_ref()
                    .and_then(|resource| host.max_stack_size(resource.item()));
                let tick = bin.tick(active && max_stack.is_some(), max_stack.unwrap_or_default());
                if let Some((resource, amount)) = tick.eject
                    && let Some(target) = items_below(host, level, pos)
                {
                    emit_from(host, &*target, bin.slot().as_ref(), &resource, amount, pos);
                }
                packet |= tick.send_update_packet;
            }
            StandaloneKind::EnergyCube => {
                if let Some(energy) = self.energy.as_deref() {
                    let scale = energy_scale(self.scale, energy);
                    if scale_has_changed(scale, self.scale) {
                        self.scale = scale;
                        self.needs_packet = true;
                    }
                }
                packet |= std::mem::take(&mut self.needs_packet);
            }
            StandaloneKind::ChemicalTank => {
                let Some(tank) = self.chemical.as_deref() else {
                    return packet;
                };
                let creative = self.tier == BaseTier::Creative;
                // Java's dump voids; the tank's output side is the ejector's (C4), which the
                // tile does not carry yet (docs/gaps/port-w19.md).
                if should_dump(self.dump_mode, creative, tank.is_empty()) {
                    let amount = dumping_amount(tank, host as &dyn Host);
                    let rate = i64::from(StorageTier::chemical_tank(self.tier).transfer_rate());
                    let dumped = dump_tick(
                        host,
                        None,
                        tank as &dyn ResourceContainer<ChemicalResource>,
                        self.dump_mode,
                        amount,
                        rate,
                    );
                    if dumped > 0 {
                        packet = true;
                    }
                }
            }
            StandaloneKind::FluidTank => {
                let Some(tank) = self.fluid.as_deref() else {
                    return packet;
                };
                // The valve shows a fluid for twenty ticks after it last moved (`onTransfer`).
                {
                    let mut valve = self.valve.lock().unwrap_or_else(|p| p.into_inner());
                    if valve.tick() {
                        packet = true;
                    }
                }
                if self.fluid_state.tick_light(|| 0).is_some() {
                    packet = true;
                }
                let scale = fluid_scale(self.scale, host as &dyn Host, tank);
                if scale_has_changed(scale, self.scale) {
                    self.fluid_state.accept_scale(
                        scale,
                        mekanism_tile::active::DEFAULT_BLOCK_DEACTIVATION_DELAY,
                    );
                    self.scale = scale;
                    packet = true;
                }
                if active && !tank.is_empty() {
                    let rate = StorageTier::fluid_tank(self.tier).transfer_rate();
                    let needed = fluids_below(host, level, pos).map(|handler| {
                        handler
                            .capacity(host, 0, None)
                            .saturating_sub(handler.amount(host, 0))
                            .clamp(0, i64::from(i32::MAX)) as i32
                    });
                    let to_send = fluid_to_emit(rate, needed);
                    if to_send > 0
                        && let (Some(target), Some(resource)) =
                            (fluids_below(host, level, pos), tank.resource())
                    {
                        emit_from(host, &*target, tank, &resource, to_send, pos);
                    }
                }
            }
            StandaloneKind::WasteBarrel => {
                let Some(tank) = self.waste.as_deref() else {
                    return packet;
                };
                let blacklisted = tank.resource().as_ref().is_some_and(|chemical| {
                    waste_barrel::is_decay_blacklisted(host as &dyn Host, chemical)
                });
                let tick = self
                    .waste_state
                    .tick(game_time, tank.is_empty(), blacklisted);
                if tick.processed {
                    if tick.decay > 0 {
                        if let Some(resource) = tank.resource() {
                            extract_internal(host, tank, &resource, tick.decay);
                        }
                        packet = true;
                    } else if tick.process_ticks_changed {
                        packet = true;
                    }
                    if active && !tank.is_empty() {
                        let stored = tank.amount_as_int();
                        let below_needed = self
                            .waste_below
                            .as_ref()
                            .and_then(|lookup| lookup(host))
                            .map(|below| below.needed_as_int(host as &dyn Host, None));
                        let to_send = barrel_to_emit(stored, below_needed);
                        if to_send > 0
                            && let Some(resource) = tank.resource()
                            && let Some(target) = chemicals_below(host, level, pos)
                        {
                            emit_from(host, &*target, tank, &resource, to_send, pos);
                        }
                    }
                }
            }
            StandaloneKind::IndustrialAlarm => {
                let powered = industrial_alarm::read_redstone_power(host as &dyn Host, level, pos);
                let _update = self.apply_alarm_power(powered);
            }
            StandaloneKind::PersonalChest | StandaloneKind::PersonalBarrel => {
                // The lid's 0.1-per-tick animation is display state; its server half is the
                // viewer count the menu keeps (`EVENT_SET_OPEN_COUNT`).
                self.lid.tick();
            }
            StandaloneKind::Chargepad => {
                let Some(container) = self.chargepad.as_deref() else {
                    return packet;
                };
                let charged = match chargepad::tick_chargepad(host, level, pos, container) {
                    Ok(charged) => charged,
                    Err(error) => {
                        log::error!("Chargepad tick at {pos:?} rolled back: {error:?}");
                        false
                    }
                };
                let delay = self.deactivation_delay();
                let was_active = {
                    let mut guard = self.state.lock();
                    let was_active = guard.active.current();
                    let _update = guard.active.request(
                        charged,
                        self.facts.is_activatable,
                        self.attributes.has::<AttributeStateActive>(),
                        delay,
                    );
                    was_active
                };
                if was_active != charged {
                    chargepad::play_activation_sound(host, level, pos, was_active, charged);
                }
            }
            StandaloneKind::Laser
            | StandaloneKind::LaserAmplifier
            | StandaloneKind::LaserTractorBeam => {
                packet |= self.tick_laser(active);
            }
            StandaloneKind::SecurityDesk
            | StandaloneKind::ModificationStation
            | StandaloneKind::CardboardBox => {}
        }
        packet
    }

    /// The comparator reads the tile's contents (`getRedstoneLevel`), each family through its own
    /// container type: the bin its slot (`TileEntityMekanism.java:1138-1146`), the cube its energy
    /// container (`TileEntityEnergyCube.java:109-111`), the chemical tank
    /// (`TileEntityChemicalTank.java:138-140`) and the fluid tank
    /// (`TileEntityFluidTank.java:224-226`) their own tank.
    fn read_comparator_level(&mut self, host: &mut dyn ServerHost) -> i32 {
        match self.kind {
            StandaloneKind::Bin => self
                .bin
                .as_ref()
                .map_or(0, |bin| bin.redstone_level(host as &dyn Host)),
            StandaloneKind::EnergyCube => self
                .energy
                .as_deref()
                .map_or(0, |energy| redstone_level(energy)),
            StandaloneKind::ChemicalTank => self.chemical.as_deref().map_or(0, |tank| {
                chemical_tank::redstone_level(host as &dyn Host, tank)
            }),
            StandaloneKind::FluidTank => self.fluid.as_deref().map_or(0, |tank| {
                fluid_tank::redstone_level(host as &dyn Host, tank)
            }),
            StandaloneKind::WasteBarrel => self.waste.as_deref().map_or(0, |tank| {
                mekanism_util::mekanism::redstone_level_from_contents(
                    tank.amount_as_long(),
                    tank.capacity_as_long(host as &dyn Host, None),
                )
            }),
            StandaloneKind::LaserAmplifier => {
                let capacity = mekanism_config::MekanismConfig::storage()
                    .laser_amplifier
                    .get_or_default();
                self.amplifier.redstone_level(0, capacity)
            }
            _ => 0,
        }
    }
}

impl StandaloneTile {
    /// The laser family's tick: the amplifier's counter and redstone, and the beam's energy use.
    ///
    /// GAP: the beam's world half (its `LevelRef::clip`, the entity box's hurt and the block
    /// break) has no block-entity-part host call (docs/gaps/port-w19.md), so the digging state
    /// machine is driven by the beam's own energy only.
    fn tick_laser(&mut self, active: bool) -> bool {
        match self.kind {
            StandaloneKind::LaserAmplifier => {
                self.amplifier.tick_counter();
                if active {
                    self.amplifier.begin_fire();
                }
                self.needs_packet = true;
            }
            StandaloneKind::Laser => {
                let settings = LaserSettings::from_config();
                let scale = beam_scale(0, settings.energy_per_damage.max(1));
                self.scale = scale;
                if active {
                    // The ray's hit is the host's; without it nothing is dug, so the progress
                    // is cleared as `remainingEnergy == 0` clears it.
                    self.digging.reset();
                }
            }
            StandaloneKind::LaserTractorBeam => {
                // The upgrade is not a loaded registry entry here, which Java treats as present.
                let has = self.tractor.has_xp_containment(false, false, 0);
                self.tractor.set_client_has_containment(has);
            }
            _ => {}
        }
        false
    }
}

/// Debit the source and credit its neighbour in the same transaction (ResourceUtils.emit).
fn emit_from<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    target: &dyn mod_api::ResourceHandler<R>,
    source: &dyn ResourceContainer<R>,
    resource: &R,
    amount: i32,
    pos: [i32; 3],
) {
    if let Err(error) = host.transaction(|host, tx| {
        let probe = host.transaction(|host, simulation| -> Result<(), _> {
            Err(source.extract(resource, amount, host, simulation, AutomationType::Internal))
        });
        let available = match probe {
            Err(TransactionError::Aborted(Ok(available))) => available,
            error => return Err(format!("probing source extraction: {error:?}")),
        };
        if available == 0 {
            return Ok(());
        }
        let inserted = target
            .insert(host, tx, resource, available as u32)
            .map_err(|error| format!("destination insert failed: {error:?}"))?;
        if inserted > available as u32 {
            return Err(format!("destination accepted {inserted} of {available}"));
        }
        if inserted == 0 {
            return Ok(());
        }
        let extracted = source
            .extract(
                resource,
                inserted as i32,
                host,
                tx,
                AutomationType::Internal,
            )
            .map_err(|error| format!("source extraction failed: {error}"))?;
        if extracted != inserted as i32 {
            return Err(format!("source supplied {extracted} of {inserted}"));
        }
        Ok(())
    }) {
        log::error!("Emission from {pos:?} rolled back: {error:?}");
    }
}

/// Takes `amount` out of `container` as the tile itself (`AutomationType.Internal`).
fn extract_internal<R>(
    host: &mut dyn ServerHost,
    container: &dyn ResourceContainer<R>,
    resource: &R,
    amount: i32,
) where
    R: Clone + PartialEq + Send + Sync + 'static,
{
    if let Err(error) = host.transaction(|host, tx| {
        container.extract(resource, amount, host, tx, AutomationType::Internal)
    }) {
        log::error!("Waste barrel decay failed: {error:?}");
    }
}

// ============================================================================================
// The part
// ============================================================================================

/// A standalone tile block entity type's Part: the type's tile value and the tick over it.
///
/// The part object is shared behaviour; the value is one per block entity, in the entity's
/// attachment map. `kind` and `tier` name the block the type is, and `block_type` is its
/// declaration (the facts and attributes the tick reads).
#[derive(Clone)]
pub struct StandalonePart {
    kind: StandaloneKind,
    tier: BaseTier,
    block_type: &'static BlockType,
    key: AttachmentKey<StandaloneHandle>,
    on_load: Option<fn(&mut dyn ServerHost, mod_api::BlockEntityRef)>,
}

impl std::fmt::Debug for StandalonePart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StandalonePart")
            .field("kind", &self.kind)
            .field("tier", &self.tier)
            .field("block", &self.block_type.id())
            .finish()
    }
}

impl StandalonePart {
    /// The Part of the standalone tile declared as `block_type`.
    pub fn new(
        kind: StandaloneKind,
        tier: BaseTier,
        block_type: &'static BlockType,
        key: AttachmentKey<StandaloneHandle>,
    ) -> Self {
        Self {
            kind,
            tier,
            block_type,
            key,
            on_load: None,
        }
    }

    /// Runs `hook` immediately after [`Self::block_entity_on_load`] installs the new tile state.
    pub fn with_on_load(mut self, hook: fn(&mut dyn ServerHost, mod_api::BlockEntityRef)) -> Self {
        self.on_load = Some(hook);
        self
    }

    fn has_owner_state(&self, host: &dyn Host, entity: mod_api::BlockEntityRef) -> bool {
        self.state_existing(host, entity, |value| {
            value.is_some_and(|value| lock_tile(value).owner().is_some())
        })
        .unwrap_or_else(|e| {
            log::error!("Reading owner state at {entity:?}: {e:?}");
            false
        })
    }

    fn load_tile(
        &self,
        host: &mut dyn ServerHost,
        entity: mod_api::BlockEntityRef,
        level: LevelRef,
        pos: [i32; 3],
        saved: &Compound,
    ) {
        let mut tile = StandaloneTile::new(
            self.kind,
            self.tier,
            self.block_type,
            level,
            pos,
            Some(self.key.clone()),
        );
        if matches!(
            self.kind,
            StandaloneKind::SecurityDesk | StandaloneKind::ModificationStation
        ) {
            tile.owner = Some(SecurityDesk::new(level, entity));
        }
        tile.load(saved);
        if self.kind == StandaloneKind::IndustrialAlarm
            && let Err(error) = tile.sync_alarm_on_load(host, level, pos)
        {
            log::error!(
                "mekanism-standalone {}: initial alarm redstone sync at {pos:?} failed: {error:?}",
                self.block_type.id()
            );
        }
        let value: StandaloneHandle = Arc::new(Mutex::new(tile));
        if let Err(error) = self.edit_state(host, entity, |_, _, slot| *slot = value) {
            log::warn!(
                "mekanism-standalone {}: tile value refused: {error:?}",
                self.block_type.id()
            );
            return;
        }
        if let Some(hook) = self.on_load {
            hook(host, entity);
        }
    }

    /// The kind this part runs.
    pub const fn kind(&self) -> StandaloneKind {
        self.kind
    }

    /// The block type this part's block declares.
    pub const fn block_type(&self) -> &'static BlockType {
        self.block_type
    }

    /// The value of the block entity `entity`, for a caller that already has its handle.
    pub fn value(
        &self,
        host: &dyn Host,
        entity: mod_api::BlockEntityRef,
    ) -> Option<StandaloneHandle> {
        self.state(host, entity, Arc::clone)
            .inspect_err(|e| log::error!("Reading standalone entity {entity:?}: {e:?}"))
            .ok()
    }

    /// The value of the block entity at `pos` in `level`, read through a read-only level.
    pub fn value_in(&self, level: &dyn LevelHost, pos: [i32; 3]) -> Option<StandaloneHandle> {
        let entity = level.block_entity(pos)?;
        self.state_in(level, entity, |value| value.clone())
            .inspect_err(|e| log::error!("Reading standalone tile at {pos:?}: {e:?}"))
            .ok()
    }
}

impl mekanism_api::security::SecurityObject for SecurityDesk {
    fn security_mode(&self, _: &dyn Host) -> mekanism_api::security::SecurityMode {
        self.security.component.mode()
    }

    fn set_security_mode(
        &self,
        _: &mut dyn ServerHost,
        mode: mekanism_api::security::SecurityMode,
        _: Option<&TransactionContext>,
    ) {
        self.security.component.set_mode(mode);
    }
}

/// Item placement runs before the next tick drains the block entity load notices.
#[derive(Clone, Debug)]
pub struct SecuredPlacement(pub StandalonePart);

fn placed_security(value: &StandaloneHandle) -> Option<PlacedSecurity> {
    Some(lock_tile(value).owner()?.security.as_ref().clone())
}

#[mod_api::sunrise_part]
impl mod_api::ItemPart for SecuredPlacement {
    fn on_block_placed_by(
        &self,
        host: &mut dyn ServerHost,
        event: &mut mod_api::OnBlockPlacedByEvent<'_>,
    ) {
        let Some(entity) = host.block_entity(event.level, event.pos) else {
            return;
        };
        if !self.0.has_owner_state(host, entity) {
            let Some(saved) = entity.data(host) else {
                return;
            };
            self.0
                .load_tile(host, entity, event.level, event.pos, &saved);
        }
        PlacedSecurity::on_block_placed_by(host, event, &self.0.key, placed_security);
    }
}

#[mod_api::sunrise_part]
impl mod_api::BlockPart for SecuredPlacement {
    fn clone_item_stack(
        &self,
        host: &dyn Host,
        event: &mut mod_api::CloneItemStackEvent<'_>,
    ) -> Option<mod_api::ItemStack> {
        if !event.include_data
            && !mekanism_config::MekanismConfig::local()
                .copy_block_data
                .get_or_default()
        {
            return None;
        }
        let level = host.level(&event.dimension.key().to_string())?;
        let mut stack = mod_api::ItemStack::of(host.block_item(event.state.block())?);
        PlacedSecurity::copy_components(
            host,
            level,
            [event.pos.x, event.pos.y, event.pos.z],
            &mut stack,
            &self.0.key,
            placed_security,
        )
        .then_some(stack)
    }
}

#[mod_api::sunrise_part]
impl mod_api::BlockPart for StandalonePart {}

impl mod_api::BlockEntityPartState for StandalonePart {
    type Data = StandaloneHandle;

    fn state_key(&self) -> &AttachmentKey<StandaloneHandle> {
        &self.key
    }
}

#[mod_api::sunrise_part]
impl mod_api::BlockEntityPart for StandalonePart {
    /// `TileEntity*`'s constructor: the tile value, over the scalars the saved compound carries.
    /// Runs once per instance, after its saved data applied.
    fn block_entity_on_load(&self, event: &mut BlockEntityOnLoadEvent<'_>) {
        let BlockEntitySideScope::Server(scope) = &mut event.subject else {
            // The client's copy is a mirror: it reads the update tag, never the tile.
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
        if matches!(
            self.kind,
            StandaloneKind::SecurityDesk | StandaloneKind::ModificationStation
        ) && self.has_owner_state(scope.host(), entity)
        {
            return;
        }
        self.load_tile(scope.host(), entity, level, pos, &saved);
    }

    /// `TileEntityMekanism.tickServer`: package C3's order, with this tile's own tick in step 7.
    fn block_entity_tick(&self, event: &mut BlockEntityTickEvent<'_>) {
        let Some((entity, level, pos, state)) = event
            .subject
            .with_view(|view| (view.handle(), view.level(), view.position(), view.state()))
        else {
            return;
        };
        let Some(value) = self.value(event.subject.host(), entity) else {
            return;
        };
        // Neighbour notifications can query this desk's capability. Release the tile lock first.
        if matches!(
            self.kind,
            StandaloneKind::SecurityDesk | StandaloneKind::ModificationStation
        ) {
            let (desk, time) = {
                let tile = lock_tile(&value);
                (tile.owner.clone(), tile.game_time.load(Ordering::Relaxed))
            };
            if let Some(desk) = desk {
                desk.tick(event.subject.host(), time);
            }
        }
        let mut tile = lock_tile(&value);
        mekanism_tile::tick::run(event.subject.host(), &mut *tile, level, pos, state);
    }

    /// `TileEntityMekanism.saveAdditional`: the tile's own saved scalars, in Mekanism's keys.
    fn block_entity_save_additional(
        &self,
        host: &dyn LevelHost,
        event: &mut BlockEntitySaveAdditionalEvent<'_>,
    ) {
        if host.block_entity(event.pos) != Some(event.entity) {
            return;
        }
        let tag = &mut event.tag;
        if let Err(error) = self.state_existing_in(host, event.entity, |value| {
            if let Some(value) = value {
                lock_tile(value).save(tag);
            }
        }) {
            log::warn!(
                "mekanism-standalone {}: tile state not written: {error:?}",
                self.block_type.id()
            );
        }
    }

    /// `TileEntityMekanism.loadAdditional`: validates and applies saved NBT onto an already
    /// resident standalone tile without overwriting prior state on any rejected tag.
    fn block_entity_load_additional(&self, event: &mut BlockEntityLoadAdditionalEvent<'_>) {
        let Some(entity) = event.subject.with_view(|view| view.handle()) else {
            return;
        };
        let level = event.subject.host();
        if let Err(error) = self.state_existing_in(level, entity, |slot| {
            if let Some(handle) = slot
                && let Err(load_err) = lock_tile(handle).try_load(event.tag)
            {
                log::warn!(
                    "mekanism-standalone {}: rejected loadAdditional (retaining prior state): {load_err:?}",
                    self.block_type.id()
                );
            }
        }) {
            log::warn!(
                "mekanism-standalone {}: reading tile during loadAdditional failed: {error:?}",
                self.block_type.id()
            );
        }
    }

    /// `TileEntityRadioactiveWasteBarrel.preRemoveSideEffects` (`TileEntityMekanism.java:691-701`):
    /// when a radioactive waste barrel is broken (without `SKIP_BLOCK_ENTITY_SIDE_EFFECTS`), queue
    /// its stored radioactive chemical for immediate dump into
    /// [`mekanism_api::radiation::RadiationManager`].
    fn pre_remove_side_effects(
        &self,
        host: &mut dyn LevelRandomHost,
        event: &mut PreRemoveSideEffectsEvent<'_>,
    ) {
        if self.kind != StandaloneKind::WasteBarrel || !is_radiation_enabled() {
            return;
        }
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let Some(dimension) = host.dimension() else {
            return;
        };
        let contents = host.block_entity(pos).and_then(|entity| {
            match self.state_existing_in(host, entity, |slot| {
                slot.and_then(|handle| {
                    let guard = lock_tile(handle);
                    let tank = guard.waste()?;
                    let amount = tank.amount_as_long();
                    (amount > 0)
                        .then(|| tank.resource().map(|chemical| (chemical, amount)))
                        .flatten()
                })
            }) {
                Ok(found) => found,
                Err(error) => {
                    log::error!(
                        "Reading waste barrel at {pos:?} during pre_remove_side_effects: {error:?}"
                    );
                    None
                }
            }
        });
        let contents = match contents {
            Some(found) => Some(found),
            None => {
                match mekanism_api::chemical::BasicChemicalTank::create_all_valid(i64::MAX, None) {
                    Ok(scratch) => {
                        match waste_barrel::try_read_tank_nbt(&scratch, event.entity.nbt()) {
                            Ok(()) => {
                                let amount = scratch.amount_as_long();
                                (amount > 0)
                                    .then(|| scratch.resource().map(|chemical| (chemical, amount)))
                                    .flatten()
                            }
                            Err(error) => {
                                log::warn!(
                                    "Skipping waste barrel radiation dump from malformed NBT at {pos:?}: {error:?}"
                                );
                                None
                            }
                        }
                    }
                    Err(error) => {
                        log::error!(
                            "Creating scratch chemical tank for waste barrel break: {error:?}"
                        );
                        None
                    }
                }
            }
        };
        if let Some((chemical, amount)) = contents {
            waste_barrel::enqueue_pending_radiation_dump(PendingRadiationDump {
                dimension,
                pos: event.pos,
                chemical,
                amount,
            });
        }
    }

    /// `TileEntityCardboardBox.writeReducedUpdatedTag` (`TileEntityCardboardBox.java:18-27`):
    /// omits `mekanism:block_data` from client-bound update tags when no block data is present.
    fn block_entity_update_tag(
        &self,
        event: &mut BlockEntityUpdateTagEvent<'_>,
    ) -> Option<Compound> {
        if self.kind == StandaloneKind::CardboardBox {
            CardboardBoxState::build_update_tag(event.entity.nbt())
        } else {
            None
        }
    }

    fn set_removed(&self, _: &mut dyn LevelRandomHost, event: &mut mod_api::SetRemovedEvent) {
        if matches!(
            self.kind,
            StandaloneKind::SecurityDesk | StandaloneKind::ModificationStation
        ) {
            mekanism_tile::gui_interaction::remove(event.block_entity);
        }
    }
}

// ============================================================================================
// The capability handlers over a tile's containers
// ============================================================================================

/// An energy cube's [`mod_api::ENERGY`] handler over its own container
/// (`Capabilities.ENERGY` on `TileEntityEnergyCube`).
pub struct EnergyCubeHandler {
    container: Arc<EnergyCubeEnergyContainer>,
}

impl EnergyCubeHandler {
    /// The handler over `container`.
    pub const fn new(container: Arc<EnergyCubeEnergyContainer>) -> Self {
        Self { container }
    }

    /// The container behind the handler, for the tile's own reads.
    pub const fn container(&self) -> &Arc<EnergyCubeEnergyContainer> {
        &self.container
    }
}

impl mod_api::EnergyHandler for EnergyCubeHandler {
    fn amount(&self, _host: &mut dyn ServerHost) -> i64 {
        self.container.amount_as_long()
    }

    fn capacity(&self, _host: &mut dyn ServerHost) -> i64 {
        self.container.capacity_as_long()
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let asked = amount.min(i32::MAX as u32) as i32;
        self.container
            .insert_energy(asked, host, tx, AutomationType::External)
            .map(|went| went.max(0) as u32)
            .map_err(EnergyTransferError::into_transaction_error)
    }

    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        let asked = amount.min(i32::MAX as u32) as i32;
        self.container
            .extract_energy(asked, host, tx, AutomationType::External)
            .map(|went| went.max(0) as u32)
            .map_err(EnergyTransferError::into_transaction_error)
    }
}

/// A one-container [`mod_api::ResourceHandler`] over a chemical or fluid tank
/// (`Capabilities.CHEMICAL` on `TileEntityChemicalTank`, `Capabilities.FLUID` on
/// `TileEntityFluidTank`).
pub struct TankHandler<R, C> {
    container: Arc<C>,
    _resource: std::marker::PhantomData<fn() -> R>,
}

impl<R, C> TankHandler<R, C> {
    /// The handler over `container`.
    pub const fn new(container: Arc<C>) -> Self {
        Self {
            container,
            _resource: std::marker::PhantomData,
        }
    }

    /// The container behind the handler.
    pub const fn container(&self) -> &Arc<C> {
        &self.container
    }
}

impl<R, C> mod_api::ResourceHandler<R> for TankHandler<R, C>
where
    R: Clone + PartialEq + Send + Sync + 'static,
    C: ResourceContainer<R> + Send + Sync + 'static,
{
    fn size(&self, _host: &mut dyn ServerHost) -> usize {
        1
    }

    fn resource(&self, _host: &mut dyn ServerHost, index: usize) -> Option<R> {
        if index != 0 {
            return None;
        }
        self.container.resource()
    }

    fn amount(&self, _host: &mut dyn ServerHost, index: usize) -> i64 {
        if index != 0 {
            return 0;
        }
        self.container.amount_as_long()
    }

    fn capacity(&self, host: &mut dyn ServerHost, index: usize, resource: Option<&R>) -> i64 {
        if index != 0 {
            return 0;
        }
        self.container.capacity_as_long(host as &dyn Host, resource)
    }

    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &R,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        if index != 0 || amount == 0 {
            return Ok(0);
        }
        let asked = amount.min(i32::MAX as u32) as i32;
        self.container
            .insert(resource, asked, host, tx, AutomationType::External)
            .map(|went| went.max(0) as u32)
            .map_err(TransferError::into_transaction_error)
    }

    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &R,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        if index != 0 || amount == 0 {
            return Ok(0);
        }
        let asked = amount.min(i32::MAX as u32) as i32;
        self.container
            .extract(resource, asked, host, tx, AutomationType::External)
            .map(|went| went.max(0) as u32)
            .map_err(TransferError::into_transaction_error)
    }
}

impl StandaloneTile {
    /// The tile's energy handler, when it has an energy container.
    pub fn energy_handler(&self) -> Option<EnergyCubeHandler> {
        self.energy
            .as_ref()
            .map(|container| EnergyCubeHandler::new(Arc::clone(container)))
    }

    /// The tile's chemical handler, when it has a chemical tank.
    pub fn chemical_handler(
        &self,
    ) -> Option<TankHandler<ChemicalResource, ChemicalTankChemicalTank>> {
        self.chemical
            .as_ref()
            .map(|tank| TankHandler::new(Arc::clone(tank)))
    }

    /// The tile's fluid handler, when it has a fluid tank.
    pub fn fluid_handler(&self) -> Option<TankHandler<mod_api::FluidResource, FluidTankFluidTank>> {
        self.fluid
            .as_ref()
            .map(|tank| TankHandler::new(Arc::clone(tank)))
    }

    /// The chargepad's side-gated [`mod_api::ENERGY`] handler (`RelativeSide::Back` and
    /// `RelativeSide::Bottom` only, `TileEntityChargepad.java:52-55`).
    pub fn chargepad_energy_handler(
        &self,
        facing: Direction,
        side: Option<Direction>,
    ) -> Option<ProxyEnergyHandler> {
        let container = self.chargepad.as_ref()?;
        chargepad::energy_handler(Arc::clone(container), facing, side)
    }

    /// The waste barrel's side-gated [`CHEMICALS`] handler (top/bottom/un-sided only,
    /// `TileEntityRadioactiveWasteBarrel.java:53-59`).
    pub fn waste_handler(
        &self,
        side: Option<Direction>,
    ) -> Option<TankHandler<ChemicalResource, StackedWasteBarrel>> {
        if !waste_barrel::accepts_chemical_side(side) {
            return None;
        }
        self.waste
            .as_ref()
            .map(|tank| TankHandler::new(Arc::clone(tank)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::chemical::ids as chem_ids;
    use mekanism_api::fluid::FluidResource;
    use mekanism_blocks::attribute::constants::{ACTIVE, REDSTONE};
    use mekanism_components::{BlockData, SavedBlockState};
    use mod_api::prelude::ItemsHost;
    use mod_api::testing::FakeHost;
    use mod_api::{EnergyHandler, Identifier, JavaString, ResourceHandler, Tag};

    /// A block type the tests declare out of the core mod's table (which this crate does not
    /// depend on): the id `part.rs` reads is all a tile's facts come from.
    fn block(id: &'static str) -> &'static BlockType {
        static TABLE: std::sync::LazyLock<Vec<BlockType>> = std::sync::LazyLock::new(|| {
            let active_tile = |name: &'static str, desc: &'static str| {
                let mut block = BlockType::tile(name, desc).named(name);
                block.add(ACTIVE);
                block
            };
            vec![
                BlockType::tile("mekanism:basic_bin", "description.mekanism.bin")
                    .named("mekanism:basic_bin"),
                BlockType::tile(
                    "mekanism:basic_energy_cube",
                    "description.mekanism.energy_cube",
                )
                .named("mekanism:basic_energy_cube"),
                BlockType::tile(
                    "mekanism:basic_chemical_tank",
                    "description.mekanism.chemical_tank",
                )
                .named("mekanism:basic_chemical_tank"),
                BlockType::tile(
                    "mekanism:basic_fluid_tank",
                    "description.mekanism.fluid_tank",
                )
                .named("mekanism:basic_fluid_tank"),
                active_tile(
                    "mekanism:radioactive_waste_barrel",
                    "description.mekanism.radioactive_waste_barrel",
                ),
                active_tile("mekanism:chargepad", "description.mekanism.chargepad"),
                {
                    let mut alarm = active_tile(
                        "mekanism:industrial_alarm",
                        "description.mekanism.industrial_alarm",
                    );
                    alarm.add(REDSTONE);
                    alarm
                },
                BlockType::tile(
                    "mekanism:cardboard_box",
                    "description.mekanism.cardboard_box",
                )
                .named("mekanism:cardboard_box"),
            ]
        });
        TABLE
            .iter()
            .find(|block| block.id() == id)
            .expect("a declared test block")
    }

    /// `MekanismBlocks`' standalone ids, and the tiers their tiered families carry
    /// (`registerTieredBlock`'s `<tier>_<family>` prefix).
    #[test]
    fn kind_of_names_java_standalone_blocks_and_tiers() {
        for (name, tier) in [
            ("basic", BaseTier::Basic),
            ("advanced", BaseTier::Advanced),
            ("elite", BaseTier::Elite),
            ("ultimate", BaseTier::Ultimate),
            ("creative", BaseTier::Creative),
        ] {
            for (family, kind) in TIERED_KINDS {
                let id = format!("mekanism:{name}_{family}");
                assert_eq!(kind_of(&id), Some((kind, tier)), "{id}");
            }
        }
        assert_eq!(
            kind_of("mekanism:radioactive_waste_barrel"),
            Some((StandaloneKind::WasteBarrel, BaseTier::Basic))
        );
        assert_eq!(
            kind_of("mekanism:laser_tractor_beam"),
            Some((StandaloneKind::LaserTractorBeam, BaseTier::Basic))
        );
        // A machine or a teleporter is not a standalone tile, and so is nothing else.
        for id in [
            "mekanism:enrichment_chamber",
            "mekanism:teleporter",
            "mekanism:bounding_block",
            "minecraft:furnace",
        ] {
            assert_eq!(kind_of(id), None, "{id}");
        }
    }

    /// An energy cube's handler is over the tile's own container: what it takes is what the tile
    /// reads, and the tier's configured capacity is the cube's.
    #[test]
    fn an_energy_cubes_handler_shares_its_containers_storage() {
        let tile = StandaloneTile::isolated(
            StandaloneKind::EnergyCube,
            BaseTier::Basic,
            block("mekanism:basic_energy_cube"),
        );
        let handler = tile.energy_handler().expect("a cube publishes energy");
        let mut host = FakeHost::new();
        let capacity = handler.capacity(&mut host);
        // `tierConfig.energyCubes.basic` in `Mekanism/tiers.toml`.
        assert_eq!(capacity, 5_000);
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(handler.insert(host, tx, 1_000).unwrap(), 1_000);
            Ok(())
        })
        .unwrap();
        assert_eq!(
            tile.energy().expect("the container").amount_as_long(),
            1_000,
            "the handler writes the container the tick reads"
        );
        assert_eq!(handler.amount(&mut host), 1_000);
    }

    /// A chemical tank's handler fronts the tile's own one tank: a single index, the tier's
    /// capacity, and whatever the container holds -- what the handler reads is what the tile
    /// writes.
    ///
    /// The insert path itself is not exercised here: a tank validates a chemical through its
    /// attribute data map, and `FakeHost` answers no data maps (`docs/gaps/port-w19.md`). The
    /// contents go in through the container's own `set_contents_parts`, which is the write
    /// `ChemicalUtils.dump` makes.
    #[test]
    fn a_chemical_tanks_handler_is_its_one_tank() {
        let tile = StandaloneTile::isolated(
            StandaloneKind::ChemicalTank,
            BaseTier::Basic,
            block("mekanism:basic_chemical_tank"),
        );
        let handler = tile.chemical_handler().expect("a tank publishes chemicals");
        let mut host = FakeHost::new();
        let hydrogen = ChemicalResource::parse(chem_ids::HYDROGEN).expect("a gas");
        assert_eq!(handler.size(&mut host), 1);
        // `tierConfig.chemicalTanks.basic`: 64 buckets.
        assert_eq!(handler.capacity(&mut host, 0, None), 64_000);
        // One index: nothing beyond it answers, and an empty tank holds nothing.
        assert_eq!(handler.capacity(&mut host, 1, None), 0);
        assert_eq!(handler.resource(&mut host, 0), None);

        let tank = tile.chemical().expect("the tank");
        host.transaction(|host, tx| -> Result<(), ()> {
            tank.set_contents_parts(Some(hydrogen.clone()), 300, Some((host, tx)))
                .expect("the container takes a chemical without an insert");
            Ok(())
        })
        .unwrap();
        assert_eq!(handler.amount(&mut host, 0), 300);
        assert_eq!(handler.resource(&mut host, 0), Some(hydrogen));
        assert!(
            Arc::ptr_eq(handler.container(), tank),
            "the handler is over the tank the tile ticks"
        );
    }

    /// ResourceUtils.emit debits the source in the same transaction as the destination.
    #[test]
    fn chemical_emission_debits_only_what_reaches_the_neighbour() {
        use mekanism_api::chemical::BasicChemicalTank;
        let mut host = FakeHost::new();
        let gas = ChemicalResource::parse(chem_ids::HYDROGEN).unwrap();
        let source = BasicChemicalTank::create_all_valid(100, None).unwrap();
        source
            .set_contents_parts(Some(gas.clone()), 3, None)
            .unwrap();
        let target = TankHandler::new(Arc::new(
            BasicChemicalTank::create_all_valid(100, None).unwrap(),
        ));
        let rollback = host.transaction(|host, _| {
            emit_from(host, &target, &source, &gas, 4, [0, 64, 0]);
            assert_eq!((source.amount_as_long(), target.amount(host, 0)), (0, 3));
            Err::<(), _>(())
        });
        assert!(rollback.is_err());
        assert_eq!(
            (source.amount_as_long(), target.amount(&mut host, 0)),
            (3, 0)
        );
        emit_from(&mut host, &target, &source, &gas, 2, [0, 64, 0]);
        assert_eq!(
            (source.amount_as_long(), target.amount(&mut host, 0)),
            (1, 2)
        );
    }

    /// A fluid tank's handler is its one tank, at the tier's configured capacity.
    #[test]
    fn a_fluid_tanks_handler_is_its_one_tank() {
        let tile = StandaloneTile::isolated(
            StandaloneKind::FluidTank,
            BaseTier::Basic,
            block("mekanism:basic_fluid_tank"),
        );
        let handler = tile.fluid_handler().expect("a tank publishes fluids");
        let mut host = FakeHost::new();
        assert_eq!(handler.size(&mut host), 1);
        // `tierConfig.fluidTanks.basic`: 32 buckets.
        assert_eq!(handler.capacity(&mut host, 0, None), 32_000);
    }

    /// `writeSustainedData`/`readSustainedData` keep the dump mode under Mekanism's key, and a
    /// fresh tank dumps nothing (`IDLE`).
    #[test]
    fn a_chemical_tanks_dump_mode_round_trips_under_mekanisms_key() {
        let mut tile = StandaloneTile::isolated(
            StandaloneKind::ChemicalTank,
            BaseTier::Basic,
            block("mekanism:basic_chemical_tank"),
        );
        assert_eq!(tile.dump_mode(), GasMode::Idle);
        assert!(tile.set_dump_mode(GasMode::DumpingExcess));
        let mut tag = Compound::new();
        tile.save(&mut tag);
        assert_eq!(
            tag.get(&JavaString::from(
                mekanism_api::serialization_constants::DUMP_MODE
            )),
            Some(&Tag::String("dumping_excess".into())),
            "the key and the name Mekanism saves"
        );

        let mut reloaded = StandaloneTile::isolated(
            StandaloneKind::ChemicalTank,
            BaseTier::Basic,
            block("mekanism:basic_chemical_tank"),
        );
        reloaded.load(&tag);
        assert_eq!(reloaded.dump_mode(), GasMode::DumpingExcess);
    }

    /// The barrel's decay counter is saved under `progress` and decays one mB every
    /// `radioactiveWasteBarrelProcessTicks` game ticks, once per tick
    /// (`TileEntityRadioactiveWasteBarrel.onUpdateServer`).
    #[test]
    fn a_waste_barrels_counter_decays_every_process_ticks() {
        let mut tile = StandaloneTile::isolated(
            StandaloneKind::WasteBarrel,
            BaseTier::Basic,
            block("mekanism:radioactive_waste_barrel"),
        );
        let (decay, process_ticks) = WasteBarrelState::config();
        assert_eq!((decay, process_ticks), (1, 20), "Mekanism's defaults");

        let mut decayed = 0;
        for tick in 1..=(process_ticks + 1) {
            let step = tile.waste_state_mut().tick(i64::from(tick), false, false);
            decayed += step.decay;
            if tick < process_ticks {
                assert_eq!(step.decay, 0, "tick {tick} is before the counter");
            }
        }
        assert_eq!(decayed, 1, "one decay in twenty-one ticks");

        let mut tag = Compound::new();
        tile.save(&mut tag);
        assert_eq!(
            tag.get(&JavaString::from(
                mekanism_api::serialization_constants::PROGRESS
            )),
            Some(&Tag::Int(1)),
            "the counter after one decay"
        );
    }

    /// `TileEntityMekanism.saveAdditional` through the part: a tank's contents are written into
    /// the block entity's compound under `fluid_tanks` and a placed tank reads them back
    /// (`ContainerType.FLUID`), so a broken tank's item keeps its fluid.
    #[test]
    fn a_saved_tank_keeps_its_contents_through_the_part() {
        let tile = StandaloneTile::isolated(
            StandaloneKind::FluidTank,
            BaseTier::Basic,
            block("mekanism:basic_fluid_tank"),
        );
        let tank = tile.fluid().expect("a tank publishes fluids");
        let water = FluidResource::of(&mod_api::FluidStack {
            fluid: mod_api::FluidIdentity::of_name("minecraft:water").expect("a named fluid"),
            amount: 1,
            components: None,
        });
        tank.set_contents_parts(Some(water.clone()), 12_345, None)
            .expect("the tank takes a stored amount");
        let mut tag = Compound::new();
        tile.save(&mut tag);
        assert!(
            tag.get(&JavaString::from(COMPONENTS))
                .and_then(|components| match components {
                    Tag::Compound(fields) => fields.get(&JavaString::from(FLUIDS_COMPONENT)),
                    _ => None,
                })
                .is_some(),
            "the contents ride in the block entity's component patch"
        );

        let mut placed = StandaloneTile::isolated(
            StandaloneKind::FluidTank,
            BaseTier::Basic,
            block("mekanism:basic_fluid_tank"),
        );
        placed.load(&tag);
        let restored = placed.fluid().expect("a tank publishes fluids");
        assert_eq!(restored.resource(), Some(water));
        assert_eq!(restored.amount_as_long(), 12_345);
    }

    /// `getRedstoneLevel` through the part: the bin reads its one slot
    /// (`TileEntityMekanism.java:1138-1146`) and the chemical tank its own tank
    /// (`TileEntityChemicalTank.java:138-140`), both in the vanilla 0..=15 scale.
    #[test]
    fn the_bin_and_chemical_tank_answer_their_comparator_through_the_part() {
        let mut host = FakeHost::new();
        let ingot = mod_api::Identifier::parse("minecraft:iron_ingot").expect("a valid item id");
        host.registries
            .resolve_items([ingot.clone()])
            .expect("the item resolves");
        let key = host.item_key(&ingot).expect("a resolved item");
        let resource = ItemResource::of(&mod_api::ItemStack::new(key, 1).expect("a stack"));

        let mut bin_tile = StandaloneTile::isolated(
            StandaloneKind::Bin,
            BaseTier::Basic,
            block("mekanism:basic_bin"),
        );
        let bin = bin_tile.bin().expect("a bin");
        bin.slot()
            .set_contents_parts(Some(resource), 2_048, None)
            .expect("the bin takes a stored amount");
        // Half of the basic bin's 4,096: `floor(0.5 * 14) + 1`.
        assert_eq!(bin_tile.read_comparator_level(&mut host), 8);

        let mut tank_tile = StandaloneTile::isolated(
            StandaloneKind::ChemicalTank,
            BaseTier::Basic,
            block("mekanism:basic_chemical_tank"),
        );
        let hydrogen = ChemicalResource::parse(chem_ids::HYDROGEN).expect("a gas");
        tank_tile
            .chemical()
            .expect("a tank")
            .set_contents_parts(Some(hydrogen), 32_000, None)
            .expect("the tank takes a stored amount");
        // Half of the basic tank's 64,000 mB.
        assert_eq!(tank_tile.read_comparator_level(&mut host), 8);
    }

    #[test]
    fn chargepad_energy_handler_and_validated_save_load() {
        let tile = StandaloneTile::isolated(
            StandaloneKind::Chargepad,
            BaseTier::Basic,
            block("mekanism:chargepad"),
        );
        // Facing North -> Back is South, Bottom is Down.
        assert!(
            tile.chargepad_energy_handler(Direction::North, Some(Direction::South))
                .is_some()
        );
        assert!(
            tile.chargepad_energy_handler(Direction::North, Some(Direction::Down))
                .is_some()
        );
        assert!(
            tile.chargepad_energy_handler(Direction::North, Some(Direction::North))
                .is_none()
        );
        assert!(
            tile.chargepad_energy_handler(Direction::North, Some(Direction::Up))
                .is_none()
        );

        let mut host = FakeHost::new();
        let handler = tile
            .chargepad_energy_handler(Direction::North, Some(Direction::Down))
            .expect("bottom input handler");
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(handler.insert(host, tx, 2_000).unwrap(), 2_000);
            Ok(())
        })
        .unwrap();
        assert_eq!(tile.chargepad_energy().unwrap().amount_as_long(), 2_000);

        let mut saved = Compound::new();
        tile.save(&mut saved);
        let mut restored = StandaloneTile::isolated(
            StandaloneKind::Chargepad,
            BaseTier::Basic,
            block("mekanism:chargepad"),
        );
        restored.try_load(&saved).expect("valid chargepad save");
        assert_eq!(restored.chargepad_energy().unwrap().amount_as_long(), 2_000);

        // Malformed components tag rejects without losing prior stored energy.
        let mut bad = Compound::new();
        let mut comps = Compound::new();
        comps.insert(JavaString::from(ENERGY_COMPONENT), Tag::Long(-5));
        bad.insert(JavaString::from(COMPONENTS), Tag::Compound(comps));
        assert_eq!(
            restored.try_load(&bad),
            Err(StandaloneLoadError::Chargepad(
                ChargepadLoadError::NegativeEnergy(-5)
            ))
        );
        assert_eq!(restored.chargepad_energy().unwrap().amount_as_long(), 2_000);
    }

    #[test]
    fn industrial_alarm_delay_and_rejected_load_retention() {
        let mut tile = StandaloneTile::isolated(
            StandaloneKind::IndustrialAlarm,
            BaseTier::Basic,
            block("mekanism:industrial_alarm"),
        );
        assert_eq!(
            tile.deactivation_delay(),
            industrial_alarm::DEACTIVATION_DELAY
        );
        assert_eq!(tile.apply_alarm_power(true), ActiveUpdate::Write(true));
        assert!(tile.alarm().is_active());

        let mut saved = Compound::new();
        tile.save(&mut saved);
        let mut restored = StandaloneTile::isolated(
            StandaloneKind::IndustrialAlarm,
            BaseTier::Basic,
            block("mekanism:industrial_alarm"),
        );
        restored.try_load(&saved).expect("valid alarm save");
        assert!(restored.alarm().is_active());

        let mut bad = Compound::new();
        bad.insert(
            JavaString::from(mekanism_api::serialization_constants::UPDATE_DELAY),
            Tag::Int(-2),
        );
        assert_eq!(
            restored.try_load(&bad),
            Err(StandaloneLoadError::IndustrialAlarm(
                AlarmLoadError::InvalidUpdateDelay
            ))
        );
        assert!(restored.alarm().is_active(), "prior alarm state retained");
    }

    #[test]
    fn waste_barrel_side_gating_toggle_and_validated_save_load() {
        let mut tile = StandaloneTile::isolated(
            StandaloneKind::WasteBarrel,
            BaseTier::Basic,
            block("mekanism:radioactive_waste_barrel"),
        );
        assert_eq!(tile.deactivation_delay(), waste_barrel::DEACTIVATION_DELAY);
        assert!(tile.waste_handler(Some(Direction::Up)).is_some());
        assert!(tile.waste_handler(Some(Direction::Down)).is_some());
        assert!(tile.waste_handler(None).is_some());
        assert!(tile.waste_handler(Some(Direction::North)).is_none());

        assert!(tile.toggle_waste_barrel_active());
        assert!(!tile.toggle_waste_barrel_active());

        let waste = ChemicalResource::parse("mekanism:nuclear_waste").unwrap();
        tile.waste()
            .unwrap()
            .set_contents_parts(Some(waste.clone()), 1_500, None)
            .unwrap();
        tile.waste_state_mut().tick(1, false, false);

        let mut saved = Compound::new();
        tile.save(&mut saved);
        let mut restored = StandaloneTile::isolated(
            StandaloneKind::WasteBarrel,
            BaseTier::Basic,
            block("mekanism:radioactive_waste_barrel"),
        );
        restored.try_load(&saved).expect("valid waste barrel save");
        assert_eq!(restored.waste().unwrap().resource(), Some(waste.clone()));
        assert_eq!(restored.waste().unwrap().amount_as_long(), 1_500);
        assert_eq!(restored.waste_state().process_ticks, 1);

        // Malformed progress rejects without mutating progress or tank contents.
        let mut bad = Compound::new();
        bad.insert(
            JavaString::from(mekanism_api::serialization_constants::PROGRESS),
            Tag::Int(-9),
        );
        assert_eq!(
            restored.try_load(&bad),
            Err(StandaloneLoadError::WasteBarrel(
                WasteBarrelLoadError::InvalidProgress
            ))
        );
        assert_eq!(restored.waste_state().process_ticks, 1);
        assert_eq!(restored.waste().unwrap().amount_as_long(), 1_500);
    }

    #[test]
    fn cardboard_box_save_load_and_rejected_load_retention() {
        let mut tile = StandaloneTile::isolated(
            StandaloneKind::CardboardBox,
            BaseTier::Basic,
            block("mekanism:cardboard_box"),
        );
        let mut be = Compound::new();
        be.insert(
            JavaString::from("id"),
            Tag::String("minecraft:chest".into()),
        );
        let data = BlockData::new(
            SavedBlockState::of(Identifier::parse("minecraft:chest").unwrap()),
            Some(be),
        );
        tile.cardboard_mut().set_data(Some(data.clone()));

        let mut saved = Compound::new();
        tile.save(&mut saved);

        let mut restored = StandaloneTile::isolated(
            StandaloneKind::CardboardBox,
            BaseTier::Basic,
            block("mekanism:cardboard_box"),
        );
        restored.try_load(&saved).expect("valid cardboard box save");
        assert_eq!(restored.cardboard().data(), Some(&data));

        // Malformed block_data rejects without overwriting prior BlockData.
        let mut bad = Compound::new();
        let mut comps = Compound::new();
        comps.insert(
            JavaString::from(crate::cardboard_box::BLOCK_DATA),
            Tag::Int(7),
        );
        bad.insert(JavaString::from(COMPONENTS), Tag::Compound(comps));
        assert_eq!(
            restored.try_load(&bad),
            Err(StandaloneLoadError::CardboardBox(
                CardboardLoadError::InvalidBlockDataTag
            ))
        );
        assert_eq!(restored.cardboard().data(), Some(&data));
    }
}
