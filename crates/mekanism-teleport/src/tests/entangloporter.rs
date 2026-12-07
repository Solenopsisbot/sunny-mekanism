// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The entangloporter's buffers, its eject guard, the side capabilities bound to a block and
//! the saved form.

use std::sync::Arc;

use mekanism_api::energy::EnergyContainer;
use mekanism_api::heat::HeatCapacitor;
use mekanism_api::resource::ResourceContainer;
use mekanism_api::security::SecurityMode;
use mekanism_components::data::SecurityModeName;
use mekanism_components::side_config::{DataType, TransmissionType};
use mekanism_config::MekanismConfig;
use mekanism_security::frequency::{Frequency, FrequencyIdentity, manager};
use mekanism_test_host::TestHost;
use mekanism_tile::component::TileComponentConfig;
use mekanism_tile::component::host::DetachedHost;
use mod_api::prelude::BlockEntitiesHost;
use mod_api::testing::{FakeHost, FakeTank};
use mod_api::{
    BlockPos, BlockSide, Compound, Direction, FluidIdentity, FluidResource, FluidStack, GlobalPos,
    HostTransaction, Identifier, ItemResource, ItemStack, ServerHost,
};

use crate::entangloporter::access::{self, Face};
use crate::entangloporter::eject;
use crate::entangloporter::frequency::InventoryFrequency;
use crate::entangloporter::node::Node;
use mod_api::ResourceHandler as _;

const OWNER: u128 = 7;

fn frequency() -> InventoryFrequency {
    InventoryFrequency::new("net", None, "", SecurityMode::Public).expect("valid identity")
}

fn coords(dimension: &str, pos: [i32; 3]) -> GlobalPos {
    GlobalPos::new(
        Identifier::parse(dimension).unwrap(),
        BlockPos::new(pos[0], pos[1], pos[2]),
    )
}

/// The owner's public network `net` (`new FrequencyIdentity("net", SecurityMode.PUBLIC, uuid)`).
fn identity(name: &str) -> FrequencyIdentity {
    FrequencyIdentity::named(name, SecurityModeName::Public, Some(OWNER)).expect("a valid name")
}

// The frequency manager is process-wide and `network` opens it as the game does. The guard lives
// in [`super::world`] so every world-opening test in this crate shares it.
use super::{World, world};

/// Two entangloporters beside each other, facing north, with the owner's public network `net`
/// selected on the first. The block faces are [`Direction::North`] (the front) and
/// [`Direction::South`] (the back).
fn network() -> (World, TestHost, Arc<Node>, Arc<Node>) {
    let world = world();
    let mut host = TestHost::default();
    manager::server_load(&host);
    assert!(
        crate::binding::register_frequencies(&host),
        "the inventory frequency type registers"
    );
    let (a, b) = (node(&mut host, [0, 64, 0]), node(&mut host, [1, 64, 0]));
    a.frequency.set_frequency_from_data(
        &mut host,
        mekanism_security::FrequencyType::Inventory,
        &identity("net"),
        Some(OWNER),
    );
    assert_eq!(a.identity(), Some(identity("net")));
    (world, host, a, b)
}

/// One loaded entangloporter block with its node.
fn node(host: &mut TestHost, pos: [i32; 3]) -> Arc<Node> {
    host.fake.level.block_entity(pos);
    let level = host.fake.level.level();
    let entity = host
        .block_entity(level, pos)
        .expect("the block entity is there");
    let coords = crate::teleporter::global_pos(host, level, pos).expect("a level has a dimension");
    Arc::new(Node::new(
        host,
        level,
        entity,
        coords,
        Direction::North,
        &Compound::new(),
    ))
}

/// The face of `node`'s block on `side`, as the block offers it when a neighbour asks.
fn face(host: &mut TestHost, node: &Arc<Node>, pos: [i32; 3], side: Direction) -> Option<Face> {
    let level = host.fake.level.level();
    let entity = host.block_entity(level, pos)?;
    Face::bind(
        BlockSide {
            level,
            pos,
            side: Some(side),
        },
        entity,
        node,
        |_, _| Some(Direction::North),
    )
}

/// `minecraft:water` on the host.
fn water(host: &mut FakeHost) -> FluidResource {
    host.registries
        .resolve_fluids(["minecraft:water"])
        .expect("water resolves");
    FluidResource::of(&FluidStack {
        fluid: FluidIdentity::of_name("minecraft:water").expect("a fluid name"),
        amount: 1,
        components: None,
    })
}

/// `minecraft:dirt` on the host.
fn dirt(host: &mut FakeHost) -> ItemResource {
    ItemResource::of(
        &ItemStack::new(super::test_item(host, "minecraft:dirt"), 1).expect("a stack of one"),
    )
}

fn insert<R: Clone + PartialEq + Send + Sync + 'static>(
    host: &mut TestHost,
    handler: &dyn mod_api::ResourceHandler<R>,
    resource: &R,
    amount: u32,
) -> u32 {
    host.transaction(|host: &mut dyn ServerHost, tx| {
        handler.insert_at(host, tx, 0, resource, amount)
    })
    .expect("the transfer commits")
}

#[test]
fn the_buffers_are_the_ultimate_tier_buffers_of_the_config() {
    // `GeneralConfig`'s `quantum_entangloporter` block: the Ultimate energy cube (75,000), fluid
    // tank (256 buckets) and chemical tank (8,192 buckets) capacities.
    let general = MekanismConfig::general();
    assert_eq!(
        general.entangloporter_energy_buffer.get_or_default(),
        75_000
    );
    assert_eq!(
        general.entangloporter_fluid_buffer.get_or_default(),
        256_000
    );
    assert_eq!(
        general.entangloporter_chemical_buffer.get_or_default(),
        8_192_000
    );
    let host = mod_api::testing::FakeHost::default();
    let frequency = frequency();
    assert_eq!(
        EnergyContainer::capacity_as_long(frequency.energy()),
        75_000
    );
    assert_eq!(
        ResourceContainer::capacity_as_long(frequency.fluid_tank(), &host, None),
        256_000
    );
    assert_eq!(
        ResourceContainer::capacity_as_long(frequency.chemical_tank(), &host, None),
        8_192_000
    );
    // One item slot, holding at most a stack of 64 (`Item.ABSOLUTE_MAX_STACK_SIZE` is 64 items
    // per stack; the slot's own capacity is the absolute maximum of 64 * 64).
    assert_eq!(frequency.inventory_slots().len(), 1);
    assert_eq!(frequency.amounts(), (0, 0, 0));
}

#[test]
fn the_push_happens_once_per_game_tick_and_only_with_blocks() {
    // `handleEject`: `isValid() && !activeQEs.isEmpty() && lastEject != gameTime`.
    let mut frequency = frequency();
    assert!(!frequency.can_eject(100), "no blocks, nothing to push");
    frequency.begin_eject(100);
    frequency.add_block(coords("minecraft:overworld", [0, 64, 0]));
    assert!(frequency.can_eject(101), "a new tick may push");
    frequency.begin_eject(101);
    assert!(
        !frequency.can_eject(101),
        "the first entangloporter to tick in a game tick owns the push"
    );
    assert!(frequency.can_eject(102));
    // A block that lets go is forgotten; the same block added twice is one entry.
    frequency.add_block(coords("minecraft:overworld", [0, 64, 0]));
    assert_eq!(frequency.active_qes().len(), 1);
    frequency.remove_block(&coords("minecraft:overworld", [0, 64, 0]));
    assert!(frequency.active_qes().is_empty());
    assert!(!frequency.can_eject(103));
}

#[test]
fn a_block_is_recorded_on_the_network_it_selects_and_forgotten_when_it_unloads() {
    // `InventoryFrequency.update` puts the tile in `activeQEs` and `onDeactivate` removes it
    // (InventoryFrequency.java:161–178).
    let (_world, mut host, a, b) = network();
    let net = identity("net");
    let active = access::with_frequency(&net, |f| f.active_qes()).expect("the network exists");
    assert_eq!(active, vec![coords("minecraft:overworld", [0, 64, 0])]);
    b.frequency.set_frequency_from_data(
        &mut host,
        mekanism_security::FrequencyType::Inventory,
        &net,
        Some(OWNER),
    );
    let active = access::with_frequency(&net, |f| f.active_qes()).expect("the network exists");
    assert_eq!(
        active,
        vec![
            coords("minecraft:overworld", [0, 64, 0]),
            coords("minecraft:overworld", [1, 64, 0])
        ]
    );
    a.unload();
    let active = access::with_frequency(&net, |f| f.active_qes()).expect("the network exists");
    assert_eq!(active, vec![coords("minecraft:overworld", [1, 64, 0])]);
}

#[test]
fn two_blocks_on_one_network_share_the_recorded_buffer() {
    // Every container the tile hands out is the frequency's (TileEntityQuantumEntangloporter
    // .java:79–94, 125–147; InventoryFrequency.java:128–134), and the default side config is
    // `AttachedSideConfig.ENTANGLOPORTER`: the front outputs, every other side inputs.
    let (_world, mut host, a, b) = network();
    // Each block records itself on the network it selects (`InventoryFrequency.update`,
    // InventoryFrequency.java:161–178), so the second one joins by its own selection.
    b.frequency.set_frequency_from_data(
        &mut host,
        mekanism_security::FrequencyType::Inventory,
        &identity("net"),
        Some(OWNER),
    );
    let water = water(&mut host.fake);
    let a_back = face(&mut host, &a, [0, 64, 0], Direction::South).expect("a bound face");
    let b_front = face(&mut host, &b, [1, 64, 0], Direction::North).expect("a bound face");
    assert_eq!(
        a_back.mode(Direction::North, TransmissionType::Fluid),
        Some(DataType::Input)
    );
    assert_eq!(
        b_front.mode(Direction::North, TransmissionType::Fluid),
        Some(DataType::Output)
    );

    assert_eq!(insert(&mut host, &a_back.fluids(), &water, 1_000), 1_000);
    assert_eq!(b_front.fluids().resource(&mut host, 0), Some(water.clone()));
    assert_eq!(b_front.fluids().amount(&mut host, 0), 1_000);
    assert_eq!(
        host.transaction(|host: &mut dyn ServerHost, tx| {
            b_front.fluids().extract_at(host, tx, 0, &water, 400)
        }),
        Ok(400)
    );
    assert_eq!(a_back.fluids().amount(&mut host, 0), 600);

    // Energy and the item slot are the frequency's too.
    assert_eq!(
        host.transaction(|host: &mut dyn ServerHost, tx| {
            use mod_api::EnergyHandler as _;
            a_back.insert(host, tx, 500)
        }),
        Ok(500)
    );
    use mod_api::EnergyHandler as _;
    assert_eq!(b_front.amount(&mut host), 500);
    assert_eq!(b_front.capacity(&mut host), 75_000);
    let dirt = dirt(&mut host.fake);
    assert_eq!(insert(&mut host, &a_back.items(), &dirt, 3), 3);
    assert_eq!(b_front.items().amount(&mut host, 0), 3);
}

#[test]
fn a_bound_face_stops_transferring_when_its_block_leaves_the_network_or_unloads() {
    // The proxy reads the block's frequency on every use and hands out nothing while it is not
    // valid (`isFrequencyValid`, TileEntityQuantumEntangloporter.java:79–94, 173–175); a block
    // that unloads releases the network (`onDeactivate`).
    let (_world, mut host, a, _b) = network();
    let water = water(&mut host.fake);
    let back = face(&mut host, &a, [0, 64, 0], Direction::South).expect("a bound face");
    assert_eq!(back.fluids().size(&mut host), 1);
    assert_eq!(insert(&mut host, &back.fluids(), &water, 1_000), 1_000);

    a.frequency.set_frequency_from_data(
        &mut host,
        mekanism_security::FrequencyType::Inventory,
        &identity("other"),
        Some(OWNER),
    );
    assert_eq!(back.fluids().size(&mut host), 0, "another network: no tank");
    assert_eq!(back.fluids().resource(&mut host, 0), None);
    assert_eq!(insert(&mut host, &back.fluids(), &water, 1_000), 0);
    use mod_api::EnergyHandler as _;
    assert_eq!(
        host.transaction(|host: &mut dyn ServerHost, tx| back.extract(host, tx, 100)),
        Ok(0)
    );

    a.frequency.set_frequency_from_data(
        &mut host,
        mekanism_security::FrequencyType::Inventory,
        &identity("net"),
        Some(OWNER),
    );
    assert_eq!(
        back.fluids().amount(&mut host, 0),
        1_000,
        "back on the network"
    );
    a.unload();
    assert_eq!(
        back.fluids().size(&mut host),
        0,
        "an unloaded block offers nothing"
    );
    assert_eq!(insert(&mut host, &back.fluids(), &water, 1_000), 0);
}

#[test]
fn a_side_transfers_only_what_its_data_type_allows() {
    // `setupConfig`: INPUT is `(true, false)`, OUTPUT `(false, true)` and INPUT_OUTPUT
    // `(true, true)` (TileEntityQuantumEntangloporter.java:115–122), and heat has INPUT_OUTPUT
    // alone, accepting input only (98–101).
    let (_world, mut host, a, _b) = network();
    let water = water(&mut host.fake);
    let front = face(&mut host, &a, [0, 64, 0], Direction::North).expect("a bound face");
    let back = face(&mut host, &a, [0, 64, 0], Direction::South).expect("a bound face");
    let up = face(&mut host, &a, [0, 64, 0], Direction::Up).expect("a bound face");
    assert_eq!(insert(&mut host, &back.fluids(), &water, 1_000), 1_000);
    assert_eq!(
        insert(&mut host, &front.fluids(), &water, 1_000),
        0,
        "the front outputs only"
    );
    assert_eq!(
        host.transaction(|host: &mut dyn ServerHost, tx| {
            back.fluids().extract_at(host, tx, 0, &water, 1)
        }),
        Ok(0),
        "the back inputs only"
    );
    assert_eq!(
        host.transaction(|host: &mut dyn ServerHost, tx| {
            front.fluids().extract_at(host, tx, 0, &water, 250)
        }),
        Ok(250)
    );

    use mekanism_api::heat::HeatHandler as _;
    assert_eq!(
        back.temperature(&mut host),
        mekanism_api::heat::AMBIENT_TEMP
    );
    assert_eq!(
        up.heat_capacity(&mut host),
        mekanism_api::heat::DEFAULT_HEAT_CAPACITY
    );
    let heat = |host: &mut TestHost, face: &Face, transfer: f64| {
        host.transaction(|host: &mut dyn ServerHost, tx| face.handle_heat(host, transfer, tx))
    };
    assert!(heat(&mut host, &up, 50.0).is_ok());
    assert!(
        heat(&mut host, &up, -50.0).is_ok(),
        "a negative transfer is refused, not an error"
    );
    let buffers = access::buffers(&identity("net")).expect("the network exists");
    // `new HeatProxy(true, false, …)` (TileEntityQuantumEntangloporter.java:98–101): the +50 K
    // went in (a neighbour's `handleHeat` with a positive transfer adds heat), and the face
    // offers no output, so the -50 K above changed nothing.
    assert_eq!(
        buffers.heat.temperature(&mut host),
        350.0,
        "the input warmed the network; the output was refused"
    );
}

#[test]
fn the_push_splits_the_buffer_between_every_output_face_of_the_network() {
    // `handleEject` sends `toSend`, the amount a simulation could extract, split evenly over the
    // handlers every functioning entangloporter's output sides accept, then extracts what was
    // sent (InventoryFrequency.java:180–235, 244–264).
    let (_world, mut host, _a, b) = network();
    let net = identity("net");
    let storage = access::buffers(&net).expect("the network exists");
    let water = water(&mut host.fake);
    storage
        .fluid
        .set_contents_parts(Some(water.clone()), 1_000, None)
        .expect("a valid content");
    // Two tanks beside the blocks, reached as the network's tick reaches a neighbour.
    host.fake
        .level
        .block_entity([0, 64, -1])
        .tanks
        .push(FakeTank::new(2_000));
    host.fake
        .level
        .block_entity([1, 64, -1])
        .tanks
        .push(FakeTank::new(2_000));
    let level = host.fake.level.level();
    let mut targets = eject::Targets::default();
    for pos in [[0, 64, -1], [1, 64, -1]] {
        let Some(cap) = level.capability(&mut host, &mod_api::FLUIDS, pos, None) else {
            panic!("the fake tank answers the fluid capability");
        };
        targets.fluid.push(cap);
    }
    // The second block joined the network only by its selection.
    b.frequency.set_frequency_from_data(
        &mut host,
        mekanism_security::FrequencyType::Inventory,
        &net,
        Some(OWNER),
    );
    let Some((pushed_storage, blocks)) = eject::begin(&host, &net, 100) else {
        panic!("the network pushes on the first tick");
    };
    assert_eq!(
        blocks,
        vec![
            coords("minecraft:overworld", [0, 64, 0]),
            coords("minecraft:overworld", [1, 64, 0])
        ]
    );
    assert!(eject::push(&mut host, &pushed_storage, &targets));
    // Two handlers: the 1 000 mB is split evenly, 500 to each tank.
    assert_eq!(pushed_storage.fluid.amount_as_long(), 0);
    for pos in [[0, 64, -1], [1, 64, -1]] {
        assert_eq!(host.fake.level.block_entity(pos).tanks[0].amount(), 500);
    }
    assert!(
        eject::begin(&host, &net, 100).is_none(),
        "once per game tick"
    );
    assert!(eject::begin(&host, &net, 101).is_some());
}

#[test]
fn the_shared_capacitor_loses_heat_to_the_air_on_every_face() {
    // `TileHeatHandler.simulateEnvironment`: per face,
    // `(temperature - ambient) / (AIR_INVERSE_COEFFICIENT + inverseInsulation + inverseConduction)`
    // of the capacity is lost. The entangloporter's capacitor is `1.0` capacity, `1.0` inverse
    // conduction and `1_000` inverse insulation (InventoryFrequency.java:133), and the air's
    // coefficient is `10_000`.
    struct Shared<'a>(&'a dyn HeatCapacitor);
    impl mekanism_containers::heat::TileHeatHandler for Shared<'_> {
        fn heat_capacitor(&self, _side: Option<Direction>) -> Option<&dyn HeatCapacitor> {
            Some(self.0)
        }
    }
    let frequency = frequency();
    HeatCapacitor::set_heat(frequency.heat_capacitor(), 400.0, None).expect("400 K is valid");
    // Java's own loop, face by face: the temperature is read again after every face, so each
    // face loses a little less than the one before it (`ITileHeatHandler.simulateEnvironment`).
    let mut heat = 400.0_f64;
    let mut expected = 0.0_f64;
    for _ in 0..6 {
        let transfer = (heat - 300.0) / (10_000.0 + 1_000.0 + 1.0);
        heat -= transfer * 1.0;
        expected += transfer;
    }
    let mut host = mod_api::testing::FakeHost::default();
    let loss = host
        .transaction(|host: &mut dyn ServerHost, tx| {
            use mekanism_containers::heat::TileHeatHandler as _;
            Shared(frequency.heat_capacitor()).simulate_environment(host, tx)
        })
        .expect("a transaction runs");
    assert_eq!(loss, expected);
    // The heat itself left the capacitor: 400 K less the transferred amount of capacity 1.0.
    let after = HeatCapacitor::heat(frequency.heat_capacitor(), &mut host);
    assert_eq!(after, heat);
}

#[test]
fn the_saved_form_keeps_the_identity_the_buffers_and_the_heat() {
    // `InventoryFrequency.CODEC` (InventoryFrequency.java:67–85) writes the name, the owner, the
    // security mode, the energy, the fluid, the chemical, the item and the heat, and the
    // constructor restores each buffer from them.
    let mut host = FakeHost::default();
    let water = water(&mut host);
    let dirt = dirt(&mut host);
    let mut frequency = frequency();
    EnergyContainer::set_energy(frequency.energy(), 1_234, None).expect("energy is valid");
    HeatCapacitor::set_heat(frequency.heat_capacitor(), 350.0, None).expect("350 K is valid");
    frequency
        .buffers()
        .fluid
        .set_contents_parts(Some(water.clone()), 1_000, None)
        .expect("a valid content");
    frequency
        .buffers()
        .item
        .set_contents_parts(Some(dirt.clone()), 3, None)
        .expect("a valid content");
    frequency.record_heat(&mut host);
    frequency.add_block(coords("minecraft:the_nether", [1, 2, 3]));
    let saved = frequency.encode(&host).expect("valid frequency");
    assert_eq!(saved["name"], serde_json::json!("net"));
    assert_eq!(saved["security_mode"], serde_json::json!("public"));
    assert_eq!(saved["energy"], serde_json::json!(1_234));
    assert_eq!(saved["heat"], serde_json::json!(350.0));
    assert_eq!(saved["heat_capacity"], serde_json::json!(1.0));
    assert_eq!(
        saved["fluid"],
        serde_json::json!({"type": {"id": "minecraft:water"}, "amount": 1_000})
    );
    assert_eq!(
        saved["item"]["type"]["id"],
        serde_json::json!("minecraft:dirt")
    );
    assert_eq!(saved["item"]["amount"], serde_json::json!(3));
    assert_eq!(
        saved["chemical"],
        serde_json::json!({}),
        "an empty buffer is {{}}"
    );
    // The blocks on the network are not saved: each one adds itself back (`activeQEs`).
    assert!(saved.get("activeQEs").is_none());
    // InventoryFrequency.java:71–83 requires nonnegative energy and restores the capacitor.
    let mut invalid = saved.clone();
    invalid["energy"] = serde_json::json!(-1);
    assert!(InventoryFrequency::decode(&host, &invalid).is_err());
    let decoded = InventoryFrequency::decode(&host, &saved).expect("the saved form decodes");
    assert_eq!(EnergyContainer::amount_as_long(decoded.energy()), 1_234);
    assert_eq!(
        HeatCapacitor::heat(decoded.heat_capacitor(), &mut host),
        350.0
    );
    assert_eq!(decoded.amounts(), (1_000, 0, 3));
    assert_eq!(
        ResourceContainer::resource(decoded.fluid_tank()),
        Some(water.clone())
    );
    assert_eq!(
        ResourceContainer::resource(decoded.item_slot().as_ref()),
        Some(dirt.clone())
    );
    assert!(decoded.active_qes().is_empty());
    // An amount without a resource is not a stack.
    let mut orphan = saved.clone();
    orphan["fluid"]["type"] = serde_json::json!({});
    assert!(InventoryFrequency::decode(&host, &orphan).is_err());
}

#[test]
fn a_side_config_reads_and_writes_its_data_types() {
    // C4's `TileComponentConfig`: a data type set on one relative side is read back on that side
    // alone, and survives the component's own save and load.
    let host = Arc::new(DetachedHost::default());
    let config = TileComponentConfig::new(host, &[TransmissionType::Energy]);
    let info = config.config_nn(TransmissionType::Energy);
    info.set_data_type(DataType::Output, mekanism_api::RelativeSide::Front);
    info.set_data_type(DataType::Input, mekanism_api::RelativeSide::Back);
    assert_eq!(
        config.data_type(TransmissionType::Energy, mekanism_api::RelativeSide::Front),
        Some(DataType::Output)
    );
    assert_eq!(
        config.data_type(TransmissionType::Energy, mekanism_api::RelativeSide::Back),
        Some(DataType::Input)
    );
    let mut tag = Compound::new();
    config.serialize(&mut tag);
    config.deserialize(&tag);
    assert_eq!(
        config.data_type(TransmissionType::Energy, mekanism_api::RelativeSide::Front),
        Some(DataType::Output)
    );
    assert!(
        config.config_for(TransmissionType::Fluid).is_none(),
        "a type the component does not carry has no config"
    );
}
