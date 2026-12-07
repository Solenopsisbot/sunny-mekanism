// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! One connected component: its cells, its acceptor index, its contents and its per-tick work
//! (`lib/transmitter/DynamicNetwork.java`, `DynamicBufferedNetwork.java`,
//! `DynamicBufferedResourceNetwork.java`, and the five kinds of `content/network`).
//!
//! # Contents
//!
//! [`Net::amount`] is the sum of its cells' shares and [`Net::capacity`] the sum of theirs, so the
//! pair answers exactly what Mekanism's single container answers, while the contents themselves
//! stay in the cells (see [`crate::Cell`] and `docs/networks.md` §2.6). Every mutation keeps both
//! numbers exact, so no tick recomputes the total: an emit that succeeded takes what it sent back
//! out of the cells and out of the total, a merge adds both sides, a removal pours the leaving
//! cell's share into the ones that stay.
//!
//! # The tick
//!
//! - energy, fluid, chemical: the fill scale first (with the previous tick's transfer amount, as
//!   `DynamicBufferedNetwork.onUpdate` does), then the emit — the split over the committed
//!   acceptor index in one root transaction, then the drain of what went.
//! - heat: one transaction over every conductor's own transfer step, then a second pass summing
//!   temperatures for the mean (`HeatNetwork.onUpdate`).
//! - items: nothing at network level; transporters tick themselves (package E7).

use std::collections::HashMap;
use std::sync::Arc;

use mekanism_api::heat::{AMBIENT_TEMP, HeatCapacitor, HeatHandler};
use mekanism_api::math::divide_to_level;
use mekanism_api::preconditions::PreconditionError;
use mekanism_containers::heat::{
    AmbientTempSupplier, CachedAmbientTemperature, TileHeatHandler, VariableHeatCapacitor,
};
use mekanism_util::mekanism::scale_changed;
use mod_api::{
    BlockPos, Direction, Host, HostTransaction, InvalidTransactionContext, LevelRef, ServerHost,
    TransactionContext,
};

use crate::acceptor::AcceptorIndex;
use crate::cell::{Cell, CellId, SIX, contains_side, neighbour, opposite_side};
use crate::distribution::{Needed, SplitInfo, Target, send_to_acceptors};
use crate::kind::{DIRECTIONS, Kind};
use crate::registry::NONE;
use crate::res::Res;

/// A thermodynamic conductor's tile heat handler (`ThermodynamicConductor.java:35-45, 124-150`):
/// owns the tier's [`VariableHeatCapacitor`] and its [`CachedAmbientTemperature`], shared with
/// the tile's `HEAT` capability so network ticks and external heat transfers operate on one
/// transactional capacitor.
pub struct ConductorHeat {
    capacitor: Arc<VariableHeatCapacitor>,
    ambient: Arc<CachedAmbientTemperature>,
}

impl ConductorHeat {
    /// Builds a conductor's thermal state at `pos` in `level` with its tier's exact
    /// `(heat_capacity, inverse_conduction, inverse_insulation)` constants (`ConductorTier.java:30-33`).
    pub fn new(
        level: LevelRef,
        pos: [i32; 3],
        heat_capacity: f64,
        inverse_conduction: f64,
        inverse_insulation: f64,
        initial_heat: Option<f64>,
    ) -> Result<Self, PreconditionError> {
        let ambient = Arc::new(CachedAmbientTemperature::new(
            move |_| Some(level),
            move || BlockPos::new(pos[0], pos[1], pos[2]),
        ));
        Self::with_ambient(
            heat_capacity,
            inverse_conduction,
            inverse_insulation,
            ambient,
            initial_heat,
        )
    }

    /// Builds a conductor's thermal state with an explicit [`CachedAmbientTemperature`] supplier.
    pub fn with_ambient(
        heat_capacity: f64,
        inverse_conduction: f64,
        inverse_insulation: f64,
        ambient: Arc<CachedAmbientTemperature>,
        initial_heat: Option<f64>,
    ) -> Result<Self, PreconditionError> {
        let capacitor = VariableHeatCapacitor::create_full(
            heat_capacity,
            move || inverse_conduction,
            move || inverse_insulation,
            Some(Arc::clone(&ambient) as Arc<dyn AmbientTempSupplier>),
            None,
        )?;
        if let Some(heat) = initial_heat
            && heat.is_finite()
            && heat >= 0.0
        {
            let _ = capacitor.set_heat(heat, None);
        }
        Ok(Self {
            capacitor: Arc::new(capacitor),
            ambient,
        })
    }

    /// The shared transactional capacitor (`ThermodynamicConductor.buffer`), also lent to the
    /// tile's `HEAT` capability provider.
    pub fn capacitor(&self) -> &Arc<VariableHeatCapacitor> {
        &self.capacitor
    }

    /// Clears the seven-slot ambient temperature cache (`CachedAmbientTemperature.clearCache`).
    pub fn clear_ambient_cache(&self) {
        self.ambient.clear_cache();
    }
}

impl TileHeatHandler for ConductorHeat {
    fn heat_capacitor(&self, _side: Option<Direction>) -> Option<&dyn HeatCapacitor> {
        Some(self.capacitor.as_ref())
    }

    fn ambient_temperature(&self, host: &dyn Host, side: Direction) -> f64 {
        self.ambient.temperature(host, Some(side))
    }
}

/// An index into [`LevelNetworks::nets`](crate::LevelNetworks).
pub type NetId = u32;

/// How much one network's cells changed about the picture the client draws
/// (`DynamicBufferedNetwork.needsUpdate`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dirty {
    /// Its acceptor index has to be rebuilt at the next commit: a cell was adopted, removed, or
    /// had an acceptor appear or go (`NetworkAcceptorCache.changedAcceptors`).
    pub acceptors: bool,
    /// Its fill scale or its last resource changed enough to send
    /// (`DynamicBufferedNetwork.needsUpdate`), the `PacketNetworkScale`/contents payload.
    pub needs_update: bool,
}

/// A heat network's flow figures (`HeatNetwork.heatLost`/`heatTransferred`/`meanTemp`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeatStats {
    /// The mean temperature of its conductors in Kelvin.
    pub mean: f64,
    /// Temperature lost to the environment last tick.
    pub lost: f64,
    /// Temperature moved between the network and other heat handlers last tick.
    pub transferred: f64,
}

impl Default for HeatStats {
    fn default() -> Self {
        Self {
            mean: AMBIENT_TEMP,
            lost: 0.0,
            transferred: 0.0,
        }
    }
}

/// What a network shows in a tooltip (`INetworkDataHandler`), as numbers and a resource rather
/// than text, so the words come from the package that owns Mekanism's translation keys.
#[derive(Clone, Debug, PartialEq)]
pub struct NetworkInfo {
    /// Which family.
    pub kind: Kind,
    /// How many transmitters it has.
    pub transmitters: usize,
    /// How many acceptors it reaches.
    pub acceptors: usize,
    /// What it holds (`getStoredInfo`).
    pub stored: i64,
    /// What it can hold (`getNetworkReaderCapacity`); 0 for heat and items.
    pub capacity: i64,
    /// What it moved last tick (`getFlowInfo`).
    pub flow: i64,
    /// The resource it holds, for a pipe or a tube.
    pub resource: Option<Res>,
    /// A heat network's mean temperature (`HeatNetwork.getStoredInfo`).
    pub temperature: f64,
}

/// One connected component of transmitters.
pub struct Net {
    pub(crate) id: NetId,
    pub(crate) kind: Kind,
    /// Its cells, in the order they were adopted: the tick and emit order.
    pub(crate) cells: Vec<CellId>,
    /// Its acceptors, flattened per kind, rebuilt at commit.
    pub(crate) acceptors: AcceptorIndex,
    /// The sum of the cells' capacities (`DynamicBufferedNetwork.capacity`).
    pub(crate) capacity: i64,
    /// The sum of the cells' shares (`getBuffer`).
    pub(crate) amount: i64,
    /// The resource the contents last were, kept after the buffer empties
    /// (`DynamicBufferedResourceNetwork.lastType`).
    pub(crate) last_type: Option<Res>,
    /// The fill level the client draws, moved by at most 0.02 a tick (`currentScale`).
    pub(crate) scale: f32,
    /// What it sent last tick (`prevTransferAmount`), which drives the scale's direction.
    pub(crate) prev_transfer: i64,
    /// The chunks it spans, for the contents payload's recipients (`DynamicBufferedNetwork.chunks`).
    pub(crate) chunks: Vec<[i32; 2]>,
    /// A heat network's flow figures.
    pub(crate) heat: HeatStats,
    /// What changed about it.
    pub(crate) dirty: Dirty,
    /// The split's scratch map, reused every emit (`Target.needed`).
    pub(crate) split_scratch: Needed,
    /// Reusable index list of live, send-eligible acceptors for one emit pass.
    pub(crate) active_scratch: Vec<usize>,
}

impl Net {
    /// A new, empty network of `kind`, with `id`.
    pub fn new(id: NetId, kind: Kind) -> Self {
        Self {
            id,
            kind,
            cells: Vec::new(),
            acceptors: AcceptorIndex::for_kind(kind),
            capacity: 0,
            amount: 0,
            last_type: None,
            scale: 0.0,
            prev_transfer: 0,
            chunks: Vec::new(),
            heat: HeatStats::default(),
            dirty: Dirty::default(),
            split_scratch: Needed::new(),
            active_scratch: Vec::new(),
        }
    }

    /// Its identity (`DynamicNetwork.getUUID`'s local stand-in).
    pub const fn id(&self) -> NetId {
        self.id
    }

    /// Its family.
    pub const fn kind(&self) -> Kind {
        self.kind
    }

    /// Its cells, in tick order.
    pub fn cells(&self) -> &[CellId] {
        &self.cells
    }

    /// How many transmitters it has.
    pub fn transmitters(&self) -> usize {
        self.cells.len()
    }

    /// Whether it has none.
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// What it can hold (`DynamicBufferedNetwork.getCapacity`).
    pub const fn capacity(&self) -> i64 {
        self.capacity
    }

    /// What it holds (`getBuffer`).
    pub const fn amount(&self) -> i64 {
        self.amount
    }

    /// How much it can still take (`getNeeded`).
    pub const fn needed(&self) -> i64 {
        let room = self.capacity - self.amount;
        if room > 0 { room } else { 0 }
    }

    /// The resource it holds, when it holds one (`DynamicBufferedResourceNetwork.getLastType`).
    pub fn last_type(&self) -> Option<&Res> {
        self.last_type.as_ref()
    }

    /// What the client draws (`currentScale`).
    pub const fn scale(&self) -> f32 {
        self.scale
    }

    /// What it sent last tick (`getPrevTransferAmount`).
    pub const fn prev_transfer(&self) -> i64 {
        self.prev_transfer
    }

    /// The chunks it spans.
    pub fn chunks(&self) -> &[[i32; 2]] {
        &self.chunks
    }

    /// How many acceptors it reaches (`DynamicNetwork.getAcceptorCount`).
    pub fn acceptor_count(&self) -> usize {
        self.acceptors.len()
    }

    /// Whether a side of a transmitter reaches a recorded acceptor
    /// (`DynamicNetwork.hasAcceptor`).
    pub fn has_acceptor(&self, pos: [i32; 3], side: usize) -> bool {
        self.acceptors.contains(pos, side)
    }

    /// Its heat flow figures.
    pub const fn heat_stats(&self) -> HeatStats {
        self.heat
    }

    /// What changed about it.
    pub const fn dirty(&self) -> Dirty {
        self.dirty
    }

    /// Whether its client payload is due, and forgets the flag (`DynamicBufferedNetwork`'s
    /// `needsUpdate` being posted and cleared).
    pub fn take_needs_update(&mut self) -> bool {
        let due = self.dirty.needs_update;
        self.dirty.needs_update = false;
        due
    }

    /// What a tooltip shows for it (`INetworkDataHandler`).
    pub fn info(&self) -> NetworkInfo {
        NetworkInfo {
            kind: self.kind,
            transmitters: self.cells.len(),
            acceptors: self.acceptors.len(),
            stored: self.amount,
            capacity: self.capacity,
            flow: self.prev_transfer,
            resource: self.last_type.clone(),
            temperature: self.heat.mean,
        }
    }

    /// Adds `cell`'s share and capacity to the totals, for an adoption
    /// (`DynamicNetwork.addTransmitterFromCommit` + `absorbBuffer`).
    pub(crate) fn take_in(&mut self, cell: &Cell) {
        self.capacity = mekanism_api::math::add_clamped_i64(self.capacity, cell.capacity());
        self.amount = mekanism_api::math::add_clamped_i64(self.amount, cell.amount());
        if let Some(res) = cell.res() {
            match &self.last_type {
                Some(existing) if existing == res => {}
                Some(_) => {
                    // Two different resources cannot meet in one network: the orphan walk
                    // refuses the join. A merge that still gets here keeps ours and drops the
                    // other, as `adoptTransmittersAndAcceptorsFrom` does after logging.
                    log::warn!(
                        "transmitter network {} of kind {:?} absorbed a second resource, dropping it",
                        self.id,
                        self.kind
                    );
                }
                None => self.last_type = Some(res.clone()),
            }
        }
        self.note_contents();
    }

    /// Drops `cell`'s share from the totals, before it leaves.
    pub(crate) fn let_go(&mut self, cell: &Cell) {
        self.capacity -= cell.capacity();
        self.amount -= cell.amount();
        if self.amount < 0 {
            self.amount = 0;
        }
        if self.capacity < 0 {
            self.capacity = 0;
        }
    }

    /// Adds a chunk to the network's span, keeping the list unique
    /// (`DynamicBufferedNetwork.addTransmitterFromCommit`'s `chunks.add`).
    pub(crate) fn add_chunk(&mut self, pos: [i32; 3]) {
        let chunk = [pos[0] >> 4, pos[2] >> 4];
        if !self.chunks.contains(&chunk) {
            self.chunks.push(chunk);
        }
    }

    /// `DynamicBufferedResourceNetwork.onContentsChanged`: a new resource flags the contents
    /// payload, and a buffer that emptied keeps the last resource for the tooltip and the client's
    /// fill animation.
    pub(crate) fn note_contents(&mut self) {
        if self.kind.is_resource() {
            let current = if self.amount > 0 {
                self.last_type.clone()
            } else {
                None
            };
            if current != self.last_type {
                if self.amount > 0 {
                    self.last_type = current;
                }
                self.dirty.needs_update = true;
            }
        }
    }

    /// `DynamicBufferedResourceNetwork.forceScaleUpdate`: jump the fill scale to where the
    /// contents are, with none of the 0.02 a tick animation.
    pub(crate) fn force_scale_update(&mut self) {
        self.scale = if self.amount > 0 && self.capacity > 0 {
            (self.amount as f64 / self.capacity as f64).min(1.0) as f32
        } else {
            0.0
        };
    }
}

/// One network's tick, with the world and the cell arena it needs (`DynamicBufferedNetwork.onUpdate`
/// and its overrides).
pub(crate) fn tick(
    net: &mut Net,
    host: &mut dyn ServerHost,
    cells: &mut [Cell],
    cell_of: &HashMap<[i32; 3], CellId>,
    level: mod_api::LevelRef,
) {
    match net.kind {
        Kind::Item => {}
        Kind::Heat => tick_heat(net, host, cells, cell_of, level),
        _ => {
            if net.kind.is_resource() && net.amount > 0 {
                // Keep `last_type` aligned with the cells' live resource if an emptied network
                // absorbed a different fluid or chemical (`DynamicBufferedResourceNetwork.java:137-143`).
                let actual = net
                    .cells
                    .iter()
                    .find_map(|&id| cells[id as usize].res().cloned());
                if let Some(actual) = actual
                    && net.last_type.as_ref() != Some(&actual)
                {
                    net.last_type = Some(actual);
                    net.dirty.needs_update = true;
                }
            }
            update_scale(net);
            let sent = emit(net, host, cells, cell_of);
            if sent > 0 {
                drain(net, cells, sent);
            }
            net.prev_transfer = sent;
            if sent > 0 || net.amount == 0 {
                net.note_contents();
            }
        }
    }
}

/// `computeContentScale` plus `DynamicBufferedNetwork.onUpdate`'s "only store a real change".
fn update_scale(net: &mut Net) {
    let scale = if net.kind == Kind::Energy {
        // `ContainerType.ENERGY.divideToLevel`: capped at 1, and 1 for a network with no capacity.
        let scale = divide_to_level(net.amount as f64, net.capacity as f64) as f32;
        let mut ret = net.scale.max(scale);
        if net.prev_transfer != 0 && ret < 1.0 {
            ret = (ret + 0.02).min(1.0);
        } else if net.prev_transfer == 0 && ret > 0.0 {
            ret = scale.max(ret - 0.02);
        }
        ret
    } else {
        // A plain divide: a resource network's scale is its fraction, no cap to 1.
        let scale = if net.capacity > 0 {
            (net.amount as f64 / net.capacity as f64) as f32
        } else {
            0.0
        };
        let mut ret = net.scale.max(scale);
        if net.prev_transfer > 0 && ret < 1.0 {
            ret = (ret + 0.02).min(1.0);
        } else if net.prev_transfer <= 0 && ret > 0.0 {
            ret = scale.max(ret - 0.02);
        }
        ret
    };
    if scale_changed(net.scale, scale) {
        net.scale = scale;
        net.dirty.needs_update = true;
    }
}

/// One emitting network's tick (`EnergyNetwork.tickEmit` / `DynamicBufferedResourceNetwork.tickEmit`):
/// filters the acceptor index to live, send-eligible (`NORMAL`/`PUSH`) handlers through their
/// generation-invalidated `BlockCapabilityCache`s and offers the buffer in one root transaction.
fn emit(
    net: &mut Net,
    host: &mut dyn ServerHost,
    cells: &[Cell],
    cell_of: &HashMap<[i32; 3], CellId>,
) -> i64 {
    if net.amount <= 0 || net.acceptors.is_empty() {
        return 0;
    }
    let amount = net.amount;
    let net_id = net.id;
    let Net {
        acceptors,
        split_scratch,
        active_scratch,
        last_type,
        ..
    } = net;
    collect_active_acceptors(acceptors, host, net_id, cells, cell_of, active_scratch);
    if active_scratch.is_empty() {
        return 0;
    }
    let mut split = SplitInfo::new(amount, active_scratch.len() as u32);
    let mut sent = 0;
    let outcome = host.transaction(|host, tx| {
        sent = send_kind(
            host,
            tx,
            acceptors,
            active_scratch,
            last_type.as_ref(),
            &mut split,
            split_scratch,
        );
        Ok::<(), ()>(())
    });
    if outcome.is_ok() { sent } else { 0 }
}

/// Whether the transmitter side owning `at` is alive in `net_id` and permitted to emit out of
/// that face (`NetworkAcceptorCache.java:29`, `Transmitter.canConnectToAcceptor`: `NORMAL`/`PUSH`,
/// never `PULL` or `NONE`).
fn side_can_emit(
    at: mod_api::BlockSide,
    net_id: NetId,
    cells: &[Cell],
    cell_of: &HashMap<[i32; 3], CellId>,
) -> bool {
    let Some((tx_pos, tx_side)) = AcceptorIndex::source_of(at) else {
        return false;
    };
    let Some(&cell_id) = cell_of.get(&tx_pos) else {
        return false;
    };
    let cell = &cells[cell_id as usize];
    !cell.is_dead()
        && cell.net() == net_id
        && cell.has_acceptor(tx_side)
        && cell.can_connect_to_acceptor(tx_side)
}

/// Populates `active` with indices of send-eligible, currently present acceptor caches so
/// `SplitInfo` splits over the exact live target count (`EnergyNetwork.java:115-129`,
/// `DynamicBufferedResourceNetwork.java:231-245`).
fn collect_active_acceptors(
    acceptors: &mut AcceptorIndex,
    host: &mut dyn ServerHost,
    net_id: NetId,
    cells: &[Cell],
    cell_of: &HashMap<[i32; 3], CellId>,
    active: &mut Vec<usize>,
) {
    active.clear();
    match acceptors {
        AcceptorIndex::Energy(caches) => {
            for (index, cache) in caches.iter_mut().enumerate() {
                if side_can_emit(cache.at(), net_id, cells, cell_of) && cache.get(host).is_some() {
                    active.push(index);
                }
            }
        }
        AcceptorIndex::Fluid(caches) => {
            for (index, cache) in caches.iter_mut().enumerate() {
                if side_can_emit(cache.at(), net_id, cells, cell_of) && cache.get(host).is_some() {
                    active.push(index);
                }
            }
        }
        AcceptorIndex::Chemical(caches) => {
            for (index, cache) in caches.iter_mut().enumerate() {
                if side_can_emit(cache.at(), net_id, cells, cell_of) && cache.get(host).is_some() {
                    active.push(index);
                }
            }
        }
        AcceptorIndex::Item(_) | AcceptorIndex::Heat(_) => {}
    }
}

/// The typed split for one family: the filtered acceptor list, the resource (pipes and tubes) and
/// the scratch map.
fn send_kind(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    acceptors: &mut AcceptorIndex,
    active: &[usize],
    resource: Option<&Res>,
    split: &mut SplitInfo,
    needed: &mut Needed,
) -> i64 {
    match acceptors {
        AcceptorIndex::Energy(caches) => {
            let mut target = Caches::<dyn mod_api::EnergyHandler>::new(caches, active);
            send_to_acceptors(host, tx, &mut target, split, needed)
        }
        AcceptorIndex::Fluid(caches) => {
            let Some(Res::Fluid(fluid)) = resource else {
                return 0;
            };
            let mut target = ResourceCaches::new(caches, active, fluid.clone());
            send_to_acceptors(host, tx, &mut target, split, needed)
        }
        AcceptorIndex::Chemical(caches) => {
            let Some(Res::Chemical(chemical)) = resource else {
                return 0;
            };
            let mut target = ResourceCaches::new(caches, active, chemical.clone());
            send_to_acceptors(host, tx, &mut target, split, needed)
        }
        // Items and heat do not emit into their acceptors on a timer.
        AcceptorIndex::Item(_) | AcceptorIndex::Heat(_) => 0,
    }
}

/// Takes `sent` back out of the cells' shares, in cell order (`container.setContents(amount -
/// sent)`).
pub(crate) fn drain(net: &mut Net, cells: &mut [Cell], mut sent: i64) {
    net.amount -= sent;
    for &id in &net.cells {
        if sent <= 0 {
            break;
        }
        let cell = &mut cells[id as usize];
        let take = cell.amount().min(sent);
        if take > 0 {
            cell.set_amount(cell.amount() - take);
            sent -= take;
        }
    }
}

/// A split target over an energy acceptor list: one cache poll per active handler, no capability
/// lookup (`EnergyNetwork.tickEmit`'s target list).
struct Caches<'a, T: ?Sized + 'static> {
    caches: &'a mut [mod_api::BlockCapabilityCache<T>],
    active: &'a [usize],
}

impl<'a, T: ?Sized + 'static> Caches<'a, T> {
    fn new(caches: &'a mut [mod_api::BlockCapabilityCache<T>], active: &'a [usize]) -> Self {
        Self { caches, active }
    }
}

/// A split target over a fluid or chemical acceptor list, with the resource being sent
/// (`ResourceHandlerTarget<RESOURCE>`).
struct ResourceCaches<'a, R: Clone + 'static> {
    caches: &'a mut [mod_api::BlockCapabilityCache<dyn mod_api::ResourceHandler<R>>],
    active: &'a [usize],
    resource: R,
}

impl<'a, R: Clone + 'static> ResourceCaches<'a, R> {
    fn new(
        caches: &'a mut [mod_api::BlockCapabilityCache<dyn mod_api::ResourceHandler<R>>],
        active: &'a [usize],
        resource: R,
    ) -> Self {
        Self {
            caches,
            active,
            resource,
        }
    }
}

impl Target for Caches<'_, dyn mod_api::EnergyHandler> {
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
        let Some(&slot) = self.active.get(index) else {
            return 0;
        };
        let Some(cache) = self.caches.get_mut(slot) else {
            return 0;
        };
        let Some(handler) = cache.get(host) else {
            return 0;
        };
        match handler.insert(host, tx, crate::distribution::saturated_int(amount)) {
            Ok(inserted) => i64::from(inserted),
            Err(error) => {
                log::debug!("transmitter acceptor refused an energy insert: {error:?}");
                0
            }
        }
    }
}

impl Target for ResourceCaches<'_, mekanism_api::chemical::ChemicalResource> {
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
        let Some(&slot) = self.active.get(index) else {
            return 0;
        };
        let Some(cache) = self.caches.get_mut(slot) else {
            return 0;
        };
        let Some(handler) = cache.get(host) else {
            return 0;
        };
        insert_resource(handler, host, tx, &self.resource, amount)
    }
}

impl Target for ResourceCaches<'_, mod_api::FluidResource> {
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
        let Some(&slot) = self.active.get(index) else {
            return 0;
        };
        let Some(cache) = self.caches.get_mut(slot) else {
            return 0;
        };
        let Some(handler) = cache.get(host) else {
            return 0;
        };
        insert_resource(handler, host, tx, &self.resource, amount)
    }
}

/// One handler's insert, with a refusal counting as "took nothing" as `Target.accept` does.
fn insert_resource<R>(
    handler: &dyn mod_api::ResourceHandler<R>,
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    resource: &R,
    amount: i64,
) -> i64 {
    match handler.insert(
        host,
        tx,
        resource,
        crate::distribution::saturated_int(amount),
    ) {
        Ok(inserted) => i64::from(inserted),
        Err(error) => {
            log::debug!("transmitter acceptor refused a resource insert: {error:?}");
            0
        }
    }
}

/// `HeatNetwork.onUpdate`: every conductor's own step in one transaction, then a second pass
/// summing temperatures for the mean (`HeatNetwork.java:48-70`, `ITileHeatHandler.java:42-101`,
/// `ThermodynamicConductor.java:153-166`).
///
/// Adjacent heat neighbours are resolved through the network's generation-invalidated
/// `AcceptorIndex::Heat` caches when present (covering both neighbouring conductors and external
/// heat machines, with face rejection when a side is `NONE` or its capability vanished), falling
/// back to `conductor.adjacent_heat_handler` or a linked neighbour conductor's capacitor.
fn tick_heat(
    net: &mut Net,
    host: &mut dyn ServerHost,
    cells: &mut [Cell],
    cell_of: &HashMap<[i32; 3], CellId>,
    _level: mod_api::LevelRef,
) {
    let net_id = net.id;
    let Net {
        cells: net_cells,
        acceptors,
        heat,
        ..
    } = net;
    if net_cells.is_empty() {
        *heat = HeatStats::default();
        return;
    }
    let cells_ref: &[Cell] = cells;
    let mut transferred = 0.0;
    let mut lost = 0.0;
    let outcome = host.transaction(|host, tx| {
        for &cell_id in net_cells.iter() {
            let cell = &cells_ref[cell_id as usize];
            let Some(conductor) = cell.conductor() else {
                continue;
            };
            let pos = cell.pos();
            let links = cell.links();
            let all_connections = links | cell.acceptors();
            for side in 0..SIX {
                if !contains_side(all_connections, side) {
                    continue;
                }
                let dir = DIRECTIONS[side];
                let Some(capacitor) = conductor.heat_capacitor(Some(dir)) else {
                    continue;
                };
                let temp_to_transfer = if let Some(cache) = acceptors.heat_cache_mut(pos, side) {
                    match cache.get(host) {
                        Some(sink) => step_heat_pair(host, tx, capacitor, &**sink),
                        None => Ok(0.0),
                    }
                } else if let Some(sink) = conductor.adjacent_heat_handler(host, dir) {
                    step_heat_pair(host, tx, capacitor, &*sink)
                } else if contains_side(links, side) {
                    let other = cell_of
                        .get(&neighbour(pos, side))
                        .map(|&other_id| &cells_ref[other_id as usize])
                        .filter(|other| !other.is_dead() && other.can_connect(opposite_side(side)))
                        .and_then(|other| {
                            other
                                .conductor()?
                                .heat_capacitor(Some(DIRECTIONS[opposite_side(side)]))
                        });
                    match other {
                        Some(sink) => step_heat_pair(host, tx, capacitor, sink),
                        None => Ok(0.0),
                    }
                } else {
                    Ok(0.0)
                };
                let temp_to_transfer = match temp_to_transfer {
                    Ok(value) => value,
                    Err(_) => {
                        log::debug!(
                            "heat conductor at {pos:?} refused its adjacent step; rolling back"
                        );
                        return Err(());
                    }
                };
                if temp_to_transfer != 0.0
                    && conductor.counts_as_adjacent(dir)
                    && (net_id == NONE
                        || cell_of.get(&neighbour(pos, side)).is_some_and(|&other| {
                            !cells_ref[other as usize].is_dead()
                                && cells_ref[other as usize].net() == net_id
                        }))
                {
                    transferred += temp_to_transfer;
                }
            }
            match conductor.simulate_environment(host, tx) {
                Ok(env_loss) => lost += env_loss,
                Err(_) => {
                    log::debug!(
                        "heat conductor at {pos:?} refused its environment step; rolling back"
                    );
                    return Err(());
                }
            }
        }
        Ok::<(), ()>(())
    });
    if outcome.is_err() {
        // An aborted transaction puts the capacitors back; the figures describe what stood.
        heat.lost = 0.0;
        heat.transferred = 0.0;
        return;
    }
    // A second pass, after every conductor moved, so the mean is of the temperatures that stand.
    let mut sum = 0.0;
    let mut count = 0usize;
    for &cell_id in net_cells.iter() {
        if let Some(conductor) = cells_ref[cell_id as usize].conductor() {
            sum += conductor
                .heat_capacitor(None)
                .map_or(0.0, |capacitor| capacitor.temperature(host));
            count += 1;
        }
    }
    *heat = HeatStats {
        mean: if count == 0 {
            AMBIENT_TEMP
        } else {
            sum / count as f64
        },
        lost,
        transferred,
    };
}

/// One hotter->cooler calorimetry step (`ITileHeatHandler.java:75-95`), conserving total heat
/// across `capacitor` and `sink` inside `tx`.
fn step_heat_pair(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    capacitor: &dyn HeatCapacitor,
    sink: &dyn HeatHandler,
) -> Result<f64, InvalidTransactionContext> {
    let temp = capacitor.temperature(host);
    let sink_temp = sink.temperature(host);
    if temp <= sink_temp {
        return Ok(0.0);
    }
    let heat_capacity = capacitor.heat_capacity(host);
    let sink_heat_capacity = sink.heat_capacity(host);
    let final_temp = (temp * heat_capacity + sink_temp * sink_heat_capacity)
        / (heat_capacity + sink_heat_capacity);
    let inv_conduction = sink.inverse_conduction(host) + capacitor.inverse_conduction(host);
    let temp_to_transfer = (temp - final_temp) / inv_conduction;
    let heat_to_transfer = temp_to_transfer * heat_capacity;
    capacitor.handle_heat(host, -heat_to_transfer, tx)?;
    sink.handle_heat(host, heat_to_transfer, tx)?;
    Ok(temp_to_transfer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::CellSpec;

    /// `container.setContents(amount - sent)`: what an emit sent comes back out of the cells'
    /// shares in cell order, stopping as soon as it is accounted for, and a cell drained to
    /// nothing loses the resource's identity as an empty `LargeResourceStack` does.
    ///
    /// The network is built by adopting the cells, which is what gives it its capacity (the sum of
    /// the tiers, `DynamicBufferedNetwork.updateCapacity`) and its amount (the sum of the shares),
    /// so `getNeeded` is a real room and never negative.
    #[test]
    fn draining_takes_the_sent_amount_from_the_cells_in_order() {
        let mut net = Net::new(0, Kind::Chemical);
        let steam = crate::tests::chemical("mekanism:steam");
        let mut cells = [
            Cell::new(
                [0, 64, 0],
                CellSpec::buffered(Kind::Chemical, 0, 4_000, 250),
                1,
            ),
            Cell::new(
                [1, 64, 0],
                CellSpec::buffered(Kind::Chemical, 0, 4_000, 250),
                2,
            ),
            Cell::new(
                [2, 64, 0],
                CellSpec::buffered(Kind::Chemical, 0, 4_000, 250),
                3,
            ),
        ];
        let shares = [60, 70, 80];
        for (index, cell) in cells.iter_mut().enumerate() {
            cell.set_share(shares[index], Some(steam.clone()));
            net.cells.push(index as CellId);
            net.take_in(cell);
        }
        assert_eq!(net.amount, 210, "three shares");
        assert_eq!(net.capacity, 12_000, "three basic tubes");

        // 100 sent: the first cell's 60 goes, then 40 of the second's 70.
        drain(&mut net, &mut cells, 100);
        assert_eq!(net.amount, 110);
        assert_eq!(cells[0].amount(), 0);
        assert!(cells[0].res().is_none(), "an empty share has no resource");
        assert_eq!(cells[1].amount(), 30);
        assert_eq!(cells[2].amount(), 80, "untouched");
        assert_eq!(net.needed(), 12_000 - 110, "the room the emit left behind");
    }

    /// A drain that empties the network leaves the cells empty and the total at zero.
    #[test]
    fn draining_everything_empties_the_cells() {
        let mut net = Net::new(0, Kind::Energy);
        let mut cells = [
            Cell::new([0, 64, 0], CellSpec::buffered(Kind::Energy, 0, 8_000, 0), 1),
            Cell::new([1, 64, 0], CellSpec::buffered(Kind::Energy, 0, 8_000, 0), 2),
        ];
        cells[0].set_amount(1_000);
        cells[1].set_amount(2_000);
        for (index, cell) in cells.iter().enumerate() {
            net.cells.push(index as CellId);
            net.take_in(cell);
        }
        assert_eq!(net.amount, 3_000);
        drain(&mut net, &mut cells, 3_000);
        assert_eq!(net.amount, 0);
        assert_eq!(cells[0].amount(), 0);
        assert_eq!(cells[1].amount(), 0);
    }

    /// `NetworkAcceptorCache.java:29` + `EnergyNetwork.java:102-129`: a cable network starting at
    /// 10 J with a `PULL` source on WEST and a `NORMAL` recipient (room 4) on EAST emits ONLY to
    /// EAST (4 J) and persists 6 J — never sending energy back into the `PULL` face.
    #[test]
    fn emit_skips_pull_sides_and_persists_remainder() {
        use crate::kind::Mode;
        use crate::registry::LevelNetworks;
        use mod_api::testing::{FakeBattery, FakeHost};

        let mut host = FakeHost::new();
        let level = host.level.level();
        let cable_pos = [1, 64, 0];
        let source_pos = [0, 64, 0]; // WEST of cable
        let dest_pos = [2, 64, 0]; // EAST of cable
        host.level.block_entity(source_pos).energy = Some(FakeBattery::new(0, 100));
        host.level.block_entity(dest_pos).energy = Some(FakeBattery::new(0, 4));

        let mut nets = LevelNetworks::new(level);
        nets.add(cable_pos, CellSpec::buffered(Kind::Energy, 0, 8_000, 0), 1);
        nets.with_cell_mut(cable_pos, |cell| {
            cell.set_mode(4, Mode::Pull); // WEST = PULL
            cell.set_mode(5, Mode::Normal); // EAST = NORMAL
        });
        nets.set_acceptors(cable_pos, (1 << 4) | (1 << 5));
        nets.set_share(cable_pos, 10, None);
        nets.tick(&mut host);

        assert_eq!(
            host.level
                .block_entity(source_pos)
                .energy
                .as_ref()
                .unwrap()
                .amount,
            0,
            "PULL face must not receive emitted energy"
        );
        assert_eq!(
            host.level
                .block_entity(dest_pos)
                .energy
                .as_ref()
                .unwrap()
                .amount,
            4,
            "NORMAL recipient takes its 4 J room"
        );
        assert_eq!(
            nets.net_at(cable_pos).unwrap().amount(),
            6,
            "6 J persists in the network"
        );
        assert_eq!(nets.cell(cable_pos).unwrap().amount(), 6);
        assert_eq!(nets.net_at(cable_pos).unwrap().prev_transfer(), 4);
    }

    /// `ThermodynamicConductor.java:30-45, 153-166` + `ConductorTier.java:30` + `ITileHeatHandler.java:42-101`:
    /// two Basic conductors (`C = 1.0`, `invConduction = 5.0`, `invInsulation = 10.0`, `ambient = 300.0`,
    /// `AIR_INVERSE_COEFFICIENT = 10_000.0`) at 400 K and 300 K exchange exact calorimetry heat
    /// `(400 - 350) / (5 + 5) = 5.0` K, conserve total heat (`before == after + env_loss`), and
    /// stop conducting across a disconnected (`Mode::None`) face.
    #[test]
    fn conductor_heat_uses_exact_tier_coefficients_conserves_total_and_rejects_closed_face() {
        use crate::kind::Mode;
        use crate::registry::LevelNetworks;
        use mod_api::testing::FakeHost;

        let mut host = FakeHost::new();
        let level = host.level.level();
        let a = [0, 64, 0];
        let b = [1, 64, 0];
        let ambient_a = Arc::new(CachedAmbientTemperature::new(
            |_| None,
            move || BlockPos::new(a[0], a[1], a[2]),
        ));
        let ambient_b = Arc::new(CachedAmbientTemperature::new(
            |_| None,
            move || BlockPos::new(b[0], b[1], b[2]),
        ));
        let cond_a =
            ConductorHeat::with_ambient(1.0, 5.0, 10.0, ambient_a, Some(400.0)).expect("basic A");
        let cond_b =
            ConductorHeat::with_ambient(1.0, 5.0, 10.0, ambient_b, Some(300.0)).expect("basic B");
        let cap_a = Arc::clone(cond_a.capacitor());
        let cap_b = Arc::clone(cond_b.capacitor());

        let mut nets = LevelNetworks::new(level);
        nets.add(a, CellSpec::conductor(0), 1);
        nets.add(b, CellSpec::conductor(0), 2);
        nets.with_cell_mut(a, |c| c.set_conductor(Box::new(cond_a)));
        nets.with_cell_mut(b, |c| c.set_conductor(Box::new(cond_b)));
        nets.set_links(a, 1 << 5); // EAST
        nets.set_links(b, 1 << 4); // WEST

        let total_before = cap_a.heat(&mut host) + cap_b.heat(&mut host);
        nets.tick(&mut host);

        let stats = nets.net_at(a).unwrap().heat_stats();
        // Adjacent calorimetry: finalTemp = (400 + 300)/2 = 350, invCond = 5 + 5 = 10,
        // tempToTransfer = (400 - 350) / 10 = 5.0 -> A = 395, B = 305 before environment loss.
        assert_eq!(
            stats.transferred, 5.0,
            "ConductorTier.BASIC invConduction = 5 + 5"
        );

        // Six-side environment dissipation with invCond = 10_000 + 10 + 5 = 10_015:
        let inv_env = 10_000.0 + 10.0 + 5.0;
        let mut expected_a = 395.0;
        let mut expected_lost_a = 0.0;
        for _ in 0..6 {
            let delta = (expected_a - AMBIENT_TEMP) / inv_env;
            expected_a -= delta;
            if delta > 0.0 {
                expected_lost_a += delta;
            }
        }
        let mut expected_b = 305.0;
        let mut expected_lost_b = 0.0;
        for _ in 0..6 {
            let delta = (expected_b - AMBIENT_TEMP) / inv_env;
            expected_b -= delta;
            if delta > 0.0 {
                expected_lost_b += delta;
            }
        }
        let expected_lost = expected_lost_a + expected_lost_b;
        assert_eq!(cap_a.temperature(&mut host), expected_a);
        assert_eq!(cap_b.temperature(&mut host), expected_b);
        assert_eq!(stats.lost, expected_lost);
        assert_eq!(stats.mean, (expected_a + expected_b) / 2.0);
        // Exact conservation: total_before == total_after + lost (for C = 1.0, heat == temp).
        let total_after = cap_a.heat(&mut host) + cap_b.heat(&mut host);
        assert!(
            ((total_before - total_after) - stats.lost).abs() < 1e-12,
            "total heat conserved: before={total_before}, after={total_after}, lost={}",
            stats.lost
        );

        // Close the face (`Mode::None` -> links cut): A and B split and exchange zero heat.
        nets.with_cell_mut(a, |c| c.set_mode(5, Mode::None));
        nets.set_links(a, 0);
        nets.set_links(b, 0);
        cap_a.set_heat(500.0, None).unwrap();
        cap_b.set_heat(300.0, None).unwrap();
        nets.tick(&mut host);
        assert_eq!(nets.net_at(a).unwrap().heat_stats().transferred, 0.0);
        assert_eq!(
            cap_b.temperature(&mut host),
            300.0,
            "B received no heat across a closed face"
        );
    }
}
