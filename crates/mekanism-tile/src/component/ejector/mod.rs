// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The ejector component (`TileComponentEjector`): a machine pushing its output into its neighbours.
//!
//! Every machine with an output side owns one. Each server tick it looks at the transmission types the
//! machine configured (`setOutputData`), and for each type whose side config says "ejecting", pushes
//! what the type's output data types hold into the blocks on the sides that carry them:
//!
//! - **items** every ten ticks (`MekanismUtils.TICKS_PER_HALF_SECOND`), one attempt per output side,
//!   reading the slots in a shuffled order so a full inventory does not always eject the same slot
//!   (`InventoryUtils.getEjectItemMap`);
//! - **chemicals** and **fluids** every tick, up to `general.auto_eject.rate.chemical` /
//!   `…rate.fluid` (1000 mB by default) shared fairly among the accepting sides;
//! - **energy** every tick, up to the container's own contents or the rate the machine passed in.
//!
//! Heat is never ejected; it is not a resource a neighbour accepts.
//!
//! # What is saved
//!
//! | Key | Field | Written when |
//! |---|---|---|
//! | `strict_input` | [`TileComponentEjector::strict_input`] | `true` |
//! | `color` | [`TileComponentEjector::output_color`] | not `None` |
//! | `input_color` | the six input colours, as colour indexes | any side coloured |
//!
//! The colours are cosmetic — they tint a transported stack and pick which painted pipe accepts it —
//! but they are player state, so they are saved and synced.

use mekanism_api::energy::EnergyContainer;
use mekanism_api::transaction::TransferAbort;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use mekanism_api::RelativeSide;
use mekanism_api::automation_type::AutomationType;
use mekanism_api::chemical::{CHEMICALS, ChemicalTank};
use mekanism_api::fluid::FluidTank;
use mekanism_api::inventory::InventorySlot;
use mekanism_api::serialization_constants;
use mekanism_api::text::EnumColor;
use mekanism_capabilities::holder::container::{
    ChemicalSlotInfo, FluidSlotInfo, InventorySlotInfo,
};
use mekanism_capabilities::holder::single::EnergySlotInfo;
use mekanism_components::side_config::{DataType, TransmissionType};
use mekanism_config::MekanismConfig;
use mekanism_transmitters::distribution::{
    EnergyHandlers, Needed, ResourceHandlers, SplitInfo, Target, send_to_acceptors,
};
use mekanism_util::mekanism::TICKS_PER_HALF_SECOND;
use mekanism_util::transporter::{decrement, increment};
use mod_api::{
    Direction, HostTransaction, ItemResource, JavaString, LevelRef, Overanswered, RandomSource,
    ResourceHandler, ServerHost, Tag, TransactionContext, TransactionError,
};

use super::TileComponent;
use super::config::ConfigInfo;
use super::host::ComponentHost;

/// Why an item-ejection pass could not build its request (`InventoryUtils.getEjectItemMap`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EjectItemError {
    /// `InventoryUtils.java:163` shuffles multi-slot output lists with Java's independent
    /// `Collections.shuffle` stream. Sunrise has no independent unseeded stream (B3), so a
    /// multi-slot ejection without an explicit stream is refused rather than borrowing the
    /// level's RNG or fabricating a seed.
    UnsupportedMultiSlotShuffle {
        /// Number of slots in the output `InventorySlotInfo`.
        slot_count: usize,
    },
    /// The slot list exceeds Java's `i32` bound.
    SlotCountOverflow,
    /// Simulating an `EXTERNAL` extraction from `index` failed.
    SimulationFailed {
        /// The slot index whose simulation failed.
        index: usize,
    },
}

/// Inserts an ejected item stack into a neighbouring logistical transporter
/// (`TransitRequest.eject`'s `target instanceof TransporterItemHandler` branch,
/// `TransitRequest.java:89-93`).
///
/// Implementations check whether `target_pos` holds a connected logistical transporter accepting
/// items from `side.opposite()`. Return `None` when `target_pos` is not a logistical transporter
/// so the ejector falls through to an ordinary `ITEMS` capability insert; return `Some(Ok(moved))`
/// when a transporter handled the insertion inside `tx` (`moved == 0` when no coloured acceptor
/// route accepted the stack).
pub trait TransporterEjector: Send + Sync {
    /// Routes up to `amount` of `resource` from `from_pos` via `side` into the transporter at
    /// `target_pos` with `output_color` (falling back to the transporter's own colour when `None`,
    /// `TransitRequest.java:91`).
    #[allow(clippy::too_many_arguments)]
    fn eject_into_transporter(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        from_pos: [i32; 3],
        side: Direction,
        target_pos: [i32; 3],
        resource: &ItemResource,
        amount: i32,
        output_color: Option<EnumColor>,
        tx: &TransactionContext,
    ) -> Option<Result<i32, TransactionError<Overanswered>>>;
}

static TRANSPORTER_EJECTOR: OnceLock<&'static dyn TransporterEjector> = OnceLock::new();

/// Installs the process-wide logistical transporter ejector hook, once at startup.
pub fn install_transporter_ejector(ejector: &'static dyn TransporterEjector) -> bool {
    TRANSPORTER_EJECTOR.set(ejector).is_ok()
}

/// The installed process-wide logistical transporter ejector hook, if any.
pub fn transporter_ejector() -> Option<&'static dyn TransporterEjector> {
    TRANSPORTER_EJECTOR.get().copied()
}

/// A rate the machine reads each tick (`IntSupplier`).
pub type RateSupplier = Arc<dyn Fn() -> i32 + Send + Sync>;

/// A veto over one transmission type (`Predicate<TransmissionType>`).
pub type EjectPredicate = Arc<dyn Fn(TransmissionType) -> bool + Send + Sync>;

/// A veto over one chemical tank (`BiPredicate<DataType, IChemicalTank>`).
pub type ChemicalTankPredicate =
    Arc<dyn Fn(DataType, &Arc<dyn ChemicalTank>) -> bool + Send + Sync>;

/// A veto over one fluid tank (`BiPredicate<DataType, IFluidTank>`).
pub type FluidTankPredicate = Arc<dyn Fn(DataType, &Arc<dyn FluidTank>) -> bool + Send + Sync>;

/// The six input colours are saved as colour indexes, `-1` for none (`TransporterUtils.getColorIndex`).
pub const NO_COLOR: i32 = -1;

/// A colour as the colour index the save format and the menu use.
pub const fn color_index(color: Option<EnumColor>) -> i32 {
    match color {
        None => NO_COLOR,
        Some(color) => color as i32,
    }
}

/// The colour a colour index names (`TransporterUtils.readColor`): any index below zero is no colour,
/// and any index past the last colour is the first.
pub fn read_color(index: i32) -> Option<EnumColor> {
    if index < 0 {
        None
    } else {
        Some(EnumColor::by_id(usize::try_from(index).unwrap_or(0)))
    }
}

/// Whether a machine ejects a transmission type, and what it pushed last tick.
pub struct TileComponentEjector {
    host: Arc<dyn ComponentHost>,
    configs: Mutex<BTreeMap<TransmissionType, Arc<ConfigInfo>>>,
    chemical_rate: RateSupplier,
    fluid_rate: RateSupplier,
    energy_rate: Option<RateSupplier>,
    can_eject: Option<EjectPredicate>,
    can_chemical_tank_eject: Option<ChemicalTankPredicate>,
    can_fluid_tank_eject: Option<FluidTankPredicate>,
    transporter_ejector: Option<Arc<dyn TransporterEjector>>,
    state: Arc<Mutex<EjectorState>>,
}

#[derive(Clone, Debug, Default)]
struct EjectorState {
    input_colors: [Option<EnumColor>; 6],
    strict_input: bool,
    output_color: Option<EnumColor>,
    /// `tickDelay`: ticks left before items are tried again.
    tick_delay: i32,
}

impl Clone for TileComponentEjector {
    fn clone(&self) -> Self {
        Self {
            host: Arc::clone(&self.host),
            configs: Mutex::new(
                self.configs
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .clone(),
            ),
            chemical_rate: Arc::clone(&self.chemical_rate),
            fluid_rate: Arc::clone(&self.fluid_rate),
            energy_rate: self.energy_rate.clone(),
            can_eject: self.can_eject.clone(),
            can_chemical_tank_eject: self.can_chemical_tank_eject.clone(),
            can_fluid_tank_eject: self.can_fluid_tank_eject.clone(),
            transporter_ejector: self.transporter_ejector.clone(),
            state: Arc::clone(&self.state),
        }
    }
}

impl TileComponentEjector {
    /// An ejector with Mekanism's configured chemical and fluid rates and no energy ejecting
    /// (`new(tile)`).
    pub fn new(host: Arc<dyn ComponentHost>) -> Self {
        Self::with_rates(host, configured_rate(true), configured_rate(false), None)
    }

    /// An ejector that also ejects energy at `energy_rate` (`energy(tile, rate)`).
    pub fn energy(host: Arc<dyn ComponentHost>, energy_rate: RateSupplier) -> Self {
        Self::with_rates(
            host,
            configured_rate(true),
            configured_rate(false),
            Some(energy_rate),
        )
    }

    /// An ejector with explicit rates (`(tile, chemicalRate, fluidRate, energyRate)`).
    pub fn with_rates(
        host: Arc<dyn ComponentHost>,
        chemical_rate: RateSupplier,
        fluid_rate: RateSupplier,
        energy_rate: Option<RateSupplier>,
    ) -> Self {
        Self {
            host,
            configs: Mutex::new(BTreeMap::new()),
            chemical_rate,
            fluid_rate,
            energy_rate,
            can_eject: None,
            can_chemical_tank_eject: None,
            can_fluid_tank_eject: None,
            transporter_ejector: None,
            state: Arc::new(Mutex::new(EjectorState::default())),
        }
    }

    fn lock(&self) -> MutexGuard<'_, EjectorState> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// The types this ejector outputs, from the machine's side config (`setOutputData`).
    pub fn set_output_data(
        self,
        config: &super::config::TileComponentConfig,
        types: &[TransmissionType],
    ) -> Self {
        {
            let mut configs = self
                .configs
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            for kind in types {
                if let Some(info) = config.config_for(*kind) {
                    configs.insert(*kind, info);
                }
            }
        }
        self
    }

    /// A predicate that can veto ejecting a type (`setCanEject`).
    pub fn set_can_eject(mut self, can_eject: EjectPredicate) -> Self {
        self.can_eject = Some(can_eject);
        self
    }

    /// A predicate that can veto ejecting one chemical tank (`setCanChemicalTankEject`).
    pub fn set_can_chemical_tank_eject(mut self, can_eject: ChemicalTankPredicate) -> Self {
        self.can_chemical_tank_eject = Some(can_eject);
        self
    }

    /// A predicate that can veto ejecting one fluid tank (`setCanFluidTankEject`).
    pub fn set_can_fluid_tank_eject(mut self, can_eject: FluidTankPredicate) -> Self {
        self.can_fluid_tank_eject = Some(can_eject);
        self
    }

    /// Overrides the transporter ejector used for this component instance (defaults to the
    /// process-wide [`transporter_ejector`] installed at server startup).
    pub fn set_transporter_ejector(mut self, ejector: Arc<dyn TransporterEjector>) -> Self {
        self.transporter_ejector = Some(ejector);
        self
    }

    /// Whether `kind` is ejecting right now (`isEjecting`).
    pub fn is_ejecting(&self, info: &ConfigInfo, kind: TransmissionType) -> bool {
        info.is_ejecting() && self.can_eject.as_ref().is_none_or(|can| can(kind))
    }

    /// The configured types, for a test or a menu.
    pub fn configured_types(&self) -> Vec<TransmissionType> {
        self.configs
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .keys()
            .copied()
            .collect()
    }

    /// `hasStrictInput`.
    pub fn strict_input(&self) -> bool {
        self.lock().strict_input
    }

    /// `setStrictInput`: save a change.
    pub fn set_strict_input(&self, strict: bool) {
        let mut state = self.lock();
        if state.strict_input != strict {
            state.strict_input = strict;
            drop(state);
            self.host.mark_for_save();
        }
    }

    /// `getOutputColor`.
    pub fn output_color(&self) -> Option<EnumColor> {
        self.lock().output_color
    }

    /// `setOutputColor`: save a change.
    pub fn set_output_color(&self, color: Option<EnumColor>) {
        let mut state = self.lock();
        if state.output_color != color {
            state.output_color = color;
            drop(state);
            self.host.mark_for_save();
        }
    }

    /// `isInputSideEnabled`: a side the item config disabled takes no input colour.
    pub fn is_input_side_enabled(&self, side: RelativeSide) -> bool {
        let configs = self
            .configs
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        configs
            .get(&TransmissionType::Item)
            .is_none_or(|info| info.is_side_enabled(side))
    }

    /// `setInputColor`: save a change on an enabled side.
    pub fn set_input_color(&self, side: RelativeSide, color: Option<EnumColor>) {
        if !self.is_input_side_enabled(side) {
            return;
        }
        let mut state = self.lock();
        if state.input_colors[side.ordinal()] != color {
            state.input_colors[side.ordinal()] = color;
            drop(state);
            self.host.mark_for_save();
        }
    }

    /// `getInputColor`.
    pub fn input_color(&self, side: RelativeSide) -> Option<EnumColor> {
        self.lock().input_colors[side.ordinal()]
    }

    /// `incrementInputColor`.
    pub fn increment_input_color(&self, side: RelativeSide) {
        if !self.is_input_side_enabled(side) {
            return;
        }
        let next = increment(self.input_color(side));
        self.lock().input_colors[side.ordinal()] = next;
        self.host.mark_for_save();
    }

    /// `decrementInputColor`.
    pub fn decrement_input_color(&self, side: RelativeSide) {
        if !self.is_input_side_enabled(side) {
            return;
        }
        let next = decrement(self.input_color(side));
        self.lock().input_colors[side.ordinal()] = next;
        self.host.mark_for_save();
    }

    /// `incrementOutputColor`.
    pub fn increment_output_color(&self) {
        let next = increment(self.output_color());
        self.lock().output_color = next;
        self.host.mark_for_save();
    }

    /// `decrementOutputColor`.
    pub fn decrement_output_color(&self) {
        let next = decrement(self.output_color());
        self.lock().output_color = next;
        self.host.mark_for_save();
    }

    /// `TileComponentEjector.tickServer`: push every ejecting type's output out.
    pub fn tick_server(&self, host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) {
        if let Err(error) = self.tick_server_with_shuffle(host, level, pos, None) {
            log::warn!("Ejector at {pos:?} refused item ejection: {error:?}");
        }
    }

    /// `TileComponentEjector.tickServer` with an optional independent shuffle stream for
    /// multi-slot output inventories (`InventoryUtils.getEjectItemMap`, `InventoryUtils.java:163`).
    ///
    /// When `shuffle_random` is `None`:
    /// - Single-slot output lists require zero random draws and eject normally.
    /// - Multi-slot output lists return [`EjectItemError::UnsupportedMultiSlotShuffle`] without
    ///   borrowing the level's random stream or mutating any slot or neighbour (B3).
    pub fn tick_server_with_shuffle<'r>(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        mut shuffle_random: Option<&mut (dyn RandomSource + 'r)>,
    ) -> Result<(), EjectItemError> {
        let mut item_error = None;
        // Loop the array to avoid an iterator, as Java does.
        for kind in TransmissionType::ALL {
            let Some(info) = self
                .configs
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .get(&kind)
                .cloned()
            else {
                continue;
            };
            if !self.is_ejecting(&info, kind) {
                continue;
            }
            match kind {
                TransmissionType::Item => {
                    if self.lock().tick_delay == 0 {
                        if let Err(error) = self.output_items_with_random(
                            host,
                            level,
                            pos,
                            &info,
                            shuffle_random.as_deref_mut(),
                        ) {
                            item_error = Some(error);
                        }
                    } else {
                        self.lock().tick_delay -= 1;
                    }
                }
                TransmissionType::Heat => {}
                _ => self.eject_resource(host, level, pos, kind, &info),
            }
        }
        match item_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// The world sides showing `data_type` (`getSidesForData`), in `Direction` order.
    fn sides_for_data(
        &self,
        info: &ConfigInfo,
        facing: Direction,
        data_type: DataType,
    ) -> Vec<Direction> {
        let side_config = info.side_config();
        Direction::ALL
            .into_iter()
            .filter(|direction| {
                let side = RelativeSide::from_directions(facing, *direction);
                side_config[side.ordinal()] == data_type
            })
            .collect()
    }

    /// `outputItems`: one pass over the item output data types, ten ticks apart
    /// (`TileComponentEjector.java:263-320`).
    fn output_items_with_random<'r>(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        info: &ConfigInfo,
        mut shuffle_random: Option<&mut (dyn RandomSource + 'r)>,
    ) -> Result<(), EjectItemError> {
        let facing = self.host.facing();
        let output_color = self.output_color();
        let mut first_error = None;
        for data_type in info.supported_data_types() {
            if !data_type.can_output() {
                continue;
            }
            let Some(slot_info) = info.slot_info(data_type) else {
                continue;
            };
            let Some(inventory) = slot_info.as_any().downcast_ref::<InventorySlotInfo>() else {
                continue;
            };
            if slot_info.is_empty() {
                continue;
            }
            let outputs = self.sides_for_data(info, facing, data_type);
            if outputs.is_empty() {
                continue;
            }
            // Build the eject map lazily on the first connected side, matching
            // `TileComponentEjector.java:282-301`: if no output side has a neighbour
            // capability or transporter, `InventoryUtils.getEjectItemMap` is never called.
            let mut request: Option<Vec<ItemRequest>> = None;
            for side in outputs {
                let target_pos = offset(pos, side);
                let transporter: Option<&dyn TransporterEjector> = match &self.transporter_ejector {
                    Some(custom) => Some(custom.as_ref()),
                    None => transporter_ejector().map(|global| global as &dyn TransporterEjector),
                };
                let capability = if transporter.is_none() {
                    level.capability(host, &mod_api::ITEMS, target_pos, Some(side.opposite()))
                } else {
                    None
                };
                if transporter.is_none() && capability.is_none() {
                    // Skip sides with nothing to receive.
                    continue;
                }
                let built = match request.as_mut() {
                    Some(existing) => existing,
                    None => {
                        let built = match build_item_request_with_random(
                            host,
                            &inventory.slots,
                            shuffle_random.as_deref_mut(),
                        ) {
                            Ok(built) => built,
                            Err(error) => {
                                if first_error.is_none() {
                                    first_error = Some(error);
                                }
                                break;
                            }
                        };
                        if built.is_empty() {
                            break;
                        }
                        request.insert(built)
                    }
                };
                let moved = if let Some(transporter) = transporter {
                    match eject_one_via_transporter(
                        host,
                        transporter,
                        level,
                        pos,
                        side,
                        target_pos,
                        output_color,
                        built,
                    ) {
                        TransporterOutcome::Moved => true,
                        TransporterOutcome::HandledNoMove => false,
                        TransporterOutcome::NotATransporter => {
                            let Some(handler) = level.capability(
                                host,
                                &mod_api::ITEMS,
                                target_pos,
                                Some(side.opposite()),
                            ) else {
                                continue;
                            };
                            eject_one_request(host, &handler, built)
                        }
                    }
                } else {
                    let Some(handler) = capability else {
                        continue;
                    };
                    eject_one_request(host, &handler, built)
                };
                if moved && built.iter().all(|entry| entry.count <= 0) {
                    break;
                }
            }
        }
        self.lock().tick_delay = TICKS_PER_HALF_SECOND;
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// `eject`: chemicals, fluids and energy, shared among the accepting sides.
    fn eject_resource(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        kind: TransmissionType,
        info: &ConfigInfo,
    ) {
        match kind {
            TransmissionType::Chemical => self.eject_chemical(host, level, pos, info),
            TransmissionType::Fluid => self.eject_fluid(host, level, pos, info),
            TransmissionType::Energy => self.eject_energy(host, level, pos, info),
            TransmissionType::Item | TransmissionType::Heat => {}
        }
    }
}

/// The rate an ejector reads from `general.auto_eject` when the machine passes none: 1000 mB/tick for
/// a fluid, 1000 mB/tick for a chemical (`MekanismConfig.general.fluidAutoEjectRate`).
fn configured_rate(chemical: bool) -> RateSupplier {
    Arc::new(move || {
        if chemical {
            MekanismConfig::general().chemical_auto_eject_rate.get()
        } else {
            MekanismConfig::general().fluid_auto_eject_rate.get()
        }
    })
}

/// One item the ejector wants to send, from one slot (`HandlerTransitRequest.ItemData`).
struct ItemRequest {
    slot: Arc<dyn InventorySlot>,
    resource: ItemResource,
    /// How much is still to send.
    count: i32,
}

/// `InventoryUtils.getEjectItemMap` (`InventoryUtils.java:160-177`): the slots' contents in
/// `Collections.shuffle` order, each with what a simulated `EXTERNAL` extraction would take.
///
/// Single-slot lists require zero draws and succeed without an RNG. Multi-slot lists require an
/// independent `RandomSource` matching Java's `Collections.shuffle` stream (`GAP(B3)`): when
/// `shuffle_random` is `None`, the call refuses cleanly with
/// [`EjectItemError::UnsupportedMultiSlotShuffle`] instead of stealing from the level's random
/// stream or fabricating a synthetic seed.
fn build_item_request_with_random<'r>(
    host: &mut dyn ServerHost,
    slots: &[Arc<dyn InventorySlot>],
    shuffle_random: Option<&mut (dyn RandomSource + 'r)>,
) -> Result<Vec<ItemRequest>, EjectItemError> {
    let mut order: Vec<usize> = (0..slots.len()).collect();
    // GAP(B3): InventoryUtils.java:163 calls Collections.shuffle with Java's independent
    // process-wide Random. Sunrise exposes only the level's stream (world/random.rs:259 keeps
    // unique seeding private), so multi-slot ejection without an explicit stream is refused
    // rather than substituting the level RNG or a fabricated seed.
    if order.len() > 1 {
        let Some(random) = shuffle_random else {
            return Err(EjectItemError::UnsupportedMultiSlotShuffle {
                slot_count: order.len(),
            });
        };
        let size = i32::try_from(order.len()).map_err(|_| EjectItemError::SlotCountOverflow)?;
        for end in (2..=size).rev() {
            let swap = random.next_int_bound(end) as usize;
            order.swap(end as usize - 1, swap);
        }
    }
    let mut request = Vec::new();
    for index in order {
        let slot = &slots[index];
        let Some(resource) = slot.resource() else {
            continue;
        };
        let wanted = slot.amount_as_int();
        if wanted <= 0 {
            continue;
        }
        // A simulated extraction: the transaction always aborts, keeping the slot as it was.
        let extracted = match mekanism_api::transaction::simulate(host, |host, tx| {
            slot.extract(&resource, wanted, host, tx, AutomationType::External)
        }) {
            Ok(amount) => amount,
            Err(error) => {
                log::error!("Failed to simulate extraction from ejector slot {index}: {error:?}");
                return Err(EjectItemError::SimulationFailed { index });
            }
        };
        if extracted > 0 {
            request.push(ItemRequest {
                slot: Arc::clone(slot),
                resource,
                count: extracted,
            });
        }
    }
    Ok(request)
}

/// Outcome of attempting to eject into a neighbouring logistical transporter.
enum TransporterOutcome {
    /// Target was a logistical transporter and at least one item moved and committed.
    Moved,
    /// Target was a logistical transporter, handled the attempt, and accepted nothing.
    HandledNoMove,
    /// Target is not a logistical transporter: fall through to ordinary `ITEMS` capability.
    NotATransporter,
}

/// `TransitRequest#eject`'s `target instanceof TransporterItemHandler` branch plus `useAll`
/// (`TransitRequest.java:89-93`, `TileComponentEjector.java:303-313`).
#[allow(clippy::too_many_arguments)]
fn eject_one_via_transporter(
    host: &mut dyn ServerHost,
    transporter: &dyn TransporterEjector,
    level: LevelRef,
    from_pos: [i32; 3],
    side: Direction,
    target_pos: [i32; 3],
    output_color: Option<EnumColor>,
    request: &mut [ItemRequest],
) -> TransporterOutcome {
    let mut saw_transporter = false;
    for entry in request.iter_mut() {
        if entry.count <= 0 {
            continue;
        }
        let amount = entry.count;
        let resource = entry.resource.clone();
        let slot = Arc::clone(&entry.slot);
        #[derive(Debug)]
        enum StepAbort {
            NotATransporter,
            Refused,
            Failed(TransactionError<Overanswered>),
        }
        let outcome = host.transaction::<i32, StepAbort>(|host, tx| {
            let Some(inserted) = transporter.eject_into_transporter(
                host,
                level,
                from_pos,
                side,
                target_pos,
                &resource,
                amount,
                output_color,
                tx,
            ) else {
                return Err(StepAbort::NotATransporter);
            };
            let inserted = inserted.map_err(StepAbort::Failed)?;
            if inserted <= 0 {
                return Ok(0);
            }
            let taken = slot
                .extract(&resource, inserted, host, tx, AutomationType::External)
                .map_err(|e| StepAbort::Failed(e.into_transaction_error()))?;
            if taken == inserted {
                Ok(taken)
            } else {
                Err(StepAbort::Refused)
            }
        });
        match outcome {
            Ok(moved) => {
                saw_transporter = true;
                if moved > 0 {
                    entry.count -= moved;
                    return TransporterOutcome::Moved;
                }
            }
            Err(TransactionError::Aborted(StepAbort::NotATransporter)) => {
                return TransporterOutcome::NotATransporter;
            }
            Err(TransactionError::Aborted(StepAbort::Refused)) => {
                saw_transporter = true;
                continue;
            }
            Err(TransactionError::Aborted(StepAbort::Failed(error))) => {
                log::error!(
                    "Failed ejecting {resource:?} to transporter at {target_pos:?}: {error:?}"
                );
                return TransporterOutcome::HandledNoMove;
            }
            Err(error) => {
                log::error!(
                    "Failed ejecting {resource:?} to transporter at {target_pos:?}: {error:?}"
                );
                return TransporterOutcome::HandledNoMove;
            }
        }
    }
    if saw_transporter {
        TransporterOutcome::HandledNoMove
    } else {
        TransporterOutcome::NotATransporter
    }
}

/// `TransitRequest#addToInventoryUnchecked` plus the caller's `useAll`: insert one entry into
/// `handler`, and take the inserted amount out of the slot in the same transaction.
///
/// Returns whether anything moved.
fn eject_one_request(
    host: &mut dyn ServerHost,
    handler: &dyn ResourceHandler<ItemResource>,
    request: &mut [ItemRequest],
) -> bool {
    for entry in request.iter_mut() {
        if entry.count <= 0 {
            continue;
        }
        let amount = entry.count;
        let resource = entry.resource.clone();
        let slot = Arc::clone(&entry.slot);
        let moved = match host.transaction::<_, TransferAbort<TransactionError<Overanswered>>>(
            |host, tx| {
                let inserted = handler
                    .insert(host, tx, &resource, amount as u32)
                    .map_err(TransferAbort::Failed)? as i32;
                if inserted <= 0 {
                    return Ok(0);
                }
                let taken = slot
                    .extract(&resource, inserted, host, tx, AutomationType::External)
                    .map_err(|e| TransferAbort::Failed(e.into_transaction_error()))?;
                if taken == inserted {
                    Ok(taken)
                } else {
                    Err(TransferAbort::Refused)
                }
            },
        ) {
            Ok(moved) => moved,
            Err(TransactionError::Aborted(TransferAbort::Refused)) => continue,
            Err(error) => {
                log::error!("Failed ejecting {resource:?}: {error:?}");
                return false;
            }
        };
        if moved > 0 {
            entry.count -= moved;
            return true;
        }
    }
    false
}

/// The position one block along `direction`.
fn offset(pos: [i32; 3], direction: Direction) -> [i32; 3] {
    let [dx, dy, dz] = direction.normal();
    [pos[0] + dx, pos[1] + dy, pos[2] + dz]
}

impl TileComponentEjector {
    /// The chemical tanks to eject from, each with the sides that carry its data type.
    fn chemical_outputs(
        &self,
        info: &ConfigInfo,
        facing: Direction,
    ) -> Vec<(Arc<dyn ChemicalTank>, Vec<Direction>)> {
        let mut outputs: Vec<(Arc<dyn ChemicalTank>, Vec<Direction>)> = Vec::new();
        for data_type in info.supported_data_types() {
            if !data_type.can_output() {
                continue;
            }
            let Some(slot_info) = info.slot_info(data_type) else {
                continue;
            };
            if slot_info.is_empty() {
                continue;
            }
            let sides = self.sides_for_data(info, facing, data_type);
            if sides.is_empty() {
                continue;
            }
            let Some(chemical) = slot_info.as_any().downcast_ref::<ChemicalSlotInfo>() else {
                continue;
            };
            for tank in &chemical.tanks {
                if tank.is_empty() {
                    continue;
                }
                if let Some(can_eject) = &self.can_chemical_tank_eject
                    && !can_eject(data_type, tank)
                {
                    continue;
                }
                push_output(&mut outputs, Arc::clone(tank), &sides);
            }
        }
        outputs
    }

    /// The fluid tanks to eject from, each with the sides that carry its data type.
    fn fluid_outputs(
        &self,
        info: &ConfigInfo,
        facing: Direction,
    ) -> Vec<(Arc<dyn FluidTank>, Vec<Direction>)> {
        let mut outputs: Vec<(Arc<dyn FluidTank>, Vec<Direction>)> = Vec::new();
        for data_type in info.supported_data_types() {
            if !data_type.can_output() {
                continue;
            }
            let Some(slot_info) = info.slot_info(data_type) else {
                continue;
            };
            if slot_info.is_empty() {
                continue;
            }
            let sides = self.sides_for_data(info, facing, data_type);
            if sides.is_empty() {
                continue;
            }
            let Some(fluid) = slot_info.as_any().downcast_ref::<FluidSlotInfo>() else {
                continue;
            };
            for tank in &fluid.tanks {
                if tank.is_empty() {
                    continue;
                }
                if let Some(can_eject) = &self.can_fluid_tank_eject
                    && !can_eject(data_type, tank)
                {
                    continue;
                }
                push_output(&mut outputs, Arc::clone(tank), &sides);
            }
        }
        outputs
    }

    /// `eject` for chemicals: extract up to the rate, share it, and take out what was sent.
    fn eject_chemical(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        info: &ConfigInfo,
    ) {
        let facing = self.host.facing();
        for (tank, sides) in self.chemical_outputs(info, facing) {
            let Some(resource) = tank.resource() else {
                continue;
            };
            let rate = (self.chemical_rate)();
            let found: Vec<_> = sides
                .iter()
                .filter_map(|side| {
                    level.capability(host, &CHEMICALS, offset(pos, *side), Some(side.opposite()))
                })
                .collect();
            let mut target = ResourceHandlers::new(found.iter().collect(), resource.clone());
            emit_to_target(
                host,
                &mut target,
                |host, tx, amount| {
                    tank.extract(&resource, amount, host, tx, AutomationType::Internal)
                },
                rate,
            );
        }
    }

    /// `eject` for fluids: as for chemicals, with the fluid rate.
    fn eject_fluid(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        info: &ConfigInfo,
    ) {
        let facing = self.host.facing();
        for (tank, sides) in self.fluid_outputs(info, facing) {
            let Some(resource) = tank.resource() else {
                continue;
            };
            let rate = (self.fluid_rate)();
            let found: Vec<_> = sides
                .iter()
                .filter_map(|side| {
                    level.capability(
                        host,
                        &mod_api::FLUIDS,
                        offset(pos, *side),
                        Some(side.opposite()),
                    )
                })
                .collect();
            let mut target = ResourceHandlers::new(found.iter().collect(), resource.clone());
            emit_to_target(
                host,
                &mut target,
                |host, tx, amount| {
                    tank.extract(&resource, amount, host, tx, AutomationType::Internal)
                },
                rate,
            );
        }
    }

    /// The energy containers to eject from, each with the union of sides carrying its outputting
    /// data types (`TileComponentEjector.java:180-215`, `addData`).
    fn energy_outputs(
        &self,
        info: &ConfigInfo,
        facing: Direction,
    ) -> Vec<(Arc<dyn EnergyContainer>, Vec<Direction>)> {
        let mut outputs: Vec<(Arc<dyn EnergyContainer>, Vec<Direction>)> = Vec::new();
        for data_type in info.supported_data_types() {
            if !data_type.can_output() {
                continue;
            }
            let Some(slot_info) = info.slot_info(data_type) else {
                continue;
            };
            if slot_info.is_empty() {
                continue;
            }
            let Some(energy) = slot_info.as_any().downcast_ref::<EnergySlotInfo>() else {
                continue;
            };
            let Some(container) = energy.container.clone() else {
                continue;
            };
            let sides = self.sides_for_data(info, facing, data_type);
            if sides.is_empty() {
                continue;
            }
            push_output(&mut outputs, container, &sides);
        }
        outputs
    }

    /// `eject` for energy: the container's own contents when no rate was given, as Java's
    /// `energyEjectRate == null` path (`TileComponentEjector.java:224-228`).
    fn eject_energy(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        info: &ConfigInfo,
    ) {
        let facing = self.host.facing();
        for (container, sides) in self.energy_outputs(info, facing) {
            let amount = match &self.energy_rate {
                Some(rate) => rate(),
                None => container.amount_as_long().min(i64::from(i32::MAX)) as i32,
            };
            let found: Vec<_> = sides
                .iter()
                .filter_map(|side| {
                    level.capability(
                        host,
                        &mod_api::ENERGY,
                        offset(pos, *side),
                        Some(side.opposite()),
                    )
                })
                .collect();
            let mut target = EnergyHandlers::new(found.iter().collect());
            emit_to_target(
                host,
                &mut target,
                |host, tx, amount| {
                    container.extract_energy(amount, host, tx, AutomationType::Internal)
                },
                amount,
            );
        }
    }
}

/// Merges `container` into `outputs`, adding `sides` to the entry that already names it
/// (`Target.addHandler`'s identity map).
fn push_output<T: ?Sized>(
    outputs: &mut Vec<(Arc<T>, Vec<Direction>)>,
    container: Arc<T>,
    sides: &[Direction],
) {
    if let Some((_, existing)) = outputs
        .iter_mut()
        .find(|(known, _)| Arc::ptr_eq(known, &container))
    {
        for side in sides {
            if !existing.contains(side) {
                existing.push(*side);
            }
        }
    } else {
        outputs.push((container, sides.to_vec()));
    }
}

/// `ResourceUtils.emit` / `EnergyUtils.emit`: take up to `amount` out of the container and share it
/// among `target`'s handlers with E5's `EmitUtils.sendToAcceptors` (`lib/distribution`).
///
/// The extraction is done twice, as Java does: once in a nested transaction that always aborts, to
/// learn how much the container can give, and then for real, for exactly what the neighbours took.
fn emit_to_target<T: Target, E: std::fmt::Debug>(
    host: &mut dyn ServerHost,
    target: &mut T,
    extract: impl Fn(&mut dyn ServerHost, &TransactionContext, i32) -> Result<i32, E>,
    amount: i32,
) {
    if amount <= 0 || target.is_empty() {
        return;
    }
    let result = host.transaction::<_, TransferAbort<mod_api::TransactionError<E>>>(|host, tx| {
        let available =
            mekanism_api::transaction::simulate(host, |host, probe| extract(host, probe, amount))
                .map_err(TransferAbort::Failed)?;
        if available <= 0 {
            return Ok(());
        }
        // At most one target per block face, and available is an i32.
        let mut split = SplitInfo::new(i64::from(available), target.len() as u32);
        let mut needed = Needed::new();
        let sent = send_to_acceptors(host, tx, target, &mut split, &mut needed);
        if sent == 0 {
            return Ok(());
        }
        let Ok(sent) = i32::try_from(sent) else {
            return Err(TransferAbort::Refused);
        };
        let taken = extract(host, tx, sent)
            .map_err(|e| TransferAbort::Failed(mod_api::TransactionError::Aborted(e)))?;
        if taken != sent {
            return Err(TransferAbort::Refused);
        }
        Ok(())
    });
    if let Err(error) = result {
        log::error!("Ejector transfer rolled back: {error:?}");
    }
}

impl TileComponentEjector {
    /// `deserialize`: the strict-input flag, the output colour and the six input colours.
    pub fn deserialize(&self, tag: &mod_api::Compound) {
        let mut state = self.lock();
        state.strict_input = matches!(
            tag.get(&JavaString::from(serialization_constants::STRICT_INPUT)),
            Some(Tag::Byte(1))
        );
        state.output_color = tag
            .get(&JavaString::from(serialization_constants::COLOR))
            .and_then(|value| match value {
                Tag::String(name) => EnumColor::from_serialized_name(&name.to_string_lossy()),
                _ => None,
            });
        match tag.get(&JavaString::from(serialization_constants::INPUT_COLOR)) {
            Some(Tag::IntArray(colors)) => {
                for (index, color) in colors.iter().enumerate().take(6) {
                    state.input_colors[index] = read_color(*color);
                }
            }
            _ => state.input_colors = [None; 6],
        }
    }

    /// `serialize`: the strict-input flag when set, the output colour, and the input colours when any
    /// side has one.
    pub fn serialize(&self, tag: &mut mod_api::Compound) {
        let state = self.lock();
        if state.strict_input {
            tag.insert(
                JavaString::from(serialization_constants::STRICT_INPUT),
                Tag::Byte(1),
            );
        }
        if let Some(color) = state.output_color {
            tag.insert(
                JavaString::from(serialization_constants::COLOR),
                Tag::String(JavaString::from(color.registry_prefix())),
            );
        }
        let mut colors = [NO_COLOR; 6];
        let mut any = false;
        for (index, color) in state.input_colors.iter().enumerate() {
            colors[index] = color_index(*color);
            if color.is_some() {
                any = true;
            }
        }
        if any {
            tag.insert(
                JavaString::from(serialization_constants::INPUT_COLOR),
                Tag::IntArray(colors.to_vec()),
            );
        }
    }
}

impl TileComponent for TileComponentEjector {
    fn component_key(&self) -> &str {
        serialization_constants::COMPONENT_EJECTOR
    }

    fn save(&self, tag: &mut mod_api::Compound) {
        self.serialize(tag);
    }

    fn load_tag(&mut self, tag: &mod_api::Compound) {
        self.deserialize(tag);
    }

    fn track(&self, tracked: &mut mekanism_menus::sync::TrackedList) {
        // Strict input, then the output colour's index, then each input colour's, in side order.
        let state = Arc::clone(&self.state);
        let write = Arc::clone(&self.state);
        let host = Arc::clone(&self.host);
        tracked.track(mekanism_menus::sync::Syncable::create(
            false,
            move || {
                state
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .strict_input
            },
            move |strict| {
                let mut state = write.lock().unwrap_or_else(|poison| poison.into_inner());
                if state.strict_input != strict {
                    state.strict_input = strict;
                    drop(state);
                    host.mark_for_save();
                }
            },
        ));
        let output = Arc::clone(&self.state);
        let output_write = Arc::clone(&self.state);
        tracked.track(mekanism_menus::sync::Syncable::create(
            NO_COLOR,
            move || {
                color_index(
                    output
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .output_color,
                )
            },
            move |index| {
                output_write
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .output_color = read_color(index);
            },
        ));
        for side in RelativeSide::ALL {
            let read = Arc::clone(&self.state);
            let write = Arc::clone(&self.state);
            tracked.track(mekanism_menus::sync::Syncable::create(
                NO_COLOR,
                move || {
                    color_index(
                        read.lock()
                            .unwrap_or_else(|poison| poison.into_inner())
                            .input_colors[side.ordinal()],
                    )
                },
                move |index| {
                    write
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .input_colors[side.ordinal()] = read_color(index);
                },
            ));
        }
    }
}

#[cfg(test)]
mod tests;
