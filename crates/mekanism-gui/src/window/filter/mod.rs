// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Mekanism's filter windows (`client/gui/element/window/filter`): the create-filter chooser,
//! the filter editor frame and the ten concrete editors' layouts.
//!
//! A `GuiFilter` is a `GuiWindow` subclass with a 116-wide inner screen in the middle, a slot on
//! the left, a cancel/delete and a save button under the screen, and per-kind extras (the miner's
//! replacement slot and exclamation toggle, the QIO fuzzy toggle, the sorter's colour, default,
//! range and size-mode controls). The port keeps the window as a [`WindowSpec`] like D1's
//! sub-windows, the layout in [`FilterKind::geometry`], the extras in [`FilterExtras`] (widgets at
//! Java's coordinates, which [`children::build`] appends in Java's order, and the lines their
//! controls draw in the body), the status line and its five-second reset in [`FilterWindow`], and
//! the editors' text validation as free functions with Mekanism's messages.
//!
//! The widgets are [`children`]'s — package D3's `GuiTextField`, `TranslationButton`,
//! `MekanismImageButton`, `GuiSlot` and `GuiSequencedSlotDisplay` — and a caller fills the
//! [`FilterChildren`] they read.
//!
//! **A filter window edits a machine's manager.** [`FilterTarget`] pairs the machine's position
//! with the `FilterManager` class it holds, and [`FilterTarget::save`] and
//! [`FilterTarget::delete`] write the manager (`tryAddFilter`, `tryEditFilter`,
//! `removeFilter`) and send C5's `PacketNewFilter`/`PacketEditFilter` through the tokens
//! `mekanism_network`'s registration filled. Both filter values resolve against the current
//! item registry before the manager changes.
//!
//! The window type is `SelectedWindowData.UNSPECIFIED` for every filter, so all ten share one
//! saved position, as Java's `new SelectedWindowData(WindowType.UNSPECIFIED, 0)` does.

pub mod children;
pub mod miner;
pub mod qio;

pub use children::{
    ExtraPress, FilterChildren, FilterExtras, FilterLine, FuzzyExtras, MinerExtras, RangeSetter,
    SorterExtras, has_filter_select, text_field_rect, validator,
};

use crate::element::{ClickEvent, Element, ElementState, InputCtx};
use crate::geometry::Rect;
use crate::widgets::{ElementHolder, InnerScreen};
use crate::window::{WindowBody, WindowInfo, WindowRequest, WindowSpec};
use mekanism_content::filter::{FilterKind as ContentFilter, FilterManager, FilterType};
use mekanism_menus::selected_window::WindowType;
use mekanism_network::filter::filter_value;
use mod_api::{BlockPos, ClientHost, DrawContext, Text};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

/// The inner screen's width in every filter window (`GuiFilter.getScreenWidth`).
pub const FILTER_SCREEN_WIDTH: i32 = 116;
/// The inner screen's height unless a kind overrides it (`GuiFilter.getScreenHeight`).
pub const FILTER_SCREEN_HEIGHT: i32 = 42;
/// The slot's offset down the window (`GuiFilter.getSlotOffset`).
pub const FILTER_SLOT_OFFSET: i32 = 18;
/// The width of the create-filter chooser (`GuiFilterSelect`'s window).
pub const FILTER_SELECT_WIDTH: i32 = 152;
/// The height of one chooser entry (`FILTER_HEIGHT`).
pub const FILTER_ENTRY_HEIGHT: i32 = 20;
/// How many ticks a failed save's message stays up: five seconds
/// (`filterSaveFailed`, `5 * TICKS_PER_SECOND`).
pub const FILTER_STATUS_TICKS: i32 = 5 * 20;
/// Vanilla's absolute stack size (`Item.ABSOLUTE_MAX_STACK_SIZE`), the sorter filter's ceiling.
pub const ABSOLUTE_MAX_STACK_SIZE: i32 = 64;

/// The ten filter editors (`GuiFilter`'s subclasses in `miner`, `qio`, `transporter` and the
/// root), each with the numbers its constructor passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterKind {
    /// `GuiMinerItemStackFilter`: 173 by 90 at y 30.
    MinerItemStack,
    /// `GuiMinerTagFilter`.
    MinerTag,
    /// `GuiMinerModIDFilter`.
    MinerModId,
    /// `GuiQIOItemStackFilter`: 185 by 90 at y 15, buttons inset from the left.
    QioItemStack,
    /// `GuiQIOTagFilter`: 152 by 90 at y 15.
    QioTag,
    /// `GuiQIOModIDFilter`.
    QioModId,
    /// `GuiSorterItemStackFilter`: 200 by 90 at y 30, buttons 24 in.
    SorterItemStack,
    /// `GuiSorterTagFilter`.
    SorterTag,
    /// `GuiSorterModIDFilter`.
    SorterModId,
    /// `GuiOredictionificatorFilter`: 162 by 100 at y 15, a 52-pixel screen.
    Oredictionificator,
}

/// Where a filter window's parts sit for a panel of a given width
/// (`GuiFilter` and its subclasses).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilterGeometry {
    /// The window itself.
    pub window: Rect,
    /// The inner screen (`relativeX + 29, relativeY + 18`, 116 wide).
    pub screen: Rect,
    /// The left slot (`relativeX + 7, relativeY + 18`, 18 square).
    pub slot: Rect,
    /// The cancel or delete button, 60 by 20 under the screen.
    pub left_button: Rect,
    /// The save button, 60 by 20 beside it.
    pub right_button: Rect,
}

impl FilterKind {
    /// The window's size, as the subclass passes it to `GuiFilter`'s constructor.
    pub const fn window_size(self) -> (i32, i32) {
        match self {
            Self::MinerItemStack | Self::MinerTag | Self::MinerModId => (173, 90),
            Self::QioItemStack => (185, 90),
            Self::QioTag | Self::QioModId => (152, 90),
            Self::SorterItemStack | Self::SorterTag | Self::SorterModId => (200, 90),
            Self::Oredictionificator => (162, 100),
        }
    }

    /// The y the window opens at: 30 for the miner and sorter, 15 for QIO and the
    /// oredictionificator.
    pub const fn origin_y(self) -> i32 {
        match self {
            Self::MinerItemStack | Self::MinerTag | Self::MinerModId => 30,
            Self::QioItemStack | Self::QioTag | Self::QioModId => 15,
            Self::SorterItemStack | Self::SorterTag | Self::SorterModId => 30,
            Self::Oredictionificator => 15,
        }
    }

    /// The inner screen's height: 52 for the oredictionificator, 42 otherwise
    /// (`getScreenHeight`).
    pub const fn screen_height(self) -> i32 {
        match self {
            Self::Oredictionificator => 52,
            _ => FILTER_SCREEN_HEIGHT,
        }
    }

    /// The filter name the title carries: `MekanismLang.ITEM_FILTER` and friends.
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::MinerItemStack | Self::QioItemStack | Self::SorterItemStack => {
                "filter.mekanism.item"
            }
            Self::MinerTag | Self::QioTag | Self::SorterTag => "filter.mekanism.tag",
            Self::MinerModId | Self::QioModId | Self::SorterModId => "filter.mekanism.modid",
            Self::Oredictionificator => "filter.mekanism.oredictionificator",
        }
    }

    /// The filter type this editor creates and edits (`GuiFilter.getFilterType`).
    pub const fn filter_type(self) -> FilterType {
        match self {
            Self::MinerItemStack => FilterType::MinerItemStack,
            Self::MinerTag => FilterType::MinerTag,
            Self::MinerModId => FilterType::MinerModId,
            Self::QioItemStack => FilterType::QioItemStack,
            Self::QioTag => FilterType::QioTag,
            Self::QioModId => FilterType::QioModId,
            Self::SorterItemStack => FilterType::SorterItemStack,
            Self::SorterTag => FilterType::SorterTag,
            Self::SorterModId => FilterType::SorterModId,
            Self::Oredictionificator => FilterType::OredictionificatorItem,
        }
    }

    /// Whether this is one of the logistical sorter's filters, which add the colour button, the
    /// min/max size fields and the size-mode toggle (`GuiSorterFilterHelper`).
    pub const fn is_sorter(self) -> bool {
        matches!(
            self,
            Self::SorterItemStack | Self::SorterTag | Self::SorterModId
        )
    }

    /// Whether the filter edits a text value, and so has a text field under its screen
    /// (`GuiTextFilter.init`).
    pub const fn has_text_field(self) -> bool {
        !matches!(
            self,
            Self::MinerItemStack | Self::QioItemStack | Self::SorterItemStack
        )
    }

    /// The left button's x (`getLeftButtonX`): the sorter puts its pair 24 in, the QIO item
    /// filter 29 in, and the rest centre the 122-pixel pair.
    pub const fn left_button_x(self, window_x: i32) -> i32 {
        match self {
            Self::SorterItemStack | Self::SorterTag | Self::SorterModId => window_x + 24,
            Self::QioItemStack => window_x + 29,
            _ => window_x + self.window_size().0 / 2 - 61,
        }
    }

    /// The layout of this editor in a panel `image_width` wide
    /// (`(gui.getImageWidth() - width) / 2` and `GuiFilter.init`).
    pub fn geometry(self, image_width: i32) -> FilterGeometry {
        let (width, height) = self.window_size();
        let x = (image_width - width) / 2;
        let y = self.origin_y();
        let window = Rect::new(x, y, width, height);
        let screen = Rect::new(
            x + 29,
            y + FILTER_SLOT_OFFSET,
            FILTER_SCREEN_WIDTH,
            self.screen_height(),
        );
        let slot = Rect::new(x + 7, y + FILTER_SLOT_OFFSET, 18, 18);
        let left_button = Rect::new(self.left_button_x(x), screen.bottom() + 2, 60, 20);
        let right_button = Rect::new(left_button.x + 62, left_button.y, 60, 20);
        let _ = height;
        FilterGeometry {
            window,
            screen,
            slot,
            left_button,
            right_button,
        }
    }
}

/// The chooser entry a filter kind is created from (`GuiFilterSelect`'s three buttons).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilterSelectEntry {
    /// The button's label (`BUTTON_ITEMSTACK_FILTER` and friends).
    pub label_key: &'static str,
    /// The editor it opens.
    pub kind: FilterKind,
}

/// The three entries a miner or sorter chooser offers: item stack, tag, mod id
/// (`GuiMinerFilerSelect`, `GuiSorterFilerSelect`).
pub const MINER_FILTER_ENTRIES: [FilterSelectEntry; 3] = [
    FilterSelectEntry {
        label_key: "button.mekanism.itemstack_filter",
        kind: FilterKind::MinerItemStack,
    },
    FilterSelectEntry {
        label_key: "button.mekanism.tag_filter",
        kind: FilterKind::MinerTag,
    },
    FilterSelectEntry {
        label_key: "button.mekanism.modid_filter",
        kind: FilterKind::MinerModId,
    },
];
/// The sorter's chooser entries, at the same three positions.
pub const SORTER_FILTER_ENTRIES: [FilterSelectEntry; 3] = [
    FilterSelectEntry {
        label_key: "button.mekanism.itemstack_filter",
        kind: FilterKind::SorterItemStack,
    },
    FilterSelectEntry {
        label_key: "button.mekanism.tag_filter",
        kind: FilterKind::SorterTag,
    },
    FilterSelectEntry {
        label_key: "button.mekanism.modid_filter",
        kind: FilterKind::SorterModId,
    },
];
/// The QIO filter handler's chooser entries.
pub const QIO_FILTER_ENTRIES: [FilterSelectEntry; 3] = [
    FilterSelectEntry {
        label_key: "button.mekanism.itemstack_filter",
        kind: FilterKind::QioItemStack,
    },
    FilterSelectEntry {
        label_key: "button.mekanism.tag_filter",
        kind: FilterKind::QioTag,
    },
    FilterSelectEntry {
        label_key: "button.mekanism.modid_filter",
        kind: FilterKind::QioModId,
    },
];

/// The chooser's height for `entries` entries: `30 + filterCount * 20`
/// (`GuiFilterSelect`'s constructor).
pub const fn filter_select_height(entries: usize) -> i32 {
    30 + entries as i32 * FILTER_ENTRY_HEIGHT
}

/// The chooser's height and rectangle in a panel `image_width` wide: 152 wide at y 20
/// (`GuiFilterSelect`'s constructor).
pub fn filter_select_rect(image_width: i32, entries: usize) -> Rect {
    Rect::new(
        (image_width - FILTER_SELECT_WIDTH) / 2,
        20,
        FILTER_SELECT_WIDTH,
        filter_select_height(entries),
    )
}

/// The holder behind the chooser's buttons: at `(relativeX + 11, relativeY + 18)`, 130 wide and
/// `2 + filterCount * 20` high (`GuiFilterSelect`'s constructor).
pub fn filter_select_holder(window: Rect, entries: usize) -> Rect {
    Rect::new(
        window.x + 11,
        window.y + 18,
        130,
        2 + entries as i32 * FILTER_ENTRY_HEIGHT,
    )
}

/// A chooser entry button's rectangle: `(relativeX + 12, relativeY + 19 + 20 * index)`,
/// 128 by 20 (`addFilterButton`).
pub fn filter_select_button(window: Rect, index: usize) -> Rect {
    Rect::new(
        window.x + 12,
        window.y + 19 + index as i32 * FILTER_ENTRY_HEIGHT,
        128,
        FILTER_ENTRY_HEIGHT,
    )
}

/// What a chooser entry's button does: creates the filter its kind names (`GuiFilterCreator`).
pub type CreateAction = Box<dyn FnMut(&mut dyn ClientHost, ContentFilter) -> bool + Send>;

/// The machine a filter window edits: its position, for the payloads, and the manager its filters
/// live in (`TileEntityMekanism`'s filter holder and `FilterManager`).
///
/// The manager is shared because the screen keeps it while the window is open and the window's
/// buttons write it; a single lock covers both, and no method here calls another while holding it.
#[derive(Clone, Debug)]
pub struct FilterTarget {
    /// The machine's position (`PacketNewFilter.pos`).
    pub pos: BlockPos,
    /// The machine's filters, in the class this manager holds.
    pub manager: Arc<Mutex<FilterManager>>,
}

impl FilterTarget {
    /// A target over `manager` for the machine at `pos`.
    pub fn new(pos: BlockPos, manager: Arc<Mutex<FilterManager>>) -> Self {
        Self { pos, manager }
    }

    /// How many filters the manager holds (`FilterManager.count`), for the window's title and the
    /// screens that list them.
    pub fn count(&self) -> usize {
        self.manager
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .count()
    }

    /// Saves `filter` (`validateAndSave`): a new filter is added and sent as `PacketNewFilter`, an
    /// edit replaces `current` and sends `PacketEditFilter`.
    ///
    /// GuiFilter.java:210–215 sends the edited filter and, for an edit, its original.
    pub fn save(
        &self,
        host: &mut dyn ClientHost,
        current: Option<&ContentFilter>,
        filter: ContentFilter,
    ) -> Result<bool, String> {
        let wire = filter_value(host, &filter)?;
        let original = current.map(|value| filter_value(host, value)).transpose()?;
        if let Ok(mut manager) = self.manager.lock() {
            match current {
                Some(current) => manager.try_edit_filter(current, Some(filter)),
                None => manager.try_add_filter(filter, true),
            }
        }
        match original {
            Some(current) => {
                let Some(channel) = mekanism_network::to_server::filter::edit_filter_channel()
                else {
                    log::debug!("edit_filter payload is not registered; the edit is local");
                    return Ok(false);
                };
                let payload = mekanism_network::to_server::filter::EditFilter {
                    pos: self.pos,
                    filter: current,
                    edited: Some(wire),
                };
                channel
                    .send(host, &payload)
                    .map_err(|error| format!("filter packet at {:?}: {error:?}", self.pos))?;
            }
            None => {
                let Some(channel) = mekanism_network::to_server::filter::new_filter_channel()
                else {
                    log::debug!("new_filter payload is not registered; the filter is local");
                    return Ok(false);
                };
                let payload = mekanism_network::to_server::filter::NewFilter {
                    pos: self.pos,
                    filter: wire,
                };
                channel
                    .send(host, &payload)
                    .map_err(|error| format!("filter packet at {:?}: {error:?}", self.pos))?;
            }
        }
        Ok(true)
    }

    /// Deletes `filter`: the manager drops it and `PacketEditFilter` carries the delete form
    /// (`PacketEditFilter.delete`).
    pub fn delete(
        &self,
        host: &mut dyn ClientHost,
        filter: &ContentFilter,
    ) -> Result<bool, String> {
        let wire = filter_value(host, filter)?;
        if let Ok(mut manager) = self.manager.lock() {
            manager.remove_filter(filter);
        }
        let Some(channel) = mekanism_network::to_server::filter::edit_filter_channel() else {
            log::debug!("edit_filter payload is not registered; the delete is local");
            return Ok(false);
        };
        let payload = mekanism_network::to_server::filter::EditFilter::delete(self.pos, wire);
        channel
            .send(host, &payload)
            .map_err(|error| format!("delete filter at {:?}: {error:?}", self.pos))?;
        Ok(true)
    }
}

/// The status a failed filter save shows (`MekanismLang.STATUS`).
pub fn status_ok() -> Text {
    Text::translate("status.mekanism.ok", Vec::new())
}

/// The error a filter's text validation reports, each with Mekanism's message key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterSaveError {
    /// `TAG_FILTER_NO_TAG`: an empty tag.
    NoTag,
    /// `TAG_FILTER_SAME_TAG`: the tag the filter already has.
    SameTag,
    /// `TEXT_FILTER_NO_MATCHES`: nothing in the world matches.
    NoMatches,
    /// `ITEM_FILTER_NO_ITEM`: no item selected.
    NoItem,
    /// `MODID_FILTER_NO_ID`: an empty mod id.
    NoModId,
    /// `MODID_FILTER_SAME_ID`: the mod id the filter already has.
    SameModId,
    /// `OREDICTIONIFICATOR_FILTER_INVALID_NAMESPACE`: the namespace has a `/`.
    InvalidNamespace,
    /// `OREDICTIONIFICATOR_FILTER_INVALID_PATH`: the path has another `:`.
    InvalidPath,
    /// `OREDICTIONIFICATOR_FILTER_UNSUPPORTED_TAG`: not a tag the oredictionificator handles.
    UnsupportedTag,
    /// `SORTER_FILTER_SIZE_MISSING`: the min or max field is empty.
    SizeMissing,
    /// `SORTER_FILTER_MAX_LESS_THAN_MIN`: the range is inverted.
    MaxLessThanMin,
    /// `SORTER_FILTER_OVER_SIZED`: past vanilla's stack size.
    OverSized,
}

impl FilterSaveError {
    /// The message's lang key (`filterSaveFailed(reason)`).
    pub const fn lang_key(self) -> &'static str {
        match self {
            Self::NoTag => "filter.mekanism.tag.no_key",
            Self::SameTag => "filter.mekanism.tag.same_key",
            Self::NoMatches => "filter.mekanism.no_matches",
            Self::NoItem => "filter.mekanism.item.no_item",
            Self::NoModId => "filter.mekanism.modid.no_id",
            Self::SameModId => "filter.mekanism.modid.same_id",
            Self::InvalidNamespace => "filter.mekanism.oredictionificator.invalid_namespace",
            Self::InvalidPath => "filter.mekanism.oredictionificator.invalid_path",
            Self::UnsupportedTag => "filter.mekanism.oredictionificator.unsupported_tag",
            Self::SizeMissing => "filter.mekanism.sorter.size_missing",
            Self::MaxLessThanMin => "filter.mekanism.sorter.max_less_than_min",
            Self::OverSized => "filter.mekanism.sorter.over_sized",
        }
    }
}

/// `validateAndSaveSorterFilter`: both fields filled in, the maximum at least the minimum and at
/// most vanilla's absolute stack size (`GuiFilter.java:171-190`).
pub fn validate_sorter_range(min: &str, max: &str) -> Result<(i32, i32), FilterSaveError> {
    if min.is_empty() || max.is_empty() {
        return Err(FilterSaveError::SizeMissing);
    }
    let (Ok(min), Ok(max)) = (min.parse::<i32>(), max.parse::<i32>()) else {
        // Java's `Integer.parseInt` would throw; the field's digit validator keeps this
        // unreachable, so report the missing-size error rather than panicking.
        return Err(FilterSaveError::SizeMissing);
    };
    if max >= min && max <= ABSOLUTE_MAX_STACK_SIZE {
        Ok((min, max))
    } else if min > max {
        Err(FilterSaveError::MaxLessThanMin)
    } else {
        Err(FilterSaveError::OverSized)
    }
}

/// `GuiOredictionificatorFilter.setText`: the target split into a namespace and a path, the
/// namespace defaulting to `c` and everything lowercased (`GuiOredictionificatorFilter.java:75-95`).
///
/// Java splits on `:` and keeps the first two parts, so `a:b:c` reads as `a:b`; the port keeps
/// that, and the `/` check applies to the namespace only.
pub fn parse_oredictionificator_target(input: &str) -> Result<(String, String), FilterSaveError> {
    if input.is_empty() {
        return Err(FilterSaveError::NoTag);
    }
    let lower = input.to_lowercase();
    let mut namespace = "c".to_owned();
    let mut path = lower.as_str();
    if let Some((first, rest)) = lower.split_once(':') {
        namespace = first.to_owned();
        path = rest.split(':').next().unwrap_or("");
        if namespace.contains('/') {
            return Err(FilterSaveError::InvalidNamespace);
        }
        if path.contains(':') {
            return Err(FilterSaveError::InvalidPath);
        }
        return Ok((namespace, path.to_owned()));
    }
    Ok((namespace, path.to_owned()))
}

/// Whether `text` is a resource location's namespace followed by wildcard characters
/// (`InputValidator.RL_NAMESPACE.or(InputValidator.WILDCARD_CHARS)`).
pub fn valid_mod_id(text: &str) -> bool {
    // Java validates characters, not the whole shape: a lone `*` is a valid entry and the
    // filter's target lookup decides whether anything matches.
    !text.is_empty()
        && text.chars().all(|c| {
            c.is_ascii_lowercase()
                || c.is_ascii_digit()
                || matches!(c, '_' | '-' | '.' | '*' | '#' | '?')
        })
}

/// A filter editor window's state: its kind, name, whether it is new, the status line and the
/// ticker that clears a failure after five seconds (`GuiFilter`).
pub struct FilterWindow {
    /// Which editor this is.
    pub kind: FilterKind,
    /// The filter's translated name, shown after "New filter"/"Edit filter".
    pub filter_name: Text,
    /// Whether this window creates a filter rather than editing one (`isNew`).
    pub is_new: bool,
    /// The status line (`status`).
    pub status: Text,
    /// Ticks left before the status returns to OK (`ticker`).
    pub ticker: i32,
    /// Where the parts sit.
    pub geometry: FilterGeometry,
}

impl FilterWindow {
    /// A filter editor for `kind` in a panel `image_width` wide, named `filter_name`.
    pub fn new(kind: FilterKind, filter_name: Text, is_new: bool, image_width: i32) -> Self {
        Self {
            kind,
            filter_name,
            is_new,
            status: status_ok(),
            ticker: 0,
            geometry: kind.geometry(image_width),
        }
    }

    /// The window's title: "New filter" or "Edit filter" and the filter's name
    /// (`GuiFilter.renderForeground`).
    pub fn title(&self) -> Text {
        Text::translate(
            if self.is_new {
                "filter.mekanism.new"
            } else {
                "filter.mekanism.edit"
            },
            vec![self.filter_name.clone()],
        )
    }

    /// The screen's lines: the status, then whatever a kind adds (`getScreenText`).
    pub fn screen_text(&self) -> Vec<Text> {
        vec![Text::translate(
            "status.mekanism.format",
            vec![self.status.clone()],
        )]
    }

    /// A failed save: the reason on the status line for five seconds
    /// (`filterSaveFailed`).
    pub fn fail(&mut self, reason: FilterSaveError) {
        self.status = Text::translate(reason.lang_key(), Vec::new());
        self.ticker = FILTER_STATUS_TICKS;
    }

    /// A successful save clears the status immediately (`filterSaveSuccess`).
    pub fn succeed(&mut self) {
        self.status = status_ok();
        self.ticker = 0;
    }

    /// One tick: count the failure down and then return to OK (`GuiFilter.tick`).
    pub fn tick(&mut self) {
        if self.ticker > 0 {
            self.ticker -= 1;
        } else {
            self.status = status_ok();
        }
    }

    /// The window's spec: the frame, the inner screen, its widgets — the generic ones, then the
    /// kind's [`FilterExtras`] — and a body that draws the title and the extras' lines
    /// (`GuiFilter`'s constructor and `init`, then the family's `init`).
    pub fn spec(&self, window_type: WindowType, children: FilterChildren) -> WindowSpec {
        let geometry = self.geometry;
        let screen = InnerScreen::new(
            geometry.screen.x,
            geometry.screen.y,
            geometry.screen.width,
            geometry.screen.height,
        )
        .clear_format()
        .text({
            let lines = self.screen_text();
            move || lines.clone()
        });
        // The kind's own lines are read every frame, so they are taken before `build` moves the
        // extras into the widgets.
        let lines = children.extras.lines(self.kind, geometry.window.width);
        let mut spec = WindowSpec::new(
            window_type,
            geometry.window.x,
            geometry.window.y,
            geometry.window.width,
            geometry.window.height,
        )
        .title_pad_end(if self.is_new { 3 } else { 0 })
        .body(FilterBody {
            title: self.title(),
            lines,
        })
        .child(Box::new(screen));
        for widget in children::build(self.kind, geometry, self.is_new, children) {
            let is_primary_text =
                self.kind.has_text_field() && widget.element_type() == "text_field";
            let index = spec.children.len();
            spec = spec.child(widget);
            // `GuiTextFilter.java:34` (`setFocused(text)`): focus the filter's text box on open.
            if is_primary_text && spec.initial_focus.is_none() {
                spec = spec.initial_focus(index);
            }
        }
        spec
    }
}

/// The body of a filter window: its title and the lines its extra controls draw beside
/// themselves (`GuiQIOItemStackFilter.renderForeground`'s fuzzy OnOff,
/// `GuiSorterFilterHelper.renderSorterForeground`'s four).
struct FilterBody {
    title: Text,
    lines: Box<dyn Fn() -> Vec<FilterLine> + Send>,
}

impl WindowBody for FilterBody {
    fn render_foreground(
        &mut self,
        draw: &mut dyn DrawContext,
        window: WindowInfo,
        _mouse: [i32; 2],
    ) {
        // `GuiFilter.renderForeground`: the title at y 6.
        window.draw_title_text(draw, &self.title, 6);
        for line in (self.lines)() {
            crate::text::draw_scrolling_string(
                draw,
                &line.text,
                line.x,
                line.y,
                crate::geometry::TextAlignment::Left,
                crate::text::TEXT_TITLE,
                line.width,
                2,
                false,
                window.time_opened_ms,
            );
        }
    }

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

/// The create-filter chooser's spec: the frame, the holder and a body that draws the title.
///
/// This is the frame without its entries, for a caller that only shows the chooser's shape;
/// [`filter_select_with`] adds the three 128 by 20 entry buttons.
pub fn filter_select_spec(image_width: i32, entries: usize, window_type: WindowType) -> WindowSpec {
    let window = filter_select_rect(image_width, entries);
    let holder = filter_select_holder(window, entries);
    WindowSpec::new(window_type, window.x, window.y, window.width, window.height)
        .body(FilterSelectBody)
        .child(Box::new(ElementHolder::new(
            holder.x,
            holder.y,
            holder.width,
            holder.height,
        )))
}

/// The create-filter chooser with its entries (`GuiFilterSelect`'s constructor).
///
/// Each entry is a 128 by 20 button that creates a filter of the type it names
/// (`BaseFilter.fromType(entry)`) and hands it to `create`; opening the editor window and closing
/// the chooser are the screen's, since a button's press sees no screen (`docs/gaps/port-w7.md`).
pub fn filter_select_with(
    image_width: i32,
    entries: &[FilterSelectEntry],
    window_type: WindowType,
    create: impl FnMut(&mut dyn ClientHost, ContentFilter) -> bool + Send + 'static,
) -> WindowSpec {
    let window = filter_select_rect(image_width, entries.len());
    let holder = filter_select_holder(window, entries.len());
    let mut spec = WindowSpec::new(window_type, window.x, window.y, window.width, window.height)
        .body(FilterSelectBody)
        .child(Box::new(ElementHolder::new(
            holder.x,
            holder.y,
            holder.width,
            holder.height,
        )));
    let mut create = create;
    let create: Arc<Mutex<CreateAction>> =
        Arc::new(Mutex::new(Box::new(move |host, kind| create(host, kind))));
    for (index, entry) in entries.iter().enumerate() {
        let cell = Arc::clone(&create);
        let filter_type = entry.kind.filter_type();
        spec = spec.child(Box::new(crate::button::TranslationButton::translated(
            filter_select_button(window, index),
            entry.label_key,
            move |host, _click| match cell.lock() {
                Ok(mut create) => create(host, ContentFilter::from_type(filter_type)),
                Err(_) => false,
            },
        )));
    }
    spec
}

/// The chooser's body: its title at y 6 (`GuiFilterSelect.renderForeground`).
struct FilterSelectBody;

impl WindowBody for FilterSelectBody {
    fn render_foreground(
        &mut self,
        draw: &mut dyn DrawContext,
        window: WindowInfo,
        _mouse: [i32; 2],
    ) {
        window.draw_title_text(
            draw,
            &Text::translate("filter.mekanism.select.title", Vec::new()),
            6,
        );
    }
}

/// Wraps a filter window's widgets so a button that saved (or cancelled) closes the window:
/// the action sets `closed`, and the wrapper asks the screen to close the window after
/// dispatching the same click or key, while the input context still names it (`GuiFilter.saveFilter`
/// ends in `close()`).
///
/// The miner's and the sorter's editors share this; each hands the flag its save and cancel
/// actions set.
pub fn close_on_action(mut spec: WindowSpec, closed: Arc<AtomicBool>) -> WindowSpec {
    let mut state = ElementState::new(Rect::new(spec.x, spec.y, spec.width, spec.height));
    state.active = false;
    *state.children_mut() = std::mem::take(&mut spec.children);
    let mut controls = FilterControls { state, closed };
    if let Some(index) = spec.initial_focus.take()
        && let Some(child) = controls.state.children().get(index)
    {
        let id = child.id();
        controls.set_focused(Some(id));
        controls.state.children_mut()[index].tick();
        spec.initial_focus = Some(0);
    }
    spec.children.push(Box::new(controls));
    spec
}

/// The wrapper [`close_on_action`] adds: an inactive holder for the window's widgets that
/// closes the window once its action ran.
struct FilterControls {
    state: ElementState,
    closed: Arc<AtomicBool>,
}

impl FilterControls {
    fn finish(&self, ctx: &mut InputCtx<'_>) {
        if self.closed.swap(false, Ordering::Relaxed)
            && let Some(window) = ctx.window_scope
        {
            ctx.screen.request(WindowRequest::Close(window));
        }
    }
}

#[cfg(test)]
mod wiring_tests {
    use super::*;
    use crate::element::{Element, LEFT_BUTTON};
    use crate::screen::{ElementScreen, ScreenFrame};
    use mekanism_content::filter::{Filter as _, FilterClass, FilterType as ContentType};
    use mod_api::testing::FakeHost;

    fn frame() -> ScreenFrame {
        ScreenFrame::new(125, 37, 176, 166, 427, 240, 1_000)
    }

    #[test]
    fn the_three_entry_buttons_create_a_filter_of_the_type_they_name() {
        // `GuiFilterSelect`'s constructor adds item stack, tag and mod id, in that order, at
        // `relativeX + 12, relativeY + 19 + 20 * index`; each names one of the miner's three
        // `FilterType`s (`FilterType.java:22-34`).
        let created = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&created);
        let spec = filter_select_with(
            176,
            &MINER_FILTER_ENTRIES,
            WindowType::Unspecified,
            move |_host, filter| {
                sink.lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(filter.filter_type().serialized_name());
                true
            },
        );
        // Press each entry: the holder is the first child, the entries follow it in order, and a
        // press runs the button's own action (no click sound, which a test host has none of).
        let mut spec = spec;
        let host = &mut FakeHost::new();
        let mut screen = ElementScreen::new(frame());
        let window = filter_select_rect(176, MINER_FILTER_ENTRIES.len());
        for index in 0..MINER_FILTER_ENTRIES.len() {
            let rect = filter_select_button(window, index);
            let child = &mut spec.children[index + 1];
            let click = crate::element::ClickEvent::at_panel(
                rect.x + rect.width / 2,
                rect.y + rect.height / 2,
                LEFT_BUTTON,
            );
            let mut ctx = crate::element::InputCtx {
                host,
                screen: &mut screen,
                mouse: [click.x, click.y],
                window_hovering: None,
                window_scope: None,
            };
            Element::on_click(child.as_mut(), &mut ctx, &click);
        }
        assert_eq!(
            *created.lock().unwrap(),
            vec![
                "miner_itemstack_filter",
                "miner_tag_filter",
                "miner_modid_filter"
            ]
        );
        // The miner's three are 0, 1 and 2 in `FilterType`'s declaration order — item stack, then
        // mod id, then tag — which is what the wire's type id reads.
        assert_eq!(
            [
                ContentType::MinerItemStack.ordinal(),
                ContentType::MinerModId.ordinal(),
                ContentType::MinerTag.ordinal()
            ],
            [0, 1, 2]
        );
    }

    #[test]
    fn a_filter_save_writes_the_manager_and_a_delete_drops_it_again() {
        // `PacketNewFilter#handle` ends in `filterManager.tryAddFilter(filter, true)` and
        // `PacketEditFilter`'s delete in `removeFilter`, so the manager is the window's own write
        // and the payload only repeats it to the server.
        let manager = Arc::new(Mutex::new(FilterManager::new(
            FilterClass::Miner,
            Box::new(|| {}),
        )));
        let target = FilterTarget::new(BlockPos::new(1, 2, 3), Arc::clone(&manager));
        let mut host = FakeHost::new();
        let filter = ContentFilter::from_type(ContentType::MinerTag);
        // No payload is registered in a test, so the manager's write is all that happens.
        assert!(!target.save(&mut host, None, filter.clone()).unwrap());
        assert_eq!(target.count(), 1);
        assert_eq!(
            manager.lock().unwrap().filters(),
            std::slice::from_ref(&filter)
        );
        // The delete form is `PacketEditFilter.delete`: the manager empties again.
        assert!(!target.delete(&mut host, &filter).unwrap());
        assert_eq!(target.count(), 0);
        assert!(manager.lock().unwrap().filters().is_empty());
    }
}

impl Element for FilterControls {
    fn state(&self) -> &ElementState {
        &self.state
    }
    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }
    fn mouse_clicked(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) -> bool {
        let handled = self.dispatch_click_children(ctx, click);
        self.finish(ctx);
        handled
    }
    fn key_pressed(
        &mut self,
        ctx: &mut InputCtx<'_>,
        key: &str,
        repeat: bool,
        modifiers: u32,
    ) -> bool {
        let handled = self.dispatch_key_children(ctx, key, repeat, modifiers);
        self.finish(ctx);
        handled
    }
}

#[cfg(test)]
mod tests;
