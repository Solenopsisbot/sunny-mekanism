// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The MekaSuit HUD (`client/render/hud` and `HUDRenderer`): the lines an item's HUD provider adds,
//! the suit's energy and module icons, the mode-change line, the radius of the radiation overlay and
//! the suit's energy bar.
//!
//! # Where each piece sits
//!
//! Vanilla's HUD is a stack of rows measured up from the bottom of the screen, and Mekanism adds to
//! it from both ends:
//!
//! * a text line per HUD string, stacked up from the bottom left (or right) two pixels in, nine
//!   pixels a line and two more between groups, all inside a `hudScale` pose ([`text_hud_layout`]);
//! * the suit's four armour icons and the two hands' tool icons at `(10, 10)`, forty-eight pixels
//!   apart, each icon next to its percentage ([`energy_icon_positions`]);
//! * one icon per module HUD element, stacked up the right (or left) edge eighteen pixels apart
//!   ([`module_icons`]);
//! * the mode-change line centred above the status rows ([`status_overlay_shift`]);
//! * a red wash over the whole screen whose strength follows the player's radiation
//!   ([`radiation_wash`]);
//! * the suit's energy bar in the status rows' own stack, which it then pushes down by eight
//!   ([`energy_bar`]).
//!
//! # Pixels, not shapes
//!
//! Every number here is vanilla's own unit: one GUI pixel, before the `hudScale` pose. The layout
//! functions return rectangles and offsets and are tested against Mekanism's formulas; the `draw_*`
//! functions paint them through [`DrawContext`], and take what they draw as arguments so that this
//! module never decides *what* a player is wearing.

pub mod layers;

use mod_api::client::hud_layout::{Blend, PoseOp};
use mod_api::{DrawContext, GuiCanvas, GuiDrawError, Text};

/// `MekanismHUD`'s line height: `font.lineHeight`.
pub const LINE_HEIGHT: f32 = 9.0;

/// The gap Mekanism leaves between two HUD string groups.
pub const GROUP_GAP: f32 = 2.0;

/// The distance every HUD string keeps from the screen's edge (`xScale - width - 2`, `2`).
pub const SCREEN_MARGIN: f32 = 2.0;

/// `MekanismStatusOverlay.BASE_TIMER`: a mode-change line stays for five seconds.
pub const STATUS_TIMER: i32 = 5 * 20;

/// Where the mode-change line sits above the status rows at the least (`Math.max(59, …)`).
pub const STATUS_MIN_SHIFT: f32 = 59.0;

/// How much further the mode-change line moves when the action bar is showing (`+14`), and how much
/// higher than the status rows it always sits (`+13`).
pub const STATUS_ABOVE_ROWS: f32 = 13.0;

/// `MekaSuitEnergyLevel`'s bar: the sprite's size, the fill's height and its inset.
pub const ENERGY_BAR_WIDTH: f32 = 81.0;
pub const ENERGY_BAR_HEIGHT: f32 = 6.0;
pub const ENERGY_BAR_FILL_HEIGHT: f32 = 4.0;
pub const ENERGY_BAR_INSET: f32 = 1.0;
/// The fill's full width inside the bar (`79`).
pub const ENERGY_BAR_FILL_WIDTH: f32 = 79.0;
/// What the bar pushes the rest of the status rows down by (`leftHeight += 8`).
pub const ENERGY_BAR_ROW_HEIGHT: i32 = 8;

/// The suit's energy and module icons: where the icon column starts, how far apart two are, and the
/// gap between a module's icon and its text.
pub const ICON_ORIGIN: [f32; 2] = [10.0, 10.0];
pub const ENERGY_ICON_ADVANCE: f32 = 48.0;
pub const MODULE_ICON_ROW: f32 = 18.0;
pub const MODULE_ICON_SIZE: f32 = 16.0;
pub const MODULE_TEXT_OFFSET: f32 = 2.0;
pub const MODULE_TEXT_INSET: f32 = 18.0;
pub const MODULE_TEXT_DROP: f32 = 5.0;
/// The space a module's element keeps for the sound subtitles next to it (`subtitlesWidth + 24`).
pub const MODULE_SUBTITLE_GAP: f32 = 24.0;

/// The compass is drawn 125 pixels across and 80 above the text HUD's lowest point
/// (`screenHeight - 20`, `screenWidth - 125`).
pub const COMPASS_SIZE: f32 = 125.0;
pub const COMPASS_LIFT: f32 = 80.0;

/// `HUDRenderer`'s icon sprites, in armour-slot order: head, chest, legs, feet
/// (`ARMOR_ICONS`), then the held tool's (`TOOL_ICON`).
pub const ARMOUR_ICONS: [&str; 4] = [
    "mekanism:hud/mekasuit_helmet",
    "mekanism:hud/mekasuit_chest",
    "mekanism:hud/mekasuit_leggings",
    "mekanism:hud/mekasuit_boots",
];

/// `HUDRenderer.TOOL_ICON`.
pub const TOOL_ICON: &str = "mekanism:hud/mekatool";

/// `MekaSuitEnergyLevel`'s two sprites: the bar's frame and its fill
/// (`GuiBar.BAR` at `GuiBar.java:22`, `GuiHorizontalPowerBar.ENERGY_BAR` at
/// `GuiHorizontalPowerBar.java:15`).
pub const ENERGY_BAR_SPRITE: &str = "mekanism:bar/base";
pub const ENERGY_FILL_SPRITE: &str = "mekanism:bar/horizontal_power";

/// `CompassPiP.COMPASS` (`CompassPiP.java:30`).
pub const COMPASS_SPRITE: &str = "mekanism:hud/compass";

/// The colour a HUD string is drawn in (`0xFFC8C8C8`).
pub const HUD_TEXT_COLOUR: u32 = 0xFFC8_C8C8;

/// Where the text HUD starts: the first line's `y` inside the scaled pose and how tall the whole
/// stack is (`MekanismHUD.render`).
///
/// The stack is measured from the bottom of the screen: `start = groups * 2 + lines * 9`, the first
/// line at `yScale - start`. `gui` is the screen's size in GUI pixels and `scale` the configured
/// `hudScale`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextHudLayout {
    /// How many lines were laid out (`count`).
    pub lines: usize,
    /// The first line's `y`, in scaled pixels.
    pub first_y: f32,
    /// The scaled screen's width, which the line's `x` is measured in.
    pub x_scale: f32,
    /// The bottom of the stack, in unscaled GUI pixels (`maxTextHeight`), which the module icons sit
    /// above.
    pub bottom: f32,
}

/// Lays the text HUD out (`MekanismHUD.render`): `groups` is each group's line count.
pub fn text_hud_layout(groups: &[usize], gui: [f32; 2], scale: f32) -> TextHudLayout {
    let lines: usize = groups.iter().sum();
    let x_scale = (gui[0] / scale) as i32 as f32;
    let y_scale = (gui[1] / scale) as i32 as f32;
    let start = (groups.len() as i32 * GROUP_GAP as i32) + (lines as i32 * LINE_HEIGHT as i32);
    let y = y_scale - start as f32;
    TextHudLayout {
        lines,
        first_y: y,
        x_scale,
        // `maxTextHeight = (int) (y * hudScale)`.
        bottom: (y * scale) as i32 as f32,
    }
}

/// The `x` a line of `width` takes: two pixels from the left, or from the right when the HUD is
/// reversed (`reverseHud ? xScale - textWidth - 2 : 2`).
pub fn text_hud_x(layout: &TextHudLayout, width: f32, reverse: bool) -> f32 {
    if reverse {
        layout.x_scale - width - SCREEN_MARGIN
    } else {
        SCREEN_MARGIN
    }
}

/// The columns and rows of the suit's energy icons (`HUDRenderer.renderMekaSuitEnergyIcons`).
///
/// `ratios` is, per slot in [`crate::hud::EQUIPMENT_ICON_ORDER`], the item's energy ratio when it
/// shows a percentage. A slot showing nothing takes no space, so the icons after it move left.
pub fn energy_icon_positions(ratios: &[Option<f64>]) -> Vec<[f32; 2]> {
    let mut out = Vec::new();
    let mut x = 0.0;
    for ratio in ratios {
        if ratio.is_some() {
            out.push([x, 0.0]);
            x += ENERGY_ICON_ADVANCE;
        }
    }
    out
}

/// The slots `HUDRenderer` shows an icon for, in order: the four armour slots then both hands.
pub const EQUIPMENT_ICON_ORDER: [&str; 6] =
    ["head", "chest", "legs", "feet", "main_hand", "off_hand"];

/// One module HUD element's place on the screen (`HUDRenderer.renderHUDElement`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModuleElementPlacement {
    /// The icon's top left corner.
    pub icon: [f32; 2],
    /// The text's top left corner.
    pub text: [f32; 2],
}

/// Places one module HUD element: stacked up the right edge, the icon right of the text, or the other
/// way round on a reversed HUD (`renderMekaSuitModuleIcons`).
///
/// `row` counts from zero for the bottom-most element; each row is eighteen pixels up.
pub fn module_element_placement(
    row: usize,
    gui: [f32; 2],
    text_width: f32,
    subtitles_width: f32,
    reverse: bool,
) -> ModuleElementPlacement {
    let cur_y = gui[1] - 10.0 - MODULE_ICON_ROW * row as f32;
    if reverse {
        ModuleElementPlacement {
            icon: [ICON_ORIGIN[0], cur_y],
            text: [ICON_ORIGIN[0] + MODULE_TEXT_INSET, cur_y + MODULE_TEXT_DROP],
        }
    } else {
        let element_width = subtitles_width + MODULE_SUBTITLE_GAP + text_width;
        let x = gui[0] - 10.0 - element_width;
        ModuleElementPlacement {
            icon: [x + text_width + MODULE_TEXT_OFFSET, cur_y],
            text: [x, cur_y + MODULE_TEXT_DROP],
        }
    }
}

/// How far the mode-change line sits above the bottom of the screen
/// (`MekanismStatusOverlay.render`).
///
/// It clears the taller status column, moves up fourteen if the action bar is showing and down
/// fourteen in creative and spectator (where vanilla's selected-item line sits fourteen lower), and
/// then thirteen more so the line is above both.
pub fn status_overlay_shift(
    left_height: f32,
    right_height: f32,
    can_hurt_player: bool,
    overlay_message_visible: bool,
) -> f32 {
    let mut shift = STATUS_MIN_SHIFT.max(left_height.max(right_height));
    if !can_hurt_player {
        shift -= 14.0;
    } else if overlay_message_visible {
        shift += 14.0;
    }
    shift + STATUS_ABOVE_ROWS
}

/// The mode-change line's colour: white at the timer's remaining fraction
/// (`Color.rgbad(1, 1, 1, modeSwitchTimer / (float) BASE_TIMER)`).
pub fn status_overlay_colour(timer: i32) -> u32 {
    let alpha = timer as f32 / STATUS_TIMER as f32;
    (crate::colour::as_8bit_channel(alpha) as u32) << 24 | 0x00FF_FFFF
}

/// The radiation wash's colour at strength `prev` (`RadiationOverlay.render`): a red at 0x70 alpha
/// whose low byte is the strength in 0xFFths.
pub fn radiation_wash_colour(prev: f64) -> u32 {
    let effect = (prev * 0xFF as f64) as u32;
    (0x70_1E_1E << 8) + effect
}

/// Steps the radiation wash towards `severity` by a hundredth a tick (`RadiationOverlay.render`).
pub fn step_radiation(prev: f64, severity: f64) -> f64 {
    if prev < severity {
        severity.min(prev + 0.01)
    } else if prev > severity {
        severity.max(prev - 0.01)
    } else {
        prev
    }
}

/// The radiation wash's strength for a dose's severity: `RadiationScale.getScaledDoseSeverity(dose)
/// * 0.8`.
pub fn radiation_severity(scaled_dose_severity: f64) -> f64 {
    scaled_dose_severity * 0.8
}

/// The suit's energy bar (`MekaSuitEnergyLevel.render`): the frame's rectangle, the fill's, and the
/// status rows' new left height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnergyBar {
    pub frame: [f32; 4],
    pub fill: [f32; 4],
    /// What the left status column becomes.
    pub left_height: i32,
}

/// Where the suit's energy bar goes, for `stored` of `capacity` and the left status column's height
/// (`MekaSuitEnergyLevel.render`).
///
/// The bar spans `x = width / 2 - 91`, sits one row above the feet of the status stack, and its fill
/// is `round(stored / capacity * 79)` pixels wide.
pub fn energy_bar(gui: [f32; 2], left_height: i32, stored: f64, capacity: f64) -> EnergyBar {
    let x = (gui[0] / 2.0) as i32 as f32 - 91.0;
    let y = gui[1] - left_height as f32 + 2.0;
    let ratio = if capacity > 0.0 {
        stored / capacity
    } else {
        0.0
    };
    let length = (ratio * ENERGY_BAR_FILL_WIDTH as f64).round() as f32;
    EnergyBar {
        frame: [x, y, ENERGY_BAR_WIDTH, ENERGY_BAR_HEIGHT],
        fill: [
            x + ENERGY_BAR_INSET,
            y + ENERGY_BAR_INSET,
            length,
            ENERGY_BAR_FILL_HEIGHT,
        ],
        left_height: left_height + ENERGY_BAR_ROW_HEIGHT,
    }
}

/// Where the compass goes: `[x, y]` of its top left corner, given the screen and the text HUD's
/// lowest point (`HUDRenderer.renderHUD`).
pub fn compass_origin(
    gui: [f32; 2],
    max_text_height: f32,
    reverse: bool,
    subtitles_width: f32,
) -> [f32; 2] {
    let pos_x = if reverse {
        gui[0] - COMPASS_SIZE - subtitles_width
    } else {
        25.0
    };
    let pos_y = (gui[1] - 20.0).min(max_text_height) - COMPASS_LIFT;
    [pos_x, pos_y]
}

/// The HUD's jitter from a turn the frame changed by (`HUDRenderer.absSqrt` and `update`).
///
/// A head turn of `diff` degrees moves the whole HUD by `-sqrt(|diff|)`, signed the way the turn went:
/// a nudge rather than a slide.
pub fn jitter(diff: f32) -> f32 {
    let magnitude = diff.abs().sqrt();
    if diff < 0.0 { -magnitude } else { magnitude }
}

/// The tracker `HUDRenderer.update` keeps: the angle it last drew the HUD at, closing a fraction of
/// the gap each frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct JitterTracker {
    yaw: f32,
    pitch: f32,
}

impl JitterTracker {
    /// Advances the tracker by this frame's angles and returns the HUD's offset
    /// (`HUDRenderer.update` then `renderHUD`'s two `absSqrt` calls).
    ///
    /// `jitter` is the configured `hudJitter`; a value of zero or less would divide by zero, which
    /// Mekanism's config minimum rules out, so a non-positive value is treated as one.
    pub fn update(&mut self, y_head_rot: f32, x_rot: f32, jitter: f32) -> [f32; 2] {
        let divisor = if jitter > 0.0 { jitter } else { 1.0 };
        let yaw_offset = -jitter_of(y_head_rot - self.yaw);
        let pitch_offset = -jitter_of(x_rot - self.pitch);
        self.yaw += (y_head_rot - self.yaw) / divisor;
        self.pitch += (x_rot - self.pitch) / divisor;
        [yaw_offset, pitch_offset]
    }

    /// Puts the tracker back on the player's angles, as Mekanism does after a pause
    /// (`lastTick == -1 || gameTime - lastTick > 1 || !tickRateManager().runsNormally()`).
    pub fn reset(&mut self, y_head_rot: f32, x_rot: f32) {
        self.yaw = y_head_rot;
        self.pitch = x_rot;
    }
}

/// [`jitter`] under another name, so [`JitterTracker::update`] reads like Mekanism's.
fn jitter_of(diff: f32) -> f32 {
    jitter(diff)
}

/// Draws the text HUD (`MekanismHUD.render`): each group's lines, nine pixels apart, two more between
/// groups, scaled by `scale`, in [`HUD_TEXT_COLOUR`] with no shadow.
///
/// Returns the layout it used, so the caller can place the icons that sit above it.
pub fn draw_text_hud(
    draw: &mut dyn DrawContext,
    groups: &[Vec<Text>],
    scale: f32,
    reverse: bool,
) -> TextHudLayout {
    let counts: Vec<usize> = groups.iter().map(Vec::len).collect();
    let layout = text_hud_layout(&counts, draw.size(), scale);
    if layout.lines == 0 {
        return layout;
    }
    let mut placed: Vec<(&Text, [f32; 2])> = Vec::with_capacity(layout.lines);
    let mut y = layout.first_y;
    for group in groups {
        for line in group {
            let width = draw.text_width_styled(line);
            placed.push((line, [text_hud_x(&layout, width, reverse), y]));
            y += LINE_HEIGHT;
        }
        y += GROUP_GAP;
    }
    if let Err(error) = draw.draw_gui(&mut |canvas| {
        canvas.scope(&[PoseOp::Scale(scale, scale)], None, &mut |scaled| {
            for (line, at) in &placed {
                scaled.text(line, *at, HUD_TEXT_COLOUR, false)?;
            }
            Ok(())
        })
    }) {
        log::error!("mekanism: draw HUD text: {error:?}");
    }
    layout
}

/// Draws one HUD element onto a live [`GuiCanvas`] so enclosing pose ops (such as the MekaSuit
/// HUD jitter translate) apply to both the icon sprite and its text (`HUDRenderer.java:174-179`).
pub fn draw_hud_element_on_canvas(
    canvas: &mut dyn GuiCanvas,
    placement: ModuleElementPlacement,
    icon: &str,
    text: &Text,
    colour: u32,
) -> Result<(), GuiDrawError> {
    canvas.blit_sprite(
        icon,
        [
            placement.icon[0],
            placement.icon[1],
            MODULE_ICON_SIZE,
            MODULE_ICON_SIZE,
        ],
        None,
        colour,
        Blend::Textured,
    )?;
    canvas.text(text, placement.text, colour, false)
}

/// Draws one HUD element: its icon, then its text, tinted with the element's colour
/// (`HUDRenderer.renderHUDElement`).
pub fn draw_hud_element(
    draw: &mut dyn DrawContext,
    placement: ModuleElementPlacement,
    icon: &str,
    text: &Text,
    colour: u32,
) {
    // An unavailable sprite draws nothing.
    draw.sprite_whole(
        icon,
        [
            placement.icon[0],
            placement.icon[1],
            MODULE_ICON_SIZE,
            MODULE_ICON_SIZE,
        ],
        Some(colour),
    );
    // A HUD element's text is drawn in its own colour, next to the icon's row.
    if let Err(error) =
        draw.draw_gui(&mut |canvas| canvas.text(text, placement.text, colour, false))
    {
        log::error!("mekanism: draw HUD text: {error:?}");
    }
}

/// Draws the suit's energy icons (`HUDRenderer.renderMekaSuitEnergyIcons`): each showing slot's icon
/// and its percentage.
///
/// `entries` is `(slot index into EQUIPMENT_ICON_ORDER, ratio)` for the slots that show one; the icon
/// is the suit piece's for an armour slot and the tool's for a hand.
pub fn draw_energy_icons(draw: &mut dyn DrawContext, entries: &[(usize, f64)], colour: u32) {
    let origin = [ICON_ORIGIN[0], ICON_ORIGIN[1]];
    for (column, (slot, ratio)) in entries.iter().enumerate() {
        let x = origin[0] + ENERGY_ICON_ADVANCE * column as f32;
        let icon = match slot {
            0..=3 => ARMOUR_ICONS[*slot],
            _ => TOOL_ICON,
        };
        let text = Text::literal(percent_text(*ratio));
        draw_hud_element(
            draw,
            ModuleElementPlacement {
                icon: [x, origin[1]],
                text: [x + MODULE_TEXT_INSET, origin[1] + MODULE_TEXT_DROP],
            },
            icon,
            &text,
            colour,
        );
    }
}

/// The text of a percentage HUD element (`IClientModuleHelper.hudElementPercent`): the ratio in
/// percent, rounded down as Java's `(int)` does.
pub fn percent_text(ratio: f64) -> String {
    format!("{}%", (ratio * 100.0) as i64)
}

/// Java's `TextUtils.getPercent(ratio)` (`TextUtils.java:21-23`): `Math.round(ratio * 100)`
/// formatted as a percentage (`HUDRenderer.java:122` via `ClientModuleHelper.hudElementPercent`).
pub fn percent_text_rounded(ratio: f64) -> String {
    format!("{}%", (ratio * 100.0).round() as i64)
}

/// Draws the suit's energy bar (`MekaSuitEnergyLevel.render`): the frame, then the fill.
pub fn draw_energy_bar(draw: &mut dyn DrawContext, bar: &EnergyBar) {
    // An unavailable sprite draws nothing.
    draw.sprite_whole(ENERGY_BAR_SPRITE, bar.frame, None);
    if bar.fill[2] > 0.0 {
        // An unavailable sprite draws nothing.
        draw.sprite_whole(ENERGY_FILL_SPRITE, bar.fill, None);
    }
}

/// Draws the radiation wash (`RadiationOverlay.render`, `MekanismRenderer.renderColorOverlay`): the
/// whole screen in [`radiation_wash_colour`].
pub fn draw_radiation_wash(draw: &mut dyn DrawContext, prev: f64) {
    let [width, height] = draw.size();
    draw.fill([0.0, 0.0, width, height], radiation_wash_colour(prev));
}

/// Draws the mode-change line (`MekanismStatusOverlay.render`): centred above the status rows, in
/// its fading white.
pub fn draw_status_overlay(
    draw: &mut dyn DrawContext,
    text: &Text,
    timer: i32,
    left_height: f32,
    right_height: f32,
    can_hurt_player: bool,
    overlay_message_visible: bool,
) {
    let [width, height] = draw.size();
    let component_width = draw.text_width_styled(text);
    let shift = status_overlay_shift(
        left_height,
        right_height,
        can_hurt_player,
        overlay_message_visible,
    );
    let x = (width - component_width) / 2.0;
    let y = height - shift;
    let argb = status_overlay_colour(timer);
    if let Err(error) = draw.draw_gui(&mut |canvas| canvas.text(text, [x, y], argb, false)) {
        log::error!("mekanism: draw HUD text: {error:?}");
    }
}

/// The HUD colour settings a MekaSuit module element takes its colour from
/// (`MekanismConfig.client.hudColor`, `hudWarningColor`, `hudDangerColor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HudColours {
    pub regular: u32,
    pub warning: u32,
    pub danger: u32,
}

impl HudColours {
    /// Mekanism's own defaults (`ClientConfig`): `0x40F5F0` regular, `0xFFDD4F` warning and
    /// `0xFF383C` danger, all opaque.
    pub const DEFAULT: Self = Self {
        regular: 0xFF40_F5F0,
        warning: 0xFFFF_DD4F,
        danger: 0xFFFF_383C,
    };

    /// Builds [`HudColours`] from live `ClientConfig` values (`HUDElement.java:41-59`,
    /// `Color.java:21-36, 70-80`): packs `opacity` (`0.0..=1.0`, rounded to `0..=255`) into the
    /// alpha byte of all three configured RGB colours.
    pub fn from_config(regular_rgb: i32, warning_rgb: i32, danger_rgb: i32, opacity: f32) -> Self {
        let alpha = ((opacity.clamp(0.0, 1.0) * 255.0).round() as u32 & 0xFF) << 24;
        Self {
            regular: alpha | ((regular_rgb as u32) & 0x00FF_FFFF),
            warning: alpha | ((warning_rgb as u32) & 0x00FF_FFFF),
            danger: alpha | ((danger_rgb as u32) & 0x00FF_FFFF),
        }
    }

    /// The colour of a [`mekanism_api::gear::HudColor`] (`Module.addHUDElements`'
    /// `getColor`), with the faded colour at half brightness.
    pub fn of(&self, colour: mekanism_api::gear::HudColor) -> u32 {
        use mekanism_api::gear::HudColor;
        match colour {
            HudColor::Regular => self.regular,
            HudColor::Faded => darken(self.regular, 0.5),
            HudColor::Warning => self.warning,
            HudColor::Danger => self.danger,
        }
    }
}

/// A colour at `factor` of its brightness (`ColorAtlas`'s faded entries).
fn darken(argb: u32, factor: f32) -> u32 {
    let channel = |shift: u32| {
        let value = (argb >> shift) & 0xFF;
        ((value as f32 * factor) as u32).min(0xFF) << shift
    };
    (argb & 0xFF00_0000) | channel(16) | channel(8) | channel(0)
}

/// The colour a percentage element takes (`hudElementPercent`): [`HudColour`] danger at or below
/// 0.1, warning at or below 0.2, regular above.
pub fn percent_colour(ratio: f64, colours: &HudColours) -> u32 {
    use mekanism_api::gear::HudColor;
    if ratio <= 0.1 {
        colours.of(HudColor::Danger)
    } else if ratio <= 0.2 {
        colours.of(HudColor::Warning)
    } else {
        colours.of(HudColor::Regular)
    }
}

/// `MekanismConfig.client.hudScale`'s default: the text HUD is drawn at six tenths.
pub const HUD_SCALE_DEFAULT: f32 = 0.6;
/// `MekanismConfig.client.hudOpacity`'s default, and the value under which nothing draws (`< 0.05`).
pub const HUD_OPACITY_DEFAULT: f32 = 0.4;
pub const HUD_OPACITY_HIDE: f32 = 0.05;
/// `MekanismConfig.client.hudJitter`'s default.
pub const HUD_JITTER_DEFAULT: f32 = 6.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_hud_stacks_up_from_the_bottom() {
        // Three lines in two groups: start = 2 * 2 + 3 * 9 = 31, so the first line is 31 up.
        let layout = text_hud_layout(&[2, 1], [320.0, 240.0], 1.0);
        assert_eq!(layout.lines, 3);
        assert_eq!(layout.first_y, 209.0);
        assert_eq!(layout.bottom, 209.0);
        // At half scale the screen is twice as tall in scaled pixels, and the bottom is the scaled
        // first line back in GUI pixels.
        let layout = text_hud_layout(&[2, 1], [320.0, 240.0], 0.5);
        assert_eq!(layout.first_y, 240.0 / 0.5 - 31.0);
        assert_eq!(layout.bottom, (layout.first_y * 0.5) as i32 as f32);
        // No lines: the stack starts at the bottom.
        assert_eq!(text_hud_layout(&[], [320.0, 240.0], 1.0).first_y, 240.0);
    }

    #[test]
    fn a_line_keeps_two_pixels_from_its_edge() {
        let layout = text_hud_layout(&[1], [320.0, 240.0], 1.0);
        assert_eq!(text_hud_x(&layout, 40.0, false), 2.0);
        // Reversed: the line's right end is two pixels from the right edge.
        assert_eq!(text_hud_x(&layout, 40.0, true), 320.0 - 40.0 - 2.0);
    }

    #[test]
    fn an_energy_icon_takes_forty_eight_pixels_and_nothing_takes_none() {
        let positions = energy_icon_positions(&[Some(0.5), None, Some(0.1)]);
        assert_eq!(positions, vec![[0.0, 0.0], [48.0, 0.0]]);
        assert_eq!(energy_icon_positions(&[None, None]), Vec::<[f32; 2]>::new());
    }

    #[test]
    fn a_module_element_stacks_up_the_right_edge() {
        // The bottom element, one module with a 30-pixel line, no subtitles, on a 320x240 screen.
        let bottom = module_element_placement(0, [320.0, 240.0], 30.0, 0.0, false);
        // Its width is 24 + 30 = 54, so it starts at 320 - 10 - 54 = 256.
        assert_eq!(bottom.text, [256.0, 230.0 + 5.0]);
        assert_eq!(bottom.icon, [256.0 + 30.0 + 2.0, 230.0]);
        // The next is eighteen pixels higher.
        let next = module_element_placement(1, [320.0, 240.0], 30.0, 0.0, false);
        assert_eq!(next.text[1], 212.0 + 5.0);
        // Reversed, the icon and the text sit at the left edge, the icon left of the text.
        let reversed = module_element_placement(0, [320.0, 240.0], 30.0, 0.0, true);
        assert_eq!(reversed.text, [28.0, 235.0]);
        assert_eq!(reversed.icon, [10.0, 230.0]);
    }

    #[test]
    fn the_mode_line_clears_the_status_rows() {
        // Both columns at vanilla's 39: the minimum of 59 wins, then thirteen more.
        assert_eq!(status_overlay_shift(39.0, 39.0, true, false), 72.0);
        // A tall status stack moves it up with the stack.
        assert_eq!(status_overlay_shift(70.0, 40.0, true, false), 83.0);
        // Creative: fourteen lower.
        assert_eq!(status_overlay_shift(39.0, 39.0, false, false), 58.0);
        // The action bar showing: fourteen higher.
        assert_eq!(status_overlay_shift(39.0, 39.0, true, true), 86.0);
    }

    #[test]
    fn the_mode_line_fades_over_its_five_seconds() {
        // The timer starts at 100 ticks: full white, opaque.
        assert_eq!(status_overlay_colour(STATUS_TIMER), 0xFFFF_FFFF);
        // `ARGB.as8BitChannel(0.5)` is 127, not 128: `Mth.floor(0.5 * 255)`.
        assert_eq!(status_overlay_colour(50), 0x7FFF_FFFF);
        assert_eq!(status_overlay_colour(0), 0x00FF_FFFF);
    }

    #[test]
    fn the_radiation_wash_steps_a_hundredth_a_tick() {
        // Below the target: a hundredth closer, never past it.
        assert_eq!(step_radiation(0.0, 0.5), 0.01);
        assert_eq!(step_radiation(0.495, 0.5), 0.5);
        // Above it: a hundredth back down.
        assert_eq!(step_radiation(0.5, 0.0), 0.49);
        assert_eq!(step_radiation(0.005, 0.0), 0.0);
        // The severity is the scaled dose's, softened by a fifth.
        assert_eq!(radiation_severity(1.0), 0.8);
        // Half strength puts 0x7F in the low byte of the wash.
        assert_eq!(radiation_wash_colour(0.5), 0x701E_1E7F);
        assert_eq!(radiation_wash_colour(1.0), 0x701E_1EFF);
    }

    #[test]
    fn the_energy_bar_sits_above_the_status_rows() {
        // 320x240, 39 tall, half full: x = 160 - 91 = 69, y = 240 - 39 + 2 = 203.
        let bar = energy_bar([320.0, 240.0], 39, 50.0, 100.0);
        assert_eq!(bar.frame, [69.0, 203.0, 81.0, 6.0]);
        // The fill is inset one pixel and 79 * 0.5 rounds to 40.
        assert_eq!(bar.fill, [70.0, 204.0, 40.0, 4.0]);
        // The status rows move down by eight.
        assert_eq!(bar.left_height, 47);
        // A full bar is 79 wide; an empty one still draws its frame.
        assert_eq!(energy_bar([320.0, 240.0], 39, 100.0, 100.0).fill[2], 79.0);
        assert_eq!(energy_bar([320.0, 240.0], 39, 0.0, 100.0).fill[2], 0.0);
        // No capacity means no bar at all: the caller checks that before drawing.
        assert_eq!(energy_bar([320.0, 240.0], 39, 5.0, 0.0).fill[2], 0.0);
    }

    #[test]
    fn the_compass_pins_above_the_text_hud() {
        // At 320x240 with a 200-tall text HUD: min(220, 200) - 80 = 120.
        assert_eq!(
            compass_origin([320.0, 240.0], 200.0, false, 0.0),
            [25.0, 120.0]
        );
        // Reversed and with subtitles: 320 - 125 - 40 = 155.
        assert_eq!(
            compass_origin([320.0, 240.0], 200.0, true, 40.0),
            [155.0, 120.0]
        );
        // With a short text HUD the screen's own limit wins: min(220, 240) - 80.
        assert_eq!(
            compass_origin([320.0, 240.0], 240.0, false, 0.0),
            [25.0, 140.0]
        );
    }

    #[test]
    fn the_jitter_follows_the_turns_direction() {
        assert_eq!(jitter(0.0), 0.0);
        assert_eq!(jitter(4.0), 2.0);
        assert_eq!(jitter(-4.0), -2.0);
        // A tracker that has not moved jitters by nothing and stays put.
        let mut tracker = JitterTracker::default();
        assert_eq!(tracker.update(0.0, 0.0, 10.0), [0.0, 0.0]);
        // One ten-degree turn at jitter 10: the HUD moves by -sqrt(10), and the tracker closes a
        // tenth of the gap.
        let offset = tracker.update(10.0, 0.0, 10.0);
        assert!((offset[0] + 10.0_f32.sqrt()).abs() < 1e-6);
        // After a reset the tracker is on the player's angles, so nothing jitters.
        tracker.reset(10.0, 0.0);
        assert_eq!(tracker.update(10.0, 0.0, 10.0), [0.0, 0.0]);
    }

    #[test]
    fn a_percentage_element_is_coloured_by_its_ratio() {
        let colours = HudColours::DEFAULT;
        assert_eq!(percent_colour(0.1, &colours), colours.danger);
        assert_eq!(percent_colour(0.05, &colours), colours.danger);
        assert_eq!(percent_colour(0.15, &colours), colours.warning);
        assert_eq!(percent_colour(0.21, &colours), colours.regular);
        // The faded colour is half brightness, alpha kept.
        assert_eq!(
            colours.of(mekanism_api::gear::HudColor::Faded),
            darken(colours.regular, 0.5)
        );
        assert_eq!(percent_text(0.5), "50%");
        assert_eq!(percent_text(0.999), "99%");
    }
}
