// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Item decorations and the item halves of the block renderers (`client/render/item`): the little
//! bars under an item's icon, the item's own tier icon, and the spinning core of an energy cube in
//! the inventory.
//!
//! # The bars
//!
//! A Mekanism item with contents shows them as vanilla's durability bar does — a two-pixel bar along
//! the icon's bottom edge, one bar per kind of content, stacked upwards ([`bar_rects`]). An item with
//! several tanks cycles which one it shows once a second ([`display_tank`]), so a MekaSuit with
//! several fluid tanks does not need several bars.
//!
//! # The energy cube
//!
//! A cube in an inventory spins its core and tints it with the cube's tier, faded by how full it is
//! ([`CubeState`]). The numbers are `RenderEnergyCube`'s: four times the tick count a turn, a fortieth
//! of a block of bob, and a tilt about the cube's own diagonal.
//!
//! # What is left to the engine
//!
//! The block model an item shows is a block model (`FoilableBlockModelRenderState` adds vanilla's
//! enchantment glint to a block model's submit); the mod API draws an item stack with its own glint,
//! so an energy cube or a tank in a special model renderer is `draw.item`-equivalent geometry the
//! renderer submits itself. The glint render types are vanilla's, not Mekanism's.

pub mod component_item;
pub mod energy_cube;
pub mod qio_drive_array;

pub use component_item::{
    COMPONENT_ITEM_MODEL_ID, ComponentItemModelCache, ComponentItemModelSpec,
};
pub use energy_cube::{
    DEFAULT_LED_LIT_UV_SHIFT, ENERGY_CUBE_LOADER_ID, ENERGY_CUBE_MODEL_ID, ENERGY_CUBE_SPECIAL_ID,
    EnergyCubeBaseGeometry, EnergyCubeCacheKey, EnergyCubeSideState, core_pose_matrix,
    make_lit_led_element,
};
pub use qio_drive_array::{
    DRIVE_PLACEMENTS, QIO_DRIVE_BLOCKSTATE_MODEL_ID, QIO_DRIVE_ITEM_MODEL_ID, QIO_DRIVE_SLOTS,
    QioDriveLedStatus, QioDriveSlotMetadata, QioDriveVariantModel, QioDriveVariantSet,
    compute_drive_status, pack_drive_status, unpack_drive_status,
};

use mod_api::BlockEntityDrawContext;

use crate::colour;

/// Vanilla `Item.MAX_BAR_WIDTH`: how wide an item's bar is (`13`).
pub const MAX_BAR_WIDTH: f32 = 13.0;

/// Where a bar's backing and its fill go: `[x, y, w, h]` each (`GenericBarDecorator.renderBar`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarRects {
    pub backing: [f32; 4],
    pub fill: [f32; 4],
}

/// `StorageUtils.getBarWidth(ratio)`: `clamp(round(13 * ratio), 0, 13)`.
pub fn bar_width(ratio: f64) -> f32 {
    (MAX_BAR_WIDTH as f64 * ratio)
        .round()
        .clamp(0.0, MAX_BAR_WIDTH as f64) as f32
}

/// The rectangles of one bar at `x, y` (`GenericBarDecorator.renderBar`).
///
/// A horizontal bar runs along the icon's bottom edge: a black backing two pixels tall on the first
/// bar and one on the ones above it, with the fill's width from [`bar_width`]. A vertical bar runs up
/// the icon's right edge instead, its fill growing up from the bottom.
pub fn bar_rects(
    x: f32,
    y: f32,
    horizontal: bool,
    amount: u64,
    capacity: u64,
    is_first_bar: bool,
) -> BarRects {
    let ratio = if capacity == 0 {
        0.0
    } else {
        amount as f64 / capacity as f64
    };
    let size = bar_width(ratio);
    if horizontal {
        BarRects {
            backing: [
                x + 2.0,
                y,
                MAX_BAR_WIDTH,
                if is_first_bar { 2.0 } else { 1.0 },
            ],
            fill: [x + 2.0, y, size, 1.0],
        }
    } else {
        BarRects {
            backing: [x, y + 2.0, 2.0, MAX_BAR_WIDTH],
            fill: [x, y + 2.0 + MAX_BAR_WIDTH - size, 1.0, size],
        }
    }
}

/// Where the next bar goes after one is drawn (`GenericBarDecorator.render`): one pixel up for a
/// horizontal bar, one pixel right for a vertical one.
pub fn next_bar_offset(x: f32, y: f32, horizontal: bool) -> [f32; 2] {
    if horizontal {
        [x, y - 1.0]
    } else {
        [x + 1.0, y]
    }
}

/// Where the first bar starts, from the item's own `x, y` (`render`): twelve pixels down.
pub const BAR_FIRST_OFFSET: f32 = 12.0;

/// The bar's colour: `ARGB.opaque(color)`, so a tank's own colour keeps its alpha out.
pub fn opaque(color: u32) -> u32 {
    color | 0xFF00_0000
}

/// The tank whose bar a decorated item shows (`GenericBarDecorator.getDisplayTank`).
///
/// One tank shows itself, none shows nothing, and several cycle once a second so that one bar can
/// stand for all of them.
pub fn display_tank(tanks: usize, gui_ticks: i64) -> Option<usize> {
    match tanks {
        0 => None,
        1 => Some(0),
        _ => {
            let index = (gui_ticks / crate::lib_render::TICKS_PER_SECOND) as usize % tanks;
            Some(index)
        }
    }
}

/// The tank a MekaSuit's bar shows (`MekaSuitBarDecorator.getDisplayTank`): only the tanks that accept
/// the item's own stack are eligible, and several cycle as above.
///
/// `supporting` is, per tank, whether it accepts the item. Returns `None` when no tank does or there
/// are none.
pub fn suit_display_tank(supporting: &[bool], tanks: usize, gui_ticks: i64) -> Option<usize> {
    if tanks == 0 {
        return None;
    }
    if tanks > 1 && tanks == supporting.len() {
        // Several tanks with their own specs: cycle the ones that accept the item.
        let eligible: Vec<usize> = supporting
            .iter()
            .enumerate()
            .filter(|(_, accepts)| **accepts)
            .map(|(index, _)| index)
            .collect();
        return match display_tank(eligible.len(), gui_ticks) {
            Some(display) => eligible.get(display).copied(),
            None => None,
        };
    }
    // Otherwise the first tank that accepts it.
    supporting.iter().position(|accepts| *accepts)
}

/// One frame of an energy cube drawn as an item (`RenderEnergyCubeItem.CubeState`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubeState {
    /// The core's tint, or `None` when the cube is empty and the core is not drawn.
    pub core_tint: Option<u32>,
    /// The frame's tick count (`RenderEnergyCubeItem.extractArgument`'s `ticks`).
    pub ticks: f32,
}

impl CubeState {
    /// Reads a cube's item state: the core is the tier's colour with its alpha as the stored energy's
    /// fraction, and it draws only when the cube holds something.
    ///
    /// `ratio` is `ContainerType.ENERGY.getRatio(stack)`, and `tier_colour` is the tier's packed
    /// colour.
    pub fn extract(ratio: f64, tier_colour: u32, ticks: f32) -> Self {
        Self {
            core_tint: (ratio > 0.0).then(|| tier_colour_with_alpha(tier_colour, ratio as f32)),
            ticks,
        }
    }

    /// The core's pose, applied in turn (`submit`): a fortieth of a block of bob on a 0.4-block core,
    /// four degrees a tick about `+y`, and a tilt about the cube's diagonal from 36 degrees.
    ///
    /// Each step is the caller's `draw` call; [`submit_core`] applies them.
    pub fn core_pose(&self) -> CorePose {
        let scaled_ticks = 4.0 * self.ticks;
        CorePose {
            translate: [0.5, 0.5, 0.5],
            scale: 0.4,
            // Java's `Math.sin(Math.toRadians(3 * ticks)) / 7`, in double before the cast.
            bob: ((f64::from(3.0 * self.ticks)).to_radians().sin() / 7.0) as f32,
            spin: scaled_ticks,
            tilt: 36.0 + scaled_ticks,
        }
    }
}

/// The colour a cube's core takes: the tier's colour with `ARGB.as8BitChannel(ratio)` as its alpha
/// (`tier.getBaseTier().getPackedColor(ARGB.as8BitChannel(energyRatio))`).
pub fn tier_colour_with_alpha(tier_colour: u32, ratio: f32) -> u32 {
    (colour::as_8bit_channel(ratio) as u32) << 24 | (tier_colour & 0x00FF_FFFF)
}

/// An energy cube's spinning core (`RenderEnergyCubeItem.submit`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CorePose {
    /// Where the core is centred, in blocks.
    pub translate: [f32; 3],
    /// Its scale.
    pub scale: f32,
    /// Its bob, in blocks.
    pub bob: f32,
    /// Its turn about `+y`, in degrees.
    pub spin: f32,
    /// Its turn about the cube's diagonal, in degrees.
    pub tilt: f32,
}

/// Draws an energy cube's core (`RenderEnergyCubeItem.submit`): a translucent quad box, full bright,
/// tinted with the state's colour.
///
/// `sprite` is the core model's own sprite; the core is the one thing an item's cube draws itself, so
/// the caller passes the texture the tier's model uses. Returns false when the cube is empty or the
/// sprite is unknown.
pub fn submit_core(draw: &mut dyn BlockEntityDrawContext, state: &CubeState, sprite: &str) -> bool {
    let Some(tint) = state.core_tint else {
        return false;
    };
    let pose = state.core_pose();
    draw.push();
    draw.translate(pose.translate);
    draw.scale([pose.scale; 3]);
    draw.translate([0.0, pose.bob, 0.0]);
    draw.rotate_about([0.0, 1.0, 0.0], pose.spin, [0.0; 3]);
    // `RenderEnergyCube.coreVec`: the cube's own diagonal.
    draw.rotate_about(crate::ber::pose::ENERGY_CORE_AXIS, pose.tilt, [0.0; 3]);
    draw.set_light(colour::FULL_BRIGHT);
    let face = Some(mod_api::CubeFace::new(sprite));
    let half = 0.5;
    let drawn = draw.cube([-half, -half, -half], [half, half, half], [face; 6], tint);
    draw.pop();
    drawn
}

/// The sprite an energy cube's item core draws with: the core model's particle sprite, which is what
/// `block/energy_core` names (`MekanismModelCache.ENERGY_CORE`).
pub const ENERGY_CORE_SPRITE: &str = "mekanism:block/energy_core";

/// The item-decorator sprite a transmitter's item shows its type with (`TransmitterTypeDecorator`):
/// `mekanism:transmitter_icon/<block path>`.
///
/// Returns `None` for a block id that is not inside `mekanism`.
pub fn transmitter_icon(block_id: &str) -> Option<String> {
    let path = block_id.strip_prefix("mekanism:")?;
    Some(format!("mekanism:transmitter_icon/{path}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_is_thirteen_pixels_of_the_ratio() {
        assert_eq!(bar_width(0.0), 0.0);
        assert_eq!(bar_width(0.5), 7.0);
        assert_eq!(bar_width(1.0), 13.0);
        // Rounding is Java's `Math.round`, not truncation: 0.9 * 13 = 11.7 rounds to 12.
        assert_eq!(bar_width(0.9), 12.0);
        // A ratio past one is clamped, as is a negative one.
        assert_eq!(bar_width(2.0), 13.0);
        assert_eq!(bar_width(-1.0), 0.0);
    }

    #[test]
    fn a_horizontal_bar_stacks_up_the_bottom_edge() {
        let first = bar_rects(10.0, 20.0, true, 6, 12, true);
        assert_eq!(first.backing, [12.0, 20.0, 13.0, 2.0]);
        // Half full: 6.5 rounds to 7.
        assert_eq!(first.fill, [12.0, 20.0, 7.0, 1.0]);
        // The second bar above it is one pixel shorter in its backing and one pixel up.
        let second = bar_rects(10.0, 19.0, true, 12, 12, false);
        assert_eq!(second.backing, [12.0, 19.0, 13.0, 1.0]);
        assert_eq!(second.fill, [12.0, 19.0, 13.0, 1.0]);
        assert_eq!(next_bar_offset(10.0, 19.0, true), [10.0, 18.0]);
    }

    #[test]
    fn a_vertical_bar_grows_up_from_the_bottom() {
        let bar = bar_rects(10.0, 20.0, false, 0, 12, false);
        assert_eq!(bar.backing, [10.0, 22.0, 2.0, 13.0]);
        // Empty: the fill has no height, at the stored-items end of the bar.
        assert_eq!(bar.fill, [10.0, 22.0 + 13.0, 1.0, 0.0]);
        let full = bar_rects(10.0, 20.0, false, 12, 12, false);
        assert_eq!(full.fill, [10.0, 22.0, 1.0, 13.0]);
        assert_eq!(next_bar_offset(10.0, 20.0, false), [11.0, 20.0]);
    }

    #[test]
    fn several_tanks_cycle_once_a_second() {
        // One tank always shows itself.
        assert_eq!(display_tank(1, 0), Some(0));
        assert_eq!(display_tank(1, 500), Some(0));
        // None shows nothing.
        assert_eq!(display_tank(0, 0), None);
        // Three tanks: one a second, in order.
        assert_eq!(display_tank(3, 0), Some(0));
        assert_eq!(display_tank(3, 20), Some(1));
        assert_eq!(display_tank(3, 40), Some(2));
        assert_eq!(display_tank(3, 60), Some(0));
    }

    #[test]
    fn a_suit_bar_only_shows_a_tank_that_accepts_the_item() {
        // One tank that does not accept the item: nothing shows.
        assert_eq!(suit_display_tank(&[false], 1, 0), None);
        // One that does: it shows.
        assert_eq!(suit_display_tank(&[true], 1, 0), Some(0));
        // Three tanks, the middle two accepting: they cycle, and the refusing one never shows.
        let supporting = [false, true, true];
        assert_eq!(suit_display_tank(&supporting, 3, 0), Some(1));
        assert_eq!(suit_display_tank(&supporting, 3, 20), Some(2));
        assert_eq!(suit_display_tank(&supporting, 3, 40), Some(1));
        // No eligible tank at all.
        assert_eq!(suit_display_tank(&[false, false], 2, 0), None);
        assert_eq!(suit_display_tank(&[], 0, 0), None);
    }

    #[test]
    fn an_empty_cube_draws_no_core() {
        let empty = CubeState::extract(0.0, 0xFF00_0000, 0.0);
        assert_eq!(empty.core_tint, None);
        // A half-full cube's core is half transparent.
        let half = CubeState::extract(0.5, 0xFF12_3456, 0.0);
        assert_eq!(half.core_tint, Some(0x7F12_3456));
        // A full one is opaque.
        let full = CubeState::extract(1.0, 0xFF12_3456, 0.0);
        assert_eq!(full.core_tint, Some(0xFF12_3456));
        // `ARGB.as8BitChannel(0.5)` is 127, not 128: `Mth.floor(0.5 * 255)`.
        assert_eq!(colour::as_8bit_channel(0.5), 127);
    }

    #[test]
    fn the_core_turns_four_degrees_a_tick() {
        let state = CubeState::extract(1.0, 0xFFFF_FFFF, 0.0);
        let pose = state.core_pose();
        assert_eq!(pose.translate, [0.5, 0.5, 0.5]);
        assert_eq!(pose.scale, 0.4);
        assert_eq!(pose.bob, 0.0);
        assert_eq!(pose.spin, 0.0);
        assert_eq!(pose.tilt, 36.0);
        // At ten ticks the core has turned forty degrees and is tilted seventy-six.
        let pose = CubeState::extract(1.0, 0xFFFF_FFFF, 10.0).core_pose();
        assert_eq!(pose.spin, 40.0);
        assert_eq!(pose.tilt, 76.0);
        // Its bob is `sin(toRadians(3 * ticks)) / 7`: at ten ticks sin(0.5236) = 0.5, so 1/14.
        assert!((f64::from(pose.bob) - 1.0 / 14.0).abs() < 1e-6);
    }

    #[test]
    fn a_transmitter_item_shows_its_types_icon() {
        assert_eq!(
            transmitter_icon("mekanism:basic_universal_cable"),
            Some("mekanism:transmitter_icon/basic_universal_cable".to_string())
        );
        assert_eq!(transmitter_icon("minecraft:stone"), None);
    }

    #[test]
    fn a_bar_keeps_its_colour_opaque() {
        // A tank's translucent colour draws opaque on an item's bar.
        assert_eq!(opaque(0x4012_3456), 0xFF12_3456);
        assert_eq!(opaque(0xFF12_3456), 0xFF12_3456);
    }
}
