// Ported from Mekanism (https://github.com/Mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The babies' frame animation and the two frame chains Java's renderers and layers draw under.
//!
//! Java's baby renderers subclass vanilla's (`BabyCreeperRenderer extends MobRenderer`,
//! `BabySkeletonRenderer extends AbstractSkeletonRenderer`, `BabyEndermanRenderer extends
//! MobRenderer`), so their models are animated by vanilla's `setupAnim`; here the mod poses its own
//! baked model from the frame's [`LivingRenderState`], as `setupAnim` does:
//!
//! | Vanilla model | Here | Java |
//! |---|---|---|
//! | `CreeperModel.setupAnim` | [`pose_creeper`] | `BabyCreeperRenderer` |
//! | `HumanoidModel.setupAnim` (walk, head, crouch, arm bob) | [`pose_humanoid`] | skeletons |
//! | `EndermanModel.setupAnim` (humanoid, limb clamp, carried block, creepy head) | [`pose_enderman`] | `BabyEndermanModel.setupAnim` |
//!
//! The renderers draw in the frame `LivingEntityRenderer.render` builds and the layers in the frame
//! `render_living_pre`/`register_entity_layers` lend (at the entity's feet, turned with its body):
//! [`entity_frame`] and [`layer_frame`].
//!
//! What the frame does not carry cannot be animated here and is recorded in
//! `docs/gaps/port-p33.md`: the attack swing, the swim amount, riding, the creeper's swelling and
//! the enderman's creepy render offset.

use mod_api::{
    BlockEntityDrawContext, LivingRenderState, ModelPart, Pose,
    mth::{cos, sin},
};

/// Vanilla's `Mth.PI`, as the models take their phases.
pub const PI: f32 = std::f32::consts::PI;

/// `LivingEntityRenderer.getFlipDegrees`: how far a dying body tips over.
pub const FLIP_DEGREES: f32 = 90.0;

/// The walk animation's stride factor (`CreeperModel`/`HumanoidModel`: `limbSwing * 0.6662F`).
pub const WALK_STRIDE: f32 = 0.6662;

/// `Mth.cos(limbSwing * 0.6662F + PI)`, the opposite leg's phase.
const OPPOSITE: f32 = PI;

/// What `setupAnim` reads from one frame: the living render state's animation inputs, in the units
/// the vanilla models take (degrees for the head, ticks for the age).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct PoseInput {
    /// `walkAnimationPos`.
    pub walk_position: f32,
    /// `walkAnimationSpeed`.
    pub walk_speed: f32,
    /// `yRot`: the head's turn from the body, in degrees.
    pub head_yaw: f32,
    /// `xRot`: the head's pitch, in degrees.
    pub head_pitch: f32,
    /// `ageInTicks`.
    pub age: f32,
    /// `bodyRot`, in degrees.
    pub body_rot: f32,
    /// `deathTime`.
    pub death_time: f32,
    /// `scale`.
    pub scale: f32,
    /// Whether it crouches (`Pose.CROUCHING`).
    pub crouching: bool,
}

impl PoseInput {
    /// The animation inputs of one living draw, as `setupAnim` receives them.
    pub fn of(living: &LivingRenderState, age: f32) -> Self {
        Self {
            walk_position: living.walk_animation_pos,
            walk_speed: living.walk_animation_speed,
            head_yaw: living.y_rot,
            head_pitch: living.x_rot,
            age,
            body_rot: living.body_rot,
            death_time: living.death_time,
            scale: living.scale,
            crouching: living.pose == Pose::Crouching,
        }
    }
}

/// `LivingEntityRenderer.setupRotations`' death tip-over: `sqrt(min((deathTime - 1) / 20 * 1.6,
/// 1))`, the share of [`FLIP_DEGREES`] the body turns by.
pub fn death_turn(death_time: f32) -> f32 {
    if death_time <= 0.0 {
        return 0.0;
    }
    ((death_time - 1.0) / 20.0 * 1.6).max(0.0).sqrt().min(1.0)
}

/// `LivingEntityRenderer.render`'s frame, for a renderer that replaces the vanilla one: the pose
/// starts at the entity's feet, not turned, so the renderer turns it by the body's rotation and
/// scales it itself.
pub fn entity_frame(draw: &mut dyn BlockEntityDrawContext, input: &PoseInput) {
    draw.rotate_about([0.0, 1.0, 0.0], 180.0 - input.body_rot, [0.0; 3]);
    let turn = death_turn(input.death_time);
    if turn > 0.0 {
        draw.rotate_about([0.0, 0.0, 1.0], turn * FLIP_DEGREES, [0.0; 3]);
    }
    draw.scale([-1.0, -1.0, 1.0]);
    draw.scale([input.scale; 3]);
    draw.translate([0.0, -1.501, 0.0]);
}

/// The same frame for a layer, whose pose stack `render_living_pre` and `register_entity_layers`
/// lend at the entity's feet, turned with its body: the body's turn is already applied, and the
/// model-space turn and flips leave `(1, -1, -1)`, with the death tip turning the other way round
/// because the quarter turn about `+y` that it conjugates is gone.
pub fn layer_frame(draw: &mut dyn BlockEntityDrawContext, input: &PoseInput) {
    let turn = death_turn(input.death_time);
    if turn > 0.0 {
        draw.rotate_about([0.0, 0.0, 1.0], -turn * FLIP_DEGREES, [0.0; 3]);
    }
    draw.scale([1.0, -1.0, -1.0]);
    draw.scale([input.scale; 3]);
    draw.translate([0.0, -1.501, 0.0]);
}

/// `CreeperModel.setupAnim`: the head follows the look, and each leg swings
/// `cos(limbSwing * 0.6662 + phase) * 1.4 * limbSwingAmount`. `CreeperModel` binds its fields to the
/// opposite-side parts, so the left formulas drive the right legs and the reverse.
pub fn pose_creeper(model: &mut ModelPart, input: &PoseInput) {
    model.reset_all_poses();
    let mut parts = model.part_lookup_mut();
    if let Some(head) = parts.get_mut("head") {
        head.set_rotation(
            input.head_pitch.to_radians(),
            input.head_yaw.to_radians(),
            0.0,
        );
    }
    let swing = |phase: f32| {
        cos(f64::from(input.walk_position * WALK_STRIDE + phase)) * 1.4 * input.walk_speed
    };
    for (name, phase) in [
        ("left_hind_leg", 0.0),
        ("right_hind_leg", OPPOSITE),
        ("left_front_leg", OPPOSITE),
        ("right_front_leg", 0.0),
    ] {
        if let Some(leg) = parts.get_mut(name) {
            leg.x_rot = swing(phase);
        }
    }
}

/// `HumanoidModel.setupAnim` for an empty-handed standing baby: the head, the arms and legs'
/// walk swing, the legs' slight splay, the crouch offsets and the arms' bob. The attack swing, the
/// arm poses and the swim animation need frame inputs the render state does not carry yet.
pub fn pose_humanoid(model: &mut ModelPart, input: &PoseInput) {
    model.reset_all_poses();
    let mut parts = model.part_lookup_mut();
    if let Some(head) = parts.get_mut("head") {
        head.set_rotation(
            input.head_pitch.to_radians(),
            input.head_yaw.to_radians(),
            0.0,
        );
    }
    let (pos, speed) = (input.walk_position, input.walk_speed);
    let swing = |phase: f32| cos(f64::from(pos * WALK_STRIDE + phase));
    if let Some(arm) = parts.get_mut("right_arm") {
        arm.x_rot = swing(OPPOSITE) * 2.0 * speed * 0.5;
    }
    if let Some(arm) = parts.get_mut("left_arm") {
        arm.x_rot = swing(0.0) * 2.0 * speed * 0.5;
    }
    if let Some(leg) = parts.get_mut("right_leg") {
        leg.x_rot = swing(0.0) * 1.4 * speed;
        leg.y_rot = 0.005;
        leg.z_rot = 0.005;
    }
    if let Some(leg) = parts.get_mut("left_leg") {
        leg.x_rot = swing(OPPOSITE) * 1.4 * speed;
        leg.y_rot = -0.005;
        leg.z_rot = -0.005;
    }
    if input.crouching {
        // `HumanoidModel.setupAnim`'s crouch branch, in the model's texels.
        if let Some(body) = parts.get_mut("body") {
            body.x_rot = 0.5;
            body.y += 3.2;
        }
        for name in ["right_arm", "left_arm"] {
            if let Some(arm) = parts.get_mut(name) {
                arm.x_rot += 0.4;
                arm.y += 3.2;
            }
        }
        for name in ["right_leg", "left_leg"] {
            if let Some(leg) = parts.get_mut(name) {
                leg.z += 4.0;
            }
        }
        if let Some(head) = parts.get_mut("head") {
            head.y += 4.2;
        }
    }
    // `AnimationUtils.bobModelPart`: the arms bob out of step with each other.
    for (name, scale) in [("right_arm", 1.0), ("left_arm", -1.0)] {
        if let Some(arm) = parts.get_mut(name) {
            arm.z_rot += scale * (cos(f64::from(input.age * 0.09)) * 0.05 + 0.05);
            arm.x_rot += scale * sin(f64::from(input.age * 0.067)) * 0.05;
        }
    }
}

/// `EndermanModel.setupAnim` and `BabyEndermanModel.setupAnim`: the humanoid walk with the limbs'
/// turn damped and clamped, the arms down while it carries a block, and the creepy head shift.
///
/// The adult model opens the head by five texels when creepy (`head.y -= 5`, `hat.y += 5`); the
/// baby shrinks that by two (`head.y += 2`, `hat.y -= 2`, "Shrink how much the head opens"), so the
/// net shift is three texels.
pub fn pose_enderman(model: &mut ModelPart, input: &PoseInput, carrying: bool, creepy: bool) {
    pose_humanoid(model, input);
    let mut parts = model.part_lookup_mut();
    for name in ["right_arm", "left_arm", "right_leg", "left_leg"] {
        if let Some(part) = parts.get_mut(name) {
            part.x_rot = (part.x_rot * 0.5).clamp(-0.4, 0.4);
        }
    }
    if carrying {
        for (name, z) in [("right_arm", 0.05), ("left_arm", -0.05)] {
            if let Some(arm) = parts.get_mut(name) {
                arm.x_rot = -0.5;
                arm.z_rot = z;
            }
        }
    }
    if creepy {
        if let Some(head) = parts.get_mut("head") {
            head.y -= 5.0;
            head.y += 2.0;
        }
        if let Some(hat) = parts.get_mut("hat") {
            hat.y += 5.0;
            hat.y -= 2.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::models;

    fn input() -> PoseInput {
        PoseInput {
            walk_position: 0.0,
            walk_speed: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
            age: 0.0,
            body_rot: 0.0,
            death_time: 0.0,
            scale: 1.0,
            crouching: false,
        }
    }

    fn baked(baby: crate::BabyType) -> ModelPart {
        models::baby_layer(baby).bake_root()
    }

    fn rotation(model: &ModelPart, name: &str) -> [f32; 3] {
        let part = model.get_child(name).expect(name);
        [part.x_rot, part.y_rot, part.z_rot]
    }

    #[test]
    fn a_creepers_legs_swing_opposite_each_other_and_its_head_follows_the_look() {
        let mut model = baked(crate::BabyType::Creeper);
        let mut frame = input();
        frame.walk_position = 1.0;
        frame.walk_speed = 1.0;
        frame.head_yaw = 90.0;
        frame.head_pitch = 30.0;
        pose_creeper(&mut model, &frame);
        let stride = cos(f64::from(1.0 * WALK_STRIDE)) * 1.4;
        let opposite = cos(f64::from(1.0 * WALK_STRIDE + OPPOSITE)) * 1.4;
        assert_eq!(
            rotation(&model, "head"),
            [30f32.to_radians(), 90f32.to_radians(), 0.0]
        );
        assert!((rotation(&model, "left_hind_leg")[0] - stride).abs() < 1e-6);
        assert!((rotation(&model, "right_hind_leg")[0] - opposite).abs() < 1e-6);
        assert!((rotation(&model, "left_front_leg")[0] - opposite).abs() < 1e-6);
        assert!((rotation(&model, "right_front_leg")[0] - stride).abs() < 1e-6);
    }

    #[test]
    fn a_humanoid_baby_walks_with_arms_opposite_the_legs_and_reposes_itself_each_frame() {
        let mut model = baked(crate::BabyType::Skeleton);
        let mut frame = input();
        frame.walk_position = 0.0;
        frame.walk_speed = 1.0;
        pose_humanoid(&mut model, &frame);
        // cos(0) = 1 on the left leg and right arm's opposite phase; cos(PI) = -1 elsewhere.
        assert!((rotation(&model, "right_arm")[0] + 1.0).abs() < 1e-6);
        assert!((rotation(&model, "left_arm")[0] - 1.0).abs() < 1e-6);
        assert!((rotation(&model, "right_leg")[0] - 1.4).abs() < 1e-6);
        assert!((rotation(&model, "left_leg")[0] + 1.4).abs() < 1e-6);
        // The legs' splay, as `HumanoidModel.setupAnim` sets it.
        assert_eq!(rotation(&model, "right_leg")[1], 0.005);
        assert_eq!(rotation(&model, "left_leg")[1], -0.005);

        // A second frame at rest takes the poses back to the bind pose before animating.
        pose_humanoid(&mut model, &input());
        assert_eq!(rotation(&model, "right_leg"), [0.0, 0.005, 0.005]);
        assert_eq!(model.get_child("head").expect("head").y, 17.0);
    }

    #[test]
    fn crouching_lowers_the_body_and_arms_as_humanoid_models_do() {
        let mut model = baked(crate::BabyType::Skeleton);
        let mut frame = input();
        frame.crouching = true;
        pose_humanoid(&mut model, &frame);
        let body = model.get_child("body").expect("body");
        assert_eq!(body.x_rot, 0.5);
        assert_eq!(body.y, 15.0 + 3.2);
        assert_eq!(model.get_child("head").expect("head").y, 17.0 + 4.2);
        let arm = model.get_child("right_arm").expect("arm");
        assert_eq!(arm.y, 17.0 + 3.2);
        assert!((arm.x_rot - 0.4).abs() < 1e-6);
    }

    #[test]
    fn a_carrying_enderman_holds_its_arms_down_and_a_creepy_one_shrinks_the_head_gap() {
        let mut model = baked(crate::BabyType::Enderman);
        let resting_head = model.get_child("head").expect("head").y;
        // `BabyEndermanModel.createBodyLayer` puts the hat under the head (`head.addOrReplaceChild
        // ("hat", ...)`), as vanilla's `EndermanModel` does.
        let resting_hat = model
            .get_child("head")
            .and_then(|head| head.get_child("hat"))
            .expect("the hat under the head")
            .y;
        pose_enderman(&mut model, &input(), true, true);
        let arm = model.get_child("right_arm").expect("arm");
        assert_eq!((arm.x_rot, arm.z_rot), (-0.5, 0.05));
        let left = model.get_child("left_arm").expect("left arm");
        assert_eq!((left.x_rot, left.z_rot), (-0.5, -0.05));
        // The adult's five-texel open, shrunk by the baby's two.
        assert_eq!(model.get_child("head").expect("head").y, resting_head - 3.0);
        assert_eq!(
            model
                .get_child("head")
                .and_then(|head| head.get_child("hat"))
                .expect("the hat under the head")
                .y,
            resting_hat + 3.0
        );
    }

    #[test]
    fn an_endermans_limb_turn_is_halved_and_clamped_to_vanillas_range() {
        let mut model = baked(crate::BabyType::Enderman);
        let mut frame = input();
        // A very fast walk swings a humanoid leg by 1.4 radians; the enderman keeps it in
        // -0.4..=0.4 after halving.
        frame.walk_speed = 4.0;
        frame.walk_position = 0.0;
        pose_enderman(&mut model, &frame, false, false);
        let leg = model.get_child("right_leg").expect("right leg");
        assert_eq!(leg.x_rot, 0.4);
        let left = model.get_child("left_leg").expect("left leg");
        assert_eq!(left.x_rot, -0.4);
    }

    #[test]
    fn the_death_turn_reaches_a_quarter_turn_after_twenty_ticks() {
        assert_eq!(death_turn(0.0), 0.0);
        assert_eq!(death_turn(1.0), 0.0);
        // (21 - 1) / 20 * 1.6 = 1.6, whose root is past 1 and clamps to 1: a full flip.
        assert_eq!(death_turn(21.0), 1.0);
        assert!(death_turn(11.0) > 0.0 && death_turn(11.0) < 1.0);
    }
}
