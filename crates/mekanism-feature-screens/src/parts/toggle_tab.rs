// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiInsetToggleElement` (`tab/GuiInsetToggleElement.java`) and the two toggled tabs the QIO
//! viewer hangs off its panel: `GuiTargetDirectionTab` (38 lines) and `GuiToggleClientConfigTab`
//! (44).
//!
//! A toggled tab is an inset element whose icon swaps while its condition holds
//! (`GuiInsetToggleElement.getOverlay`) and whose tooltip names the *next* state, which is why both
//! tabs' tooltips are described "backwards" in `GuiQIOItemViewer`. The condition is the caller's:
//! the viewer's shift-click destination (E16) and two client config values (A4).
//!
//! The art is D1's [`Tab`](mekanism_gui::tab::Tab)'s: a 26-wide holder strip tinted by the tab's
//! colour, the button art over an 18-pixel icon square, then the icon. `Tab` takes its icon and
//! colour from a [`TabKind`](mekanism_gui::tab::TabKind), and neither of these is a kind, so the
//! frame is restated here (see `PORTING.md` §4).

use mekanism_gui::element::{
    ButtonBackground, ClickCallback, ClickEvent, DrawCtx, Element, ElementState, InputCtx,
};
use mekanism_gui::geometry::{Rect, Tooltip};
use mekanism_gui::tab::{InsetGeometry, colors};
use mod_api::Text;

/// The tab's icon square (`GuiInsetToggleElement`'s `innerSize`).
pub const ICON_SIZE: i32 = 18;

/// A tab that swaps its icon and tooltip with a condition and runs the caller's press.
pub struct ToggleTab {
    state: ElementState,
    left: bool,
    colour: u32,
    sprite: &'static str,
    flipped: &'static str,
    toggled: Box<dyn Fn() -> bool + Send>,
    on_tooltip: Option<Text>,
    off_tooltip: Option<Text>,
    action: Option<ClickCallback>,
}

impl ToggleTab {
    /// A toggle tab at `(x, y)` measuring 26 by 18, its icon `sprite` while `toggled` is false and
    /// `flipped` while it holds, its stripe `colour`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        x: i32,
        y: i32,
        left: bool,
        colour: u32,
        sprite: &'static str,
        flipped: &'static str,
        toggled: impl Fn() -> bool + Send + 'static,
    ) -> Self {
        let mut state = ElementState::new(Rect::new(x, y, 26, 18));
        state.click_sound = Some(mekanism_gui::element::UI_BUTTON_CLICK);
        state.active = true;
        state.button_background = ButtonBackground::Default;
        Self {
            state,
            left,
            colour,
            sprite,
            flipped,
            toggled: Box::new(toggled),
            on_tooltip: None,
            off_tooltip: None,
            action: None,
        }
    }

    /// The tooltips, `on` while the condition holds (`GuiToggleClientConfigTab`'s
    /// `trueTooltip`/`falseTooltip`).
    pub fn tooltips(mut self, on: Text, off: Text) -> Self {
        self.on_tooltip = Some(on);
        self.off_tooltip = Some(off);
        self
    }

    /// The press action (`onClick`); a tab that takes a press returns `true`.
    pub fn on_click(
        mut self,
        action: impl FnMut(&mut dyn mod_api::ClientHost, &ClickEvent) -> bool + Send + 'static,
    ) -> Self {
        self.action = Some(Box::new(action));
        self
    }

    /// Whether the tab sticks out of the panel's left edge.
    pub const fn is_left(&self) -> bool {
        self.left
    }

    /// The inset geometry of the tab (`GuiInsetElement`'s border arithmetic).
    pub fn inset(&self) -> InsetGeometry {
        InsetGeometry::new(
            self.state.rect.x,
            self.state.rect.y,
            self.state.rect.height,
            ICON_SIZE,
            self.left,
        )
    }

    /// The icon shown right now (`getOverlay`).
    pub fn current_sprite(&self) -> &'static str {
        if (self.toggled)() {
            self.flipped
        } else {
            self.sprite
        }
    }
}

impl Element for ToggleTab {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "toggle_tab"
    }

    fn button_x(&self) -> i32 {
        self.inset().icon_rect(self.left).x
    }

    fn button_y(&self) -> i32 {
        self.inset().icon_rect(self.left).y
    }

    fn button_width(&self) -> i32 {
        ICON_SIZE
    }

    fn button_height(&self) -> i32 {
        ICON_SIZE
    }

    /// Hovered exactly on the icon, not anywhere in the strip (`GuiInsetElement.isMouseOver`).
    fn hit_test_panel(&self, local: [i32; 2]) -> bool {
        self.state.active
            && self.state.visible
            && self.inset().icon_contains(self.left, local[0], local[1])
    }

    /// The stripe, the button art, then the icon (`GuiInsetElement.drawBackground`).
    fn draw_background(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.state.rect;
        let holder = if self.left {
            "mekanism:holder_left"
        } else {
            "mekanism:holder_right"
        };
        ctx.draw.sprite_whole(
            holder,
            [
                rect.x as f32,
                rect.y as f32,
                rect.width as f32,
                rect.height as f32,
            ],
            Some(self.colour),
        );
        let icon = self.inset().icon_rect(self.left);
        let hovered = ctx.windows_allow() && self.hit_test_panel(ctx.mouse);
        if let Some(sprite) =
            ButtonBackground::Default.variant(self.state.active, hovered || self.is_focused())
        {
            ctx.draw.sprite_whole(
                &sprite,
                [
                    icon.x as f32,
                    icon.y as f32,
                    icon.width as f32,
                    icon.height as f32,
                ],
                None,
            );
        }
        let sprite = self.current_sprite();
        ctx.draw.sprite_whole(
            sprite,
            [
                icon.x as f32,
                icon.y as f32,
                icon.width as f32,
                icon.height as f32,
            ],
            None,
        );
    }

    fn render_widget(&mut self, _ctx: &mut DrawCtx<'_>) {}

    /// The tooltip names the state the press leads to (`updateTooltip`).
    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        let line = if (self.toggled)() {
            self.on_tooltip.as_ref()
        } else {
            self.off_tooltip.as_ref()
        };
        self.state.tooltip = line.map(|line| Tooltip::line(line.clone()));
    }

    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        self.action.is_some() && click.is_left()
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        if let Some(action) = self.action.as_mut() {
            // The tab owns this click even when the action changes nothing.
            action(ctx.host, click);
        }
    }
}

/// The QIO viewer's two client-config tabs' stripe colour: `SpecialColors.TAB_JEI_REJECTS_TARGET`,
/// registered with no colour, so the atlas' default white (`tab::colors::TAB_DEFAULT`).
pub const CONFIG_TAB_COLOUR: u32 = colors::TAB_DEFAULT;

/// `GuiTargetDirectionTab`'s stripe colour: `SpecialColors.TAB_TARGET_DIRECTION`, also registered
/// with no colour.
pub const TARGET_DIRECTION_COLOUR: u32 = colors::TAB_DEFAULT;

/// `GuiTargetDirectionTab`'s two icons: `button/crafting_in` and `button/crafting_out`.
pub const CRAFTING_IN: &str = "mekanism:button/crafting_in";
/// The other direction's icon.
pub const CRAFTING_OUT: &str = "mekanism:button/crafting_out";

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(left: bool) -> ToggleTab {
        ToggleTab::new(
            if left { -26 } else { 200 },
            60,
            left,
            TARGET_DIRECTION_COLOUR,
            CRAFTING_IN,
            CRAFTING_OUT,
            || true,
        )
    }

    #[test]
    fn the_icon_is_the_toggle_and_sits_inside_the_strip() {
        // `GuiInsetElement`'s border is `(26 - 18) / 2` = 4, plus one pixel towards the panel for a
        // left tab and one away for a right one (`getButtonX`).
        let left = tab(true);
        assert_eq!(left.inset().border(), 4);
        assert_eq!(left.button_x(), -26 + 4 + 1);
        assert_eq!(left.button_y(), 60 + 4);
        let right = tab(false);
        assert_eq!(right.button_x(), 200 + 4 - 1);
        // The toggle swaps the icon (`getOverlay`: `isToggled ? flipped : overlay`).
        assert_eq!(left.current_sprite(), CRAFTING_OUT);
        let untoggled = ToggleTab::new(
            -26,
            60,
            true,
            TARGET_DIRECTION_COLOUR,
            CRAFTING_IN,
            CRAFTING_OUT,
            || false,
        );
        assert_eq!(untoggled.current_sprite(), CRAFTING_IN);
    }

    #[test]
    fn the_tab_is_hovered_on_its_icon_only() {
        // `GuiInsetElement.isMouseOver` tests the 18-pixel icon square, so the strip's border pixel
        // is not part of it.
        let left = tab(true);
        assert!(left.hit_test_panel([-26 + 5, 60 + 4]));
        assert!(!left.hit_test_panel([-26, 60]));
        assert!(!left.hit_test_panel([-26 + 4, 60 + 4]));
    }

    #[test]
    fn the_tooltip_names_the_state_the_press_leads_to() {
        // `GuiToggleClientConfigTab.updateTooltip`: `config.get() ? trueTooltip : falseTooltip`.
        let mut on = ToggleTab::new(
            -26,
            60,
            true,
            CONFIG_TAB_COLOUR,
            CRAFTING_IN,
            CRAFTING_OUT,
            || true,
        )
        .tooltips(Text::literal("on"), Text::literal("off"));
        on.update_tooltip([0, 0]);
        assert!(on.state().tooltip.is_some());
        let mut off = ToggleTab::new(
            -26,
            60,
            true,
            CONFIG_TAB_COLOUR,
            CRAFTING_IN,
            CRAFTING_OUT,
            || false,
        )
        .tooltips(Text::literal("on"), Text::literal("off"));
        off.update_tooltip([0, 0]);
        assert!(off.state().tooltip.is_some());
    }
}
