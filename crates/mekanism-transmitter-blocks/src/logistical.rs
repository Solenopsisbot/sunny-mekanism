// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The join: this crate's transmitter tiles driving package E7's logistical transporter.
//!
//! Mekanism's `LogisticalTransporterBase` is one class holding two halves. Package E7 owns the
//! second — the A\* path search, the path cache, the in-flight ledger, the stacks and their per-tick
//! transit — and this crate owns the first: the tile, its network and the item capability caches.
//! Mekanism joined them with `this`; this module joins them with the four traits E7 asks a tile and
//! a network to answer ([`Transporter`], [`TransporterNetwork`], [`DestChecker`] and
//! [`TransitSink`]) plus the per-level state Java keeps in static fields.
//!
//! # Where each side of Java's class went
//!
//! | Java | Here |
//! |---|---|
//! | `Transmitter.getWorldPositionLong`, `LogisticalTransporterBase.getColor` | the tile's [`Transporter`] impl |
//! | `Transmitter.getConnectionType`, `LogisticalTransporterBase.getCost` | the same impl, from the tile's `TransmitterState` and [`cost_of`](crate::transporter::cost_of) |
//! | `InventoryNetwork.getTransmitter`, `getWorld` | [`NetView`]'s [`TransporterNetwork`] impl |
//! | `InventoryNetwork.calculateAcceptors` (the walk) | [`NetView::visit_acceptors`] |
//! | `NetworkAcceptorCache.getCachedAcceptor` | [`NetView::acceptor`] |
//! | `TransporterUtils.canInsert` | [`Destinations`] |
//! | `LogisticalTransporterBase.transit`/`needsSync`/`nextId` | [`TileTransit`] |
//! | `LogisticalTransporterBase.onUpdateServer`/`tryPull`/`tickTransit`/`drop`/`remove` | [`server_tick`], [`try_pull`], [`tick_transit`], [`drop_all`], [`forget_tile`] |
//! | `LogisticalTransporterBase.onUpdateClient` | [`crate::client_stacks::advance_client`] |
//! | `PathfinderCache`/`TransporterManager` (Java statics) | one [`TransporterPathfinder`] per level, in [`Transporters`] |
//! | `LogisticalTransporterBase.droppedItems` (`DroppedItems`) | [`Dropped`] |
//! | `getCapForSide`'s item cache | the runtime's `sources`: a transmitter's own six-side cache |
//! | `NetworkAcceptorCache.cachedAcceptors` | the runtime's `acceptors` |
//!
//! # Why this lives in this crate
//!
//! E7 depends on package E5's transmitter core (`mekanism-transmitters`) for `Mode`, `NetId` and the
//! sums a path is scored with, and on nothing above it. The tile, the level registry and the
//! capability caches are this crate's, so the join is a module here: the dependency runs
//! `mekanism-transmitter-blocks` → `mekanism-transporter` → `mekanism-transmitters`, and never the
//! other way.
//!
//! # The state Java keeps in statics
//!
//! `PathfinderCache` and `TransporterManager` are Java statics keyed by level; [`Transporters`] is
//! this crate's thread-local entry for one level (a `LevelRef` may only be touched on the thread that
//! owns it, which is also where the capability caches live). It also holds the two acceptor lookups,
//! the per-tile transit lists, the dropped-item queue.

use std::cell::RefCell;
use std::collections::HashMap;

use mekanism_api::serialization_constants as constants;
use mekanism_api::text::EnumColor;
use mekanism_inventory::transit::{AdvancedTransportEjector, TransitRequest};
use mekanism_transmitters::acceptor::keys;
use mekanism_transmitters::{AcceptorCache, Cell, Mode, NetId};
use mekanism_transporter::transit::TransitSink;
use mekanism_transporter::view::{AcceptorSite, DestChecker, Transporter, TransporterNetwork};
use mekanism_transporter::{
    Insert, Transit, TransporterPathfinder, TransporterStack, UpdateCtx, can_insert_into_handler,
};
use mod_api::{
    BlockPos, Compound, Direction, HostTransaction, ItemResource, JavaString, LevelRef,
    ResourceHandler, ServerHost, Tag,
};

use crate::networks::{LevelNets, Tile};
use crate::tier::{TICKS_PER_HALF_SECOND, TICKS_PER_SECOND};

/// The longest a transporter waits between pull attempts
/// (`Math.min(2 * SharedConstants.TICKS_PER_SECOND, (int) Math.exp(delayCount))`).
const MAX_PULL_RETRY: i32 = 2 * TICKS_PER_SECOND;

/// How many ids one tile keeps queued for the batch packet before the oldest are dropped
/// (`needsSync`/`deletes`). The packet drains them every tick (package C5/E10 call [`take_sync`]);
/// the bound only keeps a tile nobody drains from growing, and a tick never queues this many.
const MAX_PENDING_SYNC: usize = 1024;

/// One transmitter's stacks in flight (`LogisticalTransporterBase.transit`), the ids that changed
/// (`needsSync`) and the ids that left (`deletes`).
#[derive(Default)]
pub(crate) struct TileTransit {
    /// The stacks, by id, in insertion order.
    pub(crate) transit: Transit,
    /// The stacks that changed this tick, for the batch packet (`needsSync`).
    pub(crate) needs_sync: Vec<(i32, TransporterStack)>,
    /// The ids that left the list this tick, for the batch packet (`deletes`).
    pub(crate) deleted: Vec<i32>,
}

impl TileTransit {
    /// Queues a stack for the batch packet (`needsSync.put`).
    fn note_sync(&mut self, id: i32, stack: TransporterStack) {
        if self.needs_sync.len() >= MAX_PENDING_SYNC {
            self.needs_sync.remove(0);
        }
        self.needs_sync.push((id, stack));
    }

    /// Queues an id that left for the batch packet (`deletes.add`).
    fn note_delete(&mut self, id: i32) {
        if self.deleted.len() >= MAX_PENDING_SYNC {
            self.deleted.remove(0);
        }
        self.deleted.push(id);
    }
}

/// A stack waiting to be dropped into the world (`DroppedItems.DropInfo`).
struct Dropped {
    /// Where the tile dropping it stands.
    pos: [i32; 3],
    /// The items.
    item: ItemResource,
    /// How many.
    amount: i32,
    /// The offset from the tile within the block.
    offsets: [i32; 3],
}

/// Where a transmitter's neighbour item handlers come from: the game's capability caches live, and
/// any map a harness supplies instead.
///
/// Java has two such caches and so does the port — a transmitter's own six-side cache for its pull
/// (`getCapForSide`) and the network's acceptor index (`NetworkAcceptorCache`) — and both are this
/// trait, kept in two fields so a tick can hold one side's handler while it polls the other.
///
/// It is a trait because a test host may have no capability cache at all: Sunrise's `FakeHost`
/// panics on `level_register_capability_listener` (sunrise #7746; #7764 makes it answer none), so
/// [`set_handlers`] lets a harness ask the level's capability afresh instead
/// (`docs/gaps/port-ae67.md`).
pub trait AcceptorHandlers {
    /// The item handler the neighbour of `pos` on `side` exposes
    /// (`BlockCapabilityCache.create(...).getCapability()`), polled afresh when the cache is stale.
    fn connected<'a>(
        &'a mut self,
        host: &mut dyn ServerHost,
        pos: [i32; 3],
        side: usize,
    ) -> Option<&'a dyn ResourceHandler<ItemResource>>;

    /// Forgets the cache at `pos` (`clearCapabilityCaches`).
    fn forget(&mut self, pos: [i32; 3]);
}

/// The game's caches: one six-side item capability cache per transmitter (`AcceptorCache`).
struct Caches {
    level: LevelRef,
    caches: HashMap<[i32; 3], AcceptorCache<dyn ResourceHandler<ItemResource>>>,
}

impl Caches {
    fn new(level: LevelRef) -> Self {
        Self {
            level,
            caches: HashMap::new(),
        }
    }
}

impl AcceptorHandlers for Caches {
    fn connected<'a>(
        &'a mut self,
        host: &mut dyn ServerHost,
        pos: [i32; 3],
        side: usize,
    ) -> Option<&'a dyn ResourceHandler<ItemResource>> {
        let level = self.level;
        let cache = self
            .caches
            .entry(pos)
            .or_insert_with(|| AcceptorCache::new(keys::ITEM_KEY, level, pos));
        cache.connected(host, side).map(|handler| &**handler)
    }

    fn forget(&mut self, pos: [i32; 3]) {
        self.caches.remove(&pos);
    }
}

/// One level's transporter runtime: what Java keeps in `PathfinderCache`, `TransporterManager` and
/// the tiles' own fields.
pub(crate) struct Transporters {
    /// The path cache, the in-flight ledger and the A\*'s reused maps (`TransporterPathfinder`).
    paths: TransporterPathfinder,
    /// The network's acceptor index (`NetworkAcceptorCache`).
    acceptors: Box<dyn AcceptorHandlers>,
    /// Each transmitter's own six-side cache for its pull (`getCapForSide`).
    sources: Box<dyn AcceptorHandlers>,
    /// Every transmitter's stacks in flight, by position.
    transits: HashMap<[i32; 3], TileTransit>,
    /// What a finished tick drops into the world, at its commit (`droppedItems`).
    dropped: Vec<Dropped>,
}

impl Transporters {
    fn new(level: LevelRef) -> Self {
        Self {
            paths: TransporterPathfinder::new(),
            acceptors: Box::new(Caches::new(level)),
            sources: Box::new(Caches::new(level)),
            transits: HashMap::new(),
            dropped: Vec::new(),
        }
    }
}

thread_local! {
    /// Every level's transporter runtime, on the thread that owns the level (as the tile registry is).
    static TRANSPORTERS: RefCell<HashMap<LevelRef, Transporters>> = RefCell::new(HashMap::new());
}

/// Runs `f` on `level`'s transporter runtime, creating it on first use.
fn with_transporters<R>(level: LevelRef, f: impl FnOnce(&mut Transporters) -> R) -> R {
    TRANSPORTERS
        .with_borrow_mut(|map| f(map.entry(level).or_insert_with(|| Transporters::new(level))))
}

/// Runs `f` on `level`'s runtime when it exists, without creating one: a save of a level that never
/// had a transmitter in flight keeps no empty runtime.
fn with_transporters_if<R>(level: LevelRef, f: impl FnOnce(&Transporters) -> R) -> Option<R> {
    TRANSPORTERS.with_borrow(|map| map.get(&level).map(f))
}

/// Installs `level`'s acceptor lookups: the network's index and each transmitter's own pull cache.
///
/// The live path never calls this (the runtime builds the game's caches on first use); a harness
/// whose host has no capability cache supplies a map of its own here and then drives the adapter.
pub fn set_handlers(
    level: LevelRef,
    acceptors: Box<dyn AcceptorHandlers>,
    sources: Box<dyn AcceptorHandlers>,
) {
    with_transporters(level, |runtime| {
        runtime.acceptors = acceptors;
        runtime.sources = sources;
    });
}

/// The packed position a `[i32; 3]` names.
fn packed(pos: [i32; 3]) -> i64 {
    BlockPos::new(pos[0], pos[1], pos[2]).pack()
}

/// The `[i32; 3]` a packed position names.
fn unpack(pos: i64) -> [i32; 3] {
    let at = BlockPos::unpack(pos);
    [at.x, at.y, at.z]
}

/// One side of a packed position, as index into [`Direction::ALL`].
fn side_index(direction: Direction) -> usize {
    direction as usize
}

/// One transmitter tile's answers to the path search (`LogisticalTransporterBase` +
/// `Transmitter`): its position, its colour, its six modes and what stepping through it costs.
impl Transporter for Tile {
    fn world_position_long(&self) -> i64 {
        packed(self.pos)
    }

    fn color(&self) -> Option<EnumColor> {
        self.state.colour
    }

    fn connection_type(&self, side: Direction) -> Mode {
        self.state.mode(side_index(side))
    }

    fn can_connect(&self, side: Direction) -> bool {
        self.state.rules(None).can_connect(side_index(side))
    }

    fn cost(&self) -> f64 {
        crate::transporter::cost_of(self.state.kind, &self.state.stats())
    }
}

/// One network, as the path search walks it (`InventoryNetwork`): its transmitters, its acceptors
/// and its identity for the path cache.
///
/// Borrows the level's tiles (read-only) and the runtime's acceptor caches (to poll a side's
/// handler), which is why the two are separate fields rather than one registry.
pub(crate) struct NetView<'a> {
    /// The level's transmitters: the tiles and their cells.
    pub(crate) nets: &'a LevelNets,
    /// The network the search starts from (`DynamicNetwork.getUUID`'s `NetId`).
    pub(crate) id: NetId,
    /// The network's acceptor index (`NetworkAcceptorCache`).
    pub(crate) acceptors: &'a mut dyn AcceptorHandlers,
}

impl NetView<'_> {
    /// The `index`th cell of this network: its position and its acceptor bitset.
    fn cell_at(&self, index: usize) -> Option<([i32; 3], u8)> {
        let id = *self.nets.nets.net(self.id)?.cells().get(index)?;
        let cell: &Cell = self.nets.nets.cell_by_id(id)?;
        Some((cell.pos(), cell.acceptors()))
    }
}

impl TransporterNetwork for NetView<'_> {
    fn transmitter(&self, pos: i64) -> Option<&dyn Transporter> {
        let at = unpack(pos);
        let cell = self.nets.nets.cell(at)?;
        // `InventoryNetwork.getTransmitter`: the tile at `pos`, if it is a transmitter of *this*
        // network. A tile of another colour is another network (package E6's link rule), so a path
        // never crosses into one.
        if cell.net() != self.id {
            return None;
        }
        let tile = self.nets.tile(at)?;
        Some(tile as &dyn Transporter)
    }

    fn level(&self) -> LevelRef {
        self.nets.level()
    }

    fn id(&self) -> NetId {
        self.id
    }

    fn visit_acceptors(
        &mut self,
        host: &mut dyn ServerHost,
        _color: Option<EnumColor>,
        visit: &mut dyn FnMut(&mut dyn ServerHost, AcceptorSite<'_>),
    ) {
        // `InventoryNetwork.calculateAcceptors`: every acceptor the network's transmitters reach,
        // one site per side. The strict-input colour filter is the acceptor's own
        // (`ISideConfiguration.getEjector`, `InventoryNetwork.java:88-96`); the search applies it
        // with `color` once the installed probe has answered (`crate::logistical::Destinations`).
        let cells = self
            .nets
            .nets
            .net(self.id)
            .map_or(0, |net| net.cells().len());
        for index in 0..cells {
            let Some((pos, bits)) = self.cell_at(index) else {
                continue;
            };
            for side in 0..6 {
                if bits & mekanism_transmitters::side_bit(side) == 0 {
                    continue;
                }
                let at = mekanism_transmitters::neighbour(pos, side);
                let Some(handler) = self.acceptors.connected(host, pos, side) else {
                    // The neighbour stopped answering: the next connection pass drops the bit.
                    continue;
                };
                let site = AcceptorSite {
                    pos: packed(at),
                    // The stack leaves the transmitter on `side`, which is the direction
                    // `AcceptorData.sides` records (the acceptor's own side is the opposite).
                    side: Direction::ALL[side],
                    handler,
                };
                visit(&mut *host, site);
            }
        }
    }

    fn acceptor(
        &mut self,
        host: &mut dyn ServerHost,
        pos: i64,
        side: Direction,
    ) -> Option<&dyn ResourceHandler<ItemResource>> {
        // `getCachedAcceptor(acceptorPos, side)`: `side` is the acceptor's own, so the transmitter
        // is the neighbour that way and its own side is the opposite.
        let at = unpack(pos);
        let transmitter = mekanism_transmitters::neighbour(at, side_index(side));
        let transmitter_side = side_index(side.opposite());
        let (known, recorded) = match self.nets.nets.cell(transmitter) {
            Some(cell) => (cell.net() == self.id, cell.has_acceptor(transmitter_side)),
            None => (false, false),
        };
        if !known || !recorded {
            return None;
        }
        self.acceptors
            .connected(host, transmitter, transmitter_side)
    }
}

/// `TransporterUtils.canInsert`: whether `amount` of `item` would go into the item handler on `side`
/// of the block at `pos` right now.
///
/// The two tile-shaped branches Java adds here need a block entity's sorter
/// (`IAdvancedTransportEjector.canSendHome`, for a forced delivery) and its side configuration's
/// strict input colour. Only the core knows those, so it installs an
/// [`AcceptorProbe`](mekanism_transporter::AcceptorProbe) at startup
/// (`crates/mekanism/src/transport_probe.rs`); the tile-free half of the check is
/// [`can_insert_into_handler`].
pub(crate) struct Destinations;

impl DestChecker for Destinations {
    /// `TransporterUtils.canInsert` (`TransporterUtils.java:82-106`): the forced branch asks an
    /// `IAdvancedTransportEjector` whether it can take the stack back, a strict-input face refuses a
    /// stack of another colour, and otherwise the handler is simulated.
    fn can_insert(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: i64,
        side: Direction,
        color: Option<EnumColor>,
        item: Option<&ItemResource>,
        amount: i32,
        force: bool,
        tx: &mod_api::TransactionContext,
    ) -> bool {
        if amount == 0 {
            // `TransferPreconditions.checkNonEmptyNonNegative` then the zero-count answer.
            return true;
        }
        let Some(item) = item else {
            return false;
        };
        if amount < 0 {
            return false;
        }
        let probe = mekanism_transporter::view::acceptor_probe();
        if force {
            // `if (force && tile instanceof IAdvancedTransportEjector sorter) return
            // sorter.canSendHome(...)`: a sorter takes its own stack back through the inventory
            // behind it, not through the item handler the network reached.
            if let Some(ejector) = probe.and_then(|probe| probe.ejector(host, level, pos)) {
                return ejector.can_send_home(host, item, amount);
            }
        } else if let Some(strict) =
            probe.and_then(|probe| probe.strict_input_colour(host, level, pos, side.opposite()))
            && Some(strict) != color
        {
            // `:91-97`: a face configured to eject only one colour refuses the others.
            return false;
        }
        can_insert_into_handler(host, level, pos, side, Some(item), amount, tx)
    }
}

/// The one destination checker every search and tick uses.
static DESTINATIONS: Destinations = Destinations;

/// What a transit tick asks of the rest of the world (`LogisticalTransporterBase`'s own tile calls).
struct Sink<'a> {
    /// Every other transmitter's stacks in flight, to hand a stack on (`entityEntering`).
    transits: &'a mut HashMap<[i32; 3], TileTransit>,
    /// This transmitter's stacks that changed, for the batch packet (`needsSync`).
    needs_sync: &'a mut Vec<(i32, TransporterStack)>,
    /// This tick's dropped items, flushed at the commit (`droppedItems`).
    dropped: &'a mut Vec<Dropped>,
    /// The transmitter being ticked, for the dropped items' block position.
    pos: [i32; 3],
}

impl TransitSink for Sink<'_> {
    fn enter(
        &mut self,
        _host: &mut dyn ServerHost,
        pos: i64,
        mut stack: TransporterStack,
        progress: i32,
    ) {
        // `entityEntering`: the stack keeps a new id at the next transmitter, at the progress it
        // entered with, and is queued for the batch packet there.
        stack.progress = progress;
        let entry = self.transits.entry(unpack(pos)).or_default();
        let id = entry.transit.push(stack.clone());
        entry.note_sync(id, stack);
    }

    fn drop_stack(&mut self, stack: &TransporterStack, offsets: [i32; 3]) {
        let Some(item) = stack.item_type().cloned() else {
            return;
        };
        if stack.size() <= 0 {
            return;
        }
        self.dropped.push(Dropped {
            pos: self.pos,
            item,
            amount: stack.size(),
            offsets,
        });
    }

    fn ejector(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: i64,
    ) -> Option<Box<dyn AdvancedTransportEjector>> {
        // `WorldUtils.getTileEntity(level, pos) instanceof IAdvancedTransportEjector`: only the
        // core knows where the sorter residents are, so it installs the probe
        // (`docs/gaps/port-p21.md`).
        mekanism_transporter::view::acceptor_probe()?.ejector(host, level, pos)
    }

    fn sync(&mut self, stack_id: i32, stack: &TransporterStack) {
        if self.needs_sync.len() >= MAX_PENDING_SYNC {
            self.needs_sync.remove(0);
        }
        self.needs_sync.push((stack_id, stack.clone()));
    }
}

/// What one `try_pull` attempt did, which decides the backoff (`onUpdateServer`'s `delay`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pull {
    /// Nothing was available on any PULL side: the retry stays at three ticks (`request.isEmpty`).
    Nothing,
    /// At least one item really left its source and is in flight: ten ticks, backoff reset.
    Pulled,
    /// The source offered items and no destination took them: the backoff grows.
    Refused,
}

/// `Math.min(2 * SharedConstants.TICKS_PER_SECOND, (int) Math.exp(delayCount))`: how long a
/// transporter waits after `count` refused pulls in a row.
fn retry_delay(count: i32) -> i32 {
    let grown = mod_api::java_math::exp(f64::from(count)) as i32;
    grown.min(MAX_PULL_RETRY)
}

/// Advances a sorter at its resident position. A front transporter receives its committed
/// stack and tracking update; an ordinary inventory receives items through its sided capability.
pub fn tick_sorter(
    host: &mut dyn ServerHost,
    sorter: &mut mekanism_transporter::sorter::Sorter,
    connections: &mut mekanism_transporter::sorter::SorterConnections,
    can_function: bool,
) -> Result<i32, mod_api::TransactionError<mekanism_transporter::sorter::SorterError>> {
    if !sorter.advance(can_function) {
        return Ok(0);
    }
    let front = connections.front();
    let routed = crate::with_level_networks(front.level, |nets| {
        let this = nets.tile(front.pos)?;
        if !crate::transporter::is_transporter(this.state.kind) {
            return None;
        }
        let Some(id) = nets.nets.cell(front.pos).map(|cell| cell.net()) else {
            return Some(Ok(0));
        };
        if !front
            .side
            .is_some_and(|face| this.state.rules(None).can_connect(side_index(face)))
        {
            return Some(Ok(0));
        }
        Some(with_transporters(front.level, |runtime| {
            let mut net = NetView {
                nets,
                id,
                acceptors: &mut *runtime.acceptors,
            };
            let pipe = mekanism_transporter::sorter::SorterPipe {
                this,
                net: &mut net,
                paths: &mut runtime.paths,
                dest: &DESTINATIONS,
            };
            let transfer = sorter.transfer(host, connections, Some(pipe))?;
            if let Some(stack) = transfer.in_flight {
                let tile = runtime.transits.entry(front.pos).or_default();
                let id = tile.transit.push(stack.clone());
                tile.note_sync(id, stack);
            }
            Ok(transfer.moved)
        }))
    })
    .flatten();
    match routed {
        Some(result) => result,
        None => sorter
            .transfer(host, connections, None)
            .map(|transfer| transfer.moved),
    }
}

/// `TileEntityLogisticalTransporterBase.onUpdateServer`'s second half: the pull (behind its backoff)
/// and then one tick of transit, for the transmitter at `pos`.
pub(crate) fn server_tick(nets: &mut LevelNets, host: &mut dyn ServerHost, pos: [i32; 3]) -> bool {
    let Some(delay) = nets.state(pos).map(|state| state.pull_delay) else {
        return false;
    };
    if delay > 0 {
        // `if (delay > 0) delay--`: a pull that just happened waits out its backoff.
        if let Some(state) = nets.state_mut(pos) {
            state.pull_delay = delay - 1;
        }
    } else {
        if let Some(state) = nets.state_mut(pos) {
            state.pull_delay = 3;
        }
        let outcome = try_pull(nets, host, pos);
        if let Some(state) = nets.state_mut(pos) {
            match outcome {
                Pull::Nothing => {}
                Pull::Pulled => {
                    state.pull_delay = TICKS_PER_HALF_SECOND;
                    state.pull_backoff = 0;
                }
                Pull::Refused => {
                    state.pull_backoff = state.pull_backoff.saturating_add(1);
                    state.pull_delay = retry_delay(state.pull_backoff);
                }
            }
        }
    }
    tick_transit(nets, host, pos)
}

/// `LogisticalTransporterBase.tryPull`: take what the PULL sides offer into the network. Answers how
/// many items moved.
pub(crate) fn try_pull(nets: &LevelNets, host: &mut dyn ServerHost, pos: [i32; 3]) -> Pull {
    let Some(state) = nets.state(pos).cloned() else {
        return Pull::Nothing;
    };
    let amount = state.stats().pull_rate.clamp(0, i64::from(i32::MAX)) as i32;
    if amount <= 0 || !state.has_pull_side() {
        return Pull::Nothing;
    }
    let colour = state.colour;
    let Some(id) = nets.nets.cell(pos).map(Cell::net) else {
        return Pull::Nothing;
    };
    let mut outcome = Pull::Nothing;
    for side in 0..6 {
        if state.mode(side) != Mode::Pull {
            continue;
        }
        // `getBlockPos().relative(side)`: the block the items come out of.
        let from = mekanism_transmitters::neighbour(pos, side);
        // `getCapForSide`: the tile's own capability cache, not the network's acceptor index.
        outcome = pull_from(nets, host, pos, from, side, id, colour, amount);
        // `if (!request.isEmpty())`: only a source that offered something affects the backoff, so
        // an empty side leaves `Nothing` for the next one and for the caller.
        if outcome != Pull::Nothing {
            break;
        }
    }
    outcome
}

/// The insert half of `tryPull`, for one PULL side: probe the source, route one of the items it
/// offers, and take out exactly what the route sends — all in one transaction, so an aborted
/// insert leaves the source untouched.
///
/// Java builds one `TransitRequest` over the whole source (`TransitRequest.anyItem`) and lets
/// `getPaths` pick the item that fits. The port's capability handlers are lent by the game as
/// package-owned boxes and a `TransitRequest` must own an `Arc` of the handler to extract from it, so
/// the source is probed through the loan and its items are tried in Java's order (highest slot
/// first), the first that reaches anywhere winning (`docs/gaps/port-ae67.md`).
#[allow(clippy::too_many_arguments)]
fn pull_from(
    nets: &LevelNets,
    host: &mut dyn ServerHost,
    pos: [i32; 3],
    from: [i32; 3],
    side: usize,
    id: NetId,
    colour: Option<EnumColor>,
    amount: i32,
) -> Pull {
    let level = nets.level();
    let Some(this) = nets.tile(pos) else {
        return Pull::Nothing;
    };
    with_transporters(level, |runtime| {
        let Transporters {
            paths,
            acceptors,
            sources,
            transits,
            ..
        } = runtime;
        let Some(handler) = sources.connected(host, pos, side) else {
            return Pull::Nothing;
        };
        let mut tile = transits.remove(&pos).unwrap_or_default();
        let mut net = NetView {
            nets,
            id,
            acceptors: &mut **acceptors,
        };
        let answer = host.transaction(|host, tx| -> Result<i64, Pull> {
            let offered = probe_source(host, handler, amount, tx).map_err(|error| {
                log::error!("Probing transporter source: {error:?}");
                Pull::Refused
            })?;
            if offered.is_empty() {
                return Err(Pull::Nothing);
            }
            for probe in &offered {
                let Some(request) = TransitRequest::simple(probe.item.clone(), probe.total) else {
                    continue;
                };
                let mut insert = Insert {
                    host,
                    level,
                    net: &mut net,
                    paths,
                    dest: &DESTINATIONS,
                    tx,
                    this,
                    color: colour,
                };
                let response =
                    insert.pull_into(&mut tile.transit, packed(from), &request, 0, None, None);
                if response.is_empty() {
                    continue;
                }
                let sent = response.sending_amount();
                if take_from_source(host, tx, handler, probe, sent).map_err(|error| {
                    log::error!("Extracting probed transporter stack: {error:?}");
                    Pull::Refused
                })? {
                    return Ok(i64::from(sent));
                }
                // The source no longer holds what the route counted on: roll the whole attempt back.
                return Err(Pull::Refused);
            }
            Err(Pull::Refused)
        });
        let pulled = match answer {
            Ok(pulled) => {
                // `emitStack`: the new stack is announced to the clients tracking the tile.
                if let Some((stack_id, stack)) = tile.transit.numbered().last() {
                    tile.note_sync(stack_id, stack.clone());
                }
                pulled
            }
            Err(_) => 0,
        };
        if !tile.transit.is_empty() || !tile.needs_sync.is_empty() || !tile.deleted.is_empty() {
            transits.insert(pos, tile);
        }
        if pulled > 0 {
            Pull::Pulled
        } else if answer.is_ok() {
            Pull::Nothing
        } else {
            Pull::Refused
        }
    })
}

/// One item a source offers and the slots it sits in (`HandlerTransitRequest.HandlerItemData`).
struct Probe {
    /// What it is.
    item: ItemResource,
    /// How much of it the source can give, up to the pull amount.
    total: i32,
    /// Which slots hold it, and how much of it each offered, highest slot first.
    slots: Vec<(usize, i32)>,
}

/// `TransitRequest.definedItem`'s probe: what `handler` can give, up to `amount` of each item, in
/// Java's slot order (from the bottom of the inventory up).
fn probe_source(
    host: &mut dyn ServerHost,
    handler: &dyn ResourceHandler<ItemResource>,
    amount: i32,
    tx: &mod_api::TransactionContext,
) -> Result<Vec<Probe>, mod_api::TransactionError<mod_api::Overanswered>> {
    let mut offered: Vec<Probe> = Vec::new();
    let size = handler.size(host);
    // The probe is a transaction that always aborts: nothing it extracts survives.
    if !host.transaction_matches(Some(tx)) {
        return Err(mod_api::TransactionError::InvalidContext);
    }
    match host.transaction(|host, sim| {
        for index in (0..size).rev() {
            let Some(resource) = handler.resource(host, index) else {
                continue;
            };
            let counted = offered
                .iter()
                .find(|probe| probe.item == resource)
                .map_or(0, |probe| probe.total);
            let room = amount - counted;
            if room <= 0 {
                continue;
            }
            let extractable = handler
                .extract_at(host, sim, index, &resource, room.max(0) as u32)
                .map_err(Some)? as i32;
            if extractable <= 0 {
                continue;
            }
            match offered.iter_mut().find(|probe| probe.item == resource) {
                Some(probe) => {
                    probe.total += extractable;
                    probe.slots.push((index, extractable));
                }
                None => offered.push(Probe {
                    item: resource,
                    total: extractable,
                    slots: vec![(index, extractable)],
                }),
            }
        }
        Err::<(), _>(None)
    }) {
        Err(mod_api::TransactionError::Aborted(None)) => Ok(offered),
        Err(mod_api::TransactionError::Aborted(Some(error))) => Err(error),
        Err(mod_api::TransactionError::Unavailable) => Err(mod_api::TransactionError::Unavailable),
        Err(mod_api::TransactionError::CommitRefused) => {
            Err(mod_api::TransactionError::CommitRefused)
        }
        Err(mod_api::TransactionError::InvalidContext) => {
            Err(mod_api::TransactionError::InvalidContext)
        }
        Ok(()) => unreachable!("the source probe always aborts"),
    }
}

/// Takes `wanted` of `probe`'s items out of the source (`TransitResponse#use`), answering whether
/// all of it left.
fn take_from_source(
    host: &mut dyn ServerHost,
    tx: &mod_api::TransactionContext,
    handler: &dyn ResourceHandler<ItemResource>,
    probe: &Probe,
    wanted: i32,
) -> Result<bool, mod_api::TransactionError<mod_api::Overanswered>> {
    let mut taken = 0;
    for (slot, held) in &probe.slots {
        let to_take = (wanted - taken).min(*held);
        if to_take <= 0 {
            continue;
        }
        let extracted =
            handler.extract_at(host, tx, *slot, &probe.item, to_take.max(0) as u32)? as i32;
        if extracted < to_take {
            // The handler's contents do not line up with what the probe found: the caller rolls the
            // whole transfer back.
            return Ok(false);
        }
        taken += extracted;
        if taken == wanted {
            break;
        }
    }
    Ok(taken == wanted)
}

/// `LogisticalTransporterBase.tickTransit`: advance every in-flight stack of the transmitter at
/// `pos` by one tick, moving them between transporters and into destinations, and queue the ones
/// that changed for the batch packet.
///
/// Answers whether anything was written, which is when Java marks the chunk for save
/// (`deletes` or `needsSync` non-empty).
pub(crate) fn tick_transit(nets: &LevelNets, host: &mut dyn ServerHost, pos: [i32; 3]) -> bool {
    let level = nets.level();
    let Some(id) = nets.nets.cell(pos).map(Cell::net) else {
        return false;
    };
    let Some(speed) = nets.state(pos).map(|state| state.stats().speed) else {
        return false;
    };
    with_transporters(level, |runtime| {
        let Transporters {
            paths,
            acceptors,
            transits,
            dropped,
            ..
        } = runtime;
        let Some(mut tile) = transits.remove(&pos) else {
            // `if (!transit.isEmpty())`: a transmitter with nothing in flight ticks nothing.
            return false;
        };
        let visited: Vec<i32> = tile.transit.numbered().map(|(id, _)| id).collect();
        let committed = {
            let mut net = NetView {
                nets,
                id,
                acceptors: &mut **acceptors,
            };
            let mut sink = Sink {
                transits,
                needs_sync: &mut tile.needs_sync,
                dropped,
                pos,
            };
            host.transaction(|host, tx| -> Result<(), ()> {
                let mut ctx = UpdateCtx {
                    host,
                    level,
                    net: &mut net,
                    paths,
                    dest: &DESTINATIONS,
                    speed,
                    pos: packed(pos),
                    sink: &mut sink,
                    tx,
                };
                tile.transit.update(&mut ctx);
                Ok(())
            })
            .is_ok()
        };
        if committed {
            for id in visited {
                if tile.transit.get(id).is_none() {
                    tile.note_delete(id);
                }
            }
            flush_dropped(host, level, dropped);
        }
        let written = !tile.deleted.is_empty() || !tile.needs_sync.is_empty();
        if !tile.transit.is_empty() || written {
            transits.insert(pos, tile);
        }
        written
    })
}

/// `preRemoveSideEffects`: drop every in-flight stack of the transmitter at `pos` into the world,
/// unless the block is only being upgraded (`isUpgrading`).
pub fn drop_all(nets: &LevelNets, host: &mut dyn ServerHost, pos: [i32; 3]) {
    let Some(state) = nets.state(pos) else {
        return;
    };
    if state.upgrading {
        // The alloy upgrade takes the stacks along: they are not spilled.
        return;
    }
    let level = nets.level();
    with_transporters(level, |runtime| {
        let Transporters {
            paths,
            transits,
            dropped,
            ..
        } = runtime;
        let Some(mut tile) = transits.remove(&pos) else {
            return;
        };
        let committed = {
            let mut sink = Sink {
                transits,
                needs_sync: &mut tile.needs_sync,
                dropped,
                pos,
            };
            host.transaction(|host, tx| -> Result<(), ()> {
                tile.transit
                    .drop_all(host, level, paths, &mut sink, tx, packed(pos));
                Ok(())
            })
            .is_ok()
        };
        if committed {
            flush_dropped(host, level, dropped);
        }
    });
}

/// Drops a tick's queued stacks, split at the item's own stack size as `InventoryUtils.dropStack`
/// does, at the tile's position plus the offsets the stack's geometry gave.
fn flush_dropped(host: &mut dyn ServerHost, level: LevelRef, dropped: &mut Vec<Dropped>) {
    for drop in dropped.drain(..) {
        let at = [
            drop.pos[0] + drop.offsets[0],
            drop.pos[1] + drop.offsets[1],
            drop.pos[2] + drop.offsets[2],
        ];
        let Some(max) = host
            .max_stack_size(drop.item.item())
            .filter(|size| *size > 0)
        else {
            log::error!("Cannot resolve stack size for transporter drop at {at:?}");
            continue;
        };
        let max = i64::from(max).min(i64::from(i32::MAX)) as i32;
        let mut left = drop.amount;
        while left > 0 {
            let count = left.min(max);
            if let Some(stack) = drop.item.to_stack(count.max(1) as u32)
                && let Err(error) = level.pop_resource(&mut *host, at, stack)
            {
                log::error!("Dropping transporter contents at {at:?}: {error:?}");
                break;
            }
            left -= count;
        }
    }
}

/// `remove`/`onWorldSeparate` for the transmitter at `pos`: forget its in-flight stacks and the
/// paths cached for its network.
///
/// The in-flight ledger's reservations are not released here: `TransporterManager::remove` wants the
/// host a teardown hook does not have (`docs/gaps/port-ae67.md`).
pub(crate) fn forget_tile(level: LevelRef, pos: [i32; 3], net: NetId) {
    with_transporters(level, |runtime| {
        runtime.transits.remove(&pos);
        runtime.acceptors.forget(pos);
        runtime.sources.forget(pos);
        runtime.paths.cache.forget(net);
    });
}

/// A level unloading: forget every path, every stack in flight and every cache (`reset`).
pub fn forget_level(level: LevelRef) {
    TRANSPORTERS.with_borrow_mut(|map| {
        map.remove(&level);
    });
}

/// The networks whose connections changed (`PathfinderCache.onChanged`).
pub(crate) fn network_changed(level: LevelRef, networks: impl IntoIterator<Item = NetId>) {
    with_transporters(level, |runtime| {
        runtime.paths.on_network_changed(networks);
    });
}

/// The stacks that changed at `pos` since the last call, for the batch packet (`needsSync` and
/// `deletes`), clearing them.
pub fn take_sync(level: LevelRef, pos: [i32; 3]) -> (Vec<i32>, Vec<(i32, TransporterStack)>) {
    with_transporters(level, |runtime| {
        let Some(tile) = runtime.transits.get_mut(&pos) else {
            return (Vec::new(), Vec::new());
        };
        (
            std::mem::take(&mut tile.deleted),
            std::mem::take(&mut tile.needs_sync),
        )
    })
}

/// Whether the transmitter at `pos` has anything in flight, for a save or a diagnostic.
pub fn is_idle(level: LevelRef, pos: [i32; 3]) -> bool {
    with_transporters(level, |runtime| {
        runtime
            .transits
            .get(&pos)
            .is_none_or(|tile| tile.transit.is_empty())
    })
}

/// `LogisticalTransporterBase.write`'s `ITEMS` list (`:414-424`): every stack in flight at `pos`,
/// destination first, each in [`TransporterStack::write`]'s compound. Nothing is written when the
/// tile holds no stacks, as Java writes no list then.
pub fn write_transit(level: LevelRef, pos: [i32; 3], tag: &mut Compound) {
    let saved = with_transporters_if(level, |runtime| {
        let tile = runtime.transits.get(&pos)?;
        (!tile.transit.is_empty()).then(|| {
            tile.transit
                .stacks()
                .map(|stack| {
                    let mut one = Compound::new();
                    stack.write(&mekanism_transporter::stack::RegistryItems, &mut one);
                    Tag::Compound(one)
                })
                .collect::<Vec<_>>()
        })
    })
    .flatten();
    if let Some(saved) = saved {
        tag.insert(JavaString::from(constants::ITEMS), Tag::List(saved));
    } else {
        // Java writes a fresh compound, so a tile that held stacks before this save and holds
        // none now writes no list at all rather than keeping the payload's old one.
        tag.remove(&JavaString::from(constants::ITEMS));
    }
}

/// `LogisticalTransporterBase.read` (`:406-412`): the stacks a save left in flight, put back at
/// their ids from zero (`addStack(nextId++, …)`, which is also where `nextId` restarts, since Java
/// saves no counter). A stack carries no path, so its first tick after the load finds it a new
/// one ([`crate::Transit::update`]).
pub fn read_transit(level: LevelRef, pos: [i32; 3], tag: &Compound) {
    let Some(Tag::List(saved)) = tag.get(&JavaString::from(constants::ITEMS)) else {
        return;
    };
    let mut loaded = Vec::with_capacity(saved.len());
    for one in saved {
        let Tag::Compound(one) = one else {
            continue;
        };
        loaded.push(TransporterStack::read(
            &mekanism_transporter::stack::RegistryItems,
            one,
        ));
    }
    if loaded.is_empty() {
        // Every transmitter's load calls this; only one with stacks in the save has state.
        return;
    }
    with_transporters(level, |runtime| {
        let tile = runtime.transits.entry(pos).or_default();
        // The save is the tile's whole in-flight list; a live one the runtime still held for this
        // position is the same list before the round trip.
        tile.transit = Transit::new();
        for stack in loaded {
            tile.transit.push(stack);
        }
    });
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod sorter_tests {
    use super::*;
    use crate::{TransmitterState, TransmitterType};
    use mekanism_api::tier::BaseTier;
    use mekanism_transporter::sorter::{Sorter, SorterConnections};
    use mod_api::prelude::ItemsHost;
    use mod_api::testing::FakeHost;
    use mod_api::{Compound, Identifier, ItemStack, Tag};

    #[test]
    fn sorter_resumes_the_saved_destination_through_a_live_transporter() {
        // TileEntityLogisticalSorter.java:163-170 persists the next sided destination.
        // InventoryNetwork.java:57-68,90-108 keeps equal responses at separate positions.
        // TransporterPathfinder.java:119-141 returns the saved target (south here)
        // and stores the other destination (east) for the following transfer.
        let mut host = FakeHost::new();
        let level = host.level.level();
        let stone = Identifier::parse("minecraft:stone").unwrap();
        host.registries.resolve_items([stone.clone()]).unwrap();
        let key = host.item_key(&stone).unwrap();
        let pos = [0, 64, 0];
        let back = [-1, 64, 0];
        let pipe = [1, 64, 0];
        let east = [2, 64, 0];
        let south = [1, 64, 1];
        for at in [back, east, south] {
            let chest = host.level.block_entity(at);
            chest.with_items(1);
            let items = chest.items.as_mut().unwrap();
            items.limit = 64;
            if at == back {
                items.slots[0] = ItemStack::new(key, 4);
            }
        }
        crate::with_level_networks(level, |nets| {
            nets.join(
                pipe,
                TransmitterState::new(TransmitterType::LogisticalTransporter, BaseTier::Ultimate),
                None,
            );
            nets.nets.set_acceptors(
                pipe,
                mekanism_transmitters::side_bit(Direction::East as usize)
                    | mekanism_transmitters::side_bit(Direction::South as usize),
            );
            nets.nets.tick(&mut host);
        })
        .unwrap();

        let mut target = Compound::new();
        // SidedBlockPos.java:15 reads SerializationConstants.POSITION ("position", line 273).
        target.insert("position".into(), Tag::Long(packed(south)));
        target.insert("side".into(), Tag::String("north".into()));
        let mut save = Compound::new();
        save.insert("rr_target".into(), Tag::Compound(target));
        for flag in ["eject", "single_item", "round_robin"] {
            save.insert(flag.into(), Tag::Byte(1));
        }
        let mut connections = SorterConnections::new(level, pos, Direction::East);
        for (remaining, destination) in [(3, south), (2, east)] {
            let mut sorter = Sorter::new(Box::new(|| {}));
            sorter.load(&host, &save);
            assert_eq!(
                sorter.round_robin_target().map(|target| target.pos),
                Some(packed(destination))
            );
            assert_eq!(
                tick_sorter(&mut host, &mut sorter, &mut connections, true).unwrap(),
                1
            );
            let (_, updates) = take_sync(level, pipe);
            assert_eq!(updates.len(), 1);
            assert_eq!(updates[0].1.dest(), Some(packed(destination)));
            assert_eq!(updates[0].1.size(), 1);
            assert_eq!(
                host.level
                    .block_entity_at(back)
                    .unwrap()
                    .items
                    .as_ref()
                    .unwrap()
                    .slots[0]
                    .as_ref()
                    .unwrap()
                    .count(),
                remaining
            );
            sorter.save(&host, &mut save);
        }
        crate::networks::forget_level(level);
    }
}
