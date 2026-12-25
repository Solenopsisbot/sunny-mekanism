// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Production laser, laser amplifier, and laser tractor beam lifecycle and entity traversal
//! (`TileEntityBasicLaser.java`, `TileEntityLaser.java`, `TileEntityLaserAmplifier.java`,
//! `TileEntityLaserTractorBeam.java`, `ItemMekaSuitArmor.java:270-273`).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityLaser` (`:12-33`) | [`LaserKind::Laser`], `MachineEnergyContainer::input` on `BACK_ONLY` |
//! | `TileEntityLaserAmplifier` (`:47-290`) | [`LaserKind::Amplifier`], `LASER_RECEPTOR`, redstone/comparator [`LaserBlockPart`], GUI interactions |
//! | `TileEntityLaserTractorBeam` (`:50-210`) | [`LaserKind::TractorBeam`], `LASER_RECEPTOR`, 27-slot engine container + XP containment |
//! | `ItemMekaSuitArmor.attachCapabilities` (`:270-273`) | [`register_item_capabilities`] (`mekanism:laser_dissipation`) |
//! | `MekanismCriteriaTriggers.BLOCK_LASER` / `DAMAGE` | [`crate::criteria::block_laser`] / [`crate::criteria::damage`] |

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};

use crate::ReportError as _;
use crate::content::{
    MachineMenu,
    storage::{self, MachineStorageLayout},
};
use mekanism_api::energy::{EnergyContainer, EnergyTransferError};
use mekanism_api::lasers::{LASER_DISSIPATION, LASER_RECEPTOR, LaserReceptor};
use mekanism_api::resource::ResourceContainer;
use mekanism_api::upgrade::ids as upgrade_ids;
use mekanism_api::{AutomationType, ContentsListener, RelativeSide, serialization_constants};
use mekanism_blocks::content::blocktype::BlockType;
use mekanism_capabilities::energy::{
    BasicEnergyContainer, MachineEnergyContainer, VariableCapacityEnergyContainer, always_true,
    internal_only, not_external,
};
use mekanism_capabilities::holder::single::BasicSingleHolder;
use mekanism_capabilities::proxy::ProxyEnergyHandler;
use mekanism_config::MekanismConfig;
use mekanism_gear::item::mekasuit::MekaSuitPart;
use mekanism_inventory::slot::{BasicInventorySlot, ContainerSlotType, OutputInventorySlot};
use mekanism_machines::base::{EnergyTile, SharedTicks, Upgrades, energy_attribute};
use mekanism_network::to_client::misc::{HitBlockEffect, hit_block_effect_channel};
use mekanism_registration::BlockEntityRegister;
use mekanism_standalone::laser::amplifier::{AmplifierState, RedstoneOutput};
use mekanism_standalone::laser::tractor_beam::{
    SLOTS as TRACTOR_SLOTS, TractorBeamState, insert_into_collector, overflow_drop_spawn, pickup,
};
use mekanism_standalone::laser::{
    BeamCallbacks, BeamError, BeamOutcome, Digging, LASER_DAMAGE_TYPE, LaserDissipationHandler,
    LaserSettings, ShieldSettlementMode, finish_removed_block_effects, fire_beam,
};
use mekanism_standalone::part::{StandaloneKind, StandalonePart};
use mekanism_tile::component::MachineUpgrades;
use mekanism_tile::facts::TileFacts;
use mekanism_tile::gui_interaction::{self, GuiInteraction, InteractionOutcome, ordinal};
use mekanism_tile::state::SharedState;
use mod_api::{
    AttachmentDescriptor, AttachmentKey, BlockEntityOnLoadEvent, BlockEntityPart,
    BlockEntityPartState, BlockEntityRef, BlockEntitySaveAdditionalEvent, BlockEntitySideScope,
    BlockEntityTickEvent, BlockPos, BlockState, BlockUpdateFlags, ClipHit, Compound, Direction,
    Host, HostSide, HostTransaction, InvalidTransactionContext, ItemEntityRef, ItemResource,
    JavaString, LevelHost, LevelRef, ModContainer, NeighbourUpdate, OnChunkUnloadedEvent,
    PlayerContainerOpenEvent, PreRemoveSideEffectsEvent, Registrar, ServerHost, SetRemovedEvent,
    Tag, TransactionContext, TransactionError,
};

/// `MekanismBlocks.LASER`.
pub const LASER_ID: &str = "mekanism:laser";
/// `MekanismBlocks.LASER_AMPLIFIER`.
pub const AMPLIFIER_ID: &str = "mekanism:laser_amplifier";
/// `MekanismBlocks.LASER_TRACTOR_BEAM`.
pub const TRACTOR_BEAM_ID: &str = "mekanism:laser_tractor_beam";

/// Attachment key name for resident laser tiles.
pub const LASER_STATE_ATTACHMENT: &str = "mekanism:laser_resident";

/// `TileEntityLaserTractorBeam.getInitialInventory`: 27 output slots (indices `0..27`)
/// behind the 2 upgrade window slots (`laser_tractor_beam.json`: `slots: 29`, `results: [2..=28]`).
const TRACTOR_OUTPUTS: [usize; TRACTOR_SLOTS] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26,
];

/// Menu slot mapping for `laser_tractor_beam.json`: slots `0..2` are the upgrade window (`None`),
/// slots `2..29` map 1:1 to engine container indices `0..27`.
const TRACTOR_BLOCK_SLOTS: [Option<usize>; TRACTOR_SLOTS + 2] = [
    None,
    None,
    Some(0),
    Some(1),
    Some(2),
    Some(3),
    Some(4),
    Some(5),
    Some(6),
    Some(7),
    Some(8),
    Some(9),
    Some(10),
    Some(11),
    Some(12),
    Some(13),
    Some(14),
    Some(15),
    Some(16),
    Some(17),
    Some(18),
    Some(19),
    Some(20),
    Some(21),
    Some(22),
    Some(23),
    Some(24),
    Some(25),
    Some(26),
];

/// Menu metadata for `mekanism:laser_tractor_beam`.
pub static TRACTOR_MENU: MachineMenu = MachineMenu {
    block: TRACTOR_BEAM_ID,
    slots: TRACTOR_SLOTS + 2,
    inputs: &[],
    outputs: &TRACTOR_OUTPUTS,
};

/// Storage layout for `mekanism:laser_tractor_beam`.
pub static TRACTOR_LAYOUT: MachineStorageLayout =
    MachineStorageLayout::new(&TRACTOR_BLOCK_SLOTS, &[], &TRACTOR_OUTPUTS);

/// Wire ordinals for `TileEntityLaserAmplifier`'s GUI fields (`PacketGuiInteract.java`).
const INTERACT_SET_TIME: u16 = 48;
const INTERACT_MIN_THRESHOLD: u16 = 49;
const INTERACT_MAX_THRESHOLD: u16 = 50;

/// Which of the three laser block entities a [`ResidentLaser`] represents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaserKind {
    /// `TileEntityLaser`.
    Laser,
    /// `TileEntityLaserAmplifier`.
    Amplifier,
    /// `TileEntityLaserTractorBeam`.
    TractorBeam,
}

impl LaserKind {
    /// Maps a standalone kind to a laser kind, or `None` for non-laser standalone blocks.
    pub const fn from_standalone(kind: StandaloneKind) -> Option<Self> {
        match kind {
            StandaloneKind::Laser => Some(Self::Laser),
            StandaloneKind::LaserAmplifier => Some(Self::Amplifier),
            StandaloneKind::LaserTractorBeam => Some(Self::TractorBeam),
            _ => None,
        }
    }
}

/// The tile's concrete energy container (`TileEntityLaser` uses `MachineEnergyContainer`, while
/// `TileEntityLaserAmplifier` and `TileEntityLaserTractorBeam` use `VariableCapacityEnergyContainer`).
enum LaserEnergy {
    Machine(Arc<MachineEnergyContainer<EnergyTile>>),
    Variable(Arc<BasicEnergyContainer>),
}

impl LaserEnergy {
    fn as_container(&self) -> Arc<dyn EnergyContainer> {
        match self {
            Self::Machine(c) => Arc::clone(c) as Arc<dyn EnergyContainer>,
            Self::Variable(c) => Arc::clone(c) as Arc<dyn EnergyContainer>,
        }
    }

    fn amount_as_int(&self) -> i32 {
        self.amount_as_long()
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }

    fn amount_as_long(&self) -> i64 {
        match self {
            Self::Machine(c) => c.amount_as_long(),
            Self::Variable(c) => c.amount_as_long(),
        }
    }

    fn capacity_as_long(&self) -> i64 {
        match self {
            Self::Machine(c) => c.capacity_as_long(),
            Self::Variable(c) => c.capacity_as_long(),
        }
    }

    fn capacity_as_int(&self) -> i32 {
        self.capacity_as_long().min(i64::from(i32::MAX)) as i32
    }

    fn energy_per_tick(&self) -> Option<i32> {
        match self {
            Self::Machine(c) => Some(c.energy_per_tick()),
            Self::Variable(_) => None,
        }
    }
}

/// Live server-side state for one resident laser, amplifier, or tractor beam block entity.
pub struct ResidentLaser {
    kind: LaserKind,
    block_type: &'static BlockType,
    facts: TileFacts,
    state: SharedState,
    energy: LaserEnergy,
    amplifier: Mutex<AmplifierState>,
    tractor: Mutex<TractorBeamState>,
    tractor_slots: Vec<Arc<BasicInventorySlot>>,
    upgrades: Option<Arc<MachineUpgrades>>,
    digging: Mutex<Digging>,
    last_fired: AtomicI32,
    last_outcome: Mutex<Option<BeamOutcome>>,
    shield_mode: Mutex<ShieldSettlementMode>,
    dirty: Arc<AtomicBool>,
}

impl ResidentLaser {
    fn new(kind: LaserKind, block_type: &'static BlockType) -> Option<Self> {
        let dirty = Arc::new(AtomicBool::new(false));
        let mark_dirty = Arc::clone(&dirty);
        let listener: Arc<dyn ContentsListener> =
            Arc::new(move || mark_dirty.store(true, Ordering::Relaxed));

        let energy = match kind {
            LaserKind::Laser => {
                let tile = EnergyTile::new(
                    energy_attribute(block_type),
                    Upgrades::none(&[]),
                    Arc::new(SharedTicks::new(1)),
                );
                let container =
                    MachineEnergyContainer::input(Arc::new(tile), Some(Arc::clone(&listener)))
                        .reported("create laser energy container")?;
                LaserEnergy::Machine(Arc::new(container))
            }
            LaserKind::Amplifier => {
                // `TileEntityLaserAmplifier.java:69`: external extraction allowed, internal insert only.
                let container = VariableCapacityEnergyContainer::create_with_predicates(
                    || MekanismConfig::storage().laser_amplifier.get_or_default(),
                    always_true,
                    internal_only,
                    Some(Arc::clone(&listener)),
                )
                .reported("create laser amplifier energy container")?;
                LaserEnergy::Variable(Arc::new(container))
            }
            LaserKind::TractorBeam => {
                // `TileEntityLaserTractorBeam.java:63`: `notExternal` extract, `internalOnly` insert.
                let container = VariableCapacityEnergyContainer::create_with_predicates(
                    || {
                        MekanismConfig::storage()
                            .laser_tractor_beam
                            .get_or_default()
                    },
                    not_external,
                    internal_only,
                    Some(Arc::clone(&listener)),
                )
                .reported("create laser tractor beam energy container")?;
                LaserEnergy::Variable(Arc::new(container))
            }
        };

        let tractor_slots = if kind == LaserKind::TractorBeam {
            let mut slots = Vec::with_capacity(TRACTOR_SLOTS);
            // `TileEntityLaserTractorBeam.java:70-76`: 9 columns × 3 rows of OutputInventorySlot.
            for slot_x in 0..9 {
                for slot_y in 0..3 {
                    let slot = OutputInventorySlot::at(
                        Some(Arc::clone(&listener)),
                        8 + slot_x * 18,
                        16 + slot_y * 18,
                    );
                    let base = slot.base().clone();
                    base.set_slot_type(ContainerSlotType::Normal);
                    slots.push(base);
                }
            }
            slots
        } else {
            Vec::new()
        };

        let upgrades = if kind == LaserKind::TractorBeam {
            MachineUpgrades::new(block_type).map(Arc::new)
        } else {
            None
        };

        Some(Self {
            kind,
            block_type,
            facts: TileFacts::of(block_type, false),
            state: SharedState::empty(),
            energy,
            amplifier: Mutex::new(AmplifierState::new()),
            tractor: Mutex::new(TractorBeamState::new()),
            tractor_slots,
            upgrades,
            digging: Mutex::new(Digging::new()),
            last_fired: AtomicI32::new(0),
            last_outcome: Mutex::new(None),
            shield_mode: Mutex::new(ShieldSettlementMode::PreviewOnly),
            dirty,
        })
    }

    /// Which laser variant this resident implements.
    pub const fn kind(&self) -> LaserKind {
        self.kind
    }

    /// Shared handle to this tile's energy container.
    pub fn energy(&self) -> Arc<dyn EnergyContainer> {
        self.energy.as_container()
    }

    /// The energy amount fired on the most recent tick (`lastFired`).
    pub fn last_fired(&self) -> i32 {
        self.last_fired.load(Ordering::Relaxed)
    }

    /// Snapshot of the most recent [`BeamOutcome`], if a beam has fired.
    pub fn last_outcome(&self) -> Option<BeamOutcome> {
        self.last_outcome
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Snapshot of the amplifier state.
    pub fn amplifier_state(&self) -> AmplifierState {
        *self.amplifier.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Mutates the amplifier state (for tests or packet handlers) and marks dirty.
    pub fn edit_amplifier<R>(&self, f: impl FnOnce(&mut AmplifierState) -> R) -> R {
        let result = f(&mut self.amplifier.lock().unwrap_or_else(|p| p.into_inner()));
        self.dirty.store(true, Ordering::Relaxed);
        result
    }

    /// Snapshot of the tractor beam state.
    pub fn tractor_state(&self) -> TractorBeamState {
        *self.tractor.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Mutates the tractor beam state (e.g., popping experience) and marks dirty.
    pub fn edit_tractor<R>(&self, f: impl FnOnce(&mut TractorBeamState) -> R) -> R {
        let result = f(&mut self.tractor.lock().unwrap_or_else(|p| p.into_inner()));
        self.dirty.store(true, Ordering::Relaxed);
        result
    }

    /// The tractor beam's 27 collector slots (empty for Laser / Amplifier).
    pub fn tractor_slots(&self) -> &[Arc<BasicInventorySlot>] {
        &self.tractor_slots
    }

    /// The tractor beam's upgrade component, if present.
    pub fn upgrades(&self) -> Option<&Arc<MachineUpgrades>> {
        self.upgrades.as_ref()
    }

    /// Sets how this laser settles shields (`PreviewOnly` vs B6 `RequireEventAdjusted`).
    pub fn set_shield_mode(&self, mode: ShieldSettlementMode) {
        *self.shield_mode.lock().unwrap_or_else(|p| p.into_inner()) = mode;
    }

    /// Current digging progress snapshot.
    pub fn digging_state(&self) -> Digging {
        *self.digging.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Redstone signal emitted by an amplifier (`TileEntityLaserAmplifier.getRedstoneLevel`, `:108-113`).
    pub fn amplifier_redstone_level(&self) -> i32 {
        if self.kind != LaserKind::Amplifier {
            return 0;
        }
        let amp = self.amplifier.lock().unwrap_or_else(|p| p.into_inner());
        amp.redstone_level(self.energy.amount_as_int(), self.energy.capacity_as_long())
    }

    /// Comparator level for a tractor beam (`TileEntityMekanism.getRedstoneLevel` over 27 slots).
    pub fn tractor_comparator_level(&self, host: &dyn Host) -> i32 {
        if self.kind != LaserKind::TractorBeam {
            return 0;
        }
        let mut filled = 0.0_f32;
        let mut occupied = false;
        for slot in &self.tractor_slots {
            if !slot.is_empty() {
                occupied = true;
                let cap = slot.capacity_as_long(host, slot.resource().as_ref()).max(1);
                filled += (slot.amount_as_long() as f32) / (cap as f32);
            }
        }
        let ratio = filled / (self.tractor_slots.len() as f32);
        (ratio * 14.0).floor() as i32 + i32::from(occupied)
    }

    fn has_xp_containment(&self) -> bool {
        let installed = self.upgrades.as_ref().map_or(0, |u| {
            u.component().upgrades_of(upgrade_ids::XP_CONTAINMENT) as i32
        });
        let tractor = self.tractor.lock().unwrap_or_else(|p| p.into_inner());
        // `TileEntityLaserTractorBeam.java:105`: `xpContainmentUpgrade == null || getUpgrades(...) > 0`.
        tractor.has_xp_containment(false, self.upgrades.is_some(), installed)
    }

    fn to_fire(&self, can_function: bool) -> i32 {
        match self.kind {
            LaserKind::Laser => self.energy.energy_per_tick().unwrap_or(0),
            LaserKind::Amplifier => {
                let amp = self.amplifier.lock().unwrap_or_else(|p| p.into_inner());
                amp.to_fire(self.energy.amount_as_int(), can_function)
            }
            LaserKind::TractorBeam => self.energy.amount_as_int(),
        }
    }

    fn menu_data_slots(&self, powered: bool) -> Vec<i32> {
        let [high, low] = mekanism_menus::sync::split_long(self.energy.amount_as_long());
        let state = self.state.lock();
        let control = state.redstone.control_type() as i32;
        let was_powered = i32::from(state.redstone.was_powered(self.facts.supports_redstone));
        drop(state);
        match self.kind {
            // `laser_amplifier.json`: `data_slots: 10`.
            LaserKind::Amplifier => {
                let amp = self.amplifier.lock().unwrap_or_else(|p| p.into_inner());
                vec![
                    0,
                    control,
                    i32::from(powered),
                    was_powered,
                    high,
                    low,
                    amp.min_threshold(),
                    amp.max_threshold(),
                    amp.delay(),
                    amp.output_mode().ordinal() as i32,
                ]
            }
            // `laser_tractor_beam.json`: `data_slots: 9`.
            LaserKind::TractorBeam => {
                // Read XP containment before locking `self.tractor` (`has_xp_containment` locks it).
                let has_xp = self.has_xp_containment();
                let stored_xp = self
                    .tractor
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .stored_experience();
                vec![
                    0,
                    control,
                    i32::from(powered),
                    was_powered,
                    high,
                    low,
                    i32::from(has_xp),
                    stored_xp,
                    self.last_fired.load(Ordering::Relaxed),
                ]
            }
            LaserKind::Laser => Vec::new(),
        }
    }

    fn load_nbt(&self, host: &dyn Host, saved: &Compound) {
        self.state.lock().read(self.facts, saved);
        if let Some(Tag::Int(last)) =
            saved.get(&JavaString::from(serialization_constants::LAST_FIRED))
        {
            self.last_fired.store(*last, Ordering::Relaxed);
        }
        match &self.energy {
            LaserEnergy::Machine(c) => mekanism_components::read_single_from_nbt(
                saved,
                serialization_constants::ENERGY_CONTAINER,
                Some(c.as_ref()),
                |container, t| container.deserialize_tag(t),
            ),
            LaserEnergy::Variable(c) => mekanism_components::read_single_from_nbt(
                saved,
                serialization_constants::ENERGY_CONTAINER,
                Some(c.as_ref()),
                |container, t| container.deserialize_tag(t),
            ),
        }
        match self.kind {
            LaserKind::Amplifier => {
                let cap = self.energy.capacity_as_int();
                self.amplifier
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .read(saved, cap);
            }
            LaserKind::TractorBeam => {
                self.tractor
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .read(saved);
                if let Some(upgrades) = &self.upgrades {
                    upgrades.load_with_host(host, saved);
                }
            }
            LaserKind::Laser => {}
        }
    }

    fn save_nbt(&self, host: &dyn LevelHost, tag: &mut Compound) {
        self.state.lock().write(self.facts, tag);
        tag.insert(
            JavaString::from(serialization_constants::LAST_FIRED),
            Tag::Int(self.last_fired.load(Ordering::Relaxed)),
        );
        let energy_key = serialization_constants::ENERGY_CONTAINER;
        tag.remove(&JavaString::from(energy_key));
        match &self.energy {
            LaserEnergy::Machine(c) => mekanism_components::save_single_to_nbt(
                tag,
                energy_key,
                Some(c.as_ref()),
                |container, t| container.serialize_tag(t),
            ),
            LaserEnergy::Variable(c) => mekanism_components::save_single_to_nbt(
                tag,
                energy_key,
                Some(c.as_ref()),
                |container, t| container.serialize_tag(t),
            ),
        }
        match self.kind {
            LaserKind::Amplifier => {
                self.amplifier
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .write(tag);
            }
            LaserKind::TractorBeam => {
                self.tractor
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .write(tag);
                if let Some(upgrades) = &self.upgrades {
                    upgrades.save_with_host(host, tag);
                }
            }
            LaserKind::Laser => {}
        }
    }

    fn tick_server(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        state: BlockState,
    ) -> bool {
        let powered = level.has_neighbor_signal(host, pos);
        let can_function = {
            let mut shared = self.state.lock();
            shared
                .redstone
                .update_power(self.facts.supports_redstone, powered);
            shared
                .redstone
                .is_redstone_activated(self.facts.supports_redstone)
        };

        if let Some(upgrades) = &self.upgrades {
            upgrades.tick_server(host);
        }

        // `TileEntityLaserAmplifier.java:75-81`: reset emitting flag and advance delay counter.
        let (was_emitting, prev_redstone) = if self.kind == LaserKind::Amplifier {
            let mut amp = self.amplifier.lock().unwrap_or_else(|p| p.into_inner());
            let was = amp.emitting_redstone();
            let prev_lvl = self.state.lock().comparator.current_level();
            amp.begin_fire();
            amp.tick_counter();
            (was, prev_lvl)
        } else {
            (false, 0)
        };

        let facing = self
            .block_type
            .attributes()
            .facing(host as &dyn Host, state)
            .unwrap_or(Direction::North);
        let to_fire = self.to_fire(can_function);
        let mut fired_energy = 0;
        let mut outcome_opt: Option<BeamOutcome> = None;

        if to_fire > 0 {
            let settings = LaserSettings::from_config();
            let laser_usage = MekanismConfig::usage().laser.get_or_default();
            let shield_mode = *self.shield_mode.lock().unwrap_or_else(|p| p.into_inner());
            let mut digging_copy = *self.digging.lock().unwrap_or_else(|p| p.into_inner());
            let mut stored_xp_delta = 0_i32;
            let has_containment = self.has_xp_containment();

            #[derive(Debug)]
            enum FireAbort {
                InsufficientEnergy,
                Beam(BeamError),
            }

            let energy_container = self.energy.as_container();
            let tx_result = host.transaction(|host, tx| -> Result<BeamOutcome, FireAbort> {
                let extracted = energy_container
                    .extract_energy(to_fire, host, tx, AutomationType::Internal)
                    .map_err(|err| {
                        log::error!("mekanism-laser: extract_energy at {pos:?}: {err:?}");
                        FireAbort::InsufficientEnergy
                    })?;
                if extracted != to_fire {
                    return Err(FireAbort::InsufficientEnergy);
                }

                let mut callbacks = TileBeamCallbacks {
                    kind: self.kind,
                    origin: pos,
                    direction: facing,
                    tractor_slots: &self.tractor_slots,
                    has_containment,
                    xp_collected: &mut stored_xp_delta,
                };
                fire_beam(
                    host,
                    level,
                    pos,
                    facing,
                    to_fire,
                    settings,
                    laser_usage,
                    shield_mode,
                    &mut digging_copy,
                    tx,
                    &mut callbacks,
                )
                .map_err(FireAbort::Beam)
            });

            match tx_result {
                Ok(outcome) => {
                    *self.digging.lock().unwrap_or_else(|p| p.into_inner()) = digging_copy;
                    if stored_xp_delta > 0 {
                        let mut tractor = self.tractor.lock().unwrap_or_else(|p| p.into_inner());
                        let _ = tractor.contain_experience(stored_xp_delta, true);
                        self.dirty.store(true, Ordering::Relaxed);
                    }
                    fired_energy = to_fire;
                    outcome_opt = Some(outcome);
                }
                Err(TransactionError::Aborted(FireAbort::InsufficientEnergy)) => {}
                Err(TransactionError::Aborted(FireAbort::Beam(err))) => {
                    log::warn!("mekanism-laser: beam aborted at {pos:?}: {err}");
                }
                Err(other) => {
                    log::error!("mekanism-laser: beam transaction failed at {pos:?}: {other:?}");
                }
            }
        }

        // Fire P37 advancement criteria after commit (`TileEntityBasicLaser.java:178, 265`).
        if let Some(outcome) = &outcome_opt {
            for &player in &outcome.shield_blocked_players {
                if let Err(err) = crate::criteria::block_laser(host, player) {
                    log::error!(
                        "{} block_laser criterion for {}: {err:?}",
                        crate::LOG_TAG,
                        player.uuid()
                    );
                }
            }
            for &(player, hardcore_totem) in &outcome.damaged_players {
                if let Err(err) =
                    crate::criteria::damage(host, player, LASER_DAMAGE_TYPE, hardcore_totem)
                {
                    log::error!(
                        "{} damage criterion for {}: {err:?}",
                        crate::LOG_TAG,
                        player.uuid()
                    );
                }
            }
        }

        // `TileEntityBasicLaser.java:95-108`: active block state & lastFired tracking.
        let mut send_update = false;
        let prev_fired = self.last_fired.load(Ordering::Relaxed);
        let was_active = self
            .block_type
            .attributes()
            .is_active(host as &dyn Host, state);
        if fired_energy > 0 {
            if fired_energy != prev_fired || !was_active {
                self.last_fired.store(fired_energy, Ordering::Relaxed);
                if self.facts.is_activatable
                    && let Err(err) = level.set_block_property(
                        host,
                        pos,
                        "active",
                        "true",
                        BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                    )
                {
                    log::error!("mekanism-laser: set active=true at {pos:?}: {err:?}");
                }
                send_update = true;
            }
        } else if was_active || prev_fired != 0 {
            self.digging
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .reset();
            if was_active
                && self.facts.is_activatable
                && let Err(err) = level.set_block_property(
                    host,
                    pos,
                    "active",
                    "false",
                    BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                )
            {
                log::error!("mekanism-laser: set active=false at {pos:?}: {err:?}");
            }
            if prev_fired != 0 {
                self.last_fired.store(0, Ordering::Relaxed);
                send_update = true;
            }
        }

        // `TileEntityLaserAmplifier.java:83-90, 121-124`: redstone output and neighbor updates.
        if self.kind == LaserKind::Amplifier {
            let found_entity = outcome_opt.as_ref().is_some_and(|o| o.found_entity);
            let (now_emitting, mode, new_level) = {
                let mut amp = self.amplifier.lock().unwrap_or_else(|p| p.into_inner());
                if fired_energy > 0 {
                    amp.set_emitting_redstone(found_entity);
                }
                amp.end_fire();
                let lvl =
                    amp.redstone_level(self.energy.amount_as_int(), self.energy.capacity_as_long());
                (amp.emitting_redstone(), amp.output_mode(), lvl)
            };
            let level_changed = was_emitting != now_emitting
                || (mode == RedstoneOutput::EnergyContents && new_level != prev_redstone);
            if level_changed {
                {
                    let mut shared = self.state.lock();
                    shared.comparator.mark_dirty(true);
                    // `bool` indicates change; we already checked `level_changed` including entity detection.
                    let _ = shared.comparator.tick(true, false, || new_level);
                }
                if let Err(err) =
                    level.update_neighbors(host, pos, state, NeighbourUpdate::Neighbours)
                {
                    log::error!("mekanism-laser: notify amplifier neighbors at {pos:?}: {err:?}");
                }
                if let Err(err) =
                    level.update_neighbors(host, pos, state, NeighbourUpdate::OutputSignal)
                {
                    log::error!("mekanism-laser: notify amplifier comparator at {pos:?}: {err:?}");
                }
            }
        }

        *self.last_outcome.lock().unwrap_or_else(|p| p.into_inner()) = outcome_opt;
        self.state
            .lock()
            .redstone
            .end_tick(self.facts.supports_redstone);

        send_update
    }
}

/// Callbacks connecting [`fire_beam`] to tractor beam item collection, block-drop capture, and
/// `PacketHitBlockEffect` progress notifications.
struct TileBeamCallbacks<'a> {
    kind: LaserKind,
    origin: [i32; 3],
    direction: Direction,
    tractor_slots: &'a [Arc<BasicInventorySlot>],
    has_containment: bool,
    xp_collected: &'a mut i32,
}

impl BeamCallbacks for TileBeamCallbacks<'_> {
    fn handle_hit_item(
        &mut self,
        host: &mut dyn ServerHost,
        item: ItemEntityRef,
        tx: &TransactionContext,
    ) -> bool {
        if self.kind != LaserKind::TractorBeam {
            return false;
        }
        let Some(stack) = item.with_stack(host, |view| view.project()).flatten() else {
            return false;
        };
        let count = stack.count() as i32;
        if count <= 0 {
            return false;
        }
        let resource = ItemResource::of(&stack);
        let inserted = match insert_into_collector(self.tractor_slots, &resource, count, host, tx) {
            Ok(moved) => moved,
            Err(error) => {
                log::error!("mekanism-laser: collector insert failed: {error:?}");
                return false;
            }
        };
        let result = pickup(count, inserted);
        if result.discard {
            // `bool` reports whether the entity existed and was discarded.
            let _ = item.entity().discard(host);
            true
        } else {
            if result.inserted > 0 {
                let shrunk = stack.shrink(result.inserted as u32);
                if let Err(error) = item.set_stack(host, shrunk) {
                    log::error!("mekanism-laser: shrink item entity failed: {error:?}");
                }
            }
            false
        }
    }

    fn handle_break_block(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        hit: ClipHit,
        state: BlockState,
        tx: &TransactionContext,
    ) -> bool {
        if self.kind != LaserKind::TractorBeam {
            return match level.destroy_block(host, hit.block, true, None, None, false) {
                Ok(Some(_)) => true,
                Ok(None) => false,
                Err(error) => {
                    log::error!(
                        "mekanism-laser: destroy_block at {:?}: {error:?}",
                        hit.block
                    );
                    false
                }
            };
        }
        // `TileEntityLaserTractorBeam.java:115-159`: roll drops + XP once, contain XP if upgraded,
        // remove block, insert drops into the 27-slot collector, and pull overflow back along
        // `pos + facing * 2` toward `facing.opposite()`.
        let (drops, xp) = match level.collect_block_drops(host, hit.block, None, None, false) {
            Ok(Some(pair)) => pair,
            Ok(None) => return false,
            Err(error) => {
                log::error!(
                    "mekanism-laser: collect_block_drops at {:?}: {error:?}",
                    hit.block
                );
                return false;
            }
        };
        let xp_to_drop = if xp > 0 && self.has_containment {
            *self.xp_collected = self.xp_collected.saturating_add(xp as i32);
            0
        } else {
            xp as i32
        };
        if !level.remove_block(host, hit.block, false) {
            return false;
        }
        finish_removed_block_effects(host, level, hit.block, state, xp_to_drop);

        for drop in drops {
            let count = drop.count() as i32;
            if count <= 0 {
                continue;
            }
            let resource = ItemResource::of(&drop);
            let inserted =
                match insert_into_collector(self.tractor_slots, &resource, count, host, tx) {
                    Ok(moved) => moved,
                    Err(error) => {
                        log::error!("mekanism-laser: collector drop insert failed: {error:?}");
                        0
                    }
                };
            if inserted < count
                && let Some(leftover) = drop.shrink(inserted as u32)
            {
                let (spawn_pos, motion) = overflow_drop_spawn(self.origin, self.direction);
                if let Err(error) = level.spawn_item_with_motion(
                    host,
                    spawn_pos[0],
                    spawn_pos[1],
                    spawn_pos[2],
                    leftover,
                    motion,
                    10,
                ) {
                    log::error!("mekanism-laser: spawn tractor overflow drop failed: {error:?}");
                }
            }
        }
        true
    }

    fn on_dig_progress(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        face: Direction,
    ) {
        if let Some(channel) = hit_block_effect_channel() {
            let packet = HitBlockEffect {
                pos: BlockPos::new(pos[0], pos[1], pos[2]),
                direction: face,
                play_sound: false,
            };
            if let Err(error) = mekanism_network::utils::send_to_all_tracking(
                channel, host, level, packet.pos, &packet,
            ) {
                log::debug!("mekanism-laser: hit_block_effect send skipped: {error:?}");
            }
        }
    }
}

/// `ILaserReceptor` capability handle for `LaserAmplifier` and `LaserTractorBeam`
/// (`TileEntityLaserReceptor.java:11-26`).
struct LaserReceptorHandle {
    energy: Arc<dyn EnergyContainer>,
}

impl LaserReceptor for LaserReceptorHandle {
    fn receive_laser_energy(
        &self,
        host: &mut dyn ServerHost,
        energy: u32,
        tx: &TransactionContext,
    ) -> Result<u32, InvalidTransactionContext> {
        let clamped = i32::try_from(energy).unwrap_or(i32::MAX);
        match self
            .energy
            .insert_energy(clamped, host, tx, AutomationType::Internal)
        {
            Ok(accepted) => Ok(accepted.max(0) as u32),
            Err(EnergyTransferError::InvalidTransaction) => Err(InvalidTransactionContext),
            Err(error) => {
                log::error!("mekanism-laser: receptor receive_laser_energy failed: {error:?}");
                Ok(0)
            }
        }
    }

    fn can_lasers_dig(&self, _host: &mut dyn ServerHost) -> bool {
        false
    }
}

/// GUI interaction handler for `TileEntityLaserAmplifier` (`SET_TIME`, `MIN_THRESHOLD`,
/// `MAX_THRESHOLD`, `NEXT_MODE`, `PREVIOUS_MODE`, `NEXT_REDSTONE_CONTROL`, `PREVIOUS_REDSTONE_CONTROL`).
struct AmplifierGuiHandler {
    resident: Arc<ResidentLaser>,
}

impl GuiInteraction for AmplifierGuiHandler {
    fn consume(
        &self,
        _host: &mut dyn ServerHost,
        interaction: u16,
        extra: i32,
    ) -> InteractionOutcome {
        let cap = self.resident.energy.capacity_as_int();
        match interaction {
            INTERACT_SET_TIME => {
                if self.resident.edit_amplifier(|a| a.set_delay(extra)) {
                    self.resident.dirty.store(true, Ordering::Relaxed);
                }
                InteractionOutcome::Handled
            }
            INTERACT_MIN_THRESHOLD => {
                if self
                    .resident
                    .edit_amplifier(|a| a.set_min_threshold(extra, cap))
                {
                    self.resident.dirty.store(true, Ordering::Relaxed);
                }
                InteractionOutcome::Handled
            }
            INTERACT_MAX_THRESHOLD => {
                if self
                    .resident
                    .edit_amplifier(|a| a.set_max_threshold(extra, cap))
                {
                    self.resident.dirty.store(true, Ordering::Relaxed);
                }
                InteractionOutcome::Handled
            }
            ordinal::NEXT_MODE => {
                self.resident.edit_amplifier(|a| {
                    let next = a.output_mode().next();
                    let _ = a.set_output_mode(next);
                });
                InteractionOutcome::Handled
            }
            ordinal::PREVIOUS_MODE => {
                self.resident.edit_amplifier(|a| {
                    let prev = a.output_mode().previous();
                    let _ = a.set_output_mode(prev);
                });
                InteractionOutcome::Handled
            }
            ordinal::NEXT_REDSTONE_CONTROL => {
                use mekanism_api::incremental_enum::IncrementalEnum as _;
                let mut shared = self.resident.state.lock();
                let next = shared.redstone.control_type().next_matching(|_| true);
                if shared.redstone.set_control_type(
                    next,
                    self.resident.facts.supports_redstone,
                    |_| true,
                ) {
                    self.resident.dirty.store(true, Ordering::Relaxed);
                }
                InteractionOutcome::Handled
            }
            ordinal::PREVIOUS_REDSTONE_CONTROL => {
                use mekanism_api::incremental_enum::IncrementalEnum as _;
                let mut shared = self.resident.state.lock();
                let prev = shared.redstone.control_type().previous_matching(|_| true);
                if shared.redstone.set_control_type(
                    prev,
                    self.resident.facts.supports_redstone,
                    |_| true,
                ) {
                    self.resident.dirty.store(true, Ordering::Relaxed);
                }
                InteractionOutcome::Handled
            }
            _ => InteractionOutcome::Ignored,
        }
    }
}

type LaserState = Option<Arc<ResidentLaser>>;

static LASER_KEY: Mutex<Option<AttachmentKey<LaserState>>> = Mutex::new(None);

thread_local! {
    /// Key issued during the current thread's `Hooks::register` pass. Keeping a thread-local copy
    /// avoids cross-thread races when parallel unit tests install `Mekanism` simultaneously.
    static PASS_LASER_KEY: std::cell::RefCell<Option<AttachmentKey<LaserState>>> =
        const { std::cell::RefCell::new(None) };
}

fn current_laser_key() -> Option<AttachmentKey<LaserState>> {
    if let Some(key) = PASS_LASER_KEY.with(|cell| cell.borrow().clone()) {
        return Some(key);
    }
    LASER_KEY.lock().expect("laser key poisoned").clone()
}

/// Reads the live [`ResidentLaser`] attached to `entity`, if any.
pub fn resident_of(host: &dyn Host, entity: BlockEntityRef) -> Option<Arc<ResidentLaser>> {
    let key = current_laser_key()?;
    mod_api::read_state(host, entity, &key, |value| value.cloned().flatten())
        .reported("read laser resident")
        .flatten()
}

/// Separate block-level Part for redstone & comparator output on `LaserAmplifier` and
/// `LaserTractorBeam` (never attached as the BE Part, per Sunrise's single-attach rule).
#[derive(Clone, Debug)]
struct LaserBlockPart {
    part: LaserPart,
}

#[mod_api::sunrise_part]
impl mod_api::BlockPart for LaserBlockPart {
    fn use_without_item(
        &self,
        host: HostSide<'_>,
        event: &mut mod_api::UseWithoutItemEvent<'_>,
    ) -> Option<mod_api::InteractionResult> {
        use mod_api::InteractionResult;
        if !matches!(
            self.part.kind,
            LaserKind::Amplifier | LaserKind::TractorBeam
        ) {
            return None;
        }
        let HostSide::Server(host) = host else {
            return Some(InteractionResult::Success);
        };
        let player = host.player(event.click.player)?;
        if player.is_secondary_use_active(host) != Some(false) {
            return Some(InteractionResult::TryWithEmptyHand);
        }
        let level = player.level(host)?;
        let pos = event.click.pos;
        let entity = host.block_entity(level, pos)?;
        let [x, y, z] = pos;
        if !mekanism_security::security::block::can_access(
            host,
            player,
            level,
            BlockPos::new(x, y, z),
        ) {
            return Some(InteractionResult::Fail);
        }
        Some(match player.open_menu(host, entity) {
            Ok(true) => InteractionResult::Consume,
            Ok(false) => InteractionResult::Pass,
            Err(error) => {
                log::error!(
                    "{} opening {} at {pos:?}: {error:?}",
                    crate::LOG_TAG,
                    self.part.block_type.id()
                );
                InteractionResult::Fail
            }
        })
    }

    fn is_signal_source(&self, _level: &dyn LevelHost, event: &mut mod_api::IsSignalSourceEvent) {
        if self.part.kind == LaserKind::Amplifier {
            event.source = true;
        }
    }

    fn block_signal(&self, level: &dyn LevelHost, event: &mut mod_api::BlockSignalEvent) {
        if self.part.kind != LaserKind::Amplifier {
            return;
        }
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let Some(entity) = level.block_entity(pos) else {
            return;
        };
        if let Some(Some(resident)) = self
            .part
            .state_existing_in(level, entity, |v| v.cloned().flatten())
            .reported("read laser amplifier block signal")
        {
            event.signal = resident.amplifier_redstone_level();
        }
    }

    fn has_analog_output(&self, _level: &dyn LevelHost, event: &mut mod_api::HasAnalogOutputEvent) {
        if matches!(
            self.part.kind,
            LaserKind::Amplifier | LaserKind::TractorBeam
        ) {
            event.output = true;
        }
    }

    fn analog_output(
        &self,
        level: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::AnalogOutputEvent,
    ) {
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let Some(entity) = level.block_entity(pos) else {
            return;
        };
        if let Ok(Some(resident)) = self
            .part
            .state_existing_in(level, entity, |v| v.cloned().flatten())
        {
            event.output = match self.part.kind {
                LaserKind::Amplifier => resident.amplifier_redstone_level(),
                LaserKind::TractorBeam => level.container_signal(pos).unwrap_or(0),
                LaserKind::Laser => 0,
            };
        }
    }
}

/// Block entity Part owning `mekanism:laser`, `mekanism:laser_amplifier`, and
/// `mekanism:laser_tractor_beam`.
#[derive(Clone, Debug)]
struct LaserPart {
    kind: LaserKind,
    block_type: &'static BlockType,
    key: AttachmentKey<LaserState>,
    base: StandalonePart,
}

#[mod_api::sunrise_part]
impl mod_api::BlockPart for LaserPart {}

impl BlockEntityPartState for LaserPart {
    type Data = LaserState;

    fn state_key(&self) -> &AttachmentKey<Self::Data> {
        &self.key
    }
}

#[mod_api::sunrise_part]
impl BlockEntityPart for LaserPart {
    fn block_entity_on_load(&self, event: &mut BlockEntityOnLoadEvent<'_>) {
        self.base.block_entity_on_load(event);
        let BlockEntitySideScope::Server(scope) = &mut event.subject else {
            return;
        };
        let Some((entity, level, pos, saved, contents)) = scope.with_view(|view| {
            let contents = if self.kind == LaserKind::TractorBeam {
                (0..view.item_slots() as u32)
                    .map(|index| view.item_slot(index).and_then(|s| s.to_owned()))
                    .collect::<Vec<_>>()
            } else {
                Vec::new()
            };
            (
                view.handle(),
                view.level(),
                view.position(),
                view.nbt().clone(),
                contents,
            )
        }) else {
            return;
        };

        let Some(resident) = ResidentLaser::new(self.kind, self.block_type) else {
            return;
        };
        resident.load_nbt(scope.host() as &dyn Host, &saved);

        let powered = level.has_neighbor_signal(scope.host(), pos);
        let data_slots = resident.menu_data_slots(powered);
        if !data_slots.is_empty() {
            scope.with_view(|mut view| view.set_data_slots(&data_slots));
        }

        let resident = Arc::new(resident);
        if self.kind == LaserKind::TractorBeam {
            let upgrade_comp = resident
                .upgrades
                .as_ref()
                .map(|u| (**u.component()).clone());
            // Note: `register_machine` binds the 27 collector slots to the engine container indices
            // `0..27` and registers the 2 upgrade window slots under `MACHINE_SLOT_PROVIDER`.
            if !storage::register_machine(
                entity,
                TRACTOR_LAYOUT,
                resident.tractor_slots.clone(),
                &contents,
                upgrade_comp,
            ) {
                log::warn!(
                    "{} tractor beam at {pos:?} engine container width {} != {}",
                    crate::LOG_TAG,
                    contents.len(),
                    TRACTOR_SLOTS
                );
            }
        }
        if self.kind == LaserKind::Amplifier {
            gui_interaction::install(
                entity,
                Arc::new(AmplifierGuiHandler {
                    resident: Arc::clone(&resident),
                }),
            );
        }

        if self
            .edit_state(scope.host(), entity, |_, _, slot| *slot = Some(resident))
            .reported("install laser resident")
            .is_none()
        {
            if self.kind == LaserKind::TractorBeam {
                storage::remove_machine(entity);
            }
            if self.kind == LaserKind::Amplifier {
                gui_interaction::remove(entity);
            }
        }
    }

    fn block_entity_tick(&self, event: &mut BlockEntityTickEvent<'_>) {
        let Some((entity, level, pos, state)) = event
            .subject
            .with_view(|view| (view.handle(), view.level(), view.position(), view.state()))
        else {
            return;
        };
        let host = event.subject.host();
        let Some(Some(resident)) = self
            .state_existing(host, entity, |v| v.cloned().flatten())
            .reported("read laser resident")
        else {
            return;
        };
        let changed = resident.tick_server(host, level, pos, state);
        if (resident.dirty.swap(false, Ordering::Relaxed) || changed)
            && let Err(err) = entity.set_changed(host)
        {
            resident.dirty.store(true, Ordering::Relaxed);
            log::error!("{} mark laser changed at {pos:?}: {err:?}", crate::LOG_TAG);
        }
        let powered = level.has_neighbor_signal(host, pos);
        let data_slots = resident.menu_data_slots(powered);
        if !data_slots.is_empty() {
            event
                .subject
                .with_view(|mut view| view.set_data_slots(&data_slots));
        }
    }

    fn block_entity_save_additional(
        &self,
        host: &dyn LevelHost,
        event: &mut BlockEntitySaveAdditionalEvent<'_>,
    ) {
        if host.block_entity(event.pos) != Some(event.entity) {
            return;
        }
        if let Err(err) = self.state_existing_in(host, event.entity, |value| {
            if let Some(resident) = value.and_then(Option::as_ref) {
                resident.save_nbt(host, event.tag);
            }
        }) {
            log::error!("{} save laser at {:?}: {err:?}", crate::LOG_TAG, event.pos);
        }
    }

    fn pre_remove_side_effects(
        &self,
        host: &mut dyn mod_api::LevelRandomHost,
        event: &mut PreRemoveSideEffectsEvent<'_>,
    ) {
        if self.kind != LaserKind::TractorBeam {
            return;
        }
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let Some(entity) = host.block_entity(pos) else {
            return;
        };
        let Ok(Some(resident)) = self.state_existing_in(host, entity, |v| v.cloned().flatten())
        else {
            return;
        };
        // `TileEntityLaserTractorBeam.java:92-97`: award stored experience orbs on removal.
        let stored_xp = resident.tractor_state().stored_experience();
        if stored_xp > 0 {
            let center = [
                f64::from(pos[0]) + 0.5,
                f64::from(pos[1]) + 0.5,
                f64::from(pos[2]) + 0.5,
            ];
            if let Err(err) = event.effects.award_experience(stored_xp as u32, center) {
                log::error!(
                    "{} tractor beam pre_remove award_experience at {pos:?}: {err:?}",
                    crate::LOG_TAG
                );
            }
        }
        // Scatter any items left in the 2 upgrade window slots (base 27 slots scatter via engine).
        if let Some(upgrades) = resident.upgrades() {
            for slot in [
                upgrades.component().input_slot().base(),
                upgrades.component().output_slot().base(),
            ] {
                if let Some(stack) = slot.as_item_stack()
                    && let Err(err) = event.effects.drop_slot(Some(stack))
                {
                    log::error!(
                        "{} tractor beam pre_remove upgrade drop at {pos:?}: {err:?}",
                        crate::LOG_TAG
                    );
                }
            }
        }
    }

    fn set_removed(&self, _host: &mut dyn mod_api::LevelRandomHost, event: &mut SetRemovedEvent) {
        if self.kind == LaserKind::TractorBeam {
            storage::remove_machine(event.block_entity);
        }
        if self.kind == LaserKind::Amplifier {
            gui_interaction::remove(event.block_entity);
        }
    }

    fn on_chunk_unloaded(&self, _side: HostSide<'_>, event: &mut OnChunkUnloadedEvent<'_>) {
        if self.kind == LaserKind::TractorBeam {
            storage::remove_machine(event.block_entity);
        }
        if self.kind == LaserKind::Amplifier {
            gui_interaction::remove(event.block_entity);
        }
    }
}

/// Registers the `mekanism:laser_dissipation` item capability on all four MekaSuit armor pieces
/// (`ItemMekaSuitArmor.java:270-273`).
pub fn register_item_capabilities(registrar: &mut dyn Registrar) {
    let module_id = MekaSuitPart::dissipation_module();
    for piece in MekaSuitPart::ALL {
        let ratios = piece.laser();
        let module_id = module_id.clone();
        registrar.item_capability(&LASER_DISSIPATION, piece.id(), move |host, place| {
            let stack = place.with_stack(host, |view| view.project()).flatten()?;
            let installed = mekanism_gear::Helper::global().container_unchecked(host, &stack);
            if !mekanism_gear::interfaces::is_module_enabled(Some(&installed), &module_id) {
                return None;
            }
            match LaserDissipationHandler::create(ratios.dissipation, ratios.refraction) {
                Ok(handler) => Some(Box::new(handler)),
                Err(error) => {
                    log::error!(
                        "{} invalid MekaSuit laser dissipation for {}: {error}",
                        crate::LOG_TAG,
                        piece.id()
                    );
                    None
                }
            }
        });
    }
}

/// Startup registration called once per `Hooks::register` pass (before `standalone::register`):
/// registers the fresh laser resident attachment type and MekaSuit `LASER_DISSIPATION` item
/// capabilities.
pub fn register(registrar: &mut dyn Registrar) {
    match registrar
        .register_attachment_type(AttachmentDescriptor::new(LASER_STATE_ATTACHMENT, || None))
    {
        Ok(key) => {
            PASS_LASER_KEY.with(|cell| *cell.borrow_mut() = Some(key.clone()));
            *LASER_KEY.lock().expect("laser key poisoned") = Some(key);
        }
        Err(error) => {
            log::error!(
                "{} {LASER_STATE_ATTACHMENT} attachment refused: {error}",
                crate::LOG_TAG
            );
        }
    }
    register_item_capabilities(registrar);
}

/// Registers the production block entity Part, block Part, container, and capabilities for
/// `mekanism:laser`, `mekanism:laser_amplifier`, and `mekanism:laser_tractor_beam`.
pub fn register_tile(
    registrar: &mut dyn Registrar,
    kind: LaserKind,
    block: &'static BlockType,
    base: StandalonePart,
) {
    let Some(key) = current_laser_key() else {
        log::error!(
            "{} {} registered before laser_hits::register installed attachment key",
            crate::LOG_TAG,
            block.id()
        );
        return;
    };

    match kind {
        LaserKind::TractorBeam => {
            storage::declare_container(registrar, &TRACTOR_MENU, TRACTOR_LAYOUT);
        }
        LaserKind::Amplifier => {
            let block_key = registrar.block_key(AMPLIFIER_ID);
            registrar.block_container(
                &block_key,
                ModContainer {
                    items_path: Vec::new(),
                    slots: 0,
                    faces: std::array::from_fn(|_| Vec::new()),
                    inputs: Vec::new(),
                    outputs: Vec::new(),
                    insert_rules: Vec::new(),
                    menu: Some(AMPLIFIER_ID.to_owned()),
                },
            );
        }
        LaserKind::Laser => {}
    }

    let part = LaserPart {
        kind,
        block_type: block,
        key: key.clone(),
        base,
    };

    if matches!(kind, LaserKind::Amplifier | LaserKind::TractorBeam) {
        let block_key = registrar.block_key(block.id());
        registrar.block_part(block_key, LaserBlockPart { part: part.clone() });
    }
    let energy_part = part.clone();
    let mut builder = BlockEntityRegister::for_block(registrar, block.entry())
        .server_ticker_only()
        .part_with_state(part.clone())
        .with_capability(
            &mod_api::ENERGY,
            move |level, side, state, entity, offer| {
                let facing = block
                    .attributes()
                    .facing_in(level, state)
                    .unwrap_or(Direction::North);
                if kind == LaserKind::Laser && side.side.is_some_and(|s| s != facing.opposite()) {
                    return;
                }
                if let Some(Some(resident)) = energy_part
                    .state_existing_in(level, entity, |v| v.cloned().flatten())
                    .reported("read laser energy capability")
                {
                    offer.offer(|| {
                        let buffer = resident.energy();
                        let holder = match kind {
                            LaserKind::Laser => BasicSingleHolder::with_sides(
                                buffer,
                                Arc::new(move || facing),
                                &[RelativeSide::Back],
                            ),
                            LaserKind::Amplifier | LaserKind::TractorBeam => {
                                BasicSingleHolder::new(
                                    buffer,
                                    Arc::new(move || facing),
                                    None,
                                    None,
                                    None,
                                )
                            }
                        };
                        Box::new(ProxyEnergyHandler::new(side.side, Arc::new(holder)))
                    });
                }
            },
        );

    if matches!(kind, LaserKind::Amplifier | LaserKind::TractorBeam) {
        let receptor_part = part.clone();
        builder = builder.with_capability(
            &LASER_RECEPTOR,
            move |level, _side, _state, entity, offer| {
                if let Some(Some(resident)) = receptor_part
                    .state_existing_in(level, entity, |v| v.cloned().flatten())
                    .reported("read laser receptor capability")
                {
                    offer.offer(|| {
                        Box::new(LaserReceptorHandle {
                            energy: resident.energy(),
                        })
                    });
                }
            },
        );
    }

    if let Err(error) = builder.build() {
        log::error!(
            "{} {} laser block entity refused: {error:?}",
            crate::LOG_TAG,
            block.id()
        );
    }
}

/// Binds the upgrade window slots when a player opens `mekanism:laser_tractor_beam`.
pub fn back_open_menu(host: &mut dyn ServerHost, event: &mut PlayerContainerOpenEvent<'_>) {
    if event.menu_type != TRACTOR_BEAM_ID {
        return;
    }
    TRACTOR_LAYOUT.back_open_menu(host, event);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MODID;
    use mekanism_gear::ModuleContainerCodec;
    use mekanism_gear::container::InstalledModules;
    use mekanism_gear::module::Module;
    use mekanism_standalone::laser::BlockBeamAction;
    use mekanism_test_host::TestHost;
    use mod_api::prelude::{BlockEntitiesHost, EntitiesHost, ItemsHost, KeysHost, PlayersHost};
    use mod_api::{
        AttachmentHolder, BlockedHit, EquipmentSlot, Identifier, ItemPlace, ItemStack, ModEntry,
        Mods, RegistrationContext, StatType, testing,
    };

    struct LaserFixture;

    #[mod_api::__subscriptions]
    impl mod_api::Hooks for LaserFixture {
        fn register(&self, registrar: &mut dyn Registrar, _cx: &RegistrationContext) {
            crate::criteria::register(registrar);
            mekanism_gear::Modules::declare_all(registrar);
            crate::laser_hits::register(registrar);
            let standalone_key = registrar
                .register_attachment_type(AttachmentDescriptor::new(
                    mekanism_standalone::part::STANDALONE_STATE_ATTACHMENT,
                    mekanism_standalone::part::no_tile,
                ))
                .expect("standalone attachment");
            for id in [LASER_ID, AMPLIFIER_ID, TRACTOR_BEAM_ID] {
                let block = crate::standalone::block_type(id).expect("laser block type");
                let (skind, tier) =
                    mekanism_standalone::part::kind_of(id).expect("laser standalone kind");
                let lkind = LaserKind::from_standalone(skind).expect("laser kind");
                let part = StandalonePart::new(skind, tier, block, standalone_key.clone());
                crate::laser_hits::register_tile(registrar, lkind, block, part);
            }
        }
    }

    /// Installs the laser fixture (criteria, MekaSuit modules, `LASER_DISSIPATION`, and the three
    /// laser block/BE Parts), resolves keys, and returns `(host, level, laser_state,
    /// amplifier_state, tractor_state, stone_state)`.
    fn with_laser_fixture<R>(
        f: impl FnOnce(&mut TestHost, LevelRef, BlockState, BlockState, BlockState, BlockState) -> R,
    ) -> R {
        let entries = || vec![ModEntry::new(MODID, Box::new(LaserFixture))];
        testing::with_mods(Mods::from(entries()), || {
            mod_api::__private::part_tests::install_parts_fixture(&entries()).unwrap();
            mod_api::__private::resolve_block_entity_types(
                [LASER_ID, AMPLIFIER_ID, TRACTOR_BEAM_ID],
                |id| matches!(id, LASER_ID | AMPLIFIER_ID | TRACTOR_BEAM_ID).then_some(()),
            )
            .unwrap();
            let mut host = TestHost::default();
            crate::test_items::resolve(&mut host.fake);
            let mekasuit_ids: Vec<&str> = MekaSuitPart::ALL.iter().map(|p| p.id()).collect();
            let mut items = vec![LASER_ID, AMPLIFIER_ID, TRACTOR_BEAM_ID];
            items.extend_from_slice(&mekasuit_ids);
            mekanism_test_host::resolve_block_parts(
                &[LASER_ID, AMPLIFIER_ID, TRACTOR_BEAM_ID, "minecraft:stone"],
                &items,
            );
            let level = host.fake.level.level();
            let make_state = |host: &mut TestHost, id: &'static str, facing: Option<&str>| {
                let block = host.block_key(id).expect("resolved block key");
                let state = mod_api::__private::block_state_from_ordinal(block, 0);
                if id != "minecraft:stone" {
                    host.block_entity_templates.insert(block, id);
                }
                let props = host.state_properties.entry(state).or_default();
                if let Some(dir) = facing {
                    props.insert("facing".to_owned(), dir.to_owned());
                }
                if id == LASER_ID {
                    props.insert("active".to_owned(), "false".to_owned());
                }
                state
            };
            let laser_state = make_state(&mut host, LASER_ID, Some("east"));
            let amp_state = make_state(&mut host, AMPLIFIER_ID, Some("east"));
            let tractor_state = make_state(&mut host, TRACTOR_BEAM_ID, Some("east"));
            let stone_state = make_state(&mut host, "minecraft:stone", None);
            host.block_destroy_speeds.insert(stone_state, 1.5);
            f(
                &mut host,
                level,
                laser_state,
                amp_state,
                tractor_state,
                stone_state,
            )
        })
    }

    fn place_laser_tile(
        host: &mut TestHost,
        level: LevelRef,
        pos: [i32; 3],
        state: BlockState,
        kind: LaserKind,
        saved: &Compound,
        tractor_contents: Vec<Option<ItemStack>>,
    ) -> (BlockEntityRef, Arc<ResidentLaser>) {
        host.signals.entry((level, pos)).or_insert(false);
        assert_eq!(
            level.set_block(host, pos, state, BlockUpdateFlags::CLIENTS),
            Ok(true)
        );
        let entity = host.block_entity(level, pos).expect("placed laser tile");
        let id = match kind {
            LaserKind::Laser => LASER_ID,
            LaserKind::Amplifier => AMPLIFIER_ID,
            LaserKind::TractorBeam => TRACTOR_BEAM_ID,
        };
        let block = crate::standalone::block_type(id).expect("declared standalone block");
        let resident = Arc::new(ResidentLaser::new(kind, block).expect("laser resident"));
        resident.load_nbt(host as &dyn Host, saved);

        if kind == LaserKind::TractorBeam {
            assert_eq!(tractor_contents.len(), TRACTOR_SLOTS);
            for (i, stack) in tractor_contents.iter().enumerate() {
                host.slots.insert((entity, i as u32), Ok(stack.clone()));
            }
            let upgrade_comp = resident
                .upgrades
                .as_ref()
                .map(|u| (**u.component()).clone());
            assert!(storage::register_machine(
                entity,
                TRACTOR_LAYOUT,
                resident.tractor_slots.clone(),
                &tractor_contents,
                upgrade_comp,
            ));
        }
        if kind == LaserKind::Amplifier {
            gui_interaction::install(
                entity,
                Arc::new(AmplifierGuiHandler {
                    resident: Arc::clone(&resident),
                }),
            );
        }

        let key = current_laser_key().expect("laser key");
        host.index_attachments(AttachmentHolder::BlockEntity(entity));
        mod_api::edit_part_state(host, entity, &key, |_, _, slot| {
            *slot = Some(Arc::clone(&resident));
        })
        .expect("store laser resident");
        (entity, resident)
    }

    #[test]
    fn first_and_second_entity_hit_ordering_and_beam_narrowing() {
        with_laser_fixture(|host, level, _, amp_state, _, _| {
            let pos = [0, 64, 0];
            let (_, amp) = place_laser_tile(
                host,
                level,
                pos,
                amp_state,
                LaserKind::Amplifier,
                &Compound::new(),
                Vec::new(),
            );
            // Fire 200 J from an amplifier (default usage.laser = 20, energy_per_damage = 2,500):
            // initial energy_scale = min((200 / 20) / 10, 1.0) = 1.0 (half-width 0.5, z in [0.0, 1.0]).
            amp.energy().set_energy(200, None).unwrap();

            // Farther entity gets LOWER id (10) than closer entity (20) to prove sorting is by
            // distance to `from`, not entity id or insertion order (`TileEntityBasicLaser.java:146`).
            host.fake.level.entity(10, "minecraft:zombie");
            host.fake.level.entity(20, "minecraft:zombie");
            host.fake.level.entity(30, "minecraft:zombie");
            let far = host.entity(10).unwrap();
            let near = host.entity(20).unwrap();
            let off_axis = host.entity(30).unwrap();

            host.entity_positions.insert(near, [3.0, 64.5, 0.5]);
            host.entity_boxes
                .insert(near, [[2.7, 64.0, 0.2], [3.3, 65.8, 0.8]]);
            host.living_health.insert(near, 0.04); // takes 0.04 damage -> spends 100 J -> 100 J left

            host.entity_positions.insert(far, [8.0, 64.5, 0.5]);
            host.entity_boxes
                .insert(far, [[7.7, 64.0, 0.2], [8.3, 65.8, 0.8]]);
            host.living_health.insert(far, 1.0); // takes remaining 0.04 damage -> 0 J left

            // Placed inside the initial beam's z-range [0.0, 1.0] (scale = 1.0, half = 0.5),
            // but OUTSIDE the narrowed beam after `near` drops scale from 1.0 to 0.5
            // (`half = 0.25`, z in [0.25, 0.75]), and positioned between `near` and `far`!
            host.entity_positions.insert(off_axis, [5.0, 64.5, 0.85]);
            host.entity_boxes
                .insert(off_axis, [[4.7, 64.0, 0.80], [5.3, 65.8, 0.95]]);
            host.living_health.insert(off_axis, 10.0);

            amp.tick_server(host, level, pos, amp_state);
            let outcome = amp.last_outcome().expect("amplifier fired");
            assert!(outcome.found_entity);
            assert_eq!(
                outcome.hit_order,
                vec![near, far],
                "nearest entity hit first, off-axis entity skipped after narrowing, second hit next"
            );
            assert_eq!(outcome.remaining_energy, 0);
            assert_eq!(host.living_health.get(&near), Some(&0.0));
            assert_eq!(host.living_health.get(&off_axis), Some(&10.0));
            assert!((host.living_health[&far] - 0.96).abs() < 1e-4);
            assert_eq!(host.entity_hurt_log.len(), 2);
            assert_eq!(host.entity_hurt_log[0].0, near);
            assert_eq!(host.entity_hurt_log[1].0, far);
            assert_eq!(
                outcome.segments.len(),
                2,
                "beam split once when scale dropped > 0.01"
            );
        });
    }

    #[test]
    fn fully_blocked_shield_leaves_zero_energy_triggers_block_laser_and_protects_behind() {
        with_laser_fixture(|host, level, _, amp_state, _, stone_state| {
            let pos = [0, 64, 0];
            let (_, amp) = place_laser_tile(
                host,
                level,
                pos,
                amp_state,
                LaserKind::Amplifier,
                &Compound::new(),
                Vec::new(),
            );
            // 25,000 J / 2,500 J-per-damage = 10.0 damage.
            amp.energy().set_energy(25_000, None).unwrap();

            // Load `mekanism:block_laser` advancement JSON.
            host.load_advancement_json(
                "mekanism:laser_shield",
                &serde_json::json!({
                    "criteria": {
                        "block_laser": { "trigger": "mekanism:block_laser" }
                    },
                    "requirements": [["block_laser"]]
                }),
            )
            .unwrap();

            host.fake.join(701, 41);
            let blocker = host.player(701).unwrap();
            let blocker_entity = blocker.body(host).unwrap().entity();
            host.entity_positions
                .insert(blocker_entity, [3.0, 64.5, 0.5]);
            host.entity_boxes
                .insert(blocker_entity, [[2.7, 64.0, 0.2], [3.3, 65.8, 0.8]]);
            host.living_health.insert(blocker_entity, 20.0);
            // Full shield block: 25,000 J / 2,500 = 10.0 damage, all 10.0 blocked.
            host.shield_blocks.insert(
                blocker_entity,
                BlockedHit {
                    blocked: 10.0,
                    damage: 0.0,
                    shield_damage: 11,
                },
            );

            // Second entity and a stone block behind the blocker must stay untouched.
            host.fake.level.entity(42, "minecraft:zombie");
            let behind = host.entity(42).unwrap();
            host.entity_positions.insert(behind, [6.0, 64.5, 0.5]);
            host.entity_boxes
                .insert(behind, [[5.7, 64.0, 0.2], [6.3, 65.8, 0.8]]);
            host.living_health.insert(behind, 20.0);
            assert_eq!(
                level.set_block(host, [10, 64, 0], stone_state, BlockUpdateFlags::CLIENTS),
                Ok(true)
            );

            amp.tick_server(host, level, pos, amp_state);
            let outcome = amp.last_outcome().expect("amplifier fired");
            assert_eq!(outcome.remaining_energy, 0, "fully blocked hit leaves 0 J");
            assert_eq!(outcome.hit_order, vec![blocker_entity]);
            assert_eq!(outcome.block_action, BlockBeamAction::None);
            assert_eq!(host.living_health.get(&blocker_entity), Some(&20.0));
            assert_eq!(host.living_health.get(&behind), Some(&20.0));
            assert!(host.entity_hurt_log.is_empty());
            assert_eq!(host.shield_wear, vec![(blocker_entity, 10.0, 11)]);
            assert_eq!(
                blocker.stat(
                    host,
                    StatType::Custom,
                    mekanism_standalone::laser::STAT_DAMAGE_BLOCKED_BY_SHIELD
                ),
                Some(100),
                "round(10.0 * 10) = 100"
            );
            assert!(
                blocker
                    .advancement_progress(
                        host,
                        &Identifier::parse("mekanism:laser_shield").unwrap()
                    )
                    .unwrap()
                    .done,
                "mekanism:block_laser criterion awarded"
            );
            assert_eq!(amp.digging_state().progress, 0);
        });
    }

    #[test]
    fn b6_event_adjusted_shield_settlement_refuses_and_rolls_back_all_state() {
        with_laser_fixture(|host, level, laser_state, _, _, _| {
            let pos = [0, 64, 0];
            let (_, laser) = place_laser_tile(
                host,
                level,
                pos,
                laser_state,
                LaserKind::Laser,
                &Compound::new(),
                Vec::new(),
            );
            laser.set_shield_mode(ShieldSettlementMode::RequireEventAdjusted);
            laser.energy().set_energy(10_000, None).unwrap();

            host.fake.join(702, 43);
            let blocker = host.player(702).unwrap();
            let blocker_entity = blocker.body(host).unwrap().entity();
            host.entity_positions
                .insert(blocker_entity, [3.0, 64.5, 0.5]);
            host.entity_boxes
                .insert(blocker_entity, [[2.7, 64.0, 0.2], [3.3, 65.8, 0.8]]);
            host.living_health.insert(blocker_entity, 20.0);
            host.shield_blocks.insert(
                blocker_entity,
                BlockedHit {
                    blocked: 10.0,
                    damage: 0.0,
                    shield_damage: 11,
                },
            );

            laser.tick_server(host, level, pos, laser_state);
            assert!(laser.last_outcome().is_none(), "B6 refusal aborts firing");
            assert_eq!(laser.last_fired(), 0);
            assert_eq!(
                laser.energy().amount_as_long(),
                10_000,
                "energy transaction rolled back completely"
            );
            assert!(host.shield_wear.is_empty(), "shield durability untouched");
            assert_eq!(host.living_health.get(&blocker_entity), Some(&20.0));
            assert!(host.entity_hurt_log.is_empty());
            assert!(host.triggered_criteria.is_empty());
        });
    }

    #[test]
    fn mekasuit_laser_dissipation_capability_dissipates_refracts_and_triggers_damage() {
        with_laser_fixture(|host, level, _, amp_state, _, _| {
            let pos = [0, 64, 0];
            let (_, amp) = place_laser_tile(
                host,
                level,
                pos,
                amp_state,
                LaserKind::Amplifier,
                &Compound::new(),
                Vec::new(),
            );
            // 25,000 J / 2,500 J-per-damage = 10.0 base damage.
            amp.energy().set_energy(25_000, None).unwrap();

            host.load_advancement_json(
                "mekanism:laser_hurt",
                &serde_json::json!({
                    "criteria": {
                        "hurt": {
                            "trigger": "mekanism:damage",
                            "conditions": { "damage": "mekanism:laser", "killed": false }
                        }
                    },
                    "requirements": [["hurt"]]
                }),
            )
            .unwrap();

            host.fake.join(703, 44);
            let wearer = host.player(703).unwrap();
            let wearer_entity = wearer.body(host).unwrap().entity();
            host.entity_positions
                .insert(wearer_entity, [3.0, 64.5, 0.5]);
            host.entity_boxes
                .insert(wearer_entity, [[2.7, 64.0, 0.2], [3.3, 65.8, 0.8]]);
            host.living_health.insert(wearer_entity, 20.0);

            // Build a MekaSuit bodyarmor with an enabled `mekanism:laser_dissipation_unit`.
            let chest_id = Identifier::parse(MekaSuitPart::Chestplate.id()).unwrap();
            let chest_key = host.item_key(&chest_id).unwrap();
            let plain_chest = ItemStack::of(chest_key);
            host.living_equipment.insert(
                (wearer_entity.id().get(), EquipmentSlot::Chest as usize),
                plain_chest.clone(),
            );
            // Without the module installed, no capability is offered (`ItemMekaSuitArmor.java:272`).
            assert!(
                ItemPlace::Equipment {
                    entity: wearer_entity.id().get(),
                    slot: EquipmentSlot::Chest,
                }
                .capability(host, &LASER_DISSIPATION)
                .is_none()
            );

            let module_data =
                mekanism_gear::Modules::resolve(host, &MekaSuitPart::dissipation_module())
                    .expect("registered laser_dissipation_unit");
            let module = Module::new(module_data, 1).expect("build dissipation module");
            let modules = InstalledModules::create(vec![module], Default::default());
            let mut upgraded_chest = plain_chest;
            ModuleContainerCodec
                .write_to_stack(host, &mut upgraded_chest, &modules)
                .expect("write module container");
            host.living_equipment.insert(
                (wearer_entity.id().get(), EquipmentSlot::Chest as usize),
                upgraded_chest,
            );

            let cap = ItemPlace::Equipment {
                entity: wearer_entity.id().get(),
                slot: EquipmentSlot::Chest,
            }
            .capability(host, &LASER_DISSIPATION)
            .expect("MekaSuit exposes LASER_DISSIPATION when module enabled");
            assert_eq!(cap.dissipation_percent(host), 0.3);
            assert_eq!(cap.refraction_percent(host), 0.4);

            // 25,000 J -> 0.3 dissipation -> 17,500 J -> 0.4 refraction -> 4.2 damage -> 7,000 J left.
            amp.tick_server(host, level, pos, amp_state);
            let outcome = amp.last_outcome().expect("amplifier fired");
            assert_eq!(outcome.remaining_energy, 7_000);
            let hp = host.living_health[&wearer_entity];
            assert!((hp - 15.8).abs() < 1e-4, "expected 15.8 HP, got {hp}");
            assert!(
                wearer
                    .advancement_progress(host, &Identifier::parse("mekanism:laser_hurt").unwrap())
                    .unwrap()
                    .done,
                "mekanism:damage criterion awarded for mekanism:laser"
            );
        });
    }

    #[test]
    fn laser_feeds_amplifier_receptor_delay_thresholds_and_entity_detection_redstone() {
        with_laser_fixture(|host, level, laser_state, amp_state, _, _| {
            let laser_pos = [0, 64, 0];
            let amp_pos = [4, 64, 0];
            let (_, laser) = place_laser_tile(
                host,
                level,
                laser_pos,
                laser_state,
                LaserKind::Laser,
                &Compound::new(),
                Vec::new(),
            );
            let (amp_entity, amp) = place_laser_tile(
                host,
                level,
                amp_pos,
                amp_state,
                LaserKind::Amplifier,
                &Compound::new(),
                Vec::new(),
            );
            // Index the amplifier's attachment so `level.capability(LASER_RECEPTOR)` resolves it.
            host.index_attachments(AttachmentHolder::BlockEntity(amp_entity));

            let receptor = level
                .capability(host, &LASER_RECEPTOR, amp_pos, Some(Direction::West))
                .expect("amplifier exposes LASER_RECEPTOR");
            assert!(!receptor.can_lasers_dig(host));

            // Fire 20 J (default `usage.laser = 20`) from laser into amplifier.
            laser.energy().set_energy(100, None).unwrap();
            laser.tick_server(host, level, laser_pos, laser_state);
            let outcome = laser.last_outcome().expect("laser fired");
            assert_eq!(
                outcome.block_action,
                BlockBeamAction::Receptor {
                    pos: amp_pos,
                    accepted: 20,
                }
            );
            assert_eq!(amp.energy().amount_as_long(), 20);

            // Configure min_threshold = 30, max_threshold = 40, delay = 2, EntityDetection.
            amp.edit_amplifier(|a| {
                assert!(a.set_min_threshold(30, 5_000_000));
                assert!(a.set_max_threshold(40, 5_000_000));
                assert!(a.set_delay(2));
                assert!(a.set_output_mode(RedstoneOutput::EntityDetection));
            });

            // Put a mob in front of the amplifier at x = 8.0.
            host.fake.level.entity(60, "minecraft:zombie");
            let mob = host.entity(60).unwrap();
            host.entity_positions.insert(mob, [8.0, 64.5, 0.5]);
            host.entity_boxes
                .insert(mob, [[7.7, 64.0, 0.2], [8.3, 65.8, 0.8]]);
            host.living_health.insert(mob, 50.0);

            // Tick 1 & 2: delay reaches 2, but stored (20) < min_threshold (30) -> does not fire!
            amp.tick_server(host, level, amp_pos, amp_state);
            amp.tick_server(host, level, amp_pos, amp_state);
            assert_eq!(amp.last_fired(), 0);
            assert_eq!(amp.energy().amount_as_long(), 20);
            assert_eq!(amp.amplifier_redstone_level(), 0);

            // Laser fires another 20 J -> amplifier now holds 40 J (meets [30, 40] window).
            laser.tick_server(host, level, laser_pos, laser_state);
            assert_eq!(amp.energy().amount_as_long(), 40);

            // Advance counter through reset (0 -> 1 -> 2): fires 40 J, detects mob, emits 15!
            amp.tick_server(host, level, amp_pos, amp_state); // ticks -> 0
            amp.tick_server(host, level, amp_pos, amp_state); // ticks -> 1
            amp.tick_server(host, level, amp_pos, amp_state); // ticks -> 2 -> fires!
            assert_eq!(amp.last_fired(), 40);
            assert_eq!(amp.energy().amount_as_long(), 0);
            assert_eq!(amp.amplifier_redstone_level(), 15);
            assert!((host.living_health[&mob] - (50.0 - 40.0 / 2500.0)).abs() < 1e-4);
        });
    }

    #[test]
    fn tractor_beam_collects_items_caps_at_27_slots_overflows_and_reopens_without_duplicates() {
        with_laser_fixture(|host, level, _, _, tractor_state, stone_state| {
            let pos = [0, 64, 0];
            let stone_id = Identifier::parse("minecraft:stone").unwrap();
            let dirt_id = Identifier::parse("minecraft:dirt").unwrap();
            let iron_id = Identifier::parse("minecraft:iron_ingot").unwrap();
            let stone_key = host.item_key(&stone_id).unwrap();
            let dirt_key = host.item_key(&dirt_id).unwrap();
            let iron_key = host.item_key(&iron_id).unwrap();

            // Pre-fill slots 1..=25 with 64 iron ingots, slot 26 with 60 iron ingots, slot 0 empty.
            let mut initial_slots: Vec<Option<ItemStack>> = vec![None; TRACTOR_SLOTS];
            for slot in &mut initial_slots[1..26] {
                *slot = Some(ItemStack::new(iron_key, 64).unwrap());
            }
            initial_slots[26] = Some(ItemStack::new(iron_key, 60).unwrap());

            let (entity, tractor) = place_laser_tile(
                host,
                level,
                pos,
                tractor_state,
                LaserKind::TractorBeam,
                &Compound::new(),
                initial_slots,
            );
            // Install XP containment upgrade (`mekanism:xp_containment`).
            let xp_id = Identifier::parse(upgrade_ids::XP_CONTAINMENT).unwrap();
            assert_eq!(
                tractor
                    .upgrades()
                    .expect("tractor upgrades")
                    .component()
                    .add_upgrades(&xp_id, 1),
                1
            );

            // Spawn two item entities along the beam:
            // - entity 80 at x = 2.0: 10 iron -> 4 fit into slot 26 (fills to 64), 6 fit into slot 0 -> discarded!
            // - entity 81 at x = 3.0: 64 stone -> slot 0 now holds 6 iron so 0 stone fits -> untouched!
            host.fake.level.entity(80, "minecraft:item");
            host.fake.level.entity(81, "minecraft:item");
            let item_iron = host.entity(80).unwrap();
            let item_stone = host.entity(81).unwrap();
            host.entity_positions.insert(item_iron, [2.0, 64.5, 0.5]);
            host.entity_boxes
                .insert(item_iron, [[1.8, 64.2, 0.3], [2.2, 64.7, 0.7]]);
            host.item_entities
                .insert(item_iron, ItemStack::new(iron_key, 10).unwrap());

            host.entity_positions.insert(item_stone, [3.0, 64.5, 0.5]);
            host.entity_boxes
                .insert(item_stone, [[2.8, 64.2, 0.3], [3.2, 64.7, 0.7]]);
            host.item_entities
                .insert(item_stone, ItemStack::new(stone_key, 64).unwrap());

            // Place a stone block at [5, 64, 0] with drops [64 iron, 12 dirt] and 7 XP.
            let target_pos = [5, 64, 0];
            assert_eq!(
                level.set_block(host, target_pos, stone_state, BlockUpdateFlags::CLIENTS),
                Ok(true)
            );
            host.block_drops.insert(
                (level, target_pos),
                (
                    vec![
                        ItemStack::new(iron_key, 64).unwrap(),
                        ItemStack::new(dirt_key, 12).unwrap(),
                    ],
                    7,
                ),
            );

            // Tick 1: collect entity 80 (10 iron -> 4 into slot 26 filling it to 64, 6 into slot 0 ->
            // discarded!). Entity 81 (64 stone) cannot fit into the full 27-slot collector, so
            // `handleHitItem` returns false and the uncollected item absorbs the tick's beam
            // (`TileEntityLaserTractorBeam.java:162-175`).
            tractor.energy().set_energy(5_000, None).unwrap();
            tractor.tick_server(host, level, pos, tractor_state);
            assert!(
                host.discarded_entities.contains(&item_iron),
                "fully collected item entity is discarded"
            );
            assert!(
                !host.discarded_entities.contains(&item_stone),
                "uncollected item entity is not discarded by handleHitItem"
            );
            assert_eq!(tractor.tractor_slots()[26].amount_as_int(), 64);
            assert_eq!(tractor.tractor_slots()[0].amount_as_int(), 6);

            // Remove entity 81 from the beam path, then fire tick 2 with enough energy to break stone
            // (hardness 1.5 * 100,000 = 150,000 J).
            host.discarded_entities.insert(item_stone);
            let energy_needed =
                (1.5_f64 * f64::from(LaserSettings::from_config().energy_per_hardness)) as i32;
            tractor
                .energy()
                .set_energy(i64::from(energy_needed), None)
                .unwrap();

            tractor.tick_server(host, level, pos, tractor_state);
            let outcome = tractor.last_outcome().expect("tractor beam fired");
            // Slot 0 received 6 iron from entity 80 + 58 iron from block drop = 64 (full!),
            // leaving 6 iron + 12 dirt as overflow drops spawned at `pos + facing * 2`!
            assert_eq!(tractor.tractor_slots()[0].amount_as_int(), 64);
            assert_eq!(
                outcome.block_action,
                BlockBeamAction::Broken {
                    pos: target_pos,
                    face: Direction::West,
                }
            );
            assert_eq!(
                tractor.tractor_state().stored_experience(),
                7,
                "XP containment upgrade stored the block's 7 XP"
            );
            assert!(
                host.awarded_experience.is_empty(),
                "contained XP was not dropped into the world"
            );
            // Two overflow spawns: 6 cobble and 12 dirt, both at [2.0, 64.375, 0.5] pulling West.
            assert_eq!(host.spawned_items.len(), 2);
            assert_eq!(host.spawned_items[0].1, [2.0, 64.375, 0.5]);
            assert_eq!(host.spawned_items[0].2, [-0.1, 0.1, 0.0]);
            assert_eq!(host.spawned_items[0].3.count(), 6);
            assert_eq!(host.spawned_items[1].3.count(), 12);

            // Save NBT and simulate reopen: engine slots hold the 27 stacks, NBT holds experience
            // and energy ONLY (never a second copy of Items).
            let mut saved = Compound::new();
            host.index_attachments(AttachmentHolder::BlockEntity(entity));
            mod_api::dispatch_block_entity_save_additional(
                &host.level_host(),
                entity.kind(&host.fake).unwrap(),
                entity,
                pos,
                level,
                &mut saved,
            );
            assert!(
                !saved.contains_key(&JavaString::from("Items")),
                "custom save must not duplicate engine container Items"
            );
            let persisted_slots: Vec<Option<ItemStack>> = (0..TRACTOR_SLOTS as u32)
                .map(|idx| host.slots[&(entity, idx)].clone().unwrap())
                .collect();
            let pre_save_total: u32 = persisted_slots.iter().flatten().map(ItemStack::count).sum();
            assert_eq!(pre_save_total, (TRACTOR_SLOTS as u32) * 64);

            // Unload and reopen into a fresh block entity generation.
            storage::remove_machine(entity);
            assert!(level.remove_block(host, pos, false));
            let (_, reopened) = place_laser_tile(
                host,
                level,
                pos,
                tractor_state,
                LaserKind::TractorBeam,
                &saved,
                persisted_slots,
            );
            let post_reopen_total: i32 = reopened
                .tractor_slots()
                .iter()
                .map(|slot| slot.amount_as_int())
                .sum();
            assert_eq!(
                post_reopen_total, pre_save_total as i32,
                "zero drops duplicated or lost across reopen"
            );
            assert_eq!(reopened.tractor_state().stored_experience(), 7);
        });
    }
}
