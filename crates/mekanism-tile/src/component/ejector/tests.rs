// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Unit tests for [`TileComponentEjector`]: rotated side config, coloured transporter acceptor
//! ejection, multi-DataType energy side merging, specific menu tracking, and B3 multi-slot
//! shuffle refusal (`TileComponentEjector.java:91,180-320,449-459`, `InventoryUtils.java:160-177`,
//! `TransitRequest.java:85-95`).

use std::sync::{Arc, Mutex};

use mekanism_api::RelativeSide;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::inventory::InventorySlot;
use mekanism_api::resource::LargeResourceStack;
use mekanism_api::text::EnumColor;
use mekanism_capabilities::BasicEnergyContainer;
use mekanism_capabilities::holder::container::InventorySlotInfo;
use mekanism_capabilities::holder::single::EnergySlotInfo;
use mekanism_components::side_config::{DataType, TransmissionType};
use mekanism_menus::sync::TrackedList;
use mod_api::prelude::ItemsHost;
use mod_api::testing::FakeHost;
use mod_api::{
    Direction, Identifier, ItemResource, ItemStack, LegacyRandomSource, LevelRef, Overanswered,
    RandomSource, ServerHost, TransactionContext, TransactionError,
};

use super::{
    EjectItemError, NO_COLOR, TileComponentEjector, TransporterEjector, color_index, read_color,
};
use crate::component::TileComponent;
use crate::component::config::TileComponentConfig;
use crate::component::host::{ComponentHost, DetachedHost};

/// Same process-wide item table as `component/tests.rs` (`TEST_ITEMS`), so parallel tests resolve
/// the same keys cleanly.
const TEST_ITEMS: [&str; 3] = ["minecraft:stone", "minecraft:cobblestone", "minecraft:dirt"];

fn item_key(id: &str) -> mod_api::ItemKey {
    let mut host = FakeHost::new();
    let ids = TEST_ITEMS
        .iter()
        .map(|name| Identifier::parse(name).expect("valid test item id"));
    let _ = host.registries.resolve_items(ids);
    host.item_key(&Identifier::parse(id).expect("valid item id"))
        .expect("resolved test item")
}

fn resource(id: &str, count: u32) -> ItemResource {
    ItemResource::of(&ItemStack::new(item_key(id), count).expect("positive count"))
}

fn slot_with(id: &str, count: u32) -> Arc<dyn InventorySlot> {
    let slot = mekanism_inventory::BasicInventorySlot::create(
        64,
        |_, _| true,
        |_, _| true,
        |_, _| true,
        None,
        None,
        None,
        0,
        0,
    );
    slot.set_contents(
        LargeResourceStack::of(resource(id, count), i64::from(count)).expect("positive count"),
        None,
    )
    .expect("slot accepts contents");
    slot
}

/// A real coloured transporter bridge backed by a destination chest on the far side of the pipe
/// (`TransitRequest.java:89-93`, `TransporterUtils.java:91-97`).
struct ColouredTransporterBridge {
    pipe_pos: [i32; 3],
    destination_pos: [i32; 3],
    destination_face: Direction,
    pipe_color: Option<EnumColor>,
    acceptor_strict_color: Option<EnumColor>,
    seen_colors: Mutex<Vec<Option<EnumColor>>>,
}

impl TransporterEjector for ColouredTransporterBridge {
    fn eject_into_transporter(
        &self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        _from_pos: [i32; 3],
        _side: Direction,
        target_pos: [i32; 3],
        resource: &ItemResource,
        amount: i32,
        output_color: Option<EnumColor>,
        tx: &TransactionContext,
    ) -> Option<Result<i32, TransactionError<Overanswered>>> {
        if target_pos != self.pipe_pos {
            return None;
        }
        // `TransitRequest.java:91`: `EnumColor color = outputColor == null ? transporter.getColor() : outputColor;`
        let effective_color = output_color.or(self.pipe_color);
        self.seen_colors.lock().unwrap().push(effective_color);
        // `TransporterUtils.java:91-97`: strict input refuses mismatched colours before inserting.
        if let Some(required) = self.acceptor_strict_color
            && effective_color != Some(required)
        {
            return Some(Ok(0));
        }
        let Some(handler) = level.capability(
            host,
            &mod_api::ITEMS,
            self.destination_pos,
            Some(self.destination_face),
        ) else {
            return Some(Ok(0));
        };
        Some(
            handler
                .insert(host, tx, resource, amount as u32)
                .map(|moved| moved as i32),
        )
    }
}

/// Rotated side config: a machine facing East has `RelativeSide::Right == Direction::North` and
/// `RelativeSide::Left == Direction::South` (`RelativeSide.fromDirections`). Only sides carrying an
/// outputting `DataType` receive items; `DataType::Input` and `DataType::None` never receive.
#[test]
fn ejection_respects_rotated_side_config_and_ignores_non_output_sides() {
    let mut server = FakeHost::new();
    let host: Arc<dyn ComponentHost> = Arc::new(DetachedHost::facing(Direction::East));
    let config = TileComponentConfig::new(Arc::clone(&host), &[TransmissionType::Item]);
    let item_cfg = config.config_for(TransmissionType::Item).unwrap();
    let slot = slot_with("minecraft:stone", 4);
    item_cfg.add_slot_info(
        DataType::Input,
        Arc::new(InventorySlotInfo {
            can_input: true,
            can_output: false,
            slots: vec![Arc::clone(&slot)],
        }),
    );
    item_cfg.add_slot_info(
        DataType::Output,
        Arc::new(InventorySlotInfo {
            can_input: false,
            can_output: true,
            slots: vec![Arc::clone(&slot)],
        }),
    );
    // Facing East: Right = North ([0, 64, -1]), Left = South ([0, 64, 1]).
    item_cfg.set_data_type(DataType::Input, RelativeSide::Left);
    item_cfg.set_data_type(DataType::Output, RelativeSide::Right);
    item_cfg.set_ejecting(true);

    let ejector =
        TileComponentEjector::new(host).set_output_data(&config, &[TransmissionType::Item]);
    let level = server.level.level();
    server.level.block_entity([0, 64, 0]);
    server.level.block_entity([0, 64, -1]).with_items(2); // North (Right -> Output)
    server.level.block_entity([0, 64, 1]).with_items(2); // South (Left -> Input)
    server.level.block_entity([1, 64, 0]).with_items(2); // East (Front -> None)

    ejector.tick_server(&mut server, level, [0, 64, 0]);

    assert_eq!(slot.amount_as_int(), 0);
    assert_eq!(
        server
            .level
            .block_entity([0, 64, -1])
            .items
            .as_ref()
            .unwrap()
            .count("minecraft:stone"),
        4,
        "output reached North (Right when facing East)"
    );
    assert_eq!(
        server
            .level
            .block_entity([0, 64, 1])
            .items
            .as_ref()
            .unwrap()
            .count("minecraft:stone"),
        0,
        "Input face received nothing"
    );
    assert_eq!(
        server
            .level
            .block_entity([1, 64, 0])
            .items
            .as_ref()
            .unwrap()
            .count("minecraft:stone"),
        0,
        "None face received nothing"
    );
}

/// Coloured transporter ejection (`TransitRequest.java:89-93`, `TransporterUtils.java:91-97`):
/// - `output_color` overrides the transporter's own colour;
/// - `None` falls back to the transporter's colour;
/// - a strict acceptor refuses mismatched colours without touching the source slot.
#[test]
fn coloured_transporter_ejection_respects_output_colour_and_strict_acceptor() {
    let mut server = FakeHost::new();
    let host: Arc<dyn ComponentHost> = Arc::new(DetachedHost::facing(Direction::North));
    let config = TileComponentConfig::new(Arc::clone(&host), &[TransmissionType::Item]);
    let item_cfg = config.config_for(TransmissionType::Item).unwrap();
    let slot = slot_with("minecraft:stone", 3);
    item_cfg.add_slot_info(
        DataType::Output,
        Arc::new(InventorySlotInfo {
            can_input: false,
            can_output: true,
            slots: vec![Arc::clone(&slot)],
        }),
    );
    item_cfg.set_data_type(DataType::Output, RelativeSide::Front);
    item_cfg.set_ejecting(true);

    let bridge = Arc::new(ColouredTransporterBridge {
        pipe_pos: [0, 64, -1],
        destination_pos: [0, 64, -2],
        destination_face: Direction::South,
        pipe_color: Some(EnumColor::DarkBlue),
        acceptor_strict_color: Some(EnumColor::Red),
        seen_colors: Mutex::new(Vec::new()),
    });
    let ejector = TileComponentEjector::new(host)
        .set_output_data(&config, &[TransmissionType::Item])
        .set_transporter_ejector(Arc::clone(&bridge) as Arc<dyn TransporterEjector>);

    let level = server.level.level();
    server.level.block_entity([0, 64, 0]);
    server.level.block_entity([0, 64, -2]).with_items(2);

    // 1) No ejector output colour -> falls back to transporter's DarkBlue -> strict Red refuses.
    ejector.tick_server(&mut server, level, [0, 64, 0]);
    assert_eq!(slot.amount_as_int(), 3, "mismatched colour moved nothing");
    assert_eq!(
        *bridge.seen_colors.lock().unwrap(),
        vec![Some(EnumColor::DarkBlue)]
    );

    // Wait out the 10-tick delay (`TICKS_PER_HALF_SECOND`).
    for _ in 0..10 {
        ejector.tick_server(&mut server, level, [0, 64, 0]);
    }

    // 2) Set ejector output colour to Red -> overrides transporter's DarkBlue -> strict Red accepts.
    ejector.set_output_color(Some(EnumColor::Red));
    ejector.tick_server(&mut server, level, [0, 64, 0]);
    assert_eq!(slot.amount_as_int(), 0, "matching Red colour emptied slot");
    assert_eq!(
        server
            .level
            .block_entity([0, 64, -2])
            .items
            .as_ref()
            .unwrap()
            .count("minecraft:stone"),
        3
    );
    assert_eq!(
        *bridge.seen_colors.lock().unwrap(),
        vec![Some(EnumColor::DarkBlue), Some(EnumColor::Red)]
    );
}

/// B3 (`InventoryUtils.java:160-177`): multi-slot ejection without an independent shuffle stream
/// returns `Err(EjectItemError::UnsupportedMultiSlotShuffle)` and leaves both source slots and the
/// destination inventory untouched. With an explicit `RandomSource`, it shuffles in exact Java
/// `Collections.shuffle` Fisher-Yates order (`for (int i = size; i > 1; i--) swap(i - 1, rnd.nextInt(i))`).
#[test]
fn multi_slot_ejection_refuses_without_shuffle_stream_and_matches_java_shuffle_with_explicit_rng() {
    let mut server = FakeHost::new();
    let host: Arc<dyn ComponentHost> = Arc::new(DetachedHost::facing(Direction::North));
    let config = TileComponentConfig::new(Arc::clone(&host), &[TransmissionType::Item]);
    let item_cfg = config.config_for(TransmissionType::Item).unwrap();
    let slot_a = slot_with("minecraft:stone", 2);
    let slot_b = slot_with("minecraft:cobblestone", 2);
    let slot_c = slot_with("minecraft:dirt", 2);
    item_cfg.add_slot_info(
        DataType::Output,
        Arc::new(InventorySlotInfo {
            can_input: false,
            can_output: true,
            slots: vec![
                Arc::clone(&slot_a),
                Arc::clone(&slot_b),
                Arc::clone(&slot_c),
            ],
        }),
    );
    item_cfg.set_data_type(DataType::Output, RelativeSide::Front);
    item_cfg.set_ejecting(true);

    let ejector =
        TileComponentEjector::new(host).set_output_data(&config, &[TransmissionType::Item]);
    let level = server.level.level();
    server.level.block_entity([0, 64, 0]);
    // 1-slot destination chest so only the FIRST shuffled item fits!
    server.level.block_entity([0, 64, -1]).with_items(1);

    // Default (no independent shuffle stream) -> B3 refusal; nothing moves.
    let err = ejector
        .tick_server_with_shuffle(&mut server, level, [0, 64, 0], None)
        .expect_err("multi-slot without independent stream must refuse (B3)");
    assert_eq!(
        err,
        EjectItemError::UnsupportedMultiSlotShuffle { slot_count: 3 }
    );
    assert_eq!(slot_a.amount_as_int(), 2);
    assert_eq!(slot_b.amount_as_int(), 2);
    assert_eq!(slot_c.amount_as_int(), 2);
    assert_eq!(
        server
            .level
            .block_entity([0, 64, -1])
            .items
            .as_ref()
            .unwrap()
            .count("minecraft:stone")
            + server
                .level
                .block_entity([0, 64, -1])
                .items
                .as_ref()
                .unwrap()
                .count("minecraft:cobblestone")
            + server
                .level
                .block_entity([0, 64, -1])
                .items
                .as_ref()
                .unwrap()
                .count("minecraft:dirt"),
        0
    );

    // Wait out the 10-tick delay.
    for _ in 0..10 {
        ejector
            .tick_server_with_shuffle(&mut server, level, [0, 64, 0], None)
            .expect("cooldown ticks do not invoke shuffle");
    }

    // Compute exact Java `Collections.shuffle` order for seed 42 over [0, 1, 2].
    let mut oracle = LegacyRandomSource::new(42);
    let mut expected_order = [0usize, 1, 2];
    for end in (2..=3i32).rev() {
        let swap = oracle.next_int_bound(end) as usize;
        expected_order.swap(end as usize - 1, swap);
    }
    let expected_first = TEST_ITEMS[expected_order[0]];

    let mut rng = LegacyRandomSource::new(42);
    ejector
        .tick_server_with_shuffle(&mut server, level, [0, 64, 0], Some(&mut rng))
        .expect("explicit shuffle stream succeeds");
    assert_eq!(
        server
            .level
            .block_entity([0, 64, -1])
            .items
            .as_ref()
            .unwrap()
            .count(expected_first),
        2,
        "first slot in exact Collections.shuffle order ejected"
    );
}

/// `TileComponentEjector.java:180-232`: when the same `IEnergyContainer` backs both `Output` and
/// `InputOutput` on different faces, its sides merge into one target set so energy splits evenly
/// across all faces in one `EnergyUtils.emit` call.
#[test]
fn energy_ejection_merges_sides_across_output_and_input_output_data_types() {
    let mut server = FakeHost::new();
    let host: Arc<dyn ComponentHost> = Arc::new(DetachedHost::facing(Direction::North));
    let budget = BasicEnergyContainer::create(1_000, |_| true, |_| true, None).unwrap();
    budget.set_energy(1_000, None).unwrap();
    let container: Arc<dyn EnergyContainer> = Arc::new(budget.clone());

    let config = TileComponentConfig::new(Arc::clone(&host), &[TransmissionType::Energy]);
    let energy = config.config_for(TransmissionType::Energy).unwrap();
    energy.add_slot_info(
        DataType::Output,
        Arc::new(EnergySlotInfo {
            can_input: false,
            can_output: true,
            container: Some(Arc::clone(&container)),
        }),
    );
    energy.add_slot_info(
        DataType::InputOutput,
        Arc::new(EnergySlotInfo {
            can_input: true,
            can_output: true,
            container: Some(Arc::clone(&container)),
        }),
    );
    energy.set_data_type(DataType::Output, RelativeSide::Front); // North
    energy.set_data_type(DataType::InputOutput, RelativeSide::Back); // South
    energy.set_ejecting(true);

    let ejector = TileComponentEjector::energy(host, Arc::new(|| 1_000))
        .set_output_data(&config, &[TransmissionType::Energy]);
    let level = server.level.level();
    server.level.block_entity([0, 64, 0]);
    server.level.block_entity([0, 64, -1]).energy =
        Some(mod_api::testing::FakeBattery::new(0, 10_000));
    server.level.block_entity([0, 64, 1]).energy =
        Some(mod_api::testing::FakeBattery::new(0, 10_000));

    ejector.tick_server(&mut server, level, [0, 64, 0]);

    let north = level
        .capability(
            &mut server,
            &mod_api::ENERGY,
            [0, 64, -1],
            Some(Direction::South),
        )
        .unwrap()
        .amount(&mut server);
    let south = level
        .capability(
            &mut server,
            &mod_api::ENERGY,
            [0, 64, 1],
            Some(Direction::North),
        )
        .unwrap()
        .amount(&mut server);
    assert_eq!((north, south), (500, 500));
    assert_eq!(budget.amount_as_long(), 0);
}

/// `TileComponentEjector.getSpecificSyncableData` (`TileComponentEjector.java:450-459`):
/// strict_input, output_color, and six input_colors in `RelativeSide::ALL` order.
#[test]
fn ejector_specific_tracking_emits_only_changed_fields() {
    let host: Arc<dyn ComponentHost> = Arc::new(DetachedHost::facing(Direction::North));
    let ejector = TileComponentEjector::new(host);
    let mut tracked = TrackedList::new();
    ejector.track(&mut tracked);
    assert_eq!(tracked.len(), 8);

    let initial = tracked.take_all();
    assert_eq!(initial.data.len(), 8);
    assert_eq!(initial.data[0].value, 0); // strict_input = false
    assert_eq!(initial.data[1].value, NO_COLOR);
    assert!(initial.data[2..].iter().all(|d| d.value == NO_COLOR));

    // Unchanged tick emits no delta.
    assert!(tracked.take_dirty().data.is_empty());

    // Mutate strict_input, output_color, and Left input_color (ordinal 1 -> slot 3).
    ejector.set_strict_input(true);
    ejector.set_output_color(Some(EnumColor::Red));
    ejector.set_input_color(RelativeSide::Left, Some(EnumColor::Indigo));

    let dirty = tracked.take_dirty();
    assert_eq!(
        dirty
            .data
            .iter()
            .map(|u| (u.slot, u.value))
            .collect::<Vec<_>>(),
        vec![
            (0, 1),
            (1, color_index(Some(EnumColor::Red))),
            (
                2 + RelativeSide::Left.ordinal() as i32,
                color_index(Some(EnumColor::Indigo))
            ),
        ]
    );
    assert_eq!(read_color(dirty.data[1].value), Some(EnumColor::Red));
    assert!(tracked.take_dirty().data.is_empty());
}
