// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The package's tests: the graph (discovery, merging, splitting, removal, the acceptor index) and
//! the emit loop over a `FakeHost`. The split's arithmetic has its own tests in
//! [`crate::distribution`].
//!
//! Expected values come from Mekanism's code: `CableTier.getBaseCapacity` (8 000 J for basic),
//! `PipeTier`/`TubeTier` capacities, and the split's own arithmetic in `SplitInfo`/`Target`
//! (`10` over three targets is `4, 3, 3`: the first target takes the remainder).

use crate::cell::CellSpec;
use crate::distribution::{EnergyHandlers, Needed, SplitInfo, send_to_acceptors};
use crate::kind::Kind;
use crate::registry::LevelNetworks;
use crate::res::Res;
use mekanism_api::chemical::ChemicalResource;
use mekanism_capabilities::ENERGY;
use mod_api::HostTransaction;
use mod_api::testing::FakeHost;
use mod_api::{FluidIdentity, FluidResource, FluidStack};

/// A fluid as a buffered network's identity, from a registry name (`minecraft:water`).
pub(crate) fn fluid(id: &str) -> Res {
    let stack = FluidStack {
        fluid: FluidIdentity::of_name(id).expect("a fluid name"),
        amount: 1,
        components: None,
    };
    Res::Fluid(FluidResource::of(&stack))
}

/// A chemical as a buffered network's identity (`mekanism:steam`).
pub(crate) fn chemical(id: &str) -> Res {
    Res::Chemical(ChemicalResource::parse(id).expect("a chemical id"))
}

/// A registry on a fresh fake level.
pub(crate) fn level_networks() -> (FakeHost, LevelNetworks) {
    let host = FakeHost::new();
    let level = host.level.level();
    (host, LevelNetworks::new(level))
}

/// A basic universal cable: `CableTier.BASIC.getBaseCapacity()` = 8 000 J, no per-tick rate.
pub(crate) fn cable() -> CellSpec {
    CellSpec::buffered(Kind::Energy, 0, 8_000, 0)
}

/// A basic mechanical pipe: 2 000 mB of storage, 250 mB a tick of pull.
pub(crate) fn pipe() -> CellSpec {
    CellSpec::buffered(Kind::Fluid, 0, 2_000, 250)
}

/// A basic pressurized tube: 4 000 mB of storage, 250 mB a tick of pull.
pub(crate) fn tube() -> CellSpec {
    CellSpec::buffered(Kind::Chemical, 0, 4_000, 250)
}

/// The `Direction` ordinal of a side, named for the tests' readability.
pub(crate) const DOWN: usize = 0;
pub(crate) const UP: usize = 1;
pub(crate) const WEST: usize = 4;
pub(crate) const EAST: usize = 5;

/// Links a cell to the two cells beside it on the given sides (`refreshConnections`' bitset).
fn link_each(networks: &mut LevelNetworks, pos: [i32; 3], sides: &[usize]) {
    let mut bits = 0u8;
    for &side in sides {
        bits |= 1 << side;
    }
    networks.set_links(pos, bits);
}

// ---- discovery -------------------------------------------------------------------

#[test]
fn a_placed_cable_forms_a_network_on_the_next_tick() {
    let (mut host, mut networks) = level_networks();
    let a = [0, 64, 0];
    networks.add(a, cable(), 1);
    assert_eq!(networks.net_count(), 0, "an orphan has no network yet");
    networks.tick(&mut host);
    let net = networks.net_at(a).expect("a network");
    assert_eq!(net.transmitters(), 1);
    assert_eq!(net.capacity(), 8_000, "one basic cable");
    assert_eq!(net.amount(), 0);
    assert_eq!(net.acceptor_count(), 0);
}

#[test]
fn three_linked_cables_join_one_network() {
    let (mut host, mut networks) = level_networks();
    let (a, b, c) = ([0, 64, 0], [1, 64, 0], [2, 64, 0]);
    for (generation, pos) in [a, b, c].into_iter().enumerate() {
        networks.add(pos, cable(), generation as u64 + 1);
    }
    link_each(&mut networks, a, &[EAST]);
    link_each(&mut networks, b, &[WEST, EAST]);
    link_each(&mut networks, c, &[WEST]);
    networks.tick(&mut host);
    assert_eq!(networks.net_count(), 1);
    let net = networks.net_at(b).expect("a network");
    assert_eq!(net.transmitters(), 3);
    assert_eq!(net.capacity(), 24_000, "three basic cables");
}

#[test]
fn a_chemical_network_refuses_a_second_chemical() {
    let (mut host, mut networks) = level_networks();
    let (a, b) = ([0, 64, 0], [1, 64, 0]);
    networks.add(a, tube(), 1);
    networks.add(b, tube(), 2);
    let steam = chemical("mekanism:steam");
    let acid = chemical("mekanism:sulfuric_acid");
    networks.set_share(a, 1_000, Some(steam.clone()));
    networks.set_share(b, 1_000, Some(acid.clone()));
    link_each(&mut networks, a, &[EAST]);
    link_each(&mut networks, b, &[WEST]);
    networks.tick(&mut host);
    // `CompatibleTransmitterValidator`: both buffers are non-empty and differ, so the walk does not
    // join them.
    assert_eq!(networks.net_count(), 2);
    assert_eq!(
        networks.net_at(a).map(|net| net.last_type().cloned()),
        Some(Some(steam))
    );
    assert_eq!(
        networks.net_at(b).map(|net| net.last_type().cloned()),
        Some(Some(acid))
    );
}

#[test]
fn an_empty_pipe_joins_a_network_holding_water() {
    let (mut host, mut networks) = level_networks();
    let (a, b) = ([0, 64, 0], [1, 64, 0]);
    networks.add(a, pipe(), 1);
    networks.add(b, pipe(), 2);
    let water = fluid("minecraft:water");
    networks.set_share(a, 500, Some(water.clone()));
    link_each(&mut networks, a, &[EAST]);
    link_each(&mut networks, b, &[WEST]);
    networks.tick(&mut host);
    assert_eq!(
        networks.net_count(),
        1,
        "an empty buffer adopts the other's"
    );
    let net = networks.net_at(b).expect("a network");
    assert_eq!(net.amount(), 500);
    assert_eq!(net.last_type().cloned(), Some(water));
}

// ---- merging --------------------------------------------------------------------

#[test]
fn two_formed_networks_merge_when_a_link_appears() {
    let (mut host, mut networks) = level_networks();
    let (a, b, c, d) = ([0, 64, 0], [1, 64, 0], [2, 64, 0], [3, 64, 0]);
    for (generation, pos) in [a, b, c, d].into_iter().enumerate() {
        networks.add(pos, cable(), generation as u64 + 1);
    }
    // Two separate lines, each formed on its own tick.
    link_each(&mut networks, a, &[EAST]);
    link_each(&mut networks, b, &[WEST]);
    link_each(&mut networks, c, &[EAST]);
    link_each(&mut networks, d, &[WEST]);
    networks.tick(&mut host);
    assert_eq!(networks.net_count(), 2);
    // The link between them appears (`BufferedTransmitter.recheckConnectionPrechecked`).
    link_each(&mut networks, b, &[WEST, EAST]);
    link_each(&mut networks, c, &[WEST, EAST]);
    assert_eq!(
        networks.net_count(),
        1,
        "merged in place, not at the next tick"
    );
    let net = networks.net_at(a).expect("a network");
    assert_eq!(net.transmitters(), 4);
    assert_eq!(net.capacity(), 32_000);
}

// ---- splitting ------------------------------------------------------------------

#[test]
fn removing_a_junction_splits_the_network_into_its_components() {
    let (mut host, mut networks) = level_networks();
    let centre = [0, 64, 0];
    let (east, west, up) = ([1, 64, 0], [-1, 64, 0], [0, 65, 0]);
    networks.add(centre, cable(), 1);
    networks.add(east, cable(), 2);
    networks.add(west, cable(), 3);
    networks.add(up, cable(), 4);
    link_each(&mut networks, centre, &[EAST, WEST, UP]);
    link_each(&mut networks, east, &[WEST]);
    link_each(&mut networks, west, &[EAST]);
    link_each(&mut networks, up, &[DOWN]);
    networks.tick(&mut host);
    assert_eq!(
        networks.net_at(centre).map(|net| net.transmitters()),
        Some(4)
    );

    let removed = networks.remove(centre).expect("a removal");
    assert!(removed.is_empty(), "its share was zero");
    assert_eq!(networks.net_count(), 3, "three arms, three networks");
    for pos in [east, west, up] {
        let net = networks.net_at(pos).expect("a network");
        assert_eq!(net.transmitters(), 1);
        assert_eq!(net.capacity(), 8_000);
    }
}

#[test]
fn a_cut_link_splits_the_network() {
    let (mut host, mut networks) = level_networks();
    let (a, b, c) = ([0, 64, 0], [1, 64, 0], [2, 64, 0]);
    for (generation, pos) in [a, b, c].into_iter().enumerate() {
        networks.add(pos, cable(), generation as u64 + 1);
    }
    link_each(&mut networks, a, &[EAST]);
    link_each(&mut networks, b, &[WEST, EAST]);
    link_each(&mut networks, c, &[WEST]);
    networks.tick(&mut host);
    assert_eq!(networks.net_at(a).map(|net| net.transmitters()), Some(3));

    // The link between a and b goes away on both sides, as `canConnectMutual` does it.
    link_each(&mut networks, a, &[]);
    link_each(&mut networks, b, &[EAST]);
    assert_eq!(networks.net_count(), 2);
    assert_eq!(networks.net_at(a).map(|net| net.transmitters()), Some(1));
    assert_eq!(networks.net_at(b).map(|net| net.transmitters()), Some(2));
    assert_ne!(
        networks.net_at(a).map(|net| net.id()),
        networks.net_at(b).map(|net| net.id())
    );
}

// ---- removal --------------------------------------------------------------------

#[test]
fn a_removed_cell_pours_its_share_into_the_survivors() {
    let (mut host, mut networks) = level_networks();
    let (a, b) = ([0, 64, 0], [1, 64, 0]);
    networks.add(a, cable(), 1);
    networks.add(b, cable(), 2);
    link_each(&mut networks, a, &[EAST]);
    link_each(&mut networks, b, &[WEST]);
    networks.tick(&mut host);
    networks.insert_energy(a, 6_000);
    assert_eq!(networks.net_at(a).map(|net| net.amount()), Some(6_000));

    // `DynamicBufferedNetwork.removeInvalid`'s `updateSaveShares`: what the leaving cable held is
    // poured into the one that stays, so nothing is lost.
    let removed = networks.remove(a).expect("a removal");
    assert!(removed.is_empty(), "it all fit in the survivor");
    let net = networks.net_at(b).expect("a network");
    assert_eq!(net.transmitters(), 1);
    assert_eq!(net.amount(), 6_000);
    assert_eq!(net.capacity(), 8_000);
}

#[test]
fn the_last_cell_of_a_network_hands_its_contents_out() {
    let (mut host, mut networks) = level_networks();
    let a = [0, 64, 0];
    networks.add(a, pipe(), 1);
    networks.tick(&mut host);
    let water = fluid("minecraft:water");
    networks.insert_resource(a, &water, 1_200);

    // `onLastTransmitterRemoved` → `disperse`: the caller leaks radiation for a chemical and
    // voids a fluid.
    let removed = networks.remove(a).expect("a removal");
    assert_eq!(removed.amount, 1_200);
    assert_eq!(removed.res.as_ref(), Some(&water));
    assert_eq!(removed.pos, a);
    assert_eq!(networks.net_count(), 0);
}

#[test]
fn removing_a_cell_caps_the_pour_at_what_the_survivors_hold() {
    let (mut host, mut networks) = level_networks();
    let (a, b) = ([0, 64, 0], [1, 64, 0]);
    networks.add(a, pipe(), 1);
    networks.add(b, pipe(), 2);
    link_each(&mut networks, a, &[EAST]);
    link_each(&mut networks, b, &[WEST]);
    networks.tick(&mut host);
    let water = fluid("minecraft:water");
    // 2 000 in each: the network is full at 4 000.
    networks.insert_resource(a, &water, 4_000);
    assert_eq!(networks.net_at(a).map(|net| net.amount()), Some(4_000));

    // One basic pipe holds 2 000, so the survivor takes all 2 000 and the rest spills.
    let removed = networks.remove(a).expect("a removal");
    assert_eq!(removed.amount, 2_000, "what the survivor could not take");
    let net = networks.net_at(b).expect("a network");
    assert_eq!(net.amount(), 2_000);
    assert_eq!(net.capacity(), 2_000);
}

// ---- acceptors and emit ---------------------------------------------------------

#[test]
fn the_acceptor_index_is_rebuilt_from_the_cells_at_commit() {
    let (mut host, mut networks) = level_networks();
    let (a, b) = ([0, 64, 0], [1, 64, 0]);
    networks.add(a, cable(), 1);
    networks.add(b, cable(), 2);
    link_each(&mut networks, a, &[EAST]);
    link_each(&mut networks, b, &[WEST]);
    // a reaches a battery on its west, b one on its east.
    networks.set_acceptors(a, 1 << WEST);
    networks.set_acceptors(b, 1 << EAST);
    networks.tick(&mut host);
    let net = networks.net_at(a).expect("a network");
    assert_eq!(net.acceptor_count(), 2, "one acceptor per cell side");
    assert!(net.has_acceptor(a, WEST));
    assert!(net.has_acceptor(b, EAST));
    assert!(!net.has_acceptor(a, EAST));
}

/// `Target.sendRemainingSplit` hands the remainder out one unit at a time to the targets that
/// ask for more, which `SplitInfo.getRemainderAmount` offers first (`SplitInfo.java:59-71`):
/// 10 over three targets is 4, 3, 3 in target order, not 3, 3, 4.
///
/// The three handlers are the game's own energy storages on a `FakeHost`, reached the way the
/// network reaches them; the *index* is what is not exercised here, because a
/// `BlockCapabilityCache` cannot be polled on `FakeHost` yet (see `docs/gaps/port-e5.md`).
#[test]
fn the_split_hands_the_remainder_to_the_first_targets() {
    let mut host = FakeHost::new();
    let level = host.level.level();
    // Three acceptors beside one cable: up, west and east, so the index order is up, west, east.
    let (up, west, east) = ([0, 65, 0], [-1, 64, 0], [1, 64, 0]);
    for pos in [up, west, east] {
        host.level.block_entity(pos).energy = Some(mod_api::testing::FakeBattery::new(0, 10_000));
    }
    let mut held = Vec::new();
    for pos in [up, west, east] {
        held.push(
            level
                .capability(&mut host, &ENERGY, pos, None)
                .expect("a battery"),
        );
    }
    let mut target = EnergyHandlers::new(held.iter().collect());
    let mut split = SplitInfo::new(10, 3);
    let mut needed = Needed::new();
    let sent = host
        .transaction(|host, tx| {
            Ok::<i64, ()>(send_to_acceptors(
                host,
                tx,
                &mut target,
                &mut split,
                &mut needed,
            ))
        })
        .expect("the emit commits");
    assert_eq!(sent, 10, "the whole amount went");

    let held_amount = |host: &mut FakeHost, pos: [i32; 3]| {
        host.level
            .block_entity(pos)
            .energy
            .as_ref()
            .map(|battery| battery.amount)
            .unwrap_or(0)
    };
    assert_eq!(
        held_amount(&mut host, up),
        4,
        "first target takes the extra unit"
    );
    assert_eq!(held_amount(&mut host, west), 3);
    assert_eq!(held_amount(&mut host, east), 3);
}

/// `DynamicBufferedNetwork.onUpdate` only stores a scale that `MekanismUtils.scaleChanged` calls
/// changed, and `needsUpdate` is the client payload's flag (`:53-60`), so a tick that changes
/// nothing asks for nothing — the steady state the registry's cost claim rests on
/// (`docs/networks.md` §3.2: structural work only on structure).
///
/// The three ticks that do speak are the three real changes: the placement (adoption), the insert,
/// and the first scale update that follows it. After those, silence.
#[test]
fn an_idle_network_does_nothing_each_tick() {
    let (mut host, mut networks) = level_networks();
    let (a, b) = ([0, 64, 0], [1, 64, 0]);
    networks.add(a, pipe(), 1);
    networks.add(b, pipe(), 2);
    link_each(&mut networks, a, &[EAST]);
    link_each(&mut networks, b, &[WEST]);
    networks.tick(&mut host);
    let water = fluid("minecraft:water");
    networks.insert_resource(a, &water, 1_500);

    let mut updates = Vec::new();
    // The insert moved the contents, so the network wants one payload.
    networks.take_updates(&mut updates);
    assert_eq!(updates.len(), 1, "the insert is a change");
    // The next tick settles the fill scale from 0 to 1 500 of 2 000 + 2 000, one payload.
    networks.tick(&mut host);
    networks.take_updates(&mut updates);
    assert_eq!(updates.len(), 1, "the fill scale moved");
    assert_eq!(
        networks.net_at(a).map(|net| net.scale()),
        Some(1_500.0 / 4_000.0)
    );

    let net_id = networks.net_at(a).map(|net| net.id());
    for _ in 0..6 {
        networks.tick(&mut host);
        networks.take_updates(&mut updates);
        assert!(updates.is_empty(), "an idle tick syncs nothing");
        // Nothing was emitted (no acceptor holds anything), so the contents stay, and the graph
        // neither grows nor merges.
        assert_eq!(networks.net_at(a).map(|net| net.amount()), Some(1_500));
        assert_eq!(networks.net_at(a).map(|net| net.id()), net_id);
        assert_eq!(networks.net_count(), 1);
        assert_eq!(networks.cell_count(), 2);
    }
    assert_eq!(
        networks.net_at(b).and_then(|net| net.last_type().cloned()),
        Some(water)
    );
}

/// `HeatNetwork.onUpdate`: every conductor's own step in one transaction, then the mean of the
/// temperatures that stand. The hotter conductor moves heat into the colder one and the second
/// pass sees the result, so the mean is of the moved temperatures rather than of the old ones.
#[test]
fn a_heat_network_moves_heat_between_its_conductors() {
    use mekanism_api::heat::{HeatCapacitor, HeatHandler};
    use mekanism_containers::heat::{BasicHeatCapacitor, TileHeatHandler};
    use mod_api::{Direction, Host};

    /// One thermodynamic conductor: its capacitor and the neighbour it exchanges heat with.
    struct Conductor {
        cap: BasicHeatCapacitor,
        east: Option<BasicHeatCapacitor>,
        west: Option<BasicHeatCapacitor>,
    }

    impl TileHeatHandler for Conductor {
        fn adjacent_heat_handler(
            &self,
            _host: &mut dyn mod_api::ServerHost,
            side: Direction,
        ) -> Option<Box<dyn mekanism_api::heat::HeatHandler>> {
            let sink = match side {
                Direction::East => self.east.as_ref(),
                Direction::West => self.west.as_ref(),
                _ => None,
            };
            sink.map(|cap| Box::new(cap.clone()) as Box<dyn mekanism_api::heat::HeatHandler>)
        }

        fn heat_capacitor(
            &self,
            _side: Option<Direction>,
        ) -> Option<&dyn mekanism_api::heat::HeatCapacitor> {
            Some(&self.cap)
        }

        fn ambient_temperature(&self, _host: &dyn Host, _side: Direction) -> f64 {
            // A plains biome's ambient, `HeatAPI.AMBIENT_TEMP`.
            mekanism_api::heat::AMBIENT_TEMP
        }
    }

    let (mut host, mut networks) = level_networks();
    let (a, b) = ([0, 64, 0], [1, 64, 0]);
    let cap_a = BasicHeatCapacitor::create(1.0, None, None).expect("a capacitor");
    let cap_b = BasicHeatCapacitor::create(1.0, None, None).expect("a capacitor");
    // Both start at the ambient 300 K the capacitor lazily initialises to; `setHeat` then puts A
    // at 400 K and leaves B at 300 K, a 100 K gap (`VariableHeatCapacitor.setHeat`).
    cap_a.set_heat(400.0, None).expect("heat");
    cap_b.set_heat(300.0, None).expect("heat");
    assert_eq!(cap_a.temperature(&mut host), 400.0);
    assert_eq!(cap_b.temperature(&mut host), 300.0);

    networks.add(a, CellSpec::conductor(0), 1);
    networks.add(b, CellSpec::conductor(0), 2);
    networks.with_cell_mut(a, |cell| {
        cell.set_conductor(Box::new(Conductor {
            cap: cap_a.clone(),
            east: Some(cap_b.clone()),
            west: None,
        }))
    });
    networks.with_cell_mut(b, |cell| {
        cell.set_conductor(Box::new(Conductor {
            cap: cap_b.clone(),
            east: None,
            west: Some(cap_a.clone()),
        }))
    });
    link_each(&mut networks, a, &[EAST]);
    link_each(&mut networks, b, &[WEST]);

    networks.tick(&mut host);
    let net = networks.net_at(a).expect("a network");
    assert_eq!(net.transmitters(), 2);
    let stats = net.heat_stats();

    // Java's two passes, worked through by hand with these capacitors (capacity 1.0, inverse
    // conduction 1.0, inverse insulation 0.0, ambient 300 K, `HeatAPI.AMBIENT_TEMP`):
    //
    // A's `simulateAdjacent` (`ITileHeatHandler.java:88-131`): the east sink is B at 300 K, A is
    // hotter, so `finalTemp = (400 + 300) / 2 = 350`, `invConduction = 1 + 1 = 2`,
    // `tempToTransfer = (400 - 350) / 2 = 25` and `heatToTransfer = 25 * 1.0 = 25` leaves A at
    // 375 K and B at 325 K. A's `simulateEnvironment` (`:44-71`) then leaks each of the six sides
    // by `(t - 300) / (10000 + 0 + 1)`, re-reading the capacitor after each side's write. B's
    // `simulate` runs second: at 325 K it is the colder end, so `simulateAdjacent` skips it
    // (`:103-107`) and only its environment pass moves it.
    //
    // The numbers below are that arithmetic in f64, in that order: 25.0 exactly for the adjacent
    // transfer (round halves of 100), and the six-step environment chain for each conductor.
    assert_eq!(stats.transferred, 25.0, "Java's calorimetry, exactly");
    assert_eq!(cap_a.temperature(&mut host), 374.95501574580095);
    assert_eq!(cap_b.temperature(&mut host), 324.9850052486004);
    // A's six leaks and B's six, summed (`HeatNetwork.onUpdate`'s `newHeatLost`).
    assert_eq!(stats.lost, 0.059979005598740254);
    // The second pass sums the temperatures that stand after every step (`HeatNetwork.java:63-69`):
    // (374.95501574580095 + 324.9850052486004) / 2.
    assert_eq!(stats.mean, 349.97001049720063);
}
