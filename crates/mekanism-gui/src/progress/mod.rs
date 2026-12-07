// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The progress arrows and flames (`client/gui/element/progress`).
//!
//! A progress element is two sprites in one box: the `empty` one, drawn while the machine is
//! running (or always, when the machine wants its background shown even when idle), and the
//! `full` or `warning` one cut to the progress and drawn over it
//! (`GuiProgress.java:57-88`).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `ProgressType` | [`ProgressType`]: the twelve sizes, their `empty`/`full`/`warning` sprites, and which way they fill |
//! | `GuiProgress` | [`Progress`]: the element, its fill geometry and its colour gradient |
//! | `GuiProgress.ColorDetails` | [`ColorDetails`]: the two colours a tinted arrow runs between |
//! | `IProgressInfoHandler` | [`LevelSource`](crate::bar::LevelSource) and an active predicate; `IBooleanProgressInfoHandler` is [`Progress::boolean`] |
//! | `ISupportsWarning` | [`Progress::with_warning`], as on a gauge |
//!
//! **The fill always shows one pixel.** A progress is clamped to `0.0..=1.0` (`GuiProgress.getProgress`)
//! and sized `Mth.ceil(progress * (size - 1)) + 1`, vanilla's furnace flame, so an arrow that has
//! started is never invisible; a bar-shaped type (`ProgressType::Bar`) keeps a one-pixel gutter on
//! each side, which is why its inner offset is 2 and every other type's is 0.
//!
//! **A tinted arrow's gradient is approximated.** Java draws the `full` sprite through
//! `ColoredBlitRenderState`, whose four vertex colours make `ARGB.srgbLerp(progress, from, to)`
//! run across the drawn region. A `DrawContext` sprite takes one tint, so [`Progress::render_widget`]
//! draws the fill one pixel-column at a time with `srgbLerp`'s colour for that column —
//! `docs/gaps/port-d2.md` records the missing per-vertex-tinted sprite draw.

use crate::element::{DrawCtx, Element, ElementState, SharedSource};
use crate::gauge::WarningSource;
use crate::geometry::Rect;
use mod_api::DrawContext;

/// A progress element's fill fraction for this frame (`IProgressInfoHandler.getProgress`).
pub type LevelSource = Box<dyn Fn() -> f32 + Send>;

/// Whether a progress element is running (`IProgressInfoHandler.isActive`).
pub type ActiveSource = Box<dyn Fn() -> bool + Send>;

/// The two colours a tinted progress runs between (`GuiProgress.ColorDetails`), ARGB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorDetails {
    /// The colour at the start of the fill (`getColorFrom`).
    pub from: u32,
    /// The colour the fill has reached (`getColorTo`).
    pub to: u32,
}

impl ColorDetails {
    /// Colours that leave the sprite untinted, which is what Java checks for.
    pub const WHITE: Self = Self {
        from: 0xFFFF_FFFF,
        to: 0xFFFF_FFFF,
    };

    /// Whether these colours change anything (`colorFrom != WHITE || colorTo != WHITE`).
    pub fn changes_color(&self) -> bool {
        *self != Self::WHITE
    }
}

/// `ARGB.srgbLerp`: every channel lerped by `Mth.lerpInt`, which adds
/// `floor(delta * (to - from))`.
pub fn srgb_lerp(delta: f32, from: u32, to: u32) -> u32 {
    let channel = |shift: u32| -> u32 {
        let start = ((from >> shift) & 0xFF) as i32;
        let end = ((to >> shift) & 0xFF) as i32;
        let value = start + ((delta * ((end - start) as f32)).floor() as i32);
        value.clamp(0, 255) as u32
    };
    (channel(24) << 24) | (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

/// One of Mekanism's progress sprites (`ProgressType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProgressType {
    /// The small arrow with a gutter, 25 by 9 (`BAR`).
    Bar,
    /// The widest right-pointing arrow, 48 by 8 (`LARGE_RIGHT`).
    LargeRight,
    /// The widest left-pointing arrow, 48 by 8 (`LARGE_LEFT`).
    LargeLeft,
    /// A tall right-pointing arrow, 20 by 15 (`TALL_RIGHT`).
    TallRight,
    /// A right-pointing arrow, 32 by 8 (`RIGHT`).
    Right,
    /// A small right-pointing arrow, 28 by 8 (`SMALL_RIGHT`).
    SmallRight,
    /// A small left-pointing arrow, 28 by 8 (`SMALL_LEFT`).
    SmallLeft,
    /// A two-way arrow, 16 by 6 (`BI`).
    Bi,
    /// A flame, 13 by 13, drawn upwards and without a warning sprite (`FLAME`).
    Flame,
    /// An installing arrow, 10 by 14, drawn downwards (`INSTALLING`).
    Installing,
    /// An uninstalling arrow, 12 by 12, drawn downwards (`UNINSTALLING`).
    Uninstalling,
    /// A downward arrow, 8 by 20 (`DOWN`).
    Down,
}

impl ProgressType {
    /// Every type in ordinal order (`ProgressType.VALUES`).
    pub const ALL: [Self; 12] = [
        Self::Bar,
        Self::LargeRight,
        Self::LargeLeft,
        Self::TallRight,
        Self::Right,
        Self::SmallRight,
        Self::SmallLeft,
        Self::Bi,
        Self::Flame,
        Self::Installing,
        Self::Uninstalling,
        Self::Down,
    ];

    /// The sprite's width (`getWidth`).
    pub const fn width(self) -> i32 {
        match self {
            Self::Bar => 25,
            Self::LargeRight | Self::LargeLeft => 48,
            Self::TallRight => 20,
            Self::Right => 32,
            Self::SmallRight | Self::SmallLeft => 28,
            Self::Bi => 16,
            Self::Flame => 13,
            Self::Installing => 10,
            Self::Uninstalling => 12,
            Self::Down => 8,
        }
    }

    /// The sprite's height (`getHeight`).
    pub const fn height(self) -> i32 {
        match self {
            Self::Bar => 9,
            Self::LargeRight
            | Self::LargeLeft
            | Self::Right
            | Self::SmallRight
            | Self::SmallLeft => 8,
            Self::TallRight => 15,
            Self::Bi => 6,
            Self::Flame => 13,
            Self::Installing => 14,
            Self::Uninstalling => 12,
            Self::Down => 20,
        }
    }

    /// Whether the sprite fills upwards (`isVertical`).
    pub const fn is_vertical(self) -> bool {
        matches!(
            self,
            Self::Flame | Self::Installing | Self::Uninstalling | Self::Down
        )
    }

    /// Whether the sprite fills against its normal direction (`isReverse`): the two left arrows
    /// and the flame, which rises.
    pub const fn is_reverse(self) -> bool {
        matches!(self, Self::SmallLeft | Self::LargeLeft | Self::Flame)
    }

    /// Whether this type has a warning sprite (`hasWarning`); only the bare flame does not.
    pub const fn has_warning(self) -> bool {
        !matches!(self, Self::Flame)
    }

    /// The path both sprite ids share, `mekanism:progress/<texture>/` (`ProgressType`'s
    /// constructor).
    const fn path(self) -> &'static str {
        match self {
            Self::Bar => "mekanism:progress/bar/",
            Self::LargeRight => "mekanism:progress/large_right/",
            Self::LargeLeft => "mekanism:progress/large_left/",
            Self::TallRight => "mekanism:progress/tall_right/",
            Self::Right => "mekanism:progress/right/",
            Self::SmallRight => "mekanism:progress/small_right/",
            Self::SmallLeft => "mekanism:progress/small_left/",
            Self::Bi => "mekanism:progress/bidirectional/",
            Self::Flame => "mekanism:progress/flame/",
            Self::Installing => "mekanism:progress/installing/",
            Self::Uninstalling => "mekanism:progress/uninstalling/",
            Self::Down => "mekanism:progress/down/",
        }
    }

    /// The empty sprite drawn under the fill (`emptyTexture`).
    pub fn empty_texture(self) -> String {
        format!("{}empty", self.path())
    }

    /// The full sprite, or the warning one while the machine is warning (`texture`); a type
    /// without a warning sprite always answers its full sprite.
    pub fn texture(self, warning: bool) -> String {
        if warning && self.has_warning() {
            format!("{}warning", self.path())
        } else {
            format!("{}full", self.path())
        }
    }
}

/// Where a progress element's fill goes in the sprite and in the box
/// (`GuiProgress.drawBackground`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FillGeometry {
    /// The fill's x in the element's own coordinates.
    pub x: i32,
    /// The fill's y in the element's own coordinates.
    pub y: i32,
    /// The fill's width, in the sprite and in the box.
    pub width: i32,
    /// The fill's height, in the sprite and in the box.
    pub height: i32,
    /// The sprite column the fill starts at (`uOffset`).
    pub u: i32,
    /// The sprite row the fill starts at (`vOffset`).
    pub v: i32,
}

/// `calculateProgressSize`: the pixels a progress covers (`GuiProgress.java:97-100`), vanilla's
/// furnace flame, so a started arrow is never invisible.
pub fn calculate_progress_size(progress: f32, size: i32) -> i32 {
    let scaled = progress * ((size - 1) as f32);
    (f64::from(scaled).ceil() as i32) + 1
}

/// The fill's geometry for `progress` in a `width` by `height` box (`GuiProgress.drawBackground`).
///
/// A vertical sprite grows upwards from the bottom, reversed into place for the flame; a
/// horizontal one grows rightwards, and the reversed left arrows are moved back so their start
/// stays at the right edge.
pub fn fill_geometry(
    progress_type: ProgressType,
    progress: f32,
    width: i32,
    height: i32,
) -> FillGeometry {
    if progress_type.is_vertical() {
        let fill_height = calculate_progress_size(progress, height);
        let mut inner_offset_y = 0;
        if progress_type.is_reverse() {
            inner_offset_y += progress_type.height() - fill_height;
        }
        return FillGeometry {
            x: 0,
            y: inner_offset_y,
            width,
            height: fill_height,
            u: 0,
            v: inner_offset_y,
        };
    }
    let mut inner_offset_x = if progress_type == ProgressType::Bar {
        1
    } else {
        0
    };
    let fill_width = calculate_progress_size(progress, width - 2 * inner_offset_x);
    if progress_type.is_reverse() {
        inner_offset_x += progress_type.width() - fill_width;
    }
    FillGeometry {
        x: inner_offset_x,
        y: 0,
        width: fill_width,
        height,
        u: inner_offset_x,
        v: 0,
    }
}

/// A progress arrow or flame (`GuiProgress`): the empty sprite, then the fill cut to the progress.
/// A progress arrow or flame (`GuiProgress`): the empty sprite, then the fill cut to the progress.
pub struct Progress {
    state: ElementState,
    progress_type: ProgressType,
    level: LevelSource,
    /// Whether the machine is running (`isActive`); an idle machine draws only its background, and
    /// only when it is not told to skip it.
    active: Option<ActiveSource>,
    /// Whether the background is skipped while the machine is idle (`skipBackgroundIfInactive`).
    skip_background_if_inactive: bool,
    /// The two colours the fill runs between (`GuiProgress.colored`), read every frame, if any.
    colors: Option<SharedSource<ColorDetails>>,
    warning: Option<WarningSource>,
}

impl Progress {
    /// A progress element of `progress_type` at `(x, y)` (`GuiProgress`'s constructor), running
    /// whenever it is drawn.
    pub fn new(level: LevelSource, progress_type: ProgressType, x: i32, y: i32) -> Self {
        Self {
            state: ElementState::new(Rect::new(
                x,
                y,
                progress_type.width(),
                progress_type.height(),
            )),
            progress_type,
            level,
            active: None,
            skip_background_if_inactive: false,
            colors: None,
            warning: None,
        }
    }

    /// A progress that is either full or empty (`IBooleanProgressInfoHandler`): `fill` answers
    /// whether the machine has finished its step, as `GuiPigmentMixer`'s `tile::getActive` does.
    pub fn boolean(fill: ActiveSource, progress_type: ProgressType, x: i32, y: i32) -> Self {
        Self::new(
            Box::new(move || if fill() { 1.0 } else { 0.0 }),
            progress_type,
            x,
            y,
        )
    }

    /// Whether the machine is running (`IProgressInfoHandler.isActive`).
    pub fn with_active(mut self, active: ActiveSource) -> Self {
        self.active = Some(active);
        self
    }

    /// Skips the empty sprite while the machine is idle (`skipBackgroundIfInactive`).
    pub const fn skip_background_if_inactive(mut self, skip: bool) -> Self {
        self.skip_background_if_inactive = skip;
        self
    }

    /// Tints the fill between two fixed colours (`GuiProgress.colored`).
    pub fn colored(self, colors: ColorDetails) -> Self {
        self.colored_source(std::sync::Arc::new(move || colors))
    }

    /// Tints the fill between two colours a source answers, read again on every frame
    /// (`GuiProgress.colored(new ColorDetails() { … })`): a pigment arrow takes its ends from the
    /// machine's tank and, while it is empty, from the recipe the machine has cached
    /// (`GuiPigmentExtractor.PigmentColorDetails`, `GuiPigmentMixer`'s two).
    pub fn colored_source(mut self, colors: SharedSource<ColorDetails>) -> Self {
        self.colors = Some(colors);
        self
    }

    /// The colours the fill runs between this frame (`getColorFrom`/`getColorTo`), `None` for an
    /// arrow that is not tinted.
    pub fn colors(&self) -> Option<ColorDetails> {
        self.colors.as_ref().map(|colors| colors())
    }

    /// Adds a warning supplier; every registered one is true when any of them is
    /// (`ISupportsWarning.compound`).
    pub fn with_warning(mut self, warning: WarningSource) -> Self {
        self.warning = Some(warning);
        self
    }

    /// Adds a warning supplier to a progress that already has one.
    pub fn add_warning(&mut self, warning: WarningSource) {
        self.warning = Some(match self.warning.take() {
            Some(existing) => Box::new(move || existing() || warning()),
            None => warning,
        });
    }

    /// The sprite set this element draws with (`type`).
    pub const fn progress_type(&self) -> ProgressType {
        self.progress_type
    }

    /// The fill fraction, capped at one (`getProgress`): a machine that cannot use more than a
    /// recipe's worth of progress must not draw arrows past its background.
    pub fn progress(&self) -> f32 {
        (self.level)().min(1.0)
    }

    /// Whether the machine is running (`isActive`).
    pub fn is_active(&self) -> bool {
        self.active.as_ref().is_none_or(|active| active())
    }
}

impl Element for Progress {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "progress"
    }

    /// `GuiProgress.drawBackground`: the empty sprite, then the fill, which is the warning sprite
    /// and full width while the machine warns.
    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.state.rect;
        let active = self.is_active();
        if active || !self.skip_background_if_inactive {
            ctx.draw
                .sprite_whole(&self.progress_type.empty_texture(), rect.to_f32(), None);
        }
        if !active {
            return;
        }
        let warning = self.warning.as_ref().is_some_and(|warning| warning());
        let texture = self.progress_type.texture(warning);
        let progress = if warning { 1.0 } else { self.progress() };
        if progress == 0.0 {
            return;
        }
        let fill = fill_geometry(self.progress_type, progress, rect.width, rect.height);
        let Some(colors) = self
            .colors()
            .filter(|colors| !warning && colors.changes_color())
        else {
            let src = [
                fill.u as f32,
                fill.v as f32,
                fill.width as f32,
                fill.height as f32,
            ];
            let dst = [
                (rect.x + fill.x) as f32,
                (rect.y + fill.y) as f32,
                fill.width as f32,
                fill.height as f32,
            ];
            ctx.draw.sprite_region(&texture, src, dst, None);
            return;
        };
        // `ColoredBlitRenderState`: a gradient from the unfilled end's colour to the fill's own,
        // drawn one column (or row) at a time because a `DrawContext` sprite takes one tint.
        let (from, to) = if self.progress_type.is_reverse() {
            (colors.to, srgb_lerp(progress, colors.to, colors.from))
        } else {
            (colors.from, srgb_lerp(progress, colors.from, colors.to))
        };
        if self.progress_type.is_vertical() {
            for row in 0..fill.height {
                let along = (row as f32 + 0.5) / fill.height as f32;
                draw_slice(
                    ctx.draw,
                    &texture,
                    self.progress_type,
                    rect,
                    fill,
                    0,
                    row,
                    along,
                    from,
                    to,
                );
            }
        } else {
            for column in 0..fill.width {
                let along = (column as f32 + 0.5) / fill.width as f32;
                draw_slice(
                    ctx.draw,
                    &texture,
                    self.progress_type,
                    rect,
                    fill,
                    column,
                    0,
                    along,
                    from,
                    to,
                );
            }
        }
    }
}

/// One slice of a tinted fill: a one-pixel column or row, in the sprite and in the box.
#[allow(clippy::too_many_arguments)]
fn draw_slice(
    draw: &mut dyn DrawContext,
    texture: &str,
    progress_type: ProgressType,
    rect: Rect,
    fill: FillGeometry,
    offset_x: i32,
    offset_y: i32,
    along: f32,
    from: u32,
    to: u32,
) {
    let (slice_width, slice_height) = if progress_type.is_vertical() {
        (fill.width, 1)
    } else {
        (1, fill.height)
    };
    let src = [
        (fill.u + offset_x) as f32,
        (fill.v + offset_y) as f32,
        slice_width as f32,
        slice_height as f32,
    ];
    let dst = [
        (rect.x + fill.x + offset_x) as f32,
        (rect.y + fill.y + offset_y) as f32,
        slice_width as f32,
        slice_height as f32,
    ];
    let tint = srgb_lerp(along, from, to);
    draw.sprite_region(texture, src, dst, Some(tint));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_progress_type_is_the_size_mekanism_declares() {
        // `ProgressType`'s twelve constants: (width, height, vertical, hasWarning).
        assert_eq!(
            (ProgressType::Bar.width(), ProgressType::Bar.height()),
            (25, 9)
        );
        assert_eq!(
            (
                ProgressType::LargeRight.width(),
                ProgressType::LargeRight.height()
            ),
            (48, 8)
        );
        assert_eq!(
            (
                ProgressType::TallRight.width(),
                ProgressType::TallRight.height()
            ),
            (20, 15)
        );
        assert_eq!(
            (ProgressType::Right.width(), ProgressType::Right.height()),
            (32, 8)
        );
        assert_eq!(
            (
                ProgressType::SmallRight.width(),
                ProgressType::SmallRight.height()
            ),
            (28, 8)
        );
        assert_eq!(
            (ProgressType::Bi.width(), ProgressType::Bi.height()),
            (16, 6)
        );
        assert_eq!(
            (ProgressType::Flame.width(), ProgressType::Flame.height()),
            (13, 13)
        );
        assert_eq!(
            (
                ProgressType::Installing.width(),
                ProgressType::Installing.height()
            ),
            (10, 14)
        );
        assert_eq!(
            (
                ProgressType::Uninstalling.width(),
                ProgressType::Uninstalling.height()
            ),
            (12, 12)
        );
        assert_eq!(
            (ProgressType::Down.width(), ProgressType::Down.height()),
            (8, 20)
        );
        // `isVertical` and `isReverse`: the four upward sprites, and the three that run the other
        // way.
        assert!(ProgressType::Flame.is_vertical());
        assert!(ProgressType::Installing.is_vertical());
        assert!(ProgressType::Uninstalling.is_vertical());
        assert!(ProgressType::Down.is_vertical());
        assert!(!ProgressType::Bar.is_vertical());
        assert!(ProgressType::SmallLeft.is_reverse());
        assert!(ProgressType::LargeLeft.is_reverse());
        assert!(ProgressType::Flame.is_reverse());
        assert!(!ProgressType::SmallRight.is_reverse());
    }

    #[test]
    fn a_progress_sprite_is_named_for_its_direction_and_has_a_warning_only_when_it_says_so() {
        // `ProgressType`: `Mekanism.rl("progress/" + texture + "/")` then `withSuffix`.
        assert_eq!(
            ProgressType::Bar.empty_texture(),
            "mekanism:progress/bar/empty"
        );
        assert_eq!(
            ProgressType::Bar.texture(false),
            "mekanism:progress/bar/full"
        );
        assert_eq!(
            ProgressType::Bar.texture(true),
            "mekanism:progress/bar/warning"
        );
        assert_eq!(
            ProgressType::Bi.empty_texture(),
            "mekanism:progress/bidirectional/empty"
        );
        assert_eq!(
            ProgressType::SmallRight.texture(true),
            "mekanism:progress/small_right/warning"
        );
        // The flame is the one type with `hasWarning = false`, so it keeps its full sprite.
        assert!(!ProgressType::Flame.has_warning());
        assert_eq!(
            ProgressType::Flame.texture(true),
            "mekanism:progress/flame/full"
        );
        assert_eq!(
            ProgressType::Flame.texture(false),
            "mekanism:progress/flame/full"
        );
    }

    #[test]
    fn the_fill_is_ceiled_so_a_started_arrow_is_never_empty() {
        // `calculateProgressSize(progress, size) = Mth.ceil(progress * (size - 1)) + 1`.
        assert_eq!(calculate_progress_size(0.0, 48), 1);
        assert_eq!(calculate_progress_size(0.01, 48), 2);
        assert_eq!(calculate_progress_size(0.5, 48), 25);
        assert_eq!(calculate_progress_size(1.0, 48), 48);
        assert_eq!(calculate_progress_size(0.5, 8), 5);
    }

    #[test]
    fn a_right_arrow_fills_from_the_left_and_a_left_arrow_from_the_right() {
        // `GuiProgress.drawBackground`: a non-bar type has no inner offset, so it fills the whole
        // box; the reversed ones are moved back to end at the right edge.
        let right = fill_geometry(ProgressType::LargeRight, 0.5, 48, 8);
        assert_eq!((right.x, right.u, right.width, right.height), (0, 0, 25, 8));
        let left = fill_geometry(ProgressType::LargeLeft, 0.5, 48, 8);
        assert_eq!((left.x, left.u, left.width), (23, 23, 25));
        // `BAR` keeps a one-pixel gutter on each side, so its progress is measured over 23 pixels
        // and both its offsets start at 1: ceil(0.5 * 22) + 1 = 12.
        let bar = fill_geometry(ProgressType::Bar, 0.5, 25, 9);
        assert_eq!((bar.x, bar.u, bar.width, bar.height), (1, 1, 12, 9));
    }

    #[test]
    fn a_tinted_arrows_colours_are_read_again_on_every_frame() {
        // `GuiProgress` keeps the `ColorDetails` object and calls `getColorFrom`/`getColorTo` while
        // it draws, and the pigment arrows' implementation reads the machine's tank (and, while it
        // is empty, the cached recipe), so the element may not cache the pair it was built with.
        use std::sync::atomic::AtomicUsize;
        let frame = std::sync::Arc::new(AtomicUsize::new(0));
        let source = {
            let frame = std::sync::Arc::clone(&frame);
            crate::element::shared(move || ColorDetails {
                from: 0xFFFF_FFFF,
                to: if frame.load(std::sync::atomic::Ordering::Relaxed) == 0 {
                    0xFFFF_0000
                } else {
                    0xFF00_FF00
                },
            })
        };
        let progress =
            Progress::new(Box::new(|| 0.5), ProgressType::LargeRight, 0, 0).colored_source(source);
        assert_eq!(progress.colors().unwrap().to, 0xFFFF_0000);
        frame.store(1, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(progress.colors().unwrap().to, 0xFF00_FF00);
        // A fixed pair (`colored`) answers the same every frame, and an untinted arrow says so.
        let fixed = Progress::new(Box::new(|| 0.5), ProgressType::LargeRight, 0, 0)
            .colored(ColorDetails::WHITE);
        assert_eq!(fixed.colors(), Some(ColorDetails::WHITE));
        let plain = Progress::new(Box::new(|| 0.5), ProgressType::LargeRight, 0, 0);
        assert_eq!(plain.colors(), None);
    }

    #[test]
    fn an_upward_sprite_fills_from_the_bottom_and_the_flame_runs_the_other_way() {
        // `Down` is vertical and not reversed: the fill starts at the top of its own box.
        let down = fill_geometry(ProgressType::Down, 0.25, 8, 20);
        // ceil(0.25 * 19) + 1 = 6.
        assert_eq!(
            (down.x, down.y, down.u, down.v, down.width, down.height),
            (0, 0, 0, 0, 8, 6)
        );
        // `Flame` is reversed: 13 - 7 = 6 above it.
        let flame = fill_geometry(ProgressType::Flame, 0.5, 13, 13);
        assert_eq!(
            (
                flame.x,
                flame.y,
                flame.u,
                flame.v,
                flame.width,
                flame.height
            ),
            (0, 6, 0, 6, 13, 7)
        );
    }

    #[test]
    fn a_tinted_fill_lerps_each_channel_by_vanillas_srgb_lerp() {
        // `ARGB.srgbLerp` = `Mth.lerpInt` per channel: `from + floor(delta * (to - from))`.
        assert_eq!(srgb_lerp(0.0, 0xFF00_0000, 0xFFFF_FFFF), 0xFF00_0000);
        assert_eq!(srgb_lerp(1.0, 0xFF00_0000, 0xFFFF_FFFF), 0xFFFF_FFFF);
        assert_eq!(srgb_lerp(0.5, 0xFF00_0000, 0xFFFF_FFFF), 0xFF7F_7F7F);
        // The alpha channel is lerped as well, as `ARGB.srgbLerp` does.
        assert_eq!(srgb_lerp(0.5, 0x0000_0000, 0xFF00_0000), 0x7F00_0000);
    }

    #[test]
    fn a_progress_shows_the_empty_sprite_only_while_it_is_running_or_not_skipping() {
        // `GuiProgress.drawBackground`'s two conditions, and the one-pixel minimum not applying to
        // a finished step.
        let progress = Progress::new(Box::new(|| 0.5), ProgressType::Right, 5, 6);
        assert!(progress.is_active());
        assert_eq!(progress.progress(), 0.5);
        assert_eq!(progress.progress_type(), ProgressType::Right);
        // A boolean progress is full or empty, never partial.
        let full = Progress::boolean(Box::new(|| true), ProgressType::Bi, 0, 0);
        assert_eq!(full.progress(), 1.0);
        let empty = Progress::boolean(Box::new(|| false), ProgressType::Bi, 0, 0);
        assert_eq!(empty.progress(), 0.0);
        // `getProgress` caps at one and leaves a negative value alone.
        let over = Progress::new(Box::new(|| 3.0), ProgressType::Bar, 0, 0);
        assert_eq!(over.progress(), 1.0);
        let under = Progress::new(Box::new(|| -1.0), ProgressType::Bar, 0, 0);
        assert_eq!(under.progress(), -1.0);
        // `isActive` is the caller's predicate, and the element's box is the type's size.
        let idle = Progress::new(Box::new(|| 0.0), ProgressType::LargeLeft, 10, 20)
            .with_active(Box::new(|| false));
        assert!(!idle.is_active());
        assert_eq!(idle.rect(), Rect::new(10, 20, 48, 8));
    }
}
