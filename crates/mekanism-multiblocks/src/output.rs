// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Where a multiblock's valve emits to (`MultiblockData.OutputTarget`, `CapabilityOutputTarget`,
//! `AdvancedCapabilityOutputTarget`, `getActiveOutputs`), and the boiler valve's three modes.
//!
//! Java's multiblock keeps one capability cache per valve side and, each tick, collects the ones
//! whose predicate says they may output and hands them to `ResourceUtils.emit`/`EnergyUtils.emit`.
//! Package E8 left these to this package because they hold [`BlockCapabilityCache`]s, which are B1's
//! holder types.
//!
//! # The shape
//!
//! [`Output`] is one output: a capability cache plus a predicate. Java's two predicates are kept
//! distinct, because one takes the multiblock's per-valve mode:
//!
//! - [`OutputPredicate::Active`] answers `canOutput()`: the induction port and the SPS port output
//!   only in output mode, which is the block entity's own active flag;
//! - [`OutputPredicate::Mode`] answers `canOutput(mode)`: the boiler's valve decides per mode, so
//!   one cache can carry steam or cooled coolant.
//!
//! The mode is [`Outputs`]' second type parameter, [`OutputMode`]: each multiblock owns its own
//! mode enum (the boiler's [`BoilerValveMode`], the fission reactor's `FissionPortMode`), and the
//! mode answers whether it exposes anything at all. A multiblock whose outputs ignore a mode uses
//! the unit mode and passes `None` ([`Outputs::emit_energy`], [`Outputs::emit_energy_from`], the
//! fusion reactor's ports).
//!
//! The caches are **not** held by the multiblock's data: `dyn ResourceHandler` is not `Send`, and a
//! multiblock's data is `Send + Sync` (it is shared behind an `Arc<Mutex<…>>`). Java's tile owns the
//! targets, and so does the port's: `tick_server(host, tx, outputs)` takes them from the tile.
//!
//! # Emitting
//!
//! [`BlockCapabilityCache::get`] borrows the cache mutably, so the port cannot hand a list of
//! handlers to the split emit at once. [`EmitResource`]/[`EmitEnergy`] are [`Target`]s that poll one
//! cache when they are asked about it, which keeps Mekanism's even split ([`SplitInfo`]) and its
//! per-handler probe exactly; package E7 met the same shape in
//! `TransporterNetwork::visit_acceptors`.
//!
//! # The source's exact extraction
//!
//! Java's two container emits (`ResourceUtils.java:112-127`, `EnergyUtils.java:73-92`) probe the
//! source in a rolled-back transaction, send what it could give, and then extract **exactly what
//! the targets took** in a transaction that commits only when the source gave back that same
//! amount. A source that falls short undoes the targets' writes with the extraction, and the emit
//! answers zero. [`emit_checked`] is that one step for both, so a multiblock's valves, a turbine's
//! vents and a reactor's ports all share it.
//!
//! # Tick cost
//!
//! An emit walks the outputs once to find the active ones, then polls each active cache once per
//! handler it asks; with no valve, no cache is touched. The active list and the split's `Needed`
//! scratch are reused, so a tick allocates nothing after the first one.

use mekanism_api::AutomationType;
use mekanism_api::energy::{EnergyContainer, EnergyHandler};
use mekanism_api::resource::ResourceContainer;
use mekanism_multiblock::cache::CacheResult;
use mekanism_transmitters::distribution::{
    Needed, SplitInfo, Target, saturated_int, send_to_acceptors,
};
use mod_api::ResourceHandler;
use mod_api::{
    BlockCapabilityCache, HostTransaction, ServerHost, TransactionContext, TransactionError,
};
use std::sync::Arc;

/// The boiler's valve modes (`AttributeStateBoilerValveMode.BoilerValveMode`).
///
/// A boiler valve is a casing whose whole job is to say which of the boiler's tanks it exposes:
/// the water in, the steam out, or the cooled coolant out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BoilerValveMode {
    /// `INPUT`: the water tank in, and the heated coolant tank in.
    #[default]
    Input,
    /// `OUTPUT_STEAM`: the steam tank out.
    OutputSteam,
    /// `OUTPUT_COOLANT`: the cooled coolant tank out.
    OutputCoolant,
}

impl BoilerValveMode {
    /// Every mode, in ordinal order (`BoilerValveMode.values()`).
    pub const ALL: [Self; 3] = [Self::Input, Self::OutputSteam, Self::OutputCoolant];

    /// The next mode (`getNext`: INPUT → OUTPUT_STEAM → OUTPUT_COOLANT → INPUT).
    pub const fn next(self) -> Self {
        match self {
            Self::Input => Self::OutputSteam,
            Self::OutputSteam => Self::OutputCoolant,
            Self::OutputCoolant => Self::Input,
        }
    }

    /// The previous mode (`getPrevious`).
    pub const fn previous(self) -> Self {
        match self {
            Self::Input => Self::OutputCoolant,
            Self::OutputSteam => Self::Input,
            Self::OutputCoolant => Self::OutputSteam,
        }
    }

    /// The mode's serialized name, which the block's `mode` state property carries
    /// (`StringRepresentable`).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::OutputSteam => "output_steam",
            Self::OutputCoolant => "output_coolant",
        }
    }

    /// A mode from its serialized name (`StringRepresentable.fromEnum`).
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "input" => Some(Self::Input),
            "output_steam" => Some(Self::OutputSteam),
            "output_coolant" => Some(Self::OutputCoolant),
            _ => None,
        }
    }
}

/// A multiblock's per-valve mode (`AdvancedCapabilityOutputTarget`'s `DATA` type parameter).
///
/// A mode says two things about a valve: whether it exposes anything at all — the boiler's
/// [`BoilerValveMode::Input`] and the fission reactor's `INPUT` do not — and which of the
/// multiblock's tanks it exposes, which is the tank the caller hands to
/// [`Outputs::emit_resource`] (`OUTPUT_STEAM` the steam tank, `OUTPUT_COOLANT` the cooled coolant or
/// heated coolant, `OUTPUT_WASTE` the waste). The trait answers the first half; the caller's tank
/// answers the second.
pub trait OutputMode: Copy + Send + Sync + 'static {
    /// Whether this mode exposes anything at all (`OutputTarget.canOutput`).
    fn outputs(self) -> bool;
}

impl OutputMode for BoilerValveMode {
    fn outputs(self) -> bool {
        self != Self::Input
    }
}

/// The mode of a multiblock whose outputs carry no mode: every emit is an output
/// (`CapabilityOutputTarget`, whose predicate ignores `DATA`).
impl OutputMode for () {
    fn outputs(self) -> bool {
        true
    }
}

/// When an output may take something (`OutputTarget.canOutput`).
pub enum OutputPredicate<M: OutputMode = ()> {
    /// Always: a valve that is a plain output.
    Always,
    /// When the block entity's active flag is set (`CapabilityOutputTarget`'s `isActive`).
    Active(Arc<dyn Fn() -> bool + Send + Sync>),
    /// When the multiblock's per-valve mode matches (`AdvancedCapabilityOutputTarget`'s
    /// `Predicate<DATA>`).
    Mode(Arc<dyn Fn(M) -> bool + Send + Sync>),
}

impl<M: OutputMode> std::fmt::Debug for OutputPredicate<M> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Always => "Always",
            Self::Active(_) => "Active",
            Self::Mode(_) => "Mode",
        })
    }
}

impl<M: OutputMode> OutputPredicate<M> {
    /// Whether this output is open with `mode`.
    fn is_open(&self, mode: Option<M>) -> bool {
        match (self, mode) {
            (Self::Always, _) => true,
            (Self::Active(check), _) => check(),
            (Self::Mode(check), Some(mode)) => mode.outputs() && check(mode),
            // A mode predicate with no mode to test never opens.
            (Self::Mode(_), None) => false,
        }
    }
}

/// One capability cache a multiblock emits through, with its predicate.
pub struct Output<T: ?Sized + 'static, M: OutputMode = ()> {
    /// The neighbour's handler, looked up once (`cache`).
    pub cache: BlockCapabilityCache<T>,
    /// Whether this output may take anything (`isActive`).
    pub active: OutputPredicate<M>,
}

impl<T: ?Sized + 'static, M: OutputMode> Output<T, M> {
    /// An output through `cache` when `active` says so.
    pub const fn new(cache: BlockCapabilityCache<T>, active: OutputPredicate<M>) -> Self {
        Self { cache, active }
    }
}

/// The output targets of one multiblock (`List<CapabilityOutputTarget<…>>`).
pub struct Outputs<T: ?Sized + 'static, M: OutputMode = ()> {
    outputs: Vec<Output<T, M>>,
    /// The outputs this tick may use, as indices into `outputs` (`getActiveOutputs`' list).
    active: Vec<usize>,
    /// The split's scratch (`EmitUtils`'s `Needed`), kept so a tick does not allocate it again.
    needed: Needed,
}

impl<T: ?Sized + 'static, M: OutputMode> Default for Outputs<T, M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: ?Sized + 'static, M: OutputMode> Outputs<T, M> {
    /// No outputs yet.
    pub fn new() -> Self {
        Self {
            outputs: Vec::new(),
            active: Vec::new(),
            needed: Needed::new(),
        }
    }

    /// Forgets every output (`outputs.clear()`).
    pub fn clear(&mut self) {
        self.outputs.clear();
        self.active.clear();
    }

    /// Adds one (`outputs.add(…)`).
    pub fn push(&mut self, output: Output<T, M>) {
        self.outputs.push(output);
    }

    /// How many outputs there are.
    pub fn len(&self) -> usize {
        self.outputs.len()
    }

    /// Whether there is none.
    pub fn is_empty(&self) -> bool {
        self.outputs.is_empty()
    }

    /// Fills `active` with the indices of outputs that are open for `mode` AND currently resolve
    /// a live capability through their generation-invalidated [`BlockCapabilityCache`]
    /// (`EmitUtils.getHandlersFromCaches(getActiveOutputs(...))`, `EnergyUtils.java:108`,
    /// `ResourceUtils.java:121`).
    fn active_live_for(&mut self, host: &mut dyn ServerHost, mode: Option<M>) -> usize {
        self.active.clear();
        for (index, output) in self.outputs.iter_mut().enumerate() {
            if output.active.is_open(mode) && output.cache.get(host).is_some() {
                self.active.push(index);
            }
        }
        self.active.len()
    }
}

impl<R: Clone + PartialEq + Send + Sync + 'static, M: OutputMode>
    Outputs<dyn ResourceHandler<R>, M>
{
    /// Emits `tank`'s contents to the outputs that may take them
    /// (`ResourceUtils.emit(getActiveOutputs(chemicalOutputTargets, mode), tank, null)`).
    ///
    /// `mode` is the multiblock's per-valve mode; the induction and SPS ports pass `None` and
    /// answer through [`OutputPredicate::Active`]. The source gives back exactly what the targets
    /// took, or the emit is undone (`ResourceUtils.java:112-127`).
    pub fn emit_resource(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        tank: &dyn ResourceContainer<R>,
        mode: Option<M>,
    ) -> CacheResult<i64> {
        if !host.transaction_matches(Some(tx)) {
            return Err(mod_api::InvalidTransactionContext.into());
        }
        let Some(resource) = tank.resource() else {
            return Ok(0);
        };
        let max = tank.amount_as_int();
        if max <= 0 {
            return Ok(0);
        }
        let count = self.active_live_for(host, mode);
        if count == 0 {
            return Ok(0);
        }
        let available = simulate(host, |host, tx| {
            tank.extract(&resource, max, host, tx, AutomationType::Internal)
                .map(i64::from)
        })?;
        if available <= 0 {
            return Ok(0);
        }
        let Self {
            outputs,
            active,
            needed,
        } = self;
        let mut target = EmitResource {
            outputs: &mut outputs[..],
            active: &active[..],
            resource: &resource,
        };
        emit_checked(
            host,
            tx,
            &mut target,
            available,
            needed,
            |host, tx, sent| {
                tank.extract(
                    &resource,
                    capped_i32(sent),
                    host,
                    tx,
                    AutomationType::Internal,
                )
                .map(i64::from)
            },
        )
    }
}

impl<M: OutputMode> Outputs<dyn EnergyHandler, M> {
    /// Splits `energy_to_send` across the outputs that may take it
    /// (`EnergyUtils.emit(targets, energyToSend, transaction)`, Java's amount overload).
    ///
    /// It does not debit anything: the caller owns the accounting (the matrix queues what it gave
    /// out, `queuedOutput.value += sent`). Returns how much was accepted.
    pub fn emit_energy(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        energy_to_send: i64,
    ) -> i64 {
        if !host.transaction_matches(Some(tx)) {
            return 0;
        }
        let available = energy_to_send.max(0);
        if available <= 0 {
            return 0;
        }
        let count = self.active_live_for(host, None);
        if count == 0 {
            return 0;
        }
        let Self {
            outputs,
            active,
            needed,
        } = self;
        let mut split = SplitInfo::new(available, count as u32);
        let mut target = EmitEnergy {
            outputs: &mut outputs[..],
            active: &active[..],
        };
        send_to_acceptors(host, tx, &mut target, &mut split, needed)
    }

    /// Emits `container`'s energy to the outputs that may take it
    /// (`EnergyUtils.emit(getActiveOutputs(energyOutputTargets), energyContainer, null)`).
    ///
    /// The container gives back exactly what the targets took, or the emit is undone
    /// (`EnergyUtils.java:73-92`).
    pub fn emit_energy_from(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        container: &dyn EnergyContainer,
    ) -> CacheResult<i64> {
        if !host.transaction_matches(Some(tx)) {
            return Err(mod_api::InvalidTransactionContext.into());
        }
        let max = capped_i32(container.amount_as_long());
        if max <= 0 {
            return Ok(0);
        }
        let count = self.active_live_for(host, None);
        if count == 0 {
            return Ok(0);
        }
        let available = simulate(host, |host, tx| {
            container
                .extract_energy(max, host, tx, AutomationType::Internal)
                .map(i64::from)
        })?;
        if available <= 0 {
            return Ok(0);
        }
        let Self {
            outputs,
            active,
            needed,
        } = self;
        let mut target = EmitEnergy {
            outputs: &mut outputs[..],
            active: &active[..],
        };
        emit_checked(
            host,
            tx,
            &mut target,
            available,
            needed,
            |host, tx, sent| {
                container
                    .extract_energy(capped_i32(sent), host, tx, AutomationType::Internal)
                    .map(i64::from)
            },
        )
    }
}

/// `Ints.saturatedCast`/`getAmountAsInt`: an amount clamped into Java's `int` range.
fn capped_i32(amount: i64) -> i32 {
    amount.clamp(0, i64::from(i32::MAX)) as i32
}

/// Java's `try (Transaction simulation = Transaction.open(transaction)) { … }`: how much the source
/// could give, asked by extracting inside a transaction that is always rolled back.
fn settle_output<E: std::error::Error + Send + Sync + 'static>(
    outcome: Result<i64, TransactionError<Result<i64, E>>>,
) -> CacheResult<i64> {
    match outcome {
        Ok(sent) | Err(TransactionError::Aborted(Ok(sent))) => Ok(sent),
        Err(TransactionError::Aborted(Err(error))) => Err(error.into()),
        Err(TransactionError::InvalidContext) => Err(mod_api::InvalidTransactionContext.into()),
        Err(TransactionError::Unavailable) => {
            Err(TransactionError::<mod_api::InvalidTransactionContext>::Unavailable.into())
        }
        Err(TransactionError::CommitRefused) => {
            Err(TransactionError::<mod_api::InvalidTransactionContext>::CommitRefused.into())
        }
    }
}

fn simulate<E: std::error::Error + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    extract: impl FnOnce(&mut dyn ServerHost, &TransactionContext) -> Result<i64, E>,
) -> CacheResult<i64> {
    settle_output(host.transaction(|host, tx| Err(extract(host, tx))))
}

/// Java's emit over a container, once the simulation answered `available`.
///
/// The amount is split across `target`, and the whole emit commits only when `extract` gives back
/// exactly what the targets took (`ResourceUtils.java:119-125`, `EnergyUtils.java:85-92`); a short
/// extraction undoes the targets' writes with it and the emit answers `0`.
fn emit_checked<E: std::error::Error + Send + Sync + 'static>(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    target: &mut dyn Target,
    available: i64,
    needed: &mut Needed,
    extract: impl Fn(&mut dyn ServerHost, &TransactionContext, i64) -> Result<i64, E>,
) -> CacheResult<i64> {
    if !host.transaction_matches(Some(tx)) {
        return Err(mod_api::InvalidTransactionContext.into());
    }
    let count = target.len();
    if available <= 0 || count == 0 {
        return Ok(0);
    }
    let mut split = SplitInfo::new(available, count as u32);
    settle_output(host.transaction(|host, tx| {
        let sent = send_to_acceptors(host, tx, target, &mut split, needed);
        // `sent > 0 && container.extract(resourceType, sent, subTransaction, INTERNAL) == sent`
        if sent > 0 && extract(host, tx, sent).map_err(Err)? == sent {
            Ok(sent)
        } else {
            Err(Ok(0))
        }
    }))
}

/// The [`Target`] of a resource emit: one cache polled per handler.
struct EmitResource<'a, R: ?Sized + 'static, M: OutputMode> {
    outputs: &'a mut [Output<dyn ResourceHandler<R>, M>],
    active: &'a [usize],
    resource: &'a R,
}

impl<R: Clone + PartialEq + Send + Sync + 'static, M: OutputMode> Target
    for EmitResource<'_, R, M>
{
    fn len(&self) -> usize {
        self.active.len()
    }

    fn accept(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        amount: i64,
    ) -> i64 {
        let Some(&output_index) = self.active.get(index) else {
            return 0;
        };
        let Some(output) = self.outputs.get_mut(output_index) else {
            return 0;
        };
        let Some(handler) = output.cache.get(host) else {
            return 0;
        };
        match handler.insert(host, tx, self.resource, saturated_int(amount)) {
            Ok(inserted) => i64::from(inserted),
            Err(error) => {
                log::error!("Multiblock output handler refused insertion: {error:?}");
                0
            }
        }
    }
}

/// The [`Target`] of an energy emit: one cache polled per handler.
struct EmitEnergy<'a, M: OutputMode> {
    outputs: &'a mut [Output<dyn EnergyHandler, M>],
    active: &'a [usize],
}

impl<M: OutputMode> Target for EmitEnergy<'_, M> {
    fn len(&self) -> usize {
        self.active.len()
    }

    fn accept(
        &mut self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        amount: i64,
    ) -> i64 {
        let Some(&output_index) = self.active.get(index) else {
            return 0;
        };
        let Some(output) = self.outputs.get_mut(output_index) else {
            return 0;
        };
        let Some(handler) = output.cache.get(host) else {
            return 0;
        };
        match handler.insert(host, tx, saturated_int(amount)) {
            Ok(inserted) => i64::from(inserted),
            Err(error) => {
                log::error!("Multiblock output handler refused insertion: {error:?}");
                0
            }
        }
    }
}

/// The boiler's steam outputs (`BoilerValveMode.OUTPUT_STEAM`).
pub fn steam_mode(mode: BoilerValveMode) -> bool {
    mode == BoilerValveMode::OutputSteam
}

/// The boiler's cooled coolant outputs (`BoilerValveMode.OUTPUT_COOLANT`).
pub fn coolant_mode(mode: BoilerValveMode) -> bool {
    mode == BoilerValveMode::OutputCoolant
}
#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::resource::BasicResourceContainer;
    use mekanism_transmitters::distribution::ResourceHandlers;
    use mod_api::testing::{FakeHost, FakeTank};
    use mod_api::{FLUIDS, FluidIdentity, FluidResource, FluidStack};

    /// The water fluid, without a registry lookup (`FluidIdentity.of_name`).
    fn water() -> FluidResource {
        FluidResource::of(&FluidStack {
            fluid: FluidIdentity::of_name("minecraft:water").expect("a fluid name"),
            amount: 1,
            components: None,
        })
    }

    /// `ResourceUtils.emit`'s steps over a 3 000 mB tank and a 2 000 mB target
    /// (`ResourceUtils.java:112-127`): the simulation answers 3 000, the target takes 2 000, and
    /// the tank gives exactly those 2 000 back, so the emit answers 2 000, the tank keeps 1 000 mB
    /// and the target holds 2 000 mB.
    ///
    /// Driven through [`simulate`] and [`emit_checked`] over Java's handler list, not through
    /// `Outputs::emit_resource`: polling a `BlockCapabilityCache` on `FakeHost` panics in the
    /// generated `BackendMut::level_register_capability_listener`, so the cache walk is the one
    /// step this test leaves to a live level and the arithmetic either side of it is what is
    /// pinned here.
    #[test]
    fn the_emit_takes_exactly_what_the_targets_accepted() {
        let mut host = FakeHost::new();
        let level = host.level.level();
        host.level
            .block_entity([0, 64, 0])
            .tanks
            .push(FakeTank::new(2_000));
        let fluid = water();
        let source = BasicResourceContainer::new(
            3_000,
            |_, _| true,
            |_, _| true,
            |_, _| true,
            None,
            None,
            None,
        )
        .expect("a 3 000 mB tank");
        host.transaction(|host, tx| -> Result<(), ()> {
            source
                .insert(&fluid, 3_000, host, tx, AutomationType::Internal)
                .expect("the water fits");
            Ok(())
        })
        .expect("the fill commits");
        assert_eq!(source.amount_as_long(), 3_000);

        let server: &mut dyn ServerHost = &mut host;
        let target = level
            .capability(server, &FLUIDS, [0, 64, 0], None)
            .expect("the target tank answers");
        let available = simulate(server, |host, tx| {
            source
                .extract(
                    &fluid,
                    source.amount_as_int(),
                    host,
                    tx,
                    AutomationType::Internal,
                )
                .map(i64::from)
        })
        .unwrap();
        assert_eq!(available, 3_000);
        let mut needed = Needed::new();
        let sent = host
            .transaction(|host, tx| -> Result<i64, ()> {
                let mut handlers = ResourceHandlers::new(vec![&target], fluid.clone());
                Ok(emit_checked(
                    host,
                    tx,
                    &mut handlers,
                    available,
                    &mut needed,
                    |host, tx, sent| {
                        source
                            .extract(&fluid, capped_i32(sent), host, tx, AutomationType::Internal)
                            .map(i64::from)
                    },
                )
                .unwrap())
            })
            .expect("the emit commits");
        assert_eq!(sent, 2_000);
        assert_eq!(source.amount_as_long(), 1_000);
        let filled = host
            .level
            .block_entity_at([0, 64, 0])
            .and_then(|entity| entity.tanks.first())
            .expect("the target tank");
        assert_eq!(filled.amount(), 2_000);
    }
}
#[cfg(test)]
mod short_extraction {
    use super::*;
    use mekanism_api::energy::EnergyTransferError;
    use mekanism_transmitters::distribution::EnergyHandlers;
    use mod_api::ENERGY;
    use mod_api::SnapshotJournal;
    use mod_api::testing::{FakeBattery, FakeHost};
    use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
    use std::sync::{Arc, Mutex};

    /// A source that answers the simulation in full but gives back only `gives_back` of the amount
    /// it is asked to extract for real: the container `EnergyUtils.emit`'s check exists for ("in
    /// theory this should always be true").
    struct ShortEnergy {
        held: AtomicI64,
        gives_back: AtomicI32,
        /// Every amount the source was asked for, in order.
        asked: Mutex<Vec<i32>>,
    }

    impl SnapshotJournal for ShortEnergy {
        type Snapshot = i64;

        fn create_snapshot(&self) -> Self::Snapshot {
            self.held.load(Ordering::Acquire)
        }

        fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
            self.held.store(snapshot, Ordering::Release);
        }
    }

    /// The trait lives in `mekanism-api` and `Arc` in `std`, so the implementation has to sit on a
    /// type of this crate's own (the API's own tests can write `impl EnergyContainer for
    /// Arc<TestEnergy>` only because the trait is theirs).
    struct ShortEnergyContainer(Arc<ShortEnergy>);

    impl EnergyContainer for ShortEnergyContainer {
        fn amount_as_long(&self) -> i64 {
            self.0.held.load(Ordering::Acquire)
        }

        fn capacity_as_long(&self) -> i64 {
            self.0.held.load(Ordering::Acquire)
        }

        fn set_energy(
            &self,
            energy: i64,
            tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
        ) -> Result<(), EnergyTransferError> {
            if let Some((host, tx)) = tx {
                self.0.update_snapshots(host, tx)?;
            }
            self.0.held.store(energy, Ordering::Release);
            Ok(())
        }

        fn insert_energy(
            &self,
            _amount: i32,
            _host: &mut dyn ServerHost,
            _tx: &TransactionContext,
            _automation_type: AutomationType,
        ) -> Result<i32, EnergyTransferError> {
            Ok(0)
        }

        fn extract_energy(
            &self,
            amount: i32,
            host: &mut dyn ServerHost,
            tx: &TransactionContext,
            _automation_type: AutomationType,
        ) -> Result<i32, EnergyTransferError> {
            let simulation = self.0.asked.lock().expect("the asked list").is_empty();
            self.0.asked.lock().expect("the asked list").push(amount);
            // The first question is Java's simulation, which the host rolls back; the second is
            // the extraction a source that falls short cannot honour.
            let given = if simulation {
                amount
            } else {
                amount.min(self.0.gives_back.load(Ordering::Acquire)).max(0)
            };
            if given > 0 {
                self.set_energy(self.amount_as_long() - i64::from(given), Some((host, tx)))?;
            }
            Ok(given)
        }
    }

    /// `EnergyUtils.emit` (`EnergyUtils.java:73-92`): the simulation says the buffer holds 1 000 J
    /// and the target takes all 1 000 J, but the extraction gives back 400 of them, so
    /// `container.extract(sent) == sent` is false and the sub-transaction never commits: the target
    /// keeps nothing, the buffer keeps its 1 000 J, and the emit answers 0.
    #[test]
    fn a_source_that_gives_back_less_than_it_was_asked_undoes_the_emit() {
        let mut host = FakeHost::new();
        let level = host.level.level();
        host.level.block_entity([0, 64, 0]).energy = Some(FakeBattery::new(0, 1_000));
        let source = ShortEnergyContainer(Arc::new(ShortEnergy {
            held: AtomicI64::new(1_000),
            gives_back: AtomicI32::new(400),
            asked: Mutex::new(Vec::new()),
        }));

        let server: &mut dyn ServerHost = &mut host;
        let target = level
            .capability(server, &ENERGY, [0, 64, 0], None)
            .expect("the target battery answers");
        let available = simulate(server, |host, tx| {
            source
                .extract_energy(
                    capped_i32(source.amount_as_long()),
                    host,
                    tx,
                    AutomationType::Internal,
                )
                .map(i64::from)
        })
        .unwrap();
        assert_eq!(available, 1_000, "the simulation answers in full");
        let mut needed = Needed::new();
        let sent = host
            .transaction(|host, tx| -> Result<i64, ()> {
                let mut handlers = EnergyHandlers::new(vec![&target]);
                Ok(emit_checked(
                    host,
                    tx,
                    &mut handlers,
                    available,
                    &mut needed,
                    |host, tx, sent| {
                        source
                            .extract_energy(capped_i32(sent), host, tx, AutomationType::Internal)
                            .map(i64::from)
                    },
                )
                .unwrap())
            })
            .expect("the aborted emit closes its transaction");
        assert_eq!(sent, 0);
        // Both questions are `maxOutput` then `sent`: the simulation's 1 000 J and the extraction
        // of everything the target took.
        assert_eq!(
            *source.0.asked.lock().expect("the asked list"),
            [1_000, 1_000]
        );
        // A 400 J answer is short of the 1 000 J sent, so nothing moved anywhere: the aborted
        // extraction put the buffer's joules back and the target never keeps what it was sent.
        assert_eq!(source.amount_as_long(), 1_000);
        let filled = host
            .level
            .block_entity_at([0, 64, 0])
            .and_then(|entity| entity.energy.as_ref())
            .expect("the target battery");
        assert_eq!(filled.amount, 0);
    }

    /// `EnergyUtils.java:73-92` & `ResourceUtils.java:112-127` through real generation-invalidated
    /// `BlockCapabilityCache`s:
    /// - A 10-unit send to a recipient with 4 room moves 4 and persists 6 in the source.
    /// - Rejected exact source extraction rolls back both the target and the source cleanly.
    /// - Capability invalidation (`level.invalidate_capabilities`) refreshes the cached endpoint.
    #[test]
    fn capability_cache_outputs_move_partial_persist_remainder_and_rollback_short_extract() {
        use mekanism_api::resource::BasicResourceContainer;
        use mekanism_capabilities::energy::VariableCapacityEnergyContainer;
        use mod_api::testing::FakeTank;
        use mod_api::{FLUIDS, FluidIdentity, FluidResource, FluidStack};
        use std::sync::atomic::AtomicBool;

        let mut host = FakeHost::new();
        let level = host.level.level();
        let battery_pos = [1, 64, 0];
        let tank_pos = [2, 64, 0];
        host.level.block_entity(battery_pos).energy = Some(FakeBattery::new(0, 4));
        host.level
            .block_entity(tank_pos)
            .tanks
            .push(FakeTank::new(4));

        // 1. Energy: 10 J source -> recipient with 4 J room moves 4, persists 6 (`EnergyUtils.java:73-92`).
        let energy_source = VariableCapacityEnergyContainer::create(|| 100, None).unwrap();
        energy_source.set_energy(10, None).unwrap();
        let active = Arc::new(AtomicBool::new(true));
        let mut energy_outputs: Outputs<dyn EnergyHandler> = Outputs::new();
        energy_outputs.push(Output::new(
            BlockCapabilityCache::new(&ENERGY, level, battery_pos, None),
            OutputPredicate::Active(Arc::new({
                let active = Arc::clone(&active);
                move || active.load(Ordering::Acquire)
            })),
        ));
        let moved = host
            .transaction(|host, tx| -> Result<i64, ()> {
                Ok(energy_outputs
                    .emit_energy_from(host, tx, &energy_source)
                    .unwrap())
            })
            .unwrap();
        assert_eq!(moved, 4);
        assert_eq!(energy_source.amount_as_long(), 6);
        assert_eq!(
            host.level
                .block_entity_at(battery_pos)
                .unwrap()
                .energy
                .as_ref()
                .unwrap()
                .amount,
            4
        );

        // Capability invalidation refreshes the cached target after replacing the battery.
        host.level.block_entity(battery_pos).energy = Some(FakeBattery::new(0, 10));
        assert!(level.invalidate_capabilities(&mut host, battery_pos));
        let moved_after_invalidation = host
            .transaction(|host, tx| -> Result<i64, ()> {
                Ok(energy_outputs
                    .emit_energy_from(host, tx, &energy_source)
                    .unwrap())
            })
            .unwrap();
        assert_eq!(moved_after_invalidation, 6);
        assert_eq!(energy_source.amount_as_long(), 0);
        assert_eq!(
            host.level
                .block_entity_at(battery_pos)
                .unwrap()
                .energy
                .as_ref()
                .unwrap()
                .amount,
            6
        );

        // 2. Resource: 10 mB source -> recipient with 4 mB room moves 4, persists 6 (`ResourceUtils.java:112-127`).
        let water = FluidResource::of(&FluidStack {
            fluid: FluidIdentity::of_name("minecraft:water").expect("water id"),
            amount: 1,
            components: None,
        });
        let fluid_source = BasicResourceContainer::new(
            100,
            |_, _| true,
            |_, _| true,
            |_, _| true,
            None,
            None,
            None,
        )
        .unwrap();
        host.transaction(|host, tx| -> Result<(), ()> {
            fluid_source
                .insert(&water, 10, host, tx, AutomationType::Internal)
                .unwrap();
            Ok(())
        })
        .unwrap();
        let mut fluid_outputs: Outputs<dyn ResourceHandler<FluidResource>, BoilerValveMode> =
            Outputs::new();
        fluid_outputs.push(Output::new(
            BlockCapabilityCache::new(&FLUIDS, level, tank_pos, None),
            OutputPredicate::Mode(Arc::new(steam_mode)),
        ));
        // Wrong mode emits nothing.
        let wrong_mode = host
            .transaction(|host, tx| -> Result<i64, ()> {
                Ok(fluid_outputs
                    .emit_resource(
                        host,
                        tx,
                        &fluid_source,
                        Some(BoilerValveMode::OutputCoolant),
                    )
                    .unwrap())
            })
            .unwrap();
        assert_eq!(wrong_mode, 0);
        assert_eq!(fluid_source.amount_as_long(), 10);
        // Matching mode moves 4 and leaves 6.
        let moved_fluid = host
            .transaction(|host, tx| -> Result<i64, ()> {
                Ok(fluid_outputs
                    .emit_resource(host, tx, &fluid_source, Some(BoilerValveMode::OutputSteam))
                    .unwrap())
            })
            .unwrap();
        assert_eq!(moved_fluid, 4);
        assert_eq!(fluid_source.amount_as_long(), 6);
        assert_eq!(
            host.level.block_entity_at(tank_pos).unwrap().tanks[0].amount(),
            4
        );

        // 3. Short source extraction through `Outputs::emit_energy_from` rolls back cleanly.
        let short_pos = [3, 64, 0];
        host.level.block_entity(short_pos).energy = Some(FakeBattery::new(0, 10));
        let short_source = ShortEnergyContainer(Arc::new(ShortEnergy {
            held: AtomicI64::new(10),
            gives_back: AtomicI32::new(3),
            asked: Mutex::new(Vec::new()),
        }));
        let mut short_outputs: Outputs<dyn EnergyHandler> = Outputs::new();
        short_outputs.push(Output::new(
            BlockCapabilityCache::new(&ENERGY, level, short_pos, None),
            OutputPredicate::Always,
        ));
        let rolled_back = host
            .transaction(|host, tx| -> Result<i64, ()> {
                Ok(short_outputs
                    .emit_energy_from(host, tx, &short_source)
                    .unwrap())
            })
            .unwrap();
        assert_eq!(rolled_back, 0);
        assert_eq!(short_source.amount_as_long(), 10);
        assert_eq!(
            host.level
                .block_entity_at(short_pos)
                .unwrap()
                .energy
                .as_ref()
                .unwrap()
                .amount,
            0
        );
    }
}
