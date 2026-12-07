// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Generator-specific GUI elements that extend Mekanism's base widget kit:
//!
//! - [`SideHolder`] (`client/gui/element/GuiSideHolder`): the 26-wide left/right side strip that
//!   holds a generator's armour slots behind the slot boxes (`GuiSideHolder.java:11-69`);
//! - [`StateTexture`] (`client/gui/element/GuiStateTexture`): the solar and wind generators'
//!   16 by 16 on/off icon;
//! - [`HeatTab`] (`client/gui/element/tab/GuiHeatTab`): the 26 by 26 temperature-unit tab whose
//!   icon, tooltip and press step the client's temperature unit;
//! - [`TurbineTabButton`] (`client/gui/element/tab/GuiTurbineTab`): the turbine's main/stats tab
//!   buttons.

use std::sync::Arc;

use mekanism_api::temperature::TemperatureUnit;
use mekanism_gui::element::{
    ClickCallback, ClickEvent, DrawCtx, Element, ElementState, InputCtx, LEFT_BUTTON, RIGHT_BUTTON,
};
use mekanism_gui::geometry::{Rect, Tooltip};
use mod_api::ClientHost;

/// Width of a [`SideHolder`] strip (`GuiSideHolder.java:33`: `super(gui, x, y, 26, height)`).
pub const SIDE_HOLDER_WIDTH: i32 = 26;

/// Left-edge holder sprite (`GuiSideHolder.HOLDER_LEFT`).
pub const HOLDER_LEFT: &str = "mekanism:holder_left";

/// Right-edge holder sprite (`GuiSideHolder.HOLDER_RIGHT`).
pub const HOLDER_RIGHT: &str = "mekanism:holder_right";

/// Default tint of `SpecialColors.TAB_ARMOR_SLOTS` (white, `TAB_DEFAULT`).
pub const TAB_ARMOR_SLOTS_COLOUR: u32 = mekanism_gui::tab::colors::TAB_DEFAULT;

/// `GuiSideHolder` (`GuiSideHolder.java:11-69`): a 26-wide decorative side strip hanging off the
/// panel's left or right edge. When `slot_holder` is `true`, it draws during `render_widget` so it
/// paints behind slot icons rather than over them; otherwise it draws during `draw_background`.
pub struct SideHolder {
    state: ElementState,
    left: bool,
    slot_holder: bool,
    color: u32,
}

impl SideHolder {
    /// Creates a side holder (`GuiSideHolder.create(gui, x, y, height, left, slotHolder, color)`).
    pub fn new(x: i32, y: i32, height: i32, left: bool, slot_holder: bool, color: u32) -> Self {
        let mut state = ElementState::new(Rect::new(x, y, SIDE_HOLDER_WIDTH, height));
        state.active = false;
        Self {
            state,
            left,
            slot_holder,
            color,
        }
    }

    /// The simple generators' left-edge armour sidebar holder
    /// (`GuiSideHolder.create(this, -26, 6, 98, true, true, SpecialColors.TAB_ARMOR_SLOTS)`).
    pub fn armor_slots() -> Self {
        Self::new(-26, 6, 98, true, true, TAB_ARMOR_SLOTS_COLOUR)
    }

    /// The holder sprite (`GuiSideHolder.getResource`).
    pub const fn sprite(&self) -> &'static str {
        if self.left { HOLDER_LEFT } else { HOLDER_RIGHT }
    }

    /// Whether this holder renders behind slots (`slotHolder`).
    pub const fn is_slot_holder(&self) -> bool {
        self.slot_holder
    }

    /// The ARGB tint applied to the holder sprite (`getTabColor`).
    pub const fn color(&self) -> u32 {
        self.color
    }

    fn draw(&self, ctx: &mut DrawCtx<'_>) {
        ctx.draw
            .sprite_whole(self.sprite(), self.state.rect.to_f32(), Some(self.color));
    }
}

impl Element for SideHolder {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "side_holder"
    }

    /// `GuiSideHolder.renderWidget`: slot holders draw here so they appear behind slots.
    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        if self.slot_holder {
            self.draw(ctx);
        }
    }

    /// `GuiSideHolder.drawBackground`: non-slot holders draw here.
    fn draw_background(&mut self, ctx: &mut DrawCtx<'_>) {
        if !self.slot_holder {
            self.draw(ctx);
        }
    }
}

/// The 16 by 16 frame `GuiStateTexture` puts its icon in (`super(stateHolder, gui, x, y, 16, 16)`).
pub const STATE_TEXTURE_SIZE: i32 = 16;

/// The holder sprite behind the icon (`MekanismGenerators.rl("state/holder")`).
pub const STATE_HOLDER: &str = "mekanismgenerators:state/holder";

/// How far the icon is inset in its holder (`relativeX + 2`, `width - 4`).
pub const STATE_TEXTURE_INSET: i32 = 2;

/// The heat tab's frame: 26 by 26 on the panel's left edge (`super(Mekanism.rl("tab/heat_info_k"),
/// gui, -26, 109, 26, 26)`).
pub const HEAT_TAB_SIZE: [i32; 4] = [-26, 109, 26, 26];

/// The heat tab's icon per temperature unit (`Mekanism.rl("tab/heat_info_" + type.getTabName())`).
pub fn heat_tab_sprite(unit: TemperatureUnit) -> String {
    mekanism_gui::tab::heat_tab_sprite(unit).to_owned()
}

/// `GuiStateTexture` (31 lines): a 16 by 16 holder whose icon is one of two sprites, chosen each
/// frame by a condition.
///
/// The solar generator shows `state/sees_sun` or `state/no_sun`; the wind generator
/// `state/wind_on` or `state/wind_off`.
pub struct StateTexture {
    state: ElementState,
    on: Arc<dyn Fn() -> bool + Send + Sync>,
    on_texture: &'static str,
    off_texture: &'static str,
}

impl StateTexture {
    /// A state icon at `(x, y)` showing `on_texture` while `on` holds and `off_texture` otherwise
    /// (`new GuiStateTexture(gui, x, y, onSupplier, onTexture, offTexture)`).
    pub fn new(
        x: i32,
        y: i32,
        on: Arc<dyn Fn() -> bool + Send + Sync>,
        on_texture: &'static str,
        off_texture: &'static str,
    ) -> Self {
        let mut state = ElementState::new(Rect::new(x, y, STATE_TEXTURE_SIZE, STATE_TEXTURE_SIZE));
        // `GuiStateTexture` takes no clicks: it has no `onClick`, and `GuiTexturedElement`'s own
        // stays empty.
        state.active = false;
        Self {
            state,
            on,
            on_texture,
            off_texture,
        }
    }

    /// The icon shown right now (`onSupplier.getAsBoolean() ? onTexture : offTexture`).
    pub fn current_sprite(&self) -> &'static str {
        if (self.on)() {
            self.on_texture
        } else {
            self.off_texture
        }
    }
}

impl Element for StateTexture {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "state_texture"
    }

    /// `GuiTexturedElement.drawBackground` (the holder) then the icon at its two-pixel inset
    /// (`GuiStateTexture.drawBackground`).
    fn draw_background(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.state.rect;
        ctx.draw.sprite_whole(STATE_HOLDER, rect.to_f32(), None);
        let icon = [
            (rect.x + STATE_TEXTURE_INSET) as f32,
            (rect.y + STATE_TEXTURE_INSET) as f32,
            (rect.width - 2 * STATE_TEXTURE_INSET) as f32,
            (rect.height - 2 * STATE_TEXTURE_INSET) as f32,
        ];
        let sprite = self.current_sprite();
        ctx.draw.sprite_whole(sprite, icon, None);
    }

    fn render_widget(&mut self, _ctx: &mut DrawCtx<'_>) {}
}

/// `GuiHeatTab` (`GuiHeatTab.java:26-78`): a 26 by 26 tab whose icon is the current temperature
/// unit's, whose tooltip is the machine's heat lines plus that unit's name, and whose left and
/// right presses step the unit via the caller-supplied config hook.
pub struct HeatTab {
    state: ElementState,
    tooltip: Arc<dyn Fn() -> Tooltip + Send + Sync>,
    unit: Arc<dyn Fn() -> TemperatureUnit + Send + Sync>,
    on_click: ClickCallback,
}

impl HeatTab {
    /// A heat tab whose lines are `tooltip`, whose icon follows `unit`, and whose press is
    /// `on_click` with `true` for the next unit and `false` for the previous one.
    pub fn new(
        tooltip: Arc<dyn Fn() -> Tooltip + Send + Sync>,
        unit: Arc<dyn Fn() -> TemperatureUnit + Send + Sync>,
        mut on_click: impl FnMut(bool) + Send + 'static,
    ) -> Self {
        let mut state = ElementState::new(Rect::new(
            HEAT_TAB_SIZE[0],
            HEAT_TAB_SIZE[1],
            HEAT_TAB_SIZE[2],
            HEAT_TAB_SIZE[3],
        ));
        state.active = true;
        state.click_sound = Some(mekanism_gui::element::UI_BUTTON_CLICK);
        Self {
            state,
            tooltip,
            unit,
            on_click: Box::new(move |_host: &mut dyn ClientHost, click: &ClickEvent| {
                if click.button == LEFT_BUTTON {
                    on_click(true);
                    true
                } else if click.button == RIGHT_BUTTON {
                    on_click(false);
                    true
                } else {
                    false
                }
            }),
        }
    }

    /// The unit the tab shows right now.
    pub fn unit(&self) -> TemperatureUnit {
        (self.unit)()
    }

    /// The icon shown right now (`getResource`).
    pub fn current_sprite(&self) -> String {
        heat_tab_sprite(self.unit())
    }
}

impl Element for HeatTab {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "heat_tab"
    }

    fn draw_background(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.state.rect;
        let sprite = self.current_sprite();
        ctx.draw.sprite_whole(&sprite, rect.to_f32(), None);
    }

    fn render_widget(&mut self, _ctx: &mut DrawCtx<'_>) {}

    /// `updateTooltip`: the machine's lines, rebuilt each frame because the temperature moves.
    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        self.state.tooltip = Some((self.tooltip)());
    }

    /// `isValidClickButton`: both buttons step the unit.
    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        click.is_left_or_right()
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        let action = &mut self.on_click;
        // The element callback has no handled flag to return.
        action(ctx.host, click);
    }
}

/// The industrial turbine's two side tabs (`GuiTurbineTab.TurbineTab`).
///
/// Both hang off the panel's left edge at (-26, 6) in a 26 by 18 strip (`GuiTabElementType`'s own
/// `super(type.getResource(), gui, tile, -26, type.getYPos(), 26, 18, true)`, with `TabType`'s
/// default y of 6), and both are white-striped (`SpecialColors.TAB_MULTIBLOCK_MAIN` and
/// `TAB_MULTIBLOCK_STATS`, which the atlas registers with no colour).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurbineTab {
    /// `TurbineTab.MAIN`: the chemical transmission's icon, `MekanismLang.MAIN_TAB`.
    Main,
    /// `TurbineTab.STAT`: `Mekanism.rl("button/stats")`, `GeneratorsLang.TURBINE_STATS`.
    Stats,
}

impl TurbineTab {
    /// Every tab, in declaration order.
    pub const ALL: [Self; 2] = [Self::Main, Self::Stats];

    /// The tab's icon (`getResource`).
    pub const fn sprite(self) -> &'static str {
        match self {
            // `TransmissionType.CHEMICAL.guiTexture()`.
            Self::Main => "mekanism:transmission/chemicals",
            Self::Stats => "mekanism:button/stats",
        }
    }

    /// The tab's tooltip key: `MekanismLang.MAIN_TAB`, and `GeneratorsLang.TURBINE_STATS`.
    pub const fn tooltip_key(self) -> &'static str {
        match self {
            Self::Main => crate::lang::MAIN_TAB,
            Self::Stats => crate::lang::TURBINE_STATS,
        }
    }

    /// Where every turbine tab sits: 26 by 18 at (-26, 6) (`TabType.getYPos`'s default).
    pub const RECT: [i32; 4] = [-26, 6, 26, 18];
}

/// The icon square inside a turbine tab's strip (`GuiTabElementType`'s 18-pixel inner size).
pub const TURBINE_TAB_ICON: i32 = 18;

/// The turbine tab's stripe colour: `SpecialColors.TAB_MULTIBLOCK_MAIN`/`TAB_MULTIBLOCK_STATS`,
/// both registered with no colour, so the atlas' default white.
pub const TURBINE_TAB_COLOUR: u32 = mekanism_gui::tab::colors::TAB_DEFAULT;

/// A turbine tab: an inset strip with a fixed icon, a fixed tooltip and a press that sends one
/// generator tile button press.
///
/// Java's `GuiTurbineTab` extends `GuiTabElementType`, whose art is D1's [`Tab`] frame; the
/// generator tabs are not [`TabKind`](mekanism_gui::tab::TabKind)s (one's icon is a transmission
/// texture, the other's a button texture), so the frame is restated here as `ToggleTab`'s is.
pub struct TurbineTabButton {
    state: ElementState,
    tab: TurbineTab,
    action: Option<ClickCallback>,
}

impl TurbineTabButton {
    /// The tab for `tab`, unclickable until [`Self::on_click`] gives it its press.
    pub fn new(tab: TurbineTab) -> Self {
        let mut state = ElementState::new(Rect::new(
            TurbineTab::RECT[0],
            TurbineTab::RECT[1],
            TurbineTab::RECT[2],
            TurbineTab::RECT[3],
        ));
        state.active = true;
        state.click_sound = Some(mekanism_gui::element::UI_BUTTON_CLICK);
        Self {
            state,
            tab,
            action: None,
        }
    }

    /// The press action (`GuiTurbineTab.onClick` sends the tab's interaction).
    pub fn on_click(mut self, action: impl FnMut(&mut dyn ClientHost) + Send + 'static) -> Self {
        let mut action = action;
        self.action = Some(Box::new(
            move |host: &mut dyn ClientHost, _click: &ClickEvent| {
                action(host);
                true
            },
        ));
        self
    }

    /// Which tab this is.
    pub const fn tab(&self) -> TurbineTab {
        self.tab
    }

    /// The tab's inset geometry (`GuiInsetElement`'s border arithmetic).
    pub fn inset(&self) -> mekanism_gui::tab::InsetGeometry {
        mekanism_gui::tab::InsetGeometry::new(
            self.state.rect.x,
            self.state.rect.y,
            self.state.rect.height,
            TURBINE_TAB_ICON,
            true,
        )
    }
}

impl Element for TurbineTabButton {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "turbine_tab"
    }

    fn button_x(&self) -> i32 {
        self.inset().icon_rect(true).x
    }

    fn button_y(&self) -> i32 {
        self.inset().icon_rect(true).y
    }

    fn button_width(&self) -> i32 {
        TURBINE_TAB_ICON
    }

    fn button_height(&self) -> i32 {
        TURBINE_TAB_ICON
    }

    /// Hovered exactly on the icon (`GuiInsetElement.isMouseOver`).
    fn hit_test_panel(&self, local: [i32; 2]) -> bool {
        self.state.active
            && self.state.visible
            && self.inset().icon_contains(true, local[0], local[1])
    }

    /// The stripe, the button art, then the icon (`GuiInsetElement.drawBackground`).
    fn draw_background(&mut self, ctx: &mut DrawCtx<'_>) {
        use mekanism_gui::element::ButtonBackground;
        let rect = self.state.rect;
        ctx.draw.sprite_whole(
            "mekanism:holder_left",
            rect.to_f32(),
            Some(TURBINE_TAB_COLOUR),
        );
        let icon = self.inset().icon_rect(true);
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
        ctx.draw.sprite_whole(
            self.tab.sprite(),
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

    /// The tab's fixed description (`setTooltip(TooltipUtils.create(tabType.getDescription()))`).
    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        self.state.tooltip = Some(Tooltip::line(mod_api::Text::translate(
            self.tab.tooltip_key(),
            Vec::new(),
        )));
    }

    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        self.action.is_some() && click.is_left()
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        if let Some(action) = self.action.as_mut() {
            // The element callback has no handled flag to return.
            action(ctx.host, click);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_holder_matches_java_armor_slot_holder_geometry_and_sprites() {
        // GuiSideHolder.java:17-68: 26-wide strip at (-26, 6, 98), left sprite, slotHolder=true,
        // non-clickable (`active = false`), tinted by TAB_ARMOR_SLOTS (white default).
        let armor = SideHolder::armor_slots();
        assert_eq!(armor.rect(), Rect::new(-26, 6, SIDE_HOLDER_WIDTH, 98));
        assert_eq!(armor.sprite(), HOLDER_LEFT);
        assert!(armor.is_slot_holder());
        assert_eq!(armor.color(), TAB_ARMOR_SLOTS_COLOUR);
        assert!(!armor.state().active);
        assert_eq!(armor.element_type(), "side_holder");

        let right = SideHolder::new(176, 6, 60, false, false, 0xFF12_3456);
        assert_eq!(right.rect(), Rect::new(176, 6, SIDE_HOLDER_WIDTH, 60));
        assert_eq!(right.sprite(), HOLDER_RIGHT);
        assert!(!right.is_slot_holder());
        assert_eq!(right.color(), 0xFF12_3456);
    }
}
