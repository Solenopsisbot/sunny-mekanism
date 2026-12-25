// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Unit tests for the attribute, state and shape rules.
//!
//! Expected values come from Mekanism's own code and data: the placement maths of
//! `AttributeStateFacing.getStateForPlacement`, the energy table of `AttributeEnergy`, the shape
//! index of `BlockEnergyCube.getIndex`, and the property names its block types declare.

use crate::attribute::constants;
use crate::attribute::features::{AttributeMobSpawn, MobSpawnRule, transmission};
use crate::attribute::state::{
    AttributeState, AttributeStateFacing, FacePlacementType, StateValues, rotate_direction,
};
use crate::attribute::types::{AttributeCustomShape, AttributeEnergy, AttributeStateActive};
use crate::attribute::{AttributeSet, state as state_module};
use crate::block::ore::description_key;
use crate::shapes;
use crate::states::{self, FluidLog, FluidLogType, TransmitterSize, TransmitterType};
use mekanism_api::RelativeSide;
use mod_api::{Direction, PlacementContext, StructureMirror, StructureRotation};
use std::sync::Arc;

fn energy(usage: i64, ticks: i64) -> AttributeEnergy {
    AttributeEnergy::new(Arc::new(move || usage), Arc::new(move || ticks))
}

#[test]
fn energy_storage_is_four_ticks_or_one_operation() {
    // AttributeEnergy.getStorage: usage * max(ticks, 4) * multiplier.
    assert_eq!(energy(50, 10).storage(), 500);
    assert_eq!(energy(50, 2).storage(), 200);
    assert_eq!(energy(50, 10).usage(), 50);
    assert_eq!(energy(50, 10).base_ticks_required(), 10);
    assert_eq!(energy(50, 10).multiplier(), 10);
}

#[test]
fn factory_energy_scales_by_processes() {
    // AttributeEnergy.scaleForFactory: baseMultiplier * processes.
    let factory = energy(50, 10).scale_for_factory(3);
    assert_eq!(factory.storage(), 1500);
    assert_eq!(factory.multiplier(), 30);
}

#[test]
fn facing_placement_uses_the_players_quadrant() {
    let facing = AttributeStateFacing::horizontal_facing();
    let place = |yaw: f32, pitch: f32| {
        let mut context =
            PlacementContext::new(mod_api::BlockPos::new(0, 64, 0), Direction::Up, None);
        context.source = mod_api::PlacementSource::Player {
            yaw,
            pitch,
            rotation: None,
            sneaking: false,
        };
        facing.placement_value(&context).map(str::to_owned)
    };
    // Mth.floor(yaw * 4 / 360 + 0.5) & 3: 0 north, 1 east, 2 south, 3 west.
    assert_eq!(place(0.0, 0.0).as_deref(), Some("north"));
    assert_eq!(place(90.0, 0.0).as_deref(), Some("east"));
    assert_eq!(place(180.0, 0.0).as_deref(), Some("south"));
    assert_eq!(place(-90.0, 0.0).as_deref(), Some("west"));
}

#[test]
fn six_way_facing_takes_up_and_down_from_pitch() {
    let facing = AttributeStateFacing::six_way_facing();
    let place = |yaw: f32, pitch: f32| {
        let mut context =
            PlacementContext::new(mod_api::BlockPos::new(0, 64, 0), Direction::Up, None);
        context.source = mod_api::PlacementSource::Player {
            yaw,
            pitch,
            rotation: None,
            sneaking: false,
        };
        facing.placement_value(&context).map(str::to_owned)
    };
    // getStateForPlacement: pitch >= 65 is up, <= -65 is down.
    assert_eq!(place(0.0, 65.0).as_deref(), Some("up"));
    assert_eq!(place(0.0, -65.0).as_deref(), Some("down"));
    assert_eq!(place(0.0, 64.0).as_deref(), Some("north"));
}

#[test]
fn selected_face_facing_uses_a_supported_face() {
    let facing =
        AttributeStateFacing::six_way_facing().with_placement(FacePlacementType::SelectedFace);
    let context = PlacementContext::new(mod_api::BlockPos::new(0, 64, 0), Direction::East, None);
    assert_eq!(facing.placement_value(&context), Some("east"));
    let horizontal =
        AttributeStateFacing::horizontal_facing().with_placement(FacePlacementType::SelectedFace);
    // A horizontal facing property does not support `down`, so the default state stands.
    let context = PlacementContext::new(mod_api::BlockPos::new(0, 64, 0), Direction::Down, None);
    assert_eq!(horizontal.placement_value(&context), None);
}

#[test]
fn rotation_turns_horizontal_directions_clockwise() {
    assert_eq!(
        rotate_direction(StructureRotation::Clockwise90, Direction::North),
        Direction::East
    );
    assert_eq!(
        rotate_direction(StructureRotation::Clockwise90, Direction::East),
        Direction::South
    );
    assert_eq!(
        rotate_direction(StructureRotation::Counterclockwise90, Direction::North),
        Direction::West
    );
    assert_eq!(
        rotate_direction(StructureRotation::Clockwise180, Direction::Up),
        Direction::Down
    );
    assert_eq!(
        rotate_direction(StructureRotation::None, Direction::West),
        Direction::West
    );
}

#[test]
fn facing_state_values_rotate_and_mirror() {
    let facing = AttributeStateFacing::horizontal_facing();
    assert_eq!(
        facing.rotated_value("north", StructureRotation::Clockwise90),
        Some("east")
    );
    // Mirror.getRotation: only LeftRight turns, and only north/south.
    assert_eq!(
        facing.mirrored_value("north", StructureMirror::LeftRight),
        Some("south")
    );
    assert_eq!(
        facing.mirrored_value("east", StructureMirror::LeftRight),
        Some("east")
    );
    assert_eq!(
        facing.mirrored_value("north", StructureMirror::FrontBack),
        Some("north")
    );
    // A facing that does not rotate keeps its value.
    let fixed = AttributeStateFacing::horizontal_facing();
    let fixed = AttributeStateFacing {
        can_rotate: false,
        ..fixed
    };
    assert_eq!(
        fixed.rotated_value("north", StructureRotation::Clockwise90),
        None
    );
}

#[test]
fn active_attribute_declares_its_property_and_default() {
    let active = AttributeStateActive { ambient_light: 13 };
    let properties = active.properties();
    assert_eq!(properties.len(), 1);
    assert_eq!(properties[0].name, "active");
    assert_eq!(properties[0].values, &["false", "true"]);
    assert_eq!(properties[0].default, "false");
    // AttributeStateActive.adjustProperties applies the ambient light only while active.
    assert_eq!(active.ambient_light, 13);
    assert_eq!(constants::ACTIVE.ambient_light, 0);
    assert_eq!(constants::ACTIVE_LIGHT.ambient_light, 8);
    assert_eq!(constants::ACTIVE_MELT_LIGHT.ambient_light, 13);
    assert_eq!(constants::ACTIVE_FULL_LIGHT.ambient_light, 15);
}

#[test]
fn attribute_set_replaces_by_kind_and_keeps_iteration_order() {
    let mut set = AttributeSet::new();
    set.add(constants::ACTIVE);
    set.add(constants::COMPARATOR);
    assert!(set.has::<AttributeStateActive>());
    assert_eq!(set.len(), 2);
    // BlockType.add puts by class: a second active attribute replaces the first.
    set.add(AttributeStateActive { ambient_light: 8 });
    assert_eq!(set.len(), 2);
    assert_eq!(set.get::<AttributeStateActive>().unwrap().ambient_light, 8);
    assert!(set.remove::<AttributeStateActive>().is_some());
    assert!(!set.has::<AttributeStateActive>());
    assert_eq!(set.len(), 1);
}

#[test]
fn default_state_values_follow_the_state_container() {
    let mut set = AttributeSet::new();
    set.add(AttributeStateFacing::horizontal_facing());
    set.add(AttributeStateActive { ambient_light: 8 });
    let values = states::default_values(&set, true, Some(&FluidLog::water_and_lava()), false);
    assert_eq!(values.get("facing"), Some("north"));
    assert_eq!(values.get("active"), Some("false"));
    assert_eq!(values.get("fluid_logged"), Some("empty"));
    assert_eq!(values.get("storage"), Some("false"));
    let names: Vec<&str> =
        states::state_properties(&set, true, Some(&FluidLog::water_and_lava()), false)
            .into_iter()
            .map(|decl| decl.name)
            .collect();
    assert_eq!(names, vec!["facing", "active", "storage", "fluid_logged"]);
}

#[test]
fn placement_values_pick_the_facing_alone() {
    let mut set = AttributeSet::new();
    set.add(AttributeStateFacing::horizontal_facing());
    let context = PlacementContext::new(mod_api::BlockPos::new(0, 64, 0), Direction::Up, None);
    let values = set
        .get::<AttributeStateFacing>()
        .unwrap()
        .placement_values(&context);
    assert_eq!(values, vec![("facing", "north".to_owned())]);
}

#[test]
fn fluid_log_type_names_and_light_match_vanilla_fluids() {
    assert_eq!(FluidLogType::Empty.serialized_name(), "empty");
    assert_eq!(FluidLogType::Water.fluid_id(), "minecraft:water");
    assert_eq!(FluidLogType::Lava.fluid_id(), "minecraft:lava");
    assert_eq!(FluidLogType::Lava.light_level(), 15);
    assert_eq!(FluidLogType::Water.light_level(), 0);
    assert!(FluidLogType::Empty.is_empty());
    assert_eq!(FluidLogType::from_name("water"), Some(FluidLogType::Water));
    assert_eq!(FluidLogType::from_name("milk"), None);
    // BlockStateHelper.FLUID_LOGGED is `fluid_logged` with empty/water/lava.
    assert_eq!(states::FLUID_LOGGED_PROPERTY.name, "fluid_logged");
    assert_eq!(
        states::FLUID_LOGGED_PROPERTY.values,
        &["empty", "water", "lava"]
    );
    assert_eq!(states::FLUID_LOGGED_PROPERTY.default, "empty");
}

#[test]
fn light_adjustments_take_the_brighter_value() {
    // BlockStateHelper.applyLightLevelAdjustments: max(existing, each applied).
    assert_eq!(states::applied_light(0, [8]), 8);
    assert_eq!(states::applied_light(13, [8, 0]), 13);
    assert_eq!(states::applied_light(0, []), 0);
}

#[test]
fn transmitter_sizes_match_the_center_widths() {
    assert_eq!(
        TransmitterType::UniversalCable.size(),
        TransmitterSize::Small
    );
    assert_eq!(
        TransmitterType::MechanicalPipe.size(),
        TransmitterSize::Large
    );
    assert_eq!(TransmitterSize::Small.center_size(), 6);
    assert_eq!(TransmitterSize::Large.center_size(), 8);
    assert_eq!(TransmitterType::ALL.len(), 7);
}

#[test]
fn energy_cube_index_bits_match_get_index() {
    // BlockEnergyCube.getIndex: top | bottom<<1 | front<<2 | back<<3 | left<<4 | right<<5,
    // then the vertical bit at 6 and the horizontal bit at 7.
    assert_eq!(
        shapes::energy_cube_index_bits([true; 6], false, false),
        0b0011_1111
    );
    assert_eq!(
        shapes::energy_cube_index_bits([false, false, false, false, false, false], false, false),
        0
    );
    assert_eq!(
        shapes::energy_cube_index_bits([false; 6], true, false),
        1 << 6
    );
    assert_eq!(
        shapes::energy_cube_index_bits([false; 6], false, true),
        1 << 7
    );
    // The default shape is the all-enabled, north-facing entry.
    let default = shapes::energy_cube_default_shape();
    let table = shapes::energy_cube_shapes();
    assert_eq!(
        default.boxes().count(),
        table[0b0011_1111].as_ref().unwrap().boxes().count()
    );
}

#[test]
fn energy_cube_shape_table_fills_the_three_rotations_mekanism_builds() {
    // BlockEnergyCube's rotated loop runs 0..3: plain, vertical and horizontal. Only those 192
    // slots are built; both rotation bits at once are never a facing, so they stay empty.
    let table = shapes::energy_cube_shapes();
    assert_eq!(table.len(), 256);
    let present = table.iter().filter(|slot| slot.is_some()).count();
    assert_eq!(present, 192);
    for (index, slot) in table.iter().enumerate() {
        let both = index & 0b1100_0000 == 0b1100_0000;
        assert_eq!(slot.is_none(), both, "slot {index}");
    }
    let all = table[shapes::energy_cube_index_bits([true; 6], false, false)]
        .as_ref()
        .expect("a built slot");
    let none = table[shapes::energy_cube_index_bits([false; 6], false, false)]
        .as_ref()
        .expect("a built slot");
    // Every face enabled is the frame plus all six panels: more boxes than the frame alone.
    assert!(all.boxes().count() > none.boxes().count());
    // Enabling the front port adds its connector and port.
    let front_only = table
        [shapes::energy_cube_index_bits([false, false, true, false, false, false], false, false)]
    .as_ref()
    .expect("a built slot");
    assert!(front_only.boxes().count() > none.boxes().count());
}

#[test]
fn energy_cube_index_reads_the_facing_and_enabled_sides() {
    // Facing north with every side enabled: top, bottom, front, back, left, right.
    let index = shapes::energy_cube_index(Some(Direction::North), |_| true);
    assert_eq!(
        index,
        shapes::energy_cube_index_bits([true; 6], false, false)
    );
    // Facing east rotates vertically.
    let index = shapes::energy_cube_index(Some(Direction::East), |_| true);
    assert_eq!(
        index,
        shapes::energy_cube_index_bits([true; 6], true, false)
    );
    // Up rotates horizontally.
    let index = shapes::energy_cube_index(Some(Direction::Up), |_| true);
    assert_eq!(
        index,
        shapes::energy_cube_index_bits([true; 6], false, true)
    );
    // No facing means nothing enabled, as upstream's null-facing branch.
    let index = shapes::energy_cube_index(None, |_| true);
    assert_eq!(index, 0);
    // Each side is asked by its relative side.
    let index = shapes::energy_cube_index(Some(Direction::North), |side| side == RelativeSide::Top);
    assert_eq!(index, 1);
}

#[test]
fn shape_volume_and_cover_are_exact() {
    use crate::shapes::shape_16;
    let full = shape_16(&[[0.0, 0.0, 0.0, 16.0, 16.0, 16.0]]);
    let half = shape_16(&[[0.0, 0.0, 0.0, 8.0, 16.0, 16.0]]);
    let fence = shape_16(&[[6.0, 0.0, 6.0, 10.0, 16.0, 10.0]]);
    assert!(shapes::shape_covers(&full, &half));
    assert!(!shapes::shape_covers(&half, &full));
    assert!(shapes::shape_covers(&full, &fence));
    assert!(!shapes::shape_covers(&fence, &half));
    // The pair of half blocks covers the full block.
    let two_halves = shapes::or(&half, &shape_16(&[[8.0, 0.0, 0.0, 16.0, 16.0, 16.0]]));
    assert!(shapes::shape_covers(&two_halves, &full));
    let boxes: Vec<[f64; 6]> = two_halves.boxes().collect();
    assert!((shapes::union_volume(&boxes) - 1.0).abs() < 1.0e-9);
}

#[test]
fn industrial_alarm_footprint_rotates_to_each_face() {
    // BlockIndustrialAlarm.MIN_SHAPES: box(5, 11, 5, 11, 16, 11) rotated from down.
    let shapes = shapes::industrial_alarm_min_shapes();
    let down: Vec<[f64; 6]> = shapes.get(Direction::Down).boxes().collect();
    assert_eq!(
        down,
        vec![[
            5.0 / 16.0,
            11.0 / 16.0,
            5.0 / 16.0,
            11.0 / 16.0,
            1.0,
            11.0 / 16.0
        ]]
    );
    let up: Vec<[f64; 6]> = shapes.get(Direction::Up).boxes().collect();
    assert_eq!(up[0][4], 5.0 / 16.0);
}

#[test]
fn chargepad_base_is_one_pixel_tall() {
    let base = shapes::chargepad_base();
    let boxes: Vec<[f64; 6]> = base.boxes().collect();
    assert_eq!(boxes, vec![[0.0, 0.0, 0.0, 1.0, 1.0 / 16.0, 1.0]]);
}

#[test]
fn rotate_y_turns_about_the_vertical_axis() {
    // Vec3.yRot: (1, 0, 0) turned a quarter turn about +Y reaches (0, 0, -1).
    let turned = shapes::rotate_y([1.0, 0.0, 0.0], std::f64::consts::FRAC_PI_2);
    assert!(turned[0].abs() < 1.0e-9);
    assert!(turned[2] < -0.99);
    let back = shapes::rotate_y(turned, -std::f64::consts::FRAC_PI_2);
    assert!((back[0] - 1.0).abs() < 1.0e-9);
}

#[test]
fn ore_description_key_matches_mekanism_lang() {
    // BlockOre.getDescription: `description.mekanism.<resource>_ore`.
    assert_eq!(description_key("osmium"), "description.mekanism.osmium_ore");
    assert_eq!(
        description_key("uranium"),
        "description.mekanism.uranium_ore"
    );
}

#[test]
fn mob_spawn_and_side_config_keep_their_rules() {
    assert_eq!(AttributeMobSpawn::NEVER.rule, MobSpawnRule::Never);
    assert_eq!(
        AttributeMobSpawn::WHEN_NOT_FORMED.rule,
        MobSpawnRule::WhenNotFormed
    );
    let electric = crate::attribute::features::AttributeSideConfig::electric_machine();
    assert_eq!(
        electric.supported_types,
        vec![transmission::ITEM, transmission::ENERGY]
    );
    let advanced = crate::attribute::features::AttributeSideConfig::advanced_electric_machine();
    assert_eq!(
        advanced.supported_types,
        vec![
            transmission::ITEM,
            transmission::CHEMICAL,
            transmission::ENERGY
        ]
    );
}

#[test]
fn boiler_valve_mode_names_and_colours_match() {
    use crate::attribute::types::BoilerValveMode;
    assert_eq!(BoilerValveMode::Input.serialized_name(), "input");
    assert_eq!(
        BoilerValveMode::OutputSteam.serialized_name(),
        "output_steam"
    );
    assert_eq!(
        BoilerValveMode::OutputCoolant.serialized_name(),
        "output_coolant"
    );
    assert_eq!(
        BoilerValveMode::Input.lang_key(),
        "boiler.mekanism.valve_mode_input"
    );
    assert_eq!(BoilerValveMode::by_index(4), BoilerValveMode::OutputSteam);
    assert_eq!(
        BoilerValveMode::from_name("output_coolant"),
        Some(BoilerValveMode::OutputCoolant)
    );
}

#[test]
fn custom_shape_picks_its_facing_entry() {
    // BlockBase.getShape: one shape regardless of direction, or the entry for the facing.
    let single: mod_api::VoxelShape = crate::shapes::shape_16(&[[0.0, 0.0, 0.0, 16.0, 16.0, 16.0]]);
    let one = AttributeCustomShape::Single(single);
    assert!(one.shape_for(None).is_some());
    assert!(!one.needs_facing());
    let north = crate::shapes::shape_16(&[[0.0, 0.0, 0.0, 16.0, 16.0, 8.0]]);
    let per_face = AttributeCustomShape::Facing(vec![(Direction::North, north.clone())]);
    assert!(per_face.shape_for(Some(Direction::North)).is_some());
    assert!(per_face.shape_for(Some(Direction::South)).is_none());
    assert!(per_face.needs_facing());
}

#[test]
fn state_values_read_set_and_extend() {
    let mut values = StateValues::new();
    values.set("facing", "north");
    values.set("facing", "east");
    assert_eq!(values.get("facing"), Some("east"));
    values.extend([("active", "true".to_owned())]);
    assert_eq!(values.get("active"), Some("true"));
    assert_eq!(values.iter().count(), 2);
    assert!(!values.is_empty());
}

#[test]
fn attribute_state_defaults_come_from_each_attribute() {
    // AttributeStateFacing.getDefaultState leaves the property at its first value, and
    // AttributeStateOpen/BoilerValveMode set theirs explicitly.
    let facing = AttributeStateFacing::horizontal_facing();
    assert_eq!(facing.properties()[0].default, "north");
    let open = crate::attribute::types::AttributeStateOpen;
    assert_eq!(open.properties()[0].default, "false");
    let boiler = crate::attribute::types::AttributeStateBoilerValveMode;
    assert_eq!(boiler.properties()[0].default, "input");
}

#[test]
fn builder_attributes_carry_their_data() {
    use crate::attribute::features::{AttributeComputerIntegration, AttributeInventory};
    use crate::attribute::types::{AttributeGui, AttributeUpgradeable};
    let gui = AttributeGui::new("mekanism:enrichment_chamber");
    assert!(!gui.has_custom_name());
    let named =
        AttributeGui::with_custom_name("mekanism:enrichment_chamber", "container.mekanism.x");
    assert!(named.has_custom_name());
    assert!(AttributeInventory::with_contents().applies_loot());
    assert!(!constants::INVENTORY.applies_loot());
    let upgrade = AttributeUpgradeable::new("mekanism:elite_enrichment_chamber");
    assert!(upgrade.has_upgrade());
    assert!(!AttributeUpgradeable::default().has_upgrade());
    let computer = AttributeComputerIntegration {
        name: "enrichment_chamber".to_owned(),
    };
    assert_eq!(computer.name, "enrichment_chamber");
    assert!(state_module::BOOLEAN_VALUES.contains(&"true"));
}

#[test]
fn the_qio_wire_rule_connects_only_at_the_back_face() {
    use crate::attribute::features::{AttributeRedstoneEmitter, back_face_wire};
    // `(state, direction) -> direction != null && direction.getOpposite() ==
    // Attribute.getFacing(state)` (`MekanismBlockTypes.java:696`): with the block facing north,
    // wire connects on the south side (the back) and nowhere else.
    assert!(back_face_wire(
        Some(Direction::South),
        Some(Direction::North)
    ));
    for side in [
        Direction::North,
        Direction::Up,
        Direction::Down,
        Direction::East,
        Direction::West,
    ] {
        assert!(
            !back_face_wire(Some(side), Some(Direction::North)),
            "{side:?} is not the back face"
        );
    }
    assert!(!back_face_wire(None, Some(Direction::North)));
    // A state whose facing cannot be read keeps vanilla's default, "any direction but none".
    assert!(back_face_wire(Some(Direction::East), None));
    assert!(!back_face_wire(None, None));
    // The default emitter attribute is that same vanilla rule.
    let host = mod_api::testing::FakeHost::new();
    let state =
        mod_api::LevelHost::block_state(&host, [0, 0, 0]).expect("the fake's default state");
    let emitter = AttributeRedstoneEmitter::new(Arc::new(|_, _, _| 0));
    assert!((emitter.can_wire_connect)(
        &host,
        state,
        Some(Direction::East)
    ));
    assert!(!(emitter.can_wire_connect)(&host, state, None));
}
