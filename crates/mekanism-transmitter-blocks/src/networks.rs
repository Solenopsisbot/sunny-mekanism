// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! One level's transmitters: the network registry package E5 owns, plus the per-tile state, the
//! acceptor caches and the connection pass this package adds around it.
//!
//! Package E5's [`LevelNetworks`] is the graph: cells, networks, discovery, splits and the emit. It
//! knows nothing about block entities, block states or capabilities. This module is the level's
//! other half:
//!
//! - **The tile states** ([`TransmitterState`]) by position, which the block entity's save and load
//!   hooks read and write and the connection pass reads.
//! - **One acceptor cache per transmitter** ([`AcceptorCache`]), the six per-side capability polls
//!   that fill the acceptor bitset and answer the pull loop.
//! - **The connection pass** ([`LevelNets::refresh_connections`]): ask each side's neighbour, run
//!   [`ConnectionRules`](crate::connections::ConnectionRules), hand the two bitsets to the registry.
//! - **The pull loop** (`BufferedTransmitter.pullFromAcceptors`): on each PULL side, take up to the
//!   tier's rate into the network, in one transaction per side.
//!
//! # Where the registry lives
//!
//! Mekanism's registry is a process-wide singleton with a map of dimension data; this is one
//! [`Networks`] with one [`LevelNets`] per level, reached from a hook through
//! [`with_level_networks`]. A level's entry is created on its first transmitter and dropped when the
//! level unloads, so nothing of a closed world outlives it.
//!
//! # When the networks tick
//!
//! [`LevelNetworks::tick`] needs a `ServerHost`, and the once-a-level hooks (`level_tick_post`) do
//! not get one. So the level's counter is stamped by [`tick_level`] (which does get the level) and
//! the first transmitter of that level whose server tick runs [`LevelNets::tick_tile`] runs the
//! networks. The order within a tick is "the ticking tile's own pull, then the level's networks",
//! once per level per tick — which is Mekanism's order up to which tile the level visits first.
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use mekanism_api::chemical::ChemicalResource;
use mekanism_api::heat::{
    AMBIENT_TEMP, DEFAULT_HEAT_CAPACITY, DEFAULT_INVERSE_CONDUCTION, HeatCapacitor, HeatHandler,
};
use mekanism_api::text::EnumColor;
use mekanism_api::tier::BaseTier;
use mekanism_transmitters::acceptor::keys;
use mekanism_transmitters::{
    AcceptorCache, CellFlags, CellSpec, ConductorHeat, Kind, LevelNetworks, Mode, NONE, NetId,
    Removed, Res, VariableHeatCapacitor, neighbour, side_bit,
};
use mekanism_transporter::TransporterStack;
use mod_api::{
    BlockCapabilityOffer, BlockEntityRef, Direction, EnergyHandler, FluidResource,
    InvalidTransactionContext, ItemResource, LevelRef, Overanswered, ResourceHandler, ServerHost,
    SnapshotJournal, TransactionContext, TransactionError,
};

use crate::cell::TransmitterState;
use crate::connections::{Neighbour, TransmitterNeighbour, opposite_side};
use crate::kind::{TransmitterType, family};
use crate::shape::SIDES;

/// One transmitter tile's per-family capability cache: the six per-side polls the acceptor bitset
/// and the pull loop read.
enum FamilyCache {
    /// A cable asks `Capabilities.ENERGY.block()`.
    Energy(AcceptorCache<dyn EnergyHandler>),
    /// A pipe asks `Capabilities.FLUID.block()`.
    Fluid(AcceptorCache<dyn ResourceHandler<FluidResource>>),
    /// A tube asks `Capabilities.CHEMICAL.block()`.
    Chemical(AcceptorCache<dyn ResourceHandler<ChemicalResource>>),
    /// A transporter asks `Capabilities.ITEM.block()`.
    Item(AcceptorCache<dyn ResourceHandler<ItemResource>>),
    /// A conductor asks `Capabilities.HEAT`.
    Heat(AcceptorCache<dyn HeatHandler>),
}

impl FamilyCache {
    fn for_kind(kind: TransmitterType, level: LevelRef, pos: [i32; 3]) -> Self {
        match family(kind) {
            Kind::Energy => Self::Energy(AcceptorCache::new(keys::ENERGY_KEY, level, pos)),
            Kind::Fluid => Self::Fluid(AcceptorCache::new(keys::FLUID_KEY, level, pos)),
            Kind::Chemical => Self::Chemical(AcceptorCache::new(keys::CHEMICAL_KEY, level, pos)),
            Kind::Item => Self::Item(AcceptorCache::new(keys::ITEM_KEY, level, pos)),
            Kind::Heat => Self::Heat(AcceptorCache::new(keys::HEAT_KEY, level, pos)),
        }
    }

    /// `getConnectedAcceptor(side) != null`: whether the neighbour answers the capability, with the
    /// cache's own bit updated to say so.
    fn accepts(&mut self, host: &mut dyn ServerHost, side: usize) -> bool {
        match self {
            Self::Energy(cache) => cache.refresh_side(host, side),
            Self::Fluid(cache) => cache.refresh_side(host, side),
            Self::Chemical(cache) => cache.refresh_side(host, side),
            Self::Item(cache) => cache.refresh_side(host, side),
            Self::Heat(cache) => cache.refresh_side(host, side),
        }
    }

    /// Forgets every kept handler, for a chunk accessibility change or a removal.
    fn reset(&mut self) {
        match self {
            Self::Energy(cache) => cache.reset(),
            Self::Fluid(cache) => cache.reset(),
            Self::Chemical(cache) => cache.reset(),
            Self::Item(cache) => cache.reset(),
            Self::Heat(cache) => cache.reset(),
        }
    }
}

/// One transmitter tile in a level: its own state and where it is. The capability caches are not
/// here: they hold `Box<dyn ResourceHandler<…>>`, which is not `Send`, so they live on the thread that
/// owns the level ([`CACHES`]) while this registry stays shareable.
pub(crate) struct Tile {
    resident: Option<BlockEntityRef>,
    neighbor_revision: u64,
    redstone_dirty: bool,
    saved_heat: Option<f64>,
    pub(crate) state: TransmitterState,
    /// Its packed world position, which Java's `Transmitter` asks its tile for
    /// (`getWorldPositionLong`): the transporter adapter's [`Transporter`](crate::logistical) needs it
    /// and the state does not carry one.
    pub(crate) pos: [i32; 3],
}

/// Live capability-offer gate for one transmitter tile (`TileEntityUniversalCable.java:36`,
/// `TileEntityResourceTransmitter.java:42`, `TileEntityThermodynamicConductor.java:25`).
///
/// Kept beside [`CACHES`] so capability queries and heat-neighbour polls never borrow
/// [`NETWORKS`] reentrantly while a tick holds it.
struct TileGateState {
    resident: Option<BlockEntityRef>,
    kind: Kind,
    modes: [Mode; SIDES],
    redstone_activated: bool,
    alive: bool,
}

struct TileGate {
    state: Mutex<TileGateState>,
    heat: Option<Arc<VariableHeatCapacitor>>,
}

impl TileGate {
    fn allows(&self, entity: BlockEntityRef, expected_kind: Kind, side: Option<Direction>) -> bool {
        let guard = self.state.lock().expect("tile gate poisoned");
        if !guard.alive || guard.kind != expected_kind || guard.resident != Some(entity) {
            return false;
        }
        if guard.redstone_activated {
            return false;
        }
        if let Some(dir) = side
            && guard.modes[dir as usize] == Mode::None
        {
            return false;
        }
        true
    }
}

/// Staged writes for one buffered transmitter cell inside an open caller transaction.
///
/// Reverted automatically on abort by [`SnapshotJournal`]; committed into P57's single
/// [`LevelNetworks`] graph in [`SnapshotJournal::on_root_commit`], so aborted probes never mutate
/// the graph or raise `needs_update`.
#[derive(Clone, Debug, Default, PartialEq)]
struct StagedBuffer {
    delta: i64,
    res: Option<Res>,
}

struct BufferJournal {
    level: LevelRef,
    pos: [i32; 3],
    entity: BlockEntityRef,
    kind: Kind,
    staged: Mutex<StagedBuffer>,
}

impl SnapshotJournal for BufferJournal {
    type Snapshot = StagedBuffer;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.staged.lock().expect("buffer journal poisoned").clone()
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        *self.staged.lock().expect("buffer journal poisoned") = snapshot;
    }

    fn on_root_commit(&self, _original_snapshot: Self::Snapshot, host: &mut dyn ServerHost) {
        let committed = {
            let mut guard = self.staged.lock().expect("buffer journal poisoned");
            std::mem::take(&mut *guard)
        };
        if committed.delta <= 0 {
            return;
        }
        let applied = NETWORKS.with(|networks| {
            let Ok(mut networks) = networks.try_borrow_mut() else {
                return false;
            };
            let Some(nets) = networks.level_if(self.level) else {
                return false;
            };
            if nets
                .tile(self.pos)
                .is_none_or(|tile| tile.resident != Some(self.entity))
            {
                return false;
            }
            match self.kind {
                Kind::Energy => nets.nets.insert_energy(self.pos, committed.delta) > 0,
                Kind::Fluid | Kind::Chemical => {
                    let Some(res) = committed.res else {
                        return false;
                    };
                    let moved = nets.nets.insert_resource(self.pos, &res, committed.delta);
                    if moved > 0
                        && let Some(name) = res.registry_id(&*host)
                        && let Some(tile) = nets.tiles.get_mut(&self.pos)
                    {
                        tile.state.set_resource_name(Some(name));
                    }
                    moved > 0
                }
                Kind::Item | Kind::Heat => false,
            }
        });
        if applied {
            let _ = self.entity.set_changed(host);
        }
    }
}

type GateMap = HashMap<(LevelRef, [i32; 3]), Arc<TileGate>>;
type JournalMap = HashMap<(LevelRef, [i32; 3], BlockEntityRef), Arc<BufferJournal>>;

thread_local! {
    /// Every loaded transmitter's six-side capability caches, on the thread that owns the level.
    ///
    /// A `Capability<T>` is a boxed handler and the handler traits are not `Send`, so a cache can
    /// never leave the thread it was polled on; the game polls them from the owning level's thread,
    /// which is where this table lives. See `docs/gaps/port-e6.md`.
    ///
    /// An entry is dropped when its tile leaves the registry ([`LevelNets::leave`]) and with the
    /// whole level ([`Networks::forget`]), so a transmitter that is removed or whose level unloads
    /// keeps nothing here.
    static CACHES: RefCell<HashMap<(LevelRef, [i32; 3]), FamilyCache>> = RefCell::new(HashMap::new());
    /// Live capability gates and shared heat capacitors beside [`CACHES`].
    static TILE_GATES: RefCell<GateMap> = RefCell::new(HashMap::new());
    /// Per-cell transactional staging journals for buffered transmitter capability inserts.
    static JOURNALS: RefCell<JournalMap> = RefCell::new(HashMap::new());
}

fn install_gate(level: LevelRef, pos: [i32; 3], gate: Arc<TileGate>) {
    TILE_GATES.with_borrow_mut(|gates| {
        if let Some(old) = gates.insert((level, pos), gate) {
            old.state.lock().expect("tile gate poisoned").alive = false;
        }
    });
}

fn gate_at(level: LevelRef, pos: [i32; 3]) -> Option<Arc<TileGate>> {
    TILE_GATES.with_borrow(|gates| gates.get(&(level, pos)).cloned())
}

fn set_gate_resident(level: LevelRef, pos: [i32; 3], entity: BlockEntityRef) {
    if let Some(gate) = gate_at(level, pos) {
        gate.state.lock().expect("tile gate poisoned").resident = Some(entity);
    }
}

fn sync_gate(level: LevelRef, pos: [i32; 3], modes: [Mode; SIDES], redstone_activated: bool) {
    if let Some(gate) = gate_at(level, pos) {
        let mut guard = gate.state.lock().expect("tile gate poisoned");
        guard.modes = modes;
        guard.redstone_activated = redstone_activated;
    }
}

fn drop_gate(level: LevelRef, pos: [i32; 3]) {
    TILE_GATES.with_borrow_mut(|gates| {
        if let Some(old) = gates.remove(&(level, pos)) {
            old.state.lock().expect("tile gate poisoned").alive = false;
        }
    });
    JOURNALS.with_borrow_mut(|journals| {
        journals.retain(|&(lvl, at, _), _| !(lvl == level && at == pos));
    });
}

fn buffer_journal(
    level: LevelRef,
    pos: [i32; 3],
    entity: BlockEntityRef,
    kind: Kind,
) -> Arc<BufferJournal> {
    JOURNALS.with_borrow_mut(|journals| {
        Arc::clone(journals.entry((level, pos, entity)).or_insert_with(|| {
            Arc::new(BufferJournal {
                level,
                pos,
                entity,
                kind,
                staged: Mutex::new(StagedBuffer::default()),
            })
        }))
    })
}

/// Sums uncommitted staged inserts across every cell belonging to the same network as `pos`
/// (or just `pos` while orphaned) so two inserts in one transaction share the network's room.
fn staged_for_network(level: LevelRef, pos: [i32; 3], members: &[[i32; 3]]) -> (i64, Option<Res>) {
    JOURNALS.with_borrow(|journals| {
        let mut total = 0i64;
        let mut res: Option<Res> = None;
        for (&(lvl, at, _), journal) in journals.iter() {
            if lvl != level {
                continue;
            }
            let in_group = if members.is_empty() {
                at == pos
            } else {
                members.contains(&at)
            };
            if !in_group {
                continue;
            }
            let guard = journal.staged.lock().expect("buffer journal poisoned");
            if guard.delta > 0 {
                total = mekanism_api::math::add_clamped_i64(total, guard.delta);
                if res.is_none() {
                    res = guard.res.clone();
                }
            }
        }
        (total, res)
    })
}

/// Takes a tile's cache out of the thread-local table, for a pass that has to hold it across a call.
fn take_cache(level: LevelRef, pos: [i32; 3]) -> Option<FamilyCache> {
    CACHES.with_borrow_mut(|caches| caches.remove(&(level, pos)))
}

/// Puts a tile's cache back.
fn put_cache(level: LevelRef, pos: [i32; 3], cache: FamilyCache) {
    CACHES.with_borrow_mut(|caches| {
        caches.insert((level, pos), cache);
    });
}

/// Drops a tile's cache (`onWorldSeparate`'s "the caches are stale").
fn drop_cache(level: LevelRef, pos: [i32; 3]) {
    CACHES.with_borrow_mut(|caches| {
        caches.remove(&(level, pos));
    });
}

/// How many of `level`'s transmitters keep a cache in [`CACHES`], for a test and a diagnostic.
pub fn cached_tiles(level: LevelRef) -> usize {
    CACHES.with_borrow(|caches| caches.keys().filter(|(at, _)| *at == level).count())
}

/// What one network's client copy is told when its picture moved: the transfer event
/// `EnergyNetwork.onUpdate`, `FluidNetwork.onUpdate` and `ChemicalNetwork.onUpdate` post when
/// `needsUpdate` is set, which `Mekanism.onEnergyTransferred`/`onChemicalTransferred`/
/// `onLiquidTransferred` turn into `PacketNetworkScale` and, for a pipe or a tube, the contents
/// payload (`Mekanism.java:395-410`).
///
/// Mekanism sends it in `DynamicBufferedNetwork.onUpdate`, before that tick's emit
/// (`EnergyNetwork.java:139-146`). The port takes the flag after the network tick, because the
/// registry's tick is one call ([`LevelNetworks::tick`]); the scale and the resource are the ones
/// that tick computed, so the payload is the same and only its order against the emit differs.
#[derive(Clone, Debug, PartialEq)]
pub struct NetSync {
    /// The network's identity (`DynamicNetwork.getUUID`, the packet's `networkID`), which is the
    /// registry's slot id in the port.
    pub id: NetId,
    /// Its family, which decides the contents payload (`TransmissionType`).
    pub kind: Kind,
    /// Its fill scale (`currentScale`, `PacketNetworkScale.scale`).
    pub scale: f32,
    /// The resource it last carried (`getLastType`: the event's `transferType`/`fluidType`), as a
    /// chemical's or a fluid's registry id. `None` for a cable, and for a pipe or a tube that never
    /// carried anything.
    pub resource: Option<String>,
    /// `DynamicBufferedNetwork.getPacketRange()`: the x and z bounds of its transmitters, without
    /// the height.
    pub range: [i32; 4],
}

/// One transporter tile's stacks that moved: the payload `LogisticalTransporterBase.onUpdateServer`
/// sends when `deletes` or `needsSync` is non-empty (`PacketTransporterBatch`, `:170-184`).
#[derive(Debug)]
pub struct TransportedSync<'a> {
    /// The transmitter's block position, the payload's `pos`.
    pub pos: [i32; 3],
    /// The ids that left the tile's list (`deletes`).
    pub deletes: &'a [i32],
    /// The stacks that changed, by id (`needsSync`), after
    /// [`TransporterStack::update_for_pos`] as `PacketTransporterBatch.create` does. The payload
    /// layer converts each with [`TransporterStack::to_wire`].
    pub updates: &'a [(i32, TransporterStack)],
}

/// The one server-side sender for what the graph and its transporters tell clients: the port of the
/// `TransferEvent` listeners in the core mod class (`Mekanism.java:395-410`) and of
/// `LogisticalTransporterBase.onUpdateServer`'s own `sendToAllTracking`.
///
/// The payloads are package C5's (`mekanism-network/src/to_client/transmitter.rs`), which this crate
/// cannot reach: the crate that owns both installs one implementation once per process
/// ([`install_sync`]).
pub trait TransmitterSync: Send + Sync {
    /// `Mekanism.onEnergyTransferred`/`onChemicalTransferred`/`onLiquidTransferred`: send
    /// `PacketNetworkScale` and, for a chemical or a fluid network, its contents payload to the
    /// players inside [`NetSync::range`].
    fn network(&self, host: &mut dyn ServerHost, level: LevelRef, sync: &NetSync);

    /// `PacketUtils.sendToAllTracking(PacketTransporterBatch.create(pos, deletes, needsSync),
    /// getTransmitterTile())`: send this tile's batch to the players tracking its chunk.
    fn transported(&self, host: &mut dyn ServerHost, level: LevelRef, sync: &TransportedSync<'_>);
}

static SYNC: std::sync::OnceLock<&'static dyn TransmitterSync> = std::sync::OnceLock::new();

/// Installs the process's sender for network and transporter syncs, answering whether this call
/// installed it. The first call wins, as a second registration of the same payloads would.
pub fn install_sync(sync: &'static dyn TransmitterSync) -> bool {
    SYNC.set(sync).is_ok()
}

/// The installed sender, if the crate that owns the payloads installed one.
fn sync_sink() -> Option<&'static dyn TransmitterSync> {
    SYNC.get().copied()
}

/// One level's transmitters: package E5's registry, the tile states beside it and the counters that
/// make the network tick happen once a level tick.
pub struct LevelNets {
    level: LevelRef,
    /// The graph.
    pub nets: LevelNetworks,
    /// Every loaded transmitter's own state, by position.
    tiles: HashMap<[i32; 3], Tile>,
    /// The level's tick counter, stamped by [`tick_level`].
    tick: u64,
    /// The tick the networks last ran on.
    ticked: u64,
}

impl LevelNets {
    /// An empty level with no transmitters.
    pub fn new(level: LevelRef) -> Self {
        Self {
            level,
            nets: LevelNetworks::new(level),
            tiles: HashMap::new(),
            tick: 0,
            ticked: 0,
        }
    }

    /// The level.
    pub const fn level(&self) -> LevelRef {
        self.level
    }

    /// How many transmitter tiles are loaded.
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    /// A tile's state, if one is loaded there.
    pub fn state(&self, pos: [i32; 3]) -> Option<&TransmitterState> {
        self.tiles.get(&pos).map(|tile| &tile.state)
    }

    /// The tile at `pos`, with its position, for the logistical transporter's
    /// [`Transporter`](crate::logistical) answers.
    pub(crate) fn tile(&self, pos: [i32; 3]) -> Option<&Tile> {
        self.tiles.get(&pos)
    }

    /// A tile's state, mutably.
    pub fn state_mut(&mut self, pos: [i32; 3]) -> Option<&mut TransmitterState> {
        self.tiles.get_mut(&pos).map(|tile| &mut tile.state)
    }

    /// `TileEntityTransmitter.onWorldJoin` → `registerOrphanTransmitter`: a transmitter is loaded or
    /// placed. Its tile joins the registry as an orphan whose first tick runs a full connection pass,
    /// and its saved modes and share are read into the cell.
    pub fn join(
        &mut self,
        pos: [i32; 3],
        state: TransmitterState,
        share: Option<(i64, Option<Res>)>,
    ) {
        let spec = state.cell_spec();
        self.nets.add(pos, spec, self.tick);
        self.nets.set_modes(pos, state.modes);
        if let Some((amount, res)) = share {
            self.nets.set_share(pos, amount, res);
        }
        let kind = state.kind;
        let family_kind = state.family();
        let heat_cap = if family_kind == Kind::Heat {
            let stats = state.stats().conductor.expect("conductor tier stats");
            match ConductorHeat::new(
                self.level,
                pos,
                stats.heat_capacity,
                stats.inverse_conduction,
                stats.inverse_conduction_insulation,
                None,
            ) {
                Ok(conductor) => {
                    let cap = Arc::clone(conductor.capacitor());
                    self.nets
                        .with_cell_mut(pos, |cell| cell.set_conductor(Box::new(conductor)));
                    Some(cap)
                }
                Err(error) => {
                    log::error!("invalid conductor heat constants at {pos:?}: {error}");
                    None
                }
            }
        } else {
            None
        };
        let gate = Arc::new(TileGate {
            state: Mutex::new(TileGateState {
                resident: None,
                kind: family_kind,
                modes: state.modes,
                redstone_activated: state.is_redstone_activated(),
                alive: true,
            }),
            heat: heat_cap,
        });
        install_gate(self.level, pos, gate);
        self.tiles.insert(
            pos,
            Tile {
                state,
                pos,
                resident: None,
                neighbor_revision: 0,
                redstone_dirty: false,
                saved_heat: None,
            },
        );
        put_cache(
            self.level,
            pos,
            FamilyCache::for_kind(kind, self.level, pos),
        );
    }

    /// Record the generation supplied by the load hook alongside its graph cell.
    pub(crate) fn join_resident(
        &mut self,
        entity: BlockEntityRef,
        pos: [i32; 3],
        state: TransmitterState,
        share: Option<(i64, Option<Res>)>,
    ) {
        if let Some(tile) = self.tiles.get(&pos) {
            if tile.resident == Some(entity) {
                return;
            }
            self.leave(pos);
        }
        self.join(pos, state, share);
        self.tiles.get_mut(&pos).expect("just joined").resident = Some(entity);
        set_gate_resident(self.level, pos, entity);
    }

    /// Sets a loaded thermodynamic conductor's stored heat (`ThermodynamicConductor.read`, `:101-104`).
    pub fn set_heat(&mut self, pos: [i32; 3], heat: f64) -> bool {
        if !heat.is_finite() || heat < 0.0 {
            return false;
        }
        let Some(gate) = gate_at(self.level, pos) else {
            return false;
        };
        let Some(cap) = gate.heat.as_ref() else {
            return false;
        };
        if cap.set_heat(heat, None).is_ok() {
            if let Some(tile) = self.tiles.get_mut(&pos) {
                tile.saved_heat = Some(heat);
            }
            true
        } else {
            false
        }
    }

    /// Reads a loaded thermodynamic conductor's current stored heat (`VariableHeatCapacitor.getHeat`).
    pub fn heat(&self, host: &mut dyn ServerHost, pos: [i32; 3]) -> Option<f64> {
        let gate = gate_at(self.level, pos)?;
        Some(gate.heat.as_ref()?.heat(host))
    }

    /// Reads a loaded thermodynamic conductor's current temperature (`ThermodynamicConductor.getTemperature`).
    pub fn temperature(&self, host: &mut dyn ServerHost, pos: [i32; 3]) -> Option<f64> {
        let gate = gate_at(self.level, pos)?;
        Some(gate.heat.as_ref()?.temperature(host))
    }

    /// The conductor's last recorded `f64` heat for host-free chunk saves (`block_entity_save_additional`).
    pub fn saved_heat(&self, pos: [i32; 3]) -> Option<f64> {
        self.tiles.get(&pos)?.saved_heat
    }

    /// `TileEntityTransmitter.onWorldSeparate` → `invalidateTransmitter`: the tile leaves the
    /// registry, handing back what it held so the caller can disperse it. Its capability cache goes
    /// with it, so a `BlockCapabilityCache` for a transmitter that is no longer there is not left
    /// holding a neighbour's handler.
    pub fn leave(&mut self, pos: [i32; 3]) -> Option<Removed> {
        let net = self.nets.cell(pos).map(|cell| cell.net());
        self.tiles.remove(&pos);
        drop_cache(self.level, pos);
        drop_gate(self.level, pos);
        if let Some(net) = net {
            crate::logistical::forget_tile(self.level, pos, net);
        }
        self.nets.remove(pos)
    }

    /// Recheck all sides on a committed neighbour notification, including one that left
    /// the signal unchanged. The capability polls require the tick's server host.
    pub(crate) fn neighbor_changed(&mut self, pos: [i32; 3], revision: u64, powered: bool) {
        if let Some(tile) = self.tiles.get_mut(&pos)
            && tile.neighbor_revision != revision
        {
            let was_active = tile.state.is_redstone_activated();
            tile.neighbor_revision = revision;
            tile.state.set_powered(powered);
            let now_active = tile.state.is_redstone_activated();
            if was_active != now_active {
                tile.redstone_dirty = true;
            }
            sync_gate(self.level, pos, tile.state.modes, now_active);
            self.nets.with_cell_mut(pos, |cell| cell.set_force_update());
        }
    }

    /// `refreshConnections`: a full pass over the six sides, publishing both bitsets.
    pub fn refresh_connections(&mut self, host: &mut dyn ServerHost, pos: [i32; 3]) {
        let before = self
            .nets
            .cell(pos)
            .map(|cell| (cell.net(), cell.links(), cell.acceptors()));
        if let Some((links, acceptors)) = self.pass(host, pos) {
            self.nets.set_links(pos, links);
            self.nets.set_acceptors(pos, acceptors);
            self.note_connections(pos, before);
        }
    }

    /// Tells the logistical transporter's path cache that a connection changed: Java's
    /// `NetworkAcceptorCache.acceptorChanged` → `InventoryNetwork.commit` →
    /// `PathfinderCache.onChanged`. A cached path across a transporter that gained or lost a
    /// connection is not a path the network still offers.
    fn note_connections(&self, pos: [i32; 3], before: Option<(NetId, u8, u8)>) {
        let Some(state) = self.state(pos) else {
            return;
        };
        if !crate::transporter::is_transporter(state.kind) {
            return;
        }
        let Some(cell) = self.nets.cell(pos) else {
            return;
        };
        let changed = match before {
            Some((net, links, acceptors)) => {
                net != cell.net() || links != cell.links() || acceptors != cell.acceptors()
            }
            None => true,
        };
        if changed {
            crate::logistical::network_changed(self.level, [cell.net()]);
        }
    }

    /// `refreshConnections(side)`: one side, answering whether a new transmitter link appeared (which
    /// is what makes a cross-chunk pipe reconnect, `recheckConnection`).
    pub fn refresh_side(&mut self, host: &mut dyn ServerHost, pos: [i32; 3], side: usize) -> bool {
        let Some((link, acceptor)) = self.side_answers(host, pos, side) else {
            return false;
        };
        let had_link = self
            .nets
            .cell(pos)
            .is_some_and(|cell| cell.links() & side_bit(side) != 0);
        let before = self
            .nets
            .cell(pos)
            .map(|cell| (cell.net(), cell.links(), cell.acceptors()));
        let (links, acceptors) = match self.nets.cell(pos) {
            Some(cell) => (
                set_bit(cell.links(), link, side),
                set_bit(cell.acceptors(), acceptor, side),
            ),
            None => return false,
        };
        self.nets.set_links(pos, links);
        self.nets.set_acceptors(pos, acceptors);
        self.note_connections(pos, before);
        link && !had_link
    }

    /// The two answers for one side: does it reach a transmitter of the family, and an acceptor.
    fn side_answers(
        &mut self,
        host: &mut dyn ServerHost,
        pos: [i32; 3],
        side: usize,
    ) -> Option<(bool, bool)> {
        let buffer = self.current_resource(pos);
        let state = self.tiles.get(&pos)?.state.clone();
        let rules = state.rules(buffer);
        if !rules.can_connect(side) {
            return Some((false, false));
        }
        let neighbour = self.neighbour(host, pos, side);
        let link = match &neighbour {
            Neighbour::Transmitter(other) => rules.accepts_transmitter(side, other),
            _ => false,
        };
        let acceptor =
            (!link || rules.family() == Kind::Heat) && rules.accepts_acceptor(side, &neighbour);
        Some((link, acceptor))
    }

    /// A whole pass: both bitsets, without touching the registry.
    fn pass(&mut self, host: &mut dyn ServerHost, pos: [i32; 3]) -> Option<(u8, u8)> {
        let buffer = self.current_resource(pos);
        let state = self.tiles.get(&pos)?.state.clone();
        let rules = state.rules(buffer);
        if rules.is_redstone_activated() {
            return Some((0, 0));
        }
        let mut links = 0u8;
        let mut acceptors = 0u8;
        for side in 0..SIDES {
            if !rules.can_connect(side) {
                // `canConnectMutual` gates both bitsets: a NONE side, a redstone-disabled block or
                // a shut diversion side reaches nothing.
                continue;
            }
            match self.neighbour(host, pos, side) {
                Neighbour::Nothing => {}
                Neighbour::Transmitter(other) => {
                    let linked = rules.accepts_transmitter(side, &other);
                    if linked {
                        links |= side_bit(side);
                    }
                    if (!linked || rules.family() == Kind::Heat)
                        && rules.accepts_acceptor(side, &Neighbour::Transmitter(other))
                    {
                        acceptors |= side_bit(side);
                    }
                }
                Neighbour::Other { accepts: true } => acceptors |= side_bit(side),
                Neighbour::Other { accepts: false } => {}
            }
        }
        Some((links, acceptors))
    }

    /// What is on `side` of the transmitter at `pos`, as the connection rules see it.
    fn neighbour(&mut self, host: &mut dyn ServerHost, pos: [i32; 3], side: usize) -> Neighbour {
        let at = neighbour(pos, side);
        let family_of_pos = match self.tiles.get(&pos) {
            Some(tile) => family(tile.state.kind),
            None => return Neighbour::Nothing,
        };
        if let Some(other) = self.tiles.get(&at) {
            let facing_open = other.state.rules(None).can_connect(opposite_side(side));
            let cell = self.nets.cell(at);
            let buffer = self.current_resource(at);
            let has_network = cell.is_some_and(|cell| !cell.is_orphan());
            let other_kind = other.state.kind;
            let colour = other.state.colour;
            let mut neighbour =
                Neighbour::transmitter(other_kind, colour, buffer, has_network, facing_open);
            // A transmitter of another family can still be an acceptor, and for heat
            // (`ThermodynamicConductor.java:72-75`) other conductors are intentionally acceptors.
            if (family_of_pos == Kind::Heat || family(other_kind) != family_of_pos)
                && let Neighbour::Transmitter(link) = &mut neighbour
            {
                let accepting = match take_cache(self.level, pos) {
                    Some(mut cache) => {
                        let answer = cache.accepts(host, side);
                        put_cache(self.level, pos, cache);
                        answer
                    }
                    None => false,
                };
                link.accepts = accepting;
            }
            return neighbour;
        }
        if !self.level.is_loaded(&*host, at) {
            return Neighbour::Nothing;
        }
        let level = self.level;
        let accepts = match take_cache(level, pos) {
            Some(mut cache) => {
                let accepts = cache.accepts(host, side);
                put_cache(level, pos, cache);
                accepts
            }
            None => false,
        };
        Neighbour::other(accepts)
    }

    /// The live resource held by `pos`'s network (or its orphan cell) when non-empty
    /// (`BufferedResourceTransmitter.getBufferWithFallback().resource()`).
    fn current_resource(&self, pos: [i32; 3]) -> Option<Res> {
        let cell = self.nets.cell(pos)?;
        if !cell.kind().is_resource() {
            return None;
        }
        if let Some(net) = self.nets.net(cell.net()) {
            if net.amount() <= 0 {
                return None;
            }
            for &id in net.cells() {
                if let Some(res) = self.nets.cell_by_id(id).and_then(|c| c.res()) {
                    return Some(res.clone());
                }
            }
            return net.last_type().cloned();
        }
        cell.res().cloned()
    }

    /// `BufferedTransmitter.pullFromAcceptors`: on each visible `PULL` side, take up to the
    /// tier's rate (capped by the network's free room) in one transaction per side, stopping when
    /// the buffer is full (`UniversalCable.java:60-90`, `BufferedResourceTransmitter.java:183-218`).
    pub fn pull(&mut self, host: &mut dyn ServerHost, pos: [i32; 3]) -> bool {
        let Some((kind, modes, links, acceptors)) = self.tiles.get(&pos).and_then(|tile| {
            if tile.state.is_redstone_activated() || !tile.state.has_pull_side() {
                return None;
            }
            let kind = tile.state.family();
            if !kind.is_buffered() {
                return None;
            }
            let cell = self.nets.cell(pos)?;
            Some((kind, tile.state.modes, cell.links(), cell.acceptors()))
        }) else {
            return false;
        };
        let pull_rate = self.nets.cell(pos).map_or(0, |cell| {
            if cell.pull_rate() > 0 {
                cell.pull_rate()
            } else {
                i64::MAX
            }
        });
        if self.nets.free_room(pos, None) <= 0 {
            return false;
        }
        let mut any_pulled = false;
        for (side, &mode) in modes.iter().enumerate() {
            // `isConnectionType(side, ConnectionType.PULL)` (`UniversalCable.java:67`,
            // `BufferedResourceTransmitter.java:196`): a transmitter-linked side shows NORMAL,
            // and a redstone-disabled or unconnected side shows NONE.
            let visible = self.tiles.get(&pos).map_or(Mode::None, |tile| {
                tile.state.visible_mode(side, links, acceptors)
            });
            if visible != Mode::Pull || mode != Mode::Pull {
                continue;
            }
            let available = pull_rate.min(self.nets.free_room(pos, None)).max(0);
            if available <= 0 {
                break;
            }
            let level = self.level;
            let Some(mut cache) = take_cache(level, pos) else {
                return any_pulled;
            };
            let (pulled, name) = self.pull_side(host, pos, kind, side, available, &mut cache);
            put_cache(level, pos, cache);
            if pulled > 0 {
                any_pulled = true;
                if let Some(name) = name
                    && let Some(tile) = self.tiles.get_mut(&pos)
                {
                    tile.state.set_resource_name(Some(name));
                }
                if self.nets.free_room(pos, None) <= 0 {
                    break;
                }
            }
        }
        any_pulled
    }

    fn pull_side(
        &mut self,
        host: &mut dyn ServerHost,
        pos: [i32; 3],
        kind: Kind,
        side: usize,
        available: i64,
        cache: &mut FamilyCache,
    ) -> (i64, Option<String>) {
        match (kind, cache) {
            (Kind::Energy, FamilyCache::Energy(cache)) => {
                let Some(handler) = cache.connected(host, side) else {
                    return (0, None);
                };
                (
                    self.nets.pull_energy(pos, host, &**handler, available),
                    None,
                )
            }
            (Kind::Fluid, FamilyCache::Fluid(cache)) => {
                let current = self.current_resource(pos);
                let Some(handler) = cache.connected(host, side) else {
                    return (0, None);
                };
                let resource = match current {
                    Some(Res::Fluid(resource)) => resource,
                    _ => match mekanism_util::resource::get_type_to_extract(
                        host,
                        None,
                        &**handler,
                        |_, _| true,
                        None,
                    ) {
                        Ok(Some(resource)) => resource,
                        Ok(None) | Err(_) => return (0, None),
                    },
                };
                let identity = Res::Fluid(resource.clone());
                let moved = self
                    .nets
                    .pull_resource(pos, host, &**handler, &resource, &identity, available);
                (moved, identity.registry_id(&*host))
            }
            (Kind::Chemical, FamilyCache::Chemical(cache)) => {
                let current = self.current_resource(pos);
                let Some(handler) = cache.connected(host, side) else {
                    return (0, None);
                };
                let resource = match current {
                    Some(Res::Chemical(resource)) => resource,
                    _ => match mekanism_util::resource::get_type_to_extract(
                        host,
                        None,
                        &**handler,
                        |_, _| true,
                        None,
                    ) {
                        Ok(Some(resource)) => resource,
                        Ok(None) | Err(_) => return (0, None),
                    },
                };
                let identity = Res::Chemical(resource.clone());
                let moved = self
                    .nets
                    .pull_resource(pos, host, &**handler, &resource, &identity, available);
                (moved, identity.registry_id(&*host))
            }
            _ => (0, None),
        }
    }

    /// Refreshes the facing side of every loaded neighbouring transmitter (`Transmitter.java:612-628`).
    fn refresh_adjacent_transmitters(&mut self, host: &mut dyn ServerHost, pos: [i32; 3]) {
        for side in 0..SIDES {
            let adj = neighbour(pos, side);
            if self.tiles.contains_key(&adj) {
                self.refresh_side(host, adj, opposite_side(side));
            }
        }
    }

    /// One server tick of one transmitter tile: its own pass (the pull) and then, once a level tick,
    /// the level's networks. Answers whether the tile wrote state that dirties the chunk
    /// (`markForSave`).
    pub fn tick_tile(&mut self, host: &mut dyn ServerHost, pos: [i32; 3]) -> bool {
        // `TileEntityTransmitter.onUpdateServer`: a joined tile runs one full connection pass before
        // anything else, so a placed or reloaded transmitter connects on this tick.
        let force = self
            .nets
            .cell(pos)
            .is_some_and(|cell| cell.flags().contains(CellFlags::FORCE_UPDATE));
        if force {
            if let Some(was_due) = self
                .nets
                .with_cell_mut(pos, |cell| cell.take_force_update())
            {
                let _ = was_due;
            }
            let mut invalidate = false;
            if let Some(tile) = self.tiles.get_mut(&pos) {
                if tile.state.redstone_powered.is_none() {
                    let was_active = tile.state.is_redstone_activated();
                    tile.state
                        .set_powered(self.level.has_neighbor_signal(host, pos));
                    if was_active != tile.state.is_redstone_activated() {
                        invalidate = true;
                    }
                    sync_gate(
                        self.level,
                        pos,
                        tile.state.modes,
                        tile.state.is_redstone_activated(),
                    );
                }
                if tile.redstone_dirty {
                    tile.redstone_dirty = false;
                    invalidate = true;
                }
            }
            if invalidate {
                self.level.invalidate_capabilities(host, pos);
            }
            self.refresh_connections(host, pos);
            self.refresh_adjacent_transmitters(host, pos);
        }
        let pulled = self.pull(host, pos);
        // `TileEntityLogisticalTransporterBase.onUpdateServer`: the transmitter's own tick first
        // (connections and pull above), then the transporter's (`getTransmitter().onUpdateServer`).
        let mut written = pulled;
        if self
            .state(pos)
            .is_some_and(|state| crate::transporter::is_transporter(state.kind))
        {
            written |= crate::logistical::server_tick(self, host, pos);
        }
        if written
            && self
                .state(pos)
                .is_some_and(|state| crate::transporter::is_transporter(state.kind))
        {
            self.report_stacks(host, pos);
        }
        if self.ticked != self.tick {
            self.ticked = self.tick;
            self.nets.tick(host);
            self.record_heat_snapshots(host);
            self.report_networks(host);
        }
        written
    }

    /// Snapshots each loaded conductor's exact `f64` heat after a heat-network tick so host-free
    /// chunk saves (`block_entity_save_additional`) write full precision.
    fn record_heat_snapshots(&mut self, host: &mut dyn ServerHost) {
        let level = self.level;
        for (&pos, tile) in self.tiles.iter_mut() {
            if tile.state.family() == Kind::Heat
                && let Some(gate) = gate_at(level, pos)
                && let Some(cap) = gate.heat.as_ref()
            {
                tile.saved_heat = Some(cap.heat(host));
            }
        }
    }

    /// Tells the payload layer what the level's networks just changed about their client copies
    /// (`EnergyNetwork.onUpdate` and the two resource networks: one payload per network whose
    /// `needsUpdate` the tick set).
    ///
    /// The flag is consumed whether or not a sender is installed: it is Java's one-shot
    /// `needsUpdate`, and keeping it would replay the payload on a later tick.
    fn report_networks(&mut self, host: &mut dyn ServerHost) {
        let mut due = Vec::new();
        self.nets.take_updates(&mut due);
        let Some(sink) = sync_sink() else {
            return;
        };
        let level = self.level;
        for id in due {
            let Some(net) = self.nets.net(id) else {
                continue;
            };
            let resource = net.last_type().and_then(|res| res.registry_id(&*host));
            let Some(range) = self.packet_range(id) else {
                continue;
            };
            let sync = NetSync {
                id,
                kind: net.kind(),
                scale: net.scale(),
                resource,
                range,
            };
            sink.network(host, level, &sync);
        }
    }

    /// `DynamicBufferedNetwork.getPacketRange()`: the x and z bounds of the network's transmitters.
    fn packet_range(&self, id: NetId) -> Option<[i32; 4]> {
        let net = self.nets.net(id)?;
        let mut range: Option<[i32; 4]> = None;
        for &cell in net.cells() {
            let pos = self.nets.cell_by_id(cell)?.pos();
            range = Some(match range {
                None => [pos[0], pos[2], pos[0], pos[2]],
                Some([x0, z0, x1, z1]) => [
                    x0.min(pos[0]),
                    z0.min(pos[2]),
                    x1.max(pos[0]),
                    z1.max(pos[2]),
                ],
            });
        }
        range
    }

    /// Tells the payload layer which stacks of the transporter at `pos` moved.
    ///
    /// `PacketTransporterBatch.create` records each stack's neighbours for this position before it
    /// sends (`TransporterStack.updateForPos`), which the port does here once for the whole batch.
    fn report_stacks(&mut self, host: &mut dyn ServerHost, pos: [i32; 3]) {
        let (deletes, mut updates) = crate::logistical::take_sync(self.level, pos);
        if deletes.is_empty() && updates.is_empty() {
            return;
        }
        let Some(sink) = sync_sink() else {
            return;
        };
        let packed = mod_api::BlockPos::new(pos[0], pos[1], pos[2]).pack();
        for (_, stack) in updates.iter_mut() {
            stack.update_for_pos(packed);
        }
        let sync = TransportedSync {
            pos,
            deletes: &deletes,
            updates: &updates,
        };
        sink.transported(host, self.level, &sync);
    }

    /// `Transmitter.setConnectionTypeRaw` followed by `onModeChange`: change one side's mode,
    /// invalidate capabilities so neighbours' `BlockCapabilityCache`s re-query, and re-run the
    /// connection pass symmetrically (`TileEntityUniversalCable.java:100-110`,
    /// `TileEntityResourceTransmitter.java:79-89`, `TileEntityThermodynamicConductor.java:61-71`).
    pub fn set_mode(&mut self, host: &mut dyn ServerHost, pos: [i32; 3], side: usize, mode: Mode) {
        let Some(tile) = self.tiles.get_mut(&pos) else {
            return;
        };
        if !tile.state.set_mode(side, mode) {
            return;
        }
        let modes = tile.state.modes;
        let redstone_activated = tile.state.is_redstone_activated();
        sync_gate(self.level, pos, modes, redstone_activated);
        self.nets.set_modes(pos, modes);
        self.level.invalidate_capabilities(host, pos);
        self.refresh_connections(host, pos);
        let adj = neighbour(pos, side);
        if self.tiles.contains_key(&adj) {
            self.refresh_side(host, adj, opposite_side(side));
        }
    }

    /// Toggles redstone sensitivity (`Transmitter.redstoneReactive`), invalidating capabilities
    /// and re-checking connections when activation state changes
    /// (`TileEntityUniversalCable.java:113-125`, `TileEntityResourceTransmitter.java:92-104`,
    /// `TileEntityThermodynamicConductor.java:74-86`).
    pub fn set_redstone_reactive(
        &mut self,
        host: &mut dyn ServerHost,
        pos: [i32; 3],
        reactive: bool,
    ) {
        let Some(tile) = self.tiles.get_mut(&pos) else {
            return;
        };
        if tile.state.redstone_reactive == reactive {
            return;
        }
        if tile.state.redstone_powered.is_none() {
            tile.state
                .set_powered(self.level.has_neighbor_signal(host, pos));
        }
        let was_active = tile.state.is_redstone_activated();
        tile.state.redstone_reactive = reactive;
        let now_active = tile.state.is_redstone_activated();
        let modes = tile.state.modes;
        sync_gate(self.level, pos, modes, now_active);
        if was_active != now_active {
            self.level.invalidate_capabilities(host, pos);
        }
        self.refresh_connections(host, pos);
        self.refresh_adjacent_transmitters(host, pos);
    }

    /// `LogisticalTransporter.onConfigure`'s colour half: set a transporter's colour and drop the
    /// network's cached paths, because a cached path is only valid for the colour it was found for
    /// (`PathfinderCache.onChanged`). Java does not re-run the connection pass here, and neither
    /// does the port: the next pass sees the new colour.
    pub fn set_colour(&mut self, pos: [i32; 3], colour: Option<EnumColor>) {
        let Some(state) = self.tiles.get_mut(&pos) else {
            return;
        };
        if state.state.colour == colour {
            return;
        }
        state.state.colour = colour;
        if let Some(net) = self.nets.cell(pos).map(|cell| cell.net()) {
            crate::logistical::network_changed(self.level, [net]);
        }
    }

    /// Forces the next connection pass (`Transmitter.setForceUpdate`).
    pub fn force_update(&mut self, pos: [i32; 3]) {
        self.nets.with_cell_mut(pos, |cell| cell.set_force_update());
    }

    /// A save: the tile's state and the registry's bitsets and share for `pos`.
    pub fn save(&self, pos: [i32; 3]) -> Option<(TransmitterState, crate::wire::TransmitterSave)> {
        let tile = self.tiles.get(&pos)?;
        let cell = self.nets.cell(pos)?;
        let save = crate::wire::TransmitterSave {
            connections: cell.links(),
            acceptors: cell.acceptors(),
            share: cell.amount(),
            resource: cell.res().cloned(),
            resource_name: tile.state.resource_name().map(str::to_owned),
            network: (!cell.is_orphan()).then_some(cell.net()),
            scale: self.nets.net(cell.net()).map_or(0.0, |net| net.scale()),
        };
        Some((tile.state.clone(), save))
    }

    /// Puts a saved share back into the tile's cell (a load, or an alloy upgrade's swap).
    pub fn restore_share(&mut self, pos: [i32; 3], amount: i64, res: Option<Res>) {
        self.nets.set_share(pos, amount, res);
    }

    /// Forgets every capability cache of `pos` (`onWorldSeparate`'s "may still be loaded but the
    /// caches are stale").
    pub fn reset_caches(&mut self, pos: [i32; 3]) {
        let level = self.level;
        if let Some(mut cache) = take_cache(level, pos) {
            cache.reset();
            put_cache(level, pos, cache);
        }
    }
}

/// Sets or clears `side` in a bitset (`Transmitter.setConnectionBit`).
fn set_bit(bits: u8, on: bool, side: usize) -> u8 {
    if on {
        bits | side_bit(side)
    } else {
        bits & !side_bit(side)
    }
}

/// The level's transmitter registry, one entry per open level.
///
/// It is reached only through [`with_level_networks`], which keeps it on the level's own thread: the
/// graph (`LevelNetworks`) holds capability handlers, which are not `Send`.
#[derive(Default)]
pub struct Networks {
    levels: HashMap<LevelRef, LevelNets>,
}

impl Networks {
    /// The entry for `level`, created empty on first use.
    pub fn level(&mut self, level: LevelRef) -> &mut LevelNets {
        self.levels
            .entry(level)
            .or_insert_with(|| LevelNets::new(level))
    }

    /// The entry for `level` if a transmitter was ever loaded there.
    pub fn level_if(&mut self, level: LevelRef) -> Option<&mut LevelNets> {
        self.levels.get_mut(&level)
    }

    /// Drops every transmitter of `level` (`level_unload`): the registry, and the capability caches
    /// the tiles kept beside it, which are keyed by the level too and would otherwise outlive it.
    pub fn forget(&mut self, level: LevelRef) {
        if let Some(entry) = self.levels.remove(&level) {
            for pos in entry.tiles.keys() {
                drop_cache(level, *pos);
                drop_gate(level, *pos);
            }
        }
        crate::logistical::forget_level(level);
    }

    /// How many levels hold transmitters.
    pub fn level_count(&self) -> usize {
        self.levels.len()
    }
}

thread_local! {
    /// The registry itself is **not** `Send`: package E5's [`LevelNetworks`] keeps an acceptor index
    /// of `BlockCapabilityCache<dyn ResourceHandler<…>>`, and those handler traits are not `Send`.
    /// So the whole graph lives on the thread that owns the level, like the caches beside it, and
    /// every entry point here is called from a hook running there. See `docs/gaps/port-e6.md`.
    static NETWORKS: RefCell<Networks> = RefCell::new(Networks::default());
}

/// Runs `f` on the entry for `level`, creating it if needed.
pub fn with_level_networks<R>(level: LevelRef, f: impl FnOnce(&mut LevelNets) -> R) -> Option<R> {
    NETWORKS.with_borrow_mut(|networks| Some(f(networks.level(level))))
}

/// Eviction callbacks carry the old handle and position. A replacement may have joined
/// already, so only release the graph cell and caches owned by that generation.
pub(crate) fn retire_resident(entity: BlockEntityRef, pos: [i32; 3]) {
    NETWORKS.with_borrow_mut(|networks| {
        for nets in networks.levels.values_mut() {
            if nets
                .tile(pos)
                .is_some_and(|tile| tile.resident == Some(entity))
            {
                nets.leave(pos);
                break;
            }
        }
    });
}

/// "A level tick happened on `level`": stamps the level's counter so the next transmitter tick runs
/// the networks exactly once (`LevelTickEvent.Post`).
pub fn tick_level(level: LevelRef) {
    NETWORKS.with_borrow_mut(|networks| {
        if let Some(entry) = networks.level_if(level) {
            entry.tick = entry.tick.wrapping_add(1);
        }
    });
}

/// Drops a level's registries when it unloads.
pub fn forget_level(level: LevelRef) {
    NETWORKS.with_borrow_mut(|networks| networks.forget(level));
}

/// The state a block path starts a tile from, for a hook that only knows its block.
pub fn state_for_path(path: &str) -> Option<TransmitterState> {
    let (kind, tier): (TransmitterType, BaseTier) = crate::kind::parse_path(path)?;
    Some(TransmitterState::new(kind, tier))
}

/// An uncoloured transmitter neighbour, for a caller that has only a kind.
pub fn plain_neighbour(kind: TransmitterType) -> TransmitterNeighbour {
    TransmitterNeighbour::empty(kind)
}

/// The cell spec of a block: its family's tier numbers at `tier`.
pub fn cell_spec(kind: TransmitterType, tier: BaseTier) -> CellSpec {
    crate::tier::spec_for(family(kind), tier).cell_spec()
}

/// A transmitter's colour, for package E10's tint source.
pub fn colour_of(state: &TransmitterState) -> Option<EnumColor> {
    state.colour
}

// ---- capability endpoints (`TileEntityUniversalCable`, `TileEntityResourceTransmitter`,
// `TileEntityThermodynamicConductor`) ----------------------------------------------------

/// Offers the energy capability for a live universal cable if `side` is not `NONE` and redstone
/// does not disable it (`TileEntityUniversalCable.java:31-53`).
pub(crate) fn offer_energy(
    level: LevelRef,
    pos: [i32; 3],
    entity: BlockEntityRef,
    side: Option<Direction>,
    offer: &mut BlockCapabilityOffer<'_, dyn EnergyHandler>,
) {
    if gate_at(level, pos).is_some_and(|gate| gate.allows(entity, Kind::Energy, side)) {
        offer.offer(|| {
            Box::new(TransmitterEnergyHandler {
                level,
                pos,
                entity,
                side,
            })
        });
    }
}

/// Offers the fluid capability for a live mechanical pipe if `side` is not `NONE` and redstone
/// does not disable it (`TileEntityResourceTransmitter.java:38-59`, `TileEntityMechanicalPipe.java:21`).
pub(crate) fn offer_fluid(
    level: LevelRef,
    pos: [i32; 3],
    entity: BlockEntityRef,
    side: Option<Direction>,
    offer: &mut BlockCapabilityOffer<'_, dyn ResourceHandler<FluidResource>>,
) {
    if gate_at(level, pos).is_some_and(|gate| gate.allows(entity, Kind::Fluid, side)) {
        offer.offer(|| {
            Box::new(TransmitterFluidHandler {
                level,
                pos,
                entity,
                side,
            })
        });
    }
}

/// Offers the chemical capability for a live pressurized tube if `side` is not `NONE` and redstone
/// does not disable it (`TileEntityResourceTransmitter.java:38-59`, `TileEntityPressurizedTube.java:25`).
pub(crate) fn offer_chemical(
    level: LevelRef,
    pos: [i32; 3],
    entity: BlockEntityRef,
    side: Option<Direction>,
    offer: &mut BlockCapabilityOffer<'_, dyn ResourceHandler<ChemicalResource>>,
) {
    if gate_at(level, pos).is_some_and(|gate| gate.allows(entity, Kind::Chemical, side)) {
        offer.offer(|| {
            Box::new(TransmitterChemicalHandler {
                level,
                pos,
                entity,
                side,
            })
        });
    }
}

/// Offers the heat capability for a live thermodynamic conductor if `side` is not `NONE` and
/// redstone does not disable it (`TileEntityThermodynamicConductor.java:21-31`).
pub(crate) fn offer_heat(
    level: LevelRef,
    pos: [i32; 3],
    entity: BlockEntityRef,
    side: Option<Direction>,
    offer: &mut BlockCapabilityOffer<'_, dyn HeatHandler>,
) {
    let Some(gate) = gate_at(level, pos) else {
        return;
    };
    if !gate.allows(entity, Kind::Heat, side) {
        return;
    }
    let Some(cap) = gate.heat.as_ref().map(Arc::clone) else {
        return;
    };
    offer.offer(|| {
        Box::new(TransmitterHeatHandler {
            gate,
            cap,
            entity,
            side,
        })
    });
}

#[derive(Clone, Copy)]
struct BufferedEndpoint {
    level: LevelRef,
    pos: [i32; 3],
    entity: BlockEntityRef,
    kind: Kind,
    side: Option<Direction>,
}

struct BufferedView {
    amount: i64,
    capacity: i64,
    resource: Option<Res>,
    can_insert: bool,
}

fn buffered_view(endpoint: BufferedEndpoint) -> Option<BufferedView> {
    let BufferedEndpoint {
        level,
        pos,
        entity,
        kind,
        side,
    } = endpoint;
    if !gate_at(level, pos)?.allows(entity, kind, side) {
        return None;
    }
    let (amount, capacity, resource, can_insert, members) = NETWORKS.with(|networks| {
        let networks = networks.try_borrow().ok()?;
        let nets = networks.levels.get(&level)?;
        let tile = nets.tiles.get(&pos)?;
        if tile.resident != Some(entity)
            || tile.state.family() != kind
            || tile.state.is_redstone_activated()
        {
            return None;
        }
        let cell = nets.nets.cell(pos)?;
        let (amount, capacity, resource, members) = if cell.net() != NONE
            && let Some(net) = nets.nets.net(cell.net())
        {
            let members: Vec<[i32; 3]> = net
                .cells()
                .iter()
                .filter_map(|&id| nets.nets.cell_by_id(id).map(|c| c.pos()))
                .collect();
            (
                net.amount(),
                net.capacity(),
                nets.current_resource(pos),
                members,
            )
        } else {
            (
                cell.amount(),
                cell.capacity(),
                cell.res().cloned(),
                Vec::new(),
            )
        };
        let can_insert =
            side.is_some_and(|dir| tile.state.can_accept_external(dir as usize, cell.links()));
        Some((amount, capacity, resource, can_insert, members))
    })?;
    let (staged_delta, staged_res) = staged_for_network(level, pos, &members);
    let total = mekanism_api::math::add_clamped_i64(amount, staged_delta);
    let live_res = if amount > 0 { resource } else { staged_res };
    Some(BufferedView {
        amount: total,
        capacity,
        resource: live_res,
        can_insert,
    })
}

fn stage_insert(
    host: &mut dyn ServerHost,
    tx: &TransactionContext,
    endpoint: BufferedEndpoint,
    identity: Option<Res>,
    amount: u32,
) -> Result<u32, TransactionError<Overanswered>> {
    if !host.transaction_matches(Some(tx)) {
        return Err(TransactionError::InvalidContext);
    }
    if amount == 0 {
        return Ok(0);
    }
    let Some(view) = buffered_view(endpoint) else {
        return Ok(0);
    };
    if !view.can_insert {
        return Ok(0);
    }
    if endpoint.kind.is_resource() && view.amount > 0 && view.resource != identity {
        return Ok(0);
    }
    let room = (view.capacity - view.amount).max(0);
    let accepted = i64::from(amount).min(room);
    if accepted <= 0 {
        return Ok(0);
    }
    let journal = buffer_journal(endpoint.level, endpoint.pos, endpoint.entity, endpoint.kind);
    journal
        .update_snapshots(host, tx)
        .map_err(|_| TransactionError::InvalidContext)?;
    let mut guard = journal.staged.lock().expect("buffer journal poisoned");
    guard.delta = mekanism_api::math::add_clamped_i64(guard.delta, accepted);
    if guard.res.is_none() {
        guard.res = identity;
    }
    Ok(accepted as u32)
}

struct TransmitterEnergyHandler {
    level: LevelRef,
    pos: [i32; 3],
    entity: BlockEntityRef,
    side: Option<Direction>,
}

impl TransmitterEnergyHandler {
    fn endpoint(&self) -> BufferedEndpoint {
        BufferedEndpoint {
            level: self.level,
            pos: self.pos,
            entity: self.entity,
            kind: Kind::Energy,
            side: self.side,
        }
    }
}

impl EnergyHandler for TransmitterEnergyHandler {
    fn amount(&self, _host: &mut dyn ServerHost) -> u64 {
        buffered_view(self.endpoint()).map_or(0, |view| view.amount.max(0) as u64)
    }

    fn capacity(&self, _host: &mut dyn ServerHost) -> u64 {
        buffered_view(self.endpoint()).map_or(0, |view| view.capacity.max(0) as u64)
    }

    fn insert(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        stage_insert(host, tx, self.endpoint(), None, amount)
    }

    fn extract(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        _amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        // GAP(p63): orphan cables refuse external extraction (`UniversalCable.java:45`), while a
        // formed `EnergyNetwork` permits extraction on `NORMAL`/`PUSH` faces (`EnergyNetwork.java:38`).
        // `LevelNetworks` in `crates/mekanism-transmitters/src/registry.rs` (outside P63's path grant)
        // does not yet expose `extract_energy`; see `docs/gaps/port-p63.md`.
        Ok(0)
    }
}

struct TransmitterFluidHandler {
    level: LevelRef,
    pos: [i32; 3],
    entity: BlockEntityRef,
    side: Option<Direction>,
}

impl TransmitterFluidHandler {
    fn endpoint(&self) -> BufferedEndpoint {
        BufferedEndpoint {
            level: self.level,
            pos: self.pos,
            entity: self.entity,
            kind: Kind::Fluid,
            side: self.side,
        }
    }
}

impl ResourceHandler<FluidResource> for TransmitterFluidHandler {
    fn size(&self, _host: &mut dyn ServerHost) -> usize {
        usize::from(buffered_view(self.endpoint()).is_some())
    }

    fn resource(&self, _host: &mut dyn ServerHost, index: usize) -> Option<FluidResource> {
        if index != 0 {
            return None;
        }
        let view = buffered_view(self.endpoint())?;
        (view.amount > 0)
            .then(|| view.resource.and_then(|res| res.as_fluid().cloned()))
            .flatten()
    }

    fn amount(&self, _host: &mut dyn ServerHost, index: usize) -> u64 {
        if index != 0 {
            return 0;
        }
        buffered_view(self.endpoint()).map_or(0, |view| view.amount.max(0) as u64)
    }

    fn capacity(
        &self,
        _host: &mut dyn ServerHost,
        index: usize,
        _resource: Option<&FluidResource>,
    ) -> u64 {
        if index != 0 {
            return 0;
        }
        buffered_view(self.endpoint()).map_or(0, |view| view.capacity.max(0) as u64)
    }

    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &FluidResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if index != 0 {
            if !host.transaction_matches(Some(tx)) {
                return Err(TransactionError::InvalidContext);
            }
            return Ok(0);
        }
        stage_insert(
            host,
            tx,
            self.endpoint(),
            Some(Res::Fluid(resource.clone())),
            amount,
        )
    }

    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        _index: usize,
        _resource: &FluidResource,
        _amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        // GAP(p63): formed-network external extraction needs `LevelNetworks::extract_resource` in
        // `crates/mekanism-transmitters/src/registry.rs`; see `docs/gaps/port-p63.md`.
        Ok(0)
    }
}

struct TransmitterChemicalHandler {
    level: LevelRef,
    pos: [i32; 3],
    entity: BlockEntityRef,
    side: Option<Direction>,
}

impl TransmitterChemicalHandler {
    fn endpoint(&self) -> BufferedEndpoint {
        BufferedEndpoint {
            level: self.level,
            pos: self.pos,
            entity: self.entity,
            kind: Kind::Chemical,
            side: self.side,
        }
    }
}

impl ResourceHandler<ChemicalResource> for TransmitterChemicalHandler {
    fn size(&self, _host: &mut dyn ServerHost) -> usize {
        usize::from(buffered_view(self.endpoint()).is_some())
    }

    fn resource(&self, _host: &mut dyn ServerHost, index: usize) -> Option<ChemicalResource> {
        if index != 0 {
            return None;
        }
        let view = buffered_view(self.endpoint())?;
        (view.amount > 0)
            .then(|| view.resource.and_then(|res| res.as_chemical().cloned()))
            .flatten()
    }

    fn amount(&self, _host: &mut dyn ServerHost, index: usize) -> u64 {
        if index != 0 {
            return 0;
        }
        buffered_view(self.endpoint()).map_or(0, |view| view.amount.max(0) as u64)
    }

    fn capacity(
        &self,
        _host: &mut dyn ServerHost,
        index: usize,
        _resource: Option<&ChemicalResource>,
    ) -> u64 {
        if index != 0 {
            return 0;
        }
        buffered_view(self.endpoint()).map_or(0, |view| view.capacity.max(0) as u64)
    }

    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ChemicalResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if index != 0 {
            if !host.transaction_matches(Some(tx)) {
                return Err(TransactionError::InvalidContext);
            }
            return Ok(0);
        }
        stage_insert(
            host,
            tx,
            self.endpoint(),
            Some(Res::Chemical(resource.clone())),
            amount,
        )
    }

    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        _index: usize,
        _resource: &ChemicalResource,
        _amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        if !host.transaction_matches(Some(tx)) {
            return Err(TransactionError::InvalidContext);
        }
        // GAP(p63): formed-network external extraction needs `LevelNetworks::extract_resource` in
        // `crates/mekanism-transmitters/src/registry.rs`; see `docs/gaps/port-p63.md`.
        Ok(0)
    }
}

struct TransmitterHeatHandler {
    gate: Arc<TileGate>,
    cap: Arc<VariableHeatCapacitor>,
    entity: BlockEntityRef,
    side: Option<Direction>,
}

impl HeatHandler for TransmitterHeatHandler {
    fn temperature(&self, host: &mut dyn ServerHost) -> f64 {
        if self.gate.allows(self.entity, Kind::Heat, self.side) {
            self.cap.temperature(host)
        } else {
            AMBIENT_TEMP
        }
    }

    fn inverse_conduction(&self, host: &mut dyn ServerHost) -> f64 {
        if self.gate.allows(self.entity, Kind::Heat, self.side) {
            self.cap.inverse_conduction(host)
        } else {
            DEFAULT_INVERSE_CONDUCTION
        }
    }

    fn heat_capacity(&self, host: &mut dyn ServerHost) -> f64 {
        if self.gate.allows(self.entity, Kind::Heat, self.side) {
            self.cap.heat_capacity(host)
        } else {
            DEFAULT_HEAT_CAPACITY
        }
    }

    fn handle_heat(
        &self,
        host: &mut dyn ServerHost,
        transfer: f64,
        tx: &TransactionContext,
    ) -> Result<(), InvalidTransactionContext> {
        if !host.transaction_matches(Some(tx)) {
            return Err(InvalidTransactionContext);
        }
        // `ProxyHeatHandler.java:43`: `side == null` is read-only.
        if self.side.is_none() || !self.gate.allows(self.entity, Kind::Heat, self.side) {
            return Ok(());
        }
        self.cap.handle_heat(host, transfer, tx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::HostTransaction;

    /// The `Direction` ordinal of a side, named for these tests' readability.
    const NORTH: usize = 2;
    const SOUTH: usize = 3;
    const WEST: usize = 4;
    const EAST: usize = 5;

    /// Stamps a level's tick counter, as `tick_level` does for the registry's own entry
    /// (`LevelTickEvent.Post`): a local [`LevelNets`] the tests drive by hand needs the same stamp.
    fn level_tick(nets: &mut LevelNets) {
        nets.tick = nets.tick.wrapping_add(1);
    }

    /// One transporter batch report recorded for a test.
    #[derive(Debug)]
    struct RecordedBatch {
        level: LevelRef,
        pos: [i32; 3],
        deletes: Vec<i32>,
        /// `(id, progress)`.
        updates: Vec<(i32, i32)>,
    }

    /// What the graph told the installed sender, for the tests below.
    #[derive(Default)]
    struct Recorded {
        networks: Vec<(LevelRef, NetSync)>,
        batches: Vec<RecordedBatch>,
    }

    static RECORDED: std::sync::Mutex<Recorded> = std::sync::Mutex::new(Recorded {
        networks: Vec::new(),
        batches: Vec::new(),
    });

    struct Recorder;

    impl TransmitterSync for Recorder {
        fn network(&self, _host: &mut dyn ServerHost, level: LevelRef, sync: &NetSync) {
            RECORDED
                .lock()
                .expect("the recorder")
                .networks
                .push((level, sync.clone()));
        }

        fn transported(
            &self,
            _host: &mut dyn ServerHost,
            level: LevelRef,
            sync: &TransportedSync<'_>,
        ) {
            RECORDED
                .lock()
                .expect("the recorder")
                .batches
                .push(RecordedBatch {
                    level,
                    pos: sync.pos,
                    deletes: sync.deletes.to_vec(),
                    updates: sync
                        .updates
                        .iter()
                        .map(|(id, stack)| (*id, stack.progress))
                        .collect(),
                });
        }
    }

    /// Installs the recorder once and empties it, holding the tests that use it one at a time: the
    /// sender is process-wide and the graph is thread-local, so two tests would read each other's
    /// reports.
    fn recording() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        static INSTALL: std::sync::OnceLock<()> = std::sync::OnceLock::new();
        let guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
        INSTALL.get_or_init(|| {
            assert!(install_sync(&Recorder), "the recorder installs once");
        });
        let mut recorded = RECORDED.lock().expect("the recorder");
        recorded.networks.clear();
        recorded.batches.clear();
        drop(recorded);
        guard
    }

    /// Two transmitters of one family, linked into one network, with nothing in it yet.
    fn linked_pair(
        host: &mut mekanism_test_host::TestHost,
        kind: TransmitterType,
        pos: [i32; 3],
    ) -> LevelNets {
        let level = host.fake.level.level();
        let behind = [pos[0], pos[1], pos[2] + 1];
        host.signals.insert((level, pos), false);
        host.signals.insert((level, behind), false);
        let mut nets = LevelNets::new(level);
        let state = TransmitterState::new(kind, BaseTier::Basic);
        nets.join(pos, state.clone(), None);
        nets.join(behind, state, None);
        // `behind` is not ticked in these tests, so publish its link directly alongside `pos`'s.
        let links = nets.nets.cell(pos).expect("a cell").links();
        nets.nets.set_links(pos, links | side_bit(SOUTH));
        let links = nets.nets.cell(behind).expect("a cell").links();
        nets.nets.set_links(behind, links | side_bit(NORTH));
        nets
    }

    /// `EnergyNetwork.onUpdate` (`EnergyNetwork.java:139-146`): a fill change posts the transfer
    /// event once, with the network's scale and `getPacketRange()`.
    ///
    /// The scale is `ContainerType.ENERGY.divideToLevel(amount / capacity)` (`:89-90`): 1 500 J in
    /// two basic cables is 1 500 / 16 000. The range is the two transmitters' x and z bounds, without
    /// the height.
    #[test]
    fn a_fill_change_tells_the_sender_the_scale_and_the_range_once() {
        let _guard = recording();
        let mut host = mekanism_test_host::TestHost::default();
        let level = host.fake.level.level();
        let pos = [4, 64, 4];
        let mut nets = linked_pair(&mut host, TransmitterType::UniversalCable, pos);
        // The adoption of two transmitters is itself a change (`validTransmittersAdded`), and it
        // jumps the scale to where the empty network is, so it is not the fill change below.
        level_tick(&mut nets);
        nets.tick_tile(&mut host, pos);
        RECORDED.lock().expect("the recorder").networks.clear();
        nets.nets.insert_energy(pos, 1_500);

        // A tick that moves the fill scale speaks; the one after it has nothing to say.
        level_tick(&mut nets);
        nets.tick_tile(&mut host, pos);
        level_tick(&mut nets);
        nets.tick_tile(&mut host, pos);
        let recorded = RECORDED.lock().expect("the recorder");
        assert_eq!(recorded.networks.len(), 1, "one payload for one change");
        let (reported_level, sync) = &recorded.networks[0];
        assert_eq!(*reported_level, level);
        assert_eq!(sync.id, nets.nets.cell(pos).expect("a cell").net());
        assert_eq!(sync.kind, Kind::Energy);
        assert_eq!(sync.scale, 1_500.0 / 16_000.0);
        assert_eq!(sync.resource, None, "a cable carries no resource");
        assert_eq!(sync.range, [4, 4, 4, 5], "x and z bounds, no height");
    }

    /// `ChemicalNetwork.onUpdate` (`ChemicalNetwork.java:38-45`): a tube's contents travel as the
    /// resource's registry id in the same event that carries the scale.
    #[test]
    fn a_tubes_contents_tell_the_sender_the_resource_it_carries() {
        let _guard = recording();
        let mut host = mekanism_test_host::TestHost::default();
        let pos = [8, 64, 8];
        let steam = Res::Chemical(
            mekanism_api::chemical::ChemicalResource::parse("mekanism:steam").expect("steam"),
        );
        let mut nets = linked_pair(&mut host, TransmitterType::PressurizedTube, pos);
        level_tick(&mut nets);
        nets.tick_tile(&mut host, pos);
        RECORDED.lock().expect("the recorder").networks.clear();
        nets.nets.insert_resource(pos, &steam, 1_000);

        level_tick(&mut nets);
        nets.tick_tile(&mut host, pos);
        let recorded = RECORDED.lock().expect("the recorder");
        assert_eq!(recorded.networks.len(), 1);
        let sync = &recorded.networks[0].1;
        assert_eq!(sync.kind, Kind::Chemical);
        assert_eq!(sync.resource.as_deref(), Some("mekanism:steam"));
        assert_eq!(sync.scale, 1_000.0 / 8_000.0, "one basic tube each side");
    }

    /// A transporter's stacks in flight, reported to the sender once, for the ids that changed and
    /// the ids that left (`PacketTransporterBatch`).
    ///
    /// The fixture mirrors `logistical/tests.rs`: this crate's capability caches cannot be polled
    /// against `FakeHost` (it answers no listener), so the promises are published by hand.
    #[test]
    fn a_transporters_batch_reaches_the_sender_with_its_updates_and_deletes() {
        use crate::logistical::{AcceptorHandlers, take_sync};
        use mod_api::prelude::ItemsHost;
        use mod_api::{Capability, Direction, ITEMS, Identifier, ItemStack};

        /// The level's item capability, asked afresh (`logistical/tests.rs`'s `Direct`).
        struct Direct {
            level: LevelRef,
            kept: HashMap<([i32; 3], usize), Capability<dyn ResourceHandler<ItemResource>>>,
        }

        impl AcceptorHandlers for Direct {
            fn connected<'a>(
                &'a mut self,
                host: &mut dyn ServerHost,
                pos: [i32; 3],
                side: usize,
            ) -> Option<&'a dyn ResourceHandler<ItemResource>> {
                let at = mekanism_transmitters::neighbour(pos, side);
                let face = Some(Direction::ALL[side].opposite());
                match self.level.capability(host, &ITEMS, at, face) {
                    Some(handler) => {
                        self.kept.insert((pos, side), handler);
                    }
                    None => {
                        self.kept.remove(&(pos, side));
                        return None;
                    }
                }
                self.kept
                    .get(&(pos, side))
                    .map(|handler| &**handler as &dyn ResourceHandler<ItemResource>)
            }

            fn forget(&mut self, pos: [i32; 3]) {
                self.kept.retain(|(at, _), _| *at != pos);
            }
        }

        let _guard = recording();
        let mut host = mekanism_test_host::TestHost::default();
        let level = host.fake.level.level();
        let id = Identifier::parse("minecraft:stone").expect("a valid id");
        let _ = host.fake.registries.resolve_items([id.clone()]);
        let key = host.item_key(&id).expect("the resolved item");
        let stone = ItemResource::of(&ItemStack::new(key, 1).expect("one item"));
        let source = [0, 64, 0];
        host.fake.level.set_block(source, "minecraft:chest");
        let chest = host.fake.level.block_entity(source);
        chest.with_items(1);
        chest.items.as_mut().expect("one slot").slots[0] = stone.to_stack(64);
        let dest = [3, 64, 0];
        host.fake.level.set_block(dest, "minecraft:chest");
        let chest = host.fake.level.block_entity(dest);
        chest.with_items(1);
        let slots = chest.items.as_mut().expect("one slot");
        slots.limit = 64;
        slots.slots[0] = stone.to_stack(0);

        let puller = [1, 64, 0];
        let next = [2, 64, 0];
        host.signals.insert((level, puller), false);
        host.signals.insert((level, next), false);
        let mut nets = LevelNets::new(level);
        crate::logistical::set_handlers(
            level,
            Box::new(Direct {
                level,
                kept: HashMap::new(),
            }),
            Box::new(Direct {
                level,
                kept: HashMap::new(),
            }),
        );
        let pull = {
            let mut state =
                TransmitterState::new(TransmitterType::LogisticalTransporter, BaseTier::Ultimate);
            state.set_mode(WEST, Mode::Pull);
            state
        };
        nets.join(puller, pull, None);
        nets.join(
            next,
            TransmitterState::new(TransmitterType::LogisticalTransporter, BaseTier::Ultimate),
            None,
        );
        let links = nets.nets.cell(puller).expect("a cell").links();
        nets.nets.set_links(puller, links | side_bit(EAST));
        let links = nets.nets.cell(next).expect("a cell").links();
        nets.nets.set_links(next, links | side_bit(WEST));
        // The destination chest is the last transmitter's east acceptor.
        let acceptors = nets.nets.cell(next).expect("a cell").acceptors();
        nets.nets.set_acceptors(next, acceptors | side_bit(EAST));
        nets.nets.tick(&mut host);

        // `tryPull` takes the whole 64 into the first transporter's transit, which is this tick's
        // `needsSync`: one update, no delete.
        nets.tick_tile(&mut host, puller);
        {
            let recorded = RECORDED.lock().expect("the recorder");
            assert_eq!(recorded.batches.len(), 1, "one batch for the pull");
            let batch = &recorded.batches[0];
            assert_eq!(batch.level, level);
            assert_eq!(batch.pos, puller);
            assert!(batch.deletes.is_empty(), "nothing left yet");
            assert_eq!(batch.updates.len(), 1, "the stack that started moving");
            assert_eq!(batch.updates[0].1, 0, "a fresh stack starts at no progress");
        }
        let (deletes, updates) = take_sync(level, puller);
        assert!(
            deletes.is_empty() && updates.is_empty(),
            "the report drained the queue"
        );

        // The stack advances 50 a tick and enters the next transmitter: the puller keeps no stack,
        // so its next batch deletes the id it sent on.
        for _ in 0..3 {
            nets.tick_tile(&mut host, puller);
            nets.tick_tile(&mut host, next);
        }
        let recorded = RECORDED.lock().expect("the recorder");
        assert!(
            recorded
                .batches
                .iter()
                .any(|batch| batch.pos == puller && batch.deletes.contains(&0)),
            "the id that left the puller is deleted for its clients: {:?}",
            recorded.batches
        );
        assert!(
            recorded
                .batches
                .iter()
                .any(|batch| batch.pos == next && batch.updates.iter().any(|(id, _)| *id == 0)),
            "the next transmitter adds the stack under its own id"
        );
    }

    /// `TileEntityTransmitter.setRemoved`/`onChunkUnloaded` retire the generation that left, and a
    /// replacement at the same position syncs its own picture: the departing generation's queued
    /// batch and its network registration do not decide what the replacement's clients see.
    #[test]
    fn a_replacement_generation_syncs_its_own_picture() {
        use mod_api::prelude::BlockEntitiesHost;

        let _guard = recording();
        let mut host = mekanism_test_host::TestHost::default();
        let level = host.fake.level.level();
        let pos = [12, 64, 12];
        host.signals.insert((level, pos), false);
        let join = |host: &mut mekanism_test_host::TestHost, amount| {
            host.fake.level.block_entity(pos);
            let entity = host.block_entity(level, pos).expect("the tile");
            with_level_networks(level, |nets| {
                nets.join_resident(
                    entity,
                    pos,
                    TransmitterState::new(TransmitterType::UniversalCable, BaseTier::Basic),
                    Some((amount, None)),
                );
            });
            entity
        };
        let first = join(&mut host, 1_500);
        tick_level(level);
        with_level_networks(level, |nets| nets.tick_tile(&mut host, pos));
        RECORDED.lock().expect("the recorder").networks.clear();

        // The old generation goes while its replacement takes its place.
        host.fake.level.remove_block_entity(pos);
        let second = join(&mut host, 600);
        assert_ne!(first, second);
        retire_resident(first, pos);
        tick_level(level);
        with_level_networks(level, |nets| nets.tick_tile(&mut host, pos));

        let recorded = RECORDED.lock().expect("the recorder");
        assert_eq!(recorded.networks.len(), 1, "the replacement's own tick");
        let sync = &recorded.networks[0].1;
        assert_eq!(sync.scale, 600.0 / 8_000.0, "the replacement's share");
        // `with_level_networks` answers the level entry, which the join created; the cell inside it
        // is the replacement's own.
        let current =
            with_level_networks(level, |nets| nets.tile(pos).and_then(|tile| tile.resident))
                .flatten();
        assert_eq!(current, Some(second));
        let net_at_pos =
            with_level_networks(level, |nets| nets.nets.cell(pos).map(|cell| cell.net())).flatten();
        assert_eq!(
            net_at_pos,
            Some(sync.id),
            "the report names the replacement's own network"
        );
        let amount =
            with_level_networks(level, |nets| nets.nets.cell(pos).map(|cell| cell.amount()))
                .flatten();
        assert_eq!(
            amount,
            Some(600),
            "the departing generation took its share with it"
        );
    }

    #[test]
    fn a_joined_transmitter_is_an_orphan_with_its_saved_share() {
        // `onWorldJoin` registers the transmitter as an orphan; its saved share rides along.
        let host = mod_api::testing::FakeHost::new();
        let level = host.level.level();
        let mut nets = LevelNets::new(level);
        let mut state = TransmitterState::new(TransmitterType::UniversalCable, BaseTier::Basic);
        state.modes[0] = Mode::Pull;
        nets.join([1, 64, 1], state, Some((1_500, None)));
        assert_eq!(nets.tile_count(), 1);
        assert_eq!(nets.nets.cell_count(), 1);
        let cell = nets.nets.cell([1, 64, 1]).expect("the cell");
        assert!(cell.is_orphan(), "a join starts as an orphan");
        assert_eq!(cell.amount(), 1_500);
        assert_eq!(cell.mode(0), Mode::Pull);
    }

    #[test]
    fn a_lone_transmitter_takes_its_share_with_it() {
        // `Transmitter.remove` is empty (`Transmitter.java:663-664`): a transmitter that is not in
        // a network has only its own buffer, which dies with it. Dispersion only happens when the
        // *last transmitter of a network* goes (`DynamicNetwork.onLastTransmitterRemoved`), and a
        // lone, orphaned cell never formed one.
        let host = mod_api::testing::FakeHost::new();
        let level = host.level.level();
        let mut nets = LevelNets::new(level);
        nets.join(
            [2, 64, 2],
            TransmitterState::new(TransmitterType::UniversalCable, BaseTier::Basic),
            Some((8_000, None)),
        );
        assert_eq!(
            nets.nets.cell([2, 64, 2]).map(|cell| cell.amount()),
            Some(8_000),
            "the share is the cell's own buffer"
        );
        let removed = nets.leave([2, 64, 2]).expect("a removal");
        assert_eq!(removed.amount, 0, "an orphan disperses nothing");
        assert_eq!(nets.tile_count(), 0);
        assert_eq!(nets.nets.cell_count(), 0);
        assert!(nets.leave([2, 64, 2]).is_none(), "leaving twice is nothing");
    }

    #[test]
    fn the_level_counter_makes_the_network_tick_once_a_level_tick() {
        let host = mod_api::testing::FakeHost::new();
        let level = host.level.level();
        let mut nets = LevelNets::new(level);
        assert_eq!(
            nets.ticked, nets.tick,
            "nothing is due before the first stamp"
        );
        nets.tick += 1;
        assert_ne!(nets.ticked, nets.tick);
        nets.ticked = nets.tick;
        assert_eq!(nets.ticked, nets.tick, "the tick is taken");
    }

    #[test]
    fn a_save_reads_the_registrys_bitsets_and_share() {
        let host = mod_api::testing::FakeHost::new();
        let level = host.level.level();
        let mut nets = LevelNets::new(level);
        nets.join(
            [3, 64, 3],
            TransmitterState::new(TransmitterType::MechanicalPipe, BaseTier::Advanced),
            Some((250, None)),
        );
        let (state, save) = nets.save([3, 64, 3]).expect("a save");
        assert_eq!(state.kind, TransmitterType::MechanicalPipe);
        assert_eq!(save.share, 250);
        assert_eq!(save.connections, 0);
        assert_eq!(save.acceptors, 0);
        assert!(save.network.is_none(), "an orphan has no network id");
    }

    #[test]
    fn a_path_names_the_state_a_tile_starts_from() {
        let state = state_for_path("ultimate_pressurized_tube").expect("a kind");
        assert_eq!(state.kind, TransmitterType::PressurizedTube);
        assert_eq!(state.tier, BaseTier::Ultimate);
        assert_eq!(state.cell_spec().capacity, 1_024_000);
        assert!(state_for_path("stone").is_none());
    }

    #[test]
    fn the_bit_helper_is_set_connection_bit() {
        assert_eq!(set_bit(0, true, 3), 0b1000);
        assert_eq!(set_bit(0b1000, false, 3), 0);
    }

    /// A transmitter's capability cache lives beside the registry (`CACHES`), so it has to go when
    /// the tile does: Java's `setRemoved` → `onWorldSeparate` → `invalidateTransmitter`
    /// (`TileEntityTransmitter.java:165-171,194-209`), which is `LevelNets::leave` here.
    #[test]
    fn a_removed_transmitter_takes_its_capability_cache_with_it() {
        let host = mod_api::testing::FakeHost::new();
        let level = host.level.level();
        let mut nets = LevelNets::new(level);
        nets.join(
            [4, 64, 4],
            TransmitterState::new(TransmitterType::UniversalCable, BaseTier::Basic),
            None,
        );
        nets.join(
            [5, 64, 4],
            TransmitterState::new(TransmitterType::MechanicalPipe, BaseTier::Basic),
            None,
        );
        assert_eq!(cached_tiles(level), 2, "each joined tile keeps a cache");

        nets.leave([4, 64, 4]);
        assert_eq!(cached_tiles(level), 1, "the removed tile's cache is gone");
        assert_eq!(nets.tile_count(), 1, "the other tile stays");
    }

    #[test]
    fn a_departing_generation_cannot_evict_its_replacement() {
        use mod_api::prelude::BlockEntitiesHost;

        // TileEntityTransmitter.java:155-171,194-209 separates this transmitter instance.
        let mut host = mod_api::testing::FakeHost::new();
        let level = host.level.level();
        let pos = [7, 64, 7];
        let join = |host: &mut mod_api::testing::FakeHost, amount| {
            host.level.block_entity(pos);
            let entity = host.block_entity(level, pos).unwrap();
            with_level_networks(level, |nets| {
                nets.join_resident(
                    entity,
                    pos,
                    TransmitterState::new(TransmitterType::UniversalCable, BaseTier::Basic),
                    Some((amount, None)),
                );
            });
            entity
        };
        let original = join(&mut host, 1500);
        host.level.remove_block_entity(pos);
        let fresh = join(&mut host, 600);
        assert_ne!(original, fresh);
        retire_resident(original, pos);
        assert_eq!(cached_tiles(level), 1);
        with_level_networks(level, |nets| {
            assert_eq!(nets.tile(pos).unwrap().resident, Some(fresh));
            assert_eq!(nets.nets.cell(pos).unwrap().amount(), 600);
        });
        retire_resident(fresh, pos);
        assert_eq!(cached_tiles(level), 0);
        with_level_networks(level, |nets| {
            assert!(nets.tile(pos).is_none());
            assert!(nets.nets.cell(pos).is_none());
        });
    }

    #[test]
    fn a_neighbor_change_rechecks_all_connections_before_transfer() {
        // Transmitter.java:518-548,644-647 rechecks redstone and connections on a notification.
        let mut host = mekanism_test_host::TestHost::default();
        let level = host.fake.level.level();
        let pos = [8, 64, 8];
        host.signals.insert((level, pos), false);
        let mut nets = LevelNets::new(level);
        let mut cable = TransmitterState::new(TransmitterType::UniversalCable, BaseTier::Basic);
        nets.join([9, 64, 8], cable.clone(), None);
        cable.redstone_reactive = true;
        cable.set_modes([Mode::None; 6]);
        cable.set_mode(5, Mode::Normal);
        nets.join(pos, cable, None);
        nets.tick_tile(&mut host, pos);
        assert_eq!(nets.nets.cell(pos).unwrap().links(), 1 << 5);
        nets.neighbor_changed(pos, 1, true);
        nets.tick_tile(&mut host, pos);
        assert_eq!(nets.nets.cell(pos).unwrap().links(), 0);
        nets.neighbor_changed(pos, 2, false);
        nets.tick_tile(&mut host, pos);
        assert_eq!(nets.nets.cell(pos).unwrap().links(), 1 << 5);
    }

    /// A level that unloads drops the registry *and* the caches keyed by it, which would otherwise
    /// outlive the level handle they name (`NetworkRegistry.onServerStop`'s per-dimension drop).
    #[test]
    fn an_unloaded_level_drops_its_transmitters_caches() {
        let host = mod_api::testing::FakeHost::new();
        let level = host.level.level();
        let other = mod_api::testing::FakeLevel::new("minecraft:the_nether").level();
        for at in [level, other] {
            let _ = with_level_networks(at, |nets| {
                nets.join(
                    [6, 64, 6],
                    TransmitterState::new(TransmitterType::ThermodynamicConductor, BaseTier::Basic),
                    None,
                );
            });
        }
        assert_eq!(cached_tiles(level), 1);
        assert_eq!(cached_tiles(other), 1);

        forget_level(level);
        assert_eq!(cached_tiles(level), 0, "the unloaded level's cache is gone");
        assert_eq!(cached_tiles(other), 1, "another level keeps its own");
    }

    // ---- P63 end-to-end media IO, capability cache, transaction, and heat tests ----------

    /// Transactional multi-slot resource tank used as an external fluid/chemical acceptor/source
    /// in the P63 tests (implements `SnapshotJournal` so aborted probes roll back cleanly).
    #[derive(Clone)]
    struct TestResourceSlot<R> {
        res: Option<R>,
        amount: u64,
        capacity: u64,
        extractable: bool,
    }

    struct TestResourceTank<R: Clone + PartialEq + 'static> {
        slots: Mutex<Vec<TestResourceSlot<R>>>,
    }

    impl<R: Clone + PartialEq + 'static> TestResourceTank<R> {
        fn single(res: Option<R>, amount: u64, capacity: u64) -> Arc<Self> {
            Arc::new(Self {
                slots: Mutex::new(vec![TestResourceSlot {
                    res,
                    amount,
                    capacity,
                    extractable: true,
                }]),
            })
        }

        fn with_slots(slots: Vec<TestResourceSlot<R>>) -> Arc<Self> {
            Arc::new(Self {
                slots: Mutex::new(slots),
            })
        }

        fn amount_at(&self, index: usize) -> u64 {
            self.slots.lock().unwrap()[index].amount
        }

        fn resource_at(&self, index: usize) -> Option<R> {
            let guard = self.slots.lock().unwrap();
            (guard[index].amount > 0)
                .then(|| guard[index].res.clone())
                .flatten()
        }
    }

    impl<R: Clone + PartialEq + 'static> SnapshotJournal for TestResourceTank<R> {
        type Snapshot = Vec<TestResourceSlot<R>>;

        fn create_snapshot(&self) -> Self::Snapshot {
            self.slots.lock().unwrap().clone()
        }

        fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
            *self.slots.lock().unwrap() = snapshot;
        }
    }

    struct TankCap<R: Clone + PartialEq + 'static>(Arc<TestResourceTank<R>>);

    impl<R: Clone + PartialEq + 'static> ResourceHandler<R> for TankCap<R> {
        fn size(&self, _host: &mut dyn ServerHost) -> usize {
            self.0.slots.lock().unwrap().len()
        }

        fn resource(&self, _host: &mut dyn ServerHost, index: usize) -> Option<R> {
            let guard = self.0.slots.lock().unwrap();
            let slot = guard.get(index)?;
            (slot.amount > 0).then(|| slot.res.clone()).flatten()
        }

        fn amount(&self, _host: &mut dyn ServerHost, index: usize) -> u64 {
            self.0
                .slots
                .lock()
                .unwrap()
                .get(index)
                .map_or(0, |slot| slot.amount)
        }

        fn capacity(&self, _host: &mut dyn ServerHost, index: usize, _resource: Option<&R>) -> u64 {
            self.0
                .slots
                .lock()
                .unwrap()
                .get(index)
                .map_or(0, |slot| slot.capacity)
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
            if amount == 0 {
                return Ok(0);
            }
            self.0
                .update_snapshots(host, tx)
                .map_err(|_| TransactionError::InvalidContext)?;
            let mut guard = self.0.slots.lock().unwrap();
            let Some(slot) = guard.get_mut(index) else {
                return Ok(0);
            };
            if slot.amount > 0 && slot.res.as_ref() != Some(resource) {
                return Ok(0);
            }
            let room = slot.capacity.saturating_sub(slot.amount);
            let moved = u64::from(amount).min(room);
            if moved > 0 {
                slot.amount += moved;
                slot.res = Some(resource.clone());
            }
            Ok(moved as u32)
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
            if amount == 0 {
                return Ok(0);
            }
            self.0
                .update_snapshots(host, tx)
                .map_err(|_| TransactionError::InvalidContext)?;
            let mut guard = self.0.slots.lock().unwrap();
            let Some(slot) = guard.get_mut(index) else {
                return Ok(0);
            };
            if !slot.extractable || slot.amount == 0 || slot.res.as_ref() != Some(resource) {
                return Ok(0);
            }
            let moved = u64::from(amount).min(slot.amount);
            slot.amount -= moved;
            if slot.amount == 0 {
                slot.res = None;
            }
            Ok(moved as u32)
        }
    }

    /// Transactional external heat sink block entity for heat-neighbour tests.
    struct TestHeatSink {
        heat_capacity: f64,
        inverse_conduction: f64,
        heat: Mutex<f64>,
    }

    impl TestHeatSink {
        fn new(heat_capacity: f64, inverse_conduction: f64, initial_temp: f64) -> Arc<Self> {
            Arc::new(Self {
                heat_capacity,
                inverse_conduction,
                heat: Mutex::new(heat_capacity * initial_temp),
            })
        }

        fn heat(&self) -> f64 {
            *self.heat.lock().unwrap()
        }

        fn temperature(&self) -> f64 {
            self.heat() / self.heat_capacity
        }
    }

    impl SnapshotJournal for TestHeatSink {
        type Snapshot = f64;

        fn create_snapshot(&self) -> Self::Snapshot {
            *self.heat.lock().unwrap()
        }

        fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
            *self.heat.lock().unwrap() = snapshot;
        }
    }

    struct HeatSinkCap(Arc<TestHeatSink>);

    impl HeatHandler for HeatSinkCap {
        fn temperature(&self, _host: &mut dyn ServerHost) -> f64 {
            self.0.temperature()
        }

        fn inverse_conduction(&self, _host: &mut dyn ServerHost) -> f64 {
            self.0.inverse_conduction
        }

        fn heat_capacity(&self, _host: &mut dyn ServerHost) -> f64 {
            self.0.heat_capacity
        }

        fn handle_heat(
            &self,
            host: &mut dyn ServerHost,
            transfer: f64,
            tx: &TransactionContext,
        ) -> Result<(), InvalidTransactionContext> {
            if !host.transaction_matches(Some(tx)) {
                return Err(InvalidTransactionContext);
            }
            self.0.update_snapshots(host, tx)?;
            let mut guard = self.0.heat.lock().unwrap();
            *guard = (*guard + transfer).max(0.0);
            Ok(())
        }
    }

    const FLUID_TANK_ID: &str = "mekanism:test_fluid_tank";
    const CHEMICAL_TANK_ID: &str = "mekanism:test_chemical_tank";
    const HEAT_SINK_ID: &str = "mekanism:test_heat_sink";

    type ResourceTankMap<R> = Arc<Mutex<HashMap<[i32; 3], Arc<TestResourceTank<R>>>>>;

    #[derive(Clone, Default)]
    struct TestWorldCaps {
        fluids: ResourceTankMap<FluidResource>,
        chemicals: ResourceTankMap<ChemicalResource>,
        heat: Arc<Mutex<HashMap<[i32; 3], Arc<TestHeatSink>>>>,
    }

    struct P63Fixture {
        caps: TestWorldCaps,
    }

    #[mod_api::__subscriptions]
    impl mod_api::Hooks for P63Fixture {
        fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
            for tile in crate::tile::all_types() {
                assert!(crate::tile::register(r, tile).is_some());
            }
            let fluid_key = r
                .block_entity_type(FLUID_TANK_ID)
                .blocks(&[FLUID_TANK_ID])
                .build();
            let fluids = Arc::clone(&self.caps.fluids);
            r.block_entity_capability_before_game(
                keys::FLUID_KEY,
                &fluid_key,
                move |_level, at, _state, _entity, offer| {
                    if let Some(tank) = fluids.lock().unwrap().get(&at.pos).cloned() {
                        offer.offer(move || Box::new(TankCap(tank)));
                    }
                },
            );
            let chem_key = r
                .block_entity_type(CHEMICAL_TANK_ID)
                .blocks(&[CHEMICAL_TANK_ID])
                .build();
            let chemicals = Arc::clone(&self.caps.chemicals);
            r.block_entity_capability_before_game(
                keys::CHEMICAL_KEY,
                &chem_key,
                move |_level, at, _state, _entity, offer| {
                    if let Some(tank) = chemicals.lock().unwrap().get(&at.pos).cloned() {
                        offer.offer(move || Box::new(TankCap(tank)));
                    }
                },
            );
            let heat_key = r
                .block_entity_type(HEAT_SINK_ID)
                .blocks(&[HEAT_SINK_ID])
                .build();
            let heat = Arc::clone(&self.caps.heat);
            r.block_entity_capability_before_game(
                keys::HEAT_KEY,
                &heat_key,
                move |_level, at, _state, _entity, offer| {
                    if let Some(sink) = heat.lock().unwrap().get(&at.pos).cloned() {
                        offer.offer(move || Box::new(HeatSinkCap(sink)));
                    }
                },
            );
        }
    }

    fn with_p63_world(f: impl FnOnce(&mut mekanism_test_host::TestHost, LevelRef, &TestWorldCaps)) {
        let caps = TestWorldCaps::default();
        let make_entries = {
            let caps = caps.clone();
            move || {
                vec![mod_api::ModEntry::new(
                    "mekanism",
                    Box::new(P63Fixture { caps: caps.clone() }),
                )]
            }
        };
        let mut all_ids: Vec<String> = crate::tile::all_types()
            .into_iter()
            .map(|tile| tile.type_id())
            .collect();
        all_ids.push(FLUID_TANK_ID.to_owned());
        all_ids.push(CHEMICAL_TANK_ID.to_owned());
        all_ids.push(HEAT_SINK_ID.to_owned());
        all_ids.push("minecraft:stone".to_owned());
        let id_refs: Vec<&str> = all_ids.iter().map(String::as_str).collect();

        mod_api::testing::with_mods(make_entries().into(), || {
            mod_api::__private::part_tests::install_parts_fixture(&make_entries())
                .expect("install parts fixture");
            mod_api::__private::resolve_block_entity_types(id_refs.iter().copied(), |_| Some(()))
                .expect("resolve block entity types");
            mekanism_test_host::resolve_block_parts(&id_refs, &[]);
            let mut host = mekanism_test_host::TestHost::default();
            let _ = host
                .fake
                .registries
                .resolve_fluids(["minecraft:water", "minecraft:lava"]);
            let level = host.fake.level.level();
            forget_level(level);
            f(&mut host, level, &caps);
            forget_level(level);
        });
    }

    fn place_transmitter(
        host: &mut mekanism_test_host::TestHost,
        level: LevelRef,
        pos: [i32; 3],
        kind: TransmitterType,
        tier: BaseTier,
    ) -> BlockEntityRef {
        use mod_api::prelude::BlockEntitiesHost;
        let id = crate::block::id(kind, tier);
        host.fake.level.set_block(pos, &id);
        host.fake.level.block_entity(pos).of_type(&id);
        host.signals.insert((level, pos), false);
        let entity = host.block_entity(level, pos).expect("resident transmitter");
        let state = TransmitterState::new(kind, tier);
        with_level_networks(level, |nets| {
            nets.join_resident(entity, pos, state, None);
        });
        entity
    }

    /// `UniversalCable.java:60-90` + `EnergyNetwork.java:102-148` + `TileEntityUniversalCable.java:31-125`:
    /// - Caller transaction abort leaves cable at 0 with no P57 sync; commit persists 10 and flags P57.
    /// - Start at 10 with recipient room 4 -> emits 4, persists 6, reports scale 10 / 8_000 (`CableTier.BASIC`).
    /// - Distinguishes `NORMAL`, `PULL` (pulls without back-emitting), `PUSH` (rejects insert), `NONE`
    ///   (hides capability and invalidates generation cache), `side == None` (read-only), redstone disable,
    ///   and split/join while preserving totals.
    #[test]
    fn energy_cable_io_modes_redstone_cache_invalidation_split_join_and_p57_sync() {
        let _guard = recording();
        with_p63_world(|host, level, _caps| {
            let src_pos = [0, 64, 0];
            let c1_pos = [1, 64, 0];
            let c2_pos = [2, 64, 0];
            let dst_pos = [3, 64, 0];

            host.fake.level.set_block(dst_pos, "minecraft:stone");
            host.fake.level.block_entity(dst_pos).energy =
                Some(mod_api::testing::FakeBattery::new(0, 4));
            let _c1 = place_transmitter(
                host,
                level,
                c1_pos,
                TransmitterType::UniversalCable,
                BaseTier::Basic,
            );
            let _c2 = place_transmitter(
                host,
                level,
                c2_pos,
                TransmitterType::UniversalCable,
                BaseTier::Basic,
            );

            // Form the 2-cable network (capacity = 2 * 8_000 = 16_000, `CableTier.BASIC`).
            tick_level(level);
            with_level_networks(level, |nets| {
                nets.tick_tile(host, c1_pos);
                nets.tick_tile(host, c2_pos);
            });
            RECORDED.lock().unwrap().networks.clear();

            // Read-only `side == None` refuses inserts (`ProxyHandler.java:17,20`).
            let ro_cap = level
                .capability(host, keys::ENERGY_KEY, c1_pos, None)
                .expect("read-only energy cap");
            assert_eq!(ro_cap.capacity(host), 16_000);
            let ro_inserted = host
                .transaction(|host, tx| Ok::<u32, ()>(ro_cap.insert(host, tx, 10).unwrap()))
                .unwrap();
            assert_eq!(ro_inserted, 0);

            // Caller transaction abort must roll back completely and emit zero P57 syncs.
            let west_cap = level
                .capability(host, keys::ENERGY_KEY, c1_pos, Some(Direction::West))
                .expect("west energy cap");
            let aborted = host.transaction(|host, tx| {
                assert_eq!(west_cap.insert(host, tx, 10).unwrap(), 10);
                assert_eq!(west_cap.amount(host), 10, "visible inside open tx");
                Err::<(), ()>(())
            });
            assert!(aborted.is_err());
            assert_eq!(west_cap.amount(host), 0, "rolled back after abort");
            with_level_networks(level, |nets| {
                assert_eq!(nets.nets.net_at(c1_pos).unwrap().amount(), 0);
                assert!(!nets.nets.net_at(c1_pos).unwrap().dirty().needs_update);
            });

            // Committed insert of 10 J lands in P57's single graph; next tick emits 4 to `dst_pos`
            // (room 4) and persists 6 J.
            host.transaction(|host, tx| {
                assert_eq!(west_cap.insert(host, tx, 10).unwrap(), 10);
                Ok::<(), ()>(())
            })
            .unwrap();
            with_level_networks(level, |nets| {
                assert_eq!(nets.nets.net_at(c1_pos).unwrap().amount(), 10);
                assert!(nets.nets.net_at(c1_pos).unwrap().dirty().needs_update);
            });

            tick_level(level);
            with_level_networks(level, |nets| {
                nets.tick_tile(host, c1_pos);
                nets.tick_tile(host, c2_pos);
            });
            assert_eq!(
                host.fake
                    .level
                    .block_entity(dst_pos)
                    .energy
                    .as_ref()
                    .unwrap()
                    .amount,
                4,
                "recipient room 4 filled"
            );
            with_level_networks(level, |nets| {
                assert_eq!(nets.nets.net_at(c1_pos).unwrap().amount(), 6, "persist 6");
                assert_eq!(nets.save(c1_pos).unwrap().1.share, 6);
            });
            {
                let recorded = RECORDED.lock().unwrap();
                assert_eq!(recorded.networks.len(), 1, "post-commit change reached P57");
                assert_eq!(recorded.networks[0].1.kind, Kind::Energy);
                assert_eq!(recorded.networks[0].1.scale, 10.0 / 16_000.0);
                assert_eq!(recorded.networks[0].1.range, [1, 0, 2, 0]);
            }

            // `PUSH` rejects external insert; `NONE` removes capability and invalidates generation cache.
            let mut probe_cache = mod_api::BlockCapabilityCache::new(
                keys::ENERGY_KEY,
                level,
                c1_pos,
                Some(Direction::West),
            );
            assert!(probe_cache.get(host).is_some());
            with_level_networks(level, |nets| {
                nets.set_mode(host, c1_pos, WEST, Mode::Push);
            });
            let push_cap = probe_cache
                .get(host)
                .expect("PUSH still exposes capability");
            let push_inserted = host
                .transaction(|host, tx| Ok::<u32, ()>(push_cap.insert(host, tx, 5).unwrap()))
                .unwrap();
            assert_eq!(push_inserted, 0, "PUSH face refuses external insert");

            with_level_networks(level, |nets| {
                nets.set_mode(host, c1_pos, WEST, Mode::None);
            });
            assert!(
                probe_cache.get(host).is_none(),
                "NONE invalidates capability generation so cache drops handler"
            );

            // `PULL` pulls from `src_pos` without back-emitting into `src_pos`.
            host.fake.level.set_block(src_pos, "minecraft:stone");
            host.fake.level.block_entity(src_pos).energy =
                Some(mod_api::testing::FakeBattery::new(20, 100));
            with_level_networks(level, |nets| {
                nets.set_mode(host, c1_pos, WEST, Mode::Pull);
            });
            tick_level(level);
            with_level_networks(level, |nets| {
                nets.tick_tile(host, c1_pos);
            });
            assert_eq!(
                host.fake
                    .level
                    .block_entity(src_pos)
                    .energy
                    .as_ref()
                    .unwrap()
                    .amount,
                0,
                "PULL took all 20 J and did not emit back into source"
            );
            with_level_networks(level, |nets| {
                assert_eq!(nets.nets.net_at(c1_pos).unwrap().amount(), 26);
            });

            // Disabled redstone hides capabilities on all sides and blocks pulling.
            host.fake
                .level
                .block_entity(src_pos)
                .energy
                .as_mut()
                .unwrap()
                .amount = 15;
            host.signals.insert((level, c1_pos), true);
            with_level_networks(level, |nets| {
                nets.set_redstone_reactive(host, c1_pos, true);
                nets.neighbor_changed(c1_pos, 1, true);
            });
            tick_level(level);
            with_level_networks(level, |nets| {
                nets.tick_tile(host, c1_pos);
            });
            assert!(
                probe_cache.get(host).is_none(),
                "redstone-disabled cable exposes no capability"
            );
            assert_eq!(
                host.fake
                    .level
                    .block_entity(src_pos)
                    .energy
                    .as_ref()
                    .unwrap()
                    .amount,
                15,
                "redstone-disabled cable pulls nothing"
            );
            // Re-enabling redstone rejoins the split networks while preserving the 26 J total.
            host.signals.insert((level, c1_pos), false);
            with_level_networks(level, |nets| {
                nets.neighbor_changed(c1_pos, 2, false);
            });
            tick_level(level);
            with_level_networks(level, |nets| {
                nets.tick_tile(host, c1_pos);
                nets.tick_tile(host, c2_pos);
                assert_eq!(nets.nets.net_count(), 1, "rejoined after redstone cleared");
                assert_eq!(nets.nets.net_at(c1_pos).unwrap().capacity(), 16_000);
                // 26 J preserved + 15 J pulled from `src_pos` = 41 J.
                assert_eq!(nets.nets.net_at(c1_pos).unwrap().amount(), 41);
            });

            // Explicit split/join by setting shared face to `NONE` then `NORMAL`.
            with_level_networks(level, |nets| {
                nets.set_mode(host, c1_pos, EAST, Mode::None);
                assert_eq!(nets.nets.net_count(), 2, "cut link splits into 2 networks");
                let total = nets.nets.net_at(c1_pos).unwrap().amount()
                    + nets.nets.net_at(c2_pos).unwrap().amount();
                assert_eq!(total, 41, "split preserves total energy");
                nets.set_mode(host, c1_pos, EAST, Mode::Normal);
                assert_eq!(
                    nets.nets.net_count(),
                    1,
                    "reopening link merges back into 1"
                );
                assert_eq!(nets.nets.net_at(c1_pos).unwrap().amount(), 41);
            });
        });
    }

    /// `MechanicalPipe.java` + `BufferedResourceTransmitter.java:183-218` + `PipeTier.java:27`:
    /// Basic pipe (`capacity = 2_000`, `transferRate = 250` mB/t):
    /// - Start at 10 mB water with recipient room 4 -> emits 4, persists 6, syncs `minecraft:water` to P57.
    /// - `PULL` skips non-extractable slot 0 (`ResourceUtils.getTypeToExtract`) and caps pull at 250 mB/t.
    /// - Refuses mismatched `minecraft:lava` while holding water; `PUSH`/`NONE`/redstone face rejection.
    #[test]
    fn mechanical_pipe_fluid_io_pull_rate_mismatch_and_face_rejection() {
        let _guard = recording();
        with_p63_world(|host, level, caps| {
            let water = Res::from_fluid_id(host, "minecraft:water")
                .unwrap()
                .as_fluid()
                .unwrap()
                .clone();
            let lava = Res::from_fluid_id(host, "minecraft:lava")
                .unwrap()
                .as_fluid()
                .unwrap()
                .clone();

            let src_pos = [10, 64, 0];
            let pipe_pos = [11, 64, 0];
            let dst_pos = [12, 64, 0];

            let src_tank = TestResourceTank::with_slots(vec![
                // Slot 0 holds lava but is NOT extractable (`ResourceUtils.getTypeToExtract` must skip it).
                TestResourceSlot {
                    res: Some(lava.clone()),
                    amount: 500,
                    capacity: 1_000,
                    extractable: false,
                },
                TestResourceSlot {
                    res: Some(water.clone()),
                    amount: 500,
                    capacity: 1_000,
                    extractable: true,
                },
            ]);
            let dst_tank = TestResourceTank::single(None, 0, 4);
            caps.fluids
                .lock()
                .unwrap()
                .insert(src_pos, Arc::clone(&src_tank));
            caps.fluids
                .lock()
                .unwrap()
                .insert(dst_pos, Arc::clone(&dst_tank));
            host.fake.level.set_block(src_pos, FLUID_TANK_ID);
            host.fake.level.block_entity(src_pos).of_type(FLUID_TANK_ID);
            host.fake.level.set_block(dst_pos, FLUID_TANK_ID);
            host.fake.level.block_entity(dst_pos).of_type(FLUID_TANK_ID);
            let _pipe = place_transmitter(
                host,
                level,
                pipe_pos,
                TransmitterType::MechanicalPipe,
                BaseTier::Basic,
            );

            // Close `WEST` (`Mode::None`) first so emission only goes to `dst_pos` (room 4) and
            // does not back-fill `src_tank` (which has free room 500).
            with_level_networks(level, |nets| {
                nets.set_mode(host, pipe_pos, WEST, Mode::None);
            });
            tick_level(level);
            with_level_networks(level, |nets| nets.tick_tile(host, pipe_pos));
            RECORDED.lock().unwrap().networks.clear();

            // Insert 10 mB water on NORTH (NORMAL); lava rejected while water is stored.
            let north_cap = level
                .capability(host, keys::FLUID_KEY, pipe_pos, Some(Direction::North))
                .expect("fluid cap");
            host.transaction(|host, tx| {
                assert_eq!(north_cap.insert(host, tx, &water, 10).unwrap(), 10);
                assert_eq!(
                    north_cap.insert(host, tx, &lava, 5).unwrap(),
                    0,
                    "different fluid refused inside same transaction"
                );
                Ok::<(), ()>(())
            })
            .unwrap();
            assert_eq!(
                host.transaction(|host, tx| Ok::<u32, ()>(
                    north_cap.insert(host, tx, &lava, 5).unwrap()
                ))
                .unwrap(),
                0,
                "different fluid refused after commit"
            );

            // Emit 4 mB to `dst_pos` (room 4) and persist 6 mB in the pipe (`src_tank` untouched).
            tick_level(level);
            with_level_networks(level, |nets| nets.tick_tile(host, pipe_pos));
            assert_eq!(dst_tank.amount_at(0), 4);
            assert_eq!(dst_tank.resource_at(0), Some(water.clone()));
            assert_eq!(
                src_tank.amount_at(1),
                500,
                "Mode::None side receives nothing"
            );
            with_level_networks(level, |nets| {
                assert_eq!(nets.nets.net_at(pipe_pos).unwrap().amount(), 6);
                let (state, save) = nets.save(pipe_pos).unwrap();
                assert_eq!(save.share, 6);
                assert_eq!(state.resource_name(), Some("minecraft:water"));
            });
            {
                let recorded = RECORDED.lock().unwrap();
                assert_eq!(recorded.networks.len(), 1);
                assert_eq!(recorded.networks[0].1.kind, Kind::Fluid);
                assert_eq!(
                    recorded.networks[0].1.resource.as_deref(),
                    Some("minecraft:water")
                );
                assert_eq!(recorded.networks[0].1.scale, 10.0 / 2_000.0);
            }

            // `PULL` on WEST pulls at `PipeTier.BASIC.getBaseTransferRate() = 250` mB/t, skipping
            // non-extractable slot 0, and does not back-emit into `src_pos`.
            with_level_networks(level, |nets| {
                nets.set_mode(host, pipe_pos, WEST, Mode::Pull);
            });
            tick_level(level);
            with_level_networks(level, |nets| nets.tick_tile(host, pipe_pos));
            assert_eq!(
                src_tank.amount_at(0),
                500,
                "non-extractable slot 0 untouched"
            );
            assert_eq!(
                src_tank.amount_at(1),
                250,
                "PipeTier.BASIC pulls exactly 250 mB/t"
            );
            with_level_networks(level, |nets| {
                assert_eq!(nets.nets.net_at(pipe_pos).unwrap().amount(), 256);
            });

            // `NONE` hides capability; `PUSH` refuses insert.
            with_level_networks(level, |nets| {
                nets.set_mode(host, pipe_pos, NORTH, Mode::Push);
            });
            assert_eq!(
                host.transaction(|host, tx| Ok::<u32, ()>(
                    north_cap.insert(host, tx, &water, 10).unwrap()
                ))
                .unwrap(),
                0
            );
            with_level_networks(level, |nets| {
                nets.set_mode(host, pipe_pos, NORTH, Mode::None);
            });
            assert!(
                level
                    .capability(host, keys::FLUID_KEY, pipe_pos, Some(Direction::North))
                    .is_none()
            );
        });
    }

    /// `PressurizedTube.java` + `ChemicalNetwork.java` + `TubeTier.java:27`:
    /// Basic tube (`capacity = 4_000`, `transferRate = 750` mB/t):
    /// - Uses exact `ChemicalResource` (`mekanism:hydrogen` / `mekanism:oxygen`).
    /// - Start at 10 mB hydrogen with recipient room 4 -> moves 4, persists 6, syncs to P57.
    /// - `PULL` caps at 750 mB/t and preserves total; mismatched chemical and `PUSH`/`NONE`/redstone rejected.
    #[test]
    fn pressurized_tube_chemical_io_preserves_totals_and_rejects_mismatched_type_and_faces() {
        let _guard = recording();
        with_p63_world(|host, level, caps| {
            let hydrogen = ChemicalResource::parse("mekanism:hydrogen").unwrap();
            let oxygen = ChemicalResource::parse("mekanism:oxygen").unwrap();

            let src_pos = [20, 64, 0];
            let t1_pos = [21, 64, 0];
            let t2_pos = [22, 64, 0];
            let dst_pos = [23, 64, 0];

            let src_tank = TestResourceTank::single(Some(hydrogen.clone()), 1_000, 2_000);
            let dst_tank = TestResourceTank::single(None, 0, 4);
            caps.chemicals
                .lock()
                .unwrap()
                .insert(src_pos, Arc::clone(&src_tank));
            caps.chemicals
                .lock()
                .unwrap()
                .insert(dst_pos, Arc::clone(&dst_tank));
            host.fake.level.set_block(src_pos, CHEMICAL_TANK_ID);
            host.fake
                .level
                .block_entity(src_pos)
                .of_type(CHEMICAL_TANK_ID);
            host.fake.level.set_block(dst_pos, CHEMICAL_TANK_ID);
            host.fake
                .level
                .block_entity(dst_pos)
                .of_type(CHEMICAL_TANK_ID);
            let _t1 = place_transmitter(
                host,
                level,
                t1_pos,
                TransmitterType::PressurizedTube,
                BaseTier::Basic,
            );
            let _t2 = place_transmitter(
                host,
                level,
                t2_pos,
                TransmitterType::PressurizedTube,
                BaseTier::Basic,
            );

            // Close `WEST` (`Mode::None`) first so emission only goes to `dst_pos` (room 4) and
            // does not back-fill `src_tank` (which has free room 1_000).
            with_level_networks(level, |nets| {
                nets.set_mode(host, t1_pos, WEST, Mode::None);
            });
            tick_level(level);
            with_level_networks(level, |nets| {
                nets.tick_tile(host, t1_pos);
                nets.tick_tile(host, t2_pos);
            });
            RECORDED.lock().unwrap().networks.clear();

            // Commit 10 mB hydrogen into tube network (capacity = 2 * 4_000 = 8_000).
            let north_cap = level
                .capability(host, keys::CHEMICAL_KEY, t1_pos, Some(Direction::North))
                .expect("chemical cap");
            host.transaction(|host, tx| {
                assert_eq!(north_cap.insert(host, tx, &hydrogen, 10).unwrap(), 10);
                Ok::<(), ()>(())
            })
            .unwrap();
            // Oxygen rejected while hydrogen is held.
            assert_eq!(
                host.transaction(|host, tx| Ok::<u32, ()>(
                    north_cap.insert(host, tx, &oxygen, 10).unwrap()
                ))
                .unwrap(),
                0
            );

            // Emit 4 mB to `dst_pos` (room 4) and persist 6 mB (`4 + 6 == 10`).
            tick_level(level);
            with_level_networks(level, |nets| {
                nets.tick_tile(host, t1_pos);
                nets.tick_tile(host, t2_pos);
            });
            assert_eq!(dst_tank.amount_at(0), 4);
            assert_eq!(dst_tank.resource_at(0), Some(hydrogen.clone()));
            assert_eq!(
                src_tank.amount_at(0),
                1_000,
                "Mode::None side receives nothing"
            );
            with_level_networks(level, |nets| {
                assert_eq!(nets.nets.net_at(t1_pos).unwrap().amount(), 6);
            });
            {
                let recorded = RECORDED.lock().unwrap();
                assert_eq!(recorded.networks.len(), 1);
                assert_eq!(recorded.networks[0].1.kind, Kind::Chemical);
                assert_eq!(
                    recorded.networks[0].1.resource.as_deref(),
                    Some("mekanism:hydrogen")
                );
                assert_eq!(recorded.networks[0].1.scale, 10.0 / 8_000.0);
            }

            // `PULL` on WEST pulls `TubeTier.BASIC.getBaseTransferRate() = 750` mB/t and preserves total.
            with_level_networks(level, |nets| {
                nets.set_mode(host, t1_pos, WEST, Mode::Pull);
            });
            tick_level(level);
            with_level_networks(level, |nets| {
                nets.tick_tile(host, t1_pos);
                nets.tick_tile(host, t2_pos);
            });
            let remaining_src = src_tank.amount_at(0);
            let stored_net =
                with_level_networks(level, |nets| nets.nets.net_at(t1_pos).unwrap().amount())
                    .unwrap();
            assert_eq!(remaining_src, 250, "1_000 - 750 = 250 left in source");
            assert_eq!(stored_net, 756, "6 + 750 = 756 in tube network");
            assert_eq!(
                remaining_src as i64 + stored_net + dst_tank.amount_at(0) as i64,
                1_010,
                "total chemical conserved"
            );

            // Face rejection: `PUSH` refuses insert; `NONE` withdraws capability and invalidates cache.
            let mut chem_cache = mod_api::BlockCapabilityCache::new(
                keys::CHEMICAL_KEY,
                level,
                t1_pos,
                Some(Direction::North),
            );
            assert!(chem_cache.get(host).is_some());
            with_level_networks(level, |nets| {
                nets.set_mode(host, t1_pos, NORTH, Mode::Push);
            });
            assert_eq!(
                host.transaction(|host, tx| Ok::<u32, ()>(
                    chem_cache
                        .get(host)
                        .unwrap()
                        .insert(host, tx, &hydrogen, 10)
                        .unwrap()
                ))
                .unwrap(),
                0
            );
            with_level_networks(level, |nets| {
                nets.set_mode(host, t1_pos, NORTH, Mode::None);
            });
            assert!(chem_cache.get(host).is_none());
        });
    }

    /// `ThermodynamicConductor.java:30-45, 72-75, 124-166` + `ConductorTier.java:30,32` +
    /// `HeatNetwork.java:48-70` + `ITileHeatHandler.java:42-101`:
    /// - Real `HEAT` capability endpoints with exact tier constants (`C = 1.0`, `invCond = 5.0`,
    ///   Basic `invInsul = 10.0`, Elite `invInsul = 8_000.0`).
    /// - Conductor-to-conductor AND conductor-to-external-sink calorimetry through generation-invalidated
    ///   `BlockCapabilityCache<dyn HeatHandler>`, conserving `total_before == total_after + lost`.
    /// - Caller transaction rollback on `handle_heat`, read-only `side == None`, and face rejection
    ///   on `Mode::None` and redstone disable.
    #[test]
    fn thermodynamic_conductor_heat_neighbours_coefficients_conservation_and_face_rejection() {
        let _guard = recording();
        with_p63_world(|host, level, caps| {
            let a_pos = [30, 64, 0];
            let b_pos = [31, 64, 0];
            let sink_pos = [32, 64, 0];
            let elite_pos = [35, 64, 0];

            // External sink: C = 2.0, invCond = 3.0, ambient 300 K (heat = 600.0).
            let sink = TestHeatSink::new(2.0, 3.0, AMBIENT_TEMP);
            caps.heat
                .lock()
                .unwrap()
                .insert(sink_pos, Arc::clone(&sink));
            host.fake.level.set_block(sink_pos, HEAT_SINK_ID);
            host.fake.level.block_entity(sink_pos).of_type(HEAT_SINK_ID);

            let _a = place_transmitter(
                host,
                level,
                a_pos,
                TransmitterType::ThermodynamicConductor,
                BaseTier::Basic,
            );
            let _b = place_transmitter(
                host,
                level,
                b_pos,
                TransmitterType::ThermodynamicConductor,
                BaseTier::Basic,
            );
            let _elite = place_transmitter(
                host,
                level,
                elite_pos,
                TransmitterType::ThermodynamicConductor,
                BaseTier::Elite,
            );

            // Form the A-B heat network and verify both `links` and `acceptors` include neighbours.
            tick_level(level);
            with_level_networks(level, |nets| {
                nets.tick_tile(host, a_pos);
                nets.tick_tile(host, b_pos);
                nets.tick_tile(host, elite_pos);
                assert_eq!(nets.nets.cell(a_pos).unwrap().links(), side_bit(EAST));
                assert_eq!(nets.nets.cell(a_pos).unwrap().acceptors(), side_bit(EAST));
                assert_eq!(
                    nets.nets.cell(b_pos).unwrap().acceptors(),
                    side_bit(WEST) | side_bit(EAST)
                );
            });

            // Verify exact tier constants through the real `HEAT` capability.
            let a_cap = level
                .capability(host, keys::HEAT_KEY, a_pos, Some(Direction::West))
                .expect("conductor HEAT capability");
            assert_eq!(a_cap.heat_capacity(host), 1.0);
            assert_eq!(a_cap.inverse_conduction(host), 5.0);
            assert_eq!(a_cap.temperature(host), AMBIENT_TEMP);

            // Read-only `side == None` ignores `handle_heat` (`ProxyHeatHandler.java:43`).
            let ro_heat = level
                .capability(host, keys::HEAT_KEY, a_pos, None)
                .expect("read-only HEAT");
            host.transaction(|host, tx| {
                ro_heat.handle_heat(host, 50.0, tx).unwrap();
                Ok::<(), ()>(())
            })
            .unwrap();
            assert_eq!(a_cap.temperature(host), AMBIENT_TEMP);

            // Aborted caller transaction rolls back `handle_heat`; committed adds +100 J (-> 400 K).
            let aborted = host.transaction(|host, tx| {
                a_cap.handle_heat(host, 100.0, tx).unwrap();
                assert_eq!(a_cap.temperature(host), 400.0);
                Err::<(), ()>(())
            });
            assert!(aborted.is_err());
            assert_eq!(a_cap.temperature(host), AMBIENT_TEMP);
            host.transaction(|host, tx| {
                a_cap.handle_heat(host, 100.0, tx).unwrap();
                Ok::<(), ()>(())
            })
            .unwrap();
            assert_eq!(a_cap.temperature(host), 400.0);

            // Heat Elite conductor to 400 K too, to compare Elite vs Basic insulation loss.
            let elite_cap = level
                .capability(host, keys::HEAT_KEY, elite_pos, Some(Direction::West))
                .expect("elite HEAT");
            host.transaction(|host, tx| {
                elite_cap.handle_heat(host, 100.0, tx).unwrap();
                Ok::<(), ()>(())
            })
            .unwrap();

            let total_before = with_level_networks(level, |nets| {
                nets.heat(host, a_pos).unwrap() + nets.heat(host, b_pos).unwrap()
            })
            .unwrap()
                + sink.heat();

            tick_level(level);
            with_level_networks(level, |nets| {
                nets.tick_tile(host, a_pos);
            });

            // Hand-worked exact Java arithmetic (`ITileHeatHandler.java:42-101`):
            // 1. A (400 K, C=1, inv=5) -> B (300 K, C=1, inv=5):
            //    finalTemp = 350, invCond = 10, deltaT = 5.0 -> A = 395, B = 305.
            // 2. A environment (6 sides, inv = 10_000 + 10 + 5 = 10_015).
            // 3. B (305 K, C=1, inv=5) -> Sink (300 K, C=2, inv=3):
            //    finalTemp = (305*1 + 300*2)/3 = 905/3, invCond = 8,
            //    deltaT = (305 - 905/3)/8 = 5/12, heatTransfer = 5/12 -> B = 305 - 5/12, Sink heat = 600 + 5/12.
            // 4. B environment (6 sides, inv = 10_015).
            let inv_basic = 10_000.0 + 10.0 + 5.0;
            let mut exp_a = 395.0;
            let mut exp_lost = 0.0;
            for _ in 0..6 {
                let d = (exp_a - AMBIENT_TEMP) / inv_basic;
                exp_a -= d;
                exp_lost += d;
            }
            let b_to_sink = (305.0 - (305.0 + 600.0) / 3.0) / (3.0 + 5.0);
            let mut exp_b = 305.0 - b_to_sink;
            for _ in 0..6 {
                let d = (exp_b - AMBIENT_TEMP) / inv_basic;
                exp_b -= d;
                exp_lost += d;
            }
            let exp_sink_heat = 600.0 + b_to_sink;

            let (heat_a, heat_b, stats, elite_temp) = with_level_networks(level, |nets| {
                (
                    nets.heat(host, a_pos).unwrap(),
                    nets.heat(host, b_pos).unwrap(),
                    nets.nets.net_at(a_pos).unwrap().heat_stats(),
                    nets.temperature(host, elite_pos).unwrap(),
                )
            })
            .unwrap();
            assert_eq!(heat_a, exp_a);
            assert_eq!(heat_b, exp_b);
            assert_eq!(sink.heat(), exp_sink_heat);
            assert_eq!(stats.transferred, 5.0, "ThermodynamicConductor.java:165");
            assert_eq!(stats.lost, exp_lost);
            assert_eq!(stats.mean, (exp_a + exp_b) / 2.0);
            let total_after = heat_a + heat_b + sink.heat();
            assert!(
                ((total_before - total_after) - stats.lost).abs() < 1e-12,
                "total heat conserved across conductors + external sink + env loss"
            );

            // Elite conductor (`ConductorTier.ELITE`, `invInsulation = 8_000.0`):
            let inv_elite = 10_000.0 + 8_000.0 + 5.0;
            let mut exp_elite = 400.0;
            for _ in 0..6 {
                exp_elite -= (exp_elite - AMBIENT_TEMP) / inv_elite;
            }
            assert_eq!(elite_temp, exp_elite);

            // Face rejection: close B's EAST face (`Mode::None`) -> no `HEAT` cap on EAST and zero transfer to sink.
            let mut b_east_cache = mod_api::BlockCapabilityCache::new(
                keys::HEAT_KEY,
                level,
                b_pos,
                Some(Direction::East),
            );
            assert!(b_east_cache.get(host).is_some());
            with_level_networks(level, |nets| {
                nets.set_mode(host, b_pos, EAST, Mode::None);
                nets.set_heat(b_pos, 500.0);
            });
            assert!(b_east_cache.get(host).is_none(), "NONE rejects HEAT face");
            let sink_before = sink.heat();
            tick_level(level);
            with_level_networks(level, |nets| nets.tick_tile(host, b_pos));
            assert_eq!(
                sink.heat(),
                sink_before,
                "closed EAST face conducts zero heat to external sink"
            );

            // Redstone disable on A rejects `HEAT` on every face and disconnects from B.
            host.signals.insert((level, a_pos), true);
            with_level_networks(level, |nets| {
                nets.set_redstone_reactive(host, a_pos, true);
                nets.neighbor_changed(a_pos, 1, true);
            });
            tick_level(level);
            with_level_networks(level, |nets| nets.tick_tile(host, a_pos));
            assert!(
                level
                    .capability(host, keys::HEAT_KEY, a_pos, Some(Direction::West))
                    .is_none(),
                "redstone-disabled conductor exposes no HEAT capability"
            );
            with_level_networks(level, |nets| {
                assert_eq!(nets.nets.cell(a_pos).unwrap().links(), 0);
                assert_eq!(nets.nets.cell(a_pos).unwrap().acceptors(), 0);
            });
        });
    }
}
