// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The concrete scroll panes: `GuiTextScrollList`, `GuiSlotScroll` and the generic
//! `GuiInstallableScrollList` behind the module and upgrade lists.
//!
//! `GuiInstallableScrollList`'s three Java subclasses (`GuiModuleScrollList`,
//! `GuiUpgradeScrollList`, `GuiRobitSkinSelectScroll`) read the module container (E19's
//! `mekanism-gear`), a tile's upgrade component (C4's `mekanism-tile`) and the robit skin
//! manager (E19's models). Their layout lives here; the values come through closures, so those
//! callers are thin when their crates are wired in.

use crate::element::{ClickEvent, DrawCtx, Element, ElementState, InputCtx, ScrollEvent};
use crate::geometry::{Rect, TextAlignment, Tooltip};
use crate::scroll::{
    LIST_SELECTION, ScrollList, ScrollPersistence, ScrollState, Scrollable, draw_bar,
};
use crate::text::{LINE_HEIGHT, TEXT_SCREEN, draw_scaled_scrolling_string};
use crate::widgets::SCREEN;
use mekanism_util::unit_display;
use mod_api::{DrawContext, ItemResource, ItemStack, Text, TooltipElement};

/// A slot's side in GUI pixels (`SlotType.SLOT_SIZE`).
pub const SLOT_SIZE: i32 = 18;
/// The inner slot area, one pixel in from each edge (`GuiSlotScroll.INNER_SIZE`).
pub const INNER_SLOT_SIZE: i32 = SLOT_SIZE - 2;
/// The slot hover fill (`GuiSlot.DEFAULT_HOVER_COLOR`).
pub const SLOT_HOVER_COLOR: u32 = 0x80FF_FFFF;
/// The normal slot sprite (`SlotType.NORMAL.getTexture()`).
pub const SLOT_NORMAL: &str = "mekanism:slot/normal";
/// The empty slot sprite (`SlotType.DARK.getTexture()`).
pub const SLOT_DARK: &str = "mekanism:slot/dark";
/// The installable list's row sprites (`GuiInstallableScrollList`).
pub const LIST_BASE: &str = "mekanism:list/base";
/// The hovered row (`list/hovered`).
pub const LIST_HOVERED: &str = "mekanism:list/hovered";
/// The selected row (`list/selected`).
pub const LIST_SELECTED: &str = "mekanism:list/selected";
/// The row's slot sprite (`list/slot`).
pub const LIST_SLOT: &str = "mekanism:list/slot";
/// The hovered row's slot (`list/slot_hovered`).
pub const LIST_SLOT_HOVERED: &str = "mekanism:list/slot_hovered";
/// The selected row's slot (`list/slot_selected`).
pub const LIST_SLOT_SELECTED: &str = "mekanism:list/slot_selected";

/// A list of text rows (`GuiTextScrollList`), used for the miner and transporter filter names.
pub struct TextScrollList {
    state: ElementState,
    scroll: ScrollState,
    persistence: ScrollPersistence,
    entries: Vec<String>,
    selected: i32,
}

impl TextScrollList {
    /// A text list at `(x, y)` measuring `width` by `height`, with ten-pixel rows on an inner
    /// screen (`GuiTextScrollList.java:20-22`).
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self::with_persistence(x, y, width, height, ScrollPersistence::new())
    }

    /// A text list whose scroll and selection survive a screen rebuild.
    pub fn with_persistence(
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        persistence: ScrollPersistence,
    ) -> Self {
        let scroll = ScrollState::new(width - 6, 2, 4, 4, height - 4);
        let selected = persistence.selected();
        Self {
            state: ElementState::new(Rect::new(x, y, width, height)),
            scroll: ScrollState {
                scroll: persistence.scroll(),
                ..scroll
            },
            persistence,
            entries: Vec::new(),
            selected,
        }
    }

    /// The rows (`textEntries`).
    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    /// The selected row, -1 for none (`getSelection`).
    pub const fn selection(&self) -> i32 {
        self.selected
    }

    /// Replaces the rows; a selection past the new end is cleared and a list that now fits
    /// starts at the top (`setText`).
    pub fn set_text(&mut self, text: Option<Vec<String>>) {
        match text {
            None => self.entries.clear(),
            Some(text) => {
                if self.selected > text.len() as i32 - 1 {
                    self.clear_selection();
                }
                self.entries = text;
            }
        }
        if !self.needs_scroll_bars() {
            self.set_scroll(0.0);
        }
    }
}

impl Element for TextScrollList {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "text_scroll_list"
    }

    // GuiScrollableElement supplies the bounds; GuiUtils.java:51–53 scissors scrolling content.
    fn viewport(&self) -> Option<Rect> {
        Some(self.rect())
    }

    fn hit_test_panel(&self, point: [i32; 2]) -> bool {
        self.state.visible && self.rect().contains(point[0], point[1])
    }

    fn mouse_clicked(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) -> bool {
        self.hit_test_panel([click.x, click.y]) && self.dispatch_click_children(ctx, click)
    }

    fn has_persistent_data(&self) -> bool {
        true
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        // `GuiScrollList.drawBackground`, clipped to the list's own rectangle so a row that
        // scrolled out of view cannot paint outside it.
        let clip = self.rect().to_f32();
        let rect = self.rect();
        let bar = self.scroll;
        let offset = self.scroll_offset();
        let selected = self.selected;
        let start = self.current_selection();
        let focused = self.focused_elements();
        let element_height = self.element_height();
        let highlight =
            (selected != -1 && selected >= start && selected < start + focused).then(|| {
                [
                    (rect.x + 1) as f32,
                    (rect.y + 1 + (selected - start) * element_height) as f32,
                    (bar.bar_x_shift - 2) as f32,
                    element_height as f32,
                ]
            });
        let draw = &mut *ctx.draw;
        draw.sprite_whole(SCREEN, clip, None);
        draw.sprite_whole(
            crate::scroll::LIST_BORDER,
            [
                (bar.bar_x(rect) - 1) as f32,
                (bar.bar_y(rect) - 1) as f32,
                6.0,
                (bar.max_bar_height + 2) as f32,
            ],
            None,
        );
        draw.sprite_whole(
            crate::scroll::LIST_BAR,
            [
                bar.bar_x(rect) as f32,
                (bar.bar_y(rect) + offset) as f32,
                bar.bar_width as f32,
                bar.bar_height as f32,
            ],
            None,
        );
        // `renderElements`: the selected row's highlight.
        if let Some(highlight) = highlight {
            draw.sprite_whole(LIST_SELECTION, highlight, None);
        }
    }

    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        if self.entries.is_empty() {
            return;
        }
        let start = self.current_selection();
        let focused = self.focused_elements();
        let max_elements = self.max_elements();
        let element_height = self.element_height();
        let rect = self.rect();
        let time = ctx.frame.time_opened_ms;
        for i in 0..focused {
            let index = start + i;
            if index >= max_elements {
                break;
            }
            let text = Text::literal(self.entries[index as usize].clone());
            draw_scaled_scrolling_string(
                ctx.draw,
                &text,
                rect.x,
                rect.y + 2 + element_height * i,
                TextAlignment::Left,
                TEXT_SCREEN,
                self.scroll.bar_x_shift,
                LINE_HEIGHT,
                2,
                false,
                0.8,
                time,
            );
        }
    }

    fn on_click(&mut self, _ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        let rect = self.rect();
        self.on_bar_click(click, rect);
        self.on_list_click(click);
    }

    fn mouse_dragged(&mut self, ctx: &mut InputCtx<'_>, drag: &crate::element::DragEvent) -> bool {
        let handled = self.dispatch_drag_children(ctx, drag);
        let rect = self.rect();
        self.on_bar_drag(drag, rect);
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
        handled || was_dragging
    }

    fn mouse_scrolled(&mut self, _ctx: &mut InputCtx<'_>, scroll: &ScrollEvent) -> bool {
        self.on_list_scroll(scroll)
    }
}

impl Scrollable for TextScrollList {
    fn scroll_state(&self) -> &ScrollState {
        &self.scroll
    }

    fn scroll_state_mut(&mut self) -> &mut ScrollState {
        &mut self.scroll
    }

    fn max_elements(&self) -> i32 {
        self.entries.len() as i32
    }

    fn focused_elements(&self) -> i32 {
        self.list_focused_elements()
    }

    fn persistence(&self) -> Option<&ScrollPersistence> {
        Some(&self.persistence)
    }
}

impl ScrollList for TextScrollList {
    fn element_height(&self) -> i32 {
        10
    }

    fn background(&self) -> &'static str {
        SCREEN
    }

    fn has_selection(&self) -> bool {
        self.selected != -1
    }

    fn set_selected_index(&mut self, index: i32) {
        self.selected = index;
        self.persistence.set_selected(index);
    }

    fn clear_selection(&mut self) {
        self.set_selected_index(-1);
    }

    fn render_elements(&mut self, _draw: &mut dyn DrawContext, _mouse: [i32; 2]) {
        // The selection highlight is drawn in `render_background_overlay` so the rows' labels
        // can be drawn over it in the foreground pass.
    }
}

/// One row of a [`SlotScroll`]: an item and how many of it the list's owner holds
/// (`IScrollableSlot`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrollableSlot {
    /// The row's stack (`itemType`).
    pub stack: ItemStack,
    /// How many there are (`count`), which may be 0.
    pub count: i64,
}

impl ScrollableSlot {
    /// A row of `stack`, `count` of it.
    pub const fn new(stack: ItemStack, count: i64) -> Self {
        Self { stack, count }
    }
}

/// What a click on a [`SlotScroll`] row does (`ISlotClickHandler.onClick`): the row's index in
/// the list, which button, whether Shift was held and the client.
pub type SlotClick = Box<dyn FnMut(Option<usize>, i32, bool, &mut dyn mod_api::ClientHost) + Send>;

/// `GuiSlotScroll.getSlot`'s arithmetic: the slot index at `mouse` in a grid of `x_slots` by
/// `y_slots` 18-pixel slots at `rect`, its first visible row `start_row`, and `slot_count` rows in
/// the list. `None` on a border pixel or past the last row.
pub fn slot_index_at(
    rect: Rect,
    x_slots: i32,
    y_slots: i32,
    start_row: i32,
    mouse: [i32; 2],
    slot_count: usize,
) -> Option<usize> {
    let slot_x = (mouse[0] - rect.x) / SLOT_SIZE;
    let slot_y = (mouse[1] - rect.y) / SLOT_SIZE;
    let start_x = rect.x + slot_x * SLOT_SIZE + 1;
    let start_y = rect.y + slot_y * SLOT_SIZE + 1;
    if mouse[0] < start_x
        || mouse[0] >= start_x + INNER_SLOT_SIZE
        || mouse[1] < start_y
        || mouse[1] >= start_y + INNER_SLOT_SIZE
    {
        return None;
    }
    if slot_x < 0 || slot_y < 0 || slot_x >= x_slots || slot_y >= y_slots {
        return None;
    }
    let index = ((slot_y + start_row) * x_slots + slot_x) as usize;
    (index < slot_count).then_some(index)
}

/// How many rows a slot grid needs for `slots` slots of `x_slots` columns
/// (`Mth.ceil((double) size / xSlots)`).
pub fn slot_rows(slots: usize, x_slots: i32) -> i32 {
    (slots as i32 + x_slots - 1) / x_slots
}

/// A grid of item slots with a scroll bar (`GuiSlotScroll`), used for the QIO frequency view.
pub struct SlotScroll {
    state: ElementState,
    scroll: ScrollState,
    persistence: ScrollPersistence,
    x_slots: i32,
    y_slots: i32,
    slots: Box<dyn Fn() -> Vec<ScrollableSlot> + Send>,
    click: SlotClick,
    hover_tooltip: Option<([i32; 2], Tooltip)>,
}

impl SlotScroll {
    /// A slot grid at `(x, y)` of `x_slots` by `y_slots` 18-pixel slots, its bar four pixels to
    /// the right of the last column (`GuiSlotScroll.java:55-64`).
    pub fn new(
        x: i32,
        y: i32,
        x_slots: i32,
        y_slots: i32,
        slots: impl Fn() -> Vec<ScrollableSlot> + Send + 'static,
        click: SlotClick,
    ) -> Self {
        Self::with_persistence(
            x,
            y,
            x_slots,
            y_slots,
            slots,
            click,
            ScrollPersistence::new(),
        )
    }

    /// A grid whose scroll position survives a screen rebuild.
    #[allow(clippy::too_many_arguments)]
    pub fn with_persistence(
        x: i32,
        y: i32,
        x_slots: i32,
        y_slots: i32,
        slots: impl Fn() -> Vec<ScrollableSlot> + Send + 'static,
        click: SlotClick,
        persistence: ScrollPersistence,
    ) -> Self {
        // `GuiScrollBar`'s own geometry (`GuiScrollBar.java:26-28`): 12 by 15 at (+1, +1) of a
        // bar `SLOT_SIZE * ySlots` tall, two pixels of travel held back.
        let scroll = ScrollState::new(SLOT_SIZE * x_slots + 4, 0, 12, 15, SLOT_SIZE * y_slots - 2);
        Self {
            state: ElementState::new(Rect::new(
                x,
                y,
                SLOT_SIZE * x_slots + SLOT_SIZE,
                SLOT_SIZE * y_slots,
            )),
            scroll: ScrollState {
                scroll: persistence.scroll(),
                ..scroll
            },
            persistence,
            x_slots,
            y_slots,
            slots: Box::new(slots),
            click,
            hover_tooltip: None,
        }
    }

    /// The rows (`getSlotList`).
    pub fn slot_list(&self) -> Vec<ScrollableSlot> {
        (self.slots)()
    }

    /// The row under the pointer, outside a slot's border and inside the grid (`getSlot`).
    pub fn slot_at(&self, mouse: [i32; 2]) -> Option<usize> {
        self.index_at(mouse, self.slot_list().len())
    }

    fn index_at(&self, mouse: [i32; 2], count: usize) -> Option<usize> {
        slot_index_at(
            self.rect(),
            self.x_slots,
            self.y_slots,
            self.start_row(count),
            mouse,
            count,
        )
    }

    fn start_row(&self, count: usize) -> i32 {
        let extra_rows = (slot_rows(count, self.x_slots) - self.y_slots).max(0);
        ((f64::from(extra_rows) + 0.5) * self.scroll.scroll) as i32
    }

    fn tooltip_at(
        &self,
        mouse: [i32; 2],
        resolve: impl FnOnce(&ItemResource) -> Option<Vec<TooltipElement>>,
    ) -> Option<Tooltip> {
        use mekanism_api::text::{EnumColor, LangEntry, TextArg};
        let slots = self.slot_list();
        let slot = &slots[self.index_at(mouse, slots.len())?];
        let mut lines = Vec::new();
        for element in resolve(&ItemResource::of(&slot.stack))? {
            // ItemResource::tooltip requests text lines only; images belong to the gather hook.
            if let TooltipElement::Text(mut line, rgba) = element {
                if rgba != u32::MAX && line.style.color.is_none() {
                    let [r, g, b, _] = rgba.to_le_bytes();
                    line = mekanism_api::text::color(line, u32::from_be_bytes([0, r, g, b]));
                }
                lines.push(line);
            }
        }
        if slot.count >= 10_000 {
            lines.push(
                mekanism_api::lang::MekanismLang::QioStoredCount.translate_colored_args(
                    EnumColor::Gray,
                    &[
                        TextArg::EnumColor(EnumColor::Indigo),
                        TextArg::from(mekanism_util::text::text_utils::format_int(slot.count)),
                    ],
                ),
            );
        }
        (!lines.is_empty()).then(|| Tooltip::new(lines))
    }
}

impl Element for SlotScroll {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "slot_scroll"
    }

    // GuiScrollableElement supplies the bounds; GuiUtils.java:51–53 scissors scrolling content.
    fn viewport(&self) -> Option<Rect> {
        Some(self.rect())
    }

    fn hit_test_panel(&self, point: [i32; 2]) -> bool {
        self.state.visible && self.rect().contains(point[0], point[1])
    }

    fn mouse_clicked(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) -> bool {
        self.hit_test_panel([click.x, click.y]) && self.dispatch_click_children(ctx, click)
    }

    fn has_persistent_data(&self) -> bool {
        true
    }

    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.rect();
        let list = self.slot_list();
        let slot_type = if list.is_empty() {
            SLOT_DARK
        } else {
            SLOT_NORMAL
        };
        // `GuiSlotScroll.drawBackground`: the slot grid, then each visible stack.
        let grid = [
            rect.x as f32,
            rect.y as f32,
            (SLOT_SIZE * self.x_slots) as f32,
            (SLOT_SIZE * self.y_slots) as f32,
        ];
        ctx.draw.sprite_whole(slot_type, grid, None);
        if !list.is_empty() {
            let start = self.start_row(list.len()) * self.x_slots;
            let max = self.x_slots * self.y_slots;
            for i in 0..max {
                let Some(slot) = list.get((start + i) as usize) else {
                    break;
                };
                let x = rect.x + SLOT_SIZE * (i % self.x_slots) + 1;
                let y = rect.y + SLOT_SIZE * (i / self.x_slots) + 1;
                ctx.draw.item_stack(&slot.stack, [x as f32, y as f32], 16.0);
                let count = slot.count;
                let text = if count == 0 {
                    Some(Text::literal("0"))
                } else if count > 1 {
                    if count < 10_000 {
                        Some(Text::literal(count.to_string()))
                    } else {
                        Some(unit_display::get_display(count, 1))
                    }
                } else {
                    None
                };
                if let Some(text) = text {
                    let width = ctx.draw.text_width_styled(&text) * 0.6;
                    let scale = if width >= INNER_SLOT_SIZE as f32 {
                        0.5
                    } else {
                        0.6
                    };
                    draw_scaled_scrolling_string(
                        ctx.draw,
                        &text,
                        x,
                        y + 9,
                        TextAlignment::Right,
                        0xFFFF_FFFF,
                        INNER_SLOT_SIZE,
                        LINE_HEIGHT,
                        0,
                        true,
                        scale,
                        ctx.frame.time_opened_ms,
                    );
                }
            }
        }
        // Java adds the bar as a child; the port owns the bar's state, so it draws here.
        draw_bar(ctx.draw, &self.scroll, rect, self.needs_scroll_bars());
    }

    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        self.hover_tooltip = None;
        let rect = self.rect();
        let slot_x = (ctx.mouse[0] - rect.x) / SLOT_SIZE;
        let slot_y = (ctx.mouse[1] - rect.y) / SLOT_SIZE;
        if slot_x >= 0 && slot_y >= 0 && slot_x < self.x_slots && slot_y < self.y_slots {
            let start_x = rect.x + slot_x * SLOT_SIZE + 1;
            let start_y = rect.y + slot_y * SLOT_SIZE + 1;
            if ctx.mouse[0] >= start_x
                && ctx.mouse[0] < start_x + INNER_SLOT_SIZE
                && ctx.mouse[1] >= start_y
                && ctx.mouse[1] < start_y + INNER_SLOT_SIZE
                && ctx.windows_allow()
                && ctx.draw.contains_point(ctx.mouse.map(|v| v as f32))
            {
                if let Some(host) = ctx.host {
                    self.hover_tooltip = self
                        .tooltip_at(ctx.mouse, |item| {
                            item.tooltip(host, host.gui_options().advanced_item_tooltips, false)
                        })
                        .map(|tip| (ctx.mouse, tip));
                }
                ctx.draw.fill(
                    [
                        start_x as f32,
                        start_y as f32,
                        INNER_SLOT_SIZE as f32,
                        INNER_SLOT_SIZE as f32,
                    ],
                    SLOT_HOVER_COLOR,
                );
            }
        }
    }

    fn render_tooltip(&mut self, ctx: &mut DrawCtx<'_>) {
        if self.state.visible
            && ctx.windows_allow()
            && let Some((mouse, tip)) = &self.hover_tooltip
            && *mouse == ctx.mouse
            && let Err(error) = ctx.draw.gui_tooltip(&tip.lines, mouse.map(|v| v as f32))
        {
            log::warn!("cannot draw the hovered item tooltip: {error:?}");
        }
        for child in self.state.children_mut() {
            if child.state().visible && child.hit_test_panel(ctx.mouse) {
                child.render_tooltip(ctx);
            }
        }
    }

    fn on_click(&mut self, _ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        let rect = self.rect();
        self.on_bar_click(click, rect);
    }

    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        // `GuiSlotScroll.isValidClickButton`: left, right or middle.
        matches!(click.button, 0..=2)
    }

    fn mouse_dragged(&mut self, ctx: &mut InputCtx<'_>, drag: &crate::element::DragEvent) -> bool {
        let handled = self.dispatch_drag_children(ctx, drag);
        let rect = self.rect();
        self.on_bar_drag(drag, rect);
        handled
    }

    fn mouse_scrolled(&mut self, _ctx: &mut InputCtx<'_>, scroll: &ScrollEvent) -> bool {
        let over = self.hit_test_panel([scroll.x, scroll.y]);
        over && self.adjust_scroll(scroll.scroll[1])
    }

    fn mouse_released(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) -> bool {
        let was_dragging = self.is_dragging();
        self.set_dragging(false);
        let mut handled = false;
        for i in (0..self.state().children().len()).rev() {
            let child = &mut self.state_mut().children_mut()[i];
            handled |= child.mouse_released(ctx, click);
        }
        // `GuiSlotScroll.onRelease`: the row under the pointer, unless quick crafting is active.
        let index = self.slot_at([click.x, click.y]);
        self.on_bar_release();
        (self.click)(index, click.button, click.has_shift_down(), ctx.host);
        handled || was_dragging
    }
}

impl Scrollable for SlotScroll {
    fn scroll_state(&self) -> &ScrollState {
        &self.scroll
    }

    fn scroll_state_mut(&mut self) -> &mut ScrollState {
        &mut self.scroll
    }

    fn max_elements(&self) -> i32 {
        slot_rows(self.slot_list().len(), self.x_slots)
    }

    fn focused_elements(&self) -> i32 {
        self.y_slots
    }

    fn persistence(&self) -> Option<&ScrollPersistence> {
        Some(&self.persistence)
    }
}

#[cfg(test)]
mod viewport_tests {
    use super::*;
    use crate::screen::{ElementScreen, ScreenFrame};
    use mod_api::testing::FakeHost;

    #[test]
    fn hovered_stack_keeps_its_custom_name_and_exact_stored_count() {
        use mod_api::{ComponentId, Compound, Identifier, Tag, prelude::ItemsHost};
        // GuiSlotScroll.java:168–181 queries the stack itself and appends a count from 10,000.
        let mut host = FakeHost::new();
        let id = Identifier::parse_namespaced("minecraft:stone").unwrap();
        host.registries.resolve_items([id.clone()]).unwrap();
        let mut stack = ItemStack::of(host.item_key(&id).unwrap());
        stack
            .set_components(Compound::from([(
                "minecraft:custom_name".into(),
                Tag::String("Keystone".into()),
            )]))
            .unwrap();
        let list = SlotScroll::new(
            10,
            20,
            1,
            1,
            move || vec![ScrollableSlot::new(stack.clone(), 12_345)],
            Box::new(|_, _, _, _| {}),
        );
        let tip = list
            .tooltip_at([11, 21], |resource| {
                let Tag::String(name) =
                    resource.component(&ComponentId::new("minecraft:custom_name").unwrap())?
                else {
                    return None;
                };
                Some(vec![TooltipElement::Text(
                    Text::literal(name.to_string_lossy()),
                    u32::MAX,
                )])
            })
            .expect("patched stack under the cursor");
        assert_eq!(tip.lines[0], Text::literal("Keystone"));
        let mod_api::text::TextContent::Translatable { key, arguments, .. } = &tip.lines[1].content
        else {
            panic!("stored count line")
        };
        assert_eq!(key, "qio.mekanism.stored_count");
        assert_eq!(arguments[0].content, Text::literal("12,345").content);
        assert!(
            list.tooltip_at([10, 21], |_| panic!("slot border"))
                .is_none()
        );
    }

    #[test]
    fn a_slot_protruding_from_a_list_only_paints_and_hovers_in_the_visible_part() {
        // GuiSlotScroll.java:68–82 highlights the 16-pixel interior. GuiUtils.java:51–53
        // restricts drawing to the viewport. Probe either side of its exclusive right edge.
        #[derive(Default)]
        struct Surface {
            clips: Vec<[f32; 4]>,
            grid: [bool; 2],
            highlight: [bool; 2],
        }

        fn covers([x, y, w, h]: [f32; 4], [px, py]: [f32; 2]) -> bool {
            px >= x && py >= y && px < x + w && py < y + h
        }

        impl Surface {
            fn pixels(&self, rect: [f32; 4]) -> [bool; 2] {
                [[19.0, 4.0], [20.0, 4.0]].map(|at| covers(rect, at) && self.contains_point(at))
            }
        }

        impl DrawContext for Surface {
            fn with_scissor(
                &mut self,
                rect: [f32; 4],
                draw: &mut dyn FnMut(&mut dyn DrawContext),
            ) -> Result<(), mod_api::GuiClipRefusal> {
                self.clips.push(rect);
                draw(self);
                self.clips.pop();
                Ok(())
            }

            fn contains_point(&self, at: [f32; 2]) -> bool {
                self.clips.iter().all(|rect| covers(*rect, at))
            }

            fn sprite_whole(&mut self, sprite: &str, rect: [f32; 4], _: Option<u32>) -> bool {
                if sprite == SLOT_DARK {
                    self.grid = self.pixels(rect);
                }
                true
            }

            fn fill(&mut self, rect: [f32; 4], color: u32) {
                if color == SLOT_HOVER_COLOR {
                    self.highlight = self.pixels(rect);
                }
            }
        }

        let mut outer = TextScrollList::new(0, 0, 20, 25);
        outer.adopt_child(Box::new(SlotScroll::new(
            10,
            2,
            1,
            1,
            Vec::new,
            Box::new(|_, _, _, _| {}),
        )));
        let frame = ScreenFrame::new(0, 0, 176, 166, 320, 240, 0);
        let mut screen = ElementScreen::new(frame);
        for (x, hovered) in [(20, false), (19, true)] {
            let mut surface = Surface::default();
            screen.render(&mut outer, &mut surface, [x, 4], 0.0);
            assert_eq!(surface.grid, [true, false]);
            assert_eq!(surface.highlight, [hovered, false]);
        }
    }

    #[test]
    fn a_child_protruding_one_pixel_past_its_scroll_pane_cannot_take_the_press() {
        // GuiSlotScroll.java:116–135 bounds its visible grid; a nested viewport intersects it.
        let frame = ScreenFrame::new(30, 40, 176, 166, 320, 240, 0);
        let mut screen = ElementScreen::new(frame);
        let mut outer = TextScrollList::new(0, 0, 20, 25);
        let inner = SlotScroll::new(10, 2, 1, 1, Vec::new, Box::new(|_, _, _, _| {}));
        let child_id = inner.id();
        outer.adopt_child(Box::new(inner));
        let mut host = FakeHost::new();
        assert!(!screen.mouse_clicked(&mut outer, &mut host, [50, 45], 0, 0, false));
        assert!(screen.mouse_clicked(&mut outer, &mut host, [49, 45], 0, 0, false));
        assert_eq!(outer.focused(), Some(child_id));
    }
}
