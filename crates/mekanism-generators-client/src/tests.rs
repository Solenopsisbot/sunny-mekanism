// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The generators' client half, pinned against Mekanism's own numbers.
//!
//! Every expected value is read from the Java this crate ports or from the generators' carried data
//! files, never from the Rust: a screen's element places and sizes are its `addGuiElements` call
//! arguments, a fill's height is `ModelRenderer`'s formula, a turbine statistic's limit is
//! `GuiTurbineStats`' own comparison, and an alias' key is `toLanguageKey`'s rule.

use crate::alias::{ALIAS_MAPPING, ALIASES, AliasTarget, Vocabulary, by_path};
use crate::element::{
    HeatTab, STATE_TEXTURE_SIZE, StateTexture, TurbineTab, TurbineTabButton, heat_tab_sprite,
};
use crate::frames::{GENERATOR_SCREENS, TURBINE_EXTRA_WIDTH, frame_of, screen_kind};
use crate::model::{ARMS, BLADE_ROTATE, TurbineAnim, create_layer_definition};
use crate::render::bio::{self, BioGeneratorRenderState};
use crate::render::turbine::{
    BASE_SPEED, TurbineRotorRenderState, TurbineRotorSpeeds, advance_rotor, rotor_bounding_box,
    steam_bounds,
};
use crate::render::wind::{
    BLADE_OFFSET, ItemState, WindGeneratorRenderState, facing_degrees, render_bounding_box,
};
use crate::turbine::{TurbineLimits, TurbineReadout};
use mekanism_api::temperature::TemperatureUnit;
use mekanism_gui::element::Element;
use mekanism_gui::geometry::Rect;
use mekanism_screens::screen::registry::ScreenCatalog;
use mod_api::Direction;

/// A turbine with the numbers a formed, fully flowing 5 by 9 turbine has: a 3 by 7 interior, one
/// layer of dispersers, four vents and eleven coils.
struct TestTurbine;

impl TurbineReadout for TestTurbine {
    fn formed(&self) -> bool {
        true
    }
    fn production_rate(&self) -> i64 {
        22_528
    }
    fn client_flow(&self) -> i64 {
        16_384
    }
    fn client_flow_ratio(&self) -> f32 {
        1.0
    }
    fn min_flow_rate_for_spin(&self) -> f64 {
        0.25
    }
    fn steam_capacity(&self) -> i64 {
        1_048_576
    }
    fn max_flow_rate(&self) -> i64 {
        16_384
    }
    fn energy(&self) -> std::sync::Arc<dyn mekanism_api::energy::EnergyContainer> {
        empty_energy()
    }
    fn steam(&self) -> mekanism_gui::gauge::TankReadout {
        mekanism_gui::gauge::TankReadout::empty()
    }
    fn last_steam_input(&self) -> i64 {
        16_384
    }
    fn lower_volume(&self) -> i32 {
        21
    }
    fn dispersers(&self) -> i32 {
        20
    }
    fn vents(&self) -> i32 {
        4
    }
    fn coils(&self) -> i32 {
        11
    }
    fn blades(&self) -> i32 {
        22
    }
    fn max_production(&self) -> i64 {
        22_528
    }
    fn max_water_output(&self) -> i64 {
        400
    }
}

fn empty_energy() -> std::sync::Arc<dyn mekanism_api::energy::EnergyContainer> {
    energy_container(0)
}

/// A `BasicEnergyContainer` holding `stored` of 1,000
/// (`mekanism.common.capabilities.energy.BasicEnergyContainer`), which is the container the port's
/// own machines use.
fn energy_container(stored: i64) -> std::sync::Arc<dyn mekanism_api::energy::EnergyContainer> {
    use mekanism_api::energy::EnergyContainer;
    let container = mekanism_capabilities::energy::BasicEnergyContainer::create(
        1_000,
        |_| true,
        |_| true,
        None,
    )
    .expect("a non-negative capacity");
    container
        .set_energy(stored, None)
        .expect("a stored amount within the capacity");
    std::sync::Arc::new(container)
}

// ---- the panels ---------------------------------------------------------------------------

#[test]
fn every_generator_screen_declares_javas_panel() {
    // Each number is the screen's own `super(...)` call.
    for (menu, frame) in GENERATOR_SCREENS {
        let (width, height) = match menu {
            "industrial_turbine" | "turbine_stats" => (176 + TURBINE_EXTRA_WIDTH, 166),
            _ => (176, 166),
        };
        assert_eq!((frame.width, frame.height), (width, height), "{menu}");
    }
    // `GuiIndustrialTurbine`: `inventoryLabelX += 7`, `inventoryLabelY += 2`, `titleLabelY -= 1`.
    let frame = frame_of("mekanismgenerators:industrial_turbine").unwrap();
    assert_eq!(frame.inventory_label_offset, [7, 2]);
    assert_eq!(frame.title_label_offset, [0, -1]);
    assert!(frame.dynamic_slots);
    // `GuiTurbineStats`: an `EmptyTileContainer`, so no inventory and no own slots.
    let stats = frame_of("mekanismgenerators:turbine_stats").unwrap();
    assert!(stats.empty);
    assert!(!stats.dynamic_slots);
    // The five single-block generators are all `dynamicSlots = true`.
    for menu in [
        "bio_generator",
        "gas_burning_generator",
        "heat_generator",
        "solar_generator",
        "advanced_solar_generator",
        "wind_generator",
    ] {
        assert!(
            frame_of(&format!("mekanismgenerators:{menu}"))
                .unwrap()
                .dynamic_slots
        );
    }
    // A menu of another mod's is not ours.
    assert!(frame_of("mekanism:enrichment_chamber").is_none());
}

#[test]
fn the_catalog_registers_the_eight_menus_gui_solar_generator_serves_two() {
    let mut catalog = ScreenCatalog::new();
    crate::frames::register(&mut catalog);
    assert_eq!(catalog.kinds().len(), 8);
    assert!(screen_kind("mekanismgenerators:advanced_solar_generator").is_some());
    // Both solar menus show the same panel, because one class serves them.
    let solar = screen_kind("mekanismgenerators:solar_generator").unwrap();
    let advanced = screen_kind("mekanismgenerators:advanced_solar_generator").unwrap();
    assert_eq!(solar.blueprint, advanced.blueprint);
}

// ---- the keys and ids package F1a owns ----------------------------------------------------

/// `lang`'s constants are F1a's `GeneratorsLang` entries, not a second copy of the strings, and the
/// four fluid models are its registry table's ids.
#[test]
fn the_lang_keys_and_fluid_ids_are_package_f1as() {
    use mekanism_generators::lang::GeneratorsLang;
    // Two keys of each group, checked against the enum's own words rather than this crate's.
    assert_eq!(
        crate::lang::PRODUCING_AMOUNT,
        "gui.mekanismgenerators.producing.amount"
    );
    assert_eq!(
        crate::lang::SKY_BLOCKED,
        "wind_generator.mekanismgenerators.sky_blocked"
    );
    assert_eq!(
        crate::lang::TURBINE_STEAM_INPUT_RATE,
        "turbine.mekanismgenerators.steam_input"
    );
    assert_eq!(
        crate::lang::TURBINE_FLOW_RATIO_REQUIRED,
        "turbine.mekanismgenerators.flow_ratio_required"
    );
    // Every constant names an entry of the enum's table (the enum's keys are all of them).
    for key in [
        crate::lang::STORED_BIO_FUEL,
        crate::lang::GAS_BURN_RATE,
        crate::lang::POWER,
        crate::lang::NO_WIND,
        crate::lang::TURBINE_FLOW_RATE,
        crate::lang::TURBINE_CAPACITY,
        crate::lang::TURBINE_PRODUCTION_AMOUNT,
        crate::lang::TURBINE_STATS,
        crate::lang::IS_LIMITING,
        crate::lang::TURBINE_TANK_VOLUME,
        crate::lang::TURBINE_STEAM_FLOW,
        crate::lang::TURBINE_DISPERSERS,
        crate::lang::TURBINE_VENTS,
        crate::lang::TURBINE_PRODUCTION,
        crate::lang::TURBINE_BLADES,
        crate::lang::TURBINE_COILS,
        crate::lang::TURBINE_MAX_PRODUCTION,
        crate::lang::TURBINE_MAX_WATER_OUTPUT,
        crate::lang::TURBINE_MAX_FLOW,
    ] {
        assert!(
            GeneratorsLang::ALL.iter().any(|entry| entry.key() == key),
            "{key} is a GeneratorsLang entry"
        );
    }

    // `GeneratorsFluids.FLUIDS`, in its declaration order: BIOETHANOL, DEUTERIUM, FUSION_FUEL,
    // TRITIUM (`GeneratorsFluids.java:21-25`). Registration order is content identity, so the
    // table's order is the test's.
    assert_eq!(
        crate::registration::fluid_models(),
        [
            "mekanismgenerators:bioethanol",
            "mekanismgenerators:deuterium",
            "mekanismgenerators:fusion_fuel",
            "mekanismgenerators:tritium",
        ]
    );
}

// ---- the elements -------------------------------------------------------------------------

#[test]
fn the_state_texture_shows_one_of_its_two_icons() {
    // `super(stateHolder, gui, x, y, 16, 16)` and `relativeX + 2`, `width - 4`.
    let on = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let read = std::sync::Arc::clone(&on);
    let texture = StateTexture::new(
        18,
        35,
        std::sync::Arc::new(move || read.load(std::sync::atomic::Ordering::Relaxed)),
        "mekanismgenerators:state/sees_sun",
        "mekanismgenerators:state/no_sun",
    );
    assert_eq!(
        texture.rect(),
        Rect::new(18, 35, STATE_TEXTURE_SIZE, STATE_TEXTURE_SIZE)
    );
    assert_eq!(
        texture.current_sprite(),
        "mekanismgenerators:state/sees_sun"
    );
    on.store(false, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(texture.current_sprite(), "mekanismgenerators:state/no_sun");
    // It takes no clicks.
    assert!(!texture.state().active);
}

#[test]
fn the_heat_tab_follows_its_unit() {
    // `super(Mekanism.rl("tab/heat_info_k"), gui, -26, 109, 26, 26)`.
    let unit = std::sync::Arc::new(std::sync::Mutex::new(TemperatureUnit::Kelvin));
    let read = std::sync::Arc::clone(&unit);
    let tab = HeatTab::new(
        std::sync::Arc::new(|| mekanism_gui::geometry::Tooltip::new(Vec::new())),
        std::sync::Arc::new(move || *read.lock().unwrap()),
        |_next| {},
    );
    assert_eq!(tab.rect(), Rect::new(-26, 109, 26, 26));
    assert_eq!(tab.current_sprite(), "mekanism:tab/heat_info_k");
    *unit.lock().unwrap() = TemperatureUnit::Fahrenheit;
    assert_eq!(
        tab.current_sprite(),
        heat_tab_sprite(TemperatureUnit::Fahrenheit)
    );
    assert_eq!(tab.current_sprite(), "mekanism:tab/heat_info_f");
    // Celsius and the other units take their own suffix.
    assert_eq!(
        heat_tab_sprite(TemperatureUnit::Celsius),
        "mekanism:tab/heat_info_c"
    );
    assert_eq!(
        heat_tab_sprite(TemperatureUnit::Rankine),
        "mekanism:tab/heat_info_r"
    );
    assert_eq!(
        heat_tab_sprite(TemperatureUnit::Ambient),
        "mekanism:tab/heat_info_stp"
    );
}

#[test]
fn a_turbine_tab_sits_on_the_panels_left_edge() {
    // `GuiTabElementType`: `super(type.getResource(), gui, tile, -26, type.getYPos(), 26, 18, true)`
    // with `TabType`'s default y of 6, and an 18-pixel icon inside the 26-wide strip.
    let tab = TurbineTabButton::new(TurbineTab::Stats);
    assert_eq!(tab.rect(), Rect::new(-26, 6, 26, 18));
    assert_eq!(tab.inset().border(), 4);
    assert_eq!(tab.button_x(), -26 + 4 + 1);
    assert_eq!(tab.button_y(), 6 + 4);
    assert_eq!(tab.tab().sprite(), "mekanism:button/stats");
    // `TurbineTab.MAIN` is the chemical transmission's icon and `MekanismLang.MAIN_TAB`.
    assert_eq!(TurbineTab::Main.sprite(), "mekanism:transmission/chemicals");
    assert_eq!(TurbineTab::Main.tooltip_key(), "tab.mekanism.main");
    assert_eq!(
        TurbineTab::Stats.tooltip_key(),
        "turbine.mekanismgenerators.stats"
    );
}

// ---- the bio generator's box --------------------------------------------------------------

#[test]
fn the_bio_generators_box_turns_with_the_block() {
    // `RenderBioGenerator.extractRenderState`'s four arms.
    assert_eq!(bio::bounds(Direction::North), [0.188, 0.499, 0.821, 0.875]);
    assert_eq!(bio::bounds(Direction::South), [0.188, 0.125, 0.821, 0.499]);
    assert_eq!(bio::bounds(Direction::West), [0.499, 0.187, 0.875, 0.821]);
    assert_eq!(bio::bounds(Direction::East), [0.125, 0.499, 0.186, 0.821]);
}

#[test]
fn the_bio_generators_contents_rise_a_stage_at_a_time() {
    // `getFluidStagePercent`: `ModelRenderer.getStage(gaseous, 40, scale) / 40`, a gas at stage 39.
    assert_eq!(bio::fluid_stage_percent(0.0, false), 0.0);
    assert_eq!(bio::fluid_stage_percent(1.0, false), 39.0 / 40.0);
    // Half full is stage 19 (`(0.5 * 39) as int`).
    assert_eq!(bio::fluid_stage_percent(0.5, false), 19.0 / 40.0);
    // A gas is drawn full whatever the amount.
    assert_eq!(bio::fluid_stage_percent(0.0, true), 39.0 / 40.0);
    // `maxY = 0.4385 + 0.4375 * stagePercent`.
    let state = BioGeneratorRenderState::extract(1.0, false, 0xFFFF_FFFF, 0, 0, Direction::North);
    // `MODEL_MIN_Y_PAD + MODEL_Y_STAGE_FRACTION * (39F / 40F)`, in Java's floats.
    assert_eq!(state.max_y, 0.4385f32 + 0.4375f32 * (39.0f32 / 40.0f32));
    // The box spans the tank horizontally, from 0.4385 up to `maxY`, and draws the top and the
    // side facing the block.
    let bounds = state.box_bounds();
    assert_eq!(
        [bounds[0], bounds[1], bounds[2], bounds[3], bounds[5]],
        [0.188, 0.4385, 0.499, 0.821, 0.875]
    );
    assert_eq!(
        state.faces,
        crate::render::faces::UP | crate::render::faces::SOUTH
    );
}

// ---- the wind generator -------------------------------------------------------------------

#[test]
fn the_wind_generators_blades_turn_with_the_facing_and_the_angle() {
    // `MekanismRenderer.rotate(poseStack, direction, 0, 180, 90, 270)`.
    assert_eq!(facing_degrees(Direction::North), 0.0);
    assert_eq!(facing_degrees(Direction::South), 180.0);
    assert_eq!(facing_degrees(Direction::West), 90.0);
    assert_eq!(facing_degrees(Direction::East), 270.0);
    assert_eq!(BLADE_OFFSET, [0.5, 4.5, 0.5]);
    // `if (getActive() && partialTick > 0) rotation += heightSpeedRatio * partialTick`.
    let turning = WindGeneratorRenderState::extract(350.0, 10.0, true, 0.5, Direction::North, 0);
    assert_eq!(turning.rotation, 355.0);
    assert_eq!(turning.blade_degrees(), 355.0);
    let idle = WindGeneratorRenderState::extract(350.0, 10.0, false, 0.5, Direction::North, 0);
    assert_eq!(idle.rotation, 350.0);
    // The wrap is a remainder, so a full turn comes back to zero.
    let wrapped = WindGeneratorRenderState::extract(355.0, 10.0, true, 1.0, Direction::North, 0);
    assert_eq!(wrapped.rotation, 5.0);
}

#[test]
fn the_wind_generators_box_reaches_two_blocks_sideways_and_four_up() {
    // `AABB.encapsulatingFullBlocks(pos.offset(-2, 2, 0), pos.offset(2, 6, 0)).deflate(0.4)` moved
    // by `0.375` of a block along the facing, relative to the block at (10, 64, -3).
    let north = render_bounding_box([10, 64, -3], Direction::North);
    assert_eq!(north, [-1.6, 2.4, 0.025, 2.6, 6.6, 0.225]);
    // An east-facing generator reaches two blocks along z instead, and moves 0.375 the other way.
    let east = render_bounding_box([10, 64, -3], Direction::East);
    assert_eq!(east, [0.775, 2.4, -1.6, 0.975, 6.6, 2.6]);
}

#[test]
fn the_wind_generator_items_angle_steps_once_a_tick() {
    // `RenderWindGeneratorItem.extractArgument`: `angle = (angle + 16) % 360` when the game time
    // changed, then `+ 16 * partialTick` while the client ticks normally.
    let (state, angle, last) = ItemState::extract(0, 100, 101, true, 0.5);
    assert_eq!(angle, 16);
    assert_eq!(last, 101);
    assert_eq!(state.rotation, 24.0);
    // The same tick does not step it twice.
    let (same, angle, _) = ItemState::extract(16, 101, 101, true, 0.0);
    assert_eq!(angle, 16);
    assert_eq!(same.rotation, 16.0);
    // A client that is not ticking normally keeps the angle it had, and adds no partial tick.
    let (stalled, _, _) = ItemState::extract(16, 101, 105, false, 0.75);
    assert_eq!(stalled.rotation, 16.0);
    // The wrap is a remainder.
    let (wrapped, angle, _) = ItemState::extract(352, 5, 6, true, 0.0);
    assert_eq!(angle, 8);
    assert_eq!(wrapped.blade_degrees(), 8.0);
}

// ---- the turbine ---------------------------------------------------------------------------

#[test]
fn a_rotors_blades_share_one_flow_ratio_by_index() {
    // `rotor.rotationLower += clientFlowRatio * 512 / (baseIndex + 1)` and the upper one by
    // `baseIndex + 2`, both `% 360`.
    assert_eq!(BASE_SPEED, 512.0);
    let advanced = advance_rotor(
        TurbineRotorSpeeds {
            lower: 0.0,
            upper: 0.0,
        },
        0,
        1.0,
    );
    // 512 wraps at a turn: 512 % 360.
    assert_eq!(advanced.lower, 152.0);
    assert_eq!(advanced.upper, 256.0);
    // The second rotor turns half as fast as the first.
    let second = advance_rotor(
        TurbineRotorSpeeds {
            lower: 0.0,
            upper: 0.0,
        },
        1,
        1.0,
    );
    assert_eq!(second.lower, 512.0 / 3.0);
    assert_eq!(second.upper, 512.0 / 4.0);
    // Half the flow turns them half as fast, and a full turn wraps.
    let half = advance_rotor(
        TurbineRotorSpeeds {
            lower: 0.0,
            upper: 0.0,
        },
        0,
        0.5,
    );
    assert_eq!(half.lower, 256.0);
    let wrapped = advance_rotor(
        TurbineRotorSpeeds {
            lower: 300.0,
            upper: 200.0,
        },
        0,
        1.0,
    );
    assert_eq!(wrapped.lower, 92.0);
    // The upper blade takes half the speed (baseIndex + 2 = 2), so 200 + 256 passes a turn.
    assert_eq!(wrapped.upper, 96.0);
}

#[test]
fn a_rotor_houses_one_or_two_blades() {
    // `baseIndex = getPosition() * 2`, the lower blade there and the upper one at `+ 1`.
    let state = TurbineRotorRenderState::extract(
        1,
        TurbineRotorSpeeds {
            lower: 90.0,
            upper: 45.0,
        },
        2,
    );
    assert_eq!(state.housed_blades, 2);
    assert_eq!(state.lower.index, 2);
    assert_eq!(state.lower.rotation, 90.0);
    assert_eq!(state.upper.index, 3);
    assert_eq!(state.upper.rotation, 45.0);
    // A rotor with no blades has no state at all (`extractRenderState`'s sanity check).
    let empty = TurbineRotorRenderState::extract(1, TurbineRotorSpeeds::default(), 0);
    assert_eq!(empty, TurbineRotorRenderState::default());
    // `getRenderBoundingBox`: the blade radius, or the block plus a block of margin.
    assert_eq!(rotor_bounding_box(3, 2), [-3.0, 0.0, -3.0, 4.0, 1.0, 4.0]);
    assert_eq!(rotor_bounding_box(-1, 0), [-1.0, -1.0, -1.0, 2.0, 2.0, 2.0]);
}

/// A 3 by 7 interior holding `volume` blocks below the rotational complex.
fn interior(volume: i32) -> crate::render::turbine::TurbineInterior {
    crate::render::turbine::TurbineInterior {
        lower_volume: volume,
        length: 3,
        width: 7,
    }
}

/// White, non-emissive steam at `scale`.
fn steam(scale: f32, gaseous: bool) -> crate::render::turbine::SteamContents {
    crate::render::turbine::SteamContents {
        scale,
        gaseous,
        tint: 0xFFFF_FFFF,
        light: 0,
        block_light: 0,
    }
}

#[test]
fn the_turbines_steam_reaches_its_stage_height() {
    // `ModelRenderer.getMaxY(height, prevSteamScale, gaseous)` over the interior's height, and the
    // box `renderObject` draws: 0.01 in, `length - 0.02` by `width - 0.02`.
    let full = crate::render::turbine::TurbineSteamState::extract(interior(21), steam(1.0, false));
    // height = 21 / 45 = 0, so a turbine whose volume does not fill its interior draws nothing.
    assert_eq!(full.max_y, 0.02);
    // A 3 by 7 interior holds 45 blocks, so a volume of 45 is one block of cavity.
    let tall = crate::render::turbine::TurbineSteamState::extract(interior(45), steam(1.0, false));
    // height 1: 1000 stages, full is stage 1000, so `1 * (1000/1000) - 0.02`.
    assert_eq!(tall.max_y, 1.0f32 - 0.02f32);
    assert_eq!(
        steam_bounds(3, 7, tall.max_y),
        [0.01, 0.01, 0.01, 2.98, tall.max_y, 6.98]
    );
    // A gas fills the cavity.
    let gaseous =
        crate::render::turbine::TurbineSteamState::extract(interior(45), steam(0.0, true));
    assert_eq!(gaseous.max_y, 0.98);
}

#[test]
fn the_stats_screens_limiting_flags_are_javas_comparisons() {
    // `GuiTurbineStats.drawForegroundText`, with the turbine of `TestTurbine` and Mekanism's
    // defaults: 21 * 20 * 1280 = 537,600 steam a tick from the dispersers and 4 * 32,000 = 128,000
    // from the vents, so the vents limit. 11 coils support 44 blades against the 22 the rotor
    // houses, so the blades limit and the coils do not.
    let limits = TurbineLimits::mekanism_defaults();
    let read = TestTurbine;
    let dispersers_flow = TurbineLimits::disperser_flow(&read, &limits);
    let vent_flow = TurbineLimits::vent_flow(&read, &limits);
    assert_eq!(dispersers_flow, 537_600.0);
    assert_eq!(vent_flow, 128_000.0);
    assert!(dispersers_flow > vent_flow, "the vents limit");
    let supported = read.coils() * limits.blades_per_coil;
    assert_eq!(supported, 44);
    // `blades < TurbineValidator.MAX_BLADES && coils * bladesPerCoil > blades`.
    assert!(read.blades() < limits.max_blades && supported > read.blades());
    // `coils * bladesPerCoil < blades`.
    assert!(!(supported < read.blades()));
    // `TurbineValidator.MAX_BLADES` is 28, and the blade count is compared against it.
    assert_eq!(TurbineLimits::MAX_BLADES, 28);
    // The rate bar's ceiling is the smaller of the two: `Math.min(disperserFlow, ventFlow)`.
    assert_eq!(TurbineLimits::max_steam_flow(&read, &limits), 128_000.0);
}

// ---- the blade model ----------------------------------------------------------------------

#[test]
fn the_turbine_blade_model_turns_and_scales_by_its_index() {
    // `ModelTurbine.createLayerDefinition` builds a mesh, so it must bake.
    let layer = create_layer_definition();
    let mut root = layer.bake_root();
    for arm in ["north", "east", "south", "west"] {
        let part = root.get_child(arm).expect("the arm");
        assert!(part.get_child("extension").is_some(), "{arm}");
        assert!(part.get_child("blade").is_some(), "{arm}");
    }
    // The arms sit at y 20, turned by `bladeRotate` (0.418879F) about z for north/south and x for
    // east/west.
    let north = root.get_child("north").unwrap();
    assert_eq!((north.x, north.y, north.z), (0.0, 20.0, 0.0));
    assert_eq!(north.z_rot, BLADE_ROTATE);
    let east = root.get_child("east").unwrap();
    assert_eq!(east.x_rot, -BLADE_ROTATE);
    assert_eq!(east.z_rot, 0.0);
    // `setupAnim`: the root turns 5 degrees per index, and the blades move and scale by index * 0.5
    // and its sixteenth.
    let anim = TurbineAnim::of(2);
    assert_eq!(anim.root_y_degrees, 10.0);
    assert_eq!(anim.translate[0], [4.0, 0.0, 0.0]); // west: -(-2) * 2
    assert_eq!(anim.translate[1], [-4.0, 0.0, 0.0]); // east
    assert_eq!(anim.translate[2], [0.0, 0.0, 4.0]); // north
    assert_eq!(anim.translate[3], [0.0, 0.0, -4.0]); // south
    assert_eq!(anim.scale[0], [1.0, 0.0, 1.0 / 16.0]); // west: (scale, 0, scale/16)
    assert_eq!(anim.scale[2], [1.0 / 16.0, 0.0, 1.0]); // north: (scale/16, 0, scale)
    // Applied to the baked model, the root turns and the west blade moves 4 texels out.
    let west_before = root
        .get_child("west")
        .unwrap()
        .get_child("blade")
        .unwrap()
        .x;
    anim.apply(&mut root);
    assert_eq!(root.y_rot, 10.0f32.to_radians());
    let west_blade = root.get_child("west").unwrap().get_child("blade").unwrap();
    assert_eq!(west_blade.x, west_before + 4.0);
    assert_eq!(west_blade.x_scale, 2.0);
    // ARMS is west, east, north, south, in Java's `setupAnim` order.
    assert_eq!(ARMS.map(|arm| arm.name), ["west", "east", "north", "south"]);
}

// ---- the aliases --------------------------------------------------------------------------

#[test]
fn every_alias_keeps_mekanisms_key_and_word() {
    assert_eq!(ALIASES.len(), 6);
    let mut paths: Vec<_> = ALIASES.iter().map(|alias| alias.path).collect();
    paths.sort_unstable();
    paths.dedup();
    assert_eq!(paths.len(), ALIASES.len());
    let fuel = by_path("fusion_fuel").unwrap();
    assert_eq!(fuel.key(), "alias.mekanismgenerators.fusion_fuel");
    assert_eq!(fuel.alias, "Fusion Fuel");
    assert_eq!(
        by_path("gbg.ethene").unwrap().key(),
        "alias.mekanismgenerators.gbg.ethene"
    );
    assert_eq!(
        by_path("multiblock.turbine").unwrap().alias,
        "Turbine Multiblock Component"
    );
    assert!(by_path("mirror").is_none());
}

#[test]
fn the_alias_mapping_names_the_generators_content() {
    // `GeneratorsAliasMapping`: the fusion chemical, the two multiblock tags, the hohlraum, the
    // turbine tag, the gas-burning generator's two names and the modules.
    assert_eq!(ALIAS_MAPPING.len(), 8);
    let targets: Vec<_> = ALIAS_MAPPING.iter().map(|row| row.target).collect();
    assert!(targets.contains(&AliasTarget::Chemical("mekanismgenerators:fusion_fuel")));
    assert!(targets.contains(&AliasTarget::ItemTag(
        "mekanismgenerators:structures/turbine"
    )));
    assert!(targets.contains(&AliasTarget::Id("mekanismgenerators:gas_burning_generator")));
    // The gas-burning generator answers to both "Ethene" and "Ethylene" (`GBG_ETHENE` first).
    let gbg = ALIAS_MAPPING
        .iter()
        .find(|row| row.target == AliasTarget::Id("mekanismgenerators:gas_burning_generator"))
        .unwrap();
    assert_eq!(gbg.aliases, &["gbg.ethene", "gbg.ethylene"]);
    // The advanced solar generator is an evaporation component, which is the main mod's alias.
    let solar = ALIAS_MAPPING
        .iter()
        .find(|row| row.target == AliasTarget::Id("mekanismgenerators:advanced_solar_generator"))
        .unwrap();
    assert_eq!(solar.vocabulary, Vocabulary::Main);
    assert_eq!(
        solar.vocabulary.key(solar.aliases[0]),
        "alias.mekanism.multiblock.evaporation"
    );
}

// ---- the registration plan ----------------------------------------------------------------

#[test]
fn the_plan_names_every_generator_renderer_and_screen() {
    use crate::registration::{
        BLOCK_ENTITY_RENDERERS, BOUNDING_BOXES, LAYER_DEFINITIONS, OFF_SCREEN, SCREENS,
        SPECIAL_MODEL_RENDERERS, STANDALONE_MODELS,
    };
    // Eight screens, four renderer rows (one serving three turbine blocks), one layer, one model and
    // one special renderer.
    assert_eq!(SCREENS.len(), 8);
    assert_eq!(BLOCK_ENTITY_RENDERERS.len(), 4);
    let turbine = BLOCK_ENTITY_RENDERERS
        .iter()
        .find(|row| row.renderer == "RenderIndustrialTurbine")
        .unwrap();
    assert_eq!(
        turbine.blocks,
        &[
            "mekanismgenerators:turbine_casing",
            "mekanismgenerators:turbine_valve",
            "mekanismgenerators:turbine_vent"
        ]
    );
    assert_eq!(LAYER_DEFINITIONS, ["mekanismgenerators:turbine#main"]);
    assert_eq!(
        STANDALONE_MODELS,
        ["mekanismgenerators:block/wind_generator_blades"]
    );
    assert_eq!(
        SPECIAL_MODEL_RENDERERS[0].0,
        "mekanismgenerators:wind_generator_model"
    );
    // The wind generator and the rotor draw past their block and off screen.
    assert_eq!(BOUNDING_BOXES, OFF_SCREEN);
    // A block with no renderer of its own is not in the plan.
    assert!(crate::registration::renderer_of("mekanismgenerators:solar_generator").is_none());
    assert_eq!(
        crate::registration::renderer_of("mekanismgenerators:bio_generator")
            .unwrap()
            .renderer,
        "RenderBioGenerator"
    );
}

#[test]
fn wind_generator_item_blade_pose_matrix_translates_and_rotates_about_z() {
    use crate::render::wind::{BLADE_OFFSET, ItemState, item_blade_pose_matrix};

    // Zero degrees: pure translation to BLADE_OFFSET (0.5, 4.5, 0.5).
    let m0 = item_blade_pose_matrix(&ItemState { rotation: 0.0 });
    assert!((m0[0] - 1.0).abs() < 1e-6);
    assert!(m0[1].abs() < 1e-6);
    assert!((m0[3] - BLADE_OFFSET[0]).abs() < 1e-6);
    assert!(m0[4].abs() < 1e-6);
    assert!((m0[5] - 1.0).abs() < 1e-6);
    assert!((m0[7] - BLADE_OFFSET[1]).abs() < 1e-6);
    assert!((m0[10] - 1.0).abs() < 1e-6);
    assert!((m0[11] - BLADE_OFFSET[2]).abs() < 1e-6);

    // 90 degrees about +Z maps (1, 0, 0) -> (0, 1, 0) + BLADE_OFFSET = (0.5, 5.5, 0.5).
    let m90 = item_blade_pose_matrix(&ItemState { rotation: 90.0 });
    let x = m90[0] * 1.0 + m90[3];
    let y = m90[4] * 1.0 + m90[7];
    let z = m90[8] * 1.0 + m90[11];
    assert!((x - 0.5).abs() < 1e-6);
    assert!((y - 5.5).abs() < 1e-6);
    assert!((z - 0.5).abs() < 1e-6);
}
