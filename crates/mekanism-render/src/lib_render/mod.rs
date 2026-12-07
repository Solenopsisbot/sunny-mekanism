// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The small helpers `client/render/lib` holds: the scroll gate, the colour atlas and the two
//! "which texture/side is this" rules `MekanismRenderer` carries.
//!
//! # `QuickHash`
//!
//! Mekanism keys its per-frame caches with a generic `QuickHash(Object...)` whose `hashCode` is
//! `Arrays.deepHashCode`. Sunrise's port gives each cache a typed key instead —
//! [`crate::armor::SuitKey`] is one word with a hand-picked bit layout — because a key that
//! allocates an array per frame is exactly what this package's "no allocation per frame" rule
//! forbids. There is no `QuickHash` here to port.
//!
//! # What is here
//!
//! * [`ScrollIncrementer`]: the mouse wheel's accumulation, which a mode item's scroll needs so that
//!   a trackpad's many small deltas still move one step.
//! * [`ColorAtlas`]: the `<mod>:textures/colormap/*.png` files that colour a whole enum
//!   (`EnumColor.VALUES`, `BaseTier.VALUES`, `SpecialColors`): one 16×16 image, one pixel per entry,
//!   a fully transparent pixel meaning "keep the default".
//! * [`rotate_for`]: `MekanismRenderer.rotate`'s per-facing turn.
//! * [`valve_texture_side`]: `ValveTextureGetter`'s rule for a valve's still and flowing sprites.

pub mod bolt;
pub mod effect;
pub mod particle;
pub mod wireframe;

use mod_api::Direction;

/// A mouse wheel's scrolled pixels, accumulated into whole steps
/// (`ScrollIncrementer`).
///
/// A discrete incrementer clamps a tick's step to one, so a mode item does not jump several modes
/// when a device reports a large delta; a continuous one lets it through. The remainder carries to
/// the next call, and a gap of more than a second drops it, as vanilla's GUI tick counter does.
#[derive(Clone, Copy, Debug)]
pub struct ScrollIncrementer {
    discrete: bool,
    last_scroll_time: Option<i64>,
    scroll_delta: f64,
}

impl ScrollIncrementer {
    /// A new incrementer (`discrete` is `true` for a mode item's own scroll).
    pub const fn new(discrete: bool) -> Self {
        Self {
            discrete,
            last_scroll_time: None,
            scroll_delta: 0.0,
        }
    }

    /// Adds `delta` at GUI tick `time` and returns the whole steps to act on
    /// (`ScrollIncrementer.scroll`).
    ///
    /// `time` is the HUD's GUI tick counter (`Minecraft.getInstance().gui.hud.getGuiTicks()`), which
    /// stops while the game is paused; a gap over a second (`SharedConstants.TICKS_PER_SECOND`)
    /// resets the remainder.
    pub fn scroll(&mut self, delta: f64, time: i64) -> i32 {
        if let Some(last) = self.last_scroll_time
            && time - last > TICKS_PER_SECOND
        {
            self.scroll_delta = 0.0;
        }
        self.last_scroll_time = Some(time);
        self.scroll_delta += delta;
        let mut shift = self.scroll_delta as i32;
        self.scroll_delta %= 1.0;
        if self.discrete {
            shift = shift.clamp(-1, 1);
        }
        shift
    }
}

/// `SharedConstants.TICKS_PER_SECOND`.
pub const TICKS_PER_SECOND: i64 = 20;

/// A colour atlas: one colour per registered entry, read from a 16×16 image
/// (`ColorAtlas`).
///
/// An entry keeps the colour it was registered with until a resource load fills it in; a pixel that
/// is fully transparent (a resource pack that does not know the entry) leaves the default in place,
/// which is why a stale pack shows Mekanism's own colours rather than black.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColorAtlas {
    colours: Vec<u32>,
    defaults: Vec<u32>,
}

impl ColorAtlas {
    /// An empty atlas.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an entry with `default` (`register(int defaultARGB)`), returning its index.
    pub fn register(&mut self, default: u32) -> usize {
        self.defaults.push(default);
        self.colours.push(default);
        self.colours.len() - 1
    }

    /// How many entries the atlas has.
    pub fn len(&self) -> usize {
        self.colours.len()
    }

    /// Whether the atlas has no entries.
    pub fn is_empty(&self) -> bool {
        self.colours.is_empty()
    }

    /// The colour of entry `index` (`ColorRegistryObject.argb()`).
    pub fn argb(&self, index: usize) -> Option<u32> {
        self.colours.get(index).copied()
    }

    /// Fills the entries from the pixels of `argb` (`parse`/`loadColorAtlas`).
    ///
    /// `argb` is the image row by row from the top left, sixteen pixels a row, at least as many
    /// pixels as the atlas has entries; a shorter image leaves the entries it does not reach alone,
    /// as Mekanism's `if (parsed.size() < colors.size()) return` does. A pixel whose alpha is zero
    /// keeps the entry's default.
    pub fn parse(&mut self, argb: &[u32]) -> bool {
        if argb.len() < self.colours.len() {
            return false;
        }
        for (index, colour) in self.colours.iter_mut().enumerate() {
            let pixel = argb[pixel_index(index)];
            if pixel >> 24 == 0 {
                // `ARGB.alpha(argb) == 0`: the pack does not know this entry.
                *colour = self.defaults[index];
            } else {
                *colour = pixel;
            }
        }
        true
    }

    /// The pixel an entry reads (`image.getPixel(i % ATLAS_SIZE, i / ATLAS_SIZE)`), which is also the
    /// image's index for it.
    pub const fn entry_pixel(index: usize) -> (usize, usize) {
        (index % ATLAS_SIZE, index / ATLAS_SIZE)
    }
}

/// `ColorAtlas.ATLAS_SIZE`: a colormap is sixteen pixels square.
pub const ATLAS_SIZE: usize = 16;

/// The index into a row-major 16×16 image of entry `index` (`i % ATLAS_SIZE + (i / ATLAS_SIZE) * ATLAS_SIZE`).
const fn pixel_index(index: usize) -> usize {
    let (x, y) = ColorAtlas::entry_pixel(index);
    y * ATLAS_SIZE + x
}

/// `MekanismRenderer.rotate`: the turn a block's own facing adds to a pose, in degrees about `+y`.
///
/// A tile that draws a rotor turned to its facing passes the angle each facing takes; a facing with
/// no angle in the list keeps the pose as it is.
pub fn rotate_for(facing: Direction, north: f32, south: f32, west: f32, east: f32) -> f32 {
    match facing {
        Direction::North => north,
        Direction::South => south,
        Direction::West => west,
        Direction::East => east,
        // `MekanismRenderer.rotate` has no branch for up or down: the pose keeps its turn.
        Direction::Down | Direction::Up => 0.0,
    }
}

/// Whether a valve's face samples the fluid's still sprite (`ValveTextureGetter.apply`).
///
/// A valve is drawn with the still sprite on its top and bottom and the flowing one on its four
/// sides, which is how a fluid reads from inside a tank.
pub fn valve_texture_is_still(face: Direction) -> bool {
    matches!(face, Direction::Up | Direction::Down)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_discrete_scroll_moves_at_most_one_step_a_tick() {
        // A trackpad reports 0.4 a tick: the first call carries, the third moves one step off.
        let mut scroll = ScrollIncrementer::new(true);
        assert_eq!(scroll.scroll(0.4, 0), 0);
        assert_eq!(scroll.scroll(0.4, 0), 0);
        assert_eq!(scroll.scroll(0.4, 0), 1);
        // A huge delta is still one step.
        let mut scroll = ScrollIncrementer::new(true);
        assert_eq!(scroll.scroll(7.5, 0), 1);
        assert_eq!(scroll.scroll(-7.5, 1), -1);
    }

    #[test]
    fn a_continuous_scroll_keeps_every_step() {
        // Java truncates towards zero, so 7.5 is seven steps and 0.5 carries.
        let mut scroll = ScrollIncrementer::new(false);
        assert_eq!(scroll.scroll(7.5, 0), 7);
        // 0.5 - 3.0 = -2.5, which truncates to -2 with -0.5 carried.
        assert_eq!(scroll.scroll(-3.0, 1), -2);
        assert_eq!(scroll.scroll(-2.0, 2), -2);
    }

    #[test]
    fn a_second_without_scrolling_drops_the_remainder() {
        let mut scroll = ScrollIncrementer::new(false);
        assert_eq!(scroll.scroll(0.75, 0), 0);
        // Nineteen ticks later the remainder is still there: 0.75 + 0.5 floors to one.
        assert_eq!(scroll.scroll(0.5, 19), 1);
        // Twenty-one ticks after that, the remainder is dropped, so 0.5 alone floors to zero.
        assert_eq!(scroll.scroll(0.5, 41), 0);
    }

    #[test]
    fn the_negative_remainder_is_java_s_truncation() {
        // Java's `(int)` and `%` both truncate towards zero, so a negative delta keeps a negative
        // remainder and the next small negative delta still moves.
        let mut scroll = ScrollIncrementer::new(false);
        assert_eq!(scroll.scroll(-0.75, 0), 0);
        assert_eq!(scroll.scroll(-0.5, 1), -1);
    }

    #[test]
    fn an_atlas_entry_reads_its_pixel_and_keeps_its_default_when_clear() {
        let mut atlas = ColorAtlas::new();
        let first = atlas.register(0xFFFF_FFFF);
        let second = atlas.register(0xFF00_00FF);
        assert_eq!(first, 0);
        assert_eq!(second, 1);
        // A 16×16 image with the first pixel red and the second fully transparent.
        let mut image = vec![0u32; ATLAS_SIZE * ATLAS_SIZE];
        image[pixel_index(0)] = 0xFFFF_0000;
        image[pixel_index(1)] = 0x0000_0000;
        assert!(atlas.parse(&image));
        assert_eq!(atlas.argb(0), Some(0xFFFF_0000));
        // Transparent keeps the registered default, not black.
        assert_eq!(atlas.argb(1), Some(0xFF00_00FF));
        // An image with fewer pixels than the atlas has entries is refused whole: Mekanism's
        // `loadColorAtlas` reads past the image, fails the load and keeps every default.
        let mut short = ColorAtlas::new();
        short.register(0xFF00_FF00);
        short.register(0xFF00_00FF);
        assert!(!short.parse(&[0xFFFF_FFFF]));
        assert_eq!(short.argb(0), Some(0xFF00_FF00));
        assert_eq!(short.argb(1), Some(0xFF00_00FF));
    }

    #[test]
    fn the_entry_index_wraps_at_sixteen() {
        assert_eq!(ColorAtlas::entry_pixel(0), (0, 0));
        assert_eq!(ColorAtlas::entry_pixel(15), (15, 0));
        assert_eq!(ColorAtlas::entry_pixel(16), (0, 1));
        assert_eq!(ColorAtlas::entry_pixel(31), (15, 1));
        assert_eq!(pixel_index(16), 16);
        assert_eq!(pixel_index(17), 17);
    }

    #[test]
    fn a_tile_turns_by_the_angle_its_facing_gives() {
        // North keeps the pose, south turns it half way, west and east a quarter either way.
        assert_eq!(rotate_for(Direction::North, 0.0, 90.0, 180.0, 270.0), 0.0);
        assert_eq!(rotate_for(Direction::South, 0.0, 90.0, 180.0, 270.0), 90.0);
        assert_eq!(rotate_for(Direction::West, 0.0, 90.0, 180.0, 270.0), 180.0);
        assert_eq!(rotate_for(Direction::East, 0.0, 90.0, 180.0, 270.0), 270.0);
        // Up and down have no branch.
        assert_eq!(rotate_for(Direction::Up, 10.0, 20.0, 30.0, 40.0), 0.0);
        assert_eq!(rotate_for(Direction::Down, 10.0, 20.0, 30.0, 40.0), 0.0);
    }

    #[test]
    fn a_valves_top_and_bottom_show_the_still_sprite() {
        assert!(valve_texture_is_still(Direction::Up));
        assert!(valve_texture_is_still(Direction::Down));
        for side in [
            Direction::North,
            Direction::South,
            Direction::West,
            Direction::East,
        ] {
            assert!(!valve_texture_is_still(side));
        }
    }
}
