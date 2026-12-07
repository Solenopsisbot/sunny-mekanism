// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! A transporter's per-tick update: the stacks in flight
//! (`LogisticalTransporterBase.onUpdateServer`/`tickTransit`, and the `TransporterStack` methods
//! that move one along).
//!
//! Every server tick, each stack advances by the tier's speed (5, 10, 20 or 50 % of a block). At
//! 50 % one that is about to leave the transporter it is in re-checks that it still may — the
//! connection it needs could have been turned off, the next transporter removed, or the
//! destination filled up — and finds a new path if not. At 100 % it is handed to the next
//! transporter on its path, inserted into its destination, or given a new path from here.
//!
//! Tiles stay in package E6: the tile owns the [`Transit`], and everything that leaves the crate
//! goes through [`TransitSink`] — handing a stack to the next transporter, dropping it into the
//! world, telling clients it moved, and reading a sorter so a rejected stack can go home.

use mekanism_inventory::transit::{AdvancedTransportEjector, TransitRequest, TransitResponse};
use mod_api::{Direction, ITEMS, LevelRef, ServerHost, TransactionContext};

use crate::pathfinder::{SearchCtx, TransporterPathfinder};
use crate::stack::{self, Path, TransporterStack};
use crate::view::{DestChecker, TransporterNetwork};

/// What a transporter's tick does outside the crate.
pub trait TransitSink {
    /// Hands `stack` to the transporter at `pos`, entering at `progress`
    /// (`transmitter.entityEntering(stack, progress)`).
    fn enter(
        &mut self,
        host: &mut dyn ServerHost,
        pos: i64,
        stack: TransporterStack,
        progress: i32,
    );

    /// Drops `stack`'s items into the world here, offset by `offsets` within the block
    /// (`LogisticalTransporterBase#drop`'s `droppedItems.addDrop`).
    fn drop_stack(&mut self, stack: &TransporterStack, offsets: [i32; 3]);

    /// The block at `pos` as an advanced transport ejector, when it is one
    /// (`WorldUtils.getTileEntity(level, pos) instanceof IAdvancedTransportEjector`), so a stack
    /// that cannot reach its destination can be sent home
    /// (`TransitRequest.addToInventory`'s forced branch, `TransitRequest.java:100-102`).
    fn ejector(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: i64,
    ) -> Option<Box<dyn AdvancedTransportEjector>>;

    /// A stack changed, and the clients watching this transporter should be told
    /// (`needsSync`: Mekanism batches these into one packet per tick).
    fn sync(&mut self, stack_id: i32, stack: &TransporterStack);
}

/// Everything one tick of a transporter needs.
pub struct UpdateCtx<'a> {
    /// The host the transfers run on.
    pub host: &'a mut dyn ServerHost,
    /// The level it is in.
    pub level: LevelRef,
    /// The network the transporter belongs to.
    pub net: &'a mut dyn TransporterNetwork,
    /// The path cache, in-flight ledger and search maps.
    pub paths: &'a mut TransporterPathfinder,
    /// Mekanism's `TransporterUtils.canInsert`.
    pub dest: &'a dyn DestChecker,
    /// The tier's speed, in percent of a block per tick (`TransporterTier.getSpeed`).
    pub speed: i32,
    /// This transporter's packed position.
    pub pos: i64,
    /// What the tick does outside the crate.
    pub sink: &'a mut dyn TransitSink,
    /// The transaction the whole tick runs in.
    pub tx: &'a TransactionContext,
}

/// What became of a stack that reached its destination (`tickTransit`'s destination branch).
enum Delivery {
    /// Everything was accepted (`response.getRejected() == 0`).
    All,
    /// Part of it was accepted; the rest stays on the stack.
    Remaining,
    /// None of it was accepted.
    None,
}

/// The stacks one transporter holds in flight (`LogisticalTransporterBase.transit`).
///
/// Java keeps them in an `Int2ObjectOpenHashMap` keyed by a per-tile id; the port keeps the same
/// ids in increasing order. See `PORTING.md`: the iteration order differs from fastutil's int-hash
/// order, which can only change which of two stacks entering one acceptor in the same tick goes
/// first.
#[derive(Default)]
pub struct Transit {
    /// The stacks, by id.
    stacks: std::collections::BTreeMap<i32, TransporterStack>,
    /// The id the next stack added gets (`nextId`).
    next_id: i32,
    /// The ids visited this tick, reused.
    visiting: Vec<i32>,
}

impl Transit {
    /// An empty transit list (`new Int2ObjectOpenHashMap`).
    pub fn new() -> Self {
        Self::default()
    }

    /// How many stacks are in flight.
    pub fn len(&self) -> usize {
        self.stacks.len()
    }

    /// Whether nothing is in flight.
    pub fn is_empty(&self) -> bool {
        self.stacks.is_empty()
    }

    /// Every stack in flight, in the order the tick visits them (`getTransit`).
    pub fn stacks(&self) -> impl Iterator<Item = &TransporterStack> {
        self.stacks.values()
    }

    /// Every stack in flight with its id, to save them (`write`).
    pub fn numbered(&self) -> impl Iterator<Item = (i32, &TransporterStack)> {
        self.stacks.iter().map(|(id, stack)| (*id, stack))
    }

    /// One stack, by id.
    pub fn get(&self, id: i32) -> Option<&TransporterStack> {
        self.stacks.get(&id)
    }

    /// One stack, by id, to change.
    pub fn get_mut(&mut self, id: i32) -> Option<&mut TransporterStack> {
        self.stacks.get_mut(&id)
    }

    /// Adds a stack under its saved id (`addStack`), for one read from a compound.
    pub fn add(&mut self, id: i32, stack: TransporterStack) {
        self.stacks.insert(id, stack);
    }

    /// Adds a stack under a fresh id and answers it (`addStack(nextId++, stack)`).
    pub fn push(&mut self, stack: TransporterStack) -> i32 {
        let id = self.next_id;
        self.next_id = id.wrapping_add(1);
        self.stacks.insert(id, stack);
        id
    }

    /// Forgets a stack (`deleteStack`).
    pub fn remove(&mut self, id: i32) -> Option<TransporterStack> {
        self.stacks.remove(&id)
    }

    /// `LogisticalTransporterBase.onUpdateClient`: advance every stack by `speed`, capped at 100.
    ///
    /// Runs on the render thread with no host: the client only needs the progress and the side its
    /// neighbours came from, which the wire form carried.
    pub fn advance_client(&mut self, speed: i32) {
        for stack in self.stacks.values_mut() {
            stack.progress = (stack.progress + speed).min(100);
        }
    }

    /// `remove`/`onWorldSeparate`: release what the ledger predicted for these stacks and forget
    /// them, for a transporter that is going away.
    pub fn forget(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        manager: &mut crate::manager::TransporterManager,
        tx: Option<&TransactionContext>,
    ) {
        for stack in self.stacks.values() {
            manager.remove(host, level, stack, tx);
        }
        self.stacks.clear();
    }

    /// `preRemoveSideEffects`: drop every stack into the world here, unless the block is only being
    /// upgraded.
    pub fn drop_all(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        paths: &mut TransporterPathfinder,
        sink: &mut dyn TransitSink,
        tx: &TransactionContext,
        pos: i64,
    ) {
        let mut stacks = std::mem::take(&mut self.stacks);
        for stack in stacks.values_mut() {
            drop_stack(host, level, paths, sink, tx, pos, stack);
        }
    }

    /// Lets every stack advance by one tick (`tickTransit`).
    ///
    /// The caller runs this inside a transaction (`Transaction.openRoot`); a stack that moves to
    /// another transporter leaves this one, a stack that arrives nowhere is dropped into the world,
    /// and one with no path left is handed to the idle search.
    pub fn update(&mut self, ctx: &mut UpdateCtx<'_>) {
        if self.stacks.is_empty() {
            return;
        }
        let UpdateCtx {
            host,
            level,
            net,
            paths,
            dest,
            speed,
            pos,
            sink,
            tx,
        } = ctx;
        let host: &mut dyn ServerHost = *host;
        let level = *level;
        let speed = *speed;
        let pos = *pos;
        let net: &mut dyn TransporterNetwork = *net;
        let paths: &mut TransporterPathfinder = paths;
        let dest: &dyn DestChecker = *dest;
        let sink: &mut dyn TransitSink = *sink;
        let tx: &TransactionContext = tx;

        self.visiting.clear();
        self.visiting.extend(self.stacks.keys().copied());

        for index in 0..self.visiting.len() {
            let stack_id = self.visiting[index];
            let Some(slot) = self.stacks.get_mut(&stack_id) else {
                continue;
            };
            let mut stack = std::mem::take(slot);

            if !stack.initiated_path {
                // A stack with no path yet gets one, or it is dropped into the world.
                let kept = !stack.is_empty()
                    && recalculate(
                        host,
                        level,
                        net,
                        paths,
                        dest,
                        sink,
                        tx,
                        pos,
                        stack_id,
                        &mut stack,
                        stack::NO_POS,
                    );
                if kept {
                    *slot = stack;
                } else {
                    self.stacks.remove(&stack_id);
                }
                continue;
            }

            let prev_progress = stack.progress;
            stack.progress += speed;
            if stack.progress >= 100 {
                let mut prev_set = stack::NO_POS;
                if stack.has_path() {
                    if stack.dest() == Some(pos) {
                        // A path that starts here means the stack is already at its destination.
                        self.stacks.remove(&stack_id);
                        continue;
                    }
                    let next = stack.next_at(pos);
                    if next != stack::NO_POS {
                        if !stack.is_final_at(pos) {
                            // Hand it to the next transporter, if that one still takes it.
                            let side = stack.side_server(pos);
                            if stack.can_insert_to_transporter(
                                net.transmitter(next),
                                side,
                                net.transmitter(pos),
                            ) {
                                sink.enter(host, next, stack, prev_progress % 100);
                                self.stacks.remove(&stack_id);
                                continue;
                            }
                            prev_set = next;
                        } else if stack.path_type().has_target() {
                            match deliver(host, level, net, paths, sink, tx, pos, &mut stack, next)
                            {
                                Delivery::All => {
                                    self.stacks.remove(&stack_id);
                                    continue;
                                }
                                Delivery::Remaining | Delivery::None => prev_set = next,
                            }
                        }
                    }
                }
                if !recalculate(
                    host, level, net, paths, dest, sink, tx, pos, stack_id, &mut stack, prev_set,
                ) {
                    self.stacks.remove(&stack_id);
                    continue;
                }
                stack.progress = if prev_set == stack::NO_POS { 50 } else { 0 };
                *slot = stack;
            } else if prev_progress < 50 && stack.progress >= 50 {
                // Halfway: check that leaving this transporter is still possible.
                if recheck(host, level, net, dest, tx, pos, &stack)
                    && !recalculate(
                        host,
                        level,
                        net,
                        paths,
                        dest,
                        sink,
                        tx,
                        pos,
                        stack_id,
                        &mut stack,
                        stack::NO_POS,
                    )
                {
                    self.stacks.remove(&stack_id);
                    continue;
                }
                *slot = stack;
            } else {
                *slot = stack;
            }
        }
    }
}

/// Everything inserting into a transporter needs (`LogisticalTransporterBase.insert`).
///
/// One value per call, so the four lookups it makes (the host, the network, the search and the
/// destination checker) are named once. The caller runs it inside a transaction: the stack it
/// pushes into the [`Transit`] exists only if that transaction commits, which the tile arranges by
/// keeping its transit list journaled (`docs/networks.md` §2.11).
pub struct Insert<'a> {
    /// The host the search simulates on.
    pub host: &'a mut dyn ServerHost,
    /// The level the network lives in.
    pub level: LevelRef,
    /// The network.
    pub net: &'a mut dyn TransporterNetwork,
    /// The path cache, ledger and search maps.
    pub paths: &'a mut TransporterPathfinder,
    /// Mekanism's `TransporterUtils.canInsert`.
    pub dest: &'a dyn DestChecker,
    /// The transaction the insert is nested in.
    pub tx: &'a TransactionContext,
    /// The transporter the items are entering.
    pub this: &'a dyn crate::view::Transporter,
    /// The colour the stack travels in (`insert`'s `color` argument).
    pub color: Option<mekanism_api::text::EnumColor>,
}

impl Insert<'_> {
    /// Takes `request` into `transit` from the block at `from_pos`
    /// (`insert` + `insertUnchecked`), answering what was routable.
    ///
    /// The stack goes home again if nothing accepts it: its home is the block it came from, on the
    /// side it entered by, exactly as `createInsertStack` records it.
    pub fn pull_into(
        &mut self,
        transit: &mut Transit,
        from_pos: i64,
        request: &TransitRequest,
        min: i32,
        outputter: Option<&dyn AdvancedTransportEjector>,
        outputter_transmitter: Option<&dyn crate::view::Transporter>,
    ) -> TransitResponse {
        let Insert {
            host,
            level,
            net,
            paths,
            dest,
            tx,
            this,
            color,
        } = self;
        let host: &mut dyn ServerHost = *host;
        let level = *level;
        let net: &mut dyn TransporterNetwork = *net;
        let paths: &mut TransporterPathfinder = paths;
        let dest: &dyn DestChecker = *dest;
        let tx: &TransactionContext = tx;
        let this: &dyn crate::view::Transporter = *this;
        let color = *color;

        let here = this.world_position_long();
        // `from` is the direction from the outputter to this transporter.
        let Some(from) = stack::side_difference(here, from_pos) else {
            return TransitResponse::empty();
        };
        // `canReceiveFrom(from.getOpposite())`: the side facing the outputter must accept.
        let entry = from.opposite();
        if !this.can_connect(entry) || !this.connection_type(entry).can_accept() {
            return TransitResponse::empty();
        }
        let mut in_flight = TransporterStack::new();
        in_flight.original_location = from_pos;
        in_flight.home_location = from_pos;
        in_flight.home_side = Some(from);
        in_flight.color = color;
        if !in_flight.can_insert_to_transporter(Some(this), from, outputter_transmitter) {
            return TransitResponse::empty();
        }
        let destination = {
            let mut search = SearchCtx {
                host,
                level,
                net,
                dest,
                tx,
            };
            match outputter.filter(|ejector| ejector.round_robin()) {
                Some(ejector) => {
                    paths.get_new_rr_path(&mut search, here, &in_flight, request, ejector, min)
                }
                None => paths.get_new_base_path(&mut search, here, &in_flight, request, min),
            }
        };
        let Some(destination) = destination else {
            return TransitResponse::empty();
        };
        let response = destination.response_or_empty();
        if response.is_empty() {
            return response;
        }
        in_flight.idle_dir = None;
        let path = destination.path().to_vec();
        in_flight.set_path(host, &mut paths.manager, level, path, Path::Dest, Some(tx));
        in_flight.initiated_path = true;
        if let Some(item) = response.item_type().cloned() {
            in_flight.set_stack(item, response.sending_amount());
        }
        transit.push(in_flight);
        response
    }
}

/// Gives the stack a new path, drops it if there is none, and answers whether it is still in flight
/// (`LogisticalTransporterBase#recalculate`).
#[allow(clippy::too_many_arguments)]
fn recalculate(
    host: &mut dyn ServerHost,
    level: LevelRef,
    net: &mut dyn TransporterNetwork,
    paths: &mut TransporterPathfinder,
    dest: &dyn DestChecker,
    sink: &mut dyn TransitSink,
    tx: &TransactionContext,
    pos: i64,
    stack_id: i32,
    stack: &mut TransporterStack,
    from: i64,
) -> bool {
    let request = stack
        .item_type()
        .cloned()
        .and_then(|item| TransitRequest::simple(item, stack.size()));
    let mut no_path = stack.path_type() == Path::None;
    if !no_path {
        let destination = {
            let mut search = SearchCtx {
                host,
                level,
                net,
                dest,
                tx,
            };
            request
                .as_ref()
                .and_then(|request| paths.get_new_base_path(&mut search, pos, stack, request, 0))
        };
        match destination {
            Some(destination) => {
                stack.idle_dir = None;
                stack.set_path(
                    host,
                    &mut paths.manager,
                    level,
                    destination.path().to_vec(),
                    Path::Dest,
                    Some(tx),
                );
                stack.initiated_path = true;
            }
            None => no_path = true,
        }
    }
    if no_path {
        let idle = {
            let mut search = SearchCtx {
                host,
                level,
                net,
                dest,
                tx,
            };
            paths.get_idle_path(&mut search, pos, stack)
        };
        match idle {
            Some(idle) => {
                if idle.kind.is_home() {
                    stack.idle_dir = None;
                }
                stack.set_path(
                    host,
                    &mut paths.manager,
                    level,
                    idle.path,
                    idle.kind,
                    Some(tx),
                );
                stack.original_location = pos;
                stack.initiated_path = true;
            }
            None => {
                drop_stack(host, level, paths, sink, tx, pos, stack);
                return false;
            }
        }
    }
    sink.sync(stack_id, stack);
    if from != stack::NO_POS {
        stack.original_location = from;
    }
    true
}

/// Whether a stack that is halfway through this transporter must be re-checked
/// (`tickTransit`'s `tryRecalculate`).
#[allow(clippy::too_many_arguments)]
fn recheck(
    host: &mut dyn ServerHost,
    level: LevelRef,
    net: &dyn TransporterNetwork,
    dest: &dyn DestChecker,
    tx: &TransactionContext,
    pos: i64,
    stack: &TransporterStack,
) -> bool {
    if stack.is_final_at(pos) {
        let path_type = stack.path_type();
        if path_type.has_target() {
            let Some(dest_pos) = stack.dest() else {
                return true;
            };
            let side = stack.side_server(pos);
            let mode = net_mode(net, pos, side);
            return !mode.can_send_to()
                || !dest.can_insert(
                    host,
                    level,
                    dest_pos,
                    side,
                    stack.color,
                    stack.item_type(),
                    stack.size(),
                    path_type.is_home(),
                    tx,
                );
        }
        // Recalculate idles once they reach their destination.
        return true;
    }
    let next_pos = stack.next_at(pos);
    if next_pos == stack::NO_POS {
        return true;
    }
    let next_side = TransporterStack::side_to(pos, next_pos);
    let next_transmitter = net.transmitter(next_pos);
    if next_transmitter.is_none() && stack.path_type() == Path::None && stack.path().len() == 2 {
        // Idling in a single-length line: only recalculate when the side cannot send at all.
        return !net_mode(net, pos, next_side).can_send_to();
    }
    !stack.can_insert_to_transporter(next_transmitter, next_side, net.transmitter(pos))
}

/// The mode of the transporter at `pos` on `side`, or `NONE` when it is gone.
fn net_mode(
    net: &dyn TransporterNetwork,
    pos: i64,
    side: Direction,
) -> mekanism_transmitters::Mode {
    net.transmitter(pos)
        .map_or(mekanism_transmitters::Mode::None, |transporter| {
            transporter.connection_type(side)
        })
}

/// Inserts a stack that has reached its destination (`tickTransit`'s destination branch).
///
/// A home delivery goes through the destination's own `sendHome` when it is a sorter, and through
/// its plain item handler otherwise; whatever is not accepted stays on the stack for a fresh path.
#[allow(clippy::too_many_arguments)]
fn deliver(
    host: &mut dyn ServerHost,
    level: LevelRef,
    net: &mut dyn TransporterNetwork,
    paths: &mut TransporterPathfinder,
    sink: &mut dyn TransitSink,
    tx: &TransactionContext,
    pos: i64,
    stack: &mut TransporterStack,
    dest_pos: i64,
) -> Delivery {
    let home = stack.path_type().is_home();
    let side = stack.side_server(pos).opposite();
    let Some(request) = stack
        .item_type()
        .cloned()
        .and_then(|item| TransitRequest::simple(item, stack.size()))
    else {
        return Delivery::None;
    };
    let mut response = TransitResponse::empty();
    if home && let Some(ejector) = sink.ejector(host, level, dest_pos) {
        response = ejector.send_home(host, &request, tx);
    } else if let Some(handler) = net.acceptor(host, dest_pos, side) {
        response = request.add_to_inventory(host, Some(handler), 0);
    } else if home {
        // A home delivery falls back to the neighbour's own handler when the network's acceptor
        // index no longer has one (`getFallbackCapForSide`): `side` is the acceptor's own, which is
        // the side Java asks the capability on.
        let at = mod_api::BlockPos::unpack(dest_pos);
        if let Some(handler) = level.capability(host, &ITEMS, [at.x, at.y, at.z], Some(side)) {
            response = request.add_to_inventory(host, Some(&*handler), 0);
        }
    }
    if response.is_empty() {
        return Delivery::None;
    }
    let rejected = response.rejected();
    if rejected == 0 {
        // Everything arrived; the ledger no longer predicts it.
        paths.manager.remove(host, level, stack, Some(tx));
        return Delivery::All;
    }
    let item = stack
        .item_type()
        .cloned()
        .expect("a stack being delivered carries an item");
    stack.set_stack(item, rejected);
    Delivery::Remaining
}

/// Drops a stack's items into the world through the sink (`LogisticalTransporterBase#drop`).
#[allow(clippy::too_many_arguments)]
fn drop_stack(
    host: &mut dyn ServerHost,
    level: LevelRef,
    paths: &mut TransporterPathfinder,
    sink: &mut dyn TransitSink,
    tx: &TransactionContext,
    pos: i64,
    stack: &mut TransporterStack,
) {
    if stack.is_empty() {
        return;
    }
    let mut offsets = [0, 0, 0];
    if stack.has_path() {
        let side = stack.side_server(pos);
        let [x, y, z] = mekanism_util::transporter::stack_position(side, stack.progress, 0.0);
        offsets = [x.floor() as i32, y.floor() as i32, z.floor() as i32];
    }
    paths.manager.remove(host, level, stack, Some(tx));
    sink.drop_stack(stack, offsets);
}

#[cfg(test)]
mod id_tests {
    use super::*;

    #[test]
    fn adding_an_existing_id_replaces_its_stack() {
        // LogisticalTransporterBase.java:437–443, 538: put/remove by id, nextId++ on entry.
        let mut transit = Transit {
            next_id: i32::MAX,
            ..Default::default()
        };
        let id = transit.push(TransporterStack::new());
        assert_eq!(id, i32::MAX);
        let mut replacement = TransporterStack::new();
        replacement.progress = 35;
        transit.add(id, replacement);
        assert_eq!(transit.len(), 1);
        assert_eq!(transit.remove(id).unwrap().progress, 35);
        assert_eq!(transit.push(TransporterStack::new()), i32::MIN);
    }
}
