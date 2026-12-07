// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The joined behaviour: this crate's tiles pulling from a chest, the path E7 finds, the stack
//! travelling it, and the destination taking it — on a real (fake) level's item capabilities.
//!
//! Every expected number is Mekanism's own: an ultimate transporter pulls 64 items and travels 50
//! progress points a tick (two ticks a block, entering the next transporter at half progress), and a
//! pull that leaves its source restarts the retry clock at `TICKS_PER_HALF_SECOND`.

use super::*;
use crate::cell::{DiversionControl, TransmitterState};
use crate::kind::TransmitterType;
use mekanism_api::tier::BaseTier;
use mekanism_transmitters::side_bit;
use mod_api::prelude::ItemsHost;
use mod_api::testing::FakeHost;
use mod_api::{Capability, ITEMS, Identifier, ItemStack};

/// A harness's acceptor lookup: the level's item capability asked afresh on every poll.
///
/// `FakeHost` has no capability cache — `level_register_capability_listener` is unimplemented there
/// (sunrise #7746; #7764 makes it answer none) — so the test drives the adapter with a source of its
/// own, which is exactly the seam [`set_handlers`] exists for. The handler is kept because the level
/// lends it by value (`LevelRef::capability`) while the adapter is handed a borrow.
struct Direct {
    level: LevelRef,
    kept: HashMap<([i32; 3], usize), Capability<dyn ResourceHandler<ItemResource>>>,
}

impl Direct {
    fn new(level: LevelRef) -> Box<Self> {
        Box::new(Self {
            level,
            kept: HashMap::new(),
        })
    }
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

/// Installs the harness's acceptor lookups and forms a fresh level runtime (`set_handlers`).
fn wire(level: LevelRef) {
    forget_level(level);
    set_handlers(level, Direct::new(level), Direct::new(level));
}

/// The one item every test moves, resolved through the process-wide registry table.
///
/// The fake's item table is fixed by the first `resolve_items` of the process, so a later call
/// reports the ids the table already lacks instead of adding them; a refusal is logged and the
/// lookup that follows names the missing item.
fn stone(host: &mut FakeHost) -> ItemResource {
    let id = Identifier::parse("minecraft:stone").expect("a valid id");
    if let Err(errors) = host.registries.resolve_items([id.clone()]) {
        eprintln!("transporter test items did not resolve: {errors:?}");
    }
    let key = host.item_key(&id).expect("resolved item");
    ItemResource::of(&ItemStack::new(key, 1).expect("one item"))
}

/// A chest at `at` holding `amount` of `item`, with one slot that holds `limit`.
fn chest(host: &mut FakeHost, at: [i32; 3], item: &ItemResource, amount: u32, limit: u32) {
    host.level.set_block(at, "minecraft:chest");
    let entity = host.level.block_entity(at);
    entity.with_items(1);
    let slots = entity.items.as_mut().expect("one slot");
    slots.limit = limit;
    slots.slots[0] = item.to_stack(amount);
}

/// How many of `item` the chest at `at` holds.
fn count(host: &FakeHost, at: [i32; 3], id: &str) -> u32 {
    host.level
        .block_entity_at(at)
        .and_then(|entity| entity.items.as_ref())
        .map_or(0, |items| items.count(id))
}

/// How much room the chest at `at` has left in its one slot.
fn spare(host: &FakeHost, at: [i32; 3], id: &str) -> u32 {
    host.level
        .block_entity_at(at)
        .and_then(|entity| entity.items.as_ref())
        .map_or(0, |items| items.limit - items.count(id))
}

/// A logistical transporter of `tier`, uncoloured or `colour`, joined to the level's registry.
fn place(nets: &mut LevelNets, at: [i32; 3], tier: BaseTier, colour: Option<EnumColor>) {
    let mut state = TransmitterState::new(TransmitterType::LogisticalTransporter, tier);
    state.colour = colour;
    nets.join(at, state, None);
}

/// Publishes the links the connection pass would between two neighbouring transmitters.
///
/// `FakeHost` implements no `LevelChunksBackend`, so `refresh_connections` cannot ask
/// `Level.isLoaded` about a neighbour and never records anything; the fixture publishes the two
/// bitsets the pass would (`LevelNetworks::set_links`/`set_acceptors`), and every capability the
/// search and the delivery ask for is still polled for real.
fn link(nets: &mut LevelNets, a: [i32; 3], a_side: usize, b: [i32; 3], b_side: usize) {
    for (pos, side) in [(a, a_side), (b, b_side)] {
        let links = nets.nets.cell(pos).expect("a cell").links();
        nets.nets.set_links(pos, links | side_bit(side));
    }
}

/// Publishes the acceptor bit the connection pass would on `side` of the transmitter at `pos`.
fn accept(nets: &mut LevelNets, pos: [i32; 3], side: usize) {
    let acceptors = nets.nets.cell(pos).expect("a cell").acceptors();
    nets.nets.set_acceptors(pos, acceptors | side_bit(side));
}

/// The line three tests use: a source chest at (0,0,0), transporters at (1,0,0), (2,0,0) and
/// (3,0,0), a destination chest at (4,0,0), and the puller's west side taking from the source.
const SOURCE: [i32; 3] = [0, 0, 0];
const FIRST: [i32; 3] = [1, 0, 0];
const SECOND: [i32; 3] = [2, 0, 0];
const THIRD: [i32; 3] = [3, 0, 0];
const DEST: [i32; 3] = [4, 0, 0];
/// `Direction::West`, `Transmitter`'s side index for the source chest.
const WEST: usize = 4;
/// `Direction::East`.
const EAST: usize = 5;

/// Builds the line, joining the three transporters into one network and giving the last one the
/// destination chest as its acceptor.
fn line(nets: &mut LevelNets) {
    place(nets, FIRST, BaseTier::Ultimate, None);
    place(nets, SECOND, BaseTier::Ultimate, None);
    place(nets, THIRD, BaseTier::Ultimate, None);
    nets.state_mut(FIRST)
        .expect("the puller")
        .set_mode(WEST, Mode::Pull);
    link(nets, FIRST, EAST, SECOND, WEST);
    link(nets, SECOND, EAST, THIRD, WEST);
    accept(nets, THIRD, EAST);
}

/// Forms the networks the links describe (`TransmitterNetworkRegistry.onTick`).
fn settle(nets: &mut LevelNets, host: &mut dyn ServerHost) {
    nets.nets.tick(host);
}

/// One server tick of every transmitter in `positions`, as the level ticks its tiles.
fn step_all(nets: &mut LevelNets, host: &mut dyn ServerHost, positions: &[[i32; 3]]) {
    for &pos in positions {
        server_tick(nets, host, pos);
    }
}

/// One server tick of every transmitter on the line, as the level ticks its tiles.
fn step(nets: &mut LevelNets, host: &mut dyn ServerHost) {
    step_all(nets, host, &[FIRST, SECOND, THIRD]);
}

#[test]
fn a_stack_pulled_from_a_chest_arrives_at_the_destination_chest() {
    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let level = host.level.level();
    chest(&mut host, SOURCE, &stone, 64, 64);
    chest(&mut host, DEST, &stone, 0, 64);
    let mut nets = LevelNets::new(level);
    wire(level);
    line(&mut nets);
    settle(&mut nets, &mut host);

    // `tryPull`: an ultimate transporter takes `getPullAmount()` = 64 in one go, and the stack is
    // in flight the moment the pull's transaction commits.
    step(&mut nets, &mut host);
    assert_eq!(
        count(&host, SOURCE, "minecraft:stone"),
        0,
        "the pull took all 64"
    );
    assert_eq!(
        count(&host, DEST, "minecraft:stone"),
        0,
        "nothing has arrived yet"
    );
    assert!(!is_idle(level, FIRST), "the puller holds a stack");
    assert!(is_idle(level, SECOND), "the middle one does not yet");

    // 50 progress points a tick: two ticks a block, entering each next transporter halfway.
    for _ in 0..4 {
        step(&mut nets, &mut host);
    }
    assert_eq!(
        count(&host, DEST, "minecraft:stone"),
        64,
        "the destination took the stack"
    );
    assert_eq!(
        count(&host, SOURCE, "minecraft:stone"),
        0,
        "and the source is still empty"
    );
    assert!(
        is_idle(level, FIRST) && is_idle(level, THIRD),
        "nothing is left in flight"
    );
}

#[test]
fn a_colour_mismatched_path_is_refused() {
    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let level = host.level.level();
    chest(&mut host, SOURCE, &stone, 8, 64);
    chest(&mut host, DEST, &stone, 0, 64);
    let mut nets = LevelNets::new(level);
    wire(level);
    line(&mut nets);
    // The middle transmitter is red. An uncoloured one links to it as Mekanism allows
    // (`isValidTransmitterBasic`: either colour being none is compatible), so the line is one
    // network and the refusal has to come from the stack's own colour.
    nets.state_mut(SECOND).expect("the middle tile").colour = Some(EnumColor::Red);
    settle(&mut nets, &mut host);

    // The puller is uncoloured, so its stack is uncoloured, and a red transmitter refuses it.
    step(&mut nets, &mut host);
    // A refused pull grows the retry backoff: `delayCount++`, then
    // `delay = min(2 * TICKS_PER_SECOND, (int) Math.exp(delayCount))` = 2 after the first one.
    let puller = nets.state(FIRST).expect("the puller");
    assert_eq!(puller.pull_backoff, 1);
    assert_eq!(puller.pull_delay, 2);
    assert_eq!(
        count(&host, SOURCE, "minecraft:stone"),
        8,
        "the source keeps its items"
    );
    assert_eq!(
        count(&host, DEST, "minecraft:stone"),
        0,
        "nothing crossed the red tile"
    );
    assert!(is_idle(level, FIRST), "nothing was taken into the network");

    // Colour the puller red too: the same world, the same path, and now it goes.
    nets.set_colour(FIRST, Some(EnumColor::Red));
    // Six ticks: the two the refusal's backoff has left (`delay` = 2), the third tick's pull of all
    // eight items, and then three blocks at 50 progress a tick — the delivery lands on the sixth.
    for _ in 0..6 {
        step(&mut nets, &mut host);
    }
    assert_eq!(
        count(&host, DEST, "minecraft:stone"),
        8,
        "a red stack crosses a red tile"
    );
    assert_eq!(
        count(&host, SOURCE, "minecraft:stone"),
        0,
        "and the source is drained"
    );
}

#[test]
fn a_stack_that_finds_its_destination_full_bounces_back_home() {
    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let level = host.level.level();
    chest(&mut host, SOURCE, &stone, 8, 64);
    // One slot of two, one item in it: the forecast sees one item of room.
    chest(&mut host, DEST, &stone, 1, 2);
    let mut nets = LevelNets::new(level);
    wire(level);
    line(&mut nets);
    settle(&mut nets, &mut host);

    step(&mut nets, &mut host);
    assert_eq!(
        count(&host, SOURCE, "minecraft:stone"),
        7,
        "one item went into transit"
    );
    assert_eq!(
        spare(&host, DEST, "minecraft:stone"),
        1,
        "the room the route was found for"
    );

    // A machine filling its last slot before the stack lands: the delivery is refused whole.
    host.level
        .block_entity(DEST)
        .items
        .as_mut()
        .expect("one slot")
        .slots[0] = stone.to_stack(2);
    assert_eq!(spare(&host, DEST, "minecraft:stone"), 0, "no room left");

    // `tickTransit` rejects it, finds no new destination, and the idle search sends it home
    // (`Path.HOME`), where the fallback capability takes it back in — the pull side is not an
    // acceptor, so the network's index has no handler there.
    for _ in 0..10 {
        step(&mut nets, &mut host);
    }
    assert_eq!(
        count(&host, DEST, "minecraft:stone"),
        2,
        "the destination never took it"
    );
    assert_eq!(
        count(&host, SOURCE, "minecraft:stone"),
        8,
        "the source has it back"
    );
    assert!(is_idle(level, FIRST) && is_idle(level, SECOND) && is_idle(level, THIRD));
}

/// A probe a test installs instead of the core's: it answers one strict input colour per
/// `(level, position, acceptor_face)`, which is all `InventoryNetwork.java:81-89` and
/// `TransporterUtils.java:91-97` read of the acceptor.
///
/// The port's probe is process-wide (the core installs it at startup), so this one is installed
/// once and entries are scoped by [`StrictColourGuard`] and placed on disjoint coordinates so
/// parallel tests never collide.
struct StrictColours {
    colours: std::sync::Mutex<Vec<(LevelRef, i64, Direction, EnumColor)>>,
}

impl mekanism_transporter::AcceptorProbe for StrictColours {
    fn strict_input_colour(
        &self,
        _host: &mut dyn ServerHost,
        level: LevelRef,
        pos: i64,
        side: Direction,
    ) -> Option<EnumColor> {
        self.colours
            .lock()
            .expect("strict colours poisoned")
            .iter()
            .find(|(at, entry, face, _)| *at == level && *entry == pos && *face == side)
            .map(|(_, _, _, colour)| *colour)
    }

    fn ejector(
        &self,
        _host: &mut dyn ServerHost,
        _level: LevelRef,
        _pos: i64,
    ) -> Option<Box<dyn mekanism_inventory::transit::AdvancedTransportEjector>> {
        None
    }
}

/// Removes a test's strict-input-colour entry on drop so it never leaks into later tests.
struct StrictColourGuard {
    probe: &'static StrictColours,
    entry: (LevelRef, i64, Direction, EnumColor),
}

impl Drop for StrictColourGuard {
    fn drop(&mut self) {
        if let Ok(mut colours) = self.probe.colours.lock()
            && let Some(index) = colours.iter().position(|entry| *entry == self.entry)
        {
            colours.remove(index);
        }
    }
}

/// Installs the strict-colour probe once and records `colour` for `face` of the block at `pos`
/// until the returned guard is dropped.
fn strict_input_colour(
    level: LevelRef,
    pos: [i32; 3],
    face: Direction,
    colour: EnumColor,
) -> StrictColourGuard {
    use std::sync::{Mutex, OnceLock};
    static INSTALL: Mutex<()> = Mutex::new(());
    static PROBE: OnceLock<&'static StrictColours> = OnceLock::new();
    let _guard = INSTALL.lock().expect("strict probe install poisoned");
    let probe = *PROBE.get_or_init(|| {
        let probe: &'static StrictColours = Box::leak(Box::new(StrictColours {
            colours: Mutex::new(Vec::new()),
        }));
        assert!(
            mekanism_transporter::install_acceptor_probe(probe),
            "the probe installs once"
        );
        probe
    });
    let entry = (level, packed(pos), face, colour);
    probe
        .colours
        .lock()
        .expect("strict colours poisoned")
        .push(entry);
    StrictColourGuard { probe, entry }
}

/// A logistical transporter of `kind` and `tier`, joined to the level's registry.
fn place_kind(
    nets: &mut LevelNets,
    at: [i32; 3],
    kind: TransmitterType,
    tier: BaseTier,
    colour: Option<EnumColor>,
) {
    let mut state = TransmitterState::new(kind, tier);
    state.colour = colour;
    nets.join(at, state, None);
}

#[test]
fn a_face_with_a_strict_input_colour_refuses_a_stack_of_another_colour() {
    // `InventoryNetwork.java:81-89`: `getEjector().hasStrictInput()` and an input colour that is
    // not the stack's skip the acceptor before its handler is asked; `TransporterUtils.java:91-97`
    // refuses the same face at delivery. Uses coordinates disjoint from `y = 0` so concurrent
    // tests sharing `FakeHost`'s overworld `LevelRef` never observe this strict-colour entry.
    let source = [0, 20, 0];
    let first = [1, 20, 0];
    let second = [2, 20, 0];
    let third = [3, 20, 0];
    let dest = [4, 20, 0];
    let line = [first, second, third];

    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let level = host.level.level();
    chest(&mut host, source, &stone, 8, 64);
    chest(&mut host, dest, &stone, 0, 64);
    let mut nets = LevelNets::new(level);
    wire(level);
    for at in line {
        place(&mut nets, at, BaseTier::Ultimate, None);
    }
    nets.state_mut(first)
        .expect("the puller")
        .set_mode(WEST, Mode::Pull);
    link(&mut nets, first, EAST, second, WEST);
    link(&mut nets, second, EAST, third, WEST);
    accept(&mut nets, third, EAST);
    settle(&mut nets, &mut host);
    // `third` connects on its east side, so the acceptor's own face is west.
    let _strict = strict_input_colour(level, dest, Direction::West, EnumColor::Red);

    // The puller is uncoloured, so its stack is, and the destination face wants red.
    step_all(&mut nets, &mut host, &line);
    let puller = nets.state(first).expect("the puller");
    assert_eq!(puller.pull_backoff, 1, "no destination took the stack");
    assert_eq!(puller.pull_delay, 2, "the refusal's backoff");
    assert_eq!(count(&host, source, "minecraft:stone"), 8);
    assert_eq!(count(&host, dest, "minecraft:stone"), 0);
    assert!(is_idle(level, first));

    // A red stack enters the red face: the two ticks the backoff has left, the pull, and three
    // blocks at 50 progress a tick.
    nets.set_colour(first, Some(EnumColor::Red));
    for _ in 0..6 {
        step_all(&mut nets, &mut host, &line);
    }
    assert_eq!(count(&host, dest, "minecraft:stone"), 8);
    assert_eq!(count(&host, source, "minecraft:stone"), 0);
}

#[test]
fn the_route_recomputes_at_half_way_when_the_sink_filled() {
    // `LogisticalTransporterBase.java:300-312`: at 50 progress on the final transmitter the stack
    // asks `TransporterUtils.canInsert` again and, when the destination no longer takes it,
    // `recalculate` searches from here; `:273-280` delivers to the new destination.
    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let level = host.level.level();
    let branch = [2, 0, 1];
    chest(&mut host, SOURCE, &stone, 8, 64);
    chest(&mut host, DEST, &stone, 0, 64);
    chest(&mut host, branch, &stone, 0, 64);
    let mut nets = LevelNets::new(level);
    wire(level);
    // An advanced transporter travels 10 % a tick, so a stack crosses 50 % on every transmitter
    // it enters at 0, including the final one.
    for at in [FIRST, SECOND, THIRD] {
        place(&mut nets, at, BaseTier::Advanced, None);
    }
    nets.state_mut(FIRST)
        .expect("the puller")
        .set_mode(WEST, Mode::Pull);
    link(&mut nets, FIRST, EAST, SECOND, WEST);
    link(&mut nets, SECOND, EAST, THIRD, WEST);
    accept(&mut nets, THIRD, EAST);
    accept(&mut nets, SECOND, Direction::South as usize);
    settle(&mut nets, &mut host);

    // The nearest destination wins the pull: the branch is one block closer than the far chest.
    step(&mut nets, &mut host);
    let (_, updates) = take_sync(level, FIRST);
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].1.dest(), Some(packed(branch)));
    assert_eq!(count(&host, SOURCE, "minecraft:stone"), 0);

    // The branch fills to capacity before the stack reaches it.
    host.level
        .block_entity(branch)
        .items
        .as_mut()
        .expect("one slot")
        .slots[0] = stone.to_stack(64);
    assert_eq!(spare(&host, branch, "minecraft:stone"), 0, "no room left");

    let mut last_destination = None;
    for _ in 0..40 {
        step(&mut nets, &mut host);
        for at in [FIRST, SECOND, THIRD] {
            let (_, updates) = take_sync(level, at);
            if let Some((_, stack)) = updates.last() {
                last_destination = stack.dest();
            }
        }
        if count(&host, DEST, "minecraft:stone") > 0 {
            break;
        }
    }
    assert_eq!(
        last_destination,
        Some(packed(DEST)),
        "the stack was re-routed to the other chest"
    );
    assert_eq!(
        count(&host, branch, "minecraft:stone"),
        64,
        "the filled chest kept what it had"
    );
    assert_eq!(
        count(&host, DEST, "minecraft:stone"),
        8,
        "the re-routed stack arrived once"
    );
    assert!(is_idle(level, FIRST) && is_idle(level, SECOND) && is_idle(level, THIRD));
}

#[test]
fn a_saved_stack_arrives_exactly_once_after_a_restart() {
    // `LogisticalTransporterBase.java:406-424`: the tile saves its stacks under `ITEMS` and reads
    // them back at ids from zero. A saved stack has no path, so its first tick after the load finds
    // one (`TransporterStack.java:186-196`), and the ledger is empty again, so the room it is
    // counted against is fresh.
    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let level = host.level.level();
    chest(&mut host, SOURCE, &stone, 8, 64);
    chest(&mut host, DEST, &stone, 0, 64);
    let mut nets = LevelNets::new(level);
    wire(level);
    line(&mut nets);
    settle(&mut nets, &mut host);

    // One pull, then a save with the stack still at the first transmitter.
    step(&mut nets, &mut host);
    assert!(!is_idle(level, FIRST));
    let mut saved = Compound::new();
    write_transit(level, FIRST, &mut saved);
    let Some(Tag::List(stacks)) = saved.get(&"items".into()) else {
        panic!("the in-flight stack is saved");
    };
    assert_eq!(stacks.len(), 1);

    // The restart: the level's registries go, the world (the two chests) stays, and the tile loads
    // its saved compound.
    crate::networks::forget_level(level);
    forget_level(level);
    let mut nets = LevelNets::new(level);
    wire(level);
    line(&mut nets);
    read_transit(level, FIRST, &saved);
    settle(&mut nets, &mut host);

    for _ in 0..8 {
        step(&mut nets, &mut host);
    }
    assert_eq!(
        count(&host, DEST, "minecraft:stone"),
        8,
        "the resumed stack arrived"
    );
    assert_eq!(
        count(&host, SOURCE, "minecraft:stone"),
        0,
        "and only once: the source does not have it too"
    );
    assert!(is_idle(level, FIRST));
    // A second save has nothing left in flight.
    let mut again = Compound::new();
    write_transit(level, FIRST, &mut again);
    assert!(again.get(&"items".into()).is_none());
}

#[test]
fn a_saved_stack_whose_destination_filled_returns_to_its_origin() {
    // The same save, but the destination is full when the stack resumes: the search finds no
    // destination, the idle search sends it home (`Path.HOME`, `TransporterStack.java:186-196`)
    // and the fallback capability puts it back where it came from
    // (`LogisticalTransporterBase.java:305-310`).
    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let level = host.level.level();
    chest(&mut host, SOURCE, &stone, 8, 64);
    chest(&mut host, DEST, &stone, 0, 2);
    let mut nets = LevelNets::new(level);
    wire(level);
    line(&mut nets);
    settle(&mut nets, &mut host);

    step(&mut nets, &mut host);
    assert!(!is_idle(level, FIRST), "the pull put a stack in flight");
    assert_eq!(
        count(&host, SOURCE, "minecraft:stone"),
        6,
        "two items went into transit for the two-item destination"
    );
    let mut saved = Compound::new();
    write_transit(level, FIRST, &mut saved);
    // The destination's two slots fill before the restart.
    host.level
        .block_entity(DEST)
        .items
        .as_mut()
        .expect("one slot")
        .slots[0] = stone.to_stack(2);

    crate::networks::forget_level(level);
    forget_level(level);
    let mut nets = LevelNets::new(level);
    wire(level);
    line(&mut nets);
    read_transit(level, FIRST, &saved);
    settle(&mut nets, &mut host);

    for _ in 0..12 {
        step(&mut nets, &mut host);
    }
    assert_eq!(
        count(&host, DEST, "minecraft:stone"),
        2,
        "the full destination never took it"
    );
    assert_eq!(
        count(&host, SOURCE, "minecraft:stone"),
        8,
        "the origin has it back"
    );
    assert!(is_idle(level, FIRST) && is_idle(level, SECOND) && is_idle(level, THIRD));
}

#[test]
fn a_restrictive_transporter_is_routed_around() {
    // `RestrictiveTransporter.getCost()` is 1,000 where a logistical one costs
    // `ULTIMATE.getSpeed() / getSpeed()` (`LogisticalTransporterBase.java:427-429`), so the A*
    // (`TransporterPathfinder.java:296-330`) takes the longer, cheaper line.
    let mut host = FakeHost::new();
    let stone = stone(&mut host);
    let level = host.level.level();
    let restrictive = [2, 0, 0];
    let around = [[1, 0, 1], [2, 0, 1], [3, 0, 1]];
    chest(&mut host, SOURCE, &stone, 8, 64);
    chest(&mut host, DEST, &stone, 0, 64);
    let mut nets = LevelNets::new(level);
    wire(level);
    place(&mut nets, FIRST, BaseTier::Ultimate, None);
    place_kind(
        &mut nets,
        restrictive,
        TransmitterType::RestrictiveTransporter,
        BaseTier::Basic,
        None,
    );
    place(&mut nets, THIRD, BaseTier::Ultimate, None);
    for at in around {
        place(&mut nets, at, BaseTier::Ultimate, None);
    }
    nets.state_mut(FIRST)
        .expect("the puller")
        .set_mode(WEST, Mode::Pull);
    link(&mut nets, FIRST, EAST, restrictive, WEST);
    link(&mut nets, restrictive, EAST, THIRD, WEST);
    link(
        &mut nets,
        FIRST,
        Direction::South as usize,
        around[0],
        Direction::North as usize,
    );
    link(&mut nets, around[0], EAST, around[1], WEST);
    link(&mut nets, around[1], EAST, around[2], WEST);
    link(
        &mut nets,
        around[2],
        Direction::North as usize,
        THIRD,
        Direction::South as usize,
    );
    accept(&mut nets, THIRD, EAST);
    settle(&mut nets, &mut host);

    let all = [FIRST, restrictive, THIRD, around[0], around[1], around[2]];
    step_all(&mut nets, &mut host, &all);
    let (_, updates) = take_sync(level, FIRST);
    assert_eq!(updates.len(), 1, "the pull emitted one stack");
    let path = updates[0].1.path();
    assert!(
        !path.contains(&packed(restrictive)),
        "the 1,000-cost tile is not on the path"
    );
    for at in around {
        assert!(path.contains(&packed(at)), "the cheap line is: {path:?}");
    }
    for _ in 0..16 {
        step_all(&mut nets, &mut host, &all);
    }
    assert_eq!(count(&host, DEST, "minecraft:stone"), 8);
    assert_eq!(count(&host, SOURCE, "minecraft:stone"), 0);
}

#[test]
fn a_shut_diversion_side_is_not_a_connection() {
    // `DiversionTransporter.canConnect` (`DiversionTransporter.java:168-172`) requires
    // `modeReqsMet(side)`; the connection pass publishes no link through a shut side, so the
    // network splits and the search takes the line that is still connected.
    //
    // Uses `TestHost` so the real connection pass (`LevelNets::refresh_connections`) runs
    // `Level.isLoaded` and discovers both links and chest acceptors through the production
    // `AcceptorCache`s without test doubles.
    let mut host = mekanism_test_host::TestHost::default();
    let stone = stone(&mut host.fake);
    let level = host.fake.level.level();
    let diverter = [2, 0, 0];
    let around = [[1, 0, 1], [2, 0, 1], [3, 0, 1]];
    let all = [FIRST, diverter, THIRD, around[0], around[1], around[2]];
    crate::networks::forget_level(level);
    forget_level(level);

    chest(&mut host.fake, SOURCE, &stone, 8, 64);
    chest(&mut host.fake, DEST, &stone, 0, 64);
    let mut nets = LevelNets::new(level);
    place(&mut nets, FIRST, BaseTier::Ultimate, None);
    place_kind(
        &mut nets,
        diverter,
        TransmitterType::DiversionTransporter,
        BaseTier::Basic,
        None,
    );
    place(&mut nets, THIRD, BaseTier::Ultimate, None);
    // `DiversionTransporter` runs at Basic tier (`DiversionTransporter.java:38`, cost 10); three
    // Advanced transporters around it cost 3 * 5 = 15, so the direct line wins once powered.
    for at in around {
        place(&mut nets, at, BaseTier::Advanced, None);
    }
    nets.state_mut(FIRST)
        .expect("the puller")
        .set_mode(WEST, Mode::Pull);
    // All sides of the diverter open only while the block has power.
    {
        let state = nets.state_mut(diverter).expect("the diverter");
        state.diversion = [DiversionControl::High; 6];
    }
    // The real pass discovers transmitter links and the destination chest acceptor.
    for at in all {
        nets.refresh_connections(&mut host, at);
    }
    assert_eq!(
        nets.nets.cell(FIRST).expect("puller cell").links() & side_bit(EAST),
        0,
        "unpowered diverter refuses the direct link"
    );
    assert!(
        nets.nets.cell(THIRD).expect("end cell").has_acceptor(EAST),
        "refresh_connections discovered the destination chest"
    );
    settle(&mut nets, &mut host);

    // Unpowered: the direct line is shut, so the pull goes around.
    step_all(&mut nets, &mut host, &all);
    let (_, updates) = take_sync(level, FIRST);
    assert_eq!(updates.len(), 1, "the unpowered pull emitted one stack");
    let path = updates[0].1.path();
    assert!(
        !path.contains(&packed(diverter)),
        "a shut diversion side is not a connection: {path:?}"
    );
    for _ in 0..40 {
        step_all(&mut nets, &mut host, &all);
        if count(&host.fake, DEST, "minecraft:stone") == 8 {
            break;
        }
    }
    assert_eq!(count(&host.fake, DEST, "minecraft:stone"), 8);
    assert_eq!(count(&host.fake, SOURCE, "minecraft:stone"), 0);

    // Powered: HIGH is met, the pass links the direct line, and the next pull takes it.
    nets.state_mut(diverter)
        .expect("the diverter")
        .set_powered(true);
    host.fake
        .level
        .block_entity(SOURCE)
        .items
        .as_mut()
        .expect("one slot")
        .slots[0] = stone.to_stack(8);
    for at in all {
        nets.refresh_connections(&mut host, at);
    }
    assert_ne!(
        nets.nets.cell(FIRST).expect("puller cell").links() & side_bit(EAST),
        0,
        "powered diverter opens the direct link"
    );
    settle(&mut nets, &mut host);
    // The diverter travels at a basic transporter's 5 % a tick (20 ticks to cross).
    let mut direct = false;
    for _ in 0..60 {
        step_all(&mut nets, &mut host, &all);
        let (_, updates) = take_sync(level, FIRST);
        if let Some((_, stack)) = updates.first() {
            direct |= stack.path().contains(&packed(diverter));
        }
        if count(&host.fake, DEST, "minecraft:stone") == 16 {
            break;
        }
    }
    assert!(direct, "the powered diversion side connects");
    assert_eq!(
        count(&host.fake, DEST, "minecraft:stone"),
        16,
        "both stacks arrived once"
    );
    assert_eq!(count(&host.fake, SOURCE, "minecraft:stone"), 0);
    crate::networks::forget_level(level);
    forget_level(level);
}
