// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Buttons (`client/gui/element/button`, 656 Java lines): the two bases the mod's screens build
//! every control from, and the concrete buttons this package owns.
//!
//! Mekanism's buttons extend its own `GuiElement` rather than vanilla's `Button`
//! ("so that we can easier utilize common code", `MekanismButton.java:16`), which is why they all
//! inherit the element framework's button art, label placement and click sound. The port keeps
//! that: [`MekanismButton`] is the element with a label, a left (and optional right) press action
//! and the optional "is this button active" check; every other button holds one and only changes
//! what is drawn or which colour the art is multiplied by.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `MekanismButton` | [`MekanismButton`]: the label, both press actions, `setCheckActive` and Enter/Space activation |
//! | `MekanismImageButton` | [`MekanismImageButton`]: the same, with a sprite drawn over the button art |
//! | `TranslationButton` | [`TranslationButton`]: the label from a lang key, art tinted by a colour the screen picks |
//! | `DigitalButton` | [`DigitalButton`]: the digital art, a screen-coloured label that darkens with state, no shadow |
//! | `GuiDumpButton` | [`dump_button`] |
//! | `ToggleButton`, `RadioButton`, `TooltipToggleButton`, `FilterSelectButton` | [`toggles`] |
//! | `BasicColorButton`, `ColorButton`, `TooltipColorButton` | [`colors`] |
//! | `GuiGasMode`, `SideDataButton` | [`machine`] |
//! | `FilterButton`, `MovableFilterButton` | [`filters`] |
//!
//! Two Java classes do not need one of their own: `GuiDumpButton` is an image button with its
//! `NONE` background and its dump interaction ([`dump_button`]), and `TooltipToggleButton` is an
//! image button whose tooltip follows a boolean, which is the base's `tooltip_source`
//! (`MekanismImageButton::with_toggle_tooltip`). `TooltipColorButton` likewise is
//! [`BasicColorButton`] with a tooltip source on top.
//!
//! Rust has no `super`, so a button that reuses `MekanismButton`'s behaviour calls that struct's
//! named helpers (`press_left`, `key_activation`, `refresh_active`) — never
//! `Element::on_click`, which would dispatch into the caller again (D1's `PORTING.md` §5).

mod colors;
mod filters;
mod machine;
mod toggles;

pub use self::colors::{BasicColorButton, ColorButton};
pub use self::filters::{
    FilterButton, FilterFamily, FilterRow, FilterRowPress, FilterRowSource, MovableFilterButton,
    ROW_SIZE, tint_fill,
};
pub use self::machine::{FacingBlock, GuiGasMode, SideDataButton};
pub use self::toggles::{
    BEEP_OFF, BEEP_ON, FilterSelectButton, RADIO_BASE, RADIO_HOVERED, RADIO_NO_SELECTED,
    RADIO_SELECTED, RADIO_SIZE, RadioButton, ToggleButton,
};

use crate::element::{
    ClickCallback, ClickEvent, DrawCtx, Element, ElementState, InputCtx, LEFT_BUTTON, SpriteSource,
    UI_BUTTON_CLICK,
};
use crate::geometry::Rect;
use mekanism_api::SupportsColorMap;
use mekanism_api::text::EnumColor;
use mod_api::{BlockPos, ClientHost, Text};

/// A colour a button's art is multiplied by, read each frame (`getButtonBlitColor`).
pub type ColorSource = Box<dyn Fn() -> u32 + Send>;
pub use crate::element::{SharedSource, shared};
/// The colour a labelled button paints its label with, told whether the pointer is over it
/// (`getButtonTextColor`).
pub type LabelColorSource = Box<dyn Fn(bool) -> u32 + Send>;
/// Whether a button is active, re-read every tick (`setCheckActive`'s `BooleanSupplier`).
pub type ActiveCheck = Box<dyn Fn() -> bool + Send>;
/// A button's tooltip, rebuilt each frame; `None` while it has none (`updateTooltip`).
pub type TooltipOptionSource = Box<dyn Fn() -> Option<crate::geometry::Tooltip> + Send>;

/// Vanilla's `InputWithModifiers.isSelection()`: the keys that press a focused widget — Return,
/// Space and keypad Enter (`InputWithModifiers.java:19-21`, SDL scancodes 40, 44 and 88).
pub const SELECTION_KEYS: [&str; 3] = [
    "key.keyboard.enter",
    "key.keyboard.space",
    "key.keyboard.keypad.enter",
];

/// Whether `key` is one of [`SELECTION_KEYS`].
pub fn is_selection_key(key: &str) -> bool {
    SELECTION_KEYS.contains(&key)
}

/// `MekanismButton`: an element with a label, a left press action, an optional right one and an
/// optional active check.
///
/// Its background is [`crate::element::ButtonBackground::Default`] and its click sound is
/// vanilla's `ui.button.click` (`MekanismButton.java:31-32`).
pub struct MekanismButton {
    state: ElementState,
    label: Text,
    on_left: ClickCallback,
    on_right: Option<ClickCallback>,
    check_active: Option<ActiveCheck>,
    /// The tooltip to show while hovered, read each frame (`updateTooltip` in the buttons whose
    /// tooltip names their state); `None` keeps whatever the caller set.
    tooltip_source: Option<TooltipOptionSource>,
}

impl MekanismButton {
    /// A button at `rect` showing `label` and running `on_left` when pressed
    /// (`MekanismButton`'s five-argument constructor, which makes a right click do the same).
    pub fn new(
        rect: Rect,
        label: impl Into<Text>,
        on_left: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
    ) -> Self {
        Self::with_right(rect, label, on_left, None)
    }

    /// A button whose right click runs `on_right` as well (`MekanismButton`'s seven-argument
    /// constructor).
    pub fn with_right(
        rect: Rect,
        label: impl Into<Text>,
        on_left: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
        on_right: Option<ClickCallback>,
    ) -> Self {
        let mut state = ElementState::new(rect);
        state.button_background = crate::element::ButtonBackground::Default;
        state.click_sound = Some(UI_BUTTON_CLICK);
        Self {
            state,
            label: label.into(),
            on_left: Box::new(on_left),
            on_right,
            check_active: None,
            tooltip_source: None,
        }
    }

    /// A button with no label and no button art, for a control that paints itself
    /// (`setButtonBackground(ButtonBackground.NONE)`).
    pub fn bare(
        rect: Rect,
        on_left: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
    ) -> Self {
        let mut button = Self::new(rect, Text::literal(""), on_left);
        button.state.button_background = crate::element::ButtonBackground::None;
        button
    }

    /// The button's label (`getMessage`).
    pub fn label(&self) -> &Text {
        &self.label
    }

    /// Replaces the label.
    pub fn set_label(&mut self, label: impl Into<Text>) {
        self.label = label.into();
    }

    /// Makes the button active only while `check` says so, re-read every tick (`setCheckActive`).
    pub fn set_check_active(mut self, check: impl Fn() -> bool + Send + 'static) -> Self {
        self.apply_check_active(check);
        self
    }

    /// [`MekanismButton::set_check_active`] on a button a screen already owns in place: what a
    /// subclass that keeps its button to itself (`ToggleButton`, `TranslationButton`) forwards.
    pub fn apply_check_active(&mut self, check: impl Fn() -> bool + Send + 'static) {
        self.state.active = check();
        self.check_active = Some(Box::new(check));
    }

    /// Re-evaluates the active check, as `tick` does (`MekanismButton.java:37-43`).
    pub fn refresh_active(&mut self) {
        if let Some(check) = &self.check_active {
            self.state.active = check();
        }
    }

    /// Gives the button a tooltip that is rebuilt each frame, for the buttons whose tooltip names
    /// their state (`ToggleButton`, `RadioButton` and the tooltip variants).
    pub fn set_tooltip_source(mut self, source: TooltipOptionSource) -> Self {
        self.tooltip_source = Some(source);
        self
    }

    /// The button's own press, after its children declined it.
    pub fn accept_click(&self, click: &ClickEvent) -> bool {
        //Only allow right-clicking if we have a right click behaviour (`isValidClickButton`).
        click.is_left() || (click.is_right() && self.on_right.is_some())
    }

    /// Runs the left press action (`onLeftClick.onClick(this, event, isDoubleClick)`).
    pub fn press_left(&mut self, host: &mut dyn ClientHost, click: &ClickEvent) -> bool {
        (self.on_left)(host, click)
    }

    /// Runs the right press action, if the button has one.
    pub fn press_right(&mut self, host: &mut dyn ClientHost, click: &ClickEvent) -> bool {
        match self.on_right.as_mut() {
            Some(action) => action(host, click),
            None => false,
        }
    }

    /// The press dispatch `MekanismButton.onClick` does: left to its own action, right to the
    /// right one when there is one.
    pub fn press(&mut self, host: &mut dyn ClientHost, click: &ClickEvent) {
        // The button already owns this click, regardless of whether its action changed anything.
        if click.is_left() {
            let _ = self.press_left(host, click);
        } else if click.is_right() && self.on_right.is_some() {
            let _ = self.press_right(host, click);
        }
    }

    /// The key press a focused, visible, active button takes: Return, Space or keypad Enter,
    /// arriving from the middle of its own box (`MekanismButton.java:71-80`).
    ///
    /// `None` means the key is not the button's, and the element framework should fall back to
    /// its children. The caller plays its own click sound before running the press, as Java's
    /// `playDownSound(minecraft.getSoundManager())` does.
    pub fn activation_click(&self, key: &str) -> Option<ClickEvent> {
        if !self.state.active || !self.state.visible || !Element::is_focused(self) {
            return None;
        }
        if !is_selection_key(key) {
            return None;
        }
        let rect = self.button_rect();
        Some(ClickEvent::at_panel(
            rect.x + rect.width / 2,
            rect.y + rect.height / 2,
            LEFT_BUTTON,
        ))
    }

    /// [`MekanismButton::activation_click`] plus the press it stands for: the click sound, then
    /// the left action. `None` when the key is not this button's (`keyPressed`).
    pub fn key_activation(&mut self, ctx: &mut InputCtx<'_>, key: &str) -> Option<bool> {
        let click = self.activation_click(key)?;
        self.play_click_sound(ctx);
        Some(self.press_left(ctx.host, &click))
    }

    /// The tooltip this frame (`updateTooltip`).
    pub fn refresh_tooltip(&mut self) {
        if let Some(source) = &self.tooltip_source {
            self.state.tooltip = source();
        }
    }
}

impl Element for MekanismButton {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "button"
    }

    fn message(&self) -> Option<Text> {
        Some(self.label.clone())
    }

    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        self.accept_click(click)
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        self.press(ctx.host, click);
    }

    fn key_pressed(
        &mut self,
        ctx: &mut InputCtx<'_>,
        key: &str,
        repeat: bool,
        modifiers: u32,
    ) -> bool {
        if let Some(handled) = self.key_activation(ctx, key) {
            return handled;
        }
        self.dispatch_key_children(ctx, key, repeat, modifiers)
    }

    fn tick(&mut self) {
        self.refresh_active();
        // `super.tick()`: the framework's child loop, which no named helper exposes (no `super`
        // in Rust, and this package may not add one to `element`).
        let count = self.state.children().len();
        for index in 0..count {
            self.state_mut().children_mut()[index].tick();
        }
    }

    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        self.refresh_tooltip();
    }
}

/// `MekanismImageButton`: a button whose art is a sprite drawn over the button background
/// (`MekanismImageButton.java`).
///
/// The sprite is read each frame, because Mekanism's subclasses pick it from the machine's state
/// (`getResource`).
pub struct MekanismImageButton {
    button: MekanismButton,
    sprite: SpriteSource,
}

impl MekanismImageButton {
    /// A square image button of `size` (`MekanismImageButton(gui, x, y, size, resource, onPress)`).
    pub fn square(
        x: i32,
        y: i32,
        size: i32,
        sprite: &'static str,
        on_press: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
    ) -> Self {
        Self::new(
            Rect::new(x, y, size, size),
            fixed_sprite(sprite),
            on_press,
            None,
        )
    }

    /// An image button of `rect` (`MekanismImageButton(gui, x, y, width, height, resource,
    /// onLeftClick)`).
    pub fn new(
        rect: Rect,
        sprite: SpriteSource,
        on_press: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
        on_right: Option<ClickCallback>,
    ) -> Self {
        Self {
            button: MekanismButton::with_right(rect, Text::literal(""), on_press, on_right),
            sprite,
        }
    }

    /// An image button whose tooltip follows a boolean, which is `TooltipToggleButton`
    /// (`TooltipToggleButton.java`).
    pub fn with_toggle_tooltip(
        mut self,
        is_toggled: impl Fn() -> bool + Send + 'static,
        yes: Text,
        no: Text,
    ) -> Self {
        let is_toggled = Box::new(is_toggled);
        self.button = self.button.set_tooltip_source(Box::new(move || {
            Some(crate::geometry::Tooltip::line(if is_toggled() {
                yes.clone()
            } else {
                no.clone()
            }))
        }));
        self
    }

    /// Puts the held button through `change`, for a subtype that sets one of its options.
    pub fn map_base(mut self, change: impl FnOnce(MekanismButton) -> MekanismButton) -> Self {
        self.button = change(self.button);
        self
    }

    /// The button this one holds, for a subtype that changes one of its behaviours.
    pub const fn base(&self) -> &MekanismButton {
        &self.button
    }

    /// The button this one holds, mutably.
    pub const fn base_mut(&mut self) -> &mut MekanismButton {
        &mut self.button
    }

    /// The sprite drawn over the button art (`getResource`).
    pub fn sprite(&self) -> &'static str {
        (self.sprite)()
    }

    /// The button's own state, for a subtype's constructor.
    pub(crate) fn state_field(&mut self) -> &mut ElementState {
        Element::state_mut(&mut self.button)
    }
}

impl Element for MekanismImageButton {
    fn state(&self) -> &ElementState {
        Element::state(&self.button)
    }

    fn state_mut(&mut self) -> &mut ElementState {
        Element::state_mut(&mut self.button)
    }

    fn element_type(&self) -> &'static str {
        "image_button"
    }

    fn message(&self) -> Option<Text> {
        Element::message(&self.button)
    }

    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        self.button.accept_click(click)
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        self.button.press(ctx.host, click);
    }

    fn key_pressed(
        &mut self,
        ctx: &mut InputCtx<'_>,
        key: &str,
        repeat: bool,
        modifiers: u32,
    ) -> bool {
        if let Some(handled) = self.button.key_activation(ctx, key) {
            return handled;
        }
        self.dispatch_key_children(ctx, key, repeat, modifiers)
    }

    fn tick(&mut self) {
        self.button.refresh_active();
        let count = self.button.state.children().len();
        for index in 0..count {
            self.button.state_mut().children_mut()[index].tick();
        }
    }

    /// The sprite over the button art (`MekanismImageButton.drawBackground`), drawn in the
    /// foreground because the framework draws an element's own art before its button background
    /// (`Element::render_pass`).
    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.button.button_rect().to_f32();
        ctx.draw.sprite_whole(self.sprite(), rect, None);
    }

    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        self.button.refresh_tooltip();
    }
}

/// `TranslationButton`: a labelled button whose label is a translation, and whose art a colour the
/// screen supplies tints (`TranslationButton.java`).
pub struct TranslationButton {
    button: MekanismButton,
    color: Option<SharedSource<Option<EnumColor>>>,
}

impl TranslationButton {
    /// A button showing `label` (`new TranslationButton(gui, x, y, w, h, ILangEntry, onPress)`).
    pub fn new(
        rect: Rect,
        label: impl Into<Text>,
        on_press: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
    ) -> Self {
        Self::with_color(rect, label, on_press, None)
    }

    /// A button from a language key, which is the Java constructor's own shape.
    pub fn translated(
        rect: Rect,
        key: &'static str,
        on_press: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
    ) -> Self {
        Self::new(rect, Text::translate(key, Vec::new()), on_press)
    }

    /// A button whose art `color` tints, or `None` for the plain button art
    /// (`TranslationButton`'s five-argument-plus-colour constructor).
    pub fn with_color(
        rect: Rect,
        label: impl Into<Text>,
        on_press: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
        color: Option<SharedSource<Option<EnumColor>>>,
    ) -> Self {
        Self {
            button: MekanismButton::new(rect, label, on_press),
            color,
        }
    }

    /// The button this one holds.
    pub const fn base(&self) -> &MekanismButton {
        &self.button
    }

    /// The button this one holds, mutably.
    pub const fn base_mut(&mut self) -> &mut MekanismButton {
        &mut self.button
    }

    /// The label the button shows (`getMessage`), which a screen may change without rebuilding it.
    pub fn label(&self) -> &Text {
        self.button.label()
    }

    /// Replaces the label, for a screen whose button names the machine's state.
    pub fn set_label(&mut self, label: impl Into<Text>) {
        self.button.set_label(label);
    }

    /// Makes the button active only while `check` says so (`setCheckActive`), which is how a
    /// screen greys a control out: the assemblicator's craft buttons while it auto-crafts, and its
    /// empty/fill toggle while the machine is in auto mode
    /// (`GuiFormulaicAssemblicator.java:58-90`).
    pub fn set_check_active(mut self, check: impl Fn() -> bool + Send + 'static) -> Self {
        self.button.apply_check_active(check);
        self
    }

    pub(crate) fn state_field(&mut self) -> &mut ElementState {
        Element::state_mut(&mut self.button)
    }
}

impl Element for TranslationButton {
    fn state(&self) -> &ElementState {
        Element::state(&self.button)
    }

    fn state_mut(&mut self) -> &mut ElementState {
        Element::state_mut(&mut self.button)
    }

    fn element_type(&self) -> &'static str {
        "translation_button"
    }

    fn message(&self) -> Option<Text> {
        Element::message(&self.button)
    }

    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        self.button.accept_click(click)
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        self.button.press(ctx.host, click);
    }

    fn key_pressed(
        &mut self,
        ctx: &mut InputCtx<'_>,
        key: &str,
        repeat: bool,
        modifiers: u32,
    ) -> bool {
        if let Some(handled) = self.button.key_activation(ctx, key) {
            return handled;
        }
        self.dispatch_key_children(ctx, key, repeat, modifiers)
    }

    fn tick(&mut self) {
        self.button.refresh_active();
        let count = self.button.state.children().len();
        for index in 0..count {
            self.button.state_mut().children_mut()[index].tick();
        }
    }

    /// The art tinted by the supplied colour, white when there is none (`getButtonBlitColor`).
    fn button_blit_color(&self) -> u32 {
        match &self.color {
            Some(color) => color().map_or_else(white, |color| color.packed_color()),
            None => white(),
        }
    }

    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        self.button.refresh_tooltip();
    }
}

/// `DigitalButton`: the digital button art with a screen-coloured label that darkens as the button
/// stops being hovered, and no shadow (`DigitalButton.java`).
pub struct DigitalButton {
    button: TranslationButton,
}

impl DigitalButton {
    /// A digital button at `rect` showing `label`.
    pub fn new(
        rect: Rect,
        label: impl Into<Text>,
        on_press: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
    ) -> Self {
        let mut button = TranslationButton::new(rect, label, on_press);
        button.state_field().button_background = crate::element::ButtonBackground::Digital;
        Self { button }
    }

    /// The translation button this one holds.
    pub const fn base(&self) -> &TranslationButton {
        &self.button
    }

    /// The translation button this one holds, mutably.
    pub const fn base_mut(&mut self) -> &mut TranslationButton {
        &mut self.button
    }
}

impl Element for DigitalButton {
    fn state(&self) -> &ElementState {
        Element::state(&self.button)
    }

    fn state_mut(&mut self) -> &mut ElementState {
        Element::state_mut(&mut self.button)
    }

    fn element_type(&self) -> &'static str {
        "digital_button"
    }

    fn message(&self) -> Option<Text> {
        Element::message(&self.button)
    }

    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        Element::is_valid_click_button(&self.button, click)
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        Element::on_click(&mut self.button, ctx, click);
    }

    fn key_pressed(
        &mut self,
        ctx: &mut InputCtx<'_>,
        key: &str,
        repeat: bool,
        modifiers: u32,
    ) -> bool {
        Element::key_pressed(&mut self.button, ctx, key, repeat, modifiers)
    }

    fn tick(&mut self) {
        Element::tick(&mut self.button);
    }

    /// Active and hovered is the screen colour, an idle one is 20% darker and an inactive one 40%
    /// (`DigitalButton.getButtonTextColor`).
    fn button_text_color(&self, mouse: [i32; 2]) -> u32 {
        let base = crate::text::TEXT_SCREEN;
        if !Element::state(&self.button).active {
            return darken(base, 0.4);
        }
        if self.over(mouse) {
            base
        } else {
            darken(base, 0.2)
        }
    }

    fn display_button_text_shadow(&self) -> bool {
        false
    }

    fn button_blit_color(&self) -> u32 {
        Element::button_blit_color(&self.button)
    }

    fn update_tooltip(&mut self, mouse: [i32; 2]) {
        Element::update_tooltip(&mut self.button, mouse);
    }
}

impl DigitalButton {
    /// Whether the pointer is over the button and no window is in the way
    /// (`isMouseOverCheckWindows`).
    fn over(&self, mouse: [i32; 2]) -> bool {
        let state = Element::state(&self.button);
        state.visible && state.rect.contains(mouse[0], mouse[1])
    }
}

/// `GuiDumpButton`: a 21 by 10 image button that asks the machine to dump its contents
/// (`GuiDumpButton.java`).
pub fn dump_button(x: i32, y: i32, pos: BlockPos) -> MekanismImageButton {
    let mut button = MekanismImageButton::new(
        Rect::new(x, y, 21, 10),
        fixed_sprite("mekanism:button/dump"),
        move |host, _click| {
            crate::packets::send_gui_interaction(
                host,
                pos,
                mekanism_network::to_server::gui::GuiInteraction::DumpButton,
                0,
            )
        },
        None,
    );
    button.state_field().button_background = crate::element::ButtonBackground::None;
    button
}

/// A sprite source that always answers `sprite`.
pub(crate) fn fixed_sprite(sprite: &'static str) -> SpriteSource {
    Box::new(move || sprite)
}

/// `CommonColors.WHITE`, the untinted button art.
const fn white() -> u32 {
    0xFFFF_FFFF
}

/// `Color.argb(ARGBCode).darken(0.2).argb()`: the channel-scaled colour `Darken` produces, with
/// alpha kept (`mekanism.common.lib.Color.darken`).
pub(crate) fn darken(argb: u32, amount: f64) -> u32 {
    mekanism_helpers::color::Color::argb_packed(argb as i32)
        .darken(amount)
        .argb() as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_selection_keys_are_returns_space_and_keypad_enter() {
        // `InputWithModifiers.isSelection()`: SDL scancodes 40 (Return), 44 (Space), 88 (KP Enter).
        assert!(is_selection_key("key.keyboard.enter"));
        assert!(is_selection_key("key.keyboard.space"));
        assert!(is_selection_key("key.keyboard.keypad.enter"));
        assert!(!is_selection_key("key.keyboard.escape"));
        assert!(!is_selection_key("key.keyboard.e"));
    }

    #[test]
    fn darkening_scales_every_channel() {
        // `DigitalButton` darkens the screen colour by 0.2 when the pointer leaves. `Color` keeps
        // its channels as `value / 255.0` and rounds on packing, so 0x3C -> 48.0, 0xFE -> 203.2
        // and 0x9A -> 123.2.
        assert_eq!(darken(0xFF3C_FE9A, 0.2), 0xFF30_CB7B);
        // 0.4 of the same: 36.0, 152.4 and 92.4.
        assert_eq!(darken(0xFF3C_FE9A, 0.4), 0xFF24_985C);
        // Alpha is left alone; white by 0 is white.
        assert_eq!(darken(0xFFFF_FFFF, 0.0), 0xFFFF_FFFF);
    }
}
