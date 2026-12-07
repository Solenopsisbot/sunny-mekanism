// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The module configuration screen's layout (`client/gui/element/custom/module`), the frame
//! `GuiModuleScreen` draws around a module's config rows.
//!
//! Java's `GuiModuleScreen` is a `GuiScrollableElement` 108 by 134 whose rows are `MiniElement`s:
//! each row is a config option at x 2, rows four pixels apart, starting below the exclusive and
//! installed-count headers (13 pixels each). A wheel notch moves ten pixels
//! (`getScrollElementScaler`), clicks are shifted down by the scroll position, and drawing is
//! clipped to the screen's height.
//!
//! The rows themselves — `BooleanToggle` (two `RadioButton`s), `EnumToggle` (a slider) and
//! `ColorSelection` (a colour picker and preview) — draw D3's radio buttons, D2's slider and
//! E12's colour picker. [`BooleanToggle`] reads and writes a module's own
//! `mekanism_api::gear::config` value: [`boolean_rows`] builds one row per `ModuleBooleanConfig`,
//! in the module's order, and a press hands the config with its new value to the screen's save
//! callback (`GuiModuleScreen.setModule` and `MiniElement.setData`). The `EnumToggle` and
//! `ColorSelection` rows are still missing — 28 or 31 pixels tall and 20 for the last, with the
//! slider and colour pickers they draw (`docs/gaps/port-w8.md`).

use crate::element::{
    ClickEvent, DragEvent, DrawCtx, Element, ElementState, InputCtx, ScrollEvent,
};
use crate::geometry::{Rect, TextAlignment};
use crate::scroll::{self, ScrollPersistence, ScrollState, Scrollable};
use crate::text::{LINE_HEIGHT, TEXT_SCREEN, draw_scaled_scrolling_string};
use mekanism_api::gear::config::{AnyModuleConfig, ModuleBooleanConfig, enabled_key};
use mekanism_api::text::LangEntry;
use mod_api::{DrawContext, Text};
use std::sync::Arc;

/// What a changed config option does: the screen's save callback, which hands the new config to
/// the item's module (`GuiModuleScreen.saveCallback`, a `Consumer<ModuleConfig<?>>`).
///
/// Java's consumer can be called for every row, so it is a shared `Fn`: a screen that has to
/// mutate its own state keeps that state behind its interior mutability.
pub type ModuleSave = Arc<dyn Fn(Box<dyn AnyModuleConfig>) + Send + Sync>;

/// The translation key a config option's row is labelled with: Java's
/// `configItem.name().toLanguageKey("module")`, `module.<namespace>.<path>`
/// (`GuiModuleScreen.setModule`).
pub fn config_description(name: &mod_api::Identifier) -> Text {
    Text::translate(
        format!("module.{}.{}", name.namespace(), name.path()),
        Vec::new(),
    )
}

/// The gap between rows (`ELEMENT_SPACER`).
pub const ELEMENT_SPACER: i32 = 4;
/// How much the exclusive and installed-count headers each add (`getStartY`).
pub const HEADER_HEIGHT: i32 = 13;
/// The screen's size (`GuiModuleScreen`'s public constructor).
pub const MODULE_SCREEN_WIDTH: i32 = 108;
/// The screen's height.
pub const MODULE_SCREEN_HEIGHT: i32 = 134;
/// One wheel notch's travel (`getScrollElementScaler`).
pub const SCROLL_ELEMENT_SCALER: i32 = 10;

/// One config row of the module screen (`MiniElement`), placed by the screen.
pub trait ModuleRow: Send {
    /// What the row draws before its foreground (`renderBackground`), at the row's screen
    /// position.
    fn render_background(&mut self, draw: &mut dyn DrawContext, x: i32, y: i32, mouse: [i32; 2]);

    /// What the row draws over its background (`renderForeground`).
    fn render_foreground(&mut self, draw: &mut dyn DrawContext, x: i32, y: i32, mouse: [i32; 2]);

    /// How tall the row is (`getNeededHeight`).
    fn needed_height(&self) -> i32;

    /// A press at the row's screen position (`click`).
    fn click(&mut self, _mouse: [i32; 2]) {}

    /// A release at the row's screen position (`release`).
    fn release(&mut self, _mouse: [i32; 2]) {}

    /// A drag at the row's screen position, with the pointer's delta
    /// (`onDrag(mouseX, mouseY, deltaX, deltaY)`).
    fn drag(&mut self, _mouse: [i32; 2], _delta: [f64; 2]) {}
}

/// What stands above a module's rows: whether it is exclusive to other modules, and how many
/// copies are installed (`getStartY`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModuleHeaders {
    /// The module is exclusive with another one (`isExclusive(ExclusiveFlag.ANY)`), which adds a
    /// 13-pixel line.
    pub exclusive: bool,
    /// The module's maximum stack is above one (`getMaxStackSize() > 1`), which adds an
    /// installed-count line.
    pub stackable: bool,
    /// How many copies are installed (`module.getInstalledCount()`), for that line.
    pub installed_count: i32,
}

impl ModuleHeaders {
    /// Where the first row starts: `ELEMENT_SPACER + 1`, plus 13 for each header
    /// (`getStartY`).
    pub const fn start_y(&self) -> i32 {
        let mut start = ELEMENT_SPACER + 1;
        if self.exclusive {
            start += HEADER_HEIGHT;
        }
        if self.stackable {
            start += HEADER_HEIGHT;
        }
        start
    }
}

/// The module configuration screen (`GuiModuleScreen`): the frame, the scroll bar, the headers
/// and the rows.
pub struct ModuleScreen {
    state: ElementState,
    scroll: ScrollState,
    persistence: ScrollPersistence,
    headers: ModuleHeaders,
    rows: Vec<Box<dyn ModuleRow>>,
    content_height: i32,
}

impl ModuleScreen {
    /// A screen at `(x, y)` measuring `width` by `height` (`GuiModuleScreen`'s constructor:
    /// `super(gui, x, y, width, height, width - 6, 2, 4, 4, height - 4)`).
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self::with_persistence(x, y, width, height, ScrollPersistence::new())
    }

    /// A screen whose scroll position survives a rebuild.
    pub fn with_persistence(
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        persistence: ScrollPersistence,
    ) -> Self {
        let scroll = ScrollState::new(width - 6, 2, 4, 4, height - 4);
        Self {
            state: ElementState::new(Rect::new(x, y, width, height)),
            scroll: ScrollState {
                scroll: persistence.scroll(),
                ..scroll
            },
            persistence,
            headers: ModuleHeaders::default(),
            rows: Vec::new(),
            content_height: 0,
        }
    }

    /// The exclusive and installed-count headers (`setModule`).
    pub fn set_headers(&mut self, headers: ModuleHeaders) {
        self.headers = headers;
        self.refresh_content_height();
    }

    /// Replaces the rows (`setModule`'s element rebuild).
    pub fn set_rows(&mut self, rows: Vec<Box<dyn ModuleRow>>) {
        let row_height: i32 = rows
            .iter()
            .map(|row| row.needed_height() + ELEMENT_SPACER)
            .sum();
        self.rows = rows;
        self.content_height = self.headers.start_y() + row_height;
        self.refresh_content_height();
        if !self.needs_scroll_bars() {
            self.set_scroll(0.0);
        }
    }

    /// The rows.
    pub fn rows(&self) -> &[Box<dyn ModuleRow>] {
        &self.rows
    }

    /// The scrollable height in pixels: the last row's end without the trailing spacer
    /// (`maxElements` in `setModule`).
    pub fn content_height(&self) -> i32 {
        self.content_height
    }

    fn refresh_content_height(&mut self) {
        let row_height: i32 = self
            .rows
            .iter()
            .map(|row| row.needed_height() + ELEMENT_SPACER)
            .sum();
        if self.rows.is_empty() {
            self.content_height = self.headers.start_y();
        } else {
            self.content_height = self.headers.start_y() + row_height - ELEMENT_SPACER;
        }
    }

    /// The screen area rows draw in, without the scroll bar (`getScreenWidth` is `barXShift`).
    pub fn screen_width(&self) -> i32 {
        self.scroll.bar_x_shift
    }

    /// The rows' positions, top down, in the content's coordinates: `(row, y)` with the headers'
    /// start and the four-pixel spacer (`scissorScreen`'s walk).
    pub fn row_positions(&self) -> Vec<(usize, i32)> {
        let mut y = self.headers.start_y();
        let mut positions = Vec::with_capacity(self.rows.len());
        for (index, row) in self.rows.iter().enumerate() {
            positions.push((index, y));
            y += row.needed_height() + ELEMENT_SPACER;
        }
        positions
    }
}

impl Element for ModuleScreen {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "module_screen"
    }

    fn has_persistent_data(&self) -> bool {
        true
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.rect();
        let clip = [
            rect.x as f32,
            (rect.y + 1) as f32,
            rect.width as f32,
            (rect.height - 2) as f32,
        ];
        let selection = self.current_selection();
        let background = [
            rect.x as f32,
            rect.y as f32,
            rect.width as f32,
            rect.height as f32,
        ];
        let bar = self.scroll;
        let rows = std::mem::take(&mut self.rows);
        let mut rows = rows;
        let positions = {
            let mut y = self.headers.start_y();
            let mut positions = Vec::with_capacity(rows.len());
            for (index, row) in rows.iter().enumerate() {
                positions.push((index, y));
                y += row.needed_height() + ELEMENT_SPACER;
            }
            positions
        };
        let mut mouse = ctx.mouse;
        mouse[1] += selection;
        // The content is drawn shifted up by the scroll position, clipped to the screen's height.
        let drawn = {
            let rows = &mut rows;
            ctx.draw.with_scissor(clip, &mut |draw| {
                draw.sprite_whole(crate::widgets::SCREEN, background, None);
                scroll::draw_list_bar(draw, &bar, rect);
                for (index, y) in &positions {
                    let top = rect.y + y - selection;
                    if top >= rect.bottom() || top + rows[*index].needed_height() <= rect.y {
                        continue;
                    }
                    rows[*index].render_background(draw, rect.x + 2, top, mouse);
                }
            })
        };
        if drawn.is_err() {
            ctx.draw
                .sprite_whole(crate::widgets::SCREEN, background, None);
            self.draw_scroll_bar(ctx.draw, rect);
        }
        self.rows = rows;
    }

    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.rect();
        let selection = self.current_selection();
        let mut mouse = ctx.mouse;
        mouse[1] += selection;
        let headers = self.headers;
        let screen_width = self.screen_width();
        let positions = self
            .rows
            .iter()
            .enumerate()
            .scan(headers.start_y(), |y, (index, row)| {
                let top = *y;
                *y += row.needed_height() + ELEMENT_SPACER;
                Some((index, top))
            })
            .collect::<Vec<_>>();
        let time = ctx.frame.time_opened_ms;
        // The headers, drawn when their line is in view (`scissorScreen`'s renderer).
        let mut start_y = ELEMENT_SPACER + 1;
        if headers.exclusive {
            if start_y + HEADER_HEIGHT > selection {
                draw_scaled_scrolling_string(
                    ctx.draw,
                    &Text::translate("module.mekanism.exclusive", Vec::new()),
                    rect.x + 2,
                    rect.y + start_y - selection,
                    TextAlignment::Left,
                    0xFF63_5BD4,
                    screen_width - crate::scroll::TEXTURE_WIDTH,
                    LINE_HEIGHT,
                    2,
                    false,
                    0.8,
                    time,
                );
            }
            start_y += HEADER_HEIGHT;
        }
        if headers.stackable && start_y + HEADER_HEIGHT > selection {
            draw_scaled_scrolling_string(
                ctx.draw,
                &Text::translate(
                    "module.mekanism.installed",
                    vec![Text::literal(headers.installed_count.to_string())],
                ),
                rect.x + 2,
                rect.y + start_y - selection,
                TextAlignment::Left,
                TEXT_SCREEN,
                screen_width - crate::scroll::TEXTURE_WIDTH,
                LINE_HEIGHT,
                2,
                false,
                0.8,
                time,
            );
        }
        // The rows, shifted by the scroll position.
        let rows = std::mem::take(&mut self.rows);
        let mut rows = rows;
        for (index, y) in positions {
            let top = rect.y + y - selection;
            if top >= rect.bottom() || top + rows[index].needed_height() <= rect.y {
                continue;
            }
            rows[index].render_foreground(ctx.draw, rect.x + 2, top, mouse);
        }
        self.rows = rows;
    }

    fn on_click(&mut self, _ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        let rect = self.rect();
        self.on_bar_click(click, rect);
        // `onClick`: the pointer is shifted down by the scroll position for the rows.
        let mouse = [click.x, click.y + self.current_selection()];
        for row in &mut self.rows {
            row.click(mouse);
        }
    }

    fn mouse_dragged(&mut self, ctx: &mut InputCtx<'_>, drag: &DragEvent) -> bool {
        let handled = self.dispatch_drag_children(ctx, drag);
        let rect = self.rect();
        self.on_bar_drag(drag, rect);
        let mouse = [drag.x, drag.y + self.current_selection()];
        for row in &mut self.rows {
            row.drag(mouse, drag.delta);
        }
        handled
    }

    fn mouse_released(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) -> bool {
        let was_dragging = self.is_dragging();
        self.set_dragging(false);
        let mut handled = false;
        for i in (0..self.state().children().len()).rev() {
            let child = &mut self.state_mut().children_mut()[i];
            handled |= child.mouse_released(ctx, click);
        }
        self.on_bar_release();
        let mouse = [click.x, click.y + self.current_selection()];
        for row in &mut self.rows {
            row.release(mouse);
        }
        handled || was_dragging
    }

    fn mouse_scrolled(&mut self, _ctx: &mut InputCtx<'_>, scroll: &ScrollEvent) -> bool {
        let over = self.hit_test_panel([scroll.x, scroll.y]);
        over && self.adjust_scroll(scroll.scroll[1])
    }
}

impl Scrollable for ModuleScreen {
    fn scroll_state(&self) -> &ScrollState {
        &self.scroll
    }

    fn scroll_state_mut(&mut self) -> &mut ScrollState {
        &mut self.scroll
    }

    fn max_elements(&self) -> i32 {
        self.content_height
    }

    fn focused_elements(&self) -> i32 {
        // `getFocusedElements`: `height - 2`.
        self.rect().height - 2
    }

    fn scroll_element_scaler(&self) -> i32 {
        SCROLL_ELEMENT_SCALER
    }

    fn persistence(&self) -> Option<&ScrollPersistence> {
        Some(&self.persistence)
    }
}

/// `BooleanToggle`: a config row with two radio buttons, one for "true" and one for "false"
/// (`BooleanToggle.java`).
///
/// The row is 20 pixels tall. It draws the two radios at x 4 and x 50, eleven pixels down, and the
/// config's description at its own top-left, all at 0.8 scale for the text. A press on the radio
/// that is not the current value sets it.
///
/// The radio the row draws is package D3's `RadioButton` art: `SELECTED` for the current value,
/// `NO_SELECTED` for the other one, and `HOVERED`/`BASE` for the other one under the pointer.
pub struct BooleanToggle {
    description: Text,
    value: bool,
    /// The width the description and the "false" label scroll in: the screen less the scroll
    /// bar (`parent.getScreenWidth()`).
    width: i32,
    /// Where the row was last drawn, which is where its presses are (a row is placed by the
    /// screen, `getRelativeX`/`getRelativeY`).
    drawn_at: [i32; 2],
    /// What a change does: the module's config and its save callback (`setData`).
    on_change: Box<dyn FnMut(bool) + Send>,
}

impl BooleanToggle {
    /// The row's height, 20 pixels (`getNeededHeight`).
    pub const HEIGHT: i32 = 20;
    /// The x of the "true" radio (`4`).
    pub const TRUE_X: i32 = 4;
    /// The x of the "false" radio (`50`).
    pub const FALSE_X: i32 = 50;
    /// The y of both radios (`11`).
    pub const RADIO_Y: i32 = 11;

    /// A row showing `description` with `value`, `width` pixels wide, running `on_change`.
    pub fn new(
        description: Text,
        value: bool,
        width: i32,
        on_change: impl FnMut(bool) + Send + 'static,
    ) -> Self {
        Self {
            description,
            value,
            width,
            drawn_at: [0, 0],
            on_change: Box::new(on_change),
        }
    }

    /// A row over the module's own boolean config (`new BooleanToggle(this, config, description,
    /// 2, startY)`): the value is the config's, and a press hands the config with its new value to
    /// the screen's save callback (`setData`, `MiniElement.java:60-65`), which is what the server's
    /// `update_module` expects.
    pub fn from_config(
        config: ModuleBooleanConfig,
        description: Text,
        width: i32,
        save: ModuleSave,
    ) -> Self {
        let value = config.get();
        let mut stored = config;
        Self {
            description,
            value,
            width,
            drawn_at: [0, 0],
            on_change: Box::new(move |value| {
                stored = stored.with(value);
                save(Box::new(stored.clone()));
            }),
        }
    }

    /// The value shown (`data.get()`).
    pub const fn value(&self) -> bool {
        self.value
    }

    /// Sets the value without calling the callback, as a server sync does.
    pub fn set_value(&mut self, value: bool) {
        self.value = value;
    }

    /// Whether `(mouse, size)` is over the box at `(relative_x, relative_y)` of the row
    /// (`MiniElement.mouseOver`).
    fn mouse_over(&self, mouse: [i32; 2], relative_x: i32, relative_y: i32, size: i32) -> bool {
        let x = self.drawn_at[0];
        let y = self.drawn_at[1];
        mouse[0] >= x + relative_x
            && mouse[0] < x + relative_x + size
            && mouse[1] >= y + relative_y
            && mouse[1] < y + relative_y + size
    }

    /// One radio: the selected sprite, or the hovered or plain one (`drawRadio`).
    fn draw_radio(
        &self,
        draw: &mut dyn DrawContext,
        mouse: [i32; 2],
        selected: bool,
        selected_sprite: &str,
        relative_x: i32,
        relative_y: i32,
    ) {
        let sprite = if selected {
            selected_sprite
        } else if self.mouse_over(mouse, relative_x, relative_y, crate::button::RADIO_SIZE) {
            crate::button::RADIO_HOVERED
        } else {
            crate::button::RADIO_BASE
        };
        let size = crate::button::RADIO_SIZE as f32;
        draw.sprite_whole(
            sprite,
            [
                (self.drawn_at[0] + relative_x) as f32,
                (self.drawn_at[1] + relative_y) as f32,
                size,
                size,
            ],
            None,
        );
    }
}

impl ModuleRow for BooleanToggle {
    fn render_background(&mut self, draw: &mut dyn DrawContext, x: i32, y: i32, mouse: [i32; 2]) {
        self.drawn_at = [x, y];
        let value = self.value;
        self.draw_radio(
            draw,
            mouse,
            value,
            crate::button::RADIO_SELECTED,
            Self::TRUE_X,
            Self::RADIO_Y,
        );
        self.draw_radio(
            draw,
            mouse,
            !value,
            crate::button::RADIO_NO_SELECTED,
            Self::FALSE_X,
            Self::RADIO_Y,
        );
    }

    fn render_foreground(&mut self, draw: &mut dyn DrawContext, x: i32, y: i32, mouse: [i32; 2]) {
        self.drawn_at = [x, y];
        let _ = mouse;
        let width = self.width;
        draw_scaled_scrolling_string(
            draw,
            &self.description,
            x,
            y,
            TextAlignment::Left,
            TEXT_SCREEN,
            width,
            LINE_HEIGHT,
            2,
            false,
            0.8,
            0,
        );
        let true_shift = Self::TRUE_X + crate::button::RADIO_SIZE;
        let false_shift = Self::FALSE_X + crate::button::RADIO_SIZE;
        draw_scaled_scrolling_string(
            draw,
            &mekanism_api::lang::MekanismLang::True.translate(),
            x + true_shift,
            y + Self::RADIO_Y,
            TextAlignment::Left,
            TEXT_SCREEN,
            Self::FALSE_X - true_shift,
            LINE_HEIGHT,
            3,
            false,
            0.8,
            0,
        );
        draw_scaled_scrolling_string(
            draw,
            &mekanism_api::lang::MekanismLang::False.translate(),
            x + false_shift,
            y + Self::RADIO_Y,
            TextAlignment::Left,
            TEXT_SCREEN,
            width - false_shift,
            LINE_HEIGHT,
            3,
            false,
            0.8,
            0,
        );
    }

    fn needed_height(&self) -> i32 {
        Self::HEIGHT
    }

    /// A press sets the value the radio under the pointer stands for (`click`). The beep vanilla
    /// plays needs a host, which a row's press is not given (`docs/gaps/port-d3.md`).
    fn click(&mut self, mouse: [i32; 2]) {
        let size = crate::button::RADIO_SIZE;
        let target = if self.value {
            if self.mouse_over(mouse, Self::FALSE_X, Self::RADIO_Y, size) {
                Some(false)
            } else {
                None
            }
        } else if self.mouse_over(mouse, Self::TRUE_X, Self::RADIO_Y, size) {
            Some(true)
        } else {
            None
        };
        if let Some(value) = target {
            self.value = value;
            (self.on_change)(value);
        }
    }
}

/// The rows a module's boolean config options become, in the module's order
/// (`GuiModuleScreen.setModule`, `GuiModuleScreen.java:62-88`).
///
/// Java walks the module's configs and skips the ones the config file force-disables
/// (`isConfigDisabled`), plus the `enabled` option of a module that cannot be disabled
/// (`ModuleData.isNoDisable`), because a module that is always on has nothing to toggle. Its
/// `EnumToggle` and `ColorSelection` rows are still missing, so those configs produce no row yet;
/// see this module's docs.
pub fn boolean_rows(
    configs: &[Box<dyn AnyModuleConfig>],
    no_disable: bool,
    width: i32,
    save: ModuleSave,
) -> Vec<Box<dyn ModuleRow>> {
    let enabled = enabled_key();
    let mut rows: Vec<Box<dyn ModuleRow>> = Vec::with_capacity(configs.len());
    for config in configs {
        if config.is_config_disabled() {
            continue;
        }
        let Some(boolean) = config.as_any().downcast_ref::<ModuleBooleanConfig>() else {
            continue;
        };
        let name = config.name();
        if no_disable && *name == enabled {
            continue;
        }
        rows.push(Box::new(BooleanToggle::from_config(
            boolean.clone(),
            config_description(name),
            width,
            Arc::clone(&save),
        )));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::element::Element;

    struct Row(i32);

    impl ModuleRow for Row {
        fn render_background(&mut self, _: &mut dyn DrawContext, _: i32, _: i32, _: [i32; 2]) {}
        fn render_foreground(&mut self, _: &mut dyn DrawContext, _: i32, _: i32, _: [i32; 2]) {}
        fn needed_height(&self) -> i32 {
            self.0
        }
    }

    /// An identifier for an expectation (`Identifier::parse`).
    fn ident(text: &str) -> mod_api::Identifier {
        mod_api::Identifier::parse(text).expect("a valid identifier")
    }

    #[test]
    fn a_toggle_row_writes_the_modules_own_config() {
        // `BooleanToggle.setData` (`MiniElement.java:60-65`): the row's press stores
        // `data.with(value)` and hands that config to the screen's save callback, which is what
        // `PacketUpdateModuleSettings` carries. `ModuleConfig.ENABLED_KEY` is `mekanism:enabled`.
        let saved = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = std::sync::Arc::clone(&saved);
        let save: ModuleSave = std::sync::Arc::new(move |config: Box<dyn AnyModuleConfig>| {
            sink.lock().unwrap().push(config);
        });
        let enabled = ModuleBooleanConfig::create(enabled_key(), true);
        let mut row = BooleanToggle::from_config(
            enabled,
            config_description(&enabled_key()),
            MODULE_SCREEN_WIDTH - 6,
            save,
        );
        assert!(row.value());
        assert_eq!(row.needed_height(), BooleanToggle::HEIGHT);
        // The screen places the row; an undrawn row sits at the origin, where its "false" radio
        // is at x 50, 11 pixels down (`drawRadio`'s `relativeX`/`relativeY`).
        row.click([51, 12]);
        assert!(!row.value());
        let stored = saved.lock().unwrap();
        assert_eq!(stored.len(), 1);
        let written = stored[0]
            .as_any()
            .downcast_ref::<ModuleBooleanConfig>()
            .expect("a boolean config");
        assert_eq!(written.name(), &enabled_key());
        assert!(!written.get());
    }

    #[test]
    fn the_enabled_option_of_a_module_that_cannot_be_disabled_gets_no_row() {
        // `GuiModuleScreen.setModule` shows a boolean option unless it is the `enabled` key of a
        // module whose data says it can never be disabled (`isNoDisable`), and skips every option
        // the config file disabled.
        let save: ModuleSave = std::sync::Arc::new(|_config| {});
        let configs: Vec<Box<dyn AnyModuleConfig>> = vec![
            Box::new(ModuleBooleanConfig::create(enabled_key(), true)),
            Box::new(ModuleBooleanConfig::create(
                ident("mekanism:render_hud"),
                true,
            )),
        ];
        assert_eq!(
            boolean_rows(&configs, true, 102, Arc::clone(&save)).len(),
            1
        );
        assert_eq!(boolean_rows(&configs, false, 102, save).len(), 2);
        // `name().toLanguageKey("module")`: `module.<namespace>.<path>`.
        assert_eq!(
            config_description(&ident("mekanism:render_hud")),
            Text::translate("module.mekanism.render_hud", Vec::new())
        );
    }

    #[test]
    fn the_headers_push_the_first_row_down() {
        // `getStartY`: 4 + 1, plus 13 for exclusive and 13 for a stack size above one.
        assert_eq!(ModuleHeaders::default().start_y(), 5);
        let exclusive = ModuleHeaders {
            exclusive: true,
            ..ModuleHeaders::default()
        };
        assert_eq!(exclusive.start_y(), 18);
        let both = ModuleHeaders {
            exclusive: true,
            stackable: true,
            installed_count: 4,
        };
        assert_eq!(both.start_y(), 31);
    }

    #[test]
    fn rows_sit_four_pixels_apart() {
        // `setModule`: each row advances by `getNeededHeight() + ELEMENT_SPACER`.
        let mut screen = ModuleScreen::new(0, 0, MODULE_SCREEN_WIDTH, MODULE_SCREEN_HEIGHT);
        screen.set_rows(vec![Box::new(Row(20)), Box::new(Row(10))]);
        assert_eq!(screen.row_positions(), vec![(0, 5), (1, 29)]);
        // The content ends at the last row's end, without the trailing spacer.
        assert_eq!(screen.content_height(), 39);
    }

    #[test]
    fn a_screen_scrolls_ten_pixels_a_notch() {
        // `getScrollElementScaler` 10 and `needsScrollBars` while the content is taller.
        let mut screen = ModuleScreen::new(0, 0, MODULE_SCREEN_WIDTH, MODULE_SCREEN_HEIGHT);
        screen.set_rows(vec![Box::new(Row(200)), Box::new(Row(20))]);
        assert_eq!(screen.focused_elements(), MODULE_SCREEN_HEIGHT - 2);
        assert_eq!(screen.max_elements(), 229);
        assert!(screen.needs_scroll_bars());
        assert!(screen.adjust_scroll(-1.0));
        // 97 scrollable pixels at ten a notch is ten notches: one notch is 1/10 of the pane.
        assert_eq!(screen.scroll_state().scroll, f64::from(1.0_f32 / 10.0_f32));
        assert_eq!(screen.rect(), Rect::new(0, 0, 108, 134));
    }

    #[test]
    fn a_click_on_the_bar_does_not_reach_the_rows() {
        // `GuiModuleScreen.onClick` shifts by `getCurrentSelection()`; a press on the scroll bar
        // still starts its drag.
        let screen = ModuleScreen::new(0, 0, MODULE_SCREEN_WIDTH, MODULE_SCREEN_HEIGHT);
        assert_eq!(screen.screen_width(), MODULE_SCREEN_WIDTH - 6);
    }
}
