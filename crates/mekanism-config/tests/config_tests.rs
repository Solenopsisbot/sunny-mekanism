// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

use mekanism_api::text::HasTranslationKey;
use mekanism_api::tier::BaseTier;
use mekanism_config::translation::{
    IConfigTranslation, MekanismConfigTranslations, OreConfigTranslations,
    OreVeinConfigTranslations, TierTranslations, TranslationPreset,
};
use mekanism_config::{
    AnchorType, ClientConfig, ConfigBasedCachedFloatSupplier, ConfigBasedCachedIntSupplier,
    ConfigBasedCachedLongSupplier, ConfigBasedCachedSupplier, ConfigSpecBuilder,
    ConfigValueInvalidationListener, GearConfig, GeneralConfig, HeightShape, ListSortType,
    LocalConfig, MekanismConfig, MekanismConfigFile, MekanismConfigType, MekanismStartupConfig,
    OreKind, OreVeinType, RestartType, SortDirection, StorageConfig, TemperatureUnit, TierConfig,
    UsageConfig, WindowPosition, WindowType, WorldConfig,
};
use mod_api::{
    ConfigKind, ConfigListener, ConfigRegistrationError, ConfigSpec, ConfigSpecsRegistrar,
};
use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn all_nine_configs_have_exact_filenames_paths_and_sides() {
    let cfg = MekanismConfig::new();
    let expected = [
        (
            "client",
            "Mekanism/client.toml",
            "Client Config",
            MekanismConfigType::Client,
            ConfigKind::Client,
        ),
        (
            "local",
            "Mekanism/local.toml",
            "Local Config",
            MekanismConfigType::Local,
            ConfigKind::Common,
        ),
        (
            "general",
            "Mekanism/general.toml",
            "General Config",
            MekanismConfigType::Synced,
            ConfigKind::Server,
        ),
        (
            "gear",
            "Mekanism/gear.toml",
            "Gear Config",
            MekanismConfigType::Synced,
            ConfigKind::Server,
        ),
        (
            "startup",
            "Mekanism/startup.toml",
            "Startup Config",
            MekanismConfigType::Startup,
            ConfigKind::Common,
        ),
        (
            "machine-storage",
            "Mekanism/machine-storage.toml",
            "Storage Config",
            MekanismConfigType::Synced,
            ConfigKind::Server,
        ),
        (
            "tiers",
            "Mekanism/tiers.toml",
            "Tier Config",
            MekanismConfigType::Synced,
            ConfigKind::Server,
        ),
        (
            "machine-usage",
            "Mekanism/machine-usage.toml",
            "Usage Config",
            MekanismConfigType::Synced,
            ConfigKind::Server,
        ),
        (
            "world",
            "Mekanism/world.toml",
            "World Config",
            MekanismConfigType::Synced,
            ConfigKind::Server,
        ),
    ];

    let all = cfg.all_configs();
    assert_eq!(all.len(), expected.len());
    for (config, (name, rel_path, title, mek_type, sunrise_kind)) in all.iter().zip(expected) {
        assert_eq!(config.file_name(), name);
        assert_eq!(config.relative_path(), PathBuf::from(rel_path));
        assert_eq!(config.translation(), title);
        assert_eq!(config.config_type(), mek_type);
        assert_eq!(config.config_type().sunrise_kind(), sunrise_kind);
    }
}

#[test]
fn all_nine_configs_emit_valid_toml_and_round_trip_cleanly() {
    let cfg = MekanismConfig::new();
    for config in cfg.all_configs() {
        let toml_text = config.default_toml();
        assert!(
            !toml_text.is_empty(),
            "{} produced empty default TOML",
            config.file_name()
        );
        // Must parse as valid TOML 1.0/1.1
        let parsed: toml::Table = toml::from_str(&toml_text).unwrap_or_else(|err| {
            panic!(
                "{} default TOML invalid: {err}\n{toml_text}",
                config.file_name()
            )
        });
        assert!(!parsed.is_empty());

        // Must load back cleanly and mark loaded
        assert!(!config.is_loaded());
        config.load_toml(&toml_text).unwrap_or_else(|err| {
            panic!(
                "{} failed to load its own default TOML: {err}",
                config.file_name()
            )
        });
        assert!(config.is_loaded());
        assert_eq!(config.to_toml(), toml_text);
    }
}

#[test]
fn register_configs_registers_all_nine_files_with_listeners() {
    struct RecordingRegistrar {
        count: usize,
        has_listener: Vec<bool>,
    }

    impl ConfigSpecsRegistrar for RecordingRegistrar {
        fn register_config(
            &mut self,
            _spec: ConfigSpec,
            listener: Option<Arc<ConfigListener>>,
        ) -> Result<(), ConfigRegistrationError> {
            self.count += 1;
            self.has_listener.push(listener.is_some());
            Ok(())
        }
    }

    let cfg = MekanismConfig::new();
    let mut recorder = RecordingRegistrar {
        count: 0,
        has_listener: Vec::new(),
    };
    cfg.register_configs(&mut recorder).unwrap();
    assert_eq!(recorder.count, 9);
    assert!(recorder.has_listener.iter().all(|&has| has));
}

#[test]
fn client_config_defaults_keys_ranges_and_window_positions() {
    let client = ClientConfig::new();

    // Key paths and defaults
    assert_eq!(
        client.white_radial_text.dotted_path(),
        "accessibility.whiteRadialText"
    );
    assert!(!client.white_radial_text.get());
    assert_eq!(
        client.opaque_transmitters.dotted_path(),
        "accessibility.opaqueTransmitters"
    );
    assert_eq!(
        client
            .spec()
            .entry_by_path("accessibility.opaqueTransmitters")
            .unwrap()
            .restart,
        RestartType::Game
    );
    assert!(client.allow_mode_scroll.get());

    assert_eq!(client.base_sound_volume.dotted_path(), "sounds.baseVolume");
    assert_eq!(client.base_sound_volume.get(), 1.0);
    assert_eq!(client.base_sound_volume.range(), (0.0, 10.0));
    assert!(client.enable_player_sounds.get());
    assert!(client.enable_machine_sounds.get());

    assert_eq!(client.energy_color.dotted_path(), "rendering.energyColor");
    assert_eq!(client.energy_color.get(), 0x3CFE9A);
    assert_eq!(client.ber_range.dotted_path(), "rendering.berRange");
    assert_eq!(client.ber_range.get(), 256);
    assert_eq!(client.ber_range.range(), Some((1, 1_024)));

    assert_eq!(
        client.radiation_particle_radius.dotted_path(),
        "rendering.particle.radiationParticleRadius"
    );
    assert_eq!(client.radiation_particle_radius.get(), 30);
    assert_eq!(client.radiation_particle_radius.range(), Some((2, 64)));
    assert_eq!(client.radiation_particle_count.get(), 100);
    assert_eq!(client.radiation_particle_count.range(), Some((0, 1_000)));
    assert!(client.render_tool_aoe_particles.get());

    assert_eq!(client.hud_scale.dotted_path(), "hud.scale");
    assert_eq!(client.hud_scale.get(), 0.6_f32);
    assert_eq!(client.hud_scale.range(), (0.25, 1.0));
    assert_eq!(client.hud_opacity.get(), 0.4_f32);
    assert_eq!(client.hud_color.get(), 0x40F5F0);
    assert_eq!(client.hud_warning_color.get(), 0xFFDD4F);
    assert_eq!(client.hud_danger_color.get(), 0xFF383C);
    assert_eq!(client.hud_jitter.get(), 6.0_f32);
    assert_eq!(client.hud_jitter.range(), (1.0, 100.0));

    assert_eq!(
        client.qio_item_viewer_sort_type.dotted_path(),
        "qio.sortType"
    );
    assert_eq!(client.qio_item_viewer_sort_type.get(), ListSortType::Name);
    assert_eq!(
        client.qio_item_viewer_sort_direction.get(),
        SortDirection::Ascending
    );
    assert_eq!(client.qio_item_viewer_slots_x.get(), 8);
    assert_eq!(client.qio_item_viewer_slots_x.range(), Some((8, 16)));
    assert_eq!(client.qio_item_viewer_slots_y.get(), 4);
    assert_eq!(client.qio_item_viewer_slots_y.range(), Some((2, 48)));

    // 12 window sections (10 types, crafting has 3 slots, Unspecified has 0)
    assert_eq!(client.last_window_positions.len(), 12);
    assert!(client.last_window_positions["crafting0"].pinned.is_some());
    assert!(client.last_window_positions["crafting1"].pinned.is_some());
    assert!(client.last_window_positions["crafting2"].pinned.is_some());
    assert!(client.last_window_positions["side_config"].pinned.is_some());
    assert!(client.last_window_positions["color"].pinned.is_none());
    assert_eq!(
        client.last_window_position(WindowType::Crafting, 1),
        WindowPosition {
            x: i32::MAX,
            y: i32::MAX,
            pinned: false,
        }
    );

    // Loading overrides + case-insensitive enums + out-of-range fallback
    let custom_toml = r#"
[accessibility]
whiteRadialText = true

[qio]
sortType = "registry_name"
sortDirection = "DESCENDING"
slotsWide = 12
slotsTall = 999

[window.crafting1]
x = 42
y = 84
pinned = true
"#;
    client.load_toml(custom_toml).unwrap();
    assert!(client.white_radial_text.get());
    assert_eq!(
        client.qio_item_viewer_sort_type.get(),
        ListSortType::RegistryName
    );
    assert_eq!(
        client.qio_item_viewer_sort_direction.get(),
        SortDirection::Descending
    );
    assert_eq!(client.qio_item_viewer_slots_x.get(), 12);
    // 999 is outside 2..=48 -> falls back to default 4
    assert_eq!(client.qio_item_viewer_slots_y.get(), 4);
    assert_eq!(
        client.last_window_position(WindowType::Crafting, 1),
        WindowPosition {
            x: 42,
            y: 84,
            pinned: true,
        }
    );
}

#[test]
fn local_and_startup_and_storage_and_usage_defaults_match_mekanism() {
    let local = LocalConfig::new();
    assert_eq!(local.compact_energy_threshold.get(), 10_000);
    assert_eq!(local.compact_energy_threshold.range(), (1_000, i64::MAX));
    assert_eq!(local.temp_unit.get(), TemperatureUnit::Kelvin);
    assert!(local.enable_decay_timers.get());
    assert!(local.copy_block_data.get());
    assert!(local.holidays.get());

    local
        .load_toml(
            "compactEnergyThreshold = 500\ntemperatureUnit = \"celsius\"\nholidays = false\n",
        )
        .unwrap();
    // 500 < min 1_000 -> default 10_000
    assert_eq!(local.compact_energy_threshold.get(), 10_000);
    assert_eq!(local.temp_unit.get(), TemperatureUnit::Celsius);
    assert!(!local.holidays.get());

    let startup = MekanismStartupConfig::new();
    assert_eq!(
        startup.armored_free_runner_armor.dotted_path(),
        "gear.armored_free_runner.armor"
    );
    assert_eq!(startup.armored_free_runner_armor.get(), 3);
    assert_eq!(startup.armored_free_runner_toughness.get(), 2.0_f32);
    assert_eq!(
        startup.armored_free_runner_knockback_resistance.get(),
        0.0_f32
    );
    assert_eq!(startup.armored_jetpack_armor.get(), 8);
    assert_eq!(startup.meka_suit_helmet_armor.get(), 3);
    assert_eq!(startup.meka_suit_body_armor_armor.get(), 8);
    assert_eq!(startup.meka_suit_pants_armor.get(), 6);
    assert_eq!(startup.meka_suit_boots_armor.get(), 3);
    assert_eq!(startup.meka_suit_toughness.get(), 3.0_f32);
    assert_eq!(startup.meka_suit_knockback_resistance.get(), 0.1_f32);
    // Every startup entry requires game restart
    for entry in startup.spec().entries() {
        assert_eq!(entry.restart, RestartType::Game, "{}", entry.path.join("."));
    }

    let storage = StorageConfig::new();
    assert_eq!(storage.laser_amplifier.get(), 5_000_000);
    assert_eq!(storage.laser_tractor_beam.get(), 5_000_000);
    assert_eq!(storage.teleporter.get(), 1_000);
    assert_eq!(storage.sps_port.get(), 1_000_000_000);

    let usage = UsageConfig::new();
    assert_eq!(usage.enrichment_chamber.get(), 5);
    assert_eq!(usage.osmium_compressor.get(), 15);
    assert_eq!(usage.crusher.get(), 8);
    assert_eq!(usage.digital_miner.get(), 40);
    assert_eq!(usage.charge_pad.dotted_path(), "chargepad");
    assert_eq!(usage.charge_pad.get(), 1_024);
    assert_eq!(usage.chemical_dissolution_chamber.get(), 16);
    assert_eq!(usage.laser.get(), 20);
    assert!(usage.randomized_consumption.get());
    assert_eq!(
        usage
            .spec()
            .entry_by_path("randomizedConsumption")
            .unwrap()
            .restart,
        RestartType::World
    );
    assert_eq!(usage.teleporter_base.dotted_path(), "teleporter.base");
    assert_eq!(usage.teleporter_base.get(), 100);
    assert_eq!(usage.teleporter_distance.get(), 2);
    assert_eq!(usage.teleporter_dimension_penalty.get(), 1_000);
}

#[test]
fn tier_config_defaults_and_keys_match_all_eleven_tier_enums() {
    let tiers = TierConfig::new();

    // Energy cubes
    assert_eq!(
        tiers.energy_cube(BaseTier::Basic).capacity.dotted_path(),
        "energy_cubes.basicCapacity"
    );
    assert_eq!(tiers.energy_cube(BaseTier::Basic).capacity.get(), 5_000);
    assert_eq!(tiers.energy_cube(BaseTier::Basic).output.get(), 500);
    assert_eq!(tiers.energy_cube(BaseTier::Ultimate).capacity.get(), 75_000);
    assert_eq!(tiers.energy_cube(BaseTier::Ultimate).output.get(), i32::MAX);
    assert_eq!(
        tiers.energy_cube(BaseTier::Creative).capacity.get(),
        i64::MAX
    );

    // Fluid & chemical tanks
    assert_eq!(tiers.fluid_tank(BaseTier::Basic).capacity.get(), 32_000);
    assert_eq!(tiers.fluid_tank(BaseTier::Ultimate).output.get(), 64_000);
    assert_eq!(tiers.chemical_tank(BaseTier::Basic).capacity.get(), 64_000);
    assert_eq!(
        tiers.chemical_tank(BaseTier::Ultimate).capacity.get(),
        8_192_000
    );
    assert_eq!(
        tiers.chemical_tank(BaseTier::Ultimate).output.get(),
        512_000
    );

    // Bins
    assert_eq!(tiers.bin(BaseTier::Basic).get(), 4_096);
    assert_eq!(tiers.bin(BaseTier::Ultimate).get(), 262_144);
    assert_eq!(tiers.bin(BaseTier::Creative).get(), i64::MAX);

    // Induction matrix
    assert_eq!(
        tiers.induction_cell(BaseTier::Basic).unwrap().get(),
        8_000_000_000
    );
    assert_eq!(
        tiers.induction_cell(BaseTier::Ultimate).unwrap().get(),
        4_000_000_000_000
    );
    assert!(tiers.induction_cell(BaseTier::Creative).is_none());
    assert_eq!(
        tiers.induction_provider(BaseTier::Basic).unwrap().get(),
        256_000
    );
    assert_eq!(
        tiers.induction_provider(BaseTier::Ultimate).unwrap().get(),
        131_072_000
    );

    // Transmitters
    assert_eq!(
        tiers.cable(BaseTier::Basic).unwrap().dotted_path(),
        "transmitters.energy.basicCapacity"
    );
    assert_eq!(tiers.cable(BaseTier::Basic).unwrap().get(), 8_000);
    assert_eq!(tiers.cable(BaseTier::Ultimate).unwrap().get(), 8_192_000);
    assert_eq!(tiers.pipe(BaseTier::Basic).unwrap().capacity.get(), 2_000);
    assert_eq!(tiers.pipe(BaseTier::Basic).unwrap().pull_amount.get(), 250);
    assert_eq!(tiers.tube(BaseTier::Basic).unwrap().capacity.get(), 4_000);
    assert_eq!(tiers.tube(BaseTier::Basic).unwrap().pull_amount.get(), 750);
    assert_eq!(
        tiers
            .transporter(BaseTier::Ultimate)
            .unwrap()
            .pull_amount
            .get(),
        64
    );
    assert_eq!(
        tiers.transporter(BaseTier::Ultimate).unwrap().speed.get(),
        50
    );
    assert_eq!(
        tiers
            .conductor(BaseTier::Ultimate)
            .unwrap()
            .inverse_conduction
            .dotted_path(),
        "transmitters.heat.ultimateInverseConduction"
    );
    assert_eq!(
        tiers.conductor(BaseTier::Basic).unwrap().insulation.get(),
        10.0
    );
    assert_eq!(
        tiers
            .conductor(BaseTier::Ultimate)
            .unwrap()
            .insulation
            .get(),
        100_000.0
    );
}

#[test]
fn gear_and_general_defaults_and_validators_match_mekanism() {
    let gear = GearConfig::new();
    assert_eq!(gear.base_item_charge_rate.get(), 1.0);
    assert_eq!(gear.disassembler_max_energy.get(), 1_500);
    assert_eq!(gear.disassembler_attack_speed.get(), -2.4);
    assert_eq!(gear.disassembler_attack_speed.range(), (-4.0, 100.0));
    assert_eq!(gear.portable_teleporter_delay.range(), Some((0, 6_000)));
    assert_eq!(
        gear.meka_tool_energy_usage_super_fast.dotted_path(),
        "mekatool.energy_usage.super_fast"
    );
    assert_eq!(gear.meka_tool_energy_usage_super_fast.get(), 10);
    assert_eq!(
        gear.meka_suit_energy_usage_gravitational_modulation.range(),
        Some((0, i32::MAX / 4))
    );
    assert_eq!(
        gear.meka_suit_energy_usage_nutritional_injection.range(),
        Some((0, i32::MAX / 20))
    );
    assert_eq!(
        gear.meka_suit_energy_usage_potion_tick.dotted_path(),
        "mekasuit.energy_usage.energyUsagePotionTick"
    );

    let general = GeneralConfig::new();
    assert!(general.enable_alpha_warning());
    assert!(general.enable_alpha_warning_config.is_none());
    assert_eq!(general.block_deactivation_delay.get(), 60);
    assert_eq!(general.block_deactivation_delay.range(), Some((0, 1_200)));
    assert_eq!(general.dynamic_tank_fluid_per_tank.get(), 16_000_000);
    assert_eq!(
        general.dynamic_tank_fluid_per_tank.range(),
        (1, i64::MAX / (18 * 18 * 18))
    );
    assert_eq!(general.entangloporter_energy_buffer.get(), 75_000);
    assert_eq!(general.entangloporter_fluid_buffer.get(), 256_000);
    assert_eq!(general.entangloporter_chemical_buffer.get(), 8_192_000);
    assert_eq!(
        general
            .spec()
            .entry_by_path("quantum_entangloporter.energyBuffer")
            .unwrap()
            .restart,
        RestartType::World
    );
    assert_eq!(
        general.evaporation_fluid_per_tank.range(),
        (1, i64::MAX / (18 * 4))
    );
    assert_eq!(
        general.nutritional_paste_mb_per_food.range(),
        Some((1, i32::MAX / 20))
    );

    // Default oredictionificator filters: sorted under "c"
    let filters = general.valid_oredictionificator_filters.get();
    let mut c_paths = filters["c"].clone();
    c_paths.sort();
    assert_eq!(
        c_paths,
        vec![
            "dusts/",
            "ingots/",
            "nuggets/",
            "ores/",
            "raw_materials/",
            "storage_blocks/",
        ]
    );

    // Invalid namespace in cardboardModBlacklist falls back to default []
    general
        .load_toml(
            r#"
[cardboard_box]
modBlacklist = ["INVALID_UPPERCASE"]

[oredictionificator]
validItemFilters = ["c:plates/", "forge:gems/"]
"#,
        )
        .unwrap();
    assert!(general.cardboard_mod_blacklist.get().is_empty());
    let updated_filters = general.valid_oredictionificator_filters.get();
    assert_eq!(updated_filters["c"], vec!["plates/"]);
    assert_eq!(updated_filters["forge"], vec!["gems/"]);

    // Dev mode exposes alphaWarning
    let dev_general = GeneralConfig::new_dev();
    assert!(dev_general.enable_alpha_warning_config.is_some());
    dev_general.load_toml("alphaWarning = false\n").unwrap();
    assert!(!dev_general.enable_alpha_warning());
}

#[test]
fn world_config_ore_defaults_and_dependent_validators() {
    let world = WorldConfig::new();

    // Osmium upper vein defaults (from OreType.java:21)
    let osmium_upper = world
        .vein_config(OreVeinType::new(OreKind::Osmium, 0))
        .unwrap();
    assert!(osmium_upper.should_generate());
    assert_eq!(osmium_upper.per_chunk.get(), 65);
    assert_eq!(osmium_upper.max_vein_size.get(), 7);
    assert_eq!(osmium_upper.discard_chance_on_air_exposure.get(), 0.0_f32);
    assert_eq!(osmium_upper.range.shape.get(), HeightShape::Trapezoid);
    assert_eq!(osmium_upper.range.plateau.get(), 8);
    assert_eq!(
        osmium_upper.range.min_inclusive.anchor_type.get(),
        AnchorType::Absolute
    );
    assert_eq!(osmium_upper.range.min_inclusive.value.get(), 72);
    assert_eq!(
        osmium_upper.range.max_inclusive.anchor_type.get(),
        AnchorType::BelowTop
    );
    assert_eq!(osmium_upper.range.max_inclusive.value.get(), -24);

    // Salt defaults
    assert!(world.salt.should_generate.get());
    assert_eq!(world.salt.per_chunk.get(), 2);
    assert_eq!(world.salt.min_radius.get(), 2);
    assert_eq!(world.salt.max_radius.get(), 3);
    assert_eq!(world.salt.half_height.get(), 1);

    // Dependent validator checks:
    // 1. salt.maxRadius < salt.minRadius is rejected (falls back to default 3)
    // 2. plateau > 0 with UNIFORM shape is rejected (falls back to default 0 for osmium.small)
    // 3. maxInclusive.value < minInclusive.value with same anchor type is rejected
    // 4. disabling ore-level shouldGenerate disables vein.should_generate()
    let custom_world = r#"
[salt]
minRadius = 5
maxRadius = 2

[osmium]
shouldGenerate = false

[osmium.small]
shape = "UNIFORM"
plateau = 4

[tin.small.minInclusive]
type = "ABSOLUTE"
value = 50

[tin.small.maxInclusive]
type = "ABSOLUTE"
value = 10
"#;
    world.load_toml(custom_world).unwrap();
    assert_eq!(world.salt.min_radius.get(), 5);
    // 2 < 5 -> rejected -> default 3
    assert_eq!(world.salt.max_radius.get(), 3);

    assert!(!osmium_upper.should_generate());
    let osmium_small = world
        .vein_config(OreVeinType::new(OreKind::Osmium, 2))
        .unwrap();
    // plateau 4 rejected under UNIFORM -> falls back to default 0
    assert_eq!(osmium_small.range.plateau.get(), 0);

    let tin_small = world
        .vein_config(OreVeinType::new(OreKind::Tin, 0))
        .unwrap();
    assert_eq!(tin_small.range.min_inclusive.value.get(), 50);
    // 10 < 50 with both ABSOLUTE -> rejected -> falls back to default 94
    assert_eq!(tin_small.range.max_inclusive.value.get(), 94);
}

#[test]
fn invalidation_listeners_and_derived_suppliers_track_reloads_and_unloads() {
    let general = GeneralConfig::new();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = Arc::clone(&hits);
    let listener_id = general
        .radiation_chunk_check_radius
        .add_invalidation_callback(move || {
            hits_clone.fetch_add(1, Ordering::SeqCst);
        });

    let radius_ref = general.radiation_chunk_check_radius.clone();
    let max_block_range = ConfigBasedCachedIntSupplier::new(
        move || radius_ref.get() * 16,
        &[&general.radiation_chunk_check_radius],
    );

    let steam_ref = general.max_energy_per_steam.clone();
    let double_steam = ConfigBasedCachedLongSupplier::new(
        move || steam_ref.get() * 2,
        &[&general.max_energy_per_steam],
    );

    let sat_ref = general.nutritional_paste_saturation.clone();
    let scaled_sat = ConfigBasedCachedFloatSupplier::from_floats(
        move || sat_ref.get() * 2.0,
        &[&general.nutritional_paste_saturation],
    );

    let radius_ref2 = general.radiation_chunk_check_radius.clone();
    let label_supplier = ConfigBasedCachedSupplier::new(
        move || format!("r={}", radius_ref2.get()),
        &[&general.radiation_chunk_check_radius],
    );

    // Prime caches lazily
    assert_eq!(max_block_range.get(), 80);
    assert_eq!(double_steam.get(), 20);
    assert_eq!(scaled_sat.get(), 1.6_f32);
    assert_eq!(label_supplier.get(), "r=5");
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // Reload with unchanged values -> listeners must NOT fire
    general.load_toml(&general.default_toml()).unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // Reload with changed values -> listeners fire and suppliers refresh
    general
        .load_toml(
            r#"
[radiation]
chunkCheckRadius = 10

[energy_conversion]
maxEnergyPerSteam = 25

[nutritional_paste]
saturation = 1.5
"#,
        )
        .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert_eq!(max_block_range.get(), 160);
    assert_eq!(double_steam.get(), 50);
    assert_eq!(scaled_sat.get(), 3.0_f32);
    assert_eq!(label_supplier.get(), "r=10");

    // Unloading must NOT fire invalidation listeners
    general.spec().unload();
    assert!(!general.is_loaded());
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Typed listener removal matching Mekanism.java:428-431
    struct WorldTaggedListener(u32);
    impl ConfigValueInvalidationListener for WorldTaggedListener {
        fn on_invalidate(&self) {}
        fn as_any(&self) -> &dyn Any {
            self
        }
    }
    general
        .valid_oredictionificator_filters
        .add_invalidation_listener(Arc::new(WorldTaggedListener(1)));
    general
        .valid_oredictionificator_filters
        .add_invalidation_listener(Arc::new(WorldTaggedListener(2)));
    assert!(
        general
            .valid_oredictionificator_filters
            .has_invalidation_listeners()
    );
    let removed = general
        .valid_oredictionificator_filters
        .remove_invalidation_listeners_matching(|l| {
            l.as_any()
                .downcast_ref::<WorldTaggedListener>()
                .is_some_and(|w| w.0 == 1)
        });
    assert_eq!(removed, 1);
    assert!(
        general
            .radiation_chunk_check_radius
            .remove_invalidation_listener(listener_id)
    );
}

#[test]
fn byte_short_and_float_clamping_work_correctly() {
    let mut builder = ConfigSpecBuilder::new();
    let tr = mekanism_config::ConfigTranslation::new("configuration.mekanism.test", "Test", "Tip");
    let b = builder.define_byte_in_range(&tr, "byteVal", 4, -10, 10);
    let s = builder.define_short_in_range(&tr, "shortVal", 100, 0, 500);
    let f = builder.define_float_in_range(&tr, "floatVal", 1.0, f64::MIN, f64::MAX);
    let spec = builder.build();

    spec.load_toml("byteVal = -8\nshortVal = 300\nfloatVal = 1e100\n")
        .unwrap();
    assert_eq!(b.get(), -8);
    assert_eq!(s.get(), 300);
    assert_eq!(f.get(), f32::MAX);

    spec.load_toml("byteVal = 99\nshortVal = -5\nfloatVal = -1e100\n")
        .unwrap();
    assert_eq!(b.get(), 4);
    assert_eq!(s.get(), 100);
    assert_eq!(f.get(), -f32::MAX);
}

#[test]
fn translations_and_presets_match_en_us_json_keys() {
    assert_eq!(
        MekanismConfigTranslations::StartupMekaSuitToughness.translation_key(),
        "configuration.mekanism..gear.meka_suit.toughness"
    );
    assert_eq!(
        MekanismConfigTranslations::GearEnergyTablet.translation_key(),
        "configuration.mekanism.gear.energy_table"
    );
    assert_eq!(
        MekanismConfigTranslations::EnergyUsageEnrichmentChamber.translation_key(),
        "configuration.mekanism.usage.enrichment_chamber.energy"
    );
    assert_eq!(
        MekanismConfigTranslations::EnergyStorageSpsPort.tooltip(),
        "Base energy capacity of: SPS Port. Also defines max output rate."
    );
    assert_eq!(
        TranslationPreset::EnergyStorage.path("Laser Amplifier"),
        "capacity.laser_amplifier.energy"
    );
    assert_eq!(
        TranslationPreset::EnergyUsage.path("Meka-Tool"),
        "usage.meka_tool.energy"
    );

    let cube = TierTranslations::energy_cube(BaseTier::Basic);
    assert_eq!(
        cube.first.unwrap().translation_key(),
        "configuration.mekanism.tier.energy_cube.basic.storage"
    );
    assert_eq!(
        cube.second.unwrap().translation_key(),
        "configuration.mekanism.tier.energy_cube.basic.rate"
    );

    let ore = OreConfigTranslations::create("osmium");
    assert_eq!(
        ore.top_level.translation_key(),
        "configuration.mekanism.world.osmium.top_level"
    );
    assert_eq!(ore.top_level.button(), Some("Edit Osmium Settings"));

    let vein = OreVeinConfigTranslations::create("osmium", "upper");
    assert_eq!(
        vein.min_inclusive.translation_key(),
        "configuration.mekanism.world.osmium.upper.min"
    );
    assert_eq!(vein.min_inclusive.button(), Some("Edit Min Anchor"));
}

#[test]
fn client_window_position_updates_and_saves_to_disk() {
    let client = ClientConfig::new();
    let dir = std::env::temp_dir().join(format!("mekanism-config-test-{}", std::process::id()));
    let file = dir.join("client.toml");

    assert!(client.update_window_position(WindowType::SideConfig, 0, 120, 240, true));
    assert!(!client.update_window_position(WindowType::SideConfig, 0, 120, 240, true));

    client.spec().set_resolved_path(file.clone());
    client.save().unwrap();

    let saved_text = std::fs::read_to_string(&file).unwrap();
    let reloaded = ClientConfig::new();
    reloaded.load_toml(&saved_text).unwrap();
    assert_eq!(
        reloaded.last_window_position(WindowType::SideConfig, 0),
        WindowPosition {
            x: 120,
            y: 240,
            pinned: true,
        }
    );

    let _ = std::fs::remove_dir_all(&dir);
}
