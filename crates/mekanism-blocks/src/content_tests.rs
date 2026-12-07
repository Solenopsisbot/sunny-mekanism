// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Tests for the block-type and machine-kind layer. Expected values come from Mekanism's own code
//! and data: `MekanismBlockTypes.java`'s declarations, `FactoryType.java`'s names and base blocks,
//! `FactoryTier.java`'s process counts and `machine-usage.toml`'s defaults (through
//! `mekanism-config`'s `UsageConfig`, which carries the same defaults).

use crate::attribute::constants::{DEFAULT_MACHINE_UPGRADES, SIMPLE_MACHINE_UPGRADES};
use crate::attribute::features::AttributeSideConfig;
use crate::attribute::types::{
    AttributeEnergy, AttributeFactoryType, AttributeGui, AttributeSound, AttributeUpgradeable,
};
use crate::content::blocktype::types;
use crate::content::blocktype::{FactoryTier, FactoryType, TypeKind, block_type, factory_block_id};
use mekanism_api::tier::BaseTier;
use mekanism_config::MekanismConfig;
use mekanism_registration::MekanismBlockItemDefaults;
use mod_api::PushReaction;

#[test]
fn factory_type_names_ordinals_and_base_machines_match_upstream() {
    // FactoryType.java's nine constants in declaration order, with the machines they are of.
    let expected = [
        ("smelting", "mekanism:energized_smelter", "Smelting"),
        ("enriching", "mekanism:enrichment_chamber", "Enriching"),
        ("crushing", "mekanism:crusher", "Crushing"),
        ("compressing", "mekanism:osmium_compressor", "Compressing"),
        ("combining", "mekanism:combiner", "Combining"),
        ("purifying", "mekanism:purification_chamber", "Purifying"),
        (
            "injecting",
            "mekanism:chemical_injection_chamber",
            "Injecting",
        ),
        ("infusing", "mekanism:metallurgic_infuser", "Infusing"),
        ("sawing", "mekanism:precision_sawmill", "Sawing"),
    ];
    assert_eq!(FactoryType::ALL.len(), expected.len());
    for (ordinal, (name, base_machine, capitalized)) in expected.into_iter().enumerate() {
        let kind = FactoryType::by_id(ordinal);
        assert_eq!(kind.ordinal(), ordinal);
        assert_eq!(kind.serialized_name(), name);
        assert_eq!(kind.base_machine(), base_machine);
        assert_eq!(kind.registry_name_component_capitalized(), capitalized);
        assert_eq!(kind.translation_key(), format!("factory.mekanism.{name}"));
        assert_eq!(FactoryType::from_serialized_name(name), Some(kind));
    }
    // ByIdMap.continuous with WRAP: id 9 wraps to smelting.
    assert_eq!(FactoryType::by_id(9), FactoryType::Smelting);
    assert_eq!(
        FactoryType::FACTORY_TYPE_TOOLTIP_KEY,
        "factory.mekanism.type"
    );
}

#[test]
fn factory_tiers_carry_upstream_process_counts_and_upgrade_chain() {
    // FactoryTier.java: BASIC 3, ADVANCED 5, ELITE 7, ULTIMATE 9 processes.
    let expected = [
        (FactoryTier::BASIC, BaseTier::Basic, "basic", 3),
        (FactoryTier::ADVANCED, BaseTier::Advanced, "advanced", 5),
        (FactoryTier::ELITE, BaseTier::Elite, "elite", 7),
        (FactoryTier::ULTIMATE, BaseTier::Ultimate, "ultimate", 9),
    ];
    for (level, (tier, base, name, processes)) in expected.into_iter().enumerate() {
        assert_eq!(tier.base_tier, base);
        assert_eq!(tier.serialized_name(), name);
        assert_eq!(tier.processes, processes);
        assert_eq!(tier.ordinal(), level);
    }
    assert_eq!(FactoryTier::BASIC.next(), Some(FactoryTier::ADVANCED));
    assert_eq!(FactoryTier::ADVANCED.next(), Some(FactoryTier::ELITE));
    assert_eq!(FactoryTier::ELITE.next(), Some(FactoryTier::ULTIMATE));
    assert_eq!(FactoryTier::ULTIMATE.next(), None);
    // MekanismBlocks.registerFactory's `registerTieredBlock(tier, "_<type>_factory")`.
    assert_eq!(
        factory_block_id(FactoryTier::BASIC, FactoryType::Enriching),
        "mekanism:basic_enriching_factory"
    );
    assert_eq!(
        factory_block_id(FactoryTier::ULTIMATE, FactoryType::Sawing),
        "mekanism:ultimate_sawing_factory"
    );
}

#[test]
fn enrichment_chamber_declares_its_machines_facts_exactly() {
    let machine = block_type("mekanism:enrichment_chamber").expect("declared");
    assert_eq!(
        machine.kind(),
        TypeKind::FactoryMachine,
        "MekanismBlockTypes.ENRICHMENT_CHAMBER is a `createFactoryMachine`"
    );
    assert_eq!(
        machine.description(),
        "description.mekanism.enrichment_chamber"
    );
    assert_eq!(machine.tile_type(), Some("mekanism:enrichment_chamber"));
    assert_eq!(
        machine
            .get::<AttributeGui>()
            .map(|gui| gui.container.as_str()),
        Some("mekanism:enrichment_chamber")
    );
    assert_eq!(
        machine
            .get::<AttributeSound>()
            .map(|sound| sound.sound.as_str()),
        Some("mekanism:tile.machine.enrichment_chamber")
    );
    assert_eq!(
        machine.computer_name(),
        Some("enrichmentChamber"),
        "withComputerSupport(\"enrichmentChamber\")"
    );
    // MekanismConfig.usage.enrichmentChamber = 5, TileEntityElectricMachine takes 200 ticks, and
    // AttributeEnergy stores usage * max(ticks, 4).
    let energy = machine.get::<AttributeEnergy>().expect("energy");
    assert_eq!(energy.usage(), 5);
    assert_eq!(energy.base_ticks_required(), 200);
    assert_eq!(energy.storage(), 1_000);
    assert_eq!(
        machine
            .get::<AttributeSideConfig>()
            .expect("sides")
            .supported_types,
        vec!["items", "energy"],
        "AttributeSideConfig.ELECTRIC_MACHINE"
    );
    assert!(machine.has::<crate::attribute::types::AttributeUpgradeSupport>());
    assert_eq!(
        machine
            .get::<crate::attribute::types::AttributeUpgradeSupport>()
            .expect("upgrades")
            .supported_upgrades,
        DEFAULT_MACHINE_UPGRADES.supported_upgrades
    );
    // A factory machine knows its factory kind and upgrades into the basic factory of it.
    assert_eq!(machine.factory_type(), Some(FactoryType::Enriching));
    assert_eq!(
        machine
            .get::<AttributeUpgradeable>()
            .expect("upgradeable")
            .upgrade_block
            .as_deref(),
        Some("mekanism:basic_enriching_factory")
    );
}

#[test]
fn machines_that_override_the_class_defaults_keep_their_own_values() {
    // PurificationChamber: the advanced upgrade tag, not the standard one.
    let purification = block_type("mekanism:purification_chamber").expect("declared");
    assert_eq!(
        purification
            .get::<crate::attribute::types::AttributeUpgradeSupport>()
            .expect("upgrades")
            .supported_upgrades,
        crate::attribute::constants::DEFAULT_ADVANCED_MACHINE_UPGRADES.supported_upgrades
    );
    assert!(purification.has::<crate::attribute::features::AttributeComparator>());
    // Resistive heater: no comparator (`without(AttributeComparator.class)`), muffle only, melt light.
    let heater = block_type("mekanism:resistive_heater").expect("declared");
    assert!(!heater.has::<crate::attribute::features::AttributeComparator>());
    assert_eq!(
        heater
            .get::<crate::attribute::types::AttributeUpgradeSupport>()
            .expect("upgrades")
            .supported_upgrades,
        "mekanism:upgrade_support/muffling_only"
    );
    assert_eq!(
        heater.get::<AttributeEnergy>().expect("energy").usage(),
        100
    );
    assert_eq!(
        heater
            .get::<crate::attribute::types::AttributeStateActive>()
            .expect("active")
            .ambient_light,
        13,
        "Attributes.ACTIVE_MELT_LIGHT"
    );
    // Formulaic assemblicator: the simple upgrade tag, items and energy.
    let assemblicator = block_type("mekanism:formulaic_assemblicator").expect("declared");
    assert_eq!(
        assemblicator
            .get::<crate::attribute::types::AttributeUpgradeSupport>()
            .expect("upgrades")
            .supported_upgrades,
        SIMPLE_MACHINE_UPGRADES.supported_upgrades
    );
    assert_eq!(
        assemblicator
            .get::<AttributeEnergy>()
            .expect("energy")
            .base_ticks_required(),
        40
    );
    // Teleporter: an energy storage instead of a usage, no active state, no facing, light 3.
    let teleporter = block_type("mekanism:teleporter").expect("declared");
    assert!(!teleporter.has::<AttributeEnergy>());
    assert!(!teleporter.has::<crate::attribute::state::AttributeStateFacing>());
    assert!(!teleporter.has::<crate::attribute::types::AttributeStateActive>());
    assert!(!teleporter.has_default_effects());
    assert_eq!(
        teleporter
            .get::<crate::attribute::types::AttributeLight>()
            .expect("light")
            .light,
        3
    );
    // Solar neutron activator: chemical and item sides only, a cell above, no particle effect.
    let solar = block_type("mekanism:solar_neutron_activator").expect("declared");
    assert_eq!(
        solar
            .get::<AttributeSideConfig>()
            .expect("sides")
            .supported_types,
        vec!["chemicals", "items"]
    );
    assert!(solar.has::<crate::attribute::bounding::AttributeHasBounding>());
    assert!(!solar.has_default_effects());
}

#[test]
fn factory_energy_scales_by_the_tiers_process_count() {
    // The enrichment chamber uses 5 energy over 200 ticks; a factory of `processes` parallel
    // operations scales the storage multiplier (not the usage).
    for (tier, processes) in [
        (FactoryTier::BASIC, 3),
        (FactoryTier::ADVANCED, 5),
        (FactoryTier::ELITE, 7),
        (FactoryTier::ULTIMATE, 9),
    ] {
        let factory =
            block_type(&factory_block_id(tier, FactoryType::Enriching)).expect("declared");
        assert_eq!(factory.kind(), TypeKind::Factory);
        assert_eq!(factory.description(), "description.mekanism.factory");
        assert_eq!(factory.factory_tier(), Some(tier));
        let energy = factory.get::<AttributeEnergy>().expect("energy");
        assert_eq!(energy.usage(), 5);
        assert_eq!(energy.storage(), 1_000 * processes);
        assert_eq!(
            factory
                .get::<AttributeFactoryType>()
                .expect("factory kind")
                .factory_type,
            "enriching"
        );
        // The tier attribute and the chain into the next tier.
        assert_eq!(
            factory
                .get::<crate::attribute::types::AttributeTier>()
                .expect("tier")
                .base_tier(),
            tier.base_tier
        );
        // `Factory`'s constructor adds the upgrade only below the last tier, and never the
        // machine's own link into the basic factory.
        match tier.next() {
            Some(next) => assert_eq!(
                factory
                    .get::<AttributeUpgradeable>()
                    .expect("a factory below the last tier upgrades")
                    .upgrade_block
                    .as_deref(),
                Some(factory_block_id(next, FactoryType::Enriching).as_str())
            ),
            None => assert!(
                factory.get::<AttributeUpgradeable>().is_none(),
                "the ultimate factory upgrades into nothing"
            ),
        }
        assert_eq!(factory.prefab(), crate::prefab::PrefabKind::FactoryMachine);
    }
}

#[test]
fn every_declared_machine_has_a_tile_and_no_duplicate_id() {
    let mut seen = std::collections::BTreeSet::new();
    let mut machines = 0;
    let mut factories = 0;
    for block_type in types::all() {
        assert!(
            seen.insert(block_type.id()),
            "duplicate declaration for {}",
            block_type.id()
        );
        assert!(
            block_type.tile_type().is_some(),
            "{} has no tile",
            block_type.id()
        );
        assert!(
            block_type
                .description()
                .starts_with("description.mekanism."),
            "{} has a description key",
            block_type.id()
        );
        match block_type.kind() {
            TypeKind::Factory => factories += 1,
            _ => machines += 1,
        }
    }
    // Every non-factory block type with a tile: the `Machine` declarations plus the `BlockTypeTile`
    // ones in this table (teleporter, heaters, vibrator, oredictionificator, the five QIO blocks).
    assert_eq!(
        machines, 40,
        "MekanismBlockTypes' machine and tile declarations"
    );
    assert_eq!(factories, 4 * 9, "every tier of every factory kind");
}

#[test]
fn a_machines_declaration_is_piston_immovable_and_has_its_state_properties() {
    let machine = block_type("mekanism:crusher").expect("declared");
    let mut declaration = mod_api::Block::new("mekanism:crusher", "minecraft:iron_block");
    machine.declare(&mut declaration);
    assert_eq!(
        declaration.properties.push_reaction,
        Some(PushReaction::Immoveable),
        "BlockMekanism.getPistonPushReaction"
    );
    // BlockTile.defaultProperties: hardness 3.5, explosion resistance 16, tool required.
    assert_eq!(declaration.properties.hardness, Some(3.5));
    assert_eq!(declaration.properties.explosion_resistance, Some(16.0));
    data_assert_properties(&declaration, &["facing", "active"]);
    // A machine's item carries the SECURITY, REDSTONE_CONTROL, UPGRADES and DESCRIPTION
    // components (BlockDeferredRegister.register's attribute reads).
    let defaults: MekanismBlockItemDefaults = machine.item_defaults();
    assert!(defaults.security);
    assert!(defaults.redstone_control);
    assert!(defaults.upgrades);
    assert_eq!(
        defaults.description_key.as_deref(),
        Some("description.mekanism.crusher")
    );
}

fn data_assert_properties(declaration: &mod_api::Block, expected: &[&str]) {
    for name in expected {
        assert!(
            declaration.state_properties.contains_key(*name),
            "declaration has the {name} property"
        );
    }
}

#[test]
fn electrolytic_separator_usage_is_twice_hydrogens_density() {
    // ChemicalUtils.DEFAULT_HYDROGEN_ENERGY_DENSITY is 2 and the usage is
    // MathUtils.multiplyClamped(2, density).
    assert_eq!(types::hydrogen_energy_density(), 2);
    let separator = block_type("mekanism:electrolytic_separator").expect("declared");
    assert_eq!(
        separator.get::<AttributeEnergy>().expect("energy").usage(),
        4
    );
    types::set_hydrogen_energy_density(200_000);
    assert_eq!(
        block_type("mekanism:electrolytic_separator")
            .expect("declared")
            .get::<AttributeEnergy>()
            .expect("energy")
            .usage(),
        400_000
    );
    types::set_hydrogen_energy_density(2);
}

#[test]
fn digital_miner_has_seventeen_bounding_cells() {
    // MekanismBlockTypes.DIGITAL_MINER's inline handler: x -1..1, y 0..1, z -1..1, without the
    // main cell, in x, y, z order.
    let offsets = types::digital_miner_offsets();
    assert_eq!(offsets.len(), 3 * 2 * 3 - 1);
    assert_eq!(offsets.first(), Some(&[-1, 0, -1]));
    assert_eq!(offsets.last(), Some(&[1, 1, 1]));
    assert!(!offsets.contains(&[0, 0, 0]));
    let miner = block_type("mekanism:digital_miner").expect("declared");
    assert!(miner.has::<crate::attribute::bounding::AttributeHasBounding>());
    // The miner's ticks per mine are the general config's, as `withEnergyUsage(usage, tickSupplier)`.
    assert_eq!(
        miner
            .get::<AttributeEnergy>()
            .expect("energy")
            .base_ticks_required(),
        i64::from(MekanismConfig::general().miner_ticks_per_mine.get())
    );
}

#[test]
fn a_machine_and_a_factory_ask_for_different_particle_effects() {
    // `Machine`'s constructor adds smoke and redstone dust; `FactoryBuilder` replaces that with a
    // dense smoke effect. Neither is an attribute before the particle keys exist, so the flag and
    // the kind decide it.
    let machine = block_type("mekanism:enrichment_chamber").expect("declared");
    assert!(machine.has_default_effects());
    assert_eq!(
        machine.kind(),
        TypeKind::FactoryMachine,
        "the enrichment chamber has a factory form"
    );
    // A machine with no factory form is a plain `Machine` (`createMachine`).
    assert_eq!(
        block_type("mekanism:rotary_condensentrator")
            .expect("declared")
            .kind(),
        TypeKind::Machine
    );
    let factory = block_type("mekanism:basic_enriching_factory").expect("declared");
    assert!(factory.has_default_effects());
    assert_eq!(factory.kind(), TypeKind::Factory);
    // `.without(AttributeParticleFX.class)`.
    assert!(
        !block_type("mekanism:seismic_vibrator")
            .expect("declared")
            .has_default_effects()
    );
}

#[test]
fn machine_items_start_with_their_registration_components() {
    use crate::item::block::{EnergyCubeSideConfig, SideConfigPreset, energy_cube_components};
    let machine = block_type("mekanism:enrichment_chamber").expect("declared");
    let components = crate::item::machine_components(machine);
    let ids: Vec<&str> = components.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "mekanism:factory_type",
            "mekanism:ejector",
            "mekanism:side_config"
        ],
        "MekanismBlocks.ENRICHMENT_CHAMBER's item components"
    );
    assert_eq!(
        components[0].1,
        Some(mod_api::Tag::String("enriching".into()))
    );
    // A factory's item also carries its tier and `SORTING = false`.
    let factory = block_type("mekanism:elite_smelting_factory").expect("declared");
    let factory_ids: Vec<String> = crate::item::machine_components(factory)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(
        factory_ids,
        [
            "mekanism:factory_type",
            "mekanism:tier/factory",
            "mekanism:sorting",
            "mekanism:ejector",
            "mekanism:side_config",
        ]
    );
    // A machine whose registration adds no side config gets no ejector either.
    let pump = block_type("mekanism:electric_pump").expect("declared");
    assert!(crate::item::machine_components(pump).is_empty());
    assert_eq!(
        crate::item::block::machine_side_config("mekanism:combiner"),
        Some(SideConfigPreset::ExtraMachine)
    );
    // An energy cube item: its tier, a default ejector and items-out/front energy-out.
    let cube = energy_cube_components(BaseTier::Elite);
    assert_eq!(
        cube[0].1,
        Some(mod_api::Tag::String("elite".into())),
        "ENERGY_CUBE_TIER carries the tier's serialized name"
    );
    assert_eq!(cube.len(), 3);
    let default = crate::item::block::energy_cube_side_config(EnergyCubeSideConfig::Default);
    assert_eq!(default, expected_energy_cube_side_config());
}

/// The energy cube item's default side configuration, built by hand from Mekanism's constants.
fn expected_energy_cube_side_config() -> mekanism_components::side_config::AttachedSideConfig {
    mekanism_components::side_config::AttachedSideConfig::from_entries([
        (
            mekanism_components::side_config::TransmissionType::Item,
            mekanism_components::side_config::LightConfigInfo::front_out_no_eject(),
        ),
        (
            mekanism_components::side_config::TransmissionType::Energy,
            mekanism_components::side_config::LightConfigInfo::front_out_eject(),
        ),
    ])
}

#[test]
fn qio_block_types_declare_their_java_attributes() {
    use crate::attribute::features::{AttributeInventory, AttributeRedstone};
    use crate::attribute::state::{
        ALL_DIRECTIONS, AttributeStateFacing, FacePlacementType, HORIZONTAL_DIRECTIONS,
    };
    use crate::attribute::types::{
        AttributeCustomShape, AttributeStateActive, AttributeUpgradeSupport,
    };

    // MekanismBlockTypes.java:658-699: five `BlockTileBuilder.createBlock` rows, each adding its
    // attributes one at a time on top of `BlockTypeTile` (no machine defaults).
    let drive_array = block_type("mekanism:qio_drive_array").expect("declared");
    assert_eq!(drive_array.kind(), TypeKind::Tile);
    assert_eq!(
        drive_array.description(),
        "description.mekanism.qio_drive_array"
    );
    assert_eq!(drive_array.tile_type(), Some("mekanism:qio_drive_array"));
    assert_eq!(drive_array.computer_name(), Some("qioDriveArray"));
    assert_eq!(
        drive_array
            .get::<AttributeGui>()
            .map(|gui| gui.container.as_str()),
        Some("mekanism:qio_drive_array")
    );
    // `new AttributeStateFacing()`: horizontal, from the placing player.
    let facing = drive_array
        .get::<AttributeStateFacing>()
        .expect("facing (:663)");
    assert_eq!(facing.values, HORIZONTAL_DIRECTIONS);
    assert_eq!(facing.placement_type, FacePlacementType::PlayerLocation);
    assert!(drive_array.has::<AttributeInventory>());
    assert!(
        !drive_array.has::<AttributeRedstone>(),
        ":663 adds no REDSTONE"
    );
    assert!(
        !drive_array.has::<AttributeUpgradeSupport>(),
        "the drive array declares no upgrade tag"
    );

    // :666-673 dashboard: six-way from the clicked face, security, active, inventory.
    let dashboard = block_type("mekanism:qio_dashboard").expect("declared");
    assert_eq!(dashboard.computer_name(), Some("qioDashboard"));
    let facing = dashboard
        .get::<AttributeStateFacing>()
        .expect("facing (:668)");
    assert_eq!(facing.values, ALL_DIRECTIONS);
    assert_eq!(facing.placement_type, FacePlacementType::SelectedFace);
    assert!(dashboard.has::<AttributeInventory>());
    assert!(!dashboard.has::<AttributeRedstone>());
    assert!(!dashboard.has::<AttributeUpgradeSupport>());

    // :674-682 importer: six-way, security, redstone, the filter-handler upgrade tag, no inventory.
    let importer = block_type("mekanism:qio_importer").expect("declared");
    assert_eq!(importer.computer_name(), Some("qioImporter"));
    assert!(importer.has::<AttributeRedstone>());
    assert!(
        !importer.has::<AttributeInventory>(),
        ":676 lists no INVENTORY"
    );
    let upgrades = importer
        .get::<AttributeUpgradeSupport>()
        .expect("upgrades (:678)");
    assert_eq!(
        upgrades.supported_upgrades,
        "mekanism:upgrade_support/qio_filter_handler"
    );
    // `data/mekanism/tags/mekanism/upgrade/upgrade_support/qio_filter_handler.json` is speed
    // alone, so the speed upgrade is what `getUpgradeEffect` reads for the transit counts
    // (TileEntityQIOFilterHandler.java:92-98).
    assert_eq!(
        mekanism_api::upgrade::tag_members(upgrades.supported_upgrades),
        Some(&["mekanism:speed"][..])
    );

    // :683-691 exporter: the importer's set plus an inventory and the exporter's name.
    let exporter = block_type("mekanism:qio_exporter").expect("declared");
    assert_eq!(exporter.computer_name(), Some("qioExporter"));
    assert!(exporter.has::<AttributeRedstone>());
    assert!(exporter.has::<AttributeInventory>());
    assert_eq!(
        exporter
            .get::<AttributeUpgradeSupport>()
            .expect("upgrades (:688)")
            .supported_upgrades,
        "mekanism:upgrade_support/qio_filter_handler"
    );

    // :692-699 redstone adapter: six-way, security, active and the emitter (Java's
    // `AttributeRedstoneEmitter`, whose level and wire rule are `docs/gaps/port-w56.md`'s two
    // deviations).
    let adapter = block_type("mekanism:qio_redstone_adapter").expect("declared");
    assert_eq!(adapter.computer_name(), Some("qioRedstoneAdapter"));
    assert!(
        adapter.has::<crate::attribute::features::AttributeRedstoneEmitter>(),
        ":696 adds AttributeRedstoneEmitter"
    );
    assert!(!adapter.has::<AttributeRedstone>());
    assert!(!adapter.has::<AttributeInventory>());
    assert!(!adapter.has::<AttributeUpgradeSupport>());

    // Every one is security-protected, has the active state and its own custom shape.
    for id in [
        "mekanism:qio_drive_array",
        "mekanism:qio_dashboard",
        "mekanism:qio_importer",
        "mekanism:qio_exporter",
        "mekanism:qio_redstone_adapter",
    ] {
        let machine = block_type(id).expect("declared");
        assert!(
            machine.has::<crate::attribute::features::AttributeSecurity>(),
            "{id} declares SECURITY"
        );
        assert!(
            machine.has::<AttributeStateActive>(),
            "{id} declares ACTIVE"
        );
        assert!(
            machine.has::<AttributeCustomShape>(),
            "{id} declares withCustomShape"
        );
    }
}

#[test]
fn the_qio_blocks_follow_the_dimensional_stabilizer_in_java_order() {
    // MekanismBlockTypes.java:658-699 declares the five QIO blocks after DIMENSIONAL_STABILIZER
    // (:651-656) and before DYNAMIC_TANK (:701), in this order.
    let ids: Vec<&str> = types::all().map(|block_type| block_type.id()).collect();
    let stabilizer = ids
        .iter()
        .position(|id| *id == "mekanism:dimensional_stabilizer")
        .expect("declared");
    let after: Vec<&str> = ids.iter().skip(stabilizer + 1).take(5).copied().collect();
    let expected = [
        "mekanism:qio_drive_array",
        "mekanism:qio_dashboard",
        "mekanism:qio_importer",
        "mekanism:qio_exporter",
        "mekanism:qio_redstone_adapter",
    ];
    assert_eq!(after, expected.to_vec());
}

#[test]
fn qio_items_carry_their_registrations_components() {
    use crate::item::qio_components;
    use mod_api::{Component as _, Tag};

    fn ids(block_id: &str) -> Vec<String> {
        qio_components(block_id)
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }

    // MekanismBlocks.java:911-943, one row per block item, in Java's component order.
    assert!(
        qio_components("mekanism:qio_drive_array").is_empty(),
        ":911-917 adds no component (its drives are slots)"
    );
    assert_eq!(
        ids("mekanism:qio_dashboard"),
        ["mekanism:insert_into_frequency"]
    );
    assert_eq!(
        ids("mekanism:qio_importer"),
        ["mekanism:auto", "mekanism:filters"]
    );
    assert_eq!(
        ids("mekanism:qio_exporter"),
        ["mekanism:auto", "mekanism:round_robin", "mekanism:filters"]
    );
    assert_eq!(
        ids("mekanism:qio_redstone_adapter"),
        [
            "mekanism:fuzzy",
            "mekanism:inverse",
            "mekanism:long_amount",
            "mekanism:item_target",
        ]
    );
    assert!(
        qio_components("mekanism:enrichment_chamber").is_empty(),
        "an id this table does not know has no QIO components"
    );

    // The values Java sets: `INSERT_INTO_FREQUENCY = true`, `AUTO = false`,
    // `ROUND_ROBIN = false`, `FILTER_AWARE = EMPTY`, `FUZZY`/`INVERSE = false`,
    // `LONG_AMOUNT = 0L`, `ITEM_TARGET = ItemResource.EMPTY`.
    assert_eq!(
        qio_components("mekanism:qio_dashboard")[0].1,
        Some(Tag::Byte(1))
    );
    let importer = qio_components("mekanism:qio_importer");
    assert_eq!(importer[0].1, Some(Tag::Byte(0)), "AUTO = false");
    assert_eq!(
        mekanism_components::registry::descriptors::FILTER_AWARE
            .decode(&importer[1].1.clone().expect("a value")),
        Some(mekanism_components::data::FilterAware::EMPTY),
        "FILTER_AWARE = FilterAware.EMPTY"
    );
    let adapter = qio_components("mekanism:qio_redstone_adapter");
    assert_eq!(adapter[0].1, Some(Tag::Byte(0)), "FUZZY = false");
    assert_eq!(adapter[1].1, Some(Tag::Byte(0)), "INVERSE = false");
    assert_eq!(adapter[2].1, Some(Tag::Long(0)), "LONG_AMOUNT = 0L");
}

#[test]
fn upgrade_support_tags_are_upstreams_upgrade_support_tags() {
    // MekanismTags.Upgrades.<NAME> = tag("upgrade_support/<name>").
    use crate::attribute::types::upgrade_tags;
    assert_eq!(
        upgrade_tags::DEFAULT_MACHINE_UPGRADES,
        "mekanism:upgrade_support/default_machine"
    );
    assert_eq!(
        upgrade_tags::SIMPLE_MACHINE_UPGRADES,
        "mekanism:upgrade_support/simple_machine"
    );
    assert_eq!(
        upgrade_tags::XP_CONTAINMENT_ONLY,
        "mekanism:upgrade_support/xp_containment_only"
    );
    assert_eq!(
        types::UPGRADE_TAGS_DIGITAL_MINER,
        "mekanism:upgrade_support/digital_miner"
    );
}
