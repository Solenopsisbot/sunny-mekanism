// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The small root-level controls built on [`TexturedElement`](super::TexturedElement) and
//! [`InnerScreen`](super::InnerScreen): `GuiDropdown`, `GuiBigLight`, `GuiSecurityLight`,
//! `GuiArrowSelection`, `GuiDigitalSwitch`, `GuiDigitalIconToggle`, `GuiScreenSwitch`,
//! `GuiSlider` and `GuiColorPickerSlot`.
//!
//! Buttons are D3's (`MekanismButton`, `TranslationButton`, `MekanismImageButton`); where a
//! control here would have used one it takes a [`ToggleCallback`] instead, and the screen hangs
//! a D3 button off it. The recipe-viewer ghost targets (`IGhostIngredientConsumer`) are E12's.

use crate::element::{ClickEvent, DragEvent, DrawCtx, Element, ElementState, InputCtx};
use crate::geometry::{Rect, TextAlignment, Tooltip};
use crate::text::{TEXT_SCREEN, draw_scaled_scrolling_string, draw_scrolling_string};
use crate::widgets::{InnerScreen, SCREEN};
use mekanism_helpers::color::Color;
use mod_api::{DrawContext, Text};

/// What a switch or a toggle button does when it is clicked (`IClickable`): told the event and
/// whether it was a double click, and answers whether it took the click.
pub type ToggleCallback = Box<dyn FnMut(&mut InputCtx<'_>, &ClickEvent) -> bool + Send>;

/// `GuiTexturedElement.BUTTON_SIZE`-style enum widths: the dropdown's row height (`ELEMENT_HEIGHT`).
pub const DROPDOWN_ELEMENT_HEIGHT: i32 = 12;
/// The dropdown's icon size (`ICON_SIZE`).
pub const DROPDOWN_ICON_SIZE: i32 = 6;
/// The dropdown's icon inset from the right: one for the screen border, one for the hover border
/// and one between the hover border and the icon (`ICON_OFFSET`).
pub const DROPDOWN_ICON_OFFSET: i32 = DROPDOWN_ICON_SIZE + 3;

/// One entry of a [`Dropdown`]: `IDropdownEnum`'s short name, tooltip and optional icon.
pub trait DropdownOption: Clone + PartialEq + Send + 'static {
    /// The text the closed box and the open list show (`getShortName`).
    fn short_name(&self) -> Text;

    /// The tooltip shown while the option is hovered (`getTooltip`).
    fn tooltip(&self) -> Vec<Text>;

    /// The option's icon sprite, if it has one (`getIcon`).
    fn icon(&self) -> Option<&'static str> {
        None
    }
}

/// A drop-down box (`GuiDropdown`): the current option, and while open one row per option below
/// it, drawn above the screen's items.
pub struct Dropdown<T: DropdownOption> {
    state: ElementState,
    options: Vec<T>,
    current: Box<dyn Fn() -> T + Send>,
    handler: Box<dyn FnMut(T) + Send>,
    is_open: bool,
    ms_opened: u64,
    cached_tooltip_rect: Option<Rect>,
    last_tooltip: Option<Tooltip>,
    tooltip_index: i32,
}

impl<T: DropdownOption> Dropdown<T> {
    /// A drop-down at `(x, y)` measuring `width` by the row height (`GuiDropdown.java:46-58`).
    ///
    /// Its click sound is Mekanism's `BEEP_ON` at full volume.
    pub fn new(
        x: i32,
        y: i32,
        width: i32,
        options: Vec<T>,
        current: impl Fn() -> T + Send + 'static,
        handler: impl FnMut(T) + Send + 'static,
    ) -> Self {
        let mut state = ElementState::new(Rect::new(x, y, width, DROPDOWN_ELEMENT_HEIGHT));
        state.click_sound = Some(BEEP_ON);
        state.click_volume = 1.0;
        Self {
            state,
            options,
            current: Box::new(current),
            handler: Box::new(handler),
            is_open: false,
            ms_opened: 0,
            cached_tooltip_rect: None,
            last_tooltip: None,
            tooltip_index: -1,
        }
    }

    /// Whether the list is open (`isOpen`).
    pub const fn is_open(&self) -> bool {
        self.is_open
    }

    /// Opens or closes the list, growing the element's height to hold the rows while open
    /// (`setOpen`).
    pub fn set_open(&mut self, open: bool, now_ms: u64) {
        if self.is_open != open {
            self.is_open = open;
            if self.is_open {
                self.state.rect.height += self.options.len() as i32 * 10 + 1;
                self.ms_opened = now_ms;
            } else {
                self.state.rect.height = DROPDOWN_ELEMENT_HEIGHT;
            }
        }
    }

    /// The option row the pointer is over while open (`getHoveredIndex`), or -1.
    pub fn hovered_index(&self, mouse: [i32; 2]) -> i32 {
        let rect = self.rect();
        if self.is_open
            && mouse[0] >= rect.x
            && mouse[0] < rect.right()
            && mouse[1] >= rect.y + 11
            && mouse[1] < rect.bottom()
        {
            let index = (mouse[1] - rect.y - 11) / 10;
            return index.clamp(0, self.options.len() as i32 - 1);
        }
        -1
    }

    fn draw_option_name(
        &self,
        draw: &mut dyn DrawContext,
        option: &T,
        x: i32,
        y: i32,
        visible_ms: u64,
    ) {
        let width = self.rect().width;
        // One extra pixel when there is an icon, so the text may go closer to it.
        let max_width = if option.icon().is_none() {
            width
        } else {
            width - DROPDOWN_ICON_OFFSET + 1
        };
        let rect = self.rect();
        draw_scaled_scrolling_string(
            draw,
            &option.short_name(),
            rect.x + x,
            rect.y + y,
            TextAlignment::Left,
            TEXT_SCREEN,
            max_width,
            10,
            3,
            false,
            0.8,
            visible_ms,
        );
    }
}

impl<T: DropdownOption> Element for Dropdown<T> {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "dropdown"
    }

    fn renders_foreground_above_items(&self) -> bool {
        self.is_open
    }

    fn renders_background_above_items(&self) -> bool {
        self.is_open
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.rect();
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        ctx.draw.sprite_whole(SCREEN, rect.to_f32(), None);
        let index = self.hovered_index(ctx.mouse);
        if index != -1 {
            // `GuiGraphics.outline`: a one-pixel border in the screen text colour.
            let x = rect.x + 1;
            let y = rect.y + DROPDOWN_ELEMENT_HEIGHT + index * 10;
            let width = rect.width - 2;
            let color = TEXT_SCREEN;
            for [fx, fy, fw, fh] in [
                [x as f32, y as f32, width as f32, 1.0],
                [x as f32, (y + 9) as f32, width as f32, 1.0],
                [x as f32, y as f32, 1.0, 10.0],
                [(x + width - 1) as f32, y as f32, 1.0, 10.0],
            ] {
                ctx.draw.fill([fx, fy, fw, fh], color);
            }
        }
        let current = (self.current)();
        if let Some(icon) = current.icon() {
            ctx.draw.sprite_whole(
                icon,
                [
                    (rect.x + rect.width - DROPDOWN_ICON_OFFSET) as f32,
                    (rect.y + 3) as f32,
                    DROPDOWN_ICON_SIZE as f32,
                    DROPDOWN_ICON_SIZE as f32,
                ],
                None,
            );
        }
        if self.is_open {
            for (i, option) in self.options.iter().enumerate() {
                if let Some(icon) = option.icon() {
                    ctx.draw.sprite_whole(
                        icon,
                        [
                            (rect.x + rect.width - DROPDOWN_ICON_OFFSET) as f32,
                            (rect.y + DROPDOWN_ELEMENT_HEIGHT + 2 + 10 * i as i32) as f32,
                            DROPDOWN_ICON_SIZE as f32,
                            DROPDOWN_ICON_SIZE as f32,
                        ],
                        None,
                    );
                }
            }
        }
    }

    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        let current = (self.current)();
        let time = ctx.frame.time_opened_ms;
        self.draw_option_name(ctx.draw, &current, 2, 2, time);
        if self.is_open {
            let options = self.options.clone();
            for (i, option) in options.iter().enumerate() {
                self.draw_option_name(
                    ctx.draw,
                    option,
                    DROPDOWN_ELEMENT_HEIGHT + 1 + 10 * i as i32,
                    0,
                    self.ms_opened,
                );
            }
        }
    }

    fn update_tooltip(&mut self, mouse: [i32; 2]) {
        let index = self.hovered_index(mouse);
        if index != -1 {
            let rect = self.rect();
            if index != self.tooltip_index {
                self.tooltip_index = index;
                self.last_tooltip = Some(Tooltip::new(self.options[index as usize].tooltip()));
            }
            self.cached_tooltip_rect = Some(Rect::new(
                rect.x + 1,
                rect.y + DROPDOWN_ELEMENT_HEIGHT + index * 10,
                rect.width - 2,
                10,
            ));
            self.state.tooltip = self.last_tooltip.clone();
        } else {
            self.state.tooltip = None;
            self.cached_tooltip_rect = None;
            self.tooltip_index = -1;
        }
    }

    fn tooltip_rect(&self) -> Rect {
        self.cached_tooltip_rect.unwrap_or_else(|| self.rect())
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        self.set_dragging(true);
        let rect = self.rect();
        let now = ctx.host.millis();
        let open = !self.is_open || click.y > rect.y + 11;
        self.set_open(open, now);
    }

    fn mouse_released(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) -> bool {
        let was_dragging = self.is_dragging();
        self.set_dragging(false);
        let mut handled = false;
        for i in (0..self.state().children().len()).rev() {
            let child = &mut self.state_mut().children_mut()[i];
            handled |= child.mouse_released(ctx, click);
        }
        let rect = self.rect();
        if was_dragging && self.is_open && click.y > rect.y + 11 {
            let hovered = self.hovered_index([click.x, click.y]);
            if hovered != -1 {
                (self.handler)(self.options[hovered as usize].clone());
            }
            self.set_open(false, ctx.host.millis());
        }
        handled
    }
}

/// Mekanism's `BEEP_ON` sound (`MekanismSounds.BEEP_ON`).
pub const BEEP_ON: &str = "mekanism:beep_on";
/// Mekanism's `BEEP_OFF` sound (`MekanismSounds.BEEP_OFF`).
pub const BEEP_OFF: &str = "mekanism:beep_off";

/// Big light sprite while on (`light/big/enabled`).
pub const BIG_LIGHT_ENABLED: &str = "mekanism:light/big/enabled";
/// Big light sprite while off (`light/big/disabled`).
pub const BIG_LIGHT_DISABLED: &str = "mekanism:light/big/disabled";

/// A 14 by 14 light over an inner screen (`GuiBigLight`).
pub struct BigLight {
    state: ElementState,
    lit: Box<dyn Fn() -> bool + Send>,
}

impl BigLight {
    /// A big light at `(x, y)` whose state comes from `lit` (`GuiBigLight.java:19-24`).
    pub fn new(x: i32, y: i32, lit: impl Fn() -> bool + Send + 'static) -> Self {
        Self {
            state: ElementState::new(Rect::new(x, y, 14, 14)),
            lit: Box::new(lit),
        }
    }
}

impl Element for BigLight {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "big_light"
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.rect();
        ctx.draw.sprite_whole(SCREEN, rect.to_f32(), None);
        let sprite = if (self.lit)() {
            BIG_LIGHT_ENABLED
        } else {
            BIG_LIGHT_DISABLED
        };
        ctx.draw.sprite_whole(
            sprite,
            [
                (rect.x + 1) as f32,
                (rect.y + 1) as f32,
                (rect.width - 2) as f32,
                (rect.height - 2) as f32,
            ],
            None,
        );
    }
}

/// The security light's three states (`GuiSecurityLight.SecurityLight`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecurityLight {
    /// `ENABLED`, `light/security/enabled`.
    Enabled,
    /// `DISABLED`, `light/security/disabled`.
    Disabled,
    /// `NOT_APPLICABLE`, `light/security/not_applicable`.
    NotApplicable,
}

impl SecurityLight {
    /// The state's sprite (`texture()`).
    pub const fn texture(self) -> &'static str {
        match self {
            Self::Enabled => "mekanism:light/security/enabled",
            Self::Disabled => "mekanism:light/security/disabled",
            Self::NotApplicable => "mekanism:light/security/not_applicable",
        }
    }
}

/// An 8 by 8 security light over an inner screen (`GuiSecurityLight`).
pub struct SecurityLightElement {
    state: ElementState,
    light: Box<dyn Fn() -> SecurityLight + Send>,
}

impl SecurityLightElement {
    /// A security light at `(x, y)` reading its state from `light`.
    pub fn new(x: i32, y: i32, light: impl Fn() -> SecurityLight + Send + 'static) -> Self {
        Self {
            state: ElementState::new(Rect::new(x, y, 8, 8)),
            light: Box::new(light),
        }
    }
}

impl Element for SecurityLightElement {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "security_light"
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.rect();
        ctx.draw.sprite_whole(SCREEN, rect.to_f32(), None);
        ctx.draw.sprite_whole(
            (self.light)().texture(),
            [
                (rect.x + 1) as f32,
                (rect.y + 1) as f32,
                (rect.width - 2) as f32,
                (rect.height - 2) as f32,
            ],
            None,
        );
    }
}

/// A 33 by 19 selection arrow that names its target (`GuiArrowSelection`).
pub struct ArrowSelection {
    state: ElementState,
    target: Box<dyn Fn() -> Option<Text> + Send>,
}

impl ArrowSelection {
    /// An arrow at `(x, y)` drawing the text `target` returns (`GuiArrowSelection.java:20-26`).
    pub fn new(x: i32, y: i32, target: impl Fn() -> Option<Text> + Send + 'static) -> Self {
        Self {
            state: ElementState::new(Rect::new(x, y, 33, 19)),
            target: Box::new(target),
        }
    }
}

impl Element for ArrowSelection {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "arrow_selection"
    }

    fn hit_test_panel(&self, local: [i32; 2]) -> bool {
        // `GuiArrowSelection.isMouseOver`: only the text half of the arrow answers the pointer.
        let rect = self.rect();
        self.state.active
            && self.state.visible
            && local[0] >= rect.x + 16
            && local[0] < rect.right() - 1
            && local[1] > rect.y
            && local[1] < rect.bottom() - 1
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.rect();
        ctx.draw
            .sprite_whole("mekanism:arrow_selection", rect.to_f32(), None);
    }

    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        if let Some(text) = (self.target)() {
            let rect = self.rect();
            draw_scrolling_string(
                ctx.draw,
                &text,
                rect.x + rect.width,
                rect.y + 6,
                TextAlignment::Left,
                TEXT_SCREEN,
                15,
                1,
                false,
                ctx.frame.time_opened_ms,
            );
        }
    }
}

/// Which halves a [`DigitalSwitch`] shows (`GuiDigitalSwitch.SwitchType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchType {
    /// The two halves stacked, the icon under them (`LOWER_ICON`).
    LowerIcon,
    /// The two halves beside each other, the icon to their left (`LEFT_ICON`).
    LeftIcon,
}

impl SwitchType {
    /// The element's width (`width`): 15 under, 30 beside.
    pub const fn width(self) -> i32 {
        match self {
            Self::LowerIcon => BUTTON_SIZE_X,
            Self::LeftIcon => BUTTON_SIZE_X + 15,
        }
    }

    /// The element's height (`height`): 31 under, 16 beside.
    pub const fn height(self) -> i32 {
        match self {
            Self::LowerIcon => BUTTON_SIZE_Y * 2 + 15,
            Self::LeftIcon => BUTTON_SIZE_Y * 2,
        }
    }

    /// Where the switch halves start (`switchX`, `switchY`).
    pub const fn switch_at(self) -> (i32, i32) {
        match self {
            Self::LowerIcon => (0, 0),
            Self::LeftIcon => (15, 0),
        }
    }

    /// Where a 5 by 5 icon sits (`iconX`, `iconY`).
    pub const fn icon_at(self) -> (i32, i32) {
        match self {
            Self::LowerIcon => (5, 21),
            Self::LeftIcon => (5, 6),
        }
    }
}

/// A switch's half width (`GuiDigitalSwitch.BUTTON_SIZE_X`).
pub const BUTTON_SIZE_X: i32 = 15;
/// A switch's half height (`BUTTON_SIZE_Y`).
pub const BUTTON_SIZE_Y: i32 = 8;
/// The switch's selected half (`switch/selected`).
pub const SWITCH_SELECTED: &str = "mekanism:switch/selected";
/// The switch's unselected half (`switch/unselected`).
pub const SWITCH_UNSELECTED: &str = "mekanism:switch/unselected";

/// The on/off switch Mekanism draws (`GuiDigitalSwitch`): two halves, the selected one showing
/// the state, both labelled `ON` and `OFF`.
pub struct DigitalSwitch {
    state: ElementState,
    kind: SwitchType,
    icon: Option<&'static str>,
    state_supplier: Box<dyn Fn() -> bool + Send>,
    on_toggle: ToggleCallback,
}

impl DigitalSwitch {
    /// A switch at `(x, y)` in `kind`'s size (`GuiDigitalSwitch.java:25-39`).
    pub fn new(
        x: i32,
        y: i32,
        icon: Option<&'static str>,
        state_supplier: impl Fn() -> bool + Send + 'static,
        on_toggle: ToggleCallback,
        kind: SwitchType,
    ) -> Self {
        let mut state = ElementState::new(Rect::new(x, y, kind.width(), kind.height()));
        state.click_volume = 1.0;
        Self {
            state,
            kind,
            icon,
            state_supplier: Box::new(state_supplier),
            on_toggle,
        }
    }
}

impl Element for DigitalSwitch {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "digital_switch"
    }

    fn play_click_sound(&self, ctx: &InputCtx<'_>) {
        // Java picks the sound from the state it is switching away from.
        let sound = if (self.state_supplier)() {
            BEEP_OFF
        } else {
            BEEP_ON
        };
        ctx.play_click(Some(sound), 1.0);
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.rect();
        let (switch_x, switch_y) = self.kind.switch_at();
        let on = (self.state_supplier)();
        let selected = SWITCH_SELECTED;
        let unselected = SWITCH_UNSELECTED;
        ctx.draw.sprite_whole(
            if on { selected } else { unselected },
            [
                (rect.x + switch_x) as f32,
                (rect.y + switch_y) as f32,
                BUTTON_SIZE_X as f32,
                BUTTON_SIZE_Y as f32,
            ],
            None,
        );
        ctx.draw.sprite_whole(
            if on { unselected } else { selected },
            [
                (rect.x + switch_x) as f32,
                (rect.y + switch_y + BUTTON_SIZE_Y + 1) as f32,
                BUTTON_SIZE_X as f32,
                BUTTON_SIZE_Y as f32,
            ],
            None,
        );
        if let Some(icon) = self.icon {
            let (icon_x, icon_y) = self.kind.icon_at();
            ctx.draw.sprite_whole(
                icon,
                [(rect.x + icon_x) as f32, (rect.y + icon_y) as f32, 5.0, 5.0],
                None,
            );
        }
    }

    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.rect();
        let (switch_x, switch_y) = self.kind.switch_at();
        for (key, y) in [
            ("gui.mekanism.on", switch_y),
            ("gui.mekanism.off", switch_y + BUTTON_SIZE_Y + 1),
        ] {
            draw_scaled_scrolling_string(
                ctx.draw,
                &Text::translate(key, Vec::new()),
                rect.x + switch_x,
                rect.y + y,
                TextAlignment::Center,
                0xFF10_1010,
                BUTTON_SIZE_X,
                1,
                0,
                false,
                0.6,
                ctx.frame.time_opened_ms,
            );
        }
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        (self.on_toggle)(ctx, click);
    }
}

/// An entry of a [`DigitalIconToggle`]: `IToggleEnum`'s icon and tooltip.
pub trait IconToggleOption: Clone + PartialEq + Send + 'static {
    /// The option's sprite (`getIcon`).
    fn icon(&self) -> &'static str;

    /// The option's tooltip (`getTooltip`).
    fn tooltip(&self) -> Text;
}

/// A cycling icon toggle over an inner screen (`GuiDigitalIconToggle`): each press shows the
/// next option.
pub struct DigitalIconToggle<T: IconToggleOption> {
    state: ElementState,
    options: Vec<T>,
    current: Box<dyn Fn() -> T + Send>,
    setter: Box<dyn FnMut(T) + Send>,
}

impl<T: IconToggleOption> DigitalIconToggle<T> {
    /// A toggle at `(x, y)` measuring `width` by `height` (`GuiDigitalIconToggle.java:24-33`).
    pub fn new(
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        options: Vec<T>,
        current: impl Fn() -> T + Send + 'static,
        setter: impl FnMut(T) + Send + 'static,
    ) -> Self {
        let mut state = ElementState::new(Rect::new(x, y, width, height));
        state.click_sound = Some(BEEP_ON);
        state.click_volume = 1.0;
        Self {
            state,
            options,
            current: Box::new(current),
            setter: Box::new(setter),
        }
    }

    /// The next option after the current one, wrapping (`MathUtils.getByIndexMod(options,
    /// ordinal + 1)`).
    fn next_option(&self) -> Option<T> {
        if self.options.is_empty() {
            return None;
        }
        let current = (self.current)();
        let index = self.options.iter().position(|option| *option == current)?;
        Some(self.options[(index + 1) % self.options.len()].clone())
    }
}

impl<T: IconToggleOption> Element for DigitalIconToggle<T> {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "digital_icon_toggle"
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.rect();
        ctx.draw.sprite_whole(SCREEN, rect.to_f32(), None);
        ctx.draw.sprite_whole(
            (self.current)().icon(),
            [
                (rect.x + 3) as f32,
                (rect.y + 3) as f32,
                (rect.width - 6) as f32,
                (rect.height - 6) as f32,
            ],
            None,
        );
    }

    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        // `tooltip(() -> singletonList(typeSupplier.get().getTooltip()))`.
        self.state.tooltip = Some(Tooltip::line((self.current)().tooltip()));
    }

    fn on_click(&mut self, _ctx: &mut InputCtx<'_>, _click: &ClickEvent) {
        if let Some(next) = self.next_option() {
            (self.setter)(next);
        }
    }
}

/// An inner screen with a switch beside its text (`GuiScreenSwitch`).
pub struct ScreenSwitch {
    screen: InnerScreen,
}

impl ScreenSwitch {
    /// A screen switch at `(x, y)` measuring `width` by `BUTTON_SIZE_Y * 2 + 6`, with a
    /// `LOWER_ICON` switch at its right edge and `name` as its only line
    /// (`GuiScreenSwitch.java:18-28`).
    pub fn new(
        x: i32,
        y: i32,
        width: i32,
        name: Text,
        state_supplier: impl Fn() -> bool + Send + 'static,
        on_toggle: ToggleCallback,
    ) -> Self {
        let mut screen = InnerScreen::with_text(x, y, width, BUTTON_SIZE_Y * 2 + 6, move || {
            vec![name.clone()]
        });
        screen = screen.padding(4);
        screen.set_max_width_inset(2 + SwitchType::LowerIcon.width());
        screen.adopt_child(Box::new(DigitalSwitch::new(
            x + width - 2 - SwitchType::LowerIcon.width(),
            y + 2,
            None,
            state_supplier,
            on_toggle,
            SwitchType::LowerIcon,
        )));
        screen.state_mut().active = true;
        Self { screen }
    }
}

impl Element for ScreenSwitch {
    fn state(&self) -> &ElementState {
        self.screen.state()
    }

    fn state_mut(&mut self) -> &mut ElementState {
        self.screen.state_mut()
    }

    fn element_type(&self) -> &'static str {
        "screen_switch"
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        self.screen.render_background_overlay(ctx);
    }

    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        self.screen.render_foreground(ctx);
    }

    fn update_tooltip(&mut self, mouse: [i32; 2]) {
        self.screen.update_tooltip(mouse);
    }
}

/// The slider's track sprite (`slider/smooth`).
pub const SLIDER: &str = "mekanism:slider/smooth";

/// A smooth 12-pixel-tall slider (`GuiSlider`): drag it, or use the arrow keys for 0.01 steps.
pub struct Slider {
    state: ElementState,
    callback: Box<dyn FnMut(f64) + Send>,
    value: f64,
}

impl Slider {
    /// A slider at `(x, y)` measuring `width` by 12 (`GuiSlider.java:27-30`).
    pub fn new(x: i32, y: i32, width: i32, callback: impl FnMut(f64) + Send + 'static) -> Self {
        Self {
            state: ElementState::new(Rect::new(x, y, width, 12)),
            callback: Box::new(callback),
            value: 0.0,
        }
    }

    /// The slider's value, 0 to 1 (`getValue`).
    pub const fn value(&self) -> f64 {
        self.value
    }

    /// Sets the value without telling the callback (`setValue`).
    pub fn set_value(&mut self, value: f64) {
        self.value = value;
    }

    /// `set`: the thumb follows the pointer, and the callback runs when the value changed by more
    /// than `Mth.equal`'s 1e-5 (`GuiSlider.java:76-82`, `Mth.equal`).
    pub(crate) fn set_from_pointer(&mut self, mouse_x: i32) {
        let old_value = self.value;
        let width = self.rect().width;
        self.value = ((mouse_x - self.rect().x - 2) as f64 / (width - 6) as f64).clamp(0.0, 1.0);
        if (self.value - old_value).abs() >= 1.0e-5 {
            (self.callback)(self.value);
        }
    }

    /// `keyPressed`: the arrows move by 0.01 while there is room, and report whether they moved.
    pub(crate) fn nudge(&mut self, up: bool) -> bool {
        let shift = if up {
            if self.value > 0.0 {
                -0.01
            } else {
                return false;
            }
        } else if self.value < 1.0 {
            0.01
        } else {
            return false;
        };
        self.value = (self.value + shift).clamp(0.0, 1.0);
        (self.callback)(self.value);
        true
    }
}

impl Element for Slider {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "slider"
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.rect();
        ctx.draw.fill(
            [
                (rect.x + 2) as f32,
                (rect.y + 3) as f32,
                (rect.width - 4) as f32,
                6.0,
            ],
            0xFF55_5555,
        );
        let pos_x = (self.value * (rect.width - 6) as f64) as i32;
        ctx.draw.sprite_whole(
            SLIDER,
            [
                (rect.x + pos_x) as f32,
                rect.y as f32,
                7.0,
                rect.height as f32,
            ],
            None,
        );
    }

    fn on_click(&mut self, _ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        self.set_from_pointer(click.x);
        self.set_dragging(true);
    }

    fn mouse_dragged(&mut self, ctx: &mut InputCtx<'_>, drag: &DragEvent) -> bool {
        let handled = self.dispatch_drag_children(ctx, drag);
        if self.is_dragging() {
            self.set_from_pointer(drag.x);
        }
        handled
    }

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
        match key {
            "key.keyboard.up" | "key.keyboard.left" => self.nudge(true),
            "key.keyboard.down" | "key.keyboard.right" => self.nudge(false),
            _ => false,
        }
    }
}

/// What a colour swatch does with the colour its window ends on (`IntConsumer`).
pub type SwatchConsumer = Box<dyn FnMut(i32) + Send>;

/// A 18 by 18 colour swatch that opens the colour window (`GuiColorPickerSlot`).
pub struct ColorPickerSlot {
    state: ElementState,
    supplier: Box<dyn Fn() -> Color + Send>,
    /// Shared so every colour window the swatch opens reports through the same closure
    /// (`GuiColorPickerSlot`'s `consumer` field, which Java passes on every press).
    consumer: std::sync::Arc<std::sync::Mutex<SwatchConsumer>>,
    handles_alpha: bool,
    last_tooltip: Option<Tooltip>,
    last_color: Option<Color>,
}

impl ColorPickerSlot {
    /// A swatch at `(x, y)` reading and writing `supplier`'s colour
    /// (`GuiColorPickerSlot.java:26-34`).
    pub fn new(
        x: i32,
        y: i32,
        handles_alpha: bool,
        supplier: impl Fn() -> Color + Send + 'static,
        consumer: impl FnMut(i32) + Send + 'static,
    ) -> Self {
        let mut element = Self {
            state: ElementState::new(Rect::new(x, y, 18, 18)),
            supplier: Box::new(supplier),
            consumer: std::sync::Arc::new(std::sync::Mutex::new(Box::new(consumer))),
            handles_alpha,
            last_tooltip: None,
            last_color: None,
        };
        element.adopt_child(Box::new(crate::widgets::ElementHolder::new(x, y, 18, 18)));
        element
    }
}

impl Element for ColorPickerSlot {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "color_picker_slot"
    }

    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        let color = (self.supplier)();
        if self.last_color != Some(color) {
            self.last_color = Some(color);
            let hex = mekanism_util::text::text_utils::hex(false, 3, color.rgb() as u64);
            self.last_tooltip = Some(Tooltip::line(Text::translate(
                "generic.mekanism.hex",
                vec![Text::literal(hex)],
            )));
        }
        self.state.tooltip = self.last_tooltip.clone();
    }

    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.rect();
        ctx.draw.fill(
            [
                (rect.x + 1) as f32,
                (rect.y + 1) as f32,
                (rect.width - 2) as f32,
                (rect.height - 2) as f32,
            ],
            (self.supplier)().argb() as u32,
        );
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, _click: &ClickEvent) {
        // `GuiColorPickerSlot.onClick`: the colour window, 160 by 120, centred on the screen, with
        // this swatch's `consumer` handed to the window (`GuiColorPickerSlot.java:52-54`).
        let frame = ctx.screen.frame();
        let consumer = std::sync::Arc::clone(&self.consumer);
        let spec = crate::window::ColorWindow::spec(
            (frame.gui_width - 160) / 2,
            (frame.gui_height - 120) / 2,
            self.handles_alpha,
            false,
            Box::new(move |rgb| {
                if let Ok(mut consumer) = consumer.lock() {
                    consumer(rgb);
                }
            }),
        );
        ctx.screen.open_window(spec, ctx.host);
    }
}
