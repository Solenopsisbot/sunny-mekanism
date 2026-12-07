// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The filter list's rows: `FilterButton`, one row of a filter window, and `MovableFilterButton`,
//! the same row with the two arrows that move its filter up and down (`FilterButton.java`,
//! `MovableFilterButton.java`).
//!
//! A row shows the filter's slot art, a 16 by 16 display of the stacks it matches, a radio button
//! that enables it, a descriptor line, and an optional second, 0.7-scaled line (a sorter's colour,
//! an oredictionificator's result, the QIO dashboard's fuzzy mode). A movable row is tinted with
//! the filter family's colour.
//!
//! **The row's text and stacks come from the screen** ([`FilterRow`]): naming an item, a mod or a
//! tag needs a `Host`, and the element framework draws without one (packages E12 and E17 resolve
//! them). Everything else — the sprite, the tint, the geometry of the three controls, the
//! visibility rules and the scrolling lines — is this package's and is Mekanism's.

use super::MekanismButton;
use super::toggles::{FilterSelectButton, RADIO_SIZE, RadioButton};
use crate::element::{ClickEvent, DrawCtx, Element, ElementState, InputCtx};
use crate::geometry::{Rect, TextAlignment};
use crate::slot::color_with_alpha;
use crate::slot::{GuiSequencedSlotDisplay, GuiSlot, SlotType};
use crate::text;
use mekanism_api::lang::MekanismLang;
use mekanism_api::text::{EnumColor, LangEntry, TextArg};
use mekanism_content::{Filter, FilterKind};
use mekanism_inventory::warning::WarningType;
use mod_api::{ClientHost, ItemStack, Text};

/// The row's plain sprite (`FilterButton.BASE`).
pub const FILTER_BASE: &str = "mekanism:list/filter/base";
/// The row's hovered sprite (`FilterButton.HOVERED`).
pub const FILTER_HOVERED: &str = "mekanism:list/filter/hovered";
/// The row's default size (`FilterButton` and `MovableFilterButton`'s 156 by 29).
pub const ROW_SIZE: [i32; 2] = [156, 29];

/// Which of Mekanism's three filter interfaces a filter implements, which decides its tint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterFamily {
    /// `IItemStackFilter` (miner, sorter or QIO item stack).
    ItemStack,
    /// `ITagFilter`.
    Tag,
    /// `IModIDFilter`.
    ModId,
    /// An oredictionificator filter, which is none of the three.
    Other,
}

impl FilterFamily {
    /// The family `kind` belongs to (`FilterButton.renderForeground`'s and
    /// `MovableFilterButton.drawBackground`'s switch over the filter interfaces).
    pub const fn of(kind: &FilterKind) -> Self {
        match kind {
            FilterKind::MinerItemStack(_)
            | FilterKind::SorterItemStack(_)
            | FilterKind::QioItemStack(_) => Self::ItemStack,
            FilterKind::MinerTag(_) | FilterKind::SorterTag(_) | FilterKind::QioTag(_) => Self::Tag,
            FilterKind::MinerModId(_) | FilterKind::SorterModId(_) | FilterKind::QioModId(_) => {
                Self::ModId
            }
            FilterKind::OredictionificatorItem(_) => Self::Other,
        }
    }

    /// The tint behind a row of this family (`MovableFilterButton.drawBackground`).
    pub const fn tint(self) -> Option<EnumColor> {
        match self {
            Self::ItemStack => Some(EnumColor::Indigo),
            Self::Tag => Some(EnumColor::BrightGreen),
            Self::ModId => Some(EnumColor::Red),
            Self::Other => None,
        }
    }
}

/// One row of a filter window: what the screen knows about the filter at this position.
#[derive(Clone, Debug)]
pub struct FilterRow {
    /// The filter this row stands for, which decides when the stack display is rebuilt (Java
    /// compares the filter objects, `filter != prevFilter`).
    pub id: u64,
    /// Whether the filter takes part in matching (`isEnabled`).
    pub enabled: bool,
    /// Which filter interface it implements, which tints a movable row.
    pub family: FilterFamily,
    /// Whether the filter names anything to match (`hasFilter`), which the oredictionificator's
    /// row warning tests together with [`Self::enabled`].
    pub has_filter: bool,
    /// The line the row scrolls beside the slot (`getHoverName`, the tag name, the mod id or the
    /// oredictionificator's text).
    pub descriptor: Option<Text>,
    /// The second, 0.7-scaled line.
    pub secondary: Option<Text>,
    /// The stacks the row's display cycles (`asSlotDisplay(...).resolveForStacks`).
    pub stacks: Vec<ItemStack>,
}

impl FilterRow {
    /// A row for `kind`, with no text or stacks yet: the enabled flag and the family are the
    /// filter's own.
    pub fn of(id: u64, kind: &FilterKind) -> Self {
        Self {
            id,
            enabled: kind.is_enabled(),
            family: FilterFamily::of(kind),
            has_filter: kind.has_filter(),
            descriptor: None,
            secondary: None,
            stacks: Vec::new(),
        }
    }
}

/// A row's data, read each frame; `None` for a position the filter list no longer covers
/// (`FilterButton.getFilter`).
pub type FilterRowSource = super::SharedSource<Option<FilterRow>>;
/// The first visible filter's index, shared between a row and its arrows (`filterIndex`).
pub type IndexSource = super::SharedSource<usize>;

/// What a row's press does, told the filter's id and its index in the whole list
/// (`onPress.accept(filter, actualIndex)`).
pub type FilterRowPress = Box<dyn FnMut(&mut dyn ClientHost, Option<u64>, usize) -> bool + Send>;

/// `FilterButton`: one row of a filter window (`FilterButton.java`).
pub struct FilterButton {
    button: MekanismButton,
    slot: GuiSlot,
    display: GuiSequencedSlotDisplay,
    row: FilterRowSource,
    /// This row's offset in the visible list, added to the first visible index
    /// (`FilterButton.index`).
    index: usize,
    /// The first visible filter's index, which a scrolled list moves (`filterIndex`).
    first_index: IndexSource,
    /// How far the enable radio sits from the row's right edge minus its own size
    /// (`getToggleXShift`: 4, or 17 for a movable row).
    toggle_x_shift: i32,
    /// The filter the stack display was last built for (`prevFilter`).
    shown_id: Option<u64>,
}

impl FilterButton {
    /// A row at `rect` (`new FilterButton(gui, x, y, width, height, index, filterIndex,
    /// filterManager, onPress, toggleButtonPress)`).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        rect: Rect,
        index: usize,
        first_index: IndexSource,
        row: FilterRowSource,
        on_press: FilterRowPress,
        on_toggle: impl FnMut(&mut dyn ClientHost, usize) -> bool + Send + 'static,
    ) -> Self {
        let toggle_x_shift = 4;
        let stacks: Box<dyn Fn() -> Vec<ItemStack> + Send> = {
            let row = row.clone();
            Box::new(move || row().map(|row| row.stacks).unwrap_or_default())
        };
        let slot = GuiSlot::new(SlotType::Normal, rect.x + 2, rect.y + 2);
        let display = GuiSequencedSlotDisplay::new(rect.x + 3, rect.y + 3, stacks);
        let mut button = {
            let mut pressed = on_press;
            let first_index_for_press = first_index.clone();
            let row_for_press = row.clone();
            MekanismButton::bare(rect, move |host, _click| {
                let actual = first_index_for_press() + index;
                let row = row_for_press();
                pressed(host, row.map(|row| row.id), actual)
            })
        };
        // The enable radio, centred on the row's height at `width - RADIO_SIZE - shift`
        // (`FilterButton`'s constructor).
        let toggled_row = row.clone();
        let mut on_toggle = on_toggle;
        let first_index_for_toggle = first_index.clone();
        let toggle = RadioButton::new(
            rect.x + rect.width - RADIO_SIZE - toggle_x_shift,
            rect.y + (rect.height / 2) - (RADIO_SIZE / 2),
            move || toggled_row().is_some_and(|row| row.enabled),
            move |host, _click: &ClickEvent| on_toggle(host, first_index_for_toggle() + index),
            MekanismLang::FilterState.translate_colored_args(
                EnumColor::BrightGreen,
                &[TextArg::from(MekanismLang::ModuleEnabledLower)],
            ),
            MekanismLang::FilterState.translate_colored_args(
                EnumColor::Red,
                &[TextArg::from(MekanismLang::ModuleDisabledLower)],
            ),
        );
        button.adopt_child(Box::new(toggle));
        Self {
            button,
            slot,
            display,
            row,
            index,
            first_index,
            toggle_x_shift,
            shown_id: None,
        }
    }

    /// Registers a warning the row's slot shows while `has_warning` says so, given the row the
    /// position currently stands for (`FilterButton.warning`): Java proxies the condition onto the
    /// slot, which is where the warning art lives.
    pub fn warning(
        mut self,
        warning_type: WarningType,
        has_warning: impl Fn(Option<&FilterRow>) -> bool + Send + Sync + 'static,
    ) -> Self {
        let row = self.row.clone();
        self.slot.add_warning(
            warning_type,
            std::sync::Arc::new(move || has_warning(row().as_ref())),
        );
        self
    }

    /// The row's offset in the visible list (`index`).
    pub const fn index(&self) -> usize {
        self.index
    }

    /// The position in the whole filter list this row stands for (`getActualIndex`).
    pub fn actual_index(&self) -> usize {
        (self.first_index)() + self.index
    }

    /// The row's data this frame (`getFilter`).
    pub fn row(&self) -> Option<FilterRow> {
        (self.row)()
    }

    /// The slot art this row shows (`slot`), for a warning a screen registers on it.
    pub const fn slot(&self) -> &GuiSlot {
        &self.slot
    }

    /// The stack display this row cycles (`slotDisplay`).
    pub const fn display(&self) -> &GuiSequencedSlotDisplay {
        &self.display
    }

    /// How far the enable radio sits from the row's right edge (`getToggleXShift`).
    pub const fn toggle_x_shift(&self) -> i32 {
        self.toggle_x_shift
    }

    /// The button this row is drawn with.
    pub const fn base(&self) -> &MekanismButton {
        &self.button
    }

    /// Shows the row and its children only while its filter exists (`setVisibility`,
    /// `updateBeforeExtract`).
    fn refresh_visibility(&mut self) {
        let present = self.row().is_some();
        self.button.state_mut().visible = present;
        self.slot.state_mut().visible = present;
        self.display.state_mut().visible = present;
        for child in self.button.state_mut().children_mut() {
            child.state_mut().visible = present;
        }
    }

    /// The width the descriptor scrolls in, up to the enable radio
    /// (`toggleButton.getRelativeX() - relativeX - 20`).
    fn descriptor_width(&self) -> i32 {
        let rect = self.button.rect();
        let toggle_x = rect.x + rect.width - RADIO_SIZE - self.toggle_x_shift;
        toggle_x - rect.x - 20
    }

    /// Rebuilds the stack display when the row's filter changed (`renderForeground`'s
    /// `filter != prevFilter`).
    fn refresh_display(&mut self, row: Option<&FilterRow>) {
        let id = row.map(|row| row.id);
        if id != self.shown_id {
            self.display.update_stack_list();
            self.shown_id = id;
        }
    }
}

impl Element for FilterButton {
    fn state(&self) -> &ElementState {
        Element::state(&self.button)
    }

    fn state_mut(&mut self) -> &mut ElementState {
        Element::state_mut(&mut self.button)
    }

    fn element_type(&self) -> &'static str {
        "filter_button"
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

    /// Ticks the enable radio, the slot art and the stack display, following whether the filter
    /// still exists (`updateBeforeExtract`).
    fn tick(&mut self) {
        self.button.refresh_active();
        self.refresh_visibility();
        let count = self.button.state().children().len();
        for index in 0..count {
            self.button.state_mut().children_mut()[index].tick();
        }
        self.slot.tick();
        self.display.tick();
    }

    /// The row's own sprite, in its hovered colour when the pointer is on it
    /// (`FilterButton.drawBackground`; the button art is `NONE`, so nothing else is drawn).
    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        let hovered = ctx.windows_allow() && self.hit_test_panel(ctx.mouse);
        let sprite = if hovered { FILTER_HOVERED } else { FILTER_BASE };
        ctx.draw
            .sprite_whole(sprite, self.button.button_rect().to_f32(), None);
    }

    /// The slot, the stack display and the two text lines (`renderForeground`).
    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        let row = self.row();
        self.refresh_display(row.as_ref());
        Element::render_widget(&mut self.slot, ctx);
        Element::draw_background(&mut self.display, ctx);
        let Some(row) = row else {
            return;
        };
        let rect = self.button.rect();
        let width = self.descriptor_width();
        let ms = ctx.frame.time_opened_ms;
        if let Some(descriptor) = &row.descriptor {
            text::draw_scrolling_string(
                ctx.draw,
                descriptor,
                rect.x + 19,
                rect.y + 3,
                TextAlignment::Left,
                text::TEXT_TITLE,
                width,
                3,
                false,
                ms,
            );
        }
        if let Some(secondary) = &row.secondary {
            text::draw_scaled_scrolling_string(
                ctx.draw,
                secondary,
                rect.x + 19,
                rect.y + 12,
                TextAlignment::Left,
                text::TEXT_TITLE,
                width,
                text::LINE_HEIGHT,
                3,
                false,
                0.7,
                ms,
            );
        }
    }

    /// The row's own tooltip (empty) and the slot's (`renderToolTip`).
    fn update_tooltip(&mut self, mouse: [i32; 2]) {
        self.button.refresh_tooltip();
        self.slot.update_tooltip(mouse);
    }
}

/// `MovableFilterButton`: a filter row with the two arrows that move its filter, to the top and
/// to the bottom when Shift is held (`MovableFilterButton.java`).
pub struct MovableFilterButton {
    row: FilterButton,
    up: FilterSelectButton,
    down: FilterSelectButton,
    count: IndexSource,
}

impl MovableFilterButton {
    /// A movable row at `rect` (`new MovableFilterButton(gui, x, y, width, height, index,
    /// filterIndex, filterManager, upButtonPress, downButtonPress, onPress,
    /// toggleButtonPress)`).
    ///
    /// The two move presses are told the filter's index and whether Shift was held, which turns
    /// the move into "to the top" or "to the bottom".
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        rect: Rect,
        index: usize,
        first_index: IndexSource,
        row: FilterRowSource,
        count: IndexSource,
        on_press: FilterRowPress,
        on_toggle: impl FnMut(&mut dyn ClientHost, usize) -> bool + Send + 'static,
        mut on_up: impl FnMut(&mut dyn ClientHost, usize, bool) -> bool + Send + 'static,
        mut on_down: impl FnMut(&mut dyn ClientHost, usize, bool) -> bool + Send + 'static,
    ) -> Self {
        let mut row_button =
            FilterButton::new(rect, index, first_index.clone(), row, on_press, on_toggle);
        // `getToggleXShift()` is 17 for a movable row, so the radio clears both arrows.
        row_button.toggle_x_shift = 17;
        let arrow_x = rect.x + rect.width - 14;
        let half_height = rect.height / 2;
        let first_for_up = first_index.clone();
        let up = FilterSelectButton::new(
            arrow_x,
            rect.y + half_height - 8,
            false,
            move |host, click| on_up(host, first_for_up() + index, click.has_shift_down()),
        )
        .with_tooltip(&[MekanismLang::MoveUp, MekanismLang::MoveToTop]);
        let down = FilterSelectButton::new(
            arrow_x,
            rect.y + half_height + 1,
            true,
            move |host, click| on_down(host, first_index() + index, click.has_shift_down()),
        )
        .with_tooltip(&[MekanismLang::MoveDown, MekanismLang::MoveToBottom]);
        Self {
            row: row_button,
            up,
            down,
            count,
        }
    }

    /// The row this one extends.
    pub const fn row(&self) -> &FilterButton {
        &self.row
    }

    /// Moves each arrow's visibility with the filter's place in the list
    /// (`updateButtonVisibility`).
    fn refresh_arrows(&mut self) {
        let present = self.row.row().is_some();
        let index = self.row.actual_index();
        let count = (self.count)();
        self.up.state_mut().visible = present && index > 0;
        self.down.state_mut().visible = present && index + 1 < count;
    }
}

impl Element for MovableFilterButton {
    fn state(&self) -> &ElementState {
        Element::state(&self.row)
    }

    fn state_mut(&mut self) -> &mut ElementState {
        Element::state_mut(&mut self.row)
    }

    fn element_type(&self) -> &'static str {
        "movable_filter_button"
    }

    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        Element::is_valid_click_button(&self.row, click)
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        Element::on_click(&mut self.row, ctx, click);
    }

    fn key_pressed(
        &mut self,
        ctx: &mut InputCtx<'_>,
        key: &str,
        repeat: bool,
        modifiers: u32,
    ) -> bool {
        Element::key_pressed(&mut self.row, ctx, key, repeat, modifiers)
    }

    fn tick(&mut self) {
        Element::tick(&mut self.row);
        self.refresh_arrows();
        self.up.tick();
        self.down.tick();
    }

    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        Element::render_widget(&mut self.row, ctx);
    }

    /// The family colour behind the row, then the row itself and its arrows
    /// (`MovableFilterButton.drawBackground`).
    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        let row = self.row.row();
        let rect = self.row.base().button_rect().to_f32();
        if let Some(color) = row.as_ref().and_then(|row| row.family.tint()) {
            ctx.draw.fill(rect, tint_fill(color));
        }
        Element::render_foreground(&mut self.row, ctx);
        self.up.render_widget(ctx);
        self.down.render_widget(ctx);
    }

    fn update_tooltip(&mut self, mouse: [i32; 2]) {
        Element::update_tooltip(&mut self.row, mouse);
        self.up.update_tooltip(mouse);
        self.down.update_tooltip(mouse);
    }
}

/// A row's tint fill colour, `MekanismRenderer.getColorARGB(color, 0.3F)`.
pub fn tint_fill(color: EnumColor) -> u32 {
    color_with_alpha(color, 0.3)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_api::text::HasTranslationKey;
    use mekanism_content::{MinerModIdFilter, SorterItemStackFilter, SorterTagFilter};

    #[test]
    fn a_rows_tint_follows_its_filter_family() {
        // `MovableFilterButton.drawBackground`'s switch: item stack indigo, tag bright green,
        // mod id red, an oredictionificator filter none.
        let item = FilterKind::SorterItemStack(SorterItemStackFilter::new());
        let tag = FilterKind::SorterTag(SorterTagFilter::new());
        let module = FilterKind::MinerModId(MinerModIdFilter::new());
        let ore = FilterKind::OredictionificatorItem(
            mekanism_content::OredictionificatorItemFilter::new(),
        );
        assert_eq!(FilterFamily::of(&item).tint(), Some(EnumColor::Indigo));
        assert_eq!(FilterFamily::of(&tag).tint(), Some(EnumColor::BrightGreen));
        assert_eq!(FilterFamily::of(&module).tint(), Some(EnumColor::Red));
        assert_eq!(FilterFamily::of(&ore).tint(), None);
        assert_eq!(ROW_SIZE, [156, 29]);
        // `EnumColor.INDIGO` is 0x559EFF (`EnumColor.java:37`); at 0.3 alpha that is 0x4C559EFF.
        assert_eq!(tint_fill(EnumColor::Indigo), 0x4C55_9EFF);
        assert_eq!(
            MekanismLang::MoveUp.translation_key(),
            "gui.mekanism.move_up"
        );
        assert_eq!(
            MekanismLang::MoveToTop.translation_key(),
            "gui.mekanism.move_up.shift"
        );
        assert_eq!(
            MekanismLang::MoveToBottom.translation_key(),
            "gui.mekanism.move_down.shift"
        );
    }

    #[test]
    fn a_row_is_off_the_list_until_its_filter_exists() {
        let present = false;
        let button = FilterButton::new(
            Rect::new(0, 0, ROW_SIZE[0], ROW_SIZE[1]),
            2,
            crate::element::shared(|| 5),
            crate::element::shared(move || {
                present.then(|| FilterRow {
                    id: 7,
                    enabled: true,
                    family: FilterFamily::Other,
                    has_filter: true,
                    descriptor: None,
                    secondary: None,
                    stacks: Vec::new(),
                })
            }),
            Box::new(|_host: &mut dyn ClientHost, _id: Option<u64>, _index: usize| true),
            |_host: &mut dyn ClientHost, _index: usize| true,
        );
        assert_eq!(button.actual_index(), 7, "index plus the first visible one");
        assert_eq!(button.toggle_x_shift(), 4);
        // The enable radio is `RADIO_SIZE` wide, 4 pixels in from the right edge and centred.
        assert_eq!(button.descriptor_width(), 156 - 8 - 4 - 20);
        assert!(button.row().is_none());
    }
}
