// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The GUI element core: `GuiElement`, its children, focus, tooltips and the click/drag model.
//!
//! Mekanism's screens are trees of `GuiElement`s (`GuiElement.java`): an element knows its
//! position relative to the container panel, a list of children, whether it is visible and
//! active, a tooltip, a button background and click sound, and it dispatches input to its
//! children in reverse order (the last added is on top) — `GuiUtils.findChild`
//! (`GuiUtils.java:56-88`).
//!
//! The port keeps that shape with one trait, [`Element`], and one state struct,
//! [`ElementState`]:
//!
//! - **Coordinates are panel-relative**, on every level. Mekanism draws the whole tree once
//!   translated by the panel's `leftPos`/`topPos` (`GuiElement.java:579-588`) and constructs
//!   every child with `relativeX + offset`, so a child's rectangle is not offset again when the
//!   tree is walked. [`ElementScreen`](crate::screen::ElementScreen) converts the absolute
//!   pointer to panel coordinates once.
//! - **Reverse order** for hit tests, clicks, key presses, characters and pointer hits;
//!   forward order for drawing (so a later child draws above an earlier one).
//! - **Windows intercept**: while a window covers the pointer, an element that is not inside it
//!   is neither hovered nor clicked (`GuiElement.checkWindows`, `GuiElement.java:534-550`).
//!   The walker carries which window covers the pointer and which window it is currently in,
//!   so no element has to search the window list.
//! - **Two draw passes**: a pass below the items and a pass above them
//!   (`renderBackgroundAboveItems`/`renderForegroundAboveItems`, `GuiElement.java:267-301`).
//!
//! Text, colours and the scrolling-line behaviour are [`crate::text`].

use crate::geometry::{Rect, TextAlignment, Tooltip};
use crate::screen::{ElementScreen, ScreenFrame};
use mod_api::{ClientHost, DrawContext, Text};
use std::any::Any;
use std::sync::atomic::{AtomicU64, Ordering};

mod dispatch;
pub use dispatch::{CharEvent, ClickEvent, DragEvent, KeyEvent, ScrollEvent};

/// An element as [`Any`], for the one thing Java does by casting its `syncFrom` argument: naming
/// the previous element's own type again (`(GuiLongGraph) element`).
///
/// A trait method cannot make the cast itself — `&Self` is unsized inside a default body — so this
/// free function upcasts the trait object instead, and one implementation covers every element.
pub fn as_any(element: &dyn Element) -> &dyn Any {
    element
}

/// A stable identity for one element, used for focus and for "is this inside the hovered
/// window" (Java compares object identity; a handle does the same job across the tree).
pub type ElementId = u64;

fn next_element_id() -> ElementId {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Vanilla's key name for Escape (`key.keyboard.escape`), which closes a window that is not
/// pinned (`GuiWindow.java:151-160`).
pub const ESCAPE_KEY: &str = "key.keyboard.escape";

/// Vanilla's left mouse button (`InputConstants.MOUSE_BUTTON_LEFT`).
pub const LEFT_BUTTON: i32 = 0;
/// Vanilla's right mouse button (`InputConstants.MOUSE_BUTTON_RIGHT`).
pub const RIGHT_BUTTON: i32 = 1;

/// The click sound a button element plays, `SoundEvents.UI_BUTTON_CLICK` by default
/// (`GuiElement.java:52`).
pub const UI_BUTTON_CLICK: &str = "minecraft:ui.button.click";

/// The sprite an element paints behind its label (`GuiElement.ButtonBackground`).
///
/// The focused and inactive variants are the base sprite with `_focus`/`_inactive` appended
/// (`GuiElement.java:687-691`), which is why the sprite id is stored once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ButtonBackground {
    /// No background (`NONE`).
    #[default]
    None,
    /// The default button art, `mekanism:button`.
    Default,
    /// The digital button art, `mekanism:button_digital`.
    Digital,
}

impl ButtonBackground {
    /// The base sprite id, `None` for [`ButtonBackground::None`].
    pub const fn base(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Default => Some("mekanism:button"),
            Self::Digital => Some("mekanism:button_digital"),
        }
    }

    /// The hovered or focused sprite (`base.withSuffix("_focus")`).
    pub fn focus(self) -> Option<String> {
        self.base().map(|base| format!("{base}_focus"))
    }

    /// The disabled sprite (`base.withSuffix("_inactive")`).
    pub fn inactive(self) -> Option<String> {
        self.base().map(|base| format!("{base}_inactive"))
    }

    /// The sprite for this state: inactive while `active` is false, the focused one while
    /// `hovered_or_focused`, else the base (`getButtonVariant`, `GuiElement.java:622-629`).
    pub fn variant(self, active: bool, hovered_or_focused: bool) -> Option<String> {
        if !active {
            return self.inactive();
        }
        if hovered_or_focused {
            return self.focus();
        }
        self.base().map(str::to_owned)
    }
}

/// One element's own state: where it is, whether it is shown and interactive, its children and
/// its per-element chrome.
///
/// An element keeps this by value and returns it from [`Element::state`] and
/// [`Element::state_mut`], so every default behaviour in [`Element`] is written once.
pub struct ElementState {
    id: ElementId,
    /// Position and size relative to the container panel (`relativeX`, `relativeY`, `width`,
    /// `height`).
    pub rect: Rect,
    /// Drawn and given input (`AbstractWidget.visible`).
    pub visible: bool,
    /// Interactive (`AbstractWidget.active`); an inactive element's button art is the
    /// `_inactive` sprite and a press does nothing.
    pub active: bool,
    /// Part of an overlay, so children inherit it (`GuiElement.isOverlay`).
    pub is_overlay: bool,
    /// What is painted behind the label (`GuiElement.buttonBackground`).
    pub button_background: ButtonBackground,
    /// The tooltip shown while hovered, if any (`AbstractWidget.tooltip`).
    pub tooltip: Option<Tooltip>,
    /// Whether a press plays the click sound; `None` is silent (`clickSound`).
    pub click_sound: Option<&'static str>,
    /// The click sound's volume; vanilla's `SimpleSoundInstance.forUI` defaults to 0.25
    /// (`GuiElement.java:65-67`).
    pub click_volume: f32,
    /// A press is being held on this element (`isDragging`).
    is_dragging: bool,
    /// This element itself has focus (`AbstractWidget.isFocused`), as its parent recorded it.
    own_focused: bool,
    /// The child that has focus, if any (`focused`).
    focused_child: Option<ElementId>,
    /// Drawn and hit-tested after this element (`children`).
    children: Vec<Box<dyn Element>>,
    /// Only moved and resized with this element; never drawn or hit-tested
    /// (`positionOnlyChildren`).
    position_only_children: Vec<Box<dyn Element>>,
}

impl Default for ElementState {
    fn default() -> Self {
        Self::new(Rect::default())
    }
}

impl ElementState {
    /// A state at `rect`, visible and active, with a fresh identity.
    pub fn new(rect: Rect) -> Self {
        Self {
            id: next_element_id(),
            rect,
            visible: true,
            active: true,
            is_overlay: false,
            button_background: ButtonBackground::None,
            tooltip: None,
            click_sound: None,
            click_volume: 0.25,
            is_dragging: false,
            own_focused: false,
            focused_child: None,
            children: Vec::new(),
            position_only_children: Vec::new(),
        }
    }

    /// This element's identity.
    pub fn id(&self) -> ElementId {
        self.id
    }

    /// The children, bottom first.
    pub fn children(&self) -> &[Box<dyn Element>] {
        &self.children
    }

    /// The children, bottom first, for adding.
    pub fn children_mut(&mut self) -> &mut Vec<Box<dyn Element>> {
        &mut self.children
    }

    /// The position-only children.
    pub fn position_only_children(&self) -> &[Box<dyn Element>] {
        &self.position_only_children
    }

    /// The focused child's identity.
    pub fn focused_child(&self) -> Option<ElementId> {
        self.focused_child
    }

    /// Whether a press is being held on this element (`isDragging`).
    pub const fn is_dragging(&self) -> bool {
        self.is_dragging
    }

    /// Point the focus at child `id`, or nowhere.
    pub fn set_focused_child(&mut self, id: Option<ElementId>) {
        self.focused_child = id;
    }
}

/// One drawing pass: the draw surface, the panel geometry, the pointer and which window covers
/// it.
///
/// The context is handed to every element of the tree in turn; the walker updates `hovered`
/// before each element draws itself and `window_scope` when it enters a window.
pub struct DrawCtx<'a> {
    /// The mounted widget's client while drawing the element tree.
    pub host: Option<&'a dyn ClientHost>,
    /// The draw surface, already translated to the panel's origin.
    pub draw: &'a mut dyn DrawContext,
    /// The panel this tree is in.
    pub frame: ScreenFrame,
    /// The pointer in panel coordinates.
    pub mouse: [i32; 2],
    /// The frame's partial tick.
    pub partial: f32,
    /// Whether this pass draws what belongs above the screen's items
    /// (`onRenderForeground(..., aboveItemsPass)`).
    pub above_items: bool,
    /// Whether the pointer is over this element, set by the walker (`isHovered`).
    pub hovered: bool,
    /// The topmost window under the pointer, if any (`getWindowHovering`).
    pub window_hovering: Option<ElementId>,
    /// The window whose subtree is being walked, if any.
    pub window_scope: Option<ElementId>,
    /// Whether the window being walked is pinned, for its pin button's art.
    pub window_pinned: bool,
}

impl DrawCtx<'_> {
    /// Whether an element that is not inside the covering window may be hovered
    /// (`checkWindows`): no window covers the pointer, or this subtree is that window.
    pub fn windows_allow(&self) -> bool {
        match self.window_hovering {
            None => true,
            Some(hovering) => self.window_scope == Some(hovering),
        }
    }

    /// The pointer in panel coordinates, for hit tests.
    pub fn mouse(&self) -> [i32; 2] {
        self.mouse
    }
}

/// A callback an element stores and runs with the client: a button's press, a tab's click.
pub type HostCallback = Box<dyn FnMut(&mut dyn ClientHost) + Send>;
/// A tab's or button's press callback, told which button was clicked.
pub type ClickCallback = Box<dyn FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send>;
/// A sprite source read each frame, for an icon that follows the machine's state.
pub type SpriteSource = Box<dyn Fn() -> &'static str + Send>;
/// A tooltip source read each frame (`updateTooltip`).
pub type TooltipSource = Box<dyn Fn() -> Tooltip + Send>;
/// A value source one element shares with the closures it installs on itself (a button's sprite,
/// tooltip, sound and label all read the same state): a `Box<dyn Fn>` cannot be cloned, so a
/// shared source is an `Arc` of a thread-safe one.
pub type SharedSource<T> = std::sync::Arc<dyn Fn() -> T + Send + Sync>;
/// A slot's own press, told the click and whether it was a double click (`IClickable.onClick`);
/// `true` means the slot took it.
pub type SlotClick = Box<dyn FnMut(&mut dyn ClientHost, &ClickEvent, bool) -> bool + Send>;
/// A text field's responder, told the new text whenever it changes (`Response`).
pub type TextResponder = Box<dyn FnMut(&str) + Send>;

/// A [`SharedSource`] from a closure.
pub fn shared<T>(source: impl Fn() -> T + Send + Sync + 'static) -> SharedSource<T> {
    std::sync::Arc::new(source)
}

/// One input event's context: the host, the screen it belongs to and the pointer.
pub struct InputCtx<'a> {
    /// The client, for sounds, `millis` and packets.
    pub host: &'a mut dyn ClientHost,
    /// The screen: its panel geometry and its window requests.
    pub screen: &'a mut ElementScreen,
    /// The pointer in panel coordinates.
    pub mouse: [i32; 2],
    /// The topmost window under the pointer, fixed for this event.
    pub window_hovering: Option<ElementId>,
    /// The window whose subtree is being walked, if any.
    pub window_scope: Option<ElementId>,
}

impl InputCtx<'_> {
    /// Whether an element that is not inside the covering window may take this input.
    pub fn windows_allow(&self) -> bool {
        match self.window_hovering {
            None => true,
            Some(hovering) => self.window_scope == Some(hovering),
        }
    }

    /// Play an element's click sound, if it has one (`playDownSound`).
    pub fn play_click(&self, sound: Option<&'static str>, volume: f32) {
        if let Some(sound) = sound {
            let play = mod_api::SoundPlay::ui(sound).with_volume(volume);
            let _ = self.host.play_local_sound(&play, 0);
        }
    }
}

/// The element trait: geometry, children, drawing and input.
///
/// Elements are `Send` because a screen mounts its root as a mod API `ScreenWidget`, which is
/// `Send`; the tree itself stays on the client thread, as the game's screens are. Every callback
/// an element stores is `Send` too.
///
/// A new element is a struct holding an [`ElementState`] plus whatever it needs, with
/// `state`/`state_mut` returning it. Everything else — children placement, hit tests, focus,
/// each input event's child dispatch, the two drawing passes and tooltips — is inherited from
/// this trait's defaults, in Mekanism's order.
///
/// Elements are also [`Any`]: every one of them is `'static`, because the screen owns its tree, and
/// that is what lets a rebuilt element name the previous one ([`as_any`]), as Java's `syncFrom`
/// casts its argument to the subclass it copies (a graph's history, `GuiLongGraph.syncFrom`).
pub trait Element: Send + Any {
    /// The element's own state.
    fn state(&self) -> &ElementState;

    /// The element's own state, mutably.
    fn state_mut(&mut self) -> &mut ElementState;

    /// A name for the class of element, used by [`Element::sync_from`] to match children across
    /// a screen rebuild (`child.getClass()`).
    fn element_type(&self) -> &'static str {
        "element"
    }

    // ---- geometry -------------------------------------------------------------------------

    /// The element's identity.
    fn id(&self) -> ElementId {
        self.state().id()
    }

    /// Position and size relative to the panel (`relativeX`, `relativeY`, `width`, `height`).
    fn rect(&self) -> Rect {
        self.state().rect
    }

    /// The right edge, relative to the panel (`getRelativeRight`).
    fn relative_right(&self) -> i32 {
        self.state().rect.right()
    }

    /// The bottom edge, relative to the panel (`getRelativeBottom`).
    fn relative_bottom(&self) -> i32 {
        self.state().rect.bottom()
    }

    /// Override to paint the button art at a different x than the element's own
    /// (`getButtonX`, `GuiElement.java:499-503`).
    fn button_x(&self) -> i32 {
        self.state().rect.x
    }

    /// Override to paint the button art at a different y (`getButtonY`).
    fn button_y(&self) -> i32 {
        self.state().rect.y
    }

    /// Override to paint the button art narrower (`getButtonWidth`).
    fn button_width(&self) -> i32 {
        self.state().rect.width
    }

    /// Override to paint the button art shorter (`getButtonHeight`).
    fn button_height(&self) -> i32 {
        self.state().rect.height
    }

    /// The box the button art and its label occupy.
    fn button_rect(&self) -> Rect {
        Rect::new(
            self.button_x(),
            self.button_y(),
            self.button_width(),
            self.button_height(),
        )
    }

    /// Whether the pointer is over this element or any child (`isMouseOver`).
    ///
    /// `mouse` is in panel coordinates. Subclasses that must take every click regardless of
    /// position override [`Element::hit_test`].
    fn hit_test(&self, frame: ScreenFrame, mouse: [i32; 2]) -> bool {
        let local = frame.to_panel(mouse);
        self.hit_test_panel(local)
    }

    /// [`Element::hit_test`] in panel coordinates, so a child is tested without another
    /// conversion (`isMouseOver`'s `super.isMouseOver || children`).
    fn hit_test_panel(&self, local: [i32; 2]) -> bool {
        self.hit_test_own(local)
    }

    /// [`Element::hit_test_panel`]'s body: this element's rectangle or any child's. An override
    /// that has to add a rule (a modal window hits everywhere) calls this first, never the trait
    /// method, which would dispatch back to the override.
    fn hit_test_own(&self, local: [i32; 2]) -> bool {
        let state = self.state();
        state.rect.contains(local[0], local[1])
            || state
                .children()
                .iter()
                .rev()
                .any(|child| child.hit_test_panel(local))
    }

    /// Delivers a panel drop in paint order, clipped to this element and its ancestors.
    fn ghost_drop(
        &mut self,
        host: &mut dyn ClientHost,
        point: [i32; 2],
        item: mod_api::ItemKey,
    ) -> bool {
        if !self.state().visible || !self.rect().contains(point[0], point[1]) {
            return false;
        }
        for child in self.state_mut().children_mut().iter_mut().rev() {
            if child.ghost_drop(host, point, item) {
                return true;
            }
        }
        self.accept_ghost(host, point, item)
    }

    fn accept_ghost(
        &mut self,
        _host: &mut dyn ClientHost,
        _point: [i32; 2],
        _item: mod_api::ItemKey,
    ) -> bool {
        false
    }

    /// Moves the element and its children by `(changeX, changeY)` in GUI pixels (`move`,
    /// `GuiElement.java:228-240`). Unlike a resize this changes the relative position too.
    fn move_by(&mut self, change_x: i32, change_y: i32) {
        let moved = self.state().rect.moved(change_x, change_y);
        self.state_mut().rect = moved;
        for i in 0..self.state().children.len() {
            self.state_mut().children[i].move_by(change_x, change_y);
        }
        for i in 0..self.state().position_only_children().len() {
            self.state_mut().position_only_children[i].move_by(change_x, change_y);
        }
    }

    /// The screen moved its panel from `(prev_left, prev_top)` to `(left, top)` (`resize`,
    /// `GuiElement.java:205-213`).
    ///
    /// Elements are laid out relative to the panel, so their relative position does not change;
    /// children are told in case any of them computes its place from the panel's edges.
    fn resize(&mut self, prev_left: i32, prev_top: i32, left: i32, top: i32) {
        for i in 0..self.state().children.len() {
            self.state_mut().children[i].resize(prev_left, prev_top, left, top);
        }
        for i in 0..self.state().position_only_children().len() {
            self.state_mut().position_only_children[i].resize(prev_left, prev_top, left, top);
        }
    }

    // ---- children -------------------------------------------------------------------------

    /// Adds a child on top of the existing ones, inheriting the overlay flag (`addChild`).
    fn adopt_child(&mut self, mut element: Box<dyn Element>) {
        if self.state().is_overlay {
            element.state_mut().is_overlay = true;
        }
        self.state_mut().children_mut().push(element);
    }

    /// Adds a child that is only moved and resized with this element (`addPositionOnlyChild`).
    fn add_position_only_child(&mut self, child: Box<dyn Element>) {
        self.state_mut().position_only_children.push(child);
    }

    /// Whether this element or a descendant has data that must survive a screen rebuild
    /// (`hasPersistentData`); no element does unless it says so.
    fn has_persistent_data(&self) -> bool {
        self.state()
            .children()
            .iter()
            .any(|child| child.has_persistent_data())
    }

    /// Copies persistent data from `previous` into the matching children (`syncFrom`,
    /// `GuiElement.java:250-265`).
    ///
    /// The children lists are assumed to line up; a child is only synced with a previous child
    /// of the same [`Element::element_type`].
    fn sync_from(&mut self, previous: &dyn Element) {
        self.sync_children_from(previous);
    }

    /// [`Element::sync_from`]'s child loop, for an element that also copies its own state and
    /// calls this first (`GuiLongGraph.syncFrom`'s `super.syncFrom(element)`).
    fn sync_children_from(&mut self, previous: &dyn Element) {
        let previous_children = previous.state().children();
        for (index, prior) in previous_children.iter().enumerate() {
            if !prior.has_persistent_data() {
                continue;
            }
            let current = self.state_mut();
            let Some(child) = current.children.get_mut(index) else {
                break;
            };
            if child.element_type() == prior.element_type() {
                child.sync_from(prior.as_ref());
            }
        }
    }

    /// Every window pinned open in a descendant re-opens itself (`openPinnedWindows`); the
    /// window model does this from [`crate::screen::ElementScreen`].
    fn open_pinned_windows(&mut self, _frame: ScreenFrame) {}

    /// A window containing this element closed (`onWindowClose`).
    fn on_window_close(&mut self) {
        for i in 0..self.state().children.len() {
            self.state_mut().children[i].on_window_close();
        }
    }

    /// Called once a tick by the screen (`tick`).
    fn tick(&mut self) {
        for i in 0..self.state().children.len() {
            self.state_mut().children[i].tick();
        }
    }

    // ---- focus ----------------------------------------------------------------------------

    /// Whether this element or its focused child has focus (`isFocused`).
    fn is_focused(&self) -> bool {
        self.state().own_focused || self.state().focused_child().is_some()
    }

    /// The focused child's identity, if any (`getFocused`).
    fn focused(&self) -> Option<ElementId> {
        self.state().focused_child()
    }

    /// Whether this element itself has focus, as its parent recorded it
    /// (`AbstractWidget.isFocused`).
    fn own_focused(&self) -> bool {
        self.state().own_focused
    }

    /// Sets this element's own focus flag (`AbstractWidget.setFocused`); the parent's
    /// [`Element::set_focused`] calls it.
    fn set_own_focused(&mut self, focused: bool) {
        self.state_mut().own_focused = focused;
    }

    /// Gives focus to child `id` and takes it from the previously focused child
    /// (`setFocused`, `GuiElement.java:371-382`).
    fn set_focused(&mut self, id: Option<ElementId>) {
        let previous = self.state().focused_child();
        if previous == id {
            return;
        }
        if let Some(previous) = previous
            && let Some(child) = self.child_mut(previous)
        {
            child.set_own_focused(false);
            child.set_focused(None);
        }
        if let Some(id) = id
            && let Some(child) = self.child_mut(id)
        {
            child.set_own_focused(true);
        }
        self.state_mut().set_focused_child(id);
    }

    /// Clears the focus below this element (`clearFocus`).
    fn clear_focus(&mut self) {
        self.set_focused(None);
    }

    /// The direct child with identity `id`, if this element has it.
    fn child_mut(&mut self, id: ElementId) -> Option<&mut Box<dyn Element>> {
        let state = self.state_mut();
        state
            .children_mut()
            .iter_mut()
            .find(|child| child.id() == id)
    }

    // ---- drawing --------------------------------------------------------------------------

    /// Whether the element's foreground must be drawn in the above-items pass
    /// (`renderForegroundAboveItems`).
    fn renders_foreground_above_items(&self) -> bool {
        self.state().children().iter().any(|child| {
            child.renders_foreground_above_items() || child.renders_background_above_items()
        })
    }

    /// Whether the element's background must be drawn in the above-items pass
    /// (`renderBackgroundAboveItems`); windows already are, so none say so.
    fn renders_background_above_items(&self) -> bool {
        false
    }

    /// Draws under the element's children and above everything else (`renderBackgroundOverlay`);
    /// a window paints its shadow and panel here.
    fn render_background_overlay(&mut self, _ctx: &mut DrawCtx<'_>) {}

    /// Draws the element's own art, at its relative coordinates (`renderWidget`).
    fn render_widget(&mut self, _ctx: &mut DrawCtx<'_>) {}

    /// Draws after the children's art and before their own children (`renderForeground`).
    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        self.draw_button_text(ctx);
    }

    /// Draws the button background when it has one (`drawBackground`, `GuiElement.java:552-556`).
    fn draw_background(&mut self, ctx: &mut DrawCtx<'_>) {
        if self.state().button_background != ButtonBackground::None {
            self.draw_button(ctx);
        }
    }

    /// The panel-relative clip enclosing this element's drawing and its descendants.
    fn viewport(&self) -> Option<Rect> {
        None
    }

    /// Draws one pass of the tree below this element (`onRenderForeground`,
    /// `GuiElement.java:272-292`), then recurses into the children's own foregrounds.
    fn render_pass(&mut self, ctx: &mut DrawCtx<'_>) {
        let Some(viewport) = self.viewport() else {
            self.render_pass_contents(ctx);
            return;
        };
        let mouse = ctx.mouse;
        let result = ctx.draw.with_scissor(viewport.to_f32(), &mut |draw| {
            // Children use panel coordinates for their own hover tests. Keep an offscreen
            // pointer outside a clipped subtree, leaving room for subtraction by the widgets.
            let inside = draw.contains_point(mouse.map(|n| n as f32));
            self.render_pass_contents(&mut DrawCtx {
                draw,
                mouse: if inside { mouse } else { [i32::MIN / 2; 2] },
                hovered: inside && ctx.hovered,
                ..*ctx
            });
        });
        if let Err(error) = result {
            log::warn!("cannot clip the element viewport: {error:?}");
        }
    }

    /// Draws one pass in the element's current viewport.
    fn render_pass_contents(&mut self, ctx: &mut DrawCtx<'_>) {
        if !self.state().visible {
            return;
        }
        if self.renders_foreground_above_items() == ctx.above_items {
            self.render_background_overlay(ctx);
            for i in 0..self.state().children.len() {
                render_shifted(&mut *self.state_mut().children[i], ctx);
            }
            for i in 0..self.state().children.len() {
                self.state_mut().children[i].draw_background(ctx);
            }
            self.render_foreground(ctx);
        }
        for i in 0..self.state().children.len() {
            self.state_mut().children[i].render_pass(ctx);
        }
    }

    /// Draws the button art for this element's state (`drawButton`, `GuiElement.java:635-640`).
    fn draw_button(&mut self, ctx: &mut DrawCtx<'_>) {
        let hovered = ctx.windows_allow() && self.hit_test_panel(ctx.mouse);
        let Some(sprite) = self
            .state()
            .button_background
            .variant(self.state().active, hovered || self.is_focused())
        else {
            return;
        };
        let rect = self.button_rect().to_f32();
        ctx.draw.sprite_whole(
            &sprite,
            [rect[0], rect[1], rect[2], rect[3]],
            Some(self.button_blit_color()),
        );
    }

    /// The colour the button art is multiplied by; white draws it unchanged
    /// (`getButtonBlitColor`).
    fn button_blit_color(&self) -> u32 {
        0xFFFF_FFFF
    }

    /// The colour of the element's label: the override when set, else the active or inactive
    /// button colour (`getLabelTextColor`, `GuiElement.java:593-607`).
    fn label_text_color(&self) -> u32 {
        if self.state().active {
            crate::text::TEXT_ACTIVE_BUTTON
        } else {
            crate::text::TEXT_INACTIVE_BUTTON
        }
    }

    /// The label's colour in this frame (`getButtonTextColor`), by default [`Element::label_text_color`].
    fn button_text_color(&self, _mouse: [i32; 2]) -> u32 {
        self.label_text_color()
    }

    /// Whether the label has a drop shadow (`displayButtonTextShadow`).
    fn display_button_text_shadow(&self) -> bool {
        true
    }

    /// The label, `None` when the element has none (`getMessage` is empty,
    /// `GuiElement.java:609-612`).
    fn message(&self) -> Option<Text> {
        None
    }

    /// `drawButtonText`: the label centred in the button box, sliding when it does not fit.
    fn draw_button_text(&mut self, ctx: &mut DrawCtx<'_>) {
        let Some(message) = self.message() else {
            return;
        };
        let rect = self.button_rect();
        let color = self.button_text_color(ctx.mouse);
        let shadow = self.display_button_text_shadow();
        let time = ctx.frame.time_opened_ms;
        crate::text::draw_scrolling_string_sized(
            ctx.draw,
            &message,
            rect.x,
            rect.y,
            TextAlignment::Center,
            color,
            rect.width,
            rect.height + 1,
            2,
            shadow,
            time,
        );
    }

    /// Where this element's tooltip draws (`getTooltipRectangle`), by default its own rectangle.
    fn tooltip_rect(&self) -> Rect {
        self.rect()
    }

    /// Refreshes the tooltip for this frame (`updateTooltip`); a dynamic tooltip overrides it.
    fn update_tooltip(&mut self, _mouse: [i32; 2]) {}

    /// Draws this element's tooltip, then the tooltips of the hovered children, which draw over
    /// it (`renderToolTip`, `GuiElement.java:315-329`).
    fn render_tooltip(&mut self, ctx: &mut DrawCtx<'_>) {
        self.update_tooltip(ctx.mouse);
        if let Some(tooltip) = self.state().tooltip.as_ref() {
            let rect = self.tooltip_rect();
            let at = [rect.x as f32, rect.y as f32];
            if let Err(error) = ctx.draw.gui_tooltip(&tooltip.lines, at) {
                log::error!("mekanism: could not draw tooltip: {error:?}");
            }
        }
        for i in 0..self.state().children.len() {
            let child = &mut *self.state_mut().children[i];
            if child.hit_test_panel(ctx.mouse) {
                child.render_tooltip(ctx);
            }
        }
    }

    // ---- input ----------------------------------------------------------------------------

    /// A pointer press (`mouseClicked`, `GuiElement.java:434-446`).
    ///
    /// Children are tried from the top down and each is called even if a lower one would have
    /// taken the press (Java relies on that for focus clearing). A press on a child focuses it;
    /// a press on none clears the current focus.
    fn mouse_clicked(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) -> bool {
        self.dispatch_click_children(ctx, click)
    }

    /// [`Element::mouse_clicked`]'s body: the children from the top down, then this element's own
    /// press (`GuiElement.mouseClicked`). An override calls this rather than the trait method, so
    /// it never recurses into itself.
    fn dispatch_click_children(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) -> bool {
        let mut clicked = None;
        for i in (0..self.state().children.len()).rev() {
            if self.state_mut().children[i].mouse_clicked(ctx, click) {
                clicked = Some(self.state().children[i].id());
                break;
            }
        }
        if let Some(id) = clicked {
            self.set_focused(Some(id));
            return true;
        }
        if !self.state().children.is_empty() {
            self.clear_focus();
        }
        self.click_self(ctx, click)
    }

    /// Whether the element's own press is taken by this button (`isValidClickButton`); vanilla's
    /// default is the left button, and Mekanism's tabs also take the right one.
    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        click.is_left()
    }

    /// The element's own press, after its children declined it (`AbstractWidget.mouseClicked`):
    /// an active, visible element whose rectangle or children hold the pointer runs
    /// [`Element::on_click`] and plays its click sound.
    fn click_self(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) -> bool {
        if !self.state().visible || !self.state().active {
            return false;
        }
        if !self.hit_test_panel([click.x, click.y]) {
            return false;
        }
        if !self.is_valid_click_button(click) {
            return false;
        }
        self.on_click(ctx, click);
        self.play_click_sound(ctx);
        true
    }

    /// The element was pressed; subclasses do their work here (`onClick`).
    fn on_click(&mut self, _ctx: &mut InputCtx<'_>, _click: &ClickEvent) {}

    /// A key press (`keyPressed`, `GuiElement.java:448-451`): children from the top down.
    fn key_pressed(
        &mut self,
        ctx: &mut InputCtx<'_>,
        key: &str,
        repeat: bool,
        modifiers: u32,
    ) -> bool {
        self.dispatch_key_children(ctx, key, repeat, modifiers)
    }

    /// [`Element::key_pressed`]'s body, for an override that still wants its children first.
    fn dispatch_key_children(
        &mut self,
        ctx: &mut InputCtx<'_>,
        key: &str,
        repeat: bool,
        modifiers: u32,
    ) -> bool {
        for i in (0..self.state().children.len()).rev() {
            if self.state_mut().children[i].key_pressed(ctx, key, repeat, modifiers) {
                return true;
            }
        }
        false
    }

    /// A typed character (`charTyped`, `GuiElement.java:453-456`): children from the top down.
    fn char_typed(&mut self, ctx: &mut InputCtx<'_>, c: char, modifiers: u32) -> bool {
        self.dispatch_char_children(ctx, c, modifiers)
    }

    /// [`Element::char_typed`]'s body, for an override that still wants its children first.
    fn dispatch_char_children(&mut self, ctx: &mut InputCtx<'_>, c: char, modifiers: u32) -> bool {
        for i in (0..self.state().children.len()).rev() {
            if self.state_mut().children[i].char_typed(ctx, c, modifiers) {
                return true;
            }
        }
        false
    }

    /// Pointer motion with a button held (`onDrag`, `GuiElement.java:458-466`): every child is
    /// told, top down.
    fn mouse_dragged(&mut self, ctx: &mut InputCtx<'_>, drag: &DragEvent) -> bool {
        self.dispatch_drag_children(ctx, drag)
    }

    /// [`Element::mouse_dragged`]'s body, for an override that still wants its children first.
    fn dispatch_drag_children(&mut self, ctx: &mut InputCtx<'_>, drag: &DragEvent) -> bool {
        let mut handled = false;
        for i in (0..self.state().children.len()).rev() {
            handled |= self.state_mut().children[i].mouse_dragged(ctx, drag);
        }
        handled
    }

    /// A pointer release (`onRelease`, `GuiElement.java:468-475`): stop dragging, tell every child.
    fn mouse_released(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) -> bool {
        self.state_mut().set_dragging(false);
        let mut handled = false;
        for i in (0..self.state().children.len()).rev() {
            handled |= self.state_mut().children[i].mouse_released(ctx, click);
        }
        handled
    }

    /// A wheel scroll, from the top child down (`mouseScrolled`).
    fn mouse_scrolled(&mut self, ctx: &mut InputCtx<'_>, scroll: &ScrollEvent) -> bool {
        for i in (0..self.state().children.len()).rev() {
            if self.state_mut().children[i].mouse_scrolled(ctx, scroll) {
                return true;
            }
        }
        false
    }

    /// Whether this element is being held (`isDragging`).
    fn is_dragging(&self) -> bool {
        self.state().is_dragging
    }

    /// Starts or stops holding this element (`setDragging`).
    fn set_dragging(&mut self, dragging: bool) {
        self.state_mut().is_dragging = dragging;
    }

    /// This element's own click sound and volume (`playDownSound`).
    fn play_click_sound(&self, ctx: &InputCtx<'_>) {
        ctx.play_click(self.state().click_sound, self.state().click_volume);
    }
}

impl ElementState {
    /// Starts or stops holding this element (`GuiElement.setDragging`).
    pub fn set_dragging(&mut self, dragging: bool) {
        self.is_dragging = dragging;
    }
}

fn render_shifted(element: &mut dyn Element, ctx: &mut DrawCtx<'_>) {
    if !element.state().visible {
        return;
    }
    let rect = element.rect();
    ctx.hovered = rect.contains(ctx.mouse[0], ctx.mouse[1]);
    element.render_widget(ctx);
}
