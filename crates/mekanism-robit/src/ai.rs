// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.
use crate::{FOLLOW_MAX_DISTANCE, FOLLOW_MIN_DISTANCE, RobitState, TELEPORT_DISTANCE_SQR};
use mod_api::{
    AttachmentKey, EntityPart, EntityRef, Goal, GoalContext, GoalFlags, GoalSpec, Holder, Host,
    HostBlockStates, ItemKey, LivingRef, PathType, RegisterGoalsEvent, ServerHost,
};
use std::ops::ControlFlow;

pub const TICKS_PER_HALF_SECOND: i32 = 10;
pub const PICKUP_SEARCH_RADIUS: f64 = 10.;
pub const TELEPORT_ATTEMPTS: usize = 10;

#[derive(Clone)]
pub struct RobitGoals {
    state: AttachmentKey<RobitState>,
    robit_item: ItemKey,
}
impl RobitGoals {
    pub fn new(state: AttachmentKey<RobitState>, robit_item: ItemKey) -> Self {
        Self { state, robit_item }
    }
}
#[mod_api::sunrise_part]
impl EntityPart for RobitGoals {
    fn register_goals(&self, _host: &mut dyn ServerHost, event: &mut RegisterGoalsEvent<'_, '_>) {
        if event.goals.mob().id() != crate::ROBIT_ENTITY_ID {
            return;
        }
        event.goals.add_goal(
            1,
            Pickup {
                goals: self.clone(),
                target: None,
                movement: Movement::default(),
            },
        );
        event.goals.add_goal(
            2,
            Follow {
                state: self.state.clone(),
                owner: None,
                movement: Movement::default(),
            },
        );
        event.goals.vanilla_goal(
            3,
            GoalSpec::LookAtPlayer {
                range: 8.0,
                probability: 0.02,
                only_horizontal: false,
                mobs: false,
                only: None,
            },
        );
        event.goals.vanilla_goal(3, GoalSpec::RandomLookAround);
        event.goals.vanilla_goal(4, GoalSpec::Float);
    }
}

pub fn squared_distance(from: [f64; 3], to: [f64; 3]) -> f64 {
    let [x, y, z] = std::array::from_fn(|i| from[i] - to[i]);
    x * x + y * y + z * z
}

#[derive(Default)]
struct Movement {
    countdown: i32,
}

impl Movement {
    fn tick(&mut self, cx: &mut GoalContext<'_>, target: EntityRef, living: bool) {
        let mob = cx.mob().entity();
        let Some(from) = mob.position(cx.host()) else {
            return;
        };
        let Some(to) = target.position(cx.host()) else {
            return;
        };
        if living {
            cx.look_at_entity(LivingRef::new(target), 6., 4.);
        } else if let Some([min, max]) = target.bounding_box(cx.host()) {
            cx.look_at_with([to[0], (min[1] + max[1]) * 0.5, to[2]], 6., 4.);
        }
        let passenger = mob.is_passenger(cx.host()) != Some(false);
        let rotation = mob.rotation(cx.host());
        self.navigate(cx, from, to, passenger, rotation, |cx, pos| {
            landing(cx.host(), mob, from, pos)
        });
    }

    fn navigate(
        &mut self,
        cx: &mut GoalContext<'_>,
        from: [f64; 3],
        to: [f64; 3],
        passenger: bool,
        rotation: Option<[f32; 2]>,
        valid: impl Fn(&GoalContext<'_>, [i32; 3]) -> bool,
    ) {
        self.countdown -= 1;
        if self.countdown > 0 {
            return;
        }
        self.countdown = TICKS_PER_HALF_SECOND;
        if passenger {
            return;
        }
        if squared_distance(from, to) < TELEPORT_DISTANCE_SQR {
            cx.move_to(to, 1.);
        } else if let Some(rotation) = rotation {
            hop(cx, to, rotation, valid);
        }
    }
}

fn hop(
    cx: &mut GoalContext<'_>,
    target: [f64; 3],
    [yaw, pitch]: [f32; 2],
    valid: impl Fn(&GoalContext<'_>, [i32; 3]) -> bool,
) {
    let [x, y, z] = target.map(|v| v.floor() as i32);
    for _ in 0..TELEPORT_ATTEMPTS {
        let dx = cx.random().next_int_between_inclusive(-3, 3);
        let dz = cx.random().next_int_between_inclusive(-3, 3);
        if dx.abs() < 2 && dz.abs() < 2 {
            continue;
        }
        let dy = cx.random().next_int_between_inclusive(-1, 1);
        let pos = [
            x.saturating_add(dx),
            y.saturating_add(dy),
            z.saturating_add(dz),
        ];
        if valid(cx, pos) {
            let [x, y, z] = pos.map(f64::from);
            cx.snap_to([x + 0.5, y, z + 0.5], yaw, pitch);
            return;
        }
    }
}

fn landing(host: &dyn Host, mob: EntityRef, from: [f64; 3], pos: [i32; 3]) -> bool {
    let Some(level) = mob.level(host) else {
        return false;
    };
    let path_type = |p| host.block_states().path_type(level.block_state(host, p)?);
    let [x, y, z] = pos;
    let below = path_type([x, y.saturating_sub(1), z]);
    if below.is_none() || below == Some(PathType::Leaves) {
        return false;
    }
    match path_type(pos) {
        Some(PathType::Walkable) => {}
        Some(PathType::Open) => {
            if matches!(
                below,
                Some(
                    PathType::Open
                        | PathType::Water
                        | PathType::Lava
                        | PathType::Walkable
                        | PathType::Fire
                        | PathType::Damaging
                        | PathType::StickyHoney
                        | PathType::PowderSnow
                        | PathType::DamageCautious
                        | PathType::Trapdoor
                )
            ) {
                return false;
            }
            for dx in -1..=1 {
                for dz in -1..=1 {
                    if dx == 0 && dz == 0 {
                        continue;
                    }
                    for dy in -1..=1 {
                        if matches!(
                            path_type([
                                x.saturating_add(dx),
                                y.saturating_add(dy),
                                z.saturating_add(dz)
                            ]),
                            None | Some(
                                PathType::Water
                                    | PathType::Fire
                                    | PathType::Damaging
                                    | PathType::DamageCautious
                                    | PathType::Lava
                            )
                        ) {
                            return false;
                        }
                    }
                }
            }
        }
        _ => return false,
    }
    let Some([min, max]) = mob.bounding_box(host) else {
        return false;
    };
    let delta: [f64; 3] = std::array::from_fn(|i| f64::from(pos[i]) - from[i].floor());
    let bounds = std::array::from_fn(|i| (if i < 3 { min[i] } else { max[i - 3] }) + delta[i % 3]);
    level.has_collisions(host, bounds) == Some(false)
}

fn read<R: Default>(
    key: &AttachmentKey<RobitState>,
    cx: &GoalContext<'_>,
    f: impl FnOnce(&RobitState) -> R,
) -> R {
    key.read(
        cx.host(),
        Holder::Entity(cx.mob().entity().id().get()),
        |state| state.map(f).unwrap_or_default(),
    )
    .inspect_err(|error| log::error!("reading Robit goal state: {error:?}"))
    .unwrap_or_default()
}

fn can_follow(charged: bool, distance: Option<f64>) -> bool {
    charged && distance.is_some_and(|d| d >= f64::from(FOLLOW_MIN_DISTANCE).powi(2))
}

struct Follow {
    state: AttachmentKey<RobitState>,
    owner: Option<mod_api::PlayerRef>,
    movement: Movement,
}

impl Goal for Follow {
    fn name(&self) -> &'static str {
        "RobitAIFollow"
    }
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let (owner, following, charged) =
            read(&self.state, cx, |s| (s.owner, s.follow, s.energy > 0));
        let mob = cx.mob().entity();
        self.owner = None;
        let Some(owner) = owner.and_then(|uuid| cx.host().player(uuid)) else {
            return false;
        };
        let Some(body) = owner.body(cx.host()) else {
            return false;
        };
        if owner.is_spectator(cx.host()) != Some(false)
            || !mob
                .level(cx.host())
                .is_some_and(|l| Some(l) == owner.level(cx.host()))
        {
            return false;
        }
        if !following {
            cx.look_at_entity(LivingRef::new(body.entity()), 6., 4.);
            return false;
        }
        if can_follow(charged, distance(cx, mob, body.entity())) {
            self.owner = Some(owner)
        }
        self.owner.is_some()
    }
    fn can_continue(&mut self, cx: &mut GoalContext<'_>) -> bool {
        let mob = cx.mob().entity();
        self.owner.and_then(|o| o.body(cx.host())).is_some_and(|o| {
            mob.level(cx.host())
                .is_some_and(|l| Some(l) == o.entity().level(cx.host()))
                && distance(cx, mob, o.entity())
                    .is_some_and(|d| d > f64::from(FOLLOW_MAX_DISTANCE).powi(2))
        }) && cx.mob().is_done(cx.host()) == Some(false)
            && read(&self.state, cx, |s| s.follow && s.energy > 0)
    }
    fn start(&mut self, _: &mut GoalContext<'_>) {
        self.movement.countdown = 0
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        self.owner = None;
        cx.stop_navigation()
    }
    fn tick(&mut self, cx: &mut GoalContext<'_>) {
        if let Some(o) = self.owner.and_then(|o| o.body(cx.host()))
            && read(&self.state, cx, |s| s.follow)
        {
            self.movement.tick(cx, o.entity(), true)
        }
    }
}

fn same_level(cx: &GoalContext<'_>, a: EntityRef, b: EntityRef) -> bool {
    a.level(cx.host())
        .is_some_and(|l| Some(l) == b.level(cx.host()))
}
fn distance(cx: &GoalContext<'_>, a: EntityRef, b: EntityRef) -> Option<f64> {
    Some(squared_distance(
        a.position(cx.host())?,
        b.position(cx.host())?,
    ))
}

struct Pickup {
    goals: RobitGoals,
    target: Option<EntityRef>,
    movement: Movement,
}
impl Pickup {
    fn candidate(&self, cx: &GoalContext<'_>, item: EntityRef) -> Option<([f64; 3], f64)> {
        let host = cx.host();
        let mob = cx.mob().entity();
        let drop = host.item_entity(item)?;
        if !same_level(cx, mob, item)
            || !crate::item_is_valid(
                item.is_alive(host)?,
                drop.pickup_delay(host)? > 0,
                drop.with_stack(host, |stack| stack.item() == self.goals.robit_item)?,
            )
        {
            return None;
        }
        let pos = item.position(host)?;
        let distance = squared_distance(mob.position(host)?, pos);
        (distance <= PICKUP_SEARCH_RADIUS.powi(2)).then_some((pos, distance))
    }
}

impl Goal for Pickup {
    fn name(&self) -> &'static str {
        "RobitAIPickup"
    }
    fn flags(&self) -> GoalFlags {
        GoalFlags::MOVE.union(GoalFlags::LOOK)
    }
    fn can_use(&mut self, cx: &mut GoalContext<'_>) -> bool {
        if !read(&self.goals.state, cx, |s| s.drop_pickup) {
            return false;
        }
        if let Some((pos, _)) = self.target.and_then(|item| self.candidate(cx, item))
            && cx.can_path_to(pos, 0)
        {
            return true;
        }
        self.target = None;
        let mob = cx.mob().entity();
        let Some(pos) = mob.position(cx.host()) else {
            return false;
        };
        let Some(level) = mob.level(cx.host()) else {
            return false;
        };
        let mut candidates = Vec::new();
        if level
            .visit_entities_in(
                cx.host(),
                pos.map(|v| v - PICKUP_SEARCH_RADIUS),
                pos.map(|v| v + PICKUP_SEARCH_RADIUS),
                &mut |e| {
                    if let Some((pos, distance)) = self.candidate(cx, e) {
                        candidates.push((e, pos, distance))
                    }
                    ControlFlow::Continue(())
                },
            )
            .is_err()
        {
            return false;
        }
        self.target = nearest_reachable(cx, candidates);
        self.target.is_some()
    }
    fn can_continue(&mut self, cx: &mut GoalContext<'_>) -> bool {
        read(&self.goals.state, cx, |s| s.drop_pickup && s.energy > 0)
            && self.target.and_then(|e| self.candidate(cx, e)).is_some()
            && cx.mob().is_done(cx.host()) == Some(false)
    }
    fn start(&mut self, _: &mut GoalContext<'_>) {
        self.movement.countdown = 0
    }
    fn stop(&mut self, cx: &mut GoalContext<'_>) {
        cx.stop_navigation()
    }
    fn tick(&mut self, cx: &mut GoalContext<'_>) {
        if let Some(e) = self.target
            && read(&self.goals.state, cx, |s| s.drop_pickup)
        {
            self.movement.tick(cx, e, false)
        }
    }
}

fn nearest_reachable(
    cx: &mut GoalContext<'_>,
    candidates: Vec<(EntityRef, [f64; 3], f64)>,
) -> Option<EntityRef> {
    let mut target = None;
    let mut best = f64::INFINITY;
    for (entity, pos, distance) in candidates {
        if distance < best && cx.can_path_to(pos, 0) {
            target = Some(entity);
            best = distance;
        }
    }
    target
}

#[cfg(test)]
#[path = "ai_tests.rs"]
mod tests;
