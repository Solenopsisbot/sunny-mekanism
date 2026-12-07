// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Unit tests over small, hand-built transmitter networks: the paths Mekanism's own search finds on
//! them, its colour and side rules, the in-flight forecast, and the stack's geometry.
//!
//! Every expected number here is Mekanism's own: an A\* step costs `getCost()` of the transmitter
//! entered (1 for a tier whose speed is the ultimate tier's), the heuristic is Euclidean distance,
//! and a path is `[destination, last transmitter, …, start]`.

use super::*;
use crate::pathfinder::{SearchCtx, TransporterPathfinder};
use crate::stack::{NO_POS, Path, TransporterStack};
use crate::view::{AcceptorSite, DestChecker, Transporter, TransporterNetwork};
use mekanism_api::text::EnumColor;
use mekanism_inventory::transit::TransitRequest;
use mekanism_transmitters::Mode;
use mod_api::prelude::ItemsHost;
use mod_api::testing::FakeHost;
use mod_api::{
    BlockPos, DimensionKey, Direction, HostTransaction, Identifier, ItemResource, ItemStack,
    LevelRef, Overanswered, ResourceHandler, ServerHost, SnapshotJournal, TransactionContext,
    TransactionError, WorldEpoch,
};
use std::sync::{Arc, Mutex};

/// A level handle for the fake network.
fn level() -> LevelRef {
    LevelRef::new(WorldEpoch::new(1), DimensionKey::OVERWORLD)
}

/// The one item list every test uses, resolved through the process-wide registry table.
fn stone(host: &mut FakeHost) -> ItemResource {
    let id = Identifier::parse("minecraft:stone").expect("a valid id");
    crate::test_items::resolve(host);
    let key = host.item_key(&id).expect("resolved item");
    ItemResource::of(&ItemStack::new(key, 1).expect("one item"))
}

/// One transmitter of the fake network.
struct Tile {
    pos: i64,
    color: Option<EnumColor>,
    modes: [Mode; 6],
    cost: f64,
}

impl Tile {
    /// An uncoloured, fully connected transmitter of the ultimate tier (cost 1).
    fn line(x: i32, y: i32, z: i32) -> Self {
        Self {
            pos: BlockPos::new(x, y, z).pack(),
            color: None,
            modes: [Mode::Normal; 6],
            cost: 1.0,
        }
    }

    /// The same, with one side's mode set.
    fn mode(mut self, side: Direction, mode: Mode) -> Self {
        self.modes[side as usize] = mode;
        self
    }

    /// The same, in a colour.
    fn colored(mut self, color: EnumColor) -> Self {
        self.color = Some(color);
        self
    }

    /// The same, at a different cost per step.
    fn costing(mut self, cost: f64) -> Self {
        self.cost = cost;
        self
    }
}

impl Transporter for Tile {
    fn world_position_long(&self) -> i64 {
        self.pos
    }

    fn color(&self) -> Option<EnumColor> {
        self.color
    }

    fn connection_type(&self, side: Direction) -> Mode {
        self.modes[side as usize]
    }

    fn cost(&self) -> f64 {
        self.cost
    }
}

/// The slots of a fake acceptor.
#[derive(Default)]
struct Slots {
    slots: Mutex<Vec<(Option<ItemResource>, u32, u32)>>,
}

impl SnapshotJournal for Slots {
    type Snapshot = Vec<(Option<ItemResource>, u32, u32)>;

    fn create_snapshot(&self) -> Self::Snapshot {
        self.slots.lock().unwrap().clone()
    }

    fn revert_to_snapshot(&self, snapshot: Self::Snapshot) {
        *self.slots.lock().unwrap() = snapshot;
    }
}

/// An acceptor's item handler: one slot per entry, with its own capacity.
struct Handler {
    slots: Arc<Slots>,
}

impl Handler {
    fn new(slots: Vec<(u32, u32)>) -> Arc<Self> {
        Arc::new(Self {
            slots: Arc::new(Slots {
                slots: Mutex::new(
                    slots
                        .into_iter()
                        .map(|(amount, capacity)| (None, amount, capacity))
                        .collect(),
                ),
            }),
        })
    }

    fn filled(item: &ItemResource, amount: u32, capacity: u32) -> Arc<Self> {
        Arc::new(Self {
            slots: Arc::new(Slots {
                slots: Mutex::new(vec![(Some(item.clone()), amount, capacity)]),
            }),
        })
    }
}

impl ResourceHandler<ItemResource> for Handler {
    fn size(&self, _host: &mut dyn ServerHost) -> usize {
        self.slots.slots.lock().unwrap().len()
    }

    fn resource(&self, _host: &mut dyn ServerHost, index: usize) -> Option<ItemResource> {
        self.slots.slots.lock().unwrap()[index].0.clone()
    }

    fn amount(&self, _host: &mut dyn ServerHost, index: usize) -> u64 {
        u64::from(self.slots.slots.lock().unwrap()[index].1)
    }

    fn capacity(
        &self,
        _host: &mut dyn ServerHost,
        index: usize,
        _resource: Option<&ItemResource>,
    ) -> u64 {
        u64::from(self.slots.slots.lock().unwrap()[index].2)
    }

    fn insert_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        self.slots
            .update_snapshots(host, tx)
            .map_err(|_| TransactionError::InvalidContext)?;
        let mut slots = self.slots.slots.lock().unwrap();
        let (stored, stored_amount, capacity) = &mut slots[index];
        if stored.as_ref().is_some_and(|stored| stored != resource) {
            return Ok(0);
        }
        let room = capacity.saturating_sub(*stored_amount);
        let accepted = amount.min(room);
        if accepted > 0 {
            *stored = Some(resource.clone());
            *stored_amount += accepted;
        }
        Ok(accepted)
    }

    fn extract_at(
        &self,
        host: &mut dyn ServerHost,
        tx: &TransactionContext,
        index: usize,
        resource: &ItemResource,
        amount: u32,
    ) -> Result<u32, TransactionError<Overanswered>> {
        self.slots
            .update_snapshots(host, tx)
            .map_err(|_| TransactionError::InvalidContext)?;
        let mut slots = self.slots.slots.lock().unwrap();
        let (stored, stored_amount, _) = &mut slots[index];
        if stored.as_ref() != Some(resource) {
            return Ok(0);
        }
        let removed = amount.min(*stored_amount);
        *stored_amount -= removed;
        if *stored_amount == 0 {
            *stored = None;
        }
        Ok(removed)
    }
}

/// One side of one acceptor position.
struct Site {
    pos: i64,
    side: Direction,
    handler: Arc<Handler>,
}

/// A hand-built transmitter network.
struct Net {
    tiles: Vec<Tile>,
    sites: Vec<Site>,
}

impl Net {
    fn new(tiles: Vec<Tile>, sites: Vec<Site>) -> Self {
        Self { tiles, sites }
    }
}

impl TransporterNetwork for Net {
    fn transmitter(&self, pos: i64) -> Option<&dyn Transporter> {
        self.tiles
            .iter()
            .find(|tile| tile.pos == pos)
            .map(|tile| tile as &dyn Transporter)
    }

    fn level(&self) -> LevelRef {
        level()
    }

    fn id(&self) -> mekanism_transmitters::NetId {
        0
    }

    fn visit_acceptors(
        &mut self,
        host: &mut dyn ServerHost,
        _color: Option<EnumColor>,
        visit: &mut dyn FnMut(&mut dyn ServerHost, AcceptorSite<'_>),
    ) {
        for site in &self.sites {
            visit(
                host,
                AcceptorSite {
                    pos: site.pos,
                    side: site.side,
                    handler: &*site.handler as &dyn ResourceHandler<ItemResource>,
                },
            );
        }
    }

    fn acceptor(
        &mut self,
        _host: &mut dyn ServerHost,
        pos: i64,
        side: Direction,
    ) -> Option<&dyn ResourceHandler<ItemResource>> {
        self.sites
            .iter()
            .find(|site| site.pos == pos && site.side == side)
            .map(|site| &*site.handler as &dyn ResourceHandler<ItemResource>)
    }
}

/// A destination checker that accepts exactly the listed (position, direction) pairs.
struct Accepts {
    open: Vec<(i64, Direction)>,
}

impl Accepts {
    fn at(entries: &[(i64, Direction)]) -> Self {
        Self {
            open: entries.to_vec(),
        }
    }
}

impl DestChecker for Accepts {
    fn can_insert(
        &self,
        _host: &mut dyn ServerHost,
        _level: LevelRef,
        pos: i64,
        side: Direction,
        _color: Option<EnumColor>,
        _item: Option<&ItemResource>,
        _amount: i32,
        _force: bool,
        _tx: &TransactionContext,
    ) -> bool {
        self.open.contains(&(pos, side))
    }
}

/// An acceptor at `pos` with room for `capacity` items, reached through `side`.
fn site(pos: i64, side: Direction, capacity: u32) -> Site {
    Site {
        pos,
        side,
        handler: Handler::new(vec![(0, capacity)]),
    }
}

/// A stack of `amount` of `item`, travelling from nowhere in particular.
fn stack_of(item: &ItemResource, amount: i32) -> TransporterStack {
    let mut stack = TransporterStack::new();
    stack.set_stack(item.clone(), amount);
    stack
}

/// Runs `get_new_base_path` inside a transaction that always rolls back.
#[allow(clippy::too_many_arguments)]
fn search(
    host: &mut FakeHost,
    net: &mut Net,
    accepts: &Accepts,
    paths: &mut TransporterPathfinder,
    start: i64,
    stack: &TransporterStack,
    request: &TransitRequest,
    min: i32,
) -> Option<Destination> {
    let mut answer = None;
    let _ = host.transaction(|host, tx| -> Result<(), ()> {
        let mut ctx = SearchCtx {
            host,
            level: level(),
            net,
            dest: accepts,
            tx,
        };
        answer = paths.get_new_base_path(&mut ctx, start, stack, request, min);
        Err(())
    });
    answer
}

/// Runs `get_idle_path` inside a transaction that always rolls back.
fn idle(
    host: &mut FakeHost,
    net: &mut Net,
    accepts: &Accepts,
    paths: &mut TransporterPathfinder,
    start: i64,
    stack: &mut TransporterStack,
) -> Option<IdlePathData> {
    let mut answer = None;
    let _ = host.transaction(|host, tx| -> Result<(), ()> {
        let mut ctx = SearchCtx {
            host,
            level: level(),
            net,
            dest: accepts,
            tx,
        };
        answer = paths.get_idle_path(&mut ctx, start, stack);
        Err(())
    });
    answer
}

/// `(0,0,0)` and friends, packed.
fn p(x: i32, y: i32, z: i32) -> i64 {
    BlockPos::new(x, y, z).pack()
}

#[test]
fn a_straight_line_costs_one_per_transmitter_and_arrives_at_the_far_end() {
    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let start = p(0, 0, 0);
    let dest = p(4, 0, 0);
    let mut net = Net::new(
        vec![
            Tile::line(0, 0, 0),
            Tile::line(1, 0, 0),
            Tile::line(2, 0, 0),
            Tile::line(3, 0, 0),
        ],
        vec![site(dest, Direction::East, 64)],
    );
    let accepts = Accepts::at(&[(dest, Direction::East)]);
    let mut paths = TransporterPathfinder::new();
    let stack = stack_of(&stone, 8);
    let request = TransitRequest::simple(stone.clone(), 8).unwrap();

    let destination = search(
        &mut host, &mut net, &accepts, &mut paths, start, &stack, &request, 0,
    )
    .expect("the line reaches the destination");

    // `[destination, last transmitter, …, start]`, and one unit of cost per transmitter entered
    // plus the distance the heuristic counted.
    assert_eq!(
        destination.path(),
        &[dest, p(3, 0, 0), p(2, 0, 0), p(1, 0, 0), start]
    );
    assert_eq!(destination.score(), 4.0);
    assert_eq!(destination.path_type(), Path::None);
    let response = destination.response().expect("a response");
    assert_eq!(response.sending_amount(), 8);
    // The path was cached for this start, destination and side.
    assert_eq!(paths.cache.len(0), 1);
}

#[test]
fn a_dearer_transmitter_is_routed_around() {
    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let start = p(0, 0, 0);
    let dest = p(1, 0, 2);
    // Two ways round: through the expensive tile at (1,0,0) or the cheap one at (0,0,1).
    let mut net = Net::new(
        vec![
            Tile::line(0, 0, 0),
            Tile::line(1, 0, 0).costing(10.0),
            Tile::line(0, 0, 1),
            Tile::line(1, 0, 1),
        ],
        vec![site(dest, Direction::South, 64)],
    );
    let accepts = Accepts::at(&[(dest, Direction::South)]);
    let mut paths = TransporterPathfinder::new();
    let stack = stack_of(&stone, 4);
    let request = TransitRequest::simple(stone.clone(), 4).unwrap();

    let destination = search(
        &mut host, &mut net, &accepts, &mut paths, start, &stack, &request, 0,
    )
    .expect("a path exists");
    assert_eq!(destination.path(), &[dest, p(1, 0, 1), p(0, 0, 1), start]);
    // 1 + 1 through the cheap tiles, plus the one step of heuristic left to the destination.
    assert_eq!(destination.score(), 3.0);
}

#[test]
fn two_routes_of_equal_cost_are_decided_by_the_search_not_by_chance() {
    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let start = p(0, 0, 0);
    let dest = p(1, 0, 2);
    let run = |paths: &mut TransporterPathfinder, host: &mut FakeHost| {
        let mut net = Net::new(
            vec![
                Tile::line(0, 0, 0),
                Tile::line(1, 0, 0),
                Tile::line(0, 0, 1),
                Tile::line(1, 0, 1),
            ],
            vec![site(dest, Direction::South, 64)],
        );
        let accepts = Accepts::at(&[(dest, Direction::South)]);
        let stack = stack_of(&stone, 4);
        let request = TransitRequest::simple(stone.clone(), 4).unwrap();
        search(host, &mut net, &accepts, paths, start, &stack, &request, 0)
            .expect("a path exists")
            .path()
            .to_vec()
    };
    let mut paths = TransporterPathfinder::new();
    let first = run(&mut paths, &mut host);
    let second = run(&mut paths, &mut host);
    assert_eq!(first, second);
    assert_eq!(first.len(), 4);
    assert_eq!(first[0], dest);
    assert_eq!(first[3], start);
    // Both routes cost the same, but they are not equally cheap to *find*: the stack enters
    // (0,0,1) one step from the destination's row, so its f score is 1 + √2 ≈ 2.41 against
    // (1,0,0)'s 1 + 2 = 3. It is expanded first, and `navMap` is written once (an equal tentative
    // cost never overwrites), so the path rounds the corner below the destination. This is
    // Mekanism's own answer: the expansion order, not a coin toss, decides it.
    assert_eq!(first, vec![dest, p(1, 0, 1), p(0, 0, 1), start]);
}

#[test]
fn a_transmitter_of_another_colour_cannot_be_entered() {
    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let start = p(0, 0, 0);
    let dest = p(2, 0, 0);
    let build = || {
        Net::new(
            vec![
                Tile::line(0, 0, 0),
                Tile::line(1, 0, 0).colored(EnumColor::Red),
            ],
            vec![site(dest, Direction::East, 64)],
        )
    };
    let accepts = Accepts::at(&[(dest, Direction::East)]);
    let request = TransitRequest::simple(stone.clone(), 1).unwrap();

    // An uncoloured stack may not enter a red transporter.
    let mut paths = TransporterPathfinder::new();
    let mut net = build();
    let stack = stack_of(&stone, 1);
    assert!(
        search(
            &mut host, &mut net, &accepts, &mut paths, start, &stack, &request, 0
        )
        .is_none(),
        "the red transmitter fences the line off"
    );

    // A red stack may, and a cached path across it is valid for it too.
    let mut paths = TransporterPathfinder::new();
    let mut net = build();
    let mut stack = stack_of(&stone, 1);
    stack.color = Some(EnumColor::Red);
    let destination = search(
        &mut host, &mut net, &accepts, &mut paths, start, &stack, &request, 0,
    )
    .expect("a red stack goes through");
    assert_eq!(destination.path(), &[dest, p(1, 0, 0), start]);
}

#[test]
fn the_last_side_must_be_able_to_send_not_just_connect() {
    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let start = p(0, 0, 0);
    let dest = p(1, 0, 0);
    let request = TransitRequest::simple(stone.clone(), 1).unwrap();
    let stack = stack_of(&stone, 1);
    let accepts = Accepts::at(&[(dest, Direction::East)]);

    for (mode, found) in [
        (Mode::Normal, true),
        (Mode::Push, true),
        (Mode::Pull, false),
    ] {
        let mut net = Net::new(
            vec![Tile::line(0, 0, 0).mode(Direction::East, mode)],
            vec![site(dest, Direction::East, 64)],
        );
        let mut paths = TransporterPathfinder::new();
        let destination = search(
            &mut host, &mut net, &accepts, &mut paths, start, &stack, &request, 0,
        );
        assert_eq!(
            destination.is_some(),
            found,
            "mode {mode:?} on the destination side"
        );
    }
}

#[test]
fn a_rejected_stack_goes_home_through_a_side_it_may_only_connect_to() {
    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let start = p(0, 0, 0);
    let home = p(1, 0, 0);
    // Pull on the home side: it cannot emit there, which a normal delivery requires.
    let mut net = Net::new(
        vec![Tile::line(0, 0, 0).mode(Direction::East, Mode::Pull)],
        vec![],
    );
    let accepts = Accepts::at(&[(home, Direction::East)]);
    let mut paths = TransporterPathfinder::new();
    let mut stack = stack_of(&stone, 3);
    stack.home_location = home;
    // The stack came out of the home block's west side, so `direction.opposite() == homeSide`.
    stack.home_side = Some(Direction::West);
    stack.original_location = home;

    let idle_path =
        idle(&mut host, &mut net, &accepts, &mut paths, start, &mut stack).expect("it can go home");
    assert_eq!(idle_path.path, vec![home, start]);
    assert_eq!(idle_path.kind, Path::Home);
}

#[test]
fn an_uncoloured_idle_stack_drifts_along_the_line_it_can_enter() {
    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let start = p(0, 0, 0);
    let mut net = Net::new(vec![Tile::line(0, 0, 0), Tile::line(1, 0, 0)], vec![]);
    let accepts = Accepts::at(&[]);
    let mut paths = TransporterPathfinder::new();
    let mut stack = stack_of(&stone, 2);

    let idle_path = idle(&mut host, &mut net, &accepts, &mut paths, start, &mut stack)
        .expect("there is somewhere to drift");
    // `createDestination` reverses the walked list, so the path is destination first.
    assert_eq!(idle_path.path, vec![p(1, 0, 0), start]);
    assert_eq!(idle_path.kind, Path::None);
    assert_eq!(stack.idle_dir, Some(Direction::East));

    // A lone transporter with one connection, the side the stack is closest to, has nowhere to
    // drift to: every other side is closed.
    let mut lone = Tile::line(0, 0, 0);
    for side in Direction::ALL {
        lone = lone.mode(side, Mode::None);
    }
    let mut net = Net::new(vec![lone.mode(Direction::Down, Mode::Normal)], vec![]);
    let mut stack = stack_of(&stone, 2);
    assert!(
        idle(&mut host, &mut net, &accepts, &mut paths, start, &mut stack).is_none(),
        "the only connection is the one the stack is closest to"
    );
}

#[test]
fn the_ledger_forecasts_room_that_in_flight_stacks_already_take() {
    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let level = level();
    let acceptor = p(1, 0, 0);
    let handler = Handler::filled(&stone, 56, 64);
    let mut manager = TransporterManager::new();
    let request = TransitRequest::simple(stone.clone(), 8).unwrap();

    let predicted = |host: &mut FakeHost, manager: &TransporterManager| {
        let mut answer = None;
        let _ = host.transaction(|host, tx| -> Result<(), ()> {
            answer = Some(manager.get_predicted_insert(
                host,
                level,
                acceptor,
                Direction::East,
                &*handler,
                &request,
                tx,
            ));
            Err(())
        });
        answer.expect("the simulation ran")
    };

    // Eight fit into the eight free slots while nothing is in flight.
    assert_eq!(predicted(&mut host, &manager).sending_amount(), 8);

    // A stack of eight already heading there fills them, so the forecast has no room left.
    let mut in_flight = stack_of(&stone, 8);
    host.transaction(|host, tx| -> Result<(), ()> {
        in_flight.set_path(
            host,
            &mut manager,
            level,
            vec![acceptor, p(0, 0, 0)],
            Path::Dest,
            Some(tx),
        );
        Ok(())
    })
    .unwrap();
    assert_eq!(manager.destinations(), 1);
    assert_eq!(manager.in_flight(level, acceptor), 1);
    assert!(predicted(&mut host, &manager).is_empty());

    // Once it is delivered the room is free again.
    host.transaction(|host, tx| -> Result<(), ()> {
        manager.remove(host, level, &in_flight, Some(tx));
        Ok(())
    })
    .unwrap();
    assert_eq!(manager.destinations(), 0);
    assert_eq!(predicted(&mut host, &manager).sending_amount(), 8);
}

#[test]
fn the_path_cache_is_dropped_when_its_network_changes() {
    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let start = p(0, 0, 0);
    let dest = p(1, 0, 0);
    let mut net = Net::new(
        vec![Tile::line(0, 0, 0)],
        vec![site(dest, Direction::East, 64)],
    );
    let accepts = Accepts::at(&[(dest, Direction::East)]);
    let mut paths = TransporterPathfinder::new();
    let stack = stack_of(&stone, 1);
    let request = TransitRequest::simple(stone.clone(), 1).unwrap();

    assert!(
        search(
            &mut host, &mut net, &accepts, &mut paths, start, &stack, &request, 0
        )
        .is_some()
    );
    assert_eq!(paths.cache.len(0), 1);
    // The second search answers from the cache: same path, same cost, no new entry.
    let second = search(
        &mut host, &mut net, &accepts, &mut paths, start, &stack, &request, 0,
    )
    .expect("cached");
    assert_eq!(second.path(), &[dest, start]);
    assert_eq!(paths.cache.len(0), 1);

    paths.on_network_changed([0]);
    assert_eq!(paths.cache.len(0), 0);
}

#[test]
fn stack_geometry_follows_the_path_and_the_java_quirks() {
    let mut stack = TransporterStack::new();
    // A path that turns a corner between the previous and the next transmitter.
    let (dest, last, here, before) = (p(5, 0, 0), p(4, 0, 0), p(3, 0, 0), p(3, 0, -1));
    stack.set_raw_path(vec![dest, last, here, before]);
    stack.set_raw_path_type(Some(Path::Dest));

    assert!(stack.has_path());
    assert_eq!(stack.dest(), Some(dest));
    assert_eq!(stack.next_at(here), last);
    assert_eq!(stack.prev_at(here), before);
    // Off the path: no next, and `indexOf(pos) + 1 == 0` makes the destination the previous one.
    assert_eq!(stack.next_at(p(9, 9, 9)), NO_POS);
    assert_eq!(stack.prev_at(p(9, 9, 9)), dest);
    // At the start of the walk the previous one is where it came from.
    stack.original_location = p(-1, 0, 0);
    assert_eq!(stack.prev_at(before), p(-1, 0, 0));
    // The side of the destination the last transmitter emits on: `last - dest` is west.
    assert_eq!(stack.side_of_dest(), Some(Direction::West));

    // Below half way a stack faces the way it came (here - before is south), at or above half way
    // the way it goes (last - here is east).
    stack.progress = 40;
    assert_eq!(stack.side_server(here), Direction::South);
    stack.progress = 60;
    assert_eq!(stack.side_server(here), Direction::East);
}

#[test]
fn a_stack_round_trips_through_its_wire_form_and_its_saved_compound() {
    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let mut stack = stack_of(&stone, 12);
    let pos = p(3, 0, 0);
    stack.color = Some(EnumColor::Pink);
    stack.progress = 40;
    stack.original_location = p(2, 0, 0);
    stack.set_raw_path(vec![p(4, 0, 0), pos, p(2, 0, 0)]);
    stack.set_raw_path_type(Some(Path::Dest));
    stack.update_for_pos(pos);

    let wire = stack.to_wire(&host);
    assert_eq!(wire.color, Some(EnumColor::Pink));
    assert_eq!(wire.progress, 40);
    assert_eq!(wire.path_type, Path::Dest);
    assert_eq!(wire.client_next, Some(p(4, 0, 0)));
    assert_eq!(wire.client_prev, Some(p(2, 0, 0)));
    assert_eq!(wire.item.amount, 12);

    let mut decoded = TransporterStack::new();
    decoded.apply_wire(&host, &wire);
    assert_eq!(decoded.color, Some(EnumColor::Pink));
    assert_eq!(decoded.progress, 40);
    assert_eq!(decoded.original_location, p(2, 0, 0));
    // The codec carries the client's neighbours, not the path itself, so they come back as sent.
    let again = decoded.to_wire(&host);
    assert_eq!(again.client_next, wire.client_next);
    assert_eq!(again.client_prev, wire.client_prev);
    assert_eq!(decoded.item_type(), Some(&stone));
    assert_eq!(decoded.size(), 12);

    // A zero progress decodes as five, the codec's own correction.
    let mut zero = wire.clone();
    zero.progress = 0;
    decoded.apply_wire(&host, &zero);
    assert_eq!(decoded.progress, 5);

    let mut saved = mod_api::Compound::new();
    stack.idle_dir = Some(Direction::East);
    stack.home_location = p(1, 0, 0);
    stack.home_side = Some(Direction::West);
    stack.write(&host, &mut saved);
    let read = TransporterStack::read(&host, &saved);
    assert_eq!(read.color, stack.color);
    assert_eq!(read.progress, stack.progress);
    assert_eq!(read.original_location, stack.original_location);
    assert_eq!(read.raw_path_type(), Some(Path::Dest));
    assert_eq!(read.idle_dir, Some(Direction::East));
    assert_eq!(read.home_location, p(1, 0, 0));
    assert_eq!(read.home_side, Some(Direction::West));
    assert_eq!(read.item_type(), Some(&stone));
    assert_eq!(read.size(), 12);
}

#[test]
fn an_insert_routes_the_request_and_puts_the_stack_in_transit() {
    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let machine = p(0, -1, 0);
    let here = p(0, 0, 0);
    let dest = p(2, 0, 0);
    // The tile the insert happens at is this transporter's own answers; the network holds the
    // tiles the search walks.
    let this = Tile::line(0, 0, 0);
    let mut net = Net::new(
        vec![Tile::line(0, 0, 0), Tile::line(1, 0, 0)],
        vec![site(dest, Direction::East, 64)],
    );
    let accepts = Accepts::at(&[(dest, Direction::East)]);
    let mut paths = TransporterPathfinder::new();
    let request = TransitRequest::simple(stone.clone(), 8).unwrap();
    let mut transit = Transit::new();

    let mut answer = None;
    let _ = host.transaction(|host, tx| -> Result<(), ()> {
        let mut insert = Insert {
            host,
            level: level(),
            net: &mut net,
            paths: &mut paths,
            dest: &accepts,
            tx,
            this: &this,
            color: None,
        };
        answer = Some(insert.pull_into(&mut transit, machine, &request, 1, None, None));
        Ok(())
    });

    let response = answer.expect("the insert ran");
    assert_eq!(response.sending_amount(), 8);
    assert_eq!(response.rejected(), 0);
    assert_eq!(transit.len(), 1);
    let stack = transit.stacks().next().expect("one stack in flight");
    assert_eq!(stack.path(), &[dest, p(1, 0, 0), here]);
    assert_eq!(stack.original_location, machine);
    // `createInsertStack`: the stack goes home to the block it came from, on the side it entered by
    // (the direction from the machine up to the transporter).
    assert_eq!(stack.home_location, machine);
    assert_eq!(stack.home_side, Some(Direction::Up));
    assert_eq!(stack.size(), 8);
    assert!(stack.initiated_path);

    // The client advances the same stack without a host.
    transit.advance_client(10);
    assert_eq!(transit.stacks().next().unwrap().progress, 10);
    transit.advance_client(100);
    assert_eq!(transit.stacks().next().unwrap().progress, 100);
}

#[test]
fn solving_a_recipe_rolls_back_even_when_it_finds_a_placement() {
    use mekanism_api::inventory::InventorySlot;
    use mekanism_inventory::slot::BasicInventorySlot;
    use mekanism_inventory::transit::ItemHandler;
    use mekanism_recipes::ingredient::{ItemStackIngredient, Selection};
    struct Placement(ItemHandler);
    impl RecipePlacementHelper<()> for Placement {
        fn item_handler(&self) -> &ItemHandler {
            &self.0
        }
        fn success(&self) {}
        fn error(&self) {
            panic!("valid recipe placement failed");
        }
        fn use_max_items(&self) -> bool {
            false
        }
    }
    let mut host = FakeHost::new();
    let item = stone(&mut host);
    let player = Handler::filled(&item, 5, 64);
    let placement = Placement(player.clone());
    let slot = BasicInventorySlot::at(None, 0, 0);
    let slots: Vec<Arc<dyn InventorySlot>> = vec![slot.clone()];
    let ingredient = ItemStackIngredient::new(1, Selection::One(item.item()), Vec::new()).unwrap();
    host.transaction(|host, tx| {
        let solution = RecipeIngredientResolver::solve_for(
            &placement,
            &[ingredient],
            &slots,
            host,
            tx,
            mekanism_api::AutomationType::Manual,
        );
        assert_eq!(solution.len(), 1);
        assert_eq!(solution[0].amount, 1);
        // RecipeIngredientResolver.java:44 opens the outer simulation without committing it.
        assert_eq!(player.amount(host, 0), 5);
        assert_eq!(slot.amount_as_long(), 0);
        Ok::<(), ()>(())
    })
    .unwrap();
}
