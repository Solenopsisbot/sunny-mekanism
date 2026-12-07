// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use super::*;
use crate::content::storage::{register_machine, remove_machine};
use mekanism_inventory::slot::BasicInventorySlot;
use mekanism_test_host::TestHost;
use mod_api::prelude::{BlockEntitiesHost, ItemsHost};
use mod_api::{HostTransaction, Identifier};

const CLOSED: MachineItemFace = MachineItemFace::new(&[], false, false);
// BasicContainerHolder.java:25–46 and TileEntityDigitalMiner.java:218–237.
// A reduced holder with one stock slot, one internal slot, and two private upgrade positions.
const BACK: MachineItemFace = MachineItemFace::new(&[1], false, true);
const TOP: MachineItemFace = MachineItemFace::new(&[1], true, false);
const LAYOUT: MachineStorageLayout =
    MachineStorageLayout::new(&[None, None, Some(0), Some(1)], &[1], &[1])
        .with_faces(&[CLOSED, CLOSED, CLOSED, BACK, TOP, CLOSED]);

#[test]
fn back_tracks_the_rotated_block() {
    use Direction::{East, North, South, Up, West};
    for (facing, back, closed) in [(North, South, West), (East, West, South)] {
        let input = Projection::new(LAYOUT, 2, facing, Some(Up));
        assert_eq!(
            (input.handler_slot(0), input.can_insert, input.can_extract),
            (Some(1), true, false)
        );
        let output = Projection::new(LAYOUT, 2, facing, Some(back));
        assert_eq!(
            (
                output.handler_slot(0),
                output.can_insert,
                output.can_extract
            ),
            (Some(1), false, true)
        );
        assert_eq!(Projection::new(LAYOUT, 2, facing, Some(closed)).size, 0);
    }
}

#[test]
fn mapped_transfers_obey_the_face_predicate_resident_and_caller_transaction() {
    struct Fixture;
    #[mod_api::__subscriptions]
    impl mod_api::Hooks for Fixture {
        fn register(&self, registrar: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
            let menu = MachineMenu {
                block: "mekanism:dimensional_stabilizer",
                slots: 4,
                inputs: LAYOUT.inputs,
                outputs: LAYOUT.outputs,
            };
            register(registrar, &menu, LAYOUT);
        }
    }
    mod_api::testing::run_parts(&[mod_api::ModEntry::new("mekanism", Box::new(Fixture))]).unwrap();
    mod_api::testing::with_recipe_types(&[], || {
        let mut host = TestHost::default();
        let stone = Identifier::parse("minecraft:stone").unwrap();
        let coal = Identifier::parse("minecraft:coal").unwrap();
        crate::test_items::resolve(&mut host.fake);
        let resource = |id: &Identifier| {
            ItemResource::of(&ItemStack::new(host.fake.item_key(id).unwrap(), 1).unwrap())
        };
        let stone = resource(&stone);
        let coal = resource(&coal);
        let stock = stone.clone();
        let slot = BasicInventorySlot::at_predicates(
            |_, _| true,
            move |item, _| *item == stock,
            None,
            0,
            0,
        );
        // A single-slot transfer does not need the shared fixture to supply item prototype limits.
        slot.set_obey_stack_limit(false);
        let pos = [214, 73, -821];
        let level = host.fake.level.level();
        host.fake.level.block_entity(pos);
        let entity = host.block_entity(level, pos).unwrap();
        for i in 0..2 {
            host.slots.insert((entity, i), Ok(None));
        }
        let upgrades = mekanism_tile::component::upgrade::MachineUpgrades::new(
            mekanism_blocks::block_type("mekanism:digital_miner").unwrap(),
        )
        .unwrap();
        assert!(register_machine(
            entity,
            LAYOUT,
            vec![BasicInventorySlot::at(None, 0, 0), slot.clone()],
            &[None, None],
            Some(upgrades.component().as_ref().clone())
        ));
        let handler = |side| MachineItems {
            at: BlockSide { level, pos, side },
            entity,
            directional: None,
        };
        let top = handler(Some(Direction::Up));
        let back = handler(Some(Direction::South));
        let closed = handler(Some(Direction::East));
        let unsided = handler(None);
        assert_eq!(unsided.size(&mut host), 2);
        assert_eq!(top.size(&mut host), 1);
        assert_eq!(top.backing(&mut host, 0).unwrap().slot, 1);
        assert_eq!(closed.size(&mut host), 0);
        assert!(top.backing(&mut host, 1).is_none());
        // BasicResourceContainer.java:93–106: a valid resident need not be insertable.
        assert!(top.is_valid(&mut host, 0, &coal));
        assert!(back.is_valid(&mut host, 0, &stone));
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(top.insert_at(host, tx, 0, &coal, 1), Ok(0));
            assert_eq!(back.insert_at(host, tx, 0, &stone, 1), Ok(0));
            assert_eq!(closed.insert_at(host, tx, 0, &stone, 1), Ok(0));
            assert_eq!(unsided.insert_at(host, tx, 1, &stone, 1), Ok(0));
            Ok(())
        })
        .unwrap();
        assert_eq!(entity.item_slot(&host, 1), Ok(None));
        let outcome = host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(top.insert_at(host, tx, 0, &stone, 1), Ok(1));
            assert_eq!(back.resource(host, 0), Some(stone.clone()));
            assert_eq!(top.extract_at(host, tx, 0, &stone, 1), Ok(0));
            Err(())
        });
        assert!(outcome.is_err());
        assert!(slot.is_empty());
        assert_eq!(entity.item_slot(&host, 1), Ok(None));
        assert!(!host.dirty_entities.contains(&entity));
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(top.insert_at(host, tx, 0, &stone, 1), Ok(1));
            Ok(())
        })
        .unwrap();
        assert_eq!(entity.item_slot(&host, 0), Ok(None));
        assert_eq!(entity.item_slot(&host, 1), Ok(stone.to_stack(1)));
        assert_eq!(back.amount(&mut host, 0), 1);
        assert!(host.dirty_entities.contains(&entity));
        let outcome = host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(back.extract_at(host, tx, 0, &stone, 1), Ok(1));
            assert_eq!(entity.item_slot(host, 1), Ok(None));
            Err(())
        });
        assert!(outcome.is_err());
        assert_eq!(entity.item_slot(&host, 1), Ok(stone.to_stack(1)));
        assert!(host.fake.level.remove_block_entity(pos).is_some());
        host.fake.level.block_entity(pos);
        let replacement = host.block_entity(level, pos).unwrap();
        host.slots.insert((replacement, 1), Ok(coal.to_stack(1)));
        assert_eq!(back.size(&mut host), 0);
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                back.extract_at(host, tx, 0, &stone, 1),
                Err(TransactionError::Unavailable)
            );
            Ok(())
        })
        .unwrap();
        assert_eq!(replacement.item_slot(&host, 1), Ok(coal.to_stack(1)));
        remove_machine(entity);
    });
}

/// One relative face as Java's default side config leaves it: the handler slots it lists and
/// whether the holder's proxy lets an external caller insert into and extract from them
/// (`InventorySlotInfo(canInsert, canExtract, slots)`, `ProxyHandler.java:21–26`). Sides are in
/// `RelativeSide::ALL` order: front, left, right, back, top, bottom.
#[derive(Clone, Copy)]
struct ExpectedFace(&'static [usize], bool, bool);

const IN0: ExpectedFace = ExpectedFace(&[0], true, false);
const OUT1: ExpectedFace = ExpectedFace(&[1], false, true);
const CLOSED_FACE: ExpectedFace = ExpectedFace(&[], false, false);

/// One handler slot each, by index: a face lists a static slice.
const ONE_SLOT: [&[usize]; 8] = [&[0], &[1], &[2], &[3], &[4], &[5], &[6], &[7]];

fn io(
    inputs: &'static [usize],
    outputs: &'static [usize],
    energy: usize,
    both: bool,
) -> [ExpectedFace; 6] {
    // `LightConfigInfo.MACHINE` (AttachedSideConfig.java:236): every side an input but the
    // right output and the back energy.
    [
        ExpectedFace(inputs, true, both),
        ExpectedFace(inputs, true, both),
        ExpectedFace(outputs, both, true),
        ExpectedFace(ONE_SLOT[energy], true, true),
        ExpectedFace(inputs, true, both),
        ExpectedFace(inputs, true, both),
    ]
}

fn io_extra(
    inputs: &'static [usize],
    outputs: &'static [usize],
    extra: usize,
    energy: usize,
) -> [ExpectedFace; 6] {
    // `LightConfigInfo.EXTRA_MACHINE` (AttachedSideConfig.java:237): the machine layout, with
    // the bottom the extra slot (`setupItemIOExtraConfig`, TileComponentConfig.java:198–206).
    let mut faces = io(inputs, outputs, energy, false);
    faces[5] = ExpectedFace(ONE_SLOT[extra], true, true);
    faces
}

const STOCK: &[usize] = &[
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26,
];
const RESULTS: &[usize] = &[28, 29, 30, 31, 32, 33];
const GRID_INPUTS: &[usize] = &[
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18,
];
/// One slot, both ways, on every side: each of the three tiles keeps a single slot
/// (TileEntityFuelwoodHeater.java:58, TileEntityResistiveHeater.java:88,
/// TileEntitySeismicVibrator.java:58).
const ONE_SLOT_ALL_SIDES: [ExpectedFace; 6] = [ExpectedFace(&[0], true, true); 6];

/// Every distinct default face configuration among the families, in Java handler coordinates.
fn configurations() -> Vec<(&'static str, [ExpectedFace; 6])> {
    let mut v = vec![
        // `LightConfigInfo.MACHINE` + `setupItemIOConfig(input, output, energy, false)`
        // (TileEntityEnergizedSmelter, TileEntityOsmiumCompressor, TileEntityPrecisionSawmill,
        // TileEntityIsotopicCentrifuge, TileEntityPressurizedReactionChamber).
        ("mekanism:energized_smelter", io(&[0], &[1], 2, false)),
        ("mekanism:osmium_compressor", io(&[0], &[2], 3, false)),
        ("mekanism:precision_sawmill", io(&[0], &[1, 2], 3, false)),
        (
            "mekanism:pressurized_reaction_chamber",
            io(&[0], &[1], 2, false),
        ),
        // `setupItemIOExtraConfig` under EXTRA_MACHINE (TileEntityCombiner.java:90,
        // TileEntityMetallurgicInfuser.java:116, TileEntityChemicalInjectionChamber,
        // TileEntityAntiprotonicNucleosynthesizer.java:115, TileEntityPaintingMachine.java:110).
        ("mekanism:combiner", io_extra(&[0], &[2], 1, 3)),
        ("mekanism:metallurgic_infuser", io_extra(&[1], &[2], 0, 3)),
        (
            // Both chambers are `TileEntityAdvancedElectricMachine`s: input 0, secondary 1,
            // output 2, energy 3 (TileEntityAdvancedElectricMachine.java:116,162–168).
            "mekanism:chemical_injection_chamber",
            io_extra(&[0], &[2], 1, 3),
        ),
        ("mekanism:purification_chamber", io_extra(&[0], &[2], 1, 3)),
        (
            "mekanism:antiprotonic_nucleosynthesizer",
            io_extra(&[1], &[2], 0, 3),
        ),
        ("mekanism:painting_machine", io_extra(&[1], &[2], 0, 3)),
        // `alwaysAllow` on both roles (TileEntityChemicalWasher.java:114,
        // TileEntityRotaryCondensentrator.java:132).
        ("mekanism:chemical_washer", io(&[0], &[2, 1], 3, true)),
        (
            "mekanism:rotary_condensentrator",
            io(&[0, 2], &[1, 3], 4, true),
        ),
        // `AttachedSideConfig.CENTRIFUGE` drops the top input (AttachedSideConfig.java:144–150).
        (
            "mekanism:isotopic_centrifuge",
            [
                IN0,
                IN0,
                OUT1,
                ExpectedFace(&[2], true, true),
                CLOSED_FACE,
                IN0,
            ],
        ),
        // `TWO_INPUT_ITEM`: front the output, left and right one input each, back the energy
        // (AttachedSideConfig.java:279–287; TileEntityChemicalInfuser.java:110–114,
        // TileEntityPigmentMixer).
        (
            "mekanism:chemical_infuser",
            [
                ExpectedFace(&[2], true, true),
                ExpectedFace(&[0], true, true),
                ExpectedFace(&[1], true, true),
                ExpectedFace(&[3], true, true),
                CLOSED_FACE,
                CLOSED_FACE,
            ],
        ),
        (
            "mekanism:pigment_mixer",
            [
                ExpectedFace(&[2], true, true),
                ExpectedFace(&[0], true, true),
                ExpectedFace(&[1], true, true),
                ExpectedFace(&[3], true, true),
                CLOSED_FACE,
                CLOSED_FACE,
            ],
        ),
        // `TWO_OUTPUT_ITEM` (AttachedSideConfig.java:263–270; TileEntityElectrolyticSeparator.java:150–154).
        (
            "mekanism:electrolytic_separator",
            [
                ExpectedFace(&[0], true, true),
                ExpectedFace(&[1], true, true),
                ExpectedFace(&[2], true, true),
                ExpectedFace(&[3], true, true),
                CLOSED_FACE,
                CLOSED_FACE,
            ],
        ),
        // `AttachedSideConfig.SNA`: `LightConfigInfo.without(OUT_NO_EJECT, TOP)` — every side
        // except `TOP` and `RIGHT` is `DataType.INPUT` (including `BACK`, no `ENERGY` side;
        // AttachedSideConfig.java:151–156, 239; TileEntitySolarNeutronActivator.java:100–102).
        (
            "mekanism:solar_neutron_activator",
            [IN0, IN0, OUT1, IN0, CLOSED_FACE, IN0],
        ),
        // `setupIOConfig(ITEM, input, output)` under `OUT_NO_EJECT`
        // (TileEntityOredictionificator.java:61, MekanismBlocks.java:763).
        (
            "mekanism:oredictionificator",
            [IN0, IN0, OUT1, IN0, IN0, IN0],
        ),
        // `MekContainerHelper.forSide` with explicit sides: the pump and the plenisher expose
        // their container on top, their empty container below and their energy behind
        // (TileEntityElectricPump.java:137–141, TileEntityFluidicPlenisher.java:116–120), the
        // stabilizer only its energy (TileEntityDimensionalStabilizer.java:86–87).
        (
            "mekanism:electric_pump",
            [
                CLOSED_FACE,
                CLOSED_FACE,
                CLOSED_FACE,
                ExpectedFace(&[2], true, true),
                ExpectedFace(&[0], true, true),
                ExpectedFace(&[1], true, true),
            ],
        ),
        (
            "mekanism:dimensional_stabilizer",
            [
                CLOSED_FACE,
                CLOSED_FACE,
                CLOSED_FACE,
                ExpectedFace(&[0], true, true),
                CLOSED_FACE,
                CLOSED_FACE,
            ],
        ),
        // A holder with no sided container reaches every side with all of its containers
        // (BasicContainerHolder.java:35–39; TileEntityFuelwoodHeater.java:57–58).
        ("mekanism:fuelwood_heater", ONE_SLOT_ALL_SIDES),
        ("mekanism:seismic_vibrator", ONE_SLOT_ALL_SIDES),
        ("mekanism:resistive_heater", ONE_SLOT_ALL_SIDES),
        // The miner's replacement stock: inserted from the top, extracted from the back, and
        // the energy slot on no side (TileEntityDigitalMiner.java:228–237).
        (
            "mekanism:digital_miner",
            [
                CLOSED_FACE,
                CLOSED_FACE,
                CLOSED_FACE,
                ExpectedFace(STOCK, false, true),
                ExpectedFace(STOCK, true, false),
                CLOSED_FACE,
            ],
        ),
        // `setupItemIOConfig` plus the formula slot as EXTRA (TileEntityFormulaicAssemblicator.java:133–140).
        (
            "mekanism:formulaic_assemblicator",
            [
                ExpectedFace(GRID_INPUTS, true, false),
                ExpectedFace(GRID_INPUTS, true, false),
                ExpectedFace(RESULTS, false, true),
                ExpectedFace(&[34], true, true),
                ExpectedFace(GRID_INPUTS, true, false),
                ExpectedFace(&[0], true, true),
            ],
        ),
        // The importer keeps no inventory; the exporter's transporter slot sits behind it and
        // takes nothing from outside (TileEntityQIOImporter, TileEntityQIOExporter.java:86–91,
        // InternalInventorySlot.java:16–19).
        ("mekanism:qio_importer", [CLOSED_FACE; 6]),
        (
            "mekanism:qio_exporter",
            [
                CLOSED_FACE,
                CLOSED_FACE,
                CLOSED_FACE,
                ExpectedFace(&[0], false, false),
                CLOSED_FACE,
                CLOSED_FACE,
            ],
        ),
        // `TileEntityFactory.java:142–155`: a basic smelting factory's three lanes and its
        // charging slot; a combining factory (EXTRA_MACHINE, MekanismBlocks.java:1124) adds the
        // extra slot below.
        (
            "mekanism:basic_smelting_factory",
            [
                ExpectedFace(&[0, 2, 4], true, false),
                ExpectedFace(&[0, 2, 4], true, false),
                ExpectedFace(&[1, 3, 5], false, true),
                ExpectedFace(&[6], true, true),
                ExpectedFace(&[0, 2, 4], true, false),
                ExpectedFace(&[0, 2, 4], true, false),
            ],
        ),
        (
            "mekanism:basic_combining_factory",
            [
                ExpectedFace(&[0, 2, 4], true, false),
                ExpectedFace(&[0, 2, 4], true, false),
                ExpectedFace(&[1, 3, 5], false, true),
                ExpectedFace(&[7], true, true),
                ExpectedFace(&[0, 2, 4], true, false),
                ExpectedFace(&[6], true, true),
            ],
        ),
    ];
    // The pigment extractor and the liquifier are MACHINE too (CHEMICAL_OUT_MACHINE, LIQUIFIER).
    v.push(("mekanism:pigment_extractor", io(&[0], &[1], 2, false)));
    v.push((
        "mekanism:nutritional_liquifier",
        io(&[0, 2], &[1, 3], 4, false),
    ));
    v.push(("mekanism:chemical_crystallizer", io(&[0], &[1], 2, false)));
    v.push((
        "mekanism:chemical_dissolution_chamber",
        io_extra(&[1], &[2], 0, 3),
    ));
    v
}

/// Each family's static faces are Java's default side config for its machine, and a quarter
/// turn moves them with the block: the face behind a north-facing machine is the face to the
/// west of an east-facing one (`RelativeSide.fromDirections`).
#[test]
fn family_faces_follow_the_java_side_config_and_turn_with_the_block() {
    let layout = |block: &str| {
        crate::content::FAMILIES
            .iter()
            .filter_map(|family| family.storage_layout(block))
            .next()
            .unwrap_or_else(|| panic!("{block} declares no layout"))
    };
    for (block, faces) in configurations() {
        let layout = layout(block);
        assert!(layout.has_projected_faces(), "{block}: projected");
        let count = layout.container_slots()
            + if block == "mekanism:qio_exporter" {
                1
            } else {
                0
            };
        for facing in [Direction::North, Direction::East] {
            // Absolute sides of the left, right and back faces before and after the turn.
            let (left, right, back) = match facing {
                Direction::North => (Direction::East, Direction::West, Direction::South),
                Direction::East => (Direction::South, Direction::North, Direction::West),
                _ => unreachable!(),
            };
            for (side, expected) in [
                (facing, &faces[0]),
                (left, &faces[1]),
                (right, &faces[2]),
                (back, &faces[3]),
                (Direction::Up, &faces[4]),
                (Direction::Down, &faces[5]),
            ] {
                let face = Projection::new(layout, count, facing, Some(side));
                assert_eq!(
                    (face.slots, face.can_insert, face.can_extract),
                    (Some(expected.0), expected.1, expected.2),
                    "{block}: {facing:?} {side:?}"
                );
                assert_eq!(face.size, expected.0.len(), "{block}: {facing:?} {side:?}");
            }
        }
        // An unsided (internal) query sees every persisted handler, read-only.
        let internal = Projection::new(layout, count, Direction::North, None);
        assert_eq!(
            (internal.size, internal.can_insert, internal.can_extract),
            (count, false, false),
            "{block}"
        );
        // A layout without projected faces keeps every handler on every side.
        let plain = Projection::new(
            MachineStorageLayout::new(&[Some(0), Some(1)], &[0], &[1]),
            2,
            Direction::East,
            Some(Direction::Up),
        );
        assert_eq!((plain.size, plain.handler_slot(1)), (2, Some(1)));
    }
}

/// The exporter's transporter slot (`TileEntityQIOExporter.java:86–91`): the block offers an item
/// handler behind it, the slot moves nothing either way (`InternalInventorySlot.java:16–19`), it
/// is no engine container slot, and no other side offers a handler.
#[test]
fn the_exporter_offers_its_transient_slot_behind_it_and_moves_nothing() {
    let layout = crate::content::FAMILIES
        .iter()
        .filter_map(|family| family.storage_layout("mekanism:qio_exporter"))
        .next()
        .expect("the exporter declares a layout");
    mod_api::testing::with_recipe_types(&[], || {
        let mut host = TestHost::default();
        let pos = [8, 64, -3];
        let level = host.fake.level.level();
        host.fake.level.block_entity(pos);
        let entity = host.block_entity(level, pos).unwrap();
        let upgrades = mekanism_tile::component::upgrade::MachineUpgrades::new(
            mekanism_blocks::block_type("mekanism:qio_exporter").unwrap(),
        )
        .unwrap();
        assert!(register_machine(
            entity,
            layout,
            vec![BasicInventorySlot::at(None, 0, 0)],
            &[],
            Some(upgrades.component().as_ref().clone())
        ));
        let handler = |side| MachineItems {
            at: BlockSide { level, pos, side },
            entity,
            directional: None,
        };
        let stone = stone(&mut host);
        let back = handler(Some(Direction::South));
        assert_eq!(back.size(&mut host), 1);
        assert_eq!(back.resource(&mut host, 0), None);
        assert!(back.backing(&mut host, 0).is_none());
        // The slot's item validator is always true (InternalInventorySlot.java:16); only its
        // insert and extract predicates are internal-only.
        assert!(back.is_valid(&mut host, 0, &stone));
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(back.insert_at(host, tx, 0, &stone, 1), Ok(0));
            assert_eq!(back.extract_at(host, tx, 0, &stone, 1), Ok(0));
            Ok(())
        })
        .unwrap();
        // No other side offers a handler. An unsided (internal) query sees the slot, as
        // `getContainers(null)` returns every container (BasicContainerHolder.java:35–39).
        for side in [Some(Direction::Up), Some(Direction::North)] {
            assert_eq!(handler(side).size(&mut host), 0, "{side:?}");
        }
        let internal = handler(None);
        assert_eq!(internal.size(&mut host), 1);
        host.transaction(|host, tx| -> Result<(), ()> {
            assert_eq!(
                internal.insert_at(host, tx, 0, &stone, 1),
                Ok(0),
                "internal-only predicates refuse an external automation type"
            );
            Ok(())
        })
        .unwrap();
        remove_machine(entity);
    });
}

fn stone(host: &mut TestHost) -> ItemResource {
    use mod_api::prelude::ItemsHost as _;
    let id = Identifier::parse("minecraft:stone").unwrap();
    crate::test_items::resolve(&mut host.fake);
    ItemResource::of(&ItemStack::new(host.fake.item_key(&id).unwrap(), 1).unwrap())
}
