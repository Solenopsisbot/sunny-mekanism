// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Popup windows: `GuiWindow`, its frame buttons, its drag model, and the stack rules the screen
//! applies (`element/window`, 1,542 Java lines minus the filter windows of package D3b).
//!
//! A window is an element that the screen keeps in a separate stack above everything else
//! (`crate::screen::ElementScreen`). It remembers which window it is (`SelectedWindowData`),
//! where it was last left (the [`positions`] store), and how it behaves:
//!
//! - **Snapping**: a window opens where it was last closed, pulled back inside the screen when
//!   that place no longer fits ([`calculate_target`], `GuiWindow.java:45-56`).
//! - **Dragging**: a press on the window's top 18 pixels starts a drag; the drag is clamped so
//!   the window stays inside the scaled screen (`onDrag`, `GuiWindow.java:127-138`).
//! - **Pinning**: a pinnable window shows the pin button and refuses Escape while pinned
//!   (`keyPressed`, `GuiWindow.java:150-160`).
//! - **Closing**: the window saves its relative position, tells its children and its body, and
//!   the screen focuses the next window or clears the selected window
//!   (`close`, `GuiWindow.java:201-209`).
//! - **Interaction strategies** (`NONE`/`CONTAINER`/`ALL`): whether a click that the window did
//!   not take falls through to the container's slots (`GuiWindow.java:100-125`).
//!
//! A window's contents are its [`WindowBody`] plus the children a caller adds. That keeps the
//! ten sub-windows of this package declarative: each is the spec its Java class builds, with its
//! Mekanism size, position and window type.

pub mod filter;
mod frame;
mod positions;
mod sub;
#[cfg(test)]
mod tests;

pub use frame::{WindowButton, WindowButtonAction};
pub use positions::{ClientWindowPositions, MemoryWindowPositions, WindowPositions};
pub use sub::{
    ColorWindow, ConfirmationDialog, CraftingInputs, CraftingWindow, DialogType,
    MekaSuitHelmetOptions, RobitRename, RobitSkinSelect, SideConfigurationWindow, SkinInputs,
    TransporterConfigWindow, UpgradeWindow, WindowSlot, transmission_key,
};

use crate::element::{ClickEvent, DragEvent, DrawCtx, Element, ElementId, ElementState, InputCtx};
use crate::geometry::Rect;
use crate::screen::ScreenFrame;
use mekanism_menus::selected_window::SelectedWindowData;
use mod_api::{ClientHost, DrawContext, Text};

/// How a window treats a click it did not take (`GuiWindow.InteractionStrategy`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum InteractionStrategy {
    /// Swallow every click: nothing behind the window reacts (`NONE`).
    None,
    /// A click in the player's inventory strip still reaches its slot; everything else is
    /// swallowed (`CONTAINER`, the default).
    #[default]
    Container,
    /// A click the window did not take falls through to what is behind it (`ALL`).
    All,
}

impl InteractionStrategy {
    /// Whether a click may reach the container (`allowContainer`).
    pub const fn allow_container(self) -> bool {
        !matches!(self, Self::None)
    }

    /// Whether every click falls through (`allowAll`).
    pub const fn allow_all(self) -> bool {
        matches!(self, Self::All)
    }
}

/// The dim a focus overlay paints over the whole screen (`Color.rgbai(60, 60, 60, 128)`).
pub const OVERLAY_COLOR: u32 = 0x803C_3C3C;

/// The window shadow sprite (`GuiMekanism.SHADOW`).
pub const SHADOW: &str = "mekanism:shadow";
/// The nine-sliced window panel (`GuiMekanism.BASE_BACKGROUND_SLICE`).
pub const BASE_BACKGROUND_SLICE: &str = "mekanism:base";
/// The blur a window that is not on top is covered by (`GuiMekanism.BLUR`).
pub const BLUR: &str = "mekanism:blur";
/// `ARGB.color(0.75F, CommonColors.WHITE)`: the shadow's alpha.
pub const SHADOW_ALPHA: u32 = 0xBFFF_FFFF;
/// `ARGB.color(0.3F, CommonColors.WHITE)`: the blur's alpha.
pub const BLUR_ALPHA: u32 = 0x4CFF_FFFF;

/// The width of the pin button (`GuiPinButton.WIDTH`).
pub const PIN_BUTTON_WIDTH: i32 = 16;
/// The close button's size (`GuiCloseButton`'s 8x8).
pub const CLOSE_BUTTON_SIZE: i32 = 8;
/// A press in the window's top 18 pixels starts a drag (`GuiWindow.java:105`).
pub const TITLE_DRAG_HEIGHT: i32 = 18;
/// The player's inventory occupies the last 90 pixels of a container panel, which a
/// [`InteractionStrategy::Container`] window lets clicks through to (`GuiWindow.java:117`).
pub const INVENTORY_STRIP_HEIGHT: i32 = 90;

/// Where a window opens (`GuiWindow.calculateTarget`, `GuiWindow.java:45-56`).
///
/// A window that has never been moved opens at `default_value`; one whose last place would put
/// its left or top edge off the screen is pulled back to the closest edge, and one whose far edge
/// would overflow is pulled back inside.
pub fn calculate_target(
    last_position: i32,
    start: i32,
    size: i32,
    scaled_size: i32,
    default_value: i32,
) -> i32 {
    if last_position == i32::MAX {
        default_value
    } else if start + last_position < 0 {
        -start
    } else if start + last_position + size > scaled_size {
        scaled_size - start - size
    } else {
        last_position
    }
}

/// What a window's contents can ask of it while drawing.
#[derive(Clone, Copy, Debug)]
pub struct WindowInfo {
    /// The window's rectangle, relative to the panel.
    pub rect: Rect,
    /// Where the title starts (`getTitlePadStart`).
    pub title_pad_start: i32,
    /// Where the title ends (`getTitlePadEnd`).
    pub title_pad_end: i32,
    /// Whether this window paints the dim overlay and owns every click.
    pub focus_overlay: bool,
    /// When the window opened, in milliseconds (`getTimeOpened`), which phases its scrolling
    /// text.
    pub time_opened_ms: u64,
}

impl WindowInfo {
    /// The window's width, which is the width a title is centred in
    /// (`GuiElement.getImageWidth`).
    pub const fn width(&self) -> i32 {
        self.rect.width
    }

    /// The window's height.
    pub const fn height(&self) -> i32 {
        self.rect.height
    }

    /// Draws a centred title at `y` (`GuiWindow.drawTitleText`, `GuiWindow.java:216-223`).
    ///
    /// A focus overlay has no close or pin button, so its title spans the whole width with the
    /// standard 4-pixel pad; any other window's title starts after the buttons and ends at the
    /// body's own trailing pad.
    pub fn draw_title_text(&self, draw: &mut dyn DrawContext, text: &Text, y: i32) {
        if self.focus_overlay {
            crate::text::draw_scrolling_string(
                draw,
                text,
                0,
                y,
                crate::geometry::TextAlignment::Center,
                crate::text::TEXT_TITLE,
                self.width(),
                4,
                false,
                self.time_opened_ms,
            );
        } else {
            let start = self.title_pad_start;
            let width = self.width() - self.title_pad_end - start;
            crate::text::draw_scrolling_string(
                draw,
                text,
                start,
                y,
                crate::geometry::TextAlignment::Center,
                crate::text::TEXT_TITLE,
                width,
                4,
                false,
                self.time_opened_ms,
            );
        }
    }
}

/// What a window's body draws and answers.
///
/// The window owns the frame (shadow, panel, close and pin buttons, drag and close behaviour); a
/// body supplies the contents, like a `GuiWindow` subclass overriding `renderForeground`.
pub trait WindowBody: Send {
    /// Draws the body's foreground, after the children's art and before their own foregrounds.
    fn render_foreground(
        &mut self,
        _draw: &mut dyn DrawContext,
        _window: WindowInfo,
        _mouse: [i32; 2],
    ) {
    }

    /// Draws just above the window's panel and below its children.
    fn render_overlay(&mut self, _draw: &mut dyn DrawContext, _window: WindowInfo) {}

    /// The body gained focus (`onFocused`); a tab re-activates its button here.
    fn on_focused(&mut self) {}

    /// The body lost focus (`onFocusLost`).
    fn on_focus_lost(&mut self) {}

    /// The window is closing; the body stops what it started (`close`).
    fn on_close(&mut self, _host: &dyn ClientHost) {}

    /// A key press the window's children did not take; `false` leaves it to the window (Escape
    /// closes it, unless pinned).
    fn key_pressed(
        &mut self,
        _host: &mut dyn ClientHost,
        _key: &str,
        _repeat: bool,
        _modifiers: u32,
    ) -> bool {
        false
    }
}

/// A body that draws nothing: a window frame with children of the caller's choosing.
#[derive(Debug, Default)]
pub struct EmptyBody;

impl WindowBody for EmptyBody {}

/// A window before it is opened: its size, window type, position, children and body.
pub struct WindowSpec {
    /// The x to open at when the window has never been moved (`GuiWindow`'s `x`).
    pub x: i32,
    /// The y to open at when the window has never been moved.
    pub y: i32,
    /// The window's width.
    pub width: i32,
    /// The window's height.
    pub height: i32,
    /// Which window this is (`SelectedWindowData`).
    pub data: SelectedWindowData,
    /// How clicks it did not take behave.
    pub interaction: InteractionStrategy,
    /// Whether it dims the screen and owns every click.
    pub focus_overlay: bool,
    /// A trailing pad for the title (`getTitlePadEnd`).
    pub title_pad_end: i32,
    /// The children, in the order they are added.
    pub children: Vec<Box<dyn Element>>,
    /// Index into `children` to focus as soon as the window opens (`setFocused(child)` in
    /// `GuiTextFilter.java:34`, `GuiRobitRename.java:26`, etc.).
    pub initial_focus: Option<usize>,
    /// The window's contents.
    pub body: Box<dyn WindowBody>,
}

impl WindowSpec {
    /// A spec for `window_type`, opening at `(x, y)` at `width` by `height`.
    pub fn new(
        window_type: mekanism_menus::selected_window::WindowType,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Self {
        Self {
            x,
            y,
            width,
            height,
            data: SelectedWindowData::new(window_type, 0),
            interaction: InteractionStrategy::Container,
            focus_overlay: false,
            title_pad_end: 0,
            children: Vec::new(),
            initial_focus: None,
            body: Box::new(EmptyBody),
        }
    }

    /// The window's type and index.
    pub fn with_data(mut self, data: SelectedWindowData) -> Self {
        self.data = data;
        self
    }

    /// How clicks fall through.
    pub fn interaction(mut self, interaction: InteractionStrategy) -> Self {
        self.interaction = interaction;
        self
    }

    /// Dim the screen and take every click.
    pub fn focus_overlay(mut self) -> Self {
        self.focus_overlay = true;
        self
    }

    /// A trailing title pad.
    pub fn title_pad_end(mut self, pad: i32) -> Self {
        self.title_pad_end = pad;
        self
    }

    /// Adds a child drawn and hit-tested in panel coordinates.
    pub fn child(mut self, child: Box<dyn Element>) -> Self {
        self.children.push(child);
        self
    }

    /// Focuses `self.children[index]` as soon as the window opens (`GuiWindow.setFocused`).
    pub fn initial_focus(mut self, index: usize) -> Self {
        self.initial_focus = Some(index);
        self
    }

    /// Sets the contents.
    pub fn body(mut self, body: impl WindowBody + 'static) -> Self {
        self.body = Box::new(body);
        self
    }
}

/// Opens `spec` in `frame`, snapping it to where its window was last closed
/// (`GuiWindow`'s constructor, `GuiWindow.java:58-78`).
pub fn build_window(
    spec: WindowSpec,
    frame: ScreenFrame,
    positions: &dyn WindowPositions,
) -> Window {
    let last = positions.last_position(spec.data);
    let target_x = calculate_target(last.x, frame.left, spec.width, frame.gui_width, spec.x);
    let target_y = calculate_target(last.y, frame.top, spec.height, frame.gui_height, spec.y);
    Window::new(spec, target_x, target_y, last.pinned, frame.time_opened_ms)
}

/// What a window asked the screen to do during an event; the screen applies it once the window
/// stack is whole again.
pub enum WindowRequest {
    /// Add this window on top and focus it (`addWindow`).
    Add(Window),
    /// Close the window with this identity (`removeWindow`).
    Close(ElementId),
    /// Raise the window with this identity to the top (`windows.moveUp`).
    Raise(ElementId),
    /// Flip the pin of the window with this identity (`togglePinned`).
    TogglePin(ElementId),
}

/// A popup window (`GuiWindow`).
pub struct Window {
    state: ElementState,
    data: SelectedWindowData,
    pinned: bool,
    interaction: InteractionStrategy,
    focus_overlay: bool,
    title_pad_end: i32,
    time_opened_ms: u64,
    drag_x: f64,
    drag_y: f64,
    prev_dx: i32,
    prev_dy: i32,
    body: Box<dyn WindowBody>,
}

impl Window {
    fn new(spec: WindowSpec, x: i32, y: i32, pinned: bool, time_opened_ms: u64) -> Self {
        let mut state = ElementState::new(Rect::new(x, y, spec.width, spec.height));
        state.is_overlay = true;
        state.active = true;
        state.visible = true;
        if !spec.focus_overlay {
            state
                .children_mut()
                .push(Box::new(WindowButton::close(Rect::new(
                    x + 6,
                    y + 6,
                    CLOSE_BUTTON_SIZE,
                    CLOSE_BUTTON_SIZE,
                ))));
            if spec.data.window_type.can_pin() {
                state
                    .children_mut()
                    .push(Box::new(WindowButton::pin(Rect::new(
                        x + 16,
                        y + 6,
                        PIN_BUTTON_WIDTH,
                        CLOSE_BUTTON_SIZE,
                    ))));
            }
        }
        let frame_children = state.children().len();
        for child in spec.children {
            state.children_mut().push(child);
        }
        let mut window = Self {
            state,
            data: spec.data,
            pinned,
            interaction: spec.interaction,
            focus_overlay: spec.focus_overlay,
            title_pad_end: spec.title_pad_end,
            time_opened_ms,
            drag_x: 0.0,
            drag_y: 0.0,
            prev_dx: 0,
            prev_dy: 0,
            body: spec.body,
        };
        if let Some(child_index) = spec.initial_focus
            && let Some(child) = window.state.children().get(frame_children + child_index)
        {
            let id = child.id();
            window.set_focused(Some(id));
            window.state.children_mut()[frame_children + child_index].tick();
        }
        window
    }

    /// Which window this is (`windowData`).
    pub const fn window_data(&self) -> SelectedWindowData {
        self.data
    }

    /// Whether the player pinned it (`isPinned`).
    pub const fn is_pinned(&self) -> bool {
        self.pinned
    }

    /// Flips the pin (`togglePinned`).
    pub fn toggle_pinned(&mut self) {
        self.pinned = !self.pinned;
    }

    /// Whether the player may pin it (`canPin`).
    pub fn can_pin(&self) -> bool {
        self.data.window_type.can_pin()
    }

    /// How clicks fall through (`getInteractionStrategy`).
    pub const fn interaction(&self) -> InteractionStrategy {
        self.interaction
    }

    /// Whether the window paints the dim overlay and owns every click (`isFocusOverlay`).
    pub const fn is_focus_overlay(&self) -> bool {
        self.focus_overlay
    }

    /// When the window opened, in milliseconds.
    pub const fn time_opened_ms(&self) -> u64 {
        self.time_opened_ms
    }

    /// The window's contents.
    pub fn body_mut(&mut self) -> &mut dyn WindowBody {
        self.body.as_mut()
    }

    /// Where the title starts (`getTitlePadStart`).
    pub fn title_pad_start(&self) -> i32 {
        if self.can_pin() {
            14 + PIN_BUTTON_WIDTH
        } else {
            12
        }
    }

    /// What the body sees.
    pub fn info(&self) -> WindowInfo {
        WindowInfo {
            rect: self.state.rect,
            title_pad_start: self.title_pad_start(),
            title_pad_end: self.title_pad_end,
            focus_overlay: self.focus_overlay,
            time_opened_ms: self.time_opened_ms,
        }
    }

    /// Closes the window: the screen removes it, saves its position and tells the body
    /// (`close`, `GuiWindow.java:201-209`).
    pub fn close(&mut self, ctx: &mut InputCtx<'_>) {
        ctx.screen.request(WindowRequest::Close(self.state.id()));
    }

    /// Hands the closing to the body and the children; the screen calls it while removing the
    /// window.
    pub fn finish_close(&mut self, host: &dyn ClientHost) {
        self.body.on_close(host);
        for i in 0..self.state.children().len() {
            self.state_mut().children_mut()[i].on_window_close();
        }
    }

    /// The window gained focus (`onFocused`).
    pub fn on_focused(&mut self) {
        self.body.on_focused();
    }

    /// The window lost focus (`onFocusLost`).
    pub fn on_focus_lost(&mut self) {
        self.body.on_focus_lost();
    }

    /// Saves the window's relative position and pin state (`windowData.updateLastPosition`).
    pub fn save_position(&self, positions: &dyn WindowPositions) {
        positions.update_last_position(
            self.data,
            self.state.rect.x,
            self.state.rect.y,
            self.pinned,
        );
    }

    /// Paints the blur a window that is not on top is covered by (`renderBlur`,
    /// `GuiWindow.java:179-181`).
    pub fn render_blur(&self, draw: &mut dyn DrawContext) {
        let rect = self.state.rect;
        draw.sprite_whole(
            BLUR,
            [
                rect.x as f32,
                rect.y as f32,
                rect.width as f32,
                rect.height as f32,
            ],
            Some(BLUR_ALPHA),
        );
    }
}

impl Element for Window {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "window"
    }

    /// A focus overlay takes every click, wherever it lands (`GuiConfirmationDialog.isMouseOver`
    /// and `GuiRobitRename.isMouseOver`).
    fn hit_test_panel(&self, local: [i32; 2]) -> bool {
        if self.focus_overlay {
            return true;
        }
        self.hit_test_own(local)
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.state.rect;
        if self.focus_overlay {
            // `MekanismRenderer.renderColorOverlay(graphics, -getGuiLeft(), -getGuiTop(), …)`.
            ctx.draw.fill(
                [
                    -ctx.frame.left as f32,
                    -ctx.frame.top as f32,
                    ctx.frame.gui_width as f32,
                    ctx.frame.gui_height as f32,
                ],
                OVERLAY_COLOR,
            );
        } else {
            ctx.draw.sprite_whole(
                SHADOW,
                [
                    (rect.x - 3) as f32,
                    (rect.y - 3) as f32,
                    (rect.width + 6) as f32,
                    (rect.height + 6) as f32,
                ],
                Some(SHADOW_ALPHA),
            );
        }
        ctx.draw
            .sprite_whole(BASE_BACKGROUND_SLICE, self.button_rect().to_f32(), None);
        self.body.render_overlay(ctx.draw, self.info());
    }

    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        let window = self.info();
        self.body.render_foreground(ctx.draw, window, ctx.mouse);
    }

    /// A press on the window (`GuiWindow.mouseClicked`, `GuiWindow.java:100-125`).
    fn mouse_clicked(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) -> bool {
        let handled = self.dispatch_click_children(ctx, click);
        let rect = self.state.rect;
        let frame = ctx.screen.frame();
        let absolute_x = frame.left + click.x;
        let absolute_y = frame.top + click.y;
        let absolute_top = frame.top + rect.y;
        if self.hit_test_own([click.x, click.y]) {
            if absolute_y < absolute_top + TITLE_DRAG_HEIGHT {
                self.state.set_dragging(true);
                self.drag_x = absolute_x as f64;
                self.drag_y = absolute_y as f64;
                self.prev_dx = 0;
                self.prev_dy = 0;
            }
        } else if !handled && self.interaction.allow_container() && ctx.screen.container_has_slots()
        {
            let in_panel = absolute_x >= frame.left
                && absolute_x < frame.left + frame.image_width
                && absolute_y >= frame.top + frame.image_height - INVENTORY_STRIP_HEIGHT;
            if in_panel {
                // Let the player's inventory slots behind the window take the click.
                return false;
            }
        }
        // A window that does not let everything through swallows the click it did not take.
        handled || !self.interaction.allow_all()
    }

    /// A held pointer moves a dragged window, clamped inside the scaled screen
    /// (`onDrag`, `GuiWindow.java:127-138`).
    fn mouse_dragged(&mut self, ctx: &mut InputCtx<'_>, drag: &DragEvent) -> bool {
        let handled = self.dispatch_drag_children(ctx, drag);
        if !self.state.is_dragging() {
            return handled;
        }
        let frame = ctx.screen.frame();
        let rect = self.state.rect;
        let absolute_x = frame.left + drag.x;
        let absolute_y = frame.top + drag.y;
        let new_dx = (absolute_x as f64 - self.drag_x).round() as i32;
        let new_dy = (absolute_y as f64 - self.drag_y).round() as i32;
        let absolute_left = frame.left + rect.x;
        let absolute_top = frame.top + rect.y;
        let change_x = (new_dx - self.prev_dx).clamp(
            -absolute_left,
            frame.gui_width - (absolute_left + rect.width),
        );
        let change_y = (new_dy - self.prev_dy).clamp(
            -absolute_top,
            frame.gui_height - (absolute_top + rect.height),
        );
        self.prev_dx = new_dx;
        self.prev_dy = new_dy;
        if change_x != 0 || change_y != 0 {
            self.move_by(change_x, change_y);
        }
        true
    }

    /// Escape closes an unpinned window (`keyPressed`, `GuiWindow.java:150-160`).
    fn key_pressed(
        &mut self,
        ctx: &mut InputCtx<'_>,
        key: &str,
        repeat: bool,
        modifiers: u32,
    ) -> bool {
        if self.dispatch_key_children(ctx, key, repeat, modifiers) {
            return true;
        }
        if self.body.key_pressed(ctx.host, key, repeat, modifiers) {
            return true;
        }
        if key == crate::element::ESCAPE_KEY && !repeat && !self.pinned {
            self.close(ctx);
            return true;
        }
        false
    }
}
