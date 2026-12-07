// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TransporterPathfinder`: where a stack can go, and the A\* that gets it there.
//!
//! A destination search has two halves. The first walks the network's acceptors and asks each one
//! how much of the request it could really take right now, given everything already in flight
//! ([`TransporterManager`]); a position's sides that answer the same thing become one
//! [`AcceptorData`]. The second finds a path to each of them: a cached one when the network has not
//! changed since the last search, otherwise an A\* over the network's transmitters
//! ([`Pathfinder`]), whose step cost is each transmitter's speed ([`Transporter::cost`]) and whose
//! heuristic is the Euclidean distance to the destination. The results are sorted by score and
//! then by length, and the first one wins.
//!
//! Costs, bounds and the order everything is examined in are Mekanism's own, including the
//! fastutil iteration order of the open set ([`super::fastutil::LongSet`]), because that order is
//! what breaks ties between two equally cheap paths.

use mekanism_helpers::SidedBlockPos;
use mekanism_inventory::transit::{AdvancedTransportEjector, TransitRequest, TransitResponse};
use mekanism_transmitters::NetId;
use mod_api::{BlockPos, Direction, ItemResource, LevelRef, ServerHost};

use crate::cache::{CachedPath, PathfinderCache};
use crate::fastutil::LongSet;
use crate::manager::TransporterManager;
use crate::stack::{self, Path, TransporterStack};
use crate::view::{AcceptorSite, DestChecker, Transporter, TransporterNetwork};

/// One acceptor position and the sides of it that answered the same
/// (`InventoryNetwork.AcceptorData`).
pub struct AcceptorData {
    /// The packed acceptor position.
    pub pos: i64,
    /// The response the request got there (`getResponse`).
    pub response: TransitResponse,
    /// The acceptor's sides, opposite to the network's, that answered that way (`getSides`).
    pub sides: Vec<Direction>,
}

/// Where a stack can go and what it carries there (`TransporterPathfinder.Destination`).
pub struct Destination {
    /// The packed positions to walk, destination first (`path`).
    path: Vec<i64>,
    /// What the destination accepted (`response`).
    response: Option<TransitResponse>,
    /// The A\* score of the path (`score`).
    score: f64,
    /// Where the path leads (`pathType`), `Path.NONE` until an idle search sets it.
    path_type: Path,
}

impl Destination {
    /// A destination from a cached path (`Destination(CachedPath, response)`).
    pub fn cached(path: &CachedPath, response: Option<TransitResponse>) -> Self {
        Self {
            path: path.path.clone(),
            response,
            score: path.cost,
            path_type: Path::None,
        }
    }

    /// A destination from a path and its score (`Destination(path, response, gScore)`).
    pub fn new(path: Vec<i64>, response: Option<TransitResponse>, score: f64) -> Self {
        Self {
            path,
            response,
            score,
            path_type: Path::None,
        }
    }

    /// Sets where the path leads (`setPathType`).
    pub fn set_path_type(&mut self, kind: Path) -> &mut Self {
        self.path_type = kind;
        self
    }

    /// What the destination accepted (`getResponse`).
    pub const fn response(&self) -> Option<&TransitResponse> {
        self.response.as_ref()
    }

    /// What the destination accepted, or an empty response (`getResponseOrEmpty`).
    pub fn response_or_empty(&self) -> TransitResponse {
        self.response.clone().unwrap_or_else(TransitResponse::empty)
    }

    /// Where the path leads (`getPathType`).
    pub const fn path_type(&self) -> Path {
        self.path_type
    }

    /// The packed positions to walk, destination first (`getPath`).
    pub fn path(&self) -> &[i64] {
        &self.path
    }

    /// The A\* score (`score`), which is what destinations are ordered by.
    pub const fn score(&self) -> f64 {
        self.score
    }
}

impl PartialEq for Destination {
    /// `Destination#equals`: the same path.
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
    }
}

impl Eq for Destination {}

/// `Destination#compareTo`: by score, then by how short the path is.
impl Ord for Destination {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        if self.score < other.score {
            std::cmp::Ordering::Less
        } else if self.score > other.score {
            std::cmp::Ordering::Greater
        } else {
            self.path.len().cmp(&other.path.len())
        }
    }
}

impl PartialOrd for Destination {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Where an idle stack drifts to (`TransporterPathfinder.IdlePathData`).
pub struct IdlePathData {
    /// The packed positions it drifts through.
    pub path: Vec<i64>,
    /// Whether it is heading home (`Path.HOME`) or just idling (`Path.NONE`).
    pub kind: Path,
}

/// What a search needs of the world: the host its transactions run on, the level, the network, the
/// destination checker and the caller's transaction.
pub struct SearchCtx<'a> {
    /// The host the search simulates on.
    pub host: &'a mut dyn ServerHost,
    /// The level the network lives in (`start.getLevel()`).
    pub level: LevelRef,
    /// The network, for its transmitters and its acceptors.
    pub net: &'a mut dyn TransporterNetwork,
    /// Mekanism's `TransporterUtils.canInsert`.
    pub dest: &'a dyn DestChecker,
    /// The transaction the search is nested in.
    pub tx: &'a mod_api::TransactionContext,
}

/// The search's reusable collections (`TransporterPathfinder`'s per-call maps, kept between calls).
///
/// One A\* run per destination, so a busy network would otherwise allocate five maps and two sets
/// per destination per search. Clearing keeps the capacity, so a warm search allocates nothing.
#[derive(Default)]
pub struct SearchScratch {
    /// The nodes still to expand (`openSet`), in fastutil's iteration order.
    open: LongSet,
    /// The nodes already expanded (`closedSet`).
    closed: LongSet,
    /// Which node each node was reached from (`navMap`).
    nav: std::collections::HashMap<i64, i64>,
    /// The cost so far to each node (`gScore`).
    g_score: std::collections::HashMap<i64, f64>,
    /// `gScore` plus the heuristic (`fScore`).
    f_score: std::collections::HashMap<i64, f64>,
}

impl SearchScratch {
    /// Empty collections, ready for a search.
    fn clear(&mut self) {
        self.open.clear();
        self.closed.clear();
        self.nav.clear();
        self.g_score.clear();
        self.f_score.clear();
    }
}

/// The A\* over a network's transmitters (`TransporterPathfinder.Pathfinder`).
///
/// One is created per destination it searches for; the maps and sets it walks live in the
/// caller's [`SearchScratch`] so that a search allocates only the path it answers with.
pub struct Pathfinder<'a> {
    /// The packed position the search starts at.
    start: i64,
    /// The packed position of the destination.
    final_node: i64,
    /// The stack being routed, for its colour and home position.
    stack: &'a TransporterStack,
    /// What is being routed (`dataType`).
    item: Option<ItemResource>,
    /// How much of it (`dataAmount`).
    amount: i32,
    /// Whether this is a home delivery (`returningHome`), which may enter through a pull side.
    returning_home: bool,
    /// The side the last transmitter emits on (`side`).
    side: Option<Direction>,
    /// The path from the last transmitter back to the start (`results`).
    results: Vec<i64>,
    /// `gScore` plus the heuristic at the last transmitter (`finalScore`).
    final_score: f64,
}

impl<'a> Pathfinder<'a> {
    /// A search from `start` to `final_node` carrying `item` × `amount`
    /// (`new Pathfinder(network, world, finalNode, start, stack, dataType, dataAmount, returningHome, checker)`),
    /// with `checker` asked about the destination by [`find`](Self::find).
    pub fn new(
        final_node: i64,
        start: i64,
        stack: &'a TransporterStack,
        item: Option<ItemResource>,
        amount: i32,
        returning_home: bool,
    ) -> Self {
        Self {
            start,
            final_node,
            stack,
            item,
            amount,
            // `returningHome && transportStack.homeLocation == finalNodeLong`: returning home only
            // counts as such when the destination really is the stack's home.
            returning_home: returning_home && stack.home_location == final_node,
            side: None,
            results: Vec::new(),
            final_score: 0.0,
        }
    }

    /// Runs the search (`find`), answering whether a path was found.
    pub fn find(&mut self, ctx: &mut SearchCtx<'_>, scratch: &mut SearchScratch) -> bool {
        scratch.clear();
        self.results.clear();
        let SearchCtx {
            host,
            level,
            net,
            dest,
            tx,
        } = ctx;
        let host: &mut dyn ServerHost = *host;
        let net: &dyn TransporterNetwork = *net;
        let dest: &dyn DestChecker = *dest;
        let start = self.start;
        let final_node = self.final_node;
        scratch.open.add(start);
        scratch.g_score.insert(start, 0.0);
        // `gScore + estimate`, with gScore starting at zero it is just the estimate.
        let total_distance = distance(start, final_node);
        scratch.f_score.insert(start, total_distance);
        let mut has_valid_direction = false;
        let start_transmitter = net.transmitter(start);
        for direction in Direction::ALL {
            let neighbor = stack::relative_pos(start, direction);
            let neighbor_transmitter = net.transmitter(neighbor);
            if self.stack.can_insert_to_transporter(
                neighbor_transmitter,
                direction,
                start_transmitter,
            ) {
                // The stack can go on from here: there is a real search to do.
                has_valid_direction = true;
                break;
            } else if self.is_valid_destination(
                host,
                *level,
                dest,
                tx,
                scratch,
                start,
                start_transmitter,
                direction,
                neighbor,
            ) {
                // The destination is next to where the stack already is: that is the best path.
                return true;
            }
        }
        if !has_valid_direction {
            return false;
        }
        // If the blocks are very close together, allow for path finding up to four blocks away.
        let max_search_distance = (2.0 * total_distance).max(4.0);
        while !scratch.open.is_empty() {
            // The open set's first minimum in fastutil's iteration order wins a tie, which is what
            // decides between two equally cheap paths.
            let mut current = i64::MAX;
            let mut lowest_f = 0.0;
            for node in scratch.open.iter() {
                if current == i64::MAX
                    || scratch.f_score.get(&node).copied().unwrap_or(0.0) < lowest_f
                {
                    current = node;
                    lowest_f = scratch.f_score.get(&node).copied().unwrap_or(0.0);
                }
            }
            if current == i64::MAX {
                break;
            }
            scratch.open.remove(current);
            scratch.closed.add(current);
            if distance(start, current) > max_search_distance {
                // Too far to keep considering: see whether another, slightly dearer, path is valid.
                continue;
            }
            let current_transmitter = net.transmitter(current);
            let current_score = scratch.g_score.get(&current).copied().unwrap_or(0.0);
            for direction in Direction::ALL {
                let neighbor = stack::relative_pos(current, direction);
                let neighbor_transmitter = net.transmitter(neighbor);
                if self.stack.can_insert_to_transporter(
                    neighbor_transmitter,
                    direction,
                    current_transmitter,
                ) {
                    let Some(neighbor_transmitter) = neighbor_transmitter else {
                        continue;
                    };
                    let tentative_g = current_score + neighbor_transmitter.cost();
                    if scratch.closed.contains(neighbor)
                        && tentative_g >= scratch.g_score.get(&neighbor).copied().unwrap_or(0.0)
                    {
                        continue;
                    }
                    if !scratch.open.contains(neighbor)
                        || tentative_g < scratch.g_score.get(&neighbor).copied().unwrap_or(0.0)
                    {
                        scratch.nav.insert(neighbor, current);
                        scratch.g_score.insert(neighbor, tentative_g);
                        // The g score plus the estimate is the final score.
                        scratch
                            .f_score
                            .insert(neighbor, tentative_g + distance(neighbor, final_node));
                        scratch.open.add(neighbor);
                    }
                } else if self.is_valid_destination(
                    host,
                    *level,
                    dest,
                    tx,
                    scratch,
                    current,
                    current_transmitter,
                    direction,
                    neighbor,
                ) {
                    return true;
                }
            }
        }
        false
    }

    /// Whether `neighbor` is the destination, this transmitter can emit to it (`direction`), and the
    /// destination accepts what the stack carries (`isValidDestination`).
    ///
    /// When it is, the path and the side are set from here and the search stops.
    #[allow(clippy::too_many_arguments)]
    fn is_valid_destination(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        dest: &dyn DestChecker,
        tx: &mod_api::TransactionContext,
        scratch: &SearchScratch,
        current: i64,
        current_transporter: Option<&dyn Transporter>,
        direction: Direction,
        neighbor: i64,
    ) -> bool {
        let Some(current_transporter) = current_transporter else {
            return false;
        };
        if neighbor != self.final_node {
            return false;
        }
        if !dest.can_insert(
            host,
            level,
            neighbor,
            direction,
            self.stack.color,
            self.item.as_ref(),
            self.amount,
            self.returning_home,
            tx,
        ) {
            return false;
        }
        let valid = if self.returning_home {
            // Back home it may connect (pull included) rather than emit, but not through the side
            // it left by, or it would bounce.
            Some(direction.opposite()) == self.stack.home_side
                && current_transporter.can_connect(direction)
        } else if current_transporter.can_emit_to(direction) {
            // Anywhere else it must be able to push, and not into its own home on the side it came
            // from.
            self.final_node != self.stack.home_location
                || Some(direction.opposite()) != self.stack.home_side
        } else {
            false
        };
        if !valid {
            return false;
        }
        self.side = Some(direction);
        self.results.clear();
        self.reconstruct(&scratch.nav, current);
        self.final_score = scratch.g_score.get(&current).copied().unwrap_or(0.0)
            + distance(current, self.final_node);
        true
    }

    /// Walks `navMap` back from `next_node` to the start (`reconstructPath`).
    fn reconstruct(&mut self, nav: &std::collections::HashMap<i64, i64>, mut next_node: i64) {
        loop {
            self.results.push(next_node);
            match nav.get(&next_node) {
                Some(parent) if *parent != stack::NO_POS => next_node = *parent,
                _ => return,
            }
        }
    }

    /// Whether a path was found (`hasPath`).
    pub fn has_path(&self) -> bool {
        !self.results.is_empty()
    }

    /// The path, destination first (`getPath`).
    pub fn path(&self) -> Vec<i64> {
        let mut path = Vec::with_capacity(self.results.len() + 1);
        path.push(self.final_node);
        path.extend_from_slice(&self.results);
        path
    }

    /// The score of the path found (`getFinalScore`).
    pub const fn final_score(&self) -> f64 {
        self.final_score
    }

    /// The side the last transmitter emits on (`getSide`).
    pub const fn side(&self) -> Option<Direction> {
        self.side
    }
}

/// `WorldUtils.distanceBetween` on packed positions.
pub fn distance(from: i64, to: i64) -> f64 {
    mekanism_util::world::distance_between(BlockPos::unpack(from), BlockPos::unpack(to))
}

/// Whether every transmitter on a path accepts the stack's colour (`TransporterPathfinder.checkPath`).
///
/// The first entry is the destination block, not a transmitter, so the walk starts after it.
pub fn check_path(net: &dyn TransporterNetwork, path: &[i64], stack: &TransporterStack) -> bool {
    for pos in path.iter().skip(1) {
        let Some(transporter) = net.transmitter(*pos) else {
            return false;
        };
        if let Some(color) = transporter.color()
            && Some(color) != stack.color
        {
            return false;
        }
    }
    true
}

/// Whether two acceptor responses are the same one, as Java's `HashMap<TransitResponse, …>` groups
/// them: the record's value equality reads its item, its amount and its slot data. The slot data is
/// a handle, and every response of one request for one item shares it, so item and amount decide.
fn same_response(left: &TransitResponse, right: &TransitResponse) -> bool {
    left.item_type() == right.item_type() && left.sending_amount() == right.sending_amount()
}

/// Where stacks go: the path cache, the in-flight ledger and the reused search maps
/// (`TransporterPathfinder`, whose methods are all static in Java).
pub struct TransporterPathfinder {
    /// The paths already found, per network ([`PathfinderCache`]).
    pub cache: PathfinderCache,
    /// The stacks in flight, per destination ([`TransporterManager`]).
    pub manager: TransporterManager,
    /// The maps and sets the A\* walks, kept between searches.
    scratch: SearchScratch,
}

impl Default for TransporterPathfinder {
    fn default() -> Self {
        Self::new()
    }
}

impl TransporterPathfinder {
    /// A calculator with an empty cache and ledger.
    pub fn new() -> Self {
        Self {
            cache: PathfinderCache::new(),
            manager: TransporterManager::new(),
            scratch: SearchScratch::default(),
        }
    }

    /// Forgets the cached paths of networks that committed or deregistered
    /// (`PathfinderCache.onChanged`); package E5's `Net::dirty().acceptors` and vanished `NetId`s
    /// are the signal.
    pub fn on_network_changed(&mut self, networks: impl IntoIterator<Item = NetId>) {
        self.cache.on_changed(networks);
    }

    /// Forgets every cached path and every stack in flight (`PathfinderCache.reset`,
    /// `TransporterManager.reset`), for a level that unloaded.
    pub fn reset(&mut self) {
        self.cache.reset();
        self.manager.reset();
    }

    /// The destinations the request can reach, cheapest first (`getPaths`).
    pub fn get_paths(
        &mut self,
        ctx: &mut SearchCtx<'_>,
        start: i64,
        stack: &TransporterStack,
        request: &TransitRequest,
        min: i32,
    ) -> Vec<Destination> {
        let net_id = ctx.net.id();
        let candidates = self.calculate_acceptors(ctx, stack, request);
        let mut paths: Vec<Destination> = Vec::new();
        let mut groups: Vec<AcceptorData> = Vec::new();
        for (pos, side, response) in candidates {
            // A side whose cached path no longer only crosses transporters of the stack's colour is
            // dropped before its response is even considered (`InventoryNetwork.calculateAcceptors`).
            if let Some(cached) = self.cache.get_single(net_id, start, pos, side)
                && !check_path(ctx.net, &cached.path, stack)
            {
                continue;
            }
            // InventoryNetwork.java:57-68,90-108 groups equal responses within one position.
            match groups
                .iter_mut()
                .find(|data| data.pos == pos && same_response(&data.response, &response))
            {
                Some(data) => data.sides.push(side),
                None => groups.push(AcceptorData {
                    pos,
                    response,
                    sides: vec![side],
                }),
            }
        }
        for data in groups {
            let response = data.response;
            if response.sending_amount() < min {
                continue;
            }
            let dest = data.pos;
            if let Some(cached) = self
                .cache
                .get(net_id, start, dest, data.sides.iter().copied())
                && check_path(ctx.net, &cached.path, stack)
            {
                paths.push(Destination::cached(cached, Some(response)));
                continue;
            }
            let mut pathfinder = Pathfinder::new(
                dest,
                start,
                stack,
                response.item_type().cloned(),
                response.sending_amount(),
                false,
            );
            if pathfinder.find(ctx, &mut self.scratch) {
                let cached = self.cache.add(
                    net_id,
                    start,
                    dest,
                    pathfinder.side(),
                    pathfinder.path(),
                    pathfinder.final_score(),
                );
                paths.push(Destination::cached(&cached, Some(response)));
            }
        }
        paths.sort();
        paths
    }

    /// The candidate acceptor sides of the network, with what each could take (`calculateAcceptors`).
    ///
    /// A position's home side is skipped when the stack would bounce straight back, and every site
    /// is asked what it could take *after* the stacks already heading there.
    fn calculate_acceptors(
        &self,
        ctx: &mut SearchCtx<'_>,
        stack: &TransporterStack,
        request: &TransitRequest,
    ) -> Vec<(i64, Direction, TransitResponse)> {
        let SearchCtx {
            host,
            level,
            net,
            tx,
            ..
        } = ctx;
        let host: &mut dyn ServerHost = *host;
        let level = *level;
        let tx: &mod_api::TransactionContext = tx;
        let manager = &self.manager;
        let mut out: Vec<(i64, Direction, TransitResponse)> = Vec::new();
        net.visit_acceptors(host, stack.color, &mut |host, site: AcceptorSite<'_>| {
            let pos = site.pos;
            let side = site.side;
            // `site.side` is the transmitter's side (what `AcceptorData.sides` and the path cache
            // store); `acceptor_face` is the acceptor's own face, which Java's `InventoryNetwork`
            // holds as the acceptor-map key (`InventoryNetwork.java:69-98`).
            let acceptor_face = side.opposite();
            // Skip the spot where the stack is coming from (`InventoryNetwork.java:70`).
            if pos == stack.home_location && stack.home_side == Some(acceptor_face) {
                return;
            }
            // `InventoryNetwork.java:81-89`: a face whose ejection settings require a strict input
            // colour that is not this stack's is not a destination at all, so its handler is not
            // even asked what fits.
            if let Some(probe) = crate::view::acceptor_probe()
                && let Some(colour) = probe.strict_input_colour(host, level, pos, acceptor_face)
                && Some(colour) != stack.color
            {
                return;
            }
            let response = manager.get_predicted_insert(
                host,
                level,
                pos,
                acceptor_face,
                site.handler,
                request,
                tx,
            );
            if response.is_empty() {
                return;
            }
            out.push((pos, side, response));
        });
        out
    }

    /// The best destination for the request, if any (`getNewBasePath`).
    pub fn get_new_base_path(
        &mut self,
        ctx: &mut SearchCtx<'_>,
        start: i64,
        stack: &TransporterStack,
        request: &TransitRequest,
        min: i32,
    ) -> Option<Destination> {
        self.get_paths(ctx, start, stack, request, min)
            .into_iter()
            .next()
    }

    /// The destination a round-robin ejector should use (`getNewRRPath`).
    ///
    /// With more than one destination, the one after the previously used target is taken, so a
    /// machine with `roundRobin` spreads its items over its neighbours.
    pub fn get_new_rr_path(
        &mut self,
        ctx: &mut SearchCtx<'_>,
        start: i64,
        stack: &TransporterStack,
        request: &TransitRequest,
        outputter: &dyn AdvancedTransportEjector,
        min: i32,
    ) -> Option<Destination> {
        let destinations = self.get_paths(ctx, start, stack, request, min);
        let count = destinations.len();
        if count == 0 {
            return None;
        }
        if count > 1
            && let Some(target) = outputter.round_robin_target()
        {
            // With more than one destination and a stored "next" target, find the one that matches.
            for index in 0..count {
                let destination = &destinations[index];
                let path = destination.path();
                let Some(&pos) = path.first() else {
                    continue;
                };
                if target.pos == pos
                    && path.len() > 1
                    && mekanism_helpers::side_difference(path[1], pos) == Some(target.side)
                {
                    // Mark the following destination as the next target. Doing it this way rather
                    // than clearing it keeps the position when more targets appear later.
                    let next = if index == count - 1 {
                        SidedBlockPos::from_path(destinations[0].path())
                    } else {
                        SidedBlockPos::from_path(destinations[index + 1].path())
                    };
                    outputter.set_round_robin_target(next);
                    return Some(
                        destinations
                            .into_iter()
                            .nth(index)
                            .expect("the index is in range"),
                    );
                }
            }
            // The target is gone (broken or filled up): fall through and restart at the first.
        }
        outputter.set_round_robin_target(SidedBlockPos::from_path(destinations[1 % count].path()));
        destinations.into_iter().next()
    }

    /// Where an idle stack drifts to (`getIdlePath`): home when it has a home it can reach, else one
    /// step along a free connection so it visibly moves instead of sitting still.
    pub fn get_idle_path(
        &mut self,
        ctx: &mut SearchCtx<'_>,
        start: i64,
        stack: &mut TransporterStack,
    ) -> Option<IdlePathData> {
        if stack.home_location != stack::NO_POS {
            // Idling on the base stack: find the way back to where the stack came from.
            let some_item = stack.item_type().cloned();
            let mut pathfinder = Pathfinder::new(
                stack.home_location,
                start,
                stack,
                some_item,
                stack.size(),
                true,
            );
            if pathfinder.find(ctx, &mut self.scratch) {
                return Some(IdlePathData {
                    path: pathfinder.path(),
                    kind: Path::Home,
                });
            }
            stack.home_location = stack::NO_POS;
            stack.home_side = None;
        }
        let mut idle = IdlePath::new(start, stack);
        let destination = idle.find(ctx, self)?;
        Some(IdlePathData {
            path: destination.path,
            kind: destination.path_type,
        })
    }
}

/// The synthetic path an idle stack drifts along (`TransporterPathfinder.IdlePath`).
///
/// It is not a search: the stack keeps moving in the direction it was already going (or the first
/// direction it can enter) for as long as the transporters accept it, so a player sees it travel
/// to the end of its line instead of hovering.
struct IdlePath<'a> {
    start: i64,
    stack: &'a mut TransporterStack,
}

impl<'a> IdlePath<'a> {
    fn new(start: i64, stack: &'a mut TransporterStack) -> Self {
        Self { start, stack }
    }

    fn find(
        &mut self,
        ctx: &mut SearchCtx<'_>,
        calc: &mut TransporterPathfinder,
    ) -> Option<Destination> {
        let start = self.start;
        let mut path = vec![start];
        if let Some(idle_dir) = self.stack.idle_dir {
            let net: &dyn TransporterNetwork = ctx.net;
            let start_transmitter = net.transmitter(start);
            let transmitter = net.transmitter(stack::relative_pos(start, idle_dir));
            if self
                .stack
                .can_insert_to_transporter(transmitter, idle_dir, start_transmitter)
            {
                self.loop_side(&mut path, idle_dir, start_transmitter, net);
                return Some(create_destination(path));
            }
            // The remembered direction no longer works: see whether the stack can go anywhere
            // real instead of idling.
            let has_start = start_transmitter.is_some();
            let request = self
                .stack
                .item_type()
                .cloned()
                .and_then(|item| TransitRequest::simple(item, self.stack.size()));
            if has_start
                && let Some(request) = request
                && let Some(mut new_path) =
                    calc.get_new_base_path(ctx, start, self.stack, &request, 0)
                && new_path.response().is_some()
            {
                self.stack.idle_dir = None;
                new_path.set_path_type(Path::Dest);
                return Some(new_path);
            }
        }
        self.get_destination(ctx, path)
    }

    /// Where to drift when the remembered direction does not work (`getDestination`).
    fn get_destination(
        &mut self,
        ctx: &mut SearchCtx<'_>,
        mut path: Vec<i64>,
    ) -> Option<Destination> {
        let net: &dyn TransporterNetwork = ctx.net;
        let start_transmitter = net.transmitter(self.start);
        let new_side = self.find_side(net, start_transmitter);
        let Some(new_side) = new_side else {
            let start_transmitter = start_transmitter?;
            // Use the idle direction, or the side of the current path we are closest to, as the
            // one to leave out: if that is the only connection there is nothing to do.
            let side_closest = self
                .stack
                .idle_dir
                .unwrap_or_else(|| self.stack.side(start_transmitter, false));
            for side in Direction::ALL {
                if side == side_closest {
                    continue;
                }
                if start_transmitter.connection_type(side).can_connect() {
                    self.stack.idle_dir = Some(side);
                    path.push(stack::relative_pos(self.start, side));
                    return Some(create_destination(path));
                }
            }
            return None;
        };
        self.stack.idle_dir = Some(new_side);
        self.loop_side(&mut path, new_side, start_transmitter, net);
        Some(create_destination(path))
    }

    /// Extends the path along `side` for as long as each transporter accepts it (`loopSide`).
    fn loop_side(
        &self,
        path: &mut Vec<i64>,
        side: Direction,
        start_transmitter: Option<&dyn Transporter>,
        net: &dyn TransporterNetwork,
    ) {
        let mut last_transmitter = start_transmitter;
        let mut pos = stack::relative_pos(self.start, side);
        let mut transmitter = net.transmitter(pos);
        while self
            .stack
            .can_insert_to_transporter(transmitter, side, last_transmitter)
        {
            last_transmitter = transmitter;
            path.push(pos);
            pos = stack::relative_pos(pos, side);
            transmitter = net.transmitter(pos);
        }
    }

    /// The first side the stack could drift into (`findSide`): in `Direction` order, avoiding the
    /// way it came when it has an idle direction, and taking that side last.
    fn find_side(
        &self,
        net: &dyn TransporterNetwork,
        start_transmitter: Option<&dyn Transporter>,
    ) -> Option<Direction> {
        let can = |side: Direction| {
            self.stack.can_insert_to_transporter(
                net.transmitter(stack::relative_pos(self.start, side)),
                side,
                start_transmitter,
            )
        };
        let Some(idle_dir) = self.stack.idle_dir else {
            return Direction::ALL.into_iter().find(|side| can(*side));
        };
        let opposite = idle_dir.opposite();
        for side in Direction::ALL {
            if side != opposite && can(side) {
                return Some(side);
            }
        }
        can(opposite).then_some(opposite)
    }
}

/// `IdlePath#createDestination`: the walked positions reversed, which is the path order
/// (destination first) the rest of the tick expects.
fn create_destination(mut path: Vec<i64>) -> Destination {
    path.reverse();
    Destination::new(path, None, 0.0)
}
