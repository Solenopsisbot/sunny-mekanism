// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.
#[path = "pa/fixture.rs"]
mod fixture;

use mekanism::content::{self, FAMILIES, MachineFamily, storage};
use mekanism_api::resource::LargeResourceStack;
use mekanism_blocks::content::blocktype::{FactoryTier, FactoryType, factory_block_id};
use mekanism_test_host::TestHost;
use mekanism_tile::menu_data::TrackedList;
use mod_api::__private::game::RegistrationContextNew as _;
use mod_api::prelude::{BlockEntitiesHost as _, ItemsHost as _, KeysHost as _};
use mod_api::{
    Compound, HostTransaction as _, Identifier, ItemPlace, ItemResource, ItemStack, JavaString,
    LevelRef, MenuRef, MenuSlotBacking, ModEntry, Mods, PlayerRef, Tag, TransactionError,
    testing::FakeHost,
};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Mutex;

/// Serialize harness runs because `mod_api::testing::{run_parts, with_mods}` installs
/// process-wide part tables.
static HARNESS_LOCK: Mutex<()> = Mutex::new(());

/// Every item ID used across the P82 storage matrix tests (resolved once per harness load).
const TEST_ITEMS: [&str; 12] = [
    "minecraft:stone",
    "minecraft:cobblestone",
    "minecraft:dirt",
    "minecraft:iron_ingot",
    "minecraft:gold_ingot",
    "minecraft:redstone",
    "minecraft:stick",
    "minecraft:oak_planks",
    "minecraft:clay",
    "minecraft:clay_ball",
    "minecraft:bucket",
    "minecraft:diamond",
];

/// Independent Java-derived specification for one non-factory machine/QIO block
/// (`mekanism-src@ae01d09a2753`, `MekanismBlocks.java`, `MekanismContainerTypes.java`,
/// `MekanismTileContainer.java:71-90`, `TileComponentUpgrade.java:257-262`).
struct JavaMachineSpec {
    family: &'static str,
    block: &'static str,
    upgrade_prefix: usize,
    handler_slots: usize,
    transient_slots: usize,
    menu_slots: usize,
    mapped_block_slots: bool,
    results: &'static [usize],
    inputs: &'static [usize],
    data_slots: i32,
}

const NON_FACTORY_JAVA_SPECS: [JavaMachineSpec; 38] = [
    // --- E1 (7 basic electric machines) ---
    JavaMachineSpec {
        family: "E1",
        block: "mekanism:enrichment_chamber",
        upgrade_prefix: 2,
        handler_slots: 3,
        transient_slots: 0,
        menu_slots: 5,
        mapped_block_slots: true,
        results: &[1, 3],
        inputs: &[],
        data_slots: 18,
    },
    JavaMachineSpec {
        family: "E1",
        block: "mekanism:osmium_compressor",
        upgrade_prefix: 2,
        handler_slots: 4,
        transient_slots: 0,
        menu_slots: 6,
        mapped_block_slots: true,
        results: &[1, 4],
        inputs: &[],
        data_slots: 21,
    },
    JavaMachineSpec {
        family: "E1",
        block: "mekanism:combiner",
        upgrade_prefix: 2,
        handler_slots: 4,
        transient_slots: 0,
        menu_slots: 6,
        mapped_block_slots: true,
        results: &[1, 4],
        inputs: &[],
        data_slots: 19,
    },
    JavaMachineSpec {
        family: "E1",
        block: "mekanism:crusher",
        upgrade_prefix: 2,
        handler_slots: 3,
        transient_slots: 0,
        menu_slots: 5,
        mapped_block_slots: true,
        results: &[1, 3],
        inputs: &[],
        data_slots: 18,
    },
    JavaMachineSpec {
        family: "E1",
        block: "mekanism:metallurgic_infuser",
        upgrade_prefix: 2,
        handler_slots: 4,
        transient_slots: 0,
        menu_slots: 6,
        mapped_block_slots: true,
        results: &[1, 4],
        inputs: &[],
        data_slots: 21,
    },
    JavaMachineSpec {
        family: "E1",
        block: "mekanism:energized_smelter",
        upgrade_prefix: 2,
        handler_slots: 3,
        transient_slots: 0,
        menu_slots: 5,
        mapped_block_slots: true,
        results: &[1, 3],
        inputs: &[],
        data_slots: 18,
    },
    JavaMachineSpec {
        family: "E1",
        block: "mekanism:precision_sawmill",
        upgrade_prefix: 2,
        handler_slots: 4,
        transient_slots: 0,
        menu_slots: 6,
        mapped_block_slots: true,
        results: &[1, 3, 4],
        inputs: &[],
        data_slots: 19,
    },
    // --- E2 (8 chemical machines) ---
    JavaMachineSpec {
        family: "E2",
        block: "mekanism:purification_chamber",
        upgrade_prefix: 2,
        handler_slots: 4,
        transient_slots: 0,
        menu_slots: 6,
        mapped_block_slots: true,
        results: &[1, 4],
        inputs: &[],
        data_slots: 19,
    },
    JavaMachineSpec {
        family: "E2",
        block: "mekanism:chemical_oxidizer",
        upgrade_prefix: 2,
        handler_slots: 3,
        transient_slots: 0,
        menu_slots: 5,
        mapped_block_slots: true,
        results: &[1],
        inputs: &[],
        data_slots: 18,
    },
    JavaMachineSpec {
        family: "E2",
        block: "mekanism:chemical_infuser",
        upgrade_prefix: 2,
        handler_slots: 4,
        transient_slots: 0,
        menu_slots: 6,
        mapped_block_slots: true,
        results: &[1],
        inputs: &[],
        data_slots: 24,
    },
    JavaMachineSpec {
        family: "E2",
        block: "mekanism:chemical_injection_chamber",
        upgrade_prefix: 2,
        handler_slots: 4,
        transient_slots: 0,
        menu_slots: 6,
        mapped_block_slots: true,
        results: &[1, 4],
        inputs: &[],
        data_slots: 19,
    },
    JavaMachineSpec {
        family: "E2",
        block: "mekanism:chemical_dissolution_chamber",
        upgrade_prefix: 2,
        handler_slots: 4,
        transient_slots: 0,
        menu_slots: 6,
        mapped_block_slots: true,
        results: &[1],
        inputs: &[],
        data_slots: 22,
    },
    JavaMachineSpec {
        family: "E2",
        block: "mekanism:chemical_washer",
        upgrade_prefix: 2,
        handler_slots: 4,
        transient_slots: 0,
        menu_slots: 6,
        mapped_block_slots: true,
        results: &[1, 3],
        inputs: &[2],
        data_slots: 24,
    },
    JavaMachineSpec {
        family: "E2",
        block: "mekanism:chemical_crystallizer",
        upgrade_prefix: 2,
        handler_slots: 3,
        transient_slots: 0,
        menu_slots: 5,
        mapped_block_slots: true,
        results: &[1, 3],
        inputs: &[],
        data_slots: 18,
    },
    JavaMachineSpec {
        family: "E2",
        block: "mekanism:isotopic_centrifuge",
        upgrade_prefix: 2,
        handler_slots: 3,
        transient_slots: 0,
        menu_slots: 5,
        mapped_block_slots: true,
        results: &[1],
        inputs: &[],
        data_slots: 21,
    },
    // --- E3b (2 miner / assembler machines) ---
    JavaMachineSpec {
        family: "E3b",
        block: "mekanism:digital_miner",
        upgrade_prefix: 2,
        handler_slots: 28,
        transient_slots: 0,
        menu_slots: 30,
        mapped_block_slots: true,
        results: &[1],
        inputs: &[],
        data_slots: 22,
    },
    JavaMachineSpec {
        family: "E3b",
        block: "mekanism:formulaic_assemblicator",
        upgrade_prefix: 2,
        handler_slots: 35,
        transient_slots: 0,
        menu_slots: 37,
        mapped_block_slots: true,
        results: &[1, 30, 31, 32, 33, 34, 35],
        inputs: &[],
        data_slots: 17,
    },
    // --- E3c (8 transfer / fluid / chunk machines) ---
    JavaMachineSpec {
        family: "E3c",
        block: "mekanism:electric_pump",
        upgrade_prefix: 2,
        handler_slots: 3,
        transient_slots: 0,
        menu_slots: 5,
        mapped_block_slots: true,
        results: &[1, 3],
        inputs: &[],
        data_slots: 15,
    },
    JavaMachineSpec {
        family: "E3c",
        block: "mekanism:rotary_condensentrator",
        upgrade_prefix: 2,
        handler_slots: 5,
        transient_slots: 0,
        menu_slots: 7,
        mapped_block_slots: true,
        results: &[1, 3, 5],
        inputs: &[2, 4],
        data_slots: 24,
    },
    JavaMachineSpec {
        family: "E3c",
        block: "mekanism:electrolytic_separator",
        upgrade_prefix: 2,
        handler_slots: 4,
        transient_slots: 0,
        menu_slots: 6,
        mapped_block_slots: true,
        results: &[1],
        inputs: &[2],
        data_slots: 27,
    },
    JavaMachineSpec {
        family: "E3c",
        block: "mekanism:pressurized_reaction_chamber",
        upgrade_prefix: 2,
        handler_slots: 3,
        transient_slots: 0,
        menu_slots: 5,
        mapped_block_slots: true,
        results: &[1, 3],
        inputs: &[],
        data_slots: 25,
    },
    JavaMachineSpec {
        family: "E3c",
        block: "mekanism:fluidic_plenisher",
        upgrade_prefix: 2,
        handler_slots: 3,
        transient_slots: 0,
        menu_slots: 5,
        mapped_block_slots: true,
        results: &[1, 3],
        inputs: &[],
        data_slots: 16,
    },
    JavaMachineSpec {
        family: "E3c",
        block: "mekanism:solar_neutron_activator",
        upgrade_prefix: 2,
        handler_slots: 2,
        transient_slots: 0,
        menu_slots: 4,
        mapped_block_slots: true,
        results: &[1],
        inputs: &[],
        data_slots: 19,
    },
    JavaMachineSpec {
        family: "E3c",
        block: "mekanism:antiprotonic_nucleosynthesizer",
        upgrade_prefix: 2,
        handler_slots: 4,
        transient_slots: 0,
        menu_slots: 6,
        mapped_block_slots: true,
        results: &[1, 4],
        inputs: &[],
        data_slots: 20,
    },
    JavaMachineSpec {
        family: "E3c",
        block: "mekanism:dimensional_stabilizer",
        upgrade_prefix: 2,
        handler_slots: 1,
        transient_slots: 0,
        menu_slots: 3,
        mapped_block_slots: true,
        results: &[1],
        inputs: &[],
        data_slots: 37,
    },
    // --- E3d (8 utility machines) ---
    JavaMachineSpec {
        family: "E3d",
        block: "mekanism:seismic_vibrator",
        upgrade_prefix: 0,
        handler_slots: 1,
        transient_slots: 0,
        menu_slots: 1,
        mapped_block_slots: true,
        results: &[],
        inputs: &[],
        data_slots: 6,
    },
    JavaMachineSpec {
        family: "E3d",
        block: "mekanism:nutritional_liquifier",
        upgrade_prefix: 2,
        handler_slots: 5,
        transient_slots: 0,
        menu_slots: 7,
        mapped_block_slots: true,
        results: &[1, 3, 5],
        inputs: &[],
        data_slots: 19,
    },
    JavaMachineSpec {
        family: "E3d",
        block: "mekanism:oredictionificator",
        upgrade_prefix: 0,
        handler_slots: 2,
        transient_slots: 0,
        menu_slots: 2,
        mapped_block_slots: true,
        results: &[1],
        inputs: &[],
        data_slots: 5,
    },
    JavaMachineSpec {
        family: "E3d",
        block: "mekanism:resistive_heater",
        upgrade_prefix: 2,
        handler_slots: 1,
        transient_slots: 0,
        menu_slots: 3,
        mapped_block_slots: true,
        results: &[1],
        inputs: &[],
        data_slots: 18,
    },
    JavaMachineSpec {
        family: "E3d",
        block: "mekanism:fuelwood_heater",
        upgrade_prefix: 0,
        handler_slots: 1,
        transient_slots: 0,
        menu_slots: 1,
        mapped_block_slots: true,
        results: &[],
        inputs: &[],
        data_slots: 11,
    },
    JavaMachineSpec {
        family: "E3d",
        block: "mekanism:pigment_extractor",
        upgrade_prefix: 2,
        handler_slots: 3,
        transient_slots: 0,
        menu_slots: 5,
        mapped_block_slots: true,
        results: &[1],
        inputs: &[],
        data_slots: 18,
    },
    JavaMachineSpec {
        family: "E3d",
        block: "mekanism:pigment_mixer",
        upgrade_prefix: 2,
        handler_slots: 4,
        transient_slots: 0,
        menu_slots: 6,
        mapped_block_slots: true,
        results: &[1],
        inputs: &[],
        data_slots: 24,
    },
    JavaMachineSpec {
        family: "E3d",
        block: "mekanism:painting_machine",
        upgrade_prefix: 2,
        handler_slots: 4,
        transient_slots: 0,
        menu_slots: 6,
        mapped_block_slots: true,
        results: &[1, 4],
        inputs: &[],
        data_slots: 19,
    },
    // --- E16 (5 QIO components) ---
    JavaMachineSpec {
        family: "E16",
        block: "mekanism:qio_drive_array",
        upgrade_prefix: 0,
        handler_slots: 12,
        transient_slots: 0,
        menu_slots: 12,
        mapped_block_slots: false,
        results: &[],
        inputs: &[],
        data_slots: 2,
    },
    JavaMachineSpec {
        family: "E16",
        block: "mekanism:qio_dashboard",
        upgrade_prefix: 0,
        handler_slots: 30,
        transient_slots: 0,
        menu_slots: 30,
        mapped_block_slots: false,
        results: &[9, 19, 29],
        inputs: &[],
        data_slots: 3,
    },
    JavaMachineSpec {
        family: "E16",
        block: "mekanism:qio_importer",
        upgrade_prefix: 2,
        handler_slots: 0,
        transient_slots: 0,
        menu_slots: 2,
        mapped_block_slots: true,
        results: &[1],
        inputs: &[],
        data_slots: 6,
    },
    JavaMachineSpec {
        family: "E16",
        block: "mekanism:qio_exporter",
        upgrade_prefix: 2,
        handler_slots: 0,
        transient_slots: 1,
        menu_slots: 2,
        mapped_block_slots: true,
        results: &[1],
        inputs: &[],
        data_slots: 7,
    },
    JavaMachineSpec {
        family: "E16",
        block: "mekanism:qio_redstone_adapter",
        upgrade_prefix: 0,
        handler_slots: 0,
        transient_slots: 0,
        menu_slots: 0,
        mapped_block_slots: false,
        results: &[],
        inputs: &[],
        data_slots: 8,
    },
];

struct OwnedSpec {
    family: &'static str,
    block: String,
    upgrade_prefix: usize,
    handler_slots: usize,
    transient_slots: usize,
    menu_slots: usize,
    mapped_block_slots: bool,
    results: Vec<usize>,
    inputs: Vec<usize>,
    data_slots: i32,
}

fn expected_74_specs() -> Vec<OwnedSpec> {
    let mut specs = Vec::with_capacity(74);
    for row in &NON_FACTORY_JAVA_SPECS {
        specs.push(OwnedSpec {
            family: row.family,
            block: row.block.to_owned(),
            upgrade_prefix: row.upgrade_prefix,
            handler_slots: row.handler_slots,
            transient_slots: row.transient_slots,
            menu_slots: row.menu_slots,
            mapped_block_slots: row.mapped_block_slots,
            results: row.results.to_vec(),
            inputs: row.inputs.to_vec(),
            data_slots: row.data_slots,
        });
    }
    // Java `MekanismBlocks.java:209-213`: tier-major 4 tiers x 9 kinds = 36 factories.
    for (tier, processes) in FactoryTier::ALL.into_iter().zip([3usize, 5, 7, 9]) {
        for kind in FactoryType::ALL {
            let sawing = kind == FactoryType::Sawing;
            let chemical = matches!(
                kind,
                FactoryType::Compressing
                    | FactoryType::Purifying
                    | FactoryType::Injecting
                    | FactoryType::Infusing
            );
            let extra = chemical || kind == FactoryType::Combining;
            let stride = if sawing { 3 } else { 2 };
            let handler_slots = processes * stride + usize::from(extra) + 1;
            let mut results = vec![1usize];
            for p in 0..processes {
                let base = 2 + p * stride;
                results.push(base + 1);
                if sawing {
                    results.push(base + 2);
                }
            }
            let base_data = if chemical { 11 } else { 9 };
            let err_count = if matches!(
                kind,
                FactoryType::Smelting | FactoryType::Enriching | FactoryType::Crushing
            ) {
                4
            } else {
                5
            };
            let data_slots = (base_data + processes + processes * err_count + 5) as i32;
            specs.push(OwnedSpec {
                family: "E4",
                block: factory_block_id(tier, kind),
                upgrade_prefix: 2,
                handler_slots,
                transient_slots: 0,
                menu_slots: 2 + handler_slots,
                mapped_block_slots: true,
                results,
                inputs: Vec::new(),
                data_slots,
            });
        }
    }
    specs
}

fn read_shipped_menu(block_id: &str) -> Value {
    let name = block_id
        .strip_prefix("mekanism:")
        .expect("mekanism namespaced block");
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(content::menus::MENU_DATA_DIR)
        .join(format!("{name}.json"));
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()))
}

fn family_for_block(block: &str) -> &'static dyn MachineFamily {
    FAMILIES
        .iter()
        .copied()
        .find(|family| family.menus().iter().any(|menu| menu.block == block))
        .unwrap_or_else(|| panic!("no MachineFamily owns {block}"))
}

fn stack(host: &TestHost, id: &str, count: u32) -> ItemStack {
    let key = host
        .item_key(&Identifier::parse(id).expect("valid item id"))
        .unwrap_or_else(|| panic!("resolved item key for {id}"));
    ItemStack::new(key, count).expect("valid item stack")
}

fn resource(host: &TestHost, id: &str) -> ItemResource {
    ItemResource::of(&stack(host, id, 1))
}

fn with_production_harness(body: impl FnOnce(TestHost)) {
    let _guard = HARNESS_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let entries = || -> Mods { vec![ModEntry::new(mekanism::MODID, mekanism::hooks())].into() };
    mod_api::testing::with_mods(entries(), || {
        let mut declared_blocks: Vec<String> = Vec::new();
        {
            let _reg = mod_api::__private::RegistrationGuard::open();
            mod_api::dispatch_blocks(&mod_api::RegistrationContext::new(), &mut |listen| {
                assert!(listen(&mut |declaration| {
                    declared_blocks.push(declaration.answer.id);
                    Ok(())
                }));
            });
        }
        for fluid in mekanism::fluids::all() {
            let rid = fluid.entry.registry_id();
            let id = format!("{}:{}", rid.namespace_str(), rid.path_str());
            if !declared_blocks.iter().any(|existing| existing == &id) {
                declared_blocks.push(id);
            }
        }
        for extra in [
            "minecraft:air",
            "minecraft:stone",
            "mekanism:bounding_block",
        ] {
            if !declared_blocks.iter().any(|id| id == extra) {
                declared_blocks.push(extra.to_owned());
            }
        }
        mod_api::__private::part_tests::install_parts_fixture(&entries())
            .expect("install full production Mekanism parts");
        let block_refs: Vec<&str> = declared_blocks.iter().map(String::as_str).collect();
        mekanism_test_host::resolve_all_block_parts(&block_refs);
        let machine_blocks = content::MACHINE_BLOCKS.to_vec();
        mod_api::__private::resolve_block_entity_types(
            machine_blocks.iter().copied(),
            |_| Some(()),
        )
        .expect("resolve all machine BE types");

        let mut host = TestHost::default();
        let mut items: Vec<Identifier> = TEST_ITEMS
            .iter()
            .map(|id| Identifier::parse(id).expect("valid test item id"))
            .collect();
        items.extend(
            mekanism::items::all()
                .into_iter()
                .map(|item| Identifier::parse(&item.id).expect("valid declared item id")),
        );
        items.extend(
            declared_blocks
                .iter()
                .map(|id| Identifier::parse(id).expect("valid declared block item id")),
        );
        for fluid in mekanism::fluids::all() {
            if fluid.properties.world_fluid.bucket {
                let rid = fluid.entry.registry_id();
                let bucket = format!("{}:{}_bucket", rid.namespace_str(), rid.path_str());
                items.push(Identifier::parse(&bucket).expect("valid bucket id"));
            }
        }
        items.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        items.dedup();
        host.fake
            .registries
            .resolve_items(items)
            .expect("resolve all test and mod items");
        for id in TEST_ITEMS {
            host.fake
                .registries
                .item_component(id, "minecraft:max_stack_size", Tag::Int(64));
        }
        host.fake.registries.item_component(
            "mekanism:qio_drive_base",
            "minecraft:max_stack_size",
            Tag::Int(1),
        );
        body(host);
        content::clear_interactions();
    });
}

fn place_machine_be(
    host: &mut TestHost,
    block_id: &str,
    pos: [i32; 3],
    initial_engine: &[Option<ItemStack>],
) -> (LevelRef, mod_api::BlockEntityRef) {
    let level = host.fake.level.level();
    let block_key = host
        .block_key(block_id)
        .unwrap_or_else(|| panic!("registered block key for {block_id}"));
    let state = mod_api::__private::block_state_from_ordinal(block_key, 0);
    host.block_states_at.insert((level, pos), state);
    host.state_properties.insert(
        state,
        [("facing".to_owned(), "north".to_owned())]
            .into_iter()
            .collect(),
    );
    host.fake.level.block_entity(pos).of_type(block_id);
    let entity = host.block_entity(level, pos).expect("placed machine BE");
    for (slot, stack) in initial_engine.iter().enumerate() {
        host.slots.insert((entity, slot as u32), Ok(stack.clone()));
    }
    (level, entity)
}

#[allow(clippy::too_many_arguments)]
fn open_machine_viewer(
    host: &mut TestHost,
    uuid: u128,
    entity_id: u32,
    name: &str,
    block_id: &str,
    level: LevelRef,
    pos: [i32; 3],
    entity: mod_api::BlockEntityRef,
    mapping: &[Option<usize>],
) -> (PlayerRef, MenuRef) {
    host.fake.players.join(uuid, entity_id, level);
    let player = mod_api::prelude::PlayersHost::player(&host.fake, uuid).expect("joined player");
    assert!(
        player.open_menu(host, entity).expect("open machine menu"),
        "open menu for {block_id}"
    );
    let menu = player.container_menu(host).expect("live container menu");
    host.menu_block_slots
        .insert(menu, (entity, mapping.to_vec()));
    mod_api::dispatch_player_container_open(
        host,
        uuid,
        name,
        "minecraft:overworld",
        block_id,
        Some(pos),
        Some(menu),
    );
    (player, menu)
}

/// TileEntityElectricMachine.java:100–108 numbers the handler independently of the window.
/// TileComponentUpgrade.java:257–262 writes the latter with ContainerType.ITEM. A pre-conversion
/// engine row can be outside the new handler width; the adapter must leave that row to the engine.
#[test]
fn enrichment_saves_its_window_without_rewriting_current_or_legacy_handler_rows() {
    let _guard = HARNESS_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    // Register the same minimal module used by the game runner.
    let entry = mod_api::ModEntry::new("mekanism", fixture::hooks());
    mod_api::testing::run_parts(&[entry]).unwrap();
    let mut host = FakeHost::new();
    let id = Identifier::parse("minecraft:iron_ingot").unwrap();
    host.registries.resolve_items([id]).unwrap();
    let result = Tag::compound([
        ("Slot", Tag::Byte(1)),
        ("id", Tag::String("minecraft:stone".into())),
        ("count", Tag::Int(3)),
    ]);
    let old_energy = Tag::compound([
        ("Slot", Tag::Byte(4)),
        ("id", Tag::String("minecraft:redstone".into())),
        ("count", Tag::Int(1)),
    ]);
    let engine = Tag::List(vec![result, old_energy]);
    let component = Tag::compound([(
        "items",
        Tag::List(vec![Tag::compound([
            ("container", Tag::Byte(1)),
            (
                "stored",
                Tag::compound([
                    (
                        "type",
                        Tag::compound([
                            ("id", Tag::String("minecraft:iron_ingot".into())),
                            ("count", Tag::Int(1)),
                        ]),
                    ),
                    ("amount", Tag::Long(4)),
                ]),
            ),
        ])]),
    )]);
    let saved: Compound = [
        ("Items".into(), engine.clone()),
        ("component_upgrade".into(), component.clone()),
    ]
    .into();
    let machine =
        content::machine_value(&mut host, fixture::BLOCK, [0, 64, 0], Some(&saved)).unwrap();
    assert_eq!(machine.container_slots().len(), 3);
    let mut output: Compound = [("Items".into(), engine.clone())].into();
    machine.save_with_host(&host, &mut output);
    assert_eq!(output.get(&"component_upgrade".into()), Some(&component));
    assert_eq!(output.get(&"Items".into()), Some(&engine));
    let loaded =
        content::machine_value(&mut host, fixture::BLOCK, [0, 64, 0], Some(&output)).unwrap();
    let upgrades = loaded.upgrades().unwrap();
    assert!(upgrades.input_slot().base().is_empty());
    assert_eq!(upgrades.output_slot().base().amount_as_int(), 4);
    assert!(loaded.container_slots()[1].is_empty());
}

/// P82 full 74-variant enumeration across all 7 families (E1, E2, E3b, E3c, E3d, E4, E16):
/// verifies every variant instantiates through production `content::machine_value`, matches its
/// shipped menu JSON and `MachineFamily` layout, persists independent lowercase
/// `component_upgrade.items` index 1 where Java declares `AttributeUpgradeSupport` (68 blocks),
/// and writes NO `component_upgrade` where Java declares none (6 blocks).
#[test]
fn all_74_machine_and_qio_variants_instantiate_match_shipped_menus_and_upgrade_storage() {
    let specs = expected_74_specs();
    assert_eq!(specs.len(), 74, "expected 7+8+2+8+8+36+5 = 74 variants");
    let unique: BTreeSet<&str> = specs.iter().map(|s| s.block.as_str()).collect();
    assert_eq!(
        unique.len(),
        74,
        "all 74 expected Java block IDs must be unique"
    );

    with_production_harness(|mut host| {
        let iron = resource(&host, "minecraft:iron_ingot");
        let stone = resource(&host, "minecraft:stone");
        let mut with_upgrades = 0usize;
        let mut without_upgrades = 0usize;

        for (index, spec) in specs.iter().enumerate() {
            let block = spec.block.as_str();
            let pos = [index as i32 * 4, 64, 0];

            // 1. Shipped menu JSON matches independent Java oracle.
            let menu = read_shipped_menu(block);
            assert_eq!(
                menu["slots"].as_u64(),
                Some(spec.menu_slots as u64),
                "{block} ({}): menu slots",
                spec.family
            );
            assert_eq!(
                menu["data_slots"].as_i64(),
                Some(i64::from(spec.data_slots)),
                "{block} ({}): menu data_slots",
                spec.family
            );
            if spec.mapped_block_slots {
                let expected_mapping: Vec<Option<usize>> = (0..spec.upgrade_prefix)
                    .map(|_| None)
                    .chain((0..spec.handler_slots).map(Some))
                    .collect();
                assert_eq!(
                    menu["block_slots"],
                    serde_json::json!(expected_mapping),
                    "{block}: block_slots"
                );
            } else {
                assert!(
                    menu.get("block_slots").is_none(),
                    "{block}: unmapped menu must omit block_slots"
                );
            }
            if spec.results.is_empty() {
                assert!(menu.get("results").is_none(), "{block}: unexpected results");
            } else {
                assert_eq!(
                    menu["results"],
                    serde_json::json!(spec.results),
                    "{block}: results"
                );
            }
            if spec.inputs.is_empty() {
                assert!(menu.get("inputs").is_none(), "{block}: unexpected inputs");
            } else {
                assert_eq!(
                    menu["inputs"],
                    serde_json::json!(spec.inputs),
                    "{block}: inputs"
                );
            }

            // 2. Production MachineFamily layout and tracked slots match Java.
            let family = family_for_block(block);
            assert_eq!(
                family.tracked_slots(block),
                Some(spec.data_slots),
                "{block}: family tracked_slots"
            );
            if spec.mapped_block_slots {
                let layout = family
                    .storage_layout(block)
                    .unwrap_or_else(|| panic!("{block} missing storage_layout"));
                assert_eq!(layout.container_slots(), spec.handler_slots, "{block}");
                assert_eq!(layout.block_slots.len(), spec.menu_slots, "{block}");
            } else {
                assert!(
                    family.storage_layout(block).is_none(),
                    "{block}: unmapped QIO block must not declare storage_layout"
                );
            }

            // 3. Production MachineTile instantiation, installed engine container width, and tracked data width.
            let installed_container =
                mod_api::__private::parts_installation::block_container(block)
                    .unwrap_or_else(|| panic!("{block}: missing installed block_container"));
            assert_eq!(
                installed_container.slots, spec.handler_slots,
                "{block}: installed engine container slot width"
            );
            assert_eq!(
                installed_container.menu.as_deref(),
                Some(block),
                "{block}: installed container menu id"
            );
            let tile = content::machine_value(&mut host, block, pos, None).unwrap_or_else(|| {
                panic!("{block} failed to construct via content::machine_value")
            });
            let slots = tile.container_slots();
            let expected_tile_slots = if spec.mapped_block_slots {
                spec.handler_slots + spec.transient_slots
            } else {
                0
            };
            assert_eq!(
                slots.len(),
                expected_tile_slots,
                "{block}: container_slots width"
            );
            let mut tracked = TrackedList::new();
            tile.track_container(&mut tracked);
            assert_eq!(
                tracked.next_slot(),
                spec.data_slots,
                "{block}: track_container width"
            );

            // 4. Upgrade storage parity (independent component_upgrade.items vs no invented upgrades).
            if spec.upgrade_prefix == 2 {
                with_upgrades += 1;
                let upgrades = tile
                    .upgrades()
                    .unwrap_or_else(|| panic!("{block} must expose upgrade component"));
                host.transaction(|host, tx| -> Result<(), ()> {
                    upgrades
                        .output_slot()
                        .base()
                        .set_contents(
                            LargeResourceStack::of(iron.clone(), 4).unwrap(),
                            Some((host, tx)),
                        )
                        .unwrap();
                    // For QIO exporter, also fill its transient internal buffer to confirm it
                    // never leaks into saved NBT `Items`.
                    if spec.transient_slots == 1 {
                        slots[0]
                            .set_contents(
                                LargeResourceStack::of(stone.clone(), 3).unwrap(),
                                Some((host, tx)),
                            )
                            .unwrap();
                    }
                    Ok(())
                })
                .expect("seed upgrade output");

                let mut saved = Compound::new();
                tile.save_with_host(&host.level_host(), &mut saved);
                assert!(
                    !saved.contains_key(&JavaString::from("Items")),
                    "{block}: save_with_host must not write engine Items directly"
                );
                let Some(Tag::Compound(component)) =
                    saved.get(&JavaString::from("component_upgrade"))
                else {
                    panic!("{block}: missing component_upgrade in {saved:?}");
                };
                assert!(
                    !component.contains_key(&JavaString::from("Items")),
                    "{block}: uppercase Items forbidden in component_upgrade"
                );
                let Some(Tag::List(rows)) = component.get(&JavaString::from("items")) else {
                    panic!("{block}: missing lowercase component_upgrade.items");
                };
                assert_eq!(rows.len(), 1, "{block}: expected only upgrade output row");
                assert_eq!(rows[0].get("container"), Some(&Tag::Byte(1)), "{block}");

                let reloaded = content::machine_value(&mut host, block, pos, Some(&saved))
                    .unwrap_or_else(|| panic!("{block}: reload failed"));
                let reloaded_upg = reloaded.upgrades().expect("reloaded upgrades");
                assert!(reloaded_upg.input_slot().base().is_empty(), "{block}");
                assert_eq!(
                    reloaded_upg.output_slot().base().amount_as_int(),
                    4,
                    "{block}"
                );
                if spec.transient_slots == 1 {
                    assert!(
                        reloaded.container_slots()[0].is_empty(),
                        "{block}: transient slot must reopen empty"
                    );
                }
            } else {
                without_upgrades += 1;
                assert!(
                    tile.upgrades().is_none(),
                    "{block} declares no Java AttributeUpgradeSupport"
                );
                let mut saved = Compound::new();
                tile.save_with_host(&host.level_host(), &mut saved);
                assert!(
                    !saved.contains_key(&JavaString::from("component_upgrade")),
                    "{block} must never invent component_upgrade on save"
                );
            }
        }

        assert_eq!(with_upgrades, 68);
        assert_eq!(without_upgrades, 6);

        // Verify the two auxiliary machine/QIO menus also ship with exact Java specs.
        let miner_cfg = read_shipped_menu("mekanism:digital_miner_config");
        assert_eq!(miner_cfg["slots"].as_u64(), Some(0));
        assert_eq!(miner_cfg["data_slots"].as_i64(), Some(14));
        assert!(miner_cfg.get("block_slots").is_none());

        let qio_freq = read_shipped_menu("mekanism:qio_frequency_select_tile");
        assert_eq!(qio_freq["slots"].as_u64(), Some(0));
        assert_eq!(qio_freq["data_slots"].as_i64(), Some(0));
        assert_eq!(qio_freq["player_inventory"].as_bool(), Some(false));
    });
}

/// Co-viewer opening across two simultaneous players:
/// both viewers observe aborted rollback as unchanged and committed writes immediately, across
/// both engine `MenuSlotBacking::BlockEntity` handler slots and private `MenuSlotBacking::Place`
/// upgrade slots, and a reopened resident preserves the committed state for a third viewer.
#[test]
fn co_viewers_observe_committed_writes_and_roll_back_together_on_abort() {
    with_production_harness(|mut host| {
        let cases = [
            // (block_id, pos, handler_width, seeded_handler_slot, menu_slot_for_handler, item_id, initial_count)
            (
                "mekanism:enrichment_chamber",
                [10, 64, -10],
                3usize,
                1usize,
                3usize,
                "minecraft:clay_ball",
                4u32,
            ),
            (
                "mekanism:basic_sawing_factory",
                [20, 64, -20],
                10usize,
                7usize,
                9usize,
                "minecraft:oak_planks",
                4u32,
            ),
        ];

        let iron_res = resource(&host, "minecraft:iron_ingot");

        for (case_idx, (block_id, pos, width, handler_idx, menu_slot, item_id, initial_count)) in
            cases.into_iter().enumerate()
        {
            let family = family_for_block(block_id);
            let layout = family.storage_layout(block_id).expect("mapped layout");
            let empty_engine = vec![None; width];
            let (level, entity) = place_machine_be(&mut host, block_id, pos, &empty_engine);

            let tile = content::machine_value(&mut host, block_id, pos, None)
                .unwrap_or_else(|| panic!("{block_id} construct"));
            let slots = tile.container_slots();
            let upgrades = tile.upgrades().expect("upgrade window");
            assert!(storage::register_machine(
                entity,
                layout,
                slots.clone(),
                &empty_engine,
                Some(upgrades.clone()),
            ));

            // Seed handler slot + both upgrade rows transactionally.
            let out_res = resource(&host, item_id);
            host.transaction(|host, tx| -> Result<(), ()> {
                slots[handler_idx]
                    .set_contents(
                        LargeResourceStack::of(out_res.clone(), i64::from(initial_count)).unwrap(),
                        Some((host, tx)),
                    )
                    .unwrap();
                upgrades
                    .input_slot()
                    .base()
                    .set_contents(
                        LargeResourceStack::of(iron_res.clone(), 2).unwrap(),
                        Some((host, tx)),
                    )
                    .unwrap();
                upgrades
                    .output_slot()
                    .base()
                    .set_contents(
                        LargeResourceStack::of(iron_res.clone(), 4).unwrap(),
                        Some((host, tx)),
                    )
                    .unwrap();
                Ok(())
            })
            .expect("seed co-viewer machine");

            // Open two simultaneous viewers (Player A and Player B) on the same live resident.
            let base_id = (case_idx as u32 + 1) * 100;
            let (_player_a, menu_a) = open_machine_viewer(
                &mut host,
                u128::from(base_id + 1),
                base_id + 1,
                "viewer_a",
                block_id,
                level,
                pos,
                entity,
                layout.block_slots,
            );
            let (_player_b, menu_b) = open_machine_viewer(
                &mut host,
                u128::from(base_id + 2),
                base_id + 2,
                "viewer_b",
                block_id,
                level,
                pos,
                entity,
                layout.block_slots,
            );

            for menu in [menu_a, menu_b] {
                assert!(matches!(
                    menu.slot_backing(&host, 0),
                    Some(MenuSlotBacking::Place(_))
                ));
                assert!(matches!(
                    menu.slot_backing(&host, 1),
                    Some(MenuSlotBacking::Place(_))
                ));
                assert!(matches!(
                    menu.slot_backing(&host, menu_slot),
                    Some(MenuSlotBacking::BlockEntity { slot, .. }) if slot == handler_idx
                ));
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu,
                        slot: menu_slot
                    }
                    .amount(&mut host),
                    initial_count
                );
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 0 }.amount(&mut host), 2);
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 1 }.amount(&mut host), 4);
            }

            // Aborted transaction through Viewer A: BOTH viewers keep original counts.
            let aborted = host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: menu_a,
                        slot: menu_slot,
                    }
                    .extract(host, tx, &out_res, 1)
                    .unwrap(),
                    1
                );
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: menu_a,
                        slot: 1,
                    }
                    .extract(host, tx, &iron_res, 1)
                    .unwrap(),
                    1
                );
                Err(())
            });
            assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
            for menu in [menu_a, menu_b] {
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu,
                        slot: menu_slot
                    }
                    .amount(&mut host),
                    initial_count,
                    "{block_id}: co-viewer count after abort"
                );
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 0 }.amount(&mut host), 2);
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 1 }.amount(&mut host), 4);
            }

            // Committed transaction through Viewer A: BOTH viewers immediately see updated counts.
            host.transaction(|host, tx| -> Result<(), ()> {
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: menu_a,
                        slot: menu_slot,
                    }
                    .extract(host, tx, &out_res, 1)
                    .unwrap(),
                    1
                );
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: menu_a,
                        slot: 0,
                    }
                    .extract(host, tx, &iron_res, 2)
                    .unwrap(),
                    2
                );
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu: menu_a,
                        slot: 1,
                    }
                    .extract(host, tx, &iron_res, 1)
                    .unwrap(),
                    1
                );
                Ok(())
            })
            .expect("commit co-viewer extraction");

            for menu in [menu_a, menu_b] {
                assert_eq!(
                    ItemPlace::MenuSlot {
                        menu,
                        slot: menu_slot
                    }
                    .amount(&mut host),
                    initial_count - 1,
                    "{block_id}: co-viewer observes committed handler take"
                );
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 0 }.amount(&mut host), 0);
                assert_eq!(ItemPlace::MenuSlot { menu, slot: 1 }.amount(&mut host), 3);
            }

            // Save engine slots + machine NBT, retire resident, reopen at fresh BE without reseeding,
            // and verify Viewer C sees the exact committed state.
            let saved_engine: Vec<Option<ItemStack>> = (0..width)
                .map(|slot| entity.item_slot(&host, slot as u32).unwrap())
                .collect();
            let mut saved_nbt = Compound::new();
            tile.save_with_host(&host.level_host(), &mut saved_nbt);
            storage::remove_machine(entity);

            let reopen_pos = [pos[0], pos[1], pos[2] - 16];
            let (level2, entity2) =
                place_machine_be(&mut host, block_id, reopen_pos, &saved_engine);
            let tile2 = content::machine_value(&mut host, block_id, reopen_pos, Some(&saved_nbt))
                .expect("reopen machine");
            assert!(storage::register_machine(
                entity2,
                layout,
                tile2.container_slots(),
                &saved_engine,
                tile2.upgrades(),
            ));
            let (_player_c, menu_c) = open_machine_viewer(
                &mut host,
                u128::from(base_id + 3),
                base_id + 3,
                "viewer_c",
                block_id,
                level2,
                reopen_pos,
                entity2,
                layout.block_slots,
            );
            assert_eq!(
                ItemPlace::MenuSlot {
                    menu: menu_c,
                    slot: menu_slot,
                }
                .amount(&mut host),
                initial_count - 1
            );
            assert_eq!(
                ItemPlace::MenuSlot {
                    menu: menu_c,
                    slot: 0
                }
                .amount(&mut host),
                0
            );
            assert_eq!(
                ItemPlace::MenuSlot {
                    menu: menu_c,
                    slot: 1
                }
                .amount(&mut host),
                3
            );
            storage::remove_machine(entity2);
        }
    });
}

/// Sparse slot storage across save/reopen:
/// preserves empty intermediate lanes/slots (E4 basic sawing empty lane 1, E4 elite enriching
/// empty lanes 1..5, E3b digital miner & formulaic assemblicator sparse holes, E16 drive array
/// sparse slot 5 vs QIO exporter transient internal buffer exclusion).
#[test]
fn sparse_slot_storage_preserves_empty_intermediate_lanes_and_indices_across_reopen() {
    with_production_harness(|mut host| {
        let iron_res = resource(&host, "minecraft:iron_ingot");

        struct SparseCase {
            block_id: &'static str,
            pos: [i32; 3],
            width: usize,
            occupied: &'static [(usize, &'static str, u32)],
            upgrade_count: i64,
        }

        let mapped_sparse_cases = [
            // E4 basic sawing factory: lane 0 occupied (0), lane 1 {3,4,5} EMPTY, lane 2 (7,8), energy 9 empty.
            SparseCase {
                block_id: "mekanism:basic_sawing_factory",
                pos: [-16, 64, -16],
                width: 10,
                occupied: &[
                    (0, "minecraft:stone", 1),
                    (7, "minecraft:oak_planks", 2),
                    (8, "minecraft:stick", 4),
                ],
                upgrade_count: 3,
            },
            // E4 elite enriching factory (7 lanes x 2 + energy = 15): lane 0 (0,1), lanes 1..5 {2..11} EMPTY, lane 6 (12,13).
            SparseCase {
                block_id: "mekanism:elite_enriching_factory",
                pos: [-32, 64, -16],
                width: 15,
                occupied: &[
                    (0, "minecraft:stone", 1),
                    (1, "minecraft:clay_ball", 3),
                    (12, "minecraft:clay", 2),
                    (13, "minecraft:clay_ball", 5),
                ],
                upgrade_count: 2,
            },
            // E3b digital miner (28 slots): sparse main slots {0, 14, 26}, energy slot 27 EMPTY.
            SparseCase {
                block_id: "mekanism:digital_miner",
                pos: [-48, 64, -16],
                width: 28,
                occupied: &[
                    (0, "minecraft:cobblestone", 4),
                    (14, "minecraft:cobblestone", 2),
                    (26, "minecraft:diamond", 2),
                ],
                upgrade_count: 3,
            },
            // E3b formulaic assemblicator (35 slots): sparse stock {1,5}, grid {19}, results {28,31}, energy 34 EMPTY.
            SparseCase {
                block_id: "mekanism:formulaic_assemblicator",
                pos: [-64, 64, -16],
                width: 35,
                occupied: &[
                    (1, "minecraft:stone", 2),
                    (5, "minecraft:cobblestone", 1),
                    (19, "minecraft:dirt", 1),
                    (28, "minecraft:oak_planks", 4),
                    (31, "minecraft:oak_planks", 2),
                ],
                upgrade_count: 3,
            },
        ];

        for SparseCase {
            block_id,
            pos,
            width,
            occupied,
            upgrade_count,
        } in mapped_sparse_cases
        {
            let family = family_for_block(block_id);
            let layout = family.storage_layout(block_id).expect("mapped layout");
            let empty_engine = vec![None; width];
            let (_level, entity) = place_machine_be(&mut host, block_id, pos, &empty_engine);

            let tile = content::machine_value(&mut host, block_id, pos, None)
                .unwrap_or_else(|| panic!("{block_id} construct"));
            let slots = tile.container_slots();
            let upgrades = tile.upgrades().expect("upgrade window");
            assert!(storage::register_machine(
                entity,
                layout,
                slots.clone(),
                &empty_engine,
                Some(upgrades.clone()),
            ));

            let seeded_resources: Vec<(usize, ItemResource, u32)> = occupied
                .iter()
                .map(|&(slot, id, count)| (slot, resource(&host, id), count))
                .collect();
            host.transaction(|host, tx| -> Result<(), ()> {
                for (slot, res, count) in &seeded_resources {
                    slots[*slot]
                        .set_contents(
                            LargeResourceStack::of(res.clone(), i64::from(*count)).unwrap(),
                            Some((host, tx)),
                        )
                        .unwrap();
                }
                upgrades
                    .output_slot()
                    .base()
                    .set_contents(
                        LargeResourceStack::of(iron_res.clone(), upgrade_count).unwrap(),
                        Some((host, tx)),
                    )
                    .unwrap();
                Ok(())
            })
            .expect("seed sparse slots");

            // Capture engine `Items` rows (strictly sparse) and machine NBT.
            let saved_engine: Vec<Option<ItemStack>> = (0..width)
                .map(|slot| entity.item_slot(&host, slot as u32).unwrap())
                .collect();
            let mut saved_nbt = Compound::new();
            tile.save_with_host(&host.level_host(), &mut saved_nbt);
            storage::remove_machine(entity);

            // Reopen without reseeding and verify exact sparse indices + empty holes.
            let reopen_pos = [pos[0], pos[1], pos[2] - 32];
            let (_level2, entity2) =
                place_machine_be(&mut host, block_id, reopen_pos, &saved_engine);
            let tile2 = content::machine_value(&mut host, block_id, reopen_pos, Some(&saved_nbt))
                .expect("reopen sparse machine");
            let slots2 = tile2.container_slots();
            let upgrades2 = tile2.upgrades().expect("reopened upgrades");
            assert!(storage::register_machine(
                entity2,
                layout,
                slots2.clone(),
                &saved_engine,
                Some(upgrades2.clone()),
            ));

            for (idx, slot) in slots2.iter().enumerate().take(width) {
                let expected = occupied
                    .iter()
                    .find(|&&(s, _, _)| s == idx)
                    .map(|&(_, id, count)| stack(&host, id, count));
                assert_eq!(
                    slot.as_item_stack(),
                    expected,
                    "{block_id}: reopened slot {idx} mismatch"
                );
                assert_eq!(
                    entity2.item_slot(&host, idx as u32).unwrap(),
                    expected,
                    "{block_id}: reopened engine slot {idx} mismatch"
                );
            }
            assert!(upgrades2.input_slot().base().is_empty(), "{block_id}");
            assert_eq!(
                upgrades2.output_slot().base().amount_as_int(),
                upgrade_count as i32,
                "{block_id}"
            );
            storage::remove_machine(entity2);
        }

        // E16 QIO Drive Array control: sparse persistent slot 5 survives with NO component_upgrade.
        let drive_pos = [-80, 64, -16];
        let mut drive_engine = vec![None; 12];
        drive_engine[5] = Some(stack(&host, "mekanism:qio_drive_base", 1));
        let (_drive_level, drive_entity) = place_machine_be(
            &mut host,
            "mekanism:qio_drive_array",
            drive_pos,
            &drive_engine,
        );
        let drive_tile =
            content::machine_value(&mut host, "mekanism:qio_drive_array", drive_pos, None)
                .expect("drive array construct");
        assert!(drive_tile.upgrades().is_none());
        let mut drive_nbt = Compound::new();
        drive_tile.save_with_host(&host.level_host(), &mut drive_nbt);
        assert!(!drive_nbt.contains_key(&JavaString::from("component_upgrade")));
        for idx in 0..12 {
            let expected = (idx == 5).then(|| stack(&host, "mekanism:qio_drive_base", 1));
            assert_eq!(
                drive_entity.item_slot(&host, idx as u32).unwrap(),
                expected,
                "qio_drive_array slot {idx}"
            );
        }

        // E16 QIO Exporter: occupied transient internal buffer never writes `Items` and reopens
        // empty, while independent upgrade output index 1 persists cleanly.
        let exp_pos = [-96, 64, -16];
        let exp_layout = content::e16::E16
            .storage_layout("mekanism:qio_exporter")
            .expect("exporter layout");
        let (_exp_level, exp_entity) =
            place_machine_be(&mut host, "mekanism:qio_exporter", exp_pos, &[]);
        let exp_tile = content::machine_value(&mut host, "mekanism:qio_exporter", exp_pos, None)
            .expect("exporter construct");
        let exp_slots = exp_tile.container_slots();
        let exp_upg = exp_tile.upgrades().expect("exporter upgrades");
        assert!(storage::register_machine(
            exp_entity,
            exp_layout,
            exp_slots.clone(),
            &[],
            Some(exp_upg.clone()),
        ));
        let stone_res = resource(&host, "minecraft:stone");
        host.transaction(|host, tx| -> Result<(), ()> {
            exp_slots[0]
                .set_contents(
                    LargeResourceStack::of(stone_res.clone(), 4).unwrap(),
                    Some((host, tx)),
                )
                .unwrap();
            exp_upg
                .output_slot()
                .base()
                .set_contents(
                    LargeResourceStack::of(iron_res.clone(), 3).unwrap(),
                    Some((host, tx)),
                )
                .unwrap();
            Ok(())
        })
        .expect("seed exporter transient buffer and upgrade output");
        let mut exp_nbt = Compound::new();
        exp_tile.save_with_host(&host.level_host(), &mut exp_nbt);
        assert!(!exp_nbt.contains_key(&JavaString::from("Items")));
        storage::remove_machine(exp_entity);

        let exp_reopened =
            content::machine_value(&mut host, "mekanism:qio_exporter", exp_pos, Some(&exp_nbt))
                .expect("reopen exporter");
        assert!(exp_reopened.container_slots()[0].is_empty());
        let exp_reopened_upg = exp_reopened.upgrades().expect("reopened exporter upgrades");
        assert!(exp_reopened_upg.input_slot().base().is_empty());
        assert_eq!(exp_reopened_upg.output_slot().base().amount_as_int(), 3);
    });
}

/// Historical-index and independent upgrade-index-1 preservation across all 7 families:
/// engine `Items` rows (including out-of-width legacy indices with component patches) are never
/// overwritten or confused with `component_upgrade.items` container index 1, and non-upgrade
/// machines preserve their `Items` rows without inventing `component_upgrade`.
#[test]
fn historical_index_and_independent_upgrade_index_one_survive_save_and_reopen_across_families() {
    with_production_harness(|mut host| {
        let upgrade_representatives = [
            "mekanism:enrichment_chamber",      // E1
            "mekanism:chemical_washer",         // E2
            "mekanism:digital_miner",           // E3b
            "mekanism:rotary_condensentrator",  // E3c
            "mekanism:nutritional_liquifier",   // E3d
            "mekanism:basic_enriching_factory", // E4
            "mekanism:qio_exporter",            // E16
        ];

        let engine_items = Tag::List(vec![
            Tag::compound([
                ("Slot", Tag::Byte(1)),
                ("id", Tag::String("minecraft:stone".into())),
                ("count", Tag::Int(3)),
            ]),
            Tag::compound([
                ("Slot", Tag::Byte(40)),
                ("id", Tag::String("minecraft:redstone".into())),
                ("count", Tag::Int(1)),
                (
                    "components",
                    Tag::compound([(
                        "minecraft:custom_data",
                        Tag::compound([("legacy_rev", Tag::Short(7))]),
                    )]),
                ),
            ]),
        ]);
        let component_upgrade = Tag::compound([(
            "items",
            Tag::List(vec![Tag::compound([
                ("container", Tag::Byte(1)),
                (
                    "stored",
                    Tag::compound([
                        (
                            "type",
                            Tag::compound([
                                ("id", Tag::String("minecraft:iron_ingot".into())),
                                ("count", Tag::Int(1)),
                            ]),
                        ),
                        ("amount", Tag::Long(5)),
                    ]),
                ),
            ])]),
        )]);
        let saved: Compound = [
            ("Items".into(), engine_items.clone()),
            ("component_upgrade".into(), component_upgrade.clone()),
        ]
        .into();

        for (idx, block_id) in upgrade_representatives.into_iter().enumerate() {
            let pos = [idx as i32 * 8, 64, 32];
            let machine = content::machine_value(&mut host, block_id, pos, Some(&saved))
                .unwrap_or_else(|| panic!("{block_id}: load with historical Items failed"));
            let mut output: Compound = [("Items".into(), engine_items.clone())].into();
            machine.save_with_host(&host.level_host(), &mut output);

            // Engine `Items` (including out-of-width legacy slot 40 + patch) stays untouched.
            assert_eq!(
                output.get(&"Items".into()),
                Some(&engine_items),
                "{block_id}: engine Items mutated"
            );
            // Independent lowercase `component_upgrade.items` index 1 stays untouched.
            assert_eq!(
                output.get(&"component_upgrade".into()),
                Some(&component_upgrade),
                "{block_id}: component_upgrade mutated"
            );

            let reloaded = content::machine_value(&mut host, block_id, pos, Some(&output))
                .unwrap_or_else(|| panic!("{block_id}: reload failed"));
            let upgrades = reloaded.upgrades().expect("reloaded upgrades");
            assert!(upgrades.input_slot().base().is_empty(), "{block_id}");
            assert_eq!(
                upgrades.output_slot().base().amount_as_int(),
                5,
                "{block_id}"
            );
        }

        // Non-upgrade machines preserve engine `Items` (including legacy index 40) without
        // inventing `component_upgrade`.
        let non_upgrade_saved: Compound = [("Items".into(), engine_items.clone())].into();
        for (idx, block_id) in [
            "mekanism:oredictionificator",
            "mekanism:fuelwood_heater",
            "mekanism:seismic_vibrator",
        ]
        .into_iter()
        .enumerate()
        {
            let pos = [idx as i32 * 8, 64, 64];
            let machine =
                content::machine_value(&mut host, block_id, pos, Some(&non_upgrade_saved))
                    .unwrap_or_else(|| panic!("{block_id}: load failed"));
            assert!(machine.upgrades().is_none(), "{block_id}");
            let mut output: Compound = [("Items".into(), engine_items.clone())].into();
            machine.save_with_host(&host.level_host(), &mut output);
            assert_eq!(
                output.get(&"Items".into()),
                Some(&engine_items),
                "{block_id}"
            );
            assert!(
                !output.contains_key(&JavaString::from("component_upgrade")),
                "{block_id}: must not invent component_upgrade"
            );
        }
    });
}
