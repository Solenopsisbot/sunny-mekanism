// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's root-level widget elements (`client/gui/element`), the ones no other package owns:
//! the textured element, the element holder, the inner screen and the small controls built on
//! them ([`controls`]).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `GuiTexturedElement` (64) | [`TexturedElement`], with its `textureOnly`/up/down/right arrow constructors |
//! | `GuiElementHolder` (47) | [`ElementHolder`] and the [`HOLDER`] sprite |
//! | `GuiInnerScreen` (165) | [`InnerScreen`], its `VerticalPositioning` and the [`SCREEN`] sprite |
//! | `GuiDropdown` (169), `GuiBigLight` (25), `GuiScreenSwitch` (26), `GuiArrowSelection` (35), `GuiSecurityLight` (39), `GuiDigitalIconToggle` (40), `GuiColorPickerSlot` (58), `GuiDigitalSwitch` (76), `GuiSlider` (92) | [`controls`] |
//!
//! `GuiInsetElement` and `GuiSideHolder` went to [`crate::tab`] in D1, because the tab frame and
//! D2's gauges share their border arithmetic. `GuiColorPickerSlot` here opens `window::ColorWindow`
//! (D1's frame) and leaves its pickers to E12; the recipe-viewer hooks (`IRecipeViewerRecipeArea`,
//! ghost targets) are E12's, so they are not on the element traits.

pub mod controls;

#[cfg(test)]
mod tests;

pub use controls::{
    ArrowSelection, BigLight, ColorPickerSlot, DigitalIconToggle, DigitalSwitch, Dropdown,
    DropdownOption, IconToggleOption, ScreenSwitch, SecurityLight, SecurityLightElement, Slider,
    SwitchType, ToggleCallback,
};

use crate::element::{DrawCtx, Element, ElementState};
use crate::geometry::{Rect, TextAlignment, Tooltip};
use crate::text::{LINE_HEIGHT, TEXT_SCREEN};
use mod_api::Text;

/// The element holder's sprite, and the background of every list (`element_holder`).
pub const HOLDER: &str = "mekanism:element_holder";
/// The inner screen's sprite (`inner_screen`).
pub const SCREEN: &str = "mekanism:inner_screen";

/// A sprite-only element (`GuiTexturedElement`): an icon, an arrow or a frame fill.
pub struct TexturedElement {
    state: ElementState,
    resource: &'static str,
}

impl TexturedElement {
    /// A textured element at `(x, y)` measuring `width` by `height`.
    pub fn new(resource: &'static str, x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            state: ElementState::new(Rect::new(x, y, width, height)),
            resource,
        }
    }

    /// `textureOnly`: an element that is drawn but takes no clicks.
    pub fn texture_only(resource: &'static str, x: i32, y: i32, width: i32, height: i32) -> Self {
        let mut element = Self::new(resource, x, y, width, height);
        element.state.active = false;
        element
    }

    /// The up arrow, 8 by 10 (`GuiTexturedElement.upArrow`).
    pub fn up_arrow(x: i32, y: i32) -> Self {
        Self::texture_only("mekanism:arrow/up", x, y, 8, 10)
    }

    /// The down arrow, 8 by 9 (`downArrow`).
    pub fn down_arrow(x: i32, y: i32) -> Self {
        Self::texture_only("mekanism:arrow/down", x, y, 8, 9)
    }

    /// The right arrow, 22 by 15 (`rightArrow`).
    pub fn right_arrow(x: i32, y: i32) -> Self {
        Self::texture_only("mekanism:arrow/right", x, y, 22, 15)
    }

    /// The sprite this element draws (`getResource`); an override point in Java for elements
    /// whose icon follows state.
    pub fn resource(&self) -> &'static str {
        self.resource
    }
}

impl Element for TexturedElement {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "textured"
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        // `GuiTexturedElement.drawBackground`: the sprite at the button rectangle.
        let rect = self.button_rect();
        ctx.draw.sprite_whole(self.resource, rect.to_f32(), None);
    }
}

/// The element holder (`GuiElementHolder`): a flat frame behind a group of elements.
pub struct ElementHolder {
    state: ElementState,
}

impl ElementHolder {
    /// A holder at `(x, y)` measuring `width` by `height`; it takes no clicks
    /// (`GuiElementHolder.java:20-23`).
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        let mut state = ElementState::new(Rect::new(x, y, width, height));
        state.active = false;
        Self { state }
    }
}

impl Element for ElementHolder {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "element_holder"
    }

    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.button_rect();
        ctx.draw.sprite_whole(HOLDER, rect.to_f32(), None);
    }

    fn draw_background(&mut self, _ctx: &mut DrawCtx<'_>) {
        // `GuiElementHolder.drawBackground` is empty: the holder paints in `renderWidget`.
    }
}

/// Where [`InnerScreen`] starts its lines (`GuiInnerScreen.VerticalPositioning`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum VerticalPositioning {
    /// Centred in the screen (`CENTERED`).
    Centered,
    /// From the top padding down (`TOP`).
    #[default]
    Top,
    /// Up from the bottom padding (`BOTTOM`).
    Bottom,
}

/// The text and tooltip source an [`InnerScreen`] reads each frame.
pub type LineSource = Box<dyn Fn() -> Vec<Text> + Send>;

/// A framed inner screen with stacked text (`GuiInnerScreen`).
///
/// The screen draws the `inner_screen` sprite and the lines its source returns, scaled and
/// scrolled by [`crate::text::draw_scaled_scrolling_string`]; the padding, line spacing, scale
/// and vertical alignment are the builder settings Java chains.
pub struct InnerScreen {
    state: ElementState,
    render_strings: Option<LineSource>,
    tooltip_strings: Option<LineSource>,
    alignment: TextAlignment,
    vertical: VerticalPositioning,
    spacing: i32,
    padding: i32,
    text_scale: f32,
    max_width_inset: i32,
    last_info: Vec<Text>,
}

impl InnerScreen {
    /// An inner screen at `(x, y)` measuring `width` by `height`, drawing nothing
    /// (`GuiInnerScreen.java:44-47`).
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        let mut state = ElementState::new(Rect::new(x, y, width, height));
        state.active = false;
        Self {
            state,
            render_strings: None,
            tooltip_strings: None,
            alignment: TextAlignment::Left,
            vertical: VerticalPositioning::Top,
            spacing: 0,
            padding: 3,
            text_scale: 1.0,
            max_width_inset: 0,
            last_info: Vec::new(),
        }
    }

    /// A screen with the two-argument form's default format: padding 5, spacing 2, scale 0.8 and
    /// centred vertically (`GuiInnerScreen.java:50-54`, `:88-90`).
    pub fn with_text(
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        render_strings: impl Fn() -> Vec<Text> + Send + 'static,
    ) -> Self {
        let mut screen = Self::new(x, y, width, height);
        screen.render_strings = Some(Box::new(render_strings));
        screen.default_format()
    }

    /// Adds a tooltip source and makes the screen hoverable (`tooltip`,
    /// `GuiInnerScreen.java:56-60`).
    pub fn tooltip(mut self, tooltip_strings: impl Fn() -> Vec<Text> + Send + 'static) -> Self {
        self.tooltip_strings = Some(Box::new(tooltip_strings));
        self.state.active = true;
        self
    }

    /// Replaces the text source (`text`).
    pub fn text(mut self, render_strings: impl Fn() -> Vec<Text> + Send + 'static) -> Self {
        self.render_strings = Some(Box::new(render_strings));
        self
    }

    /// The line spacing after each line (`spacing`).
    pub fn spacing(mut self, spacing: i32) -> Self {
        self.spacing = spacing;
        self
    }

    /// The horizontal alignment of each line (`alignment`).
    pub fn alignment(mut self, alignment: TextAlignment) -> Self {
        self.alignment = alignment;
        self
    }

    /// Where the stack starts (`verticalAlignment`).
    pub fn vertical_alignment(mut self, vertical: VerticalPositioning) -> Self {
        self.vertical = vertical;
        self
    }

    /// No line spacing (`clearSpacing`).
    pub fn clear_spacing(self) -> Self {
        self.spacing(0)
    }

    /// The padding inside the frame (`padding`).
    pub fn padding(mut self, padding: i32) -> Self {
        self.padding = padding;
        self
    }

    /// Draws at full size (`clearScale`).
    pub fn clear_scale(self) -> Self {
        self.text_scale(1.0)
    }

    /// The scale every line is drawn at (`textScale`).
    pub fn text_scale(mut self, text_scale: f32) -> Self {
        self.text_scale = text_scale;
        self
    }

    /// Starts at the top (`clearFormat`).
    pub fn clear_format(mut self) -> Self {
        self.vertical = VerticalPositioning::Top;
        self
    }

    /// Java's default format for a text screen (`defaultFormat`).
    pub fn default_format(self) -> Self {
        self.padding(5)
            .spacing(2)
            .text_scale(0.8)
            .vertical_alignment(VerticalPositioning::Centered)
    }

    /// Shrinks the width a line may use by `inset` on the right, which is how `GuiScreenSwitch`
    /// keeps its text clear of the switch (`getMaxTextWidth` override).
    pub fn set_max_width_inset(&mut self, inset: i32) {
        self.max_width_inset = inset;
    }

    /// The lines the source returns, empty when there is none (`getRenderStrings`).
    pub fn render_strings(&self) -> Vec<Text> {
        self.render_strings
            .as_ref()
            .map(|source| source())
            .unwrap_or_default()
    }

    /// The width row `row` may use (Java's `getMaxTextWidth(int)`).
    pub fn max_text_width(&self, _row: usize) -> i32 {
        self.rect().width - self.max_width_inset
    }

    /// The y of the first line and the height of one line box for `count` lines
    /// (`GuiInnerScreen.renderForeground`'s three vertical placements,
    /// `GuiInnerScreen.java:111-129`).
    pub fn text_box(&self, count: usize) -> (i32, i32) {
        let rect = self.rect();
        let step = LINE_HEIGHT + self.spacing;
        let total = step * count as i32 - self.spacing;
        let min_y = match self.vertical {
            VerticalPositioning::Centered => {
                let center = (rect.height - total) as f32 / 2.0;
                rect.y + center.floor() as i32
            }
            VerticalPositioning::Top => rect.y + self.padding,
            VerticalPositioning::Bottom => rect.bottom() - self.padding - total,
        };
        let max_y = match self.vertical {
            VerticalPositioning::Centered => {
                let center = (rect.height - total) as f32 / 2.0;
                rect.y + LINE_HEIGHT + center.ceil() as i32
            }
            VerticalPositioning::Top | VerticalPositioning::Bottom => min_y + LINE_HEIGHT,
        };
        (min_y, max_y)
    }
}

impl Element for InnerScreen {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "inner_screen"
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.button_rect();
        ctx.draw.sprite_whole(SCREEN, rect.to_f32(), None);
    }

    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        let lines = self.render_strings();
        if lines.is_empty() {
            return;
        }
        let (mut min_y, mut max_y) = self.text_box(lines.len());
        let step = LINE_HEIGHT + self.spacing;
        let rect = self.rect();
        let min_x = rect.x + self.padding;
        let time = ctx.frame.time_opened_ms;
        for (row, line) in lines.iter().enumerate() {
            let max_x = rect.x + self.max_text_width(row) - self.padding;
            crate::text::draw_scaled_scrolling_string_in(
                ctx.draw,
                line,
                min_x,
                min_y,
                max_x,
                max_y,
                self.alignment,
                TEXT_SCREEN,
                false,
                self.text_scale,
                time,
            );
            min_y += step;
            max_y += step;
        }
    }

    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        // `GuiInnerScreen.updateTooltip`: the lines are cached until they change.
        let lines = match self.tooltip_strings.as_ref() {
            Some(source) => source(),
            None => {
                self.last_info.clear();
                self.state.tooltip = None;
                return;
            }
        };
        if lines != self.last_info {
            self.last_info = lines.clone();
            self.state.tooltip = Some(Tooltip::new(lines));
        }
    }
}
