// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.
use super::*;
use mod_api::prelude::EntitiesHost;
use mod_api::testing::FakeHost;
use mod_api::{
    GoalCxBackend, LegacyRandomSource, LivingRef, MoveToPathError, PathNode, RandomSource,
};

/// A goal tick's backend: records what the goal asks the mob to do.
struct FakeCx {
    host: FakeHost,
    mob: mod_api::MobRef,
    random: LegacyRandomSource,
    moves: Vec<([f64; 3], f64)>,
    looks: Vec<[f64; 3]>,
    stops: usize,
    snaps: Vec<([f64; 3], f32, f32)>,
}

impl FakeCx {
    fn new(mob: u32) -> Self {
        let mut host = FakeHost::new();
        host.level.entity(mob, "mekanism:robit");
        let entity = host.entity(mob).expect("the fake robit");
        Self {
            host,
            mob: mod_api::MobRef::new(entity),
            random: LegacyRandomSource::new(1),
            moves: Vec::new(),
            looks: Vec::new(),
            stops: 0,
            snaps: vec![],
        }
    }
}

impl GoalCxBackend for FakeCx {
    fn host(&self) -> &dyn mod_api::Host {
        &self.host
    }
    fn mob(&self) -> mod_api::MobRef {
        self.mob
    }
    fn random(&mut self) -> &mut dyn RandomSource {
        &mut self.random
    }
    fn move_to(&mut self, at: [f64; 3], speed: f64) -> bool {
        self.moves.push((at, speed));
        true
    }
    fn move_to_path(&mut self, _path: Vec<PathNode>, _speed: f64) -> Result<(), MoveToPathError> {
        Ok(())
    }
    fn stop_navigation(&mut self) {
        self.stops += 1;
    }
    fn look_at(&mut self, at: [f64; 3]) {
        self.looks.push(at);
    }
    fn can_path_to(&mut self, at: [f64; 3], accuracy: i32) -> bool {
        assert_eq!(accuracy, 0);
        at[0] >= 0.
    }
    fn look_at_with(&mut self, at: [f64; 3], _: f32, _: f32) {
        self.looks.push(at)
    }
    fn look_at_entity(&mut self, at: LivingRef, _: f32, _: f32) {
        if let Some(pos) = at.entity().position(&self.host) {
            self.looks.push(pos)
        }
    }
    fn snap_to(&mut self, at: [f64; 3], yaw: f32, pitch: f32) -> bool {
        self.snaps.push((at, yaw, pitch));
        true
    }
    fn set_target(&mut self, _target: Option<LivingRef>) -> bool {
        true
    }
    fn jump(&mut self) {}
    fn delta_movement(&self) -> [f64; 3] {
        [0.0; 3]
    }
    fn set_delta_movement(&mut self, _velocity: [f64; 3]) -> bool {
        true
    }
    fn add_delta_movement(&mut self, _delta: [f64; 3]) -> bool {
        true
    }
}

// RobitAIFollow.java:24–46, including equality at the four-block start.
#[test]
fn follow_requires_an_owner_with_energy_outside_the_start_radius() {
    let state =
        mod_api::testing::install_attachment_fixture("mekanism", crate::robit_state_descriptor());
    let mut goal = Follow {
        state: state.clone(),
        owner: None,
        movement: Movement::default(),
    };
    let mut fake = FakeCx::new(7);
    state
        .set(
            &mut fake.host,
            Holder::Entity(7),
            RobitState {
                follow: true,
                energy: 20,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(!goal.can_use(&mut GoalContext::new(&mut fake)));
    assert!(goal.owner.is_none());
    assert!(!can_follow(false, Some(400.)));
    assert!(!can_follow(true, Some(3.9 * 3.9)));
    assert!(can_follow(true, Some(16.)));
}

// RobitAIBase.java:51–86, retry invalid spots, snap at block center, keep rotation.
#[test]
fn distant_follow_snaps_to_first_accepted_block() {
    let mut fake = FakeCx::new(7);
    let tried = std::cell::RefCell::new(Vec::new());
    Movement::default().navigate(
        &mut GoalContext::new(&mut fake),
        [0., 64., 0.],
        [-0.1, 64.7, 12.8],
        false,
        Some([32., -8.]),
        |_, p| {
            let mut tried = tried.borrow_mut();
            tried.push(p);
            tried.len() == 2
        },
    );
    let tried = tried.into_inner();
    assert_eq!(tried.len(), 2);
    let [x, y, z] = tried[1];
    assert!((x + 1).abs() <= 3 && (z - 12).abs() <= 3 && (y - 64).abs() <= 1);
    assert_eq!(
        fake.snaps,
        vec![(
            [f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5],
            32.,
            -8.
        )]
    );
    assert!(fake.moves.is_empty());
}

#[test]
fn nearby_path_recomputes_every_ten_goal_ticks_and_skips_passengers() {
    // RobitAIBase.java:52–60.
    let mut fake = FakeCx::new(7);
    let mut movement = Movement::default();
    for tick in 0..=20 {
        movement.navigate(
            &mut GoalContext::new(&mut fake),
            [0.; 3],
            [4.; 3],
            tick == 0,
            None,
            |_, _| panic!("nearby target"),
        );
        assert_eq!(fake.moves.len(), tick / 10);
    }
}

#[test]
fn pickup_keeps_first_reachable_drop_at_the_shortest_distance() {
    // RobitAIPickup.java:40–50. A closer unreachable item must not hide either reachable one.
    let mut fake = FakeCx::new(7);
    let mut candidates = Vec::new();
    for (id, x) in [(10, -1.), (11, 4.), (12, 2.), (13, 2.)] {
        fake.host.level.entity(id, "minecraft:item");
        candidates.push((fake.host.entity(id).unwrap(), [x, 0., 0.], x * x));
    }
    let nearest = nearest_reachable(&mut GoalContext::new(&mut fake), candidates).unwrap();
    assert_eq!(nearest.id().get(), 12);
    assert!(fake.moves.is_empty());
}
