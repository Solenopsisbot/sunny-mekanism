// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The buttons whose art or meaning follows a boolean: the toggle, the radio button and the
//! little triangular scroll arrows of the filter lists (`ToggleButton`, `RadioButton`,
//! `FilterSelectButton`).
//!
//! Each keeps a `MekanismButton` and forwards the element trait to it, so the press actions,
//! the label and Enter/Space activation are the base's; what they add is a sprite that depends on
//! a state supplier, a tooltip that names it, and — for the radio button — the pair of beeps
//! Mekanism plays when it turns on and off.

use super::MekanismButton;
use crate::element::{ClickEvent, DrawCtx, Element, ElementState, InputCtx};
use crate::geometry::{Rect, Tooltip};
use mod_api::{ClientHost, Text};

/// `GuiPinButton`'s pinned sprite (`GuiPinButton.PINNED`).
pub const PINNED: &str = "mekanism:button/pinned";
/// `GuiPinButton`'s unpinned sprite (`GuiPinButton.UNPINNED`).
pub const UNPINNED: &str = "mekanism:button/unpinned";
/// The width of a pin button (`GuiPinButton.WIDTH`).
pub const PIN_BUTTON_WIDTH: i32 = 16;

/// `ToggleButton`: an image button that shows one of two sprites depending on a state supplier,
/// whose tooltip names the state (`ToggleButton.java`).
///
/// `GuiPinButton` is this with the pin sprites, `isPinned` and the pin/unpin tooltips
/// (`GuiPinButton.java:9-18`); [`ToggleButton::pin`] builds it.
pub struct ToggleButton {
    button: MekanismButton,
    toggle: &'static str,
    flipped: &'static str,
    toggled: super::SharedSource<bool>,
}

impl ToggleButton {
    /// An 18 by 18 toggle at `(x, y)` (`new ToggleButton(gui, x, y, toggled, onPress, langEntry)`).
    pub const DEFAULT_SIZE: i32 = 18;

    /// A toggle showing `toggle` while off and `flipped` while on, with one tooltip for both
    /// states (`ToggleButton`'s six-argument constructor). Its arguments are Java's, one for one.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        x: i32,
        y: i32,
        size: i32,
        toggle: &'static str,
        flipped: &'static str,
        toggled: impl Fn() -> bool + Send + Sync + 'static,
        on_press: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
        tooltip: Text,
    ) -> Self {
        Self::with_tooltips(
            Rect::new(x, y, size, size),
            toggle,
            flipped,
            toggled,
            on_press,
            Some(tooltip.clone()),
            Some(tooltip),
        )
    }

    /// A toggle of `rect` with a tooltip per state, each `None` for no tooltip
    /// (`ToggleButton`'s width/height constructor).
    #[allow(clippy::too_many_arguments)]
    pub fn with_tooltips(
        rect: Rect,
        toggle: &'static str,
        flipped: &'static str,
        toggled: impl Fn() -> bool + Send + Sync + 'static,
        on_press: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
        yes: Option<Text>,
        no: Option<Text>,
    ) -> Self {
        let toggled = super::shared(toggled);
        let state = toggled.clone();
        let mut button = MekanismButton::new(rect, Text::literal(""), on_press);
        button =
            button.set_tooltip_source(tooltip_for(
                move || {
                    if state() { yes.clone() } else { no.clone() }
                },
            ));
        Self {
            button,
            toggle,
            flipped,
            toggled,
        }
    }

    /// `GuiPinButton`: a 16 by 8 toggle at `(x, y)` showing the pin sprites, with the pin and
    /// unpin tooltips (`GuiPinButton.java:9-18`).
    pub fn pin(
        x: i32,
        y: i32,
        is_pinned: impl Fn() -> bool + Send + Sync + 'static,
        on_toggle_pinned: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
    ) -> Self {
        Self::with_tooltips(
            Rect::new(x, y, PIN_BUTTON_WIDTH, 8),
            UNPINNED,
            PINNED,
            is_pinned,
            on_toggle_pinned,
            Some(Text::translate(crate::lang::PIN, Vec::new())),
            Some(Text::translate(crate::lang::UNPIN, Vec::new())),
        )
    }

    /// The button this one holds.
    pub const fn base(&self) -> &MekanismButton {
        &self.button
    }

    /// The button this one holds, mutably.
    pub const fn base_mut(&mut self) -> &mut MekanismButton {
        &mut self.button
    }

    /// Whether the toggle is on.
    pub fn is_toggled(&self) -> bool {
        (self.toggled)()
    }

    /// Makes the toggle active only while `check` says so (`setCheckActive`), which a screen uses
    /// for a control its machine cannot take right now: the assemblicator's empty/fill toggle is
    /// dead while the machine auto-crafts (`GuiFormulaicAssemblicator.java:78`,
    /// `setCheckActive(() -> !tile.getAutoMode())`).
    pub fn set_check_active(mut self, check: impl Fn() -> bool + Send + 'static) -> Self {
        self.button.apply_check_active(check);
        self
    }

    /// The sprite for the current state (`getResource`: flipped while toggled).
    pub fn sprite(&self) -> &'static str {
        if (self.toggled)() {
            self.flipped
        } else {
            self.toggle
        }
    }
}

impl Element for ToggleButton {
    fn state(&self) -> &ElementState {
        Element::state(&self.button)
    }

    fn state_mut(&mut self) -> &mut ElementState {
        Element::state_mut(&mut self.button)
    }

    fn element_type(&self) -> &'static str {
        "toggle_button"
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
        let count = self.button.state().children().len();
        for index in 0..count {
            self.button.state_mut().children_mut()[index].tick();
        }
    }

    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.button.button_rect().to_f32();
        ctx.draw.sprite_whole(self.sprite(), rect, None);
    }

    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        self.button.refresh_tooltip();
    }
}

/// `RadioButton`: an 8 by 8 radio button, drawn selected, hovered or plain, that beeps off when it
/// was on and on when it was off (`RadioButton.java`).
pub struct RadioButton {
    button: MekanismButton,
    toggled: super::SharedSource<bool>,
}

/// The radio button's plain sprite (`RadioButton.BASE`).
pub const RADIO_BASE: &str = "mekanism:button/radio/base";
/// The sprite while hovered (`RadioButton.HOVERED`).
pub const RADIO_HOVERED: &str = "mekanism:button/radio/hovered";
/// The sprite of a radio group with nothing selected (`RadioButton.NO_SELECTED`).
pub const RADIO_NO_SELECTED: &str = "mekanism:button/radio/no_selected";
/// The sprite while selected (`RadioButton.SELECTED`).
pub const RADIO_SELECTED: &str = "mekanism:button/radio/selected";
/// The radio button's size (`RadioButton.RADIO_SIZE`).
pub const RADIO_SIZE: i32 = 8;
/// The beep a radio button plays when it turns on (`MekanismSounds.BEEP_ON`).
pub const BEEP_ON: &str = "mekanism:gui.digital_beep_on";
/// The beep it plays when it turns off (`MekanismSounds.BEEP_OFF`).
pub const BEEP_OFF: &str = "mekanism:gui.digital_beep_off";

impl RadioButton {
    /// A radio button at `(x, y)` (`new RadioButton(gui, x, y, toggled, onPress,
    /// toggledComponent, altComponent)`).
    pub fn new(
        x: i32,
        y: i32,
        toggled: impl Fn() -> bool + Send + Sync + 'static,
        on_press: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
        toggled_tooltip: Text,
        untoggled_tooltip: Text,
    ) -> Self {
        let toggled = super::shared(toggled);
        let button = MekanismButton::new(
            Rect::new(x, y, RADIO_SIZE, RADIO_SIZE),
            Text::literal(""),
            on_press,
        );
        let state = toggled.clone();
        let button = button.set_tooltip_source(tooltip_for(move || {
            if state() {
                Some(toggled_tooltip.clone())
            } else {
                Some(untoggled_tooltip.clone())
            }
        }));
        Self { button, toggled }
    }

    /// The button this one holds.
    pub const fn base(&self) -> &MekanismButton {
        &self.button
    }

    /// Whether the radio button is on.
    pub fn is_toggled(&self) -> bool {
        (self.toggled)()
    }
}

impl Element for RadioButton {
    fn state(&self) -> &ElementState {
        Element::state(&self.button)
    }

    fn state_mut(&mut self) -> &mut ElementState {
        Element::state_mut(&mut self.button)
    }

    fn element_type(&self) -> &'static str {
        "radio_button"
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
        let count = self.button.state().children().len();
        for index in 0..count {
            self.button.state_mut().children_mut()[index].tick();
        }
    }

    /// The selected, hovered or plain radio sprite, over the button art
    /// (`RadioButton.drawBackground`).
    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        let hovered = ctx.windows_allow() && self.hit_test_panel(ctx.mouse);
        let sprite = if (self.toggled)() {
            RADIO_SELECTED
        } else if hovered {
            RADIO_HOVERED
        } else {
            RADIO_BASE
        };
        ctx.draw
            .sprite_whole(sprite, self.button.button_rect().to_f32(), None);
    }

    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        self.button.refresh_tooltip();
    }

    /// The radio button's own beep, at full volume: `BEEP_OFF` while it is on, `BEEP_ON` while
    /// it is off (`RadioButton`'s constructor).
    fn play_click_sound(&self, ctx: &InputCtx<'_>) {
        let sound = if (self.toggled)() { BEEP_OFF } else { BEEP_ON };
        ctx.play_click(Some(sound), 1.0);
    }
}

/// `FilterSelectButton`: an 11 by 7 arrow that scrolls a filter list, drawn in its hovered colour
/// when the pointer is on it, and only hit where the arrow's triangle actually is
/// (`FilterSelectButton.java`).
pub struct FilterSelectButton {
    button: MekanismButton,
    down: bool,
}

/// The up arrow (`FilterSelectButton.UP_ARROW`).
pub const UP_ARROW: &str = "mekanism:button/filter_arrow/up";
/// The hovered up arrow (`FilterSelectButton.UP_ARROW_HOVERED`).
pub const UP_ARROW_HOVERED: &str = "mekanism:button/filter_arrow/up_hovered";
/// The down arrow (`FilterSelectButton.DOWN_ARROW`).
pub const DOWN_ARROW: &str = "mekanism:button/filter_arrow/down";
/// The hovered down arrow (`FilterSelectButton.DOWN_ARROW_HOVERED`).
pub const DOWN_ARROW_HOVERED: &str = "mekanism:button/filter_arrow/down_hovered";
/// The arrow's size (`FilterSelectButton`'s 11 by 7).
pub const ARROW_SIZE: [i32; 2] = [11, 7];

impl FilterSelectButton {
    /// An arrow at `(x, y)`, pointing down when `down` (`new FilterSelectButton(gui, x, y, down,
    /// onPress)`).
    pub fn new(
        x: i32,
        y: i32,
        down: bool,
        on_press: impl FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send + 'static,
    ) -> Self {
        let button = MekanismButton::bare(Rect::new(x, y, ARROW_SIZE[0], ARROW_SIZE[1]), on_press);
        Self { button, down }
    }

    /// The button this one holds.
    pub const fn base(&self) -> &MekanismButton {
        &self.button
    }

    /// Whether the arrow points down.
    pub const fn is_down(&self) -> bool {
        self.down
    }

    /// Gives the arrow the tooltip a filter row shows, one line per entry
    /// (`upButton.setTooltip(TooltipUtils.create(MOVE_UP, MOVE_TO_TOP))`).
    pub fn with_tooltip(mut self, lines: &[mekanism_api::lang::MekanismLang]) -> Self {
        use mekanism_api::text::LangEntry;
        let lines: Vec<Text> = lines.iter().map(LangEntry::translate).collect();
        self.button = self.button.set_tooltip_source(Box::new(move || {
            Some(crate::geometry::Tooltip::new(lines.clone()))
        }));
        self
    }

    /// Whether `(x, y)`, relative to the arrow's corner, is inside its triangle
    /// (`FilterSelectButton.isMouseOver`).
    pub fn triangle_contains(&self, x: i32, y: i32) -> bool {
        if self.down {
            if y < 2 {
                return true;
            } else if y < 3 {
                return (1..10).contains(&x);
            } else if y < 4 {
                return (2..9).contains(&x);
            } else if y < 5 {
                return (3..8).contains(&x);
            } else if y < 6 {
                return (4..7).contains(&x);
            }
            //else yShifted < 7
            return (5..6).contains(&x);
        }
        // Up arrow
        if y < 1 {
            return (5..6).contains(&x);
        } else if y < 2 {
            return (4..7).contains(&x);
        } else if y < 3 {
            return (3..8).contains(&x);
        } else if y < 4 {
            return (2..9).contains(&x);
        } else if y < 5 {
            return (1..10).contains(&x);
        }
        //else yShifted < 7
        true
    }
}

impl Element for FilterSelectButton {
    fn state(&self) -> &ElementState {
        Element::state(&self.button)
    }

    fn state_mut(&mut self) -> &mut ElementState {
        Element::state_mut(&mut self.button)
    }

    fn element_type(&self) -> &'static str {
        "filter_select_button"
    }

    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        self.button.accept_click(click)
    }

    /// The rectangle **and** the arrow's triangle, so a press in the corner of the box misses
    /// (`FilterSelectButton.isMouseOver`).
    fn hit_test_panel(&self, local: [i32; 2]) -> bool {
        if !self.hit_test_own(local) {
            return false;
        }
        let rect = self.button.rect();
        self.triangle_contains(local[0] - rect.x, local[1] - rect.y)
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
        let count = self.button.state().children().len();
        for index in 0..count {
            self.button.state_mut().children_mut()[index].tick();
        }
    }

    /// The arrow, in its hovered colour when the pointer is over it
    /// (`FilterSelectButton.drawBackground`, which replaces the button art entirely).
    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        let hovered = ctx.windows_allow() && self.hit_test_panel(ctx.mouse);
        let sprite = match (self.down, hovered) {
            (true, true) => DOWN_ARROW_HOVERED,
            (true, false) => DOWN_ARROW,
            (false, true) => UP_ARROW_HOVERED,
            (false, false) => UP_ARROW,
        };
        ctx.draw
            .sprite_whole(sprite, self.button.button_rect().to_f32(), None);
    }

    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        self.button.refresh_tooltip();
    }
}

/// A tooltip source from a supplier that may say there is no tooltip.
fn tooltip_for(source: impl Fn() -> Option<Text> + Send + 'static) -> super::TooltipOptionSource {
    Box::new(move || source().map(Tooltip::line))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;

    fn arrow(down: bool) -> FilterSelectButton {
        FilterSelectButton::new(10, 20, down, |_host, _click| true)
    }

    #[test]
    fn the_arrow_is_only_hit_inside_its_triangle() {
        let down = arrow(true);
        // Row 0 and 1 are the arrow's full width, then it narrows one pixel each side.
        assert!(down.triangle_contains(0, 0));
        assert!(down.triangle_contains(10, 1));
        assert!(down.triangle_contains(1, 2));
        assert!(!down.triangle_contains(0, 2));
        assert!(down.triangle_contains(5, 6));
        assert!(!down.triangle_contains(4, 6));
        // The corner of the 11 by 7 box is outside the triangle, in panel coordinates too.
        assert!(!down.hit_test_panel([10, 26]));
        assert!(down.hit_test_panel([15, 26]));
        let up = arrow(false);
        assert!(up.triangle_contains(5, 0));
        assert!(!up.triangle_contains(4, 0));
        // Below the fifth row the whole width is the arrow's.
        assert!(up.triangle_contains(0, 5));
        assert!(up.triangle_contains(10, 6));
        let _ = Rect::default();
    }

    #[test]
    fn a_toggle_runs_the_active_check_java_gives_it() {
        // `GuiFormulaicAssemblicator.java:78`: the empty/fill toggle is active only while the
        // machine is not in auto mode, and `setCheckActive` fixes `active` at that moment while
        // `tick` re-reads it (`MekanismButton.java:37-47`).
        let auto = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let state = std::sync::Arc::clone(&auto);
        let mut toggle = ToggleButton::with_tooltips(
            Rect::new(44, 75, 16, 16),
            "mekanism:button/empty",
            "mekanism:button/fill",
            || true,
            |_host, _click| true,
            None,
            None,
        )
        .set_check_active(move || !state.load(std::sync::atomic::Ordering::Relaxed));
        assert!(!toggle.base().state().active);
        // Auto mode off: the next tick makes the toggle pressable.
        auto.store(false, std::sync::atomic::Ordering::Relaxed);
        toggle.tick();
        assert!(toggle.base().state().active);
        // A dead control also refuses the key that presses a focused button, which is vanilla's
        // gate (`MekanismButton.java:71-80` checks `active` before Enter or Space).
        auto.store(true, std::sync::atomic::Ordering::Relaxed);
        toggle.tick();
        toggle.base_mut().set_own_focused(true);
        assert!(
            toggle
                .base()
                .activation_click("key.keyboard.space")
                .is_none()
        );
        auto.store(false, std::sync::atomic::Ordering::Relaxed);
        toggle.tick();
        assert!(
            toggle
                .base()
                .activation_click("key.keyboard.space")
                .is_some()
        );
    }

    #[test]
    fn a_toggle_flips_its_sprite() {
        let on = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let state = std::sync::Arc::clone(&on);
        let flipper = std::sync::Arc::clone(&on);
        let pin = ToggleButton::pin(
            0,
            0,
            move || state.load(std::sync::atomic::Ordering::Relaxed),
            move |_host, _click| {
                flipper.fetch_xor(true, std::sync::atomic::Ordering::Relaxed);
                true
            },
        );
        assert_eq!(pin.sprite(), PINNED);
        assert_eq!(pin.state().rect, Rect::new(0, 0, 16, 8));
        assert_eq!(PIN_BUTTON_WIDTH, 16);
        assert_eq!(RADIO_SIZE, 8);
        assert_eq!(ToggleButton::DEFAULT_SIZE, 18);
    }
}
