// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Where each piece of the MekaSuit's model goes (`MekaSuitArmor.ModelPos`) and how the suit's item
//! pieces are posed (`ChestArmor`, `FreeRunnerArmor`).
//!
//! The suit is not a humanoid model: one OBJ holds every piece by name, and each piece is drawn
//! under the pose of the limb whose name it carries — `helmet_head_center1` under the head,
//! `chest_left_arm_brace1` under the left arm, `boots_right_leg_plate1` under the right leg. Vanilla
//! hands the armour layer a `HumanoidModel` part's pose (`ModelPart.translateAndRotate`); the mod API
//! hands a layer a [`FrameModel`](mod_api::FrameModel) whose part poses it can read, so [`ModelPos`]
//! says which part to follow and what to add after it.
//!
//! # The numbers
//!
//! Every offset is Java's `float`: `BASE_TRANSLATION` is `(-1, 0.5, 0)`, the arms add
//! `(±0.3125, -0.125, 0)` and the legs `(±0.125, -0.75, 0)`, which is how a model built in Blockbench
//! texels lines up with a humanoid model's own frame. The baby scales and the wing spread are the
//! same floats: `scaleBaby` and `translateWings`.

use mod_api::FrameModel;

/// The part of the suit's model a piece belongs to (`MekaSuitArmor.ModelPos`).
///
/// The order is Mekanism's, and it decides which piece a name with more than one keyword belongs to:
/// `get` takes the first match, so `jetpack_body_left_wing` is a body piece, not a left wing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ModelPos {
    Head,
    Body,
    LeftArm,
    RightArm,
    LeftLeg,
    RightLeg,
    LeftWing,
    RightWing,
}

impl ModelPos {
    /// `ModelPos.VALUES`, in Mekanism's order.
    pub const ALL: [Self; 8] = [
        Self::Head,
        Self::Body,
        Self::LeftArm,
        Self::RightArm,
        Self::LeftLeg,
        Self::RightLeg,
        Self::LeftWing,
        Self::RightWing,
    ];

    /// Its index in [`Self::ALL`].
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The keyword a part name carries for this position (`ModelPos`'s `modelSpec`).
    pub const fn keyword(self) -> &'static str {
        match self {
            Self::Head => "head",
            Self::Body => "body",
            Self::LeftArm => "left_arm",
            Self::RightArm => "right_arm",
            Self::LeftLeg => "left_leg",
            Self::RightLeg => "right_leg",
            Self::LeftWing => "left_wing",
            Self::RightWing => "right_wing",
        }
    }

    /// `ModelPos.contains`: whether a part name belongs to this position.
    pub fn contains(self, name: &str) -> bool {
        name.contains(self.keyword())
    }

    /// `ModelPos.get(name)`: the position a part name belongs to, or `None` when no keyword is in it.
    ///
    /// A name is lowercased first, as Mekanism does (`toLowerCase(Locale.ROOT)`).
    pub fn get(name: &str) -> Option<Self> {
        let lower = name.to_ascii_lowercase();
        Self::ALL.into_iter().find(|pos| pos.contains(&lower))
    }

    /// `ModelPos.translateModel`: what the model is moved by after its part's pose, in blocks.
    pub fn translation(self) -> [f32; 3] {
        const BASE: [f32; 3] = [-1.0, 0.5, 0.0];
        match self {
            Self::Head | Self::Body | Self::LeftWing | Self::RightWing => BASE,
            Self::LeftArm => [-1.3125, 0.375, 0.0],
            Self::RightArm => [-0.6875, 0.375, 0.0],
            Self::LeftLeg => [-1.125, -0.25, 0.0],
            Self::RightLeg => [-0.875, -0.25, 0.0],
        }
    }

    /// `ModelPos.scaleBaby`: the scale and offset a baby's suit takes, or `None` for the helmet,
    /// which is not rescaled (`if (this != HEAD) poseStack.scale(...)`).
    ///
    /// `age_scale` is the frame's `LivingRenderState::age_scale`, `0.5` for a baby.
    pub fn baby_transform(self, age_scale: f32) -> Option<([f32; 3], [f32; 3])> {
        if self == Self::Head {
            return None;
        }
        let offset = match self {
            Self::Body => [0.0, -0.55, 0.0],
            Self::LeftArm | Self::LeftWing => [-0.15625, 0.0, 0.0],
            Self::RightArm | Self::RightWing => [0.15625, 0.0, 0.0],
            Self::LeftLeg => [-0.0625, -0.25, 0.0],
            Self::RightLeg => [0.0625, -0.25, 0.0],
            // The helmet returned above.
            Self::Head => unreachable!(),
        };
        Some(([age_scale; 3], offset))
    }

    /// `ModelPos.translateWings`: the wing's offset and turns, from the frame's wing scale
    /// (`WING_SCALE`, the elytra's spread, `0` to `1`).
    ///
    /// The right wing mirrors the left: its x offset and both turns are negated, so the pair spreads
    /// symmetrically. The offset is in texels, which [`WingPose::translation`] divides by sixteen.
    pub fn wing_pose(self, scale: f32) -> Option<WingPose> {
        if !matches!(self, Self::LeftWing | Self::RightWing) {
            return None;
        }
        const EXPANDED_WING_X: f32 = 1.0;
        const EXPANDED_WING_Y: f32 = -2.5;
        const EXPANDED_WING_Z: f32 = 5.0;
        const EXPANDED_WING_Y_ROT: f32 = 45.0;
        const EXPANDED_WING_Z_ROT: f32 = 25.0;
        let mut x = EXPANDED_WING_X * scale;
        let y = EXPANDED_WING_Y * scale;
        let z = EXPANDED_WING_Z * scale;
        let mut y_rot = EXPANDED_WING_Y_ROT * scale;
        let mut z_rot = EXPANDED_WING_Z_ROT * scale;
        if self == Self::RightWing {
            x = -x;
            y_rot = -y_rot;
            z_rot = -z_rot;
        }
        Some(WingPose {
            translation: [x / 16.0, y / 16.0, z / 16.0],
            y_degrees: y_rot,
            z_degrees: z_rot,
        })
    }

    /// The name of the vanilla model part this position follows (`ModelPos.translate`).
    ///
    /// `MinecraftModel` names are the humanoid model's: `head`, `body`, `left_arm`, `right_arm`,
    /// `left_leg`, `right_leg`. Both wings follow the body.
    pub const fn part_name(self) -> &'static str {
        match self {
            Self::Head => "head",
            Self::Body | Self::LeftWing | Self::RightWing => "body",
            Self::LeftArm => "left_arm",
            Self::RightArm => "right_arm",
            Self::LeftLeg => "left_leg",
            Self::RightLeg => "right_leg",
        }
    }

    /// The pose of this position in a posed body, or `None` when the body has no such part.
    ///
    /// For a wing this is the body's pose: the wing's own spread is [`Self::wing_pose`], added after
    /// it.
    pub fn part_pose(self, body: &dyn FrameModel) -> Option<mod_api::PartPose> {
        body.part(self.part_name()).map(|part| part.pose())
    }
}

/// A wing's spread (`ModelPos.translateWings`), measured from the body's pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WingPose {
    /// The offset in blocks, already divided by sixteen.
    pub translation: [f32; 3],
    /// The turn about the y axis, in degrees (`Axis.YP`).
    pub y_degrees: f32,
    /// The turn about the z axis, in degrees (`Axis.ZP`).
    pub z_degrees: f32,
}

impl WingPose {
    /// The spread of a fully opened wing pair (`scale` 1): the elytra's own pose.
    pub const OPEN: Self = Self {
        translation: [1.0 / 16.0, -2.5 / 16.0, 5.0 / 16.0],
        y_degrees: 45.0,
        z_degrees: 25.0,
    };
}

/// The pose `ChestArmor` gives a jetpack or a scuba tank (`ChestArmor.render`).
///
/// Both hang off the body: a grown wearer's jetpack sits `0.3` up and `0.145` forward, a scuba tank
/// `0.41` up and `0.28` forward, both turned over (`scale(1.02, -1.02, -1.02)` and
/// `scale(1, -1, -1)` respectively). A baby's shifts by `-0.05` instead the grown `0.3`/`0.41` and
/// takes the frame's age scale first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChestItemPose {
    pub translation: [f32; 3],
    pub scale: [f32; 3],
}

/// `ChestArmor.JETPACK`'s pose on a grown wearer.
pub const JETPACK_POSE: ChestItemPose = ChestItemPose {
    translation: [0.0, 0.3, 0.145],
    scale: [1.02, -1.02, -1.02],
};

/// `ChestArmor.SCUBA_TANK`'s pose on a grown wearer.
pub const SCUBA_TANK_POSE: ChestItemPose = ChestItemPose {
    translation: [0.0, 0.41, 0.28],
    scale: [1.0, -1.0, -1.0],
};

/// The pose of a chest item on a wearer: a jetpack's or a scuba tank's, on a grown wearer or a baby
/// (`ChestArmor.render`, `ChestArmor.java:39-55`).
///
/// A baby's item is scaled by the frame's age scale, and only the jetpack shifts `-0.05` up;
/// a baby's scuba tank keeps `y = 0` (`if (jetpack) { poseStack.translate(0, -0.05, 0); }`).
/// Both translations come *after* the scale in the pose stack, so they are scaled too.
pub fn chest_item_pose(jetpack: bool, is_baby: bool, age_scale: f32) -> ChestItemPose {
    let grown = if jetpack {
        JETPACK_POSE
    } else {
        SCUBA_TANK_POSE
    };
    if is_baby {
        let y = if jetpack { -0.05 } else { 0.0 };
        let scale = [
            age_scale * grown.scale[0],
            age_scale * grown.scale[1],
            age_scale * grown.scale[2],
        ];
        return ChestItemPose {
            translation: [0.0, y * age_scale, grown.translation[2] * age_scale],
            scale,
        };
    }
    let y = if jetpack { 0.3 } else { 0.41 };
    ChestItemPose {
        translation: [0.0, y, grown.translation[2]],
        scale: grown.scale,
    }
}

/// The pose one free-runner boot takes on a leg (`FreeRunnerArmor.applyTransforms`).
///
/// The boot moves to `(xo, 1, 0.525)` after the leg's own pose and is flipped by
/// `scale(1.02, -1.02, -1.02)`; a baby's is scaled by the frame's age scale and moved `-0.2` down
/// first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FreeRunnerPose {
    pub translation: [f32; 3],
    pub scale: [f32; 3],
}

/// Which leg a free-runner boot is drawn on: the x offset `FreeRunnerArmor.render` passes
/// (`-0.65` for the left, `-0.375` for the right).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FreeRunnerLeg {
    Left,
    Right,
}

impl FreeRunnerLeg {
    /// `applyTransforms`' `xo`.
    pub const fn x_offset(self) -> f32 {
        match self {
            Self::Left => -0.65,
            Self::Right => -0.375,
        }
    }
}

/// The pose a free-runner boot takes (`FreeRunnerArmor.applyTransforms`).
///
/// A baby's boot is scaled by the frame's age scale and moved `-0.2` down *before* the boot's own
/// `(xo, 1, 0.525)` shift, so both shifts are scaled: a half-size wearer's boot lands at
/// `(xo / 2, 0.4, 0.2625)`.
pub fn free_runner_pose(leg: FreeRunnerLeg, is_baby: bool, age_scale: f32) -> FreeRunnerPose {
    if is_baby {
        let down = 1.0 - 0.2;
        return FreeRunnerPose {
            translation: [
                leg.x_offset() * age_scale,
                down * age_scale,
                0.525 * age_scale,
            ],
            scale: [1.02 * age_scale, -1.02 * age_scale, -1.02 * age_scale],
        };
    }
    FreeRunnerPose {
        translation: [leg.x_offset(), 1.0, 0.525],
        scale: [1.02, -1.02, -1.02],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_belongs_to_the_first_position_whose_keyword_it_carries() {
        assert_eq!(ModelPos::get("helmet_head_center1"), Some(ModelPos::Head));
        assert_eq!(ModelPos::get("chest_body_plate1"), Some(ModelPos::Body));
        assert_eq!(
            ModelPos::get("chest_left_arm_finger1"),
            Some(ModelPos::LeftArm)
        );
        assert_eq!(
            ModelPos::get("leggings_right_leg_led1"),
            Some(ModelPos::RightLeg)
        );
        assert_eq!(
            ModelPos::get("boots_left_leg_plate1"),
            Some(ModelPos::LeftLeg)
        );
        // `body` comes before `left_wing` in Mekanism's order, so a jetpack's wing is a body piece.
        assert_eq!(
            ModelPos::get("jetpack_body_left_wing"),
            Some(ModelPos::Body)
        );
        assert_eq!(
            ModelPos::get("elytra_left_wing_base"),
            Some(ModelPos::LeftWing)
        );
        // Names are lowercased before matching.
        assert_eq!(ModelPos::get("HELMET_HEAD_MAIN"), Some(ModelPos::Head));
        assert_eq!(ModelPos::get("nothing_at_all"), None);
    }

    #[test]
    fn every_piece_of_the_suit_finds_a_position() {
        // Every part of `entity/mekasuit.obj` carries one of the eight keywords.
        for name in crate::armor::parts::MEKASUIT {
            assert!(
                ModelPos::get(name).is_some(),
                "{name} belongs to no position, which Mekanism logs as an invalid part"
            );
        }
    }

    #[test]
    fn the_arm_and_leg_offsets_are_blockbench_texels() {
        assert_eq!(ModelPos::Head.translation(), [-1.0, 0.5, 0.0]);
        assert_eq!(ModelPos::Body.translation(), [-1.0, 0.5, 0.0]);
        assert_eq!(ModelPos::LeftArm.translation(), [-1.3125, 0.375, 0.0]);
        assert_eq!(ModelPos::RightArm.translation(), [-0.6875, 0.375, 0.0]);
        assert_eq!(ModelPos::LeftLeg.translation(), [-1.125, -0.25, 0.0]);
        assert_eq!(ModelPos::RightLeg.translation(), [-0.875, -0.25, 0.0]);
        // The wings take the base translation; their spread is added after it.
        assert_eq!(
            ModelPos::LeftWing.translation(),
            ModelPos::Head.translation()
        );
        assert_eq!(
            ModelPos::RightWing.translation(),
            ModelPos::Head.translation()
        );
    }

    #[test]
    fn a_babys_helmet_is_the_one_piece_that_is_not_rescaled() {
        assert_eq!(ModelPos::Head.baby_transform(0.5), None);
        assert_eq!(
            ModelPos::Body.baby_transform(0.5),
            Some(([0.5; 3], [0.0, -0.55, 0.0]))
        );
        assert_eq!(
            ModelPos::LeftArm.baby_transform(0.5),
            Some(([0.5; 3], [-0.15625, 0.0, 0.0]))
        );
        assert_eq!(
            ModelPos::RightLeg.baby_transform(0.5),
            Some(([0.5; 3], [0.0625, -0.25, 0.0]))
        );
        // A wing takes its arm's offset.
        assert_eq!(
            ModelPos::LeftWing.baby_transform(0.5),
            ModelPos::LeftArm.baby_transform(0.5)
        );
    }

    #[test]
    fn the_wings_spread_symmetrically() {
        let left = ModelPos::LeftWing.wing_pose(1.0).unwrap();
        assert_eq!(left, WingPose::OPEN);
        let right = ModelPos::RightWing.wing_pose(1.0).unwrap();
        assert_eq!(right.translation, [-1.0 / 16.0, -2.5 / 16.0, 5.0 / 16.0]);
        assert_eq!(right.y_degrees, -45.0);
        assert_eq!(right.z_degrees, -25.0);
        // Half open is half of everything, including the turns.
        let half = ModelPos::LeftWing.wing_pose(0.5).unwrap();
        assert_eq!(half.translation, [0.5 / 16.0, -1.25 / 16.0, 2.5 / 16.0]);
        assert_eq!(half.y_degrees, 22.5);
        assert_eq!(half.z_degrees, 12.5);
        // Folded wings do not turn at all.
        assert_eq!(
            ModelPos::LeftWing.wing_pose(0.0).unwrap(),
            WingPose {
                translation: [0.0, 0.0, 0.0],
                y_degrees: 0.0,
                z_degrees: 0.0
            }
        );
        assert_eq!(ModelPos::Body.wing_pose(1.0), None);
    }

    #[test]
    fn a_jetpack_hangs_off_the_body_more_than_a_scuba_tank() {
        assert_eq!(chest_item_pose(true, false, 1.0), JETPACK_POSE);
        assert_eq!(chest_item_pose(false, false, 1.0), SCUBA_TANK_POSE);
        // A baby's item is scaled by the age scale and sits 0.05 up, not 0.3 or 0.41; the shift is
        // in the scaled space, so it halves with the wearer.
        let baby = chest_item_pose(true, true, 0.5);
        assert_eq!(baby.translation, [0.0, -0.025, 0.0725]);
        assert_eq!(baby.scale, [0.51, -0.51, -0.51]);
        let baby_tank = chest_item_pose(false, true, 0.5);
        assert_eq!(baby_tank.translation, [0.0, 0.0, 0.14]);
        assert_eq!(baby_tank.scale, [0.5, -0.5, -0.5]);
    }

    #[test]
    fn the_free_runner_boots_sit_at_their_own_x_offsets() {
        assert_eq!(FreeRunnerLeg::Left.x_offset(), -0.65);
        assert_eq!(FreeRunnerLeg::Right.x_offset(), -0.375);
        let left = free_runner_pose(FreeRunnerLeg::Left, false, 1.0);
        assert_eq!(left.translation, [-0.65, 1.0, 0.525]);
        assert_eq!(left.scale, [1.02, -1.02, -1.02]);
        // A baby's is moved 0.2 down and then scaled, so every part of the shift halves.
        let baby = free_runner_pose(FreeRunnerLeg::Right, true, 0.5);
        assert_eq!(baby.translation, [-0.1875, 0.4, 0.2625]);
        assert_eq!(baby.scale, [0.51, -0.51, -0.51]);
    }
}
