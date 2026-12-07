// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `mekanism.client.pip`: the two pictures-in-picture Mekanism draws inside a GUI.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `CompassPiP` | [`CompassPiP`]: the tilted ring of four cardinal letters over the compass sprite |
//! | `RobitSkinPreviewPiP` | [`RobitSkinPreviewPiP`]: the tilted Robit preview and its box |
//!
//! A picture-in-picture renderer draws into its own texture and the GUI composites it. Vanilla's
//! renderer classes are not the mod API's surface, so what is here is the layout each one applies:
//! the translates, scales, turns and text origins, and the state box the compositor is given
//! (`PictureInPictureRenderState`). The wiring that draws them is `PORTING.md`'s LATER note.
//!
//! ## The compass's turns
//!
//! Vanilla's pose stack applies the *last* turn first to the vertices, so the letters end up on a
//! ring seen at a third of π from above: the stack is tilted back by `XN π/3`, turned by the
//! compass's own angle about `ZP`, and then each letter is pushed out along `-y`, turned back by
//! `ZN (angle + shift)` so it stays upright on screen, and drawn.

use mod_api::mth;
use std::f32::consts::PI;

/// The compass picture's edge, in GUI pixels (`CompassPiP.State.SIZE`).
pub const COMPASS_SIZE: i32 = 250;
/// The centre the compass draws from: `poseStack.translate(50, 50, 0)`.
pub const COMPASS_CENTRE: f32 = 50.0;
/// The coordinate readout's scale: `poseStack.scale(0.7F, 0.7F, 0.7F)`.
pub const COMPASS_TEXT_SCALE: f32 = 0.7;
/// Where the coordinate readout sits inside the scaled pose: `-4` above the centre.
pub const COMPASS_TEXT_Y: f32 = -4.0;
/// The compass sprite's edge: the quad runs from `0` to `100` in both axes.
pub const COMPASS_SPRITE_SIZE: f32 = 100.0;
/// The ring's radius: `poseStack.translate(0, -50, 0)` for each letter.
pub const COMPASS_RING_RADIUS: f32 = 50.0;
/// The ring's tilt: `ONE_THIRD_PI = (float) (Math.PI / 3)`.
pub const COMPASS_TILT: f32 = PI / 3.0;
/// A cardinal letter's own width, used to centre it: `submitText(..., -2.5F, -4, ...)`.
pub const CARDINAL_TEXT_HALF_WIDTH: f32 = 2.5;
/// A cardinal letter's baseline offset, as the coordinates' (`-4`).
pub const CARDINAL_TEXT_Y: f32 = -4.0;
/// The compass sprite (`Mekanism.rl("hud/compass")`), in the GUI atlas.
pub const COMPASS_SPRITE: &str = "mekanism:hud/compass";

/// A cardinal point of the compass: its language key and the angle it is placed at
/// (`CompassPiP.renderToTexture`'s four `rotateStr` calls).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cardinal {
    /// The language key of the short name (`direction.mekanism.north.short`).
    pub lang_key: &'static str,
    /// The letter's place on the ring, in radians.
    pub shift: f32,
}

/// A cardinal's placement, in pose-stack terms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardinalPlacement {
    /// The `ZP` turn before `translate(0, -50, 0)`.
    pub shift: f32,
    /// The `y` translate that pushes the letter onto the ring.
    pub translate: [f32; 2],
    /// The `ZN` turn after the translate, which keeps the glyph upright: `-(angle + shift)`.
    pub upright_turn: f32,
    /// The text's origin inside the letter's own pose.
    pub text_origin: [f32; 2],
}

/// The four cardinals in `renderToTexture`'s order: north at 0, east at `HALF_PI`, south at `PI`,
/// west at `-HALF_PI`.
pub fn cardinals() -> [Cardinal; 4] {
    [
        Cardinal {
            lang_key: "direction.mekanism.north.short",
            shift: 0.0,
        },
        Cardinal {
            lang_key: "direction.mekanism.east.short",
            shift: std::f32::consts::FRAC_PI_2,
        },
        Cardinal {
            lang_key: "direction.mekanism.south.short",
            shift: PI,
        },
        Cardinal {
            lang_key: "direction.mekanism.west.short",
            shift: -std::f32::consts::FRAC_PI_2,
        },
    ]
}

/// `CompassPiP.rotateStr`'s pose for a cardinal at `angle`.
pub fn cardinal_placement(cardinal: Cardinal, angle: f32) -> CardinalPlacement {
    CardinalPlacement {
        shift: cardinal.shift,
        translate: [0.0, -COMPASS_RING_RADIUS],
        upright_turn: -(angle + cardinal.shift),
        text_origin: [-CARDINAL_TEXT_HALF_WIDTH, CARDINAL_TEXT_Y],
    }
}

/// The coordinates' text origin: centred on the glyph width at the readout's drop
/// (`-font.width(coords) / 2F, -4`).
pub fn coords_origin(text_width: f32) -> [f32; 2] {
    [-text_width / 2.0, COMPASS_TEXT_Y]
}

/// `CompassPiP.getTranslateY(height, guiScale)`: the picture is centred vertically.
pub fn compass_translate_y(height: i32) -> f32 {
    height as f32 / 2.0
}

/// The compass sprite's quad in the compass's own pose: `(0, 0)` to `(100, 100)`.
pub fn compass_sprite_bounds() -> [f32; 4] {
    [0.0, 0.0, COMPASS_SPRITE_SIZE, COMPASS_SPRITE_SIZE]
}

/// The compass state's box: a `250 × 250` picture from the GUI's origin.
pub const fn compass_state_bounds() -> [i32; 4] {
    [0, 0, COMPASS_SIZE, COMPASS_SIZE]
}

/// The ring's tilt as a `Direction::XN` turn up to `PITCH`, kept beside [`COMPASS_TILT`] so the
/// caller applies it to the pose rather than to the letters.
pub const COMPASS_PITCH_FROM_FACE: f32 = COMPASS_TILT;

/// `RobitSkinPreviewPiP`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RobitSkinPreviewPiP;

impl RobitSkinPreviewPiP {
    /// The turn the preview applies before the skin's own rotation: `rotate(ZP, Mth.PI)`, so the
    /// Robit faces the viewer.
    pub const FACE_VIEWER: f32 = PI;

    /// The point the skin's rotation turns about: `rotateAround(rotation, 0.5F, 0.0F, 0.5F)`.
    pub const ROTATION_PIVOT: [f32; 3] = [0.5, 0.0, 0.5];

    /// `getTranslateY(height, guiScale)`: four fifths of the way down the GUI.
    pub fn translate_y(height: i32) -> f32 {
        0.8 * height as f32
    }

    /// The state's box: `x1 = x0 + 2 * size`, `y1 = y0 + size` — twice as wide as it is tall.
    pub fn state_bounds(x0: i32, y0: i32, size: i32) -> [i32; 4] {
        [x0, y0, x0 + 2 * size, y0 + size]
    }
}

/// The compass's ring angle for a player's yaw in degrees, in radians.
///
/// `HUDRenderer` passes the player's yaw's negative, and the compass's `State` carries it as
/// `angle`; this is the conversion the GUI half does before the pose stack sees it.
pub fn compass_angle(yaw_degrees: f32) -> f32 {
    -yaw_degrees * mth::DEG_TO_RAD
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_compass_ring_holds_four_letters_a_quarter_turn_apart() {
        let placed = cardinals();
        assert_eq!(placed[0].lang_key, "direction.mekanism.north.short");
        assert_eq!(placed[1].lang_key, "direction.mekanism.east.short");
        assert_eq!(placed[2].lang_key, "direction.mekanism.south.short");
        assert_eq!(placed[3].lang_key, "direction.mekanism.west.short");
        assert_eq!(placed[0].shift, 0.0);
        assert!((placed[1].shift - std::f32::consts::FRAC_PI_2).abs() < 1.0e-6);
        assert!((placed[2].shift - PI).abs() < 1.0e-6);
        assert!((placed[3].shift + std::f32::consts::FRAC_PI_2).abs() < 1.0e-5);
    }

    #[test]
    fn a_letter_is_pushed_out_along_the_ring_and_turned_upright() {
        let north = cardinals()[0];
        let placement = cardinal_placement(north, 0.5);
        assert_eq!(placement.translate, [0.0, -50.0]);
        assert!((placement.upright_turn + 0.5).abs() < 1.0e-6);
        assert_eq!(placement.text_origin, [-2.5, -4.0]);
        // East, with the compass turned: the letter is turned back by angle + its own shift.
        let east = cardinals()[1];
        let placement = cardinal_placement(east, 0.25);
        assert!((placement.upright_turn + (0.25 + std::f32::consts::FRAC_PI_2)).abs() < 1.0e-6);
    }

    #[test]
    fn the_ring_is_tilted_a_third_of_pi() {
        // `(float) (Math.PI / 3)`, in Java's float precision.
        assert!((COMPASS_TILT - std::f32::consts::FRAC_PI_3).abs() < 1.0e-6);
    }

    #[test]
    fn the_coordinates_are_centred_and_the_compass_is_mid_screen() {
        assert_eq!(coords_origin(24.0), [-12.0, -4.0]);
        assert_eq!(compass_translate_y(240), 120.0);
        assert_eq!(compass_translate_y(721), 360.5);
        assert_eq!(compass_state_bounds(), [0, 0, 250, 250]);
        assert_eq!(compass_sprite_bounds(), [0.0, 0.0, 100.0, 100.0]);
    }

    #[test]
    fn the_compass_turn_is_the_negative_of_the_players_yaw() {
        // `Mth.DEG_TO_RAD` is float: 90° is exactly HALF_PI's neighbour, and 180° is -PI.
        assert!((compass_angle(-90.0) - std::f32::consts::FRAC_PI_2).abs() < 1.0e-5);
        assert!((compass_angle(180.0) + PI).abs() < 1.0e-5);
        assert_eq!(compass_angle(0.0), 0.0);
    }

    #[test]
    fn the_robit_preview_is_twice_as_wide_as_it_is_tall_and_sits_low() {
        assert_eq!(
            RobitSkinPreviewPiP::state_bounds(10, 20, 16),
            [10, 20, 42, 36]
        );
        assert_eq!(RobitSkinPreviewPiP::translate_y(240), 192.0);
        assert_eq!(RobitSkinPreviewPiP::translate_y(0), 0.0);
        // It faces the viewer and turns about the block's middle.
        assert!((RobitSkinPreviewPiP::FACE_VIEWER - PI).abs() < 1.0e-6);
        assert_eq!(RobitSkinPreviewPiP::ROTATION_PIVOT, [0.5, 0.0, 0.5]);
    }
}
