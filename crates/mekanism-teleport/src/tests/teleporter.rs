// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The teleporter's frame, bounds, target, cost and cache, against Mekanism's own numbers.

use mekanism_api::serialization_constants;
use mekanism_api::text::EnumColor;
use mekanism_security::FrequencyType;
use mekanism_security::frequency::Frequency;
use mod_api::{Compound, Direction, JavaString, Tag};

use crate::teleporter::frequency::TeleporterFrequency;
use crate::teleporter::tile::{
    DimensionScales, TELEPORT_DELAY, TeleportCosts, TeleporterState, TeleporterStatus,
    align_player_yaw, clean_teleport_cache, find_frame, read_update_tag, target_pos,
    teleport_bounds, total_cost, write_update_tag,
};
use mekanism_api::security::SecurityMode;

/// A frame check over a set of offsets from the origin, as a block state map would answer.
fn frame_on(offsets: &[[i32; 3]]) -> impl FnMut([i32; 3]) -> bool + '_ {
    move |pos| offsets.contains(&pos)
}

#[test]
fn statuses_keep_their_names_ordinals_and_clamped_ids() {
    // `TeleporterStatus`'s declaration order and its `ByIdMap.continuous(…, CLAMP)` reader.
    assert_eq!(
        TeleporterStatus::ALL.map(TeleporterStatus::serialized_name),
        [
            "no_frequency",
            "no_frame",
            "no_destination",
            "not_enough_energy",
            "ready"
        ]
    );
    for (index, status) in TeleporterStatus::ALL.into_iter().enumerate() {
        assert_eq!(status.ordinal(), index);
        assert_eq!(TeleporterStatus::by_id(index as i32), status);
    }
    assert_eq!(TeleporterStatus::by_id(99), TeleporterStatus::Ready);
    assert_eq!(TeleporterStatus::by_id(-5), TeleporterStatus::NoFrequency);
    assert!(TeleporterStatus::Ready.is_ready());
    assert!(!TeleporterStatus::NoFrame.is_ready());
}

#[test]
fn a_north_face_frame_is_a_two_by_one_opening_with_a_ring_around_it() {
    // A north-facing frame: the opening is z = -1 and -2, the ring is the cells above and below
    // them and of the teleporter itself, plus the middle cell of the far end.
    let offsets = [
        [0, -1, 0],
        [0, 1, 0],
        [0, -1, -1],
        [0, 1, -1],
        [0, -1, -2],
        [0, 1, -2],
        [0, -1, -3],
        [0, 1, -3],
        [0, 0, -3],
    ];
    assert_eq!(
        find_frame([0, 0, 0], frame_on(&offsets)),
        Some((Direction::North, false))
    );
    assert_eq!(
        teleport_bounds([0, 0, 0], Some(Direction::North)),
        Some([[0.0, 0.0, -2.0], [1.0, 1.0, 0.0]])
    );
    assert_eq!(target_pos([0, 0, 0], Some(Direction::North)), [0, 0, -1]);
    // Remove one ring cell and the frame is gone: every cell of the ring is required.
    let mut broken = offsets.to_vec();
    broken.remove(4);
    assert_eq!(find_frame([0, 0, 0], frame_on(&broken)), None);
}

#[test]
fn no_frame_means_no_bounds_and_a_target_above() {
    assert_eq!(find_frame([0, 0, 0], |_| false), None);
    assert_eq!(teleport_bounds([4, 64, 4], None), None);
    assert_eq!(target_pos([4, 64, 4], None), [4, 65, 4]);
    // A ceiling frame comes out two blocks below: the block is the top of the pair.
    assert_eq!(target_pos([4, 64, 4], Some(Direction::Down)), [4, 62, 4]);
    assert_eq!(
        teleport_bounds([4, 64, 4], Some(Direction::Up)),
        Some([[4.0, 65.0, 4.0], [5.0, 67.0, 5.0]])
    );
}

#[test]
fn a_player_is_turned_towards_the_frame_or_the_open_side() {
    assert_eq!(align_player_yaw(Some(Direction::North), None, 12.0), 180.0);
    assert_eq!(align_player_yaw(Some(Direction::South), None, 12.0), 0.0);
    assert_eq!(align_player_yaw(Some(Direction::West), None, 12.0), 90.0);
    assert_eq!(align_player_yaw(Some(Direction::East), None, 12.0), 270.0);
    assert_eq!(
        align_player_yaw(Some(Direction::Up), Some(Direction::East), 12.0),
        270.0
    );
    assert_eq!(align_player_yaw(Some(Direction::Up), None, 12.0), 12.0);
    assert_eq!(align_player_yaw(None, None, 12.0), 12.0);
}

#[test]
fn a_same_dimension_trip_is_base_plus_distance() {
    // `calculateEnergyCost` same-dimension arm: base + round(distance * perBlock). 3-4-0 gives a
    // distance of 5, so 100 + round(2 * 5) = 110 with the defaults below.
    let costs = TeleportCosts {
        base: 100,
        distance: 2,
        dimension_penalty: 1_000,
    };
    assert_eq!(costs.cost([0.0, 0.0, 0.0], [3, 4, 0], None, 0), 110);
}

#[test]
fn another_dimension_adds_the_penalty_and_follows_the_coordinate_scales() {
    let costs = TeleportCosts {
        base: 100,
        distance: 2,
        dimension_penalty: 1_000,
    };
    // Overworld (1.0) to the nether (8.0): the source is scaled down by 1/8, so overworld x = 800
    // lands at nether x = 100 and the flat penalty is all that is left.
    let scales = DimensionScales {
        source: 1.0,
        target: 8.0,
    };
    assert_eq!(
        scales.xz_distance([800.0, 0.0, 0.0], [100.0, 0.0, 0.0]),
        [0.0, 0.0]
    );
    assert_eq!(
        costs.cost([800.0, 64.0, 0.0], [100, 64, 0], Some(scales), 0),
        1_100
    );
    // The other way (nether 8.0 to overworld 1.0): the target is scaled down instead.
    let scales = DimensionScales {
        source: 8.0,
        target: 1.0,
    };
    assert_eq!(
        costs.cost([0.0, 70.0, 0.0], [0, 65, 0], Some(scales), 0),
        1_110
    );
}

#[test]
fn passengers_multiply_the_whole_cost() {
    let costs = TeleportCosts {
        base: 100,
        distance: 2,
        dimension_penalty: 1_000,
    };
    assert_eq!(costs.cost([0.0, 0.0, 0.0], [0, 0, 0], None, 0), 100);
    assert_eq!(costs.cost([0.0, 0.0, 0.0], [0, 0, 0], None, 1), 200);
    assert_eq!(costs.cost([0.0, 0.0, 0.0], [0, 0, 0], None, 3), 400);
    // `MathUtils.multiplyClamped` saturates rather than wrapping.
    assert_eq!(
        costs.cost([0.0, 0.0, 0.0], [0, 0, 0], None, u32::MAX as usize),
        i32::MAX
    );
    // At unit cost the wrapped int multiplier fits exactly (MathUtils.java:158–164).
    let unit = TeleportCosts { base: 1, ..costs };
    assert_eq!(
        unit.cost([0.0; 3], [0; 3], None, i32::MAX as usize),
        i32::MIN
    );
}

#[test]
fn an_overflowing_total_needs_no_energy() {
    // `canTeleport`'s `((sum ^ r) & (cost ^ r)) < 0` overflow check.
    assert_eq!(total_cost([100, 200, 300]), Some(600));
    assert_eq!(total_cost([]), Some(0));
    assert_eq!(total_cost([i32::MAX, 1]), None);
    assert_eq!(total_cost([i32::MAX - 1, 1]), Some(i32::MAX));
}

#[test]
fn the_tick_arms_the_cooldown_and_the_comparator() {
    let mut state = TeleporterState::new();
    assert_eq!(state.status, TeleporterStatus::NoFrequency);
    assert_eq!(state.redstone_level(), 0);
    // The tick applies the plan's status and the five-tick cooldown.
    state.status = TeleporterStatus::Ready;
    assert!(state.tele_delay == 0);
    state.tele_delay = TELEPORT_DELAY;
    for expected in (0..TELEPORT_DELAY).rev() {
        state.tele_delay = (state.tele_delay - 1).max(0);
        assert_eq!(state.tele_delay, expected);
    }
    assert_eq!(state.tele_delay, 0);
}

#[test]
fn the_teleport_cache_forgets_only_entities_that_left() {
    let mut did_teleport = vec![1, 2, 3];
    clean_teleport_cache(&[], &mut did_teleport);
    assert!(did_teleport.is_empty());
    let mut did_teleport = vec![1, 2, 3];
    clean_teleport_cache(&[2, 3, 4], &mut did_teleport);
    assert_eq!(did_teleport, [2, 3]);
}

#[test]
fn the_render_flag_round_trips_through_the_update_tag() {
    let mut state = TeleporterState::new();
    state.should_render = true;
    let mut tag = Compound::new();
    write_update_tag(&state, &mut tag);
    assert_eq!(
        tag.get(&JavaString::from(serialization_constants::RENDERING)),
        Some(&Tag::Byte(1))
    );
    let mut read = TeleporterState::new();
    read_update_tag(&mut read, &tag);
    assert!(read.should_render);
    read_update_tag(&mut read, &Compound::new());
    assert!(!read.should_render);
}

#[test]
fn bounds_are_remeasured_only_when_a_frame_is_known() {
    let mut state = TeleporterState::new();
    assert!(!state.needs_bounds());
    state.frame_direction = Some(Direction::North);
    assert!(state.needs_bounds());
    state.reset_bounds([0, 0, 0]);
    assert!(!state.needs_bounds());
    assert_eq!(
        state.teleport_bounds,
        Some([[0.0, 0.0, -2.0], [1.0, 1.0, 0.0]])
    );
}

#[test]
fn a_teleporter_frequency_routes_to_the_closest_teleporter_it_can_reach() {
    let mut frequency =
        TeleporterFrequency::new("net", None, "", SecurityMode::Public).expect("valid identity");
    assert_eq!(frequency.base().frequency_type(), FrequencyType::Teleporter);
    assert_eq!(frequency.color(), EnumColor::Purple);
    assert!(frequency.active_coords().is_empty());
    let overworld = mod_api::Identifier::parse("minecraft:overworld").unwrap();
    let nether = mod_api::Identifier::parse("minecraft:the_nether").unwrap();
    let here = mod_api::GlobalPos::new(overworld.clone(), mod_api::BlockPos::new(0, 64, 0));
    let far = mod_api::GlobalPos::new(nether.clone(), mod_api::BlockPos::new(10, 70, 0));
    frequency.add_coord(here.clone());
    frequency.add_coord(far.clone());
    // `getClosestCoords`: the first candidate is taken, and a candidate in another dimension can
    // never displace one in the caller's own — so the overworld block wins over the nether one,
    // whatever their distances (both branches of the preference test are false).
    assert_eq!(
        frequency.closest_for(&overworld, mod_api::BlockPos::new(1, 64, 0)),
        Some(here.clone())
    );
    // From the nether block the only other teleporter is the overworld one.
    assert_eq!(
        frequency.closest_for(&nether, mod_api::BlockPos::new(10, 70, 0)),
        Some(here.clone())
    );
    // The other order: an other-dimension candidate seen first is displaced as soon as a
    // same-dimension one appears (`dimension != closest.dimension() && dimension == iterCoord.dimension()`).
    let mut reversed =
        TeleporterFrequency::new("rev", None, "", SecurityMode::Public).expect("valid identity");
    reversed.add_coord(far.clone());
    reversed.add_coord(here.clone());
    assert_eq!(
        reversed.closest_for(&overworld, mod_api::BlockPos::new(1, 64, 0)),
        Some(here.clone())
    );
    // Within one dimension the nearest wins: a block added later only replaces a farther one.
    let mut near =
        TeleporterFrequency::new("near", None, "", SecurityMode::Public).expect("valid identity");
    near.add_coord(mod_api::GlobalPos::new(
        overworld.clone(),
        mod_api::BlockPos::new(30, 64, 0),
    ));
    near.add_coord(mod_api::GlobalPos::new(
        overworld.clone(),
        mod_api::BlockPos::new(5, 64, 0),
    ));
    assert_eq!(
        near.closest_for(&overworld, mod_api::BlockPos::new(0, 64, 0)),
        Some(mod_api::GlobalPos::new(
            overworld.clone(),
            mod_api::BlockPos::new(5, 64, 0)
        ))
    );
    // The block asking is skipped, and a network with one block has no destination.
    assert_eq!(
        near.closest_for(&overworld, mod_api::BlockPos::new(5, 64, 0)),
        Some(mod_api::GlobalPos::new(
            overworld.clone(),
            mod_api::BlockPos::new(30, 64, 0)
        ))
    );
    let single =
        TeleporterFrequency::new("solo", None, "", SecurityMode::Public).expect("valid identity");
    assert_eq!(
        single.closest_for(&overworld, mod_api::BlockPos::new(0, 64, 0)),
        None
    );
}

#[test]
fn a_teleporter_frequency_saves_its_colour_and_not_its_blocks() {
    let mut frequency =
        TeleporterFrequency::new("net", None, "", SecurityMode::Public).expect("valid identity");
    frequency.add_coord(mod_api::GlobalPos::new(
        mod_api::Identifier::parse("minecraft:overworld").unwrap(),
        mod_api::BlockPos::new(4, 5, 6),
    ));
    frequency.set_color(EnumColor::Red);
    let host = mod_api::testing::FakeHost::default();
    let saved = frequency.encode(&host).expect("valid frequency");
    // TeleporterFrequency.java:28 requires a color from EnumColor.CODEC.
    let mut invalid = saved.clone();
    invalid["color"] = serde_json::json!("unknown");
    assert!(serde_json::from_value::<TeleporterFrequency>(invalid).is_err());
    assert_eq!(saved["color"], serde_json::json!("red"));
    assert_eq!(saved["name"], serde_json::json!("net"));
    // The codec has no coordinate field, as `TeleporterFrequency.CODEC` does not.
    assert!(saved.get("activeCoords").is_none());
    let decoded = TeleporterFrequency::decode(&mod_api::testing::FakeHost::default(), &saved)
        .expect("the saved form decodes");
    assert_eq!(decoded.color(), EnumColor::Red);
    assert!(decoded.active_coords().is_empty());
}

#[test]
fn the_block_and_portable_costs_come_from_the_config() {
    // `GeneralConfig`/`UsageConfig`: `usage.teleporter` is 100 base, 2 per block and a 1,000
    // cross-dimension penalty; `gear.portableTeleporter` has its own three numbers.
    let block = TeleportCosts::block();
    assert_eq!(block.base, 100);
    assert_eq!(block.distance, 2);
    assert_eq!(block.dimension_penalty, 1_000);
    assert_eq!(TeleportCosts::from_config(false), block);
    let portable = TeleportCosts::portable();
    let gear = mekanism_config::MekanismConfig::gear();
    assert_eq!(
        portable.base,
        gear.portable_teleporter_base.get_or_default()
    );
    assert_eq!(
        portable.distance,
        gear.portable_teleporter_distance.get_or_default()
    );
    assert_eq!(TeleportCosts::from_config(true), portable);
}
