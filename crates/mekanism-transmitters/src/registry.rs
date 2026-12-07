// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! One level's transmitter graph (`TransmitterNetworkRegistry` and `DimData`, with
//! `OrphanPathFinder` and `DynamicNetwork.invalidate`/`commit` folded in).
//!
//! # How a network is (re)formed
//!
//! Mekanism never edits a network in place: every structural change turns its transmitters into
//! orphans and one pass re-forms networks from them. [`LevelNetworks::tick`] runs that pass in the
//! registry's order — drop what died, [`assign_orphans`](LevelNetworks::assign_orphans), then
//! commit — and only then ticks the networks, so a merge caused by a placement is visible to the
//! same tick's emit (`TransmitterNetworkRegistry.onTick`, `:126-136`).
//!
//! Discovery is one breadth-first walk per orphan ([`assign_orphans`](LevelNetworks::assign_orphans)
//! is `OrphanPathFinder`): it collects the orphan transmitters reachable through the same family
//! whose buffers agree, notes every network it touches, and adopts them all into one.
//!
//! # Where this departs from Mekanism
//!
//! - **Splitting does not re-discover.** Mekanism invalidates a whole network on a removal and
//!   lets the orphan pass rebuild it. Here a break — a removed cell or a link that went away —
//!   runs one connectivity pass over the affected network and moves each component that is no
//!   longer attached into its own network ([`repartition`](LevelNetworks::repartition)), so the
//!   surviving component keeps its acceptor index and its cells' shares. A T-junction's removal
//!   makes three networks, not the design's two, which is why this is a component pass and not one
//!   breadth-first walk.
//! - **A merge does not move contents.** The cells already hold their shares, so a merge is the
//!   concatenation of two cell lists; the design's "pour the smaller network into the larger"
//!   (§2.6.3) only exists because it assumed one buffer.
//! - **A removal pours the leaving share into the survivors**, which is what
//!   `DynamicBufferedNetwork.removeInvalid`'s `updateSaveShares` achieves; whatever does not fit
//!   comes back to the caller to disperse, as [`Removed`] says.
//! - **Adoption is immediate** rather than queued for `commit`: a network's totals and cell list
//!   are right the moment an orphan joins, and the commit only rebuilds the acceptor index and
//!   flags the client update. Same observable order within the tick.
//!
//! # Cost
//!
//! A tick with nothing placed, removed or reconnected is: one check of three empty vectors, then
//! per network one scale update (O(1)) and one emit (O(acceptors) cache polls plus the O(cells)
//! drain of what went). Nothing is allocated, no string is built and no capability is looked up.
//! The discovery and component walks only run on a structural change.

use std::collections::HashMap;

use mod_api::{EnergyHandler, HostTransaction, LevelRef, ResourceHandler, ServerHost};

use crate::cell::{Cell, CellId, SIX, contains_side, neighbour};
use crate::kind::Kind;
use crate::net::{self, Net, NetId};
use crate::res::Res;

/// "No network": the value of [`Cell::net`](crate::Cell::net) while a transmitter is an orphan,
/// and of a [`NetId`] that names nothing.
pub const NONE: NetId = u32::MAX;

/// What a removal left behind: contents that had nowhere to go
/// (`DynamicNetwork.onLastTransmitterRemoved` → `ChemicalNetwork.disperse`).
///
/// A chemical network leaks radiation at the position; fluid and energy are simply voided, which
/// the caller does by ignoring this.
#[derive(Clone, Debug, PartialEq)]
pub struct Removed {
    /// Where the transmitter was.
    pub pos: [i32; 3],
    /// What was in it, when anything was.
    pub res: Option<Res>,
    /// How much of it did not fit anywhere else.
    pub amount: i64,
}

impl Removed {
    /// Whether there is nothing to disperse.
    pub fn is_empty(&self) -> bool {
        self.amount <= 0
    }
}

/// The reused buffers of one structural pass (`OrphanPathFinder`'s queue and sets, plus the
/// component walk's), reset by a generation stamp so no pass clears them.
#[derive(Default)]
struct Scratch {
    queue: Vec<CellId>,
    members: Vec<CellId>,
    found: Vec<NetId>,
    visited: Vec<u32>,
    stamp: u32,
}

impl Scratch {
    /// Starts a walk: every cell counts as unvisited, without clearing the array.
    fn begin(&mut self) {
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            // Wrapped: clear the array once every four billion walks.
            self.visited.fill(0);
            self.stamp = 1;
        }
        self.queue.clear();
        self.members.clear();
        self.found.clear();
    }

    fn visit(&mut self, id: CellId) {
        let slot = id as usize;
        if self.visited.len() <= slot {
            self.visited.resize(slot + 1, 0);
        }
        self.visited[slot] = self.stamp;
    }

    fn seen(&self, id: CellId) -> bool {
        self.visited.get(id as usize) == Some(&self.stamp)
    }
}

/// What an orphan walk compares buffers against (`CompatibleTransmitterValidator`): the resource
/// of the network being formed, adopted from the first non-empty cell it meets.
struct Compat {
    res: Option<Res>,
}

impl Compat {
    /// `CompatibleChemicalTransmitterValidator`'s `buffer`, from the seed's own share.
    fn new(seed: Option<&Res>) -> Self {
        Self { res: seed.cloned() }
    }

    /// `compareBuffers`: an empty side adopts the other's resource; two non-empty buffers have to
    /// match.
    fn compare(&mut self, other: Option<Res>) -> bool {
        match (&self.res, other) {
            (None, other) => {
                self.res = other;
                true
            }
            (Some(_), None) => true,
            (Some(mine), Some(theirs)) => *mine == theirs,
        }
    }

    /// A cell's `getBufferWithFallback().resource()`, which for an orphan is its own share.
    fn cell_ok(&mut self, cell: &Cell) -> bool {
        if !cell.kind().is_resource() {
            return true;
        }
        let res = if cell.amount() > 0 {
            cell.res().cloned()
        } else {
            None
        };
        self.compare(res)
    }

    /// `isNetworkCompatible`: the network's buffer, or its last type while it moved something.
    fn net_ok(&mut self, net: &Net) -> bool {
        if !net.kind().is_resource() {
            return true;
        }
        let res = if net.amount() == 0 && net.prev_transfer() <= 0 {
            None
        } else {
            net.last_type().cloned()
        };
        self.compare(res)
    }
}

/// One level's transmitter registry: the cell arena, the network arena, the orphan queue and the
/// scratch a structural pass runs on.
pub struct LevelNetworks {
    level: LevelRef,
    cells: Vec<Cell>,
    free_cells: Vec<CellId>,
    nets: Vec<Option<Net>>,
    free_nets: Vec<NetId>,
    /// The graph's vertex index: position to cell.
    cell_of: HashMap<[i32; 3], CellId>,
    /// Transmitters with no network, drained every tick (`newOrphanTransmitters`).
    orphans: Vec<CellId>,
    /// Cells whose block entity is gone, dropped at the start of the tick (`invalidTransmitters`).
    invalid: Vec<CellId>,
    /// Networks whose acceptor index has to be rebuilt (`networksToChange`).
    changed: Vec<NetId>,
    scratch: Scratch,
}

impl LevelNetworks {
    /// An empty registry for `level`.
    pub fn new(level: LevelRef) -> Self {
        Self {
            level,
            cells: Vec::new(),
            free_cells: Vec::new(),
            nets: Vec::new(),
            free_nets: Vec::new(),
            cell_of: HashMap::new(),
            orphans: Vec::new(),
            invalid: Vec::new(),
            changed: Vec::new(),
            scratch: Scratch::default(),
        }
    }

    /// The level it belongs to.
    pub const fn level(&self) -> LevelRef {
        self.level
    }

    /// How many transmitters it holds.
    pub fn cell_count(&self) -> usize {
        self.cell_of.len()
    }

    /// How many networks are alive.
    pub fn net_count(&self) -> usize {
        self.nets.iter().filter(|net| net.is_some()).count()
    }

    /// The cell at `pos`, if a transmitter is loaded there.
    pub fn cell(&self, pos: [i32; 3]) -> Option<&Cell> {
        self.cell_of.get(&pos).map(|&id| &self.cells[id as usize])
    }

    /// The cell at `id`, if it is alive.
    pub fn cell_by_id(&self, id: CellId) -> Option<&Cell> {
        self.cells.get(id as usize).filter(|cell| !cell.is_dead())
    }

    /// Every live cell, for a diagnostic or a save pass — never a tick path.
    pub fn cells(&self) -> impl Iterator<Item = &Cell> {
        self.cells.iter().filter(|cell| !cell.is_dead())
    }

    /// The network at `id`, if it is alive.
    pub fn net(&self, id: NetId) -> Option<&Net> {
        if id == NONE {
            return None;
        }
        self.nets.get(id as usize).and_then(|net| net.as_ref())
    }

    /// The network a position is in, if any.
    pub fn net_at(&self, pos: [i32; 3]) -> Option<&Net> {
        self.cell(pos).and_then(|cell| self.net(cell.net()))
    }

    /// Every live network, in creation order — the tick's order.
    pub fn nets(&self) -> impl Iterator<Item = &Net> {
        self.nets.iter().flatten()
    }

    /// Appends every network that wants a client payload to `out` and clears the flags
    /// (`DynamicBufferedNetwork.needsUpdate` after the transfer events).
    pub fn take_updates(&mut self, out: &mut Vec<NetId>) {
        out.clear();
        for net in self.nets.iter_mut().flatten() {
            if net.take_needs_update() {
                out.push(net.id());
            }
        }
    }

    // ---- the tile's side of the graph ---------------------------------------------

    /// Registers a transmitter whose block entity just loaded or was placed: an orphan whose first
    /// tick runs a full connection pass (`TileEntityTransmitter.onWorldJoin` → `registerOrphan`).
    pub fn add(&mut self, pos: [i32; 3], spec: crate::cell::CellSpec, generation: u64) -> CellId {
        if let Some(&existing) = self.cell_of.get(&pos) {
            // A stale cell whose block entity never said goodbye: drop it quietly. Its contents
            // belong to the tile being replaced, which loads its own.
            self.forget(existing);
        }
        let id = match self.free_cells.pop() {
            Some(id) => {
                self.cells[id as usize] = Cell::new(pos, spec, generation);
                id
            }
            None => {
                let id = self.cells.len() as CellId;
                self.cells.push(Cell::new(pos, spec, generation));
                id
            }
        };
        self.cell_of.insert(pos, id);
        self.orphans.push(id);
        id
    }

    /// Sets the six connection modes (`Transmitter.setConnectionTypesRaw` from saved data).
    pub fn set_modes(&mut self, pos: [i32; 3], modes: [crate::Mode; SIX]) {
        if let Some(cell) = self.cell_mut(pos) {
            for (side, mode) in modes.into_iter().enumerate() {
                cell.set_mode(side, mode);
            }
        }
    }

    /// Sets the transmitter-link bitset (`Transmitter.currentTransmitterConnections`), joining or
    /// cutting networks as the change makes them connect or come apart
    /// (`BufferedTransmitter.recheckConnection`).
    pub fn set_links(&mut self, pos: [i32; 3], links: u8) {
        let Some(&id) = self.cell_of.get(&pos) else {
            return;
        };
        let old = self.cells[id as usize].links();
        let added = self.cells[id as usize].set_links(links);
        let cut = old & !links;
        let net_id = self.cells[id as usize].net();
        if net_id != NONE {
            if cut != 0 {
                // A link that went away may have cut the network it was in: split first, so a
                // side that both broke and rejoined below starts from the pieces that stand.
                if self.net_became_fragments(net_id) {
                    self.repartition(net_id);
                }
            }
            if added != 0 {
                // A new link between two formed networks merges them
                // (`recheckConnectionPrechecked`); a link to an orphan is the orphan pass's.
                let net_id = self.cells[id as usize].net();
                if net_id != NONE {
                    for side in 0..SIX {
                        if contains_side(added, side) {
                            self.try_merge(id, side);
                        }
                    }
                }
            }
        }
    }

    /// Whether `net_id` has come apart into more than one piece: the check before paying for the
    /// component pass.
    fn net_became_fragments(&mut self, net_id: NetId) -> bool {
        let Some(net) = self.net(net_id) else {
            return false;
        };
        let Some(&first) = net.cells.first() else {
            return false;
        };
        let total = net.cells.len();
        self.scratch.begin();
        self.scratch.visit(first);
        self.scratch.queue.push(first);
        let mut reached = 1usize;
        while let Some(id) = self.scratch.queue.pop() {
            let pos = self.cells[id as usize].pos();
            let links = self.cells[id as usize].links();
            for side in 0..SIX {
                if !contains_side(links, side) {
                    continue;
                }
                let Some(&other) = self.cell_of.get(&neighbour(pos, side)) else {
                    continue;
                };
                let cell = &self.cells[other as usize];
                if cell.is_dead() || cell.net() != net_id || self.scratch.seen(other) {
                    continue;
                }
                self.scratch.visit(other);
                self.scratch.queue.push(other);
                reached += 1;
            }
        }
        reached != total
    }

    /// Sets the acceptor bitset, queueing the network's index rebuild
    /// (`NetworkAcceptorCache.acceptorChanged` → `registerChangedNetwork`).
    pub fn set_acceptors(&mut self, pos: [i32; 3], acceptors: u8) {
        let Some(cell) = self.cell_mut(pos) else {
            return;
        };
        if cell.set_acceptors(acceptors) == 0 {
            return;
        }
        let net_id = cell.net();
        if net_id == NONE {
            return;
        }
        if let Some(net) = self.nets[net_id as usize].as_mut() {
            net.dirty.acceptors = true;
        }
        self.changed.push(net_id);
    }

    /// Sets a buffered cell's share from its saved data (`BufferedResourceTransmitter.read`).
    pub fn set_share(&mut self, pos: [i32; 3], amount: i64, res: Option<Res>) {
        if let Some(cell) = self.cell_mut(pos) {
            cell.set_share(amount, res);
        }
    }

    /// Applies a change to a cell and reports what came of it. The registry's only mutable door to
    /// a cell: shares stay in step with their network's totals because every other writer is here.
    pub fn with_cell_mut<R>(&mut self, pos: [i32; 3], f: impl FnOnce(&mut Cell) -> R) -> Option<R> {
        let cell = self.cell_mut(pos)?;
        Some(f(cell))
    }

    fn cell_mut(&mut self, pos: [i32; 3]) -> Option<&mut Cell> {
        let id = *self.cell_of.get(&pos)?;
        Some(&mut self.cells[id as usize])
    }

    // ---- the tick ----------------------------------------------------------------

    /// One server tick for this level, in `TransmitterNetworkRegistry.onTick`'s order: drop what
    /// died, form networks from the orphans, commit the changed ones, then tick every network.
    ///
    /// `host` is only used by the networks that emit or exchange heat, so a level with none does
    /// no engine work at all.
    pub fn tick(&mut self, host: &mut dyn ServerHost) {
        if !self.invalid.is_empty() {
            self.remove_invalid();
        }
        if !self.orphans.is_empty() {
            self.assign_orphans();
        }
        if !self.changed.is_empty() {
            self.commit_changed();
        }
        let Self {
            nets,
            cells,
            cell_of,
            level,
            ..
        } = self;
        let level = *level;
        for net in nets.iter_mut().flatten() {
            net::tick(net, host, cells, cell_of, level);
        }
    }

    /// `TransmitterNetworkRegistry.removeInvalidTransmitters`: every cell whose block entity went
    /// away.
    fn remove_invalid(&mut self) {
        let mut pending = std::mem::take(&mut self.invalid);
        for id in pending.drain(..) {
            if self.cells[id as usize].is_dead() {
                continue;
            }
            let pos = self.cells[id as usize].pos();
            // A dying block entity hands nothing to the world: its own share goes with it.
            let _ = self.forget_cell(id, pos);
        }
        self.invalid = pending;
    }

    // ---- discovery ---------------------------------------------------------------

    /// `assignOrphans` + `OrphanPathFinder`: forms networks from the orphans, one walk per orphan
    /// that is still one.
    fn assign_orphans(&mut self) {
        let mut orphans = std::mem::take(&mut self.orphans);
        for &seed in orphans.iter() {
            let cell = &self.cells[seed as usize];
            if cell.is_dead() || !cell.is_orphan() {
                continue;
            }
            self.walk_orphan(seed);
        }
        orphans.clear();
        self.orphans = orphans;
    }

    /// One orphan's breadth-first walk and adoption (`getNetworkFromOrphan`).
    fn walk_orphan(&mut self, seed: CellId) {
        let kind = self.cells[seed as usize].kind();
        let mut compat = Compat::new(self.cells[seed as usize].res());
        self.scratch.begin();
        self.scratch.visit(seed);
        self.scratch.queue.push(seed);
        self.scratch.members.push(seed);
        while let Some(id) = self.scratch.queue.pop() {
            let pos = self.cells[id as usize].pos();
            let links = self.cells[id as usize].links();
            for side in 0..SIX {
                if !contains_side(links, side) {
                    continue;
                }
                let Some(&other) = self.cell_of.get(&neighbour(pos, side)) else {
                    continue;
                };
                let other_cell = &self.cells[other as usize];
                if other_cell.is_dead() || other_cell.kind() != kind || self.scratch.seen(other) {
                    continue;
                }
                if other_cell.is_orphan() {
                    if !compat.cell_ok(other_cell) {
                        continue;
                    }
                    self.scratch.visit(other);
                    self.scratch.members.push(other);
                    self.scratch.queue.push(other);
                    continue;
                }
                let net_id = other_cell.net();
                if net_id == NONE || self.scratch.found.contains(&net_id) {
                    continue;
                }
                let compatible = self
                    .nets
                    .get(net_id as usize)
                    .and_then(|net| net.as_ref())
                    .is_some_and(|net| compat.net_ok(net));
                if compatible {
                    self.scratch.found.push(net_id);
                }
            }
        }
        let members = std::mem::take(&mut self.scratch.members);
        let found = std::mem::take(&mut self.scratch.found);
        let target = self.pick_target(kind, &found);
        self.adopt(target, &members);
        self.changed.push(target);
        self.scratch.members = members;
        self.scratch.found = found;
    }

    /// The network the walk's members join: the largest one it found (adopting the smaller into the
    /// larger, as `BufferedTransmitter.recheckConnectionPrechecked` does), or a new one.
    fn pick_target(&mut self, kind: Kind, found: &[NetId]) -> NetId {
        let mut target = NONE;
        let mut best = 0usize;
        for &net_id in found {
            let size = self.net(net_id).map_or(0, Net::transmitters);
            if target == NONE || size > best {
                best = size;
                target = net_id;
            }
        }
        if target == NONE {
            return self.new_net(kind);
        }
        let extra: Vec<NetId> = found.iter().copied().filter(|&id| id != target).collect();
        for net_id in extra {
            self.merge(target, net_id);
        }
        target
    }

    /// A fresh, empty network of `kind` (`createEmptyNetwork`/`createNetworkByMerging`), reusing a
    /// freed slot when one is available.
    fn new_net(&mut self, kind: Kind) -> NetId {
        match self.free_nets.pop() {
            Some(id) => {
                self.nets[id as usize] = Some(Net::new(id, kind));
                id
            }
            None => {
                let id = self.nets.len() as NetId;
                self.nets.push(Some(Net::new(id, kind)));
                id
            }
        }
    }

    /// Adopts every cell of `members` into `target` (`DynamicNetwork.addNewTransmitters`, then the
    /// per-transmitter work `commit` does).
    fn adopt(&mut self, target: NetId, members: &[CellId]) {
        let Self { nets, cells, .. } = self;
        let Some(net) = nets[target as usize].as_mut() else {
            return;
        };
        let was_empty = net.cells.is_empty();
        for &id in members {
            let cell = &mut cells[id as usize];
            cell.net = target;
            net.cells.push(id);
            net.take_in(cell);
            net.add_chunk(cell.pos());
        }
        net.dirty.acceptors = true;
        if was_empty {
            net.force_scale_update();
        }
        net.dirty.needs_update = true;
    }

    /// Merges `from` into `into` (`adoptTransmittersAndAcceptorsFrom` + `deregister`).
    fn merge(&mut self, into: NetId, from: NetId) {
        if into == from {
            return;
        }
        let Some(from_net) = self.nets[from as usize].take() else {
            return;
        };
        self.free_nets.push(from);
        let Self { nets, cells, .. } = self;
        let Some(into_net) = nets[into as usize].as_mut() else {
            return;
        };
        let mismatch = match (&into_net.last_type, &from_net.last_type) {
            (Some(mine), Some(theirs)) => mine != theirs,
            _ => false,
        };
        let mut adopted = 0i64;
        // A plain loop, not `extend(.. filter(..))`: a filter closure would hold
        // `into_net.chunks` borrowed while the same list is pushed to. Iterating the adopted
        // network's list borrows that one instead, and nothing is allocated.
        for &chunk in from_net.chunks.iter() {
            if !into_net.chunks.contains(&chunk) {
                into_net.chunks.push(chunk);
            }
        }
        for &id in &from_net.cells {
            let cell = &mut cells[id as usize];
            if mismatch {
                // Two resources cannot share a network: the adopted side's contents are cleared,
                // as `DynamicBufferedResourceNetwork.adoptTransmittersAndAcceptorsFrom` does.
                cell.set_share(0, None);
            }
            cell.net = into;
            cell.set_flag(crate::CellFlags::NEEDS_SYNC, true);
            adopted = mekanism_api::math::add_clamped_i64(adopted, cell.amount());
            into_net.cells.push(id);
        }
        into_net.capacity =
            mekanism_api::math::add_clamped_i64(into_net.capacity, from_net.capacity);
        into_net.amount = mekanism_api::math::add_clamped_i64(into_net.amount, adopted);
        if into_net.last_type.is_none() && !mismatch {
            into_net.last_type = from_net.last_type.clone();
        }
        if into_net.prev_transfer == 0 {
            into_net.prev_transfer = from_net.prev_transfer;
        }
        if !into_net.kind.is_buffered() {
            // A heat network's figures describe the conductors it now has; the next tick
            // recomputes the mean, and the flows start from zero.
            into_net.heat.lost += from_net.heat.lost;
            into_net.heat.transferred += from_net.heat.transferred;
        }
        into_net.dirty.acceptors = true;
        into_net.dirty.needs_update = true;
        self.changed.push(into);
    }

    /// `BufferedTransmitter.recheckConnectionPrechecked`: two formed networks whose new link makes
    /// them one, merged into the larger.
    fn try_merge(&mut self, cell_id: CellId, side: usize) {
        let pos = self.cells[cell_id as usize].pos();
        let mine = self.cells[cell_id as usize].net();
        let Some(&other) = self.cell_of.get(&neighbour(pos, side)) else {
            return;
        };
        let theirs = self.cells[other as usize].net();
        if mine == NONE || theirs == NONE || mine == theirs {
            return;
        }
        let (Some(mine_net), Some(theirs_net)) = (self.net(mine), self.net(theirs)) else {
            return;
        };
        if mine_net.kind() != theirs_net.kind() || !self.compatible(mine, theirs) {
            return;
        }
        let (into, from) = if mine_net.transmitters() >= theirs_net.transmitters() {
            (mine, theirs)
        } else {
            (theirs, mine)
        };
        self.merge(into, from);
    }

    /// `DynamicBufferedNetwork.isCompatibleWith`: the same family, and either side empty or both
    /// holding the same resource.
    fn compatible(&self, a: NetId, b: NetId) -> bool {
        let (Some(left), Some(right)) = (self.net(a), self.net(b)) else {
            return false;
        };
        if left.kind() != right.kind() {
            return false;
        }
        if !left.kind().is_resource() {
            return true;
        }
        match (left.amount() > 0, right.amount() > 0) {
            (false, _) | (_, false) => true,
            (true, true) => left.last_type() == right.last_type(),
        }
    }

    // ---- splitting ----------------------------------------------------------------

    /// Splits `net_id` into the connected components its cells now form; the first keeps the
    /// network and every other becomes its own (a removed cell or a link that went away).
    fn repartition(&mut self, net_id: NetId) {
        let Some(net) = self.net(net_id) else {
            return;
        };
        let order = net.cells.clone();
        if order.len() <= 1 {
            return;
        }
        let kind = net.kind();
        self.scratch.begin();
        let mut components: Vec<Vec<CellId>> = Vec::new();
        for id in order {
            if self.scratch.seen(id) {
                continue;
            }
            self.scratch.visit(id);
            self.scratch.queue.push(id);
            let mut component = vec![id];
            while let Some(current) = self.scratch.queue.pop() {
                let pos = self.cells[current as usize].pos();
                let links = self.cells[current as usize].links();
                for side in 0..SIX {
                    if !contains_side(links, side) {
                        continue;
                    }
                    let Some(&other) = self.cell_of.get(&neighbour(pos, side)) else {
                        continue;
                    };
                    let cell = &self.cells[other as usize];
                    if cell.is_dead() || cell.net() != net_id || self.scratch.seen(other) {
                        continue;
                    }
                    self.scratch.visit(other);
                    self.scratch.queue.push(other);
                    component.push(other);
                }
            }
            components.push(component);
        }
        if components.len() <= 1 {
            return;
        }
        // The first component keeps the network; every other becomes its own.
        for component in components.iter().skip(1) {
            let new_id = self.new_net(kind);
            self.give_cells(new_id, component);
            self.changed.push(new_id);
        }
        let keep = components
            .into_iter()
            .next()
            .expect("at least one component");
        self.regive(net_id, &keep);
        self.changed.push(net_id);
    }

    /// Points `ids` at `new_id` and gives them to it whole.
    fn give_cells(&mut self, new_id: NetId, ids: &[CellId]) {
        let Self { nets, cells, .. } = self;
        let Some(net) = nets[new_id as usize].as_mut() else {
            return;
        };
        for &id in ids {
            let cell = &mut cells[id as usize];
            cell.net = new_id;
            net.cells.push(id);
            net.take_in(cell);
            net.add_chunk(cell.pos());
        }
        net.dirty.acceptors = true;
        net.force_scale_update();
        net.dirty.needs_update = true;
    }

    /// Rebuilds the network `net_id` from exactly `ids`, keeping its identity.
    fn regive(&mut self, net_id: NetId, ids: &[CellId]) {
        let Self { nets, cells, .. } = self;
        let Some(net) = nets[net_id as usize].as_mut() else {
            return;
        };
        net.cells.clear();
        net.capacity = 0;
        net.amount = 0;
        net.chunks.clear();
        net.last_type = None;
        net.prev_transfer = 0;
        for &id in ids {
            let cell = &cells[id as usize];
            net.cells.push(id);
            net.take_in(cell);
            net.add_chunk(cell.pos());
        }
        net.dirty.acceptors = true;
        net.force_scale_update();
        net.dirty.needs_update = true;
    }

    // ---- commit ------------------------------------------------------------------

    /// `commitChanges` for every queued network (`DynamicNetwork.commit`): rebuild its acceptor
    /// index.
    fn commit_changed(&mut self) {
        let mut changed = std::mem::take(&mut self.changed);
        let Self {
            nets, cells, level, ..
        } = self;
        let level = *level;
        for net_id in changed.drain(..) {
            let Some(net) = nets.get_mut(net_id as usize).and_then(|net| net.as_mut()) else {
                continue;
            };
            if net.cells.is_empty() {
                continue;
            }
            if net.dirty.acceptors {
                net.rebuild_acceptors(cells, level);
                net.dirty.acceptors = false;
            }
        }
        changed.clear();
        self.changed = changed;
    }

    // ---- removal -----------------------------------------------------------------

    /// Drops the cell at `pos`, returning what has to be dispersed (`DynamicNetwork.invalidate`,
    /// with `updateSaveShares`'s pour into the survivors).
    pub fn remove(&mut self, pos: [i32; 3]) -> Option<Removed> {
        let id = *self.cell_of.get(&pos)?;
        self.forget_cell(id, pos)
    }

    fn forget_cell(&mut self, id: CellId, pos: [i32; 3]) -> Option<Removed> {
        self.cell_of.remove(&pos);
        let net_id = self.cells[id as usize].net();
        let amount = self.cells[id as usize].amount();
        let res = self.cells[id as usize].res().cloned();
        let mut spilled = Removed {
            pos,
            res: res.clone(),
            amount: 0,
        };
        if net_id != NONE && self.net(net_id).is_some() {
            let last = self.net(net_id).is_some_and(|net| net.cells.len() <= 1);
            if let Some(net) = self.nets[net_id as usize].as_mut() {
                net.let_go(&self.cells[id as usize]);
                if let Some(index) = net.cells.iter().position(|&cell| cell == id) {
                    net.cells.remove(index);
                }
                net.dirty.acceptors = true;
                net.dirty.needs_update = true;
            }
            if last {
                // The network's last transmitter went: everything it held is dispersed.
                spilled.amount = amount;
                if let Some(net) = self.nets[net_id as usize].as_mut() {
                    net.amount = 0;
                }
                self.drop_net(net_id);
            } else {
                spilled.amount = self.pour(net_id, res.as_ref(), amount, id);
                self.changed.push(net_id);
                self.repartition(net_id);
            }
        }
        self.forget(id);
        Some(spilled)
    }

    /// Pours `amount` of `res` into the surviving cells of `net_id` in cell order, capped by each
    /// cell's own capacity (`DynamicBufferedResourceNetwork.updateSaveShares`'s acceptors).
    /// Returns what did not fit.
    fn pour(&mut self, net_id: NetId, res: Option<&Res>, mut amount: i64, skip: CellId) -> i64 {
        if amount <= 0 {
            return 0;
        }
        let Self { nets, cells, .. } = self;
        let Some(net) = nets[net_id as usize].as_mut() else {
            return amount;
        };
        for &id in &net.cells {
            if id == skip || amount == 0 {
                continue;
            }
            let cell = &mut cells[id as usize];
            if cell.kind().is_resource() && cell.amount() > 0 && cell.res() != res {
                continue;
            }
            let take = amount.min(cell.needed());
            if take > 0 {
                cell.set_share(cell.amount() + take, res.cloned());
                net.amount = mekanism_api::math::add_clamped_i64(net.amount, take);
                amount -= take;
            }
        }
        amount
    }

    /// Forgets a cell's slot, for reuse.
    fn forget(&mut self, id: CellId) {
        let cell = &mut self.cells[id as usize];
        cell.kill();
        cell.set_share(0, None);
        cell.net = NONE;
        self.free_cells.push(id);
        self.orphans.retain(|&orphan| orphan != id);
        self.invalid.retain(|&invalid| invalid != id);
    }

    /// Deregisters an empty network (`DynamicNetwork.deregister`).
    fn drop_net(&mut self, net_id: NetId) {
        if let Some(slot) = self.nets.get_mut(net_id as usize) {
            *slot = None;
        }
        self.free_nets.push(net_id);
        self.changed.retain(|&changed| changed != net_id);
    }

    // ---- contents in -------------------------------------------------------------

    /// `insert` into the network at `pos`: bounded by the free room, poured into the cells. This is
    /// what a transmitter's energy capability answers its neighbours with.
    pub fn insert_energy(&mut self, pos: [i32; 3], amount: i64) -> i64 {
        self.absorb(pos, None, amount)
    }

    /// `insert` of a fluid or chemical into the network at `pos`, refusing a second resource
    /// (`isCompatibleWith`'s one-at-a-time rule).
    pub fn insert_resource(&mut self, pos: [i32; 3], res: &Res, amount: i64) -> i64 {
        if !res.kind().is_resource() {
            return 0;
        }
        self.absorb(pos, Some(res), amount)
    }

    fn absorb(&mut self, pos: [i32; 3], res: Option<&Res>, amount: i64) -> i64 {
        if amount <= 0 {
            return 0;
        }
        let Some(&id) = self.cell_of.get(&pos) else {
            return 0;
        };
        let kind = self.cells[id as usize].kind();
        if let Some(res) = res
            && res.kind() != kind
        {
            return 0;
        }
        let net_id = self.cells[id as usize].net();
        if net_id == NONE {
            let cell = &mut self.cells[id as usize];
            if cell.kind().is_resource()
                && cell.amount() > 0
                && (res.is_none() || cell.res() != res)
            {
                return 0;
            }
            let take = amount.min(cell.needed());
            if take > 0 {
                cell.set_share(cell.amount() + take, res.cloned());
            }
            return take;
        }
        let Self { nets, cells, .. } = self;
        let Some(net) = nets[net_id as usize].as_mut() else {
            return 0;
        };
        if net.kind() != kind {
            return 0;
        }
        if net.kind().is_resource() && net.amount() > 0 && (res.is_none() || net.last_type() != res)
        {
            return 0;
        }
        let room = net.needed().min(amount);
        let mut accepted = 0i64;
        for &cell_id in &net.cells {
            if accepted == room {
                break;
            }
            let cell = &mut cells[cell_id as usize];
            let take = (room - accepted).min(cell.needed());
            if take > 0 {
                cell.set_share(cell.amount() + take, res.cloned());
                accepted += take;
            }
        }
        if accepted > 0 {
            net.amount = mekanism_api::math::add_clamped_i64(net.amount, accepted);
            if net.last_type.is_none() {
                net.last_type = res.cloned();
            }
            net.dirty.needs_update = true;
        }
        accepted
    }

    /// How much the network at `pos` can still take of `res` (`getNeeded`): zero when it holds
    /// another resource, and a lone cell's room when it is an orphan.
    pub fn free_room(&self, pos: [i32; 3], res: Option<&Res>) -> i64 {
        let Some(cell) = self.cell(pos) else {
            return 0;
        };
        let room_of = |cell: &Cell| {
            if cell.kind().is_resource() && cell.amount() > 0 && res.is_some() && cell.res() != res
            {
                0
            } else {
                cell.needed()
            }
        };
        match self.net(cell.net()) {
            None => room_of(cell),
            Some(net) => {
                if net.kind().is_resource()
                    && net.amount() > 0
                    && res.is_some()
                    && net.last_type() != res
                {
                    0
                } else {
                    net.needed()
                }
            }
        }
    }

    /// `UniversalCable.pullFromAcceptors`: takes up to `amount` from `handler` into the network at
    /// `pos` in one transaction.
    ///
    /// The network's own write happens *after* that transaction commits (its shares are mod memory
    /// no journal covers), so a rolled-back pull moves nothing either way; the network's room is
    /// checked first, which is what `container.insert(...) == extracted` does.
    pub fn pull_energy(
        &mut self,
        pos: [i32; 3],
        host: &mut dyn ServerHost,
        handler: &dyn EnergyHandler,
        amount: i64,
    ) -> i64 {
        let want = amount.min(self.free_room(pos, None));
        if want <= 0 {
            return 0;
        }
        let capped = crate::distribution::saturated_int(want);
        let moved = pull_amount(host, pos, |host, tx| handler.extract(host, tx, capped));
        self.absorb(pos, None, moved)
    }

    /// The fluid and chemical half of [`pull_energy`](Self::pull_energy):
    /// `BufferedResourceTransmitter.pullFromAcceptors`'s extract, with the identity the network
    /// will hold.
    pub fn pull_resource<R: Clone + 'static>(
        &mut self,
        pos: [i32; 3],
        host: &mut dyn ServerHost,
        handler: &dyn ResourceHandler<R>,
        res: &R,
        identity: &Res,
        amount: i64,
    ) -> i64 {
        let want = amount.min(self.free_room(pos, Some(identity)));
        if want <= 0 {
            return 0;
        }
        let capped = crate::distribution::saturated_int(want);
        let moved = pull_amount(host, pos, |host, tx| handler.extract(host, tx, res, capped));
        self.absorb(pos, Some(identity), moved)
    }
}

/// UniversalCable.java:73-79 and BufferedResourceTransmitter.java:204-210 commit only positive pulls.
fn pull_amount(
    host: &mut dyn ServerHost,
    pos: [i32; 3],
    extract: impl FnOnce(
        &mut dyn ServerHost,
        &mod_api::TransactionContext,
    ) -> Result<u32, mod_api::TransactionError<mod_api::Overanswered>>,
) -> i64 {
    #[derive(Debug)]
    enum PullAbort {
        Empty,
        Failed(mod_api::TransactionError<mod_api::Overanswered>),
    }
    match host.transaction(|host, tx| match extract(host, tx) {
        Ok(0) => Err(PullAbort::Empty),
        Ok(moved) => Ok(moved),
        Err(error) => Err(PullAbort::Failed(error)),
    }) {
        Ok(moved) => i64::from(moved),
        Err(mod_api::TransactionError::Aborted(PullAbort::Empty)) => 0,
        Err(mod_api::TransactionError::Aborted(PullAbort::Failed(error))) => {
            log::error!("mekanism: extract for transmitter at {pos:?}: {error:?}");
            0
        }
        Err(error) => {
            log::error!("mekanism: transmitter transaction at {pos:?}: {error:?}");
            0
        }
    }
}

impl Net {
    /// `DynamicNetwork.commit`: rebuild the acceptor index from the cells' bitsets, filling the
    /// per-cell ranges a conductor asks one side at a time.
    pub(crate) fn rebuild_acceptors(&mut self, cells: &[Cell], level: LevelRef) {
        self.acceptors.clear();
        for &id in &self.cells {
            let cell = &cells[id as usize];
            for side in 0..SIX {
                if cell.has_acceptor(side) {
                    self.acceptors.push(level, cell.pos(), side);
                }
            }
        }
    }
}
