// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiQIOFilterHandler` (129 lines), `GuiQIOImporter` (24), `GuiQIOExporter` (32) and
//! `GuiQIOFilerSelect` (29): the QIO blocks that sort items through filters.
//!
//! The handler is a `GuiMekanismTile` 60 wider and 74 taller than a vanilla panel, its inventory
//! label moved 30 pixels right (`GuiQIOFilterHandler.java:83-88`), and it holds:
//!
//! - the frequency line and its tooltip at `(9, 16)`, `imageWidth - 18` by 12;
//! - the filter list's holder at `(9, 30)`, 204 by 68, and the new-filter button's holder at
//!   `(9, 98)`, 204 by 22;
//! - the new-filter button at `(10, 99)`, 202 by 20;
//! - the list's scroll bar at `(213, 30)`, 90 tall, three rows a page (`FILTER_COUNT = 3`);
//! - three filter buttons at `(10, 31 + 22 * i)`, 202 by 22, each reading the bar's selection.
//!
//! The importer adds one switch across the panel at `(9, 122)`, `imageWidth - 18` wide
//! (`GuiQIOImporter.java:24-29`); the exporter adds two half that wide, one pixel apart
//! (`GuiQIOExporter.java:20-34`).

use std::sync::Arc;

use mekanism_gui::geometry::{Rect, Tooltip};
use mekanism_gui::scroll::ScrollPersistence;
use mekanism_gui::tab::{Tab, TabKind};
use mekanism_gui::widgets::ElementHolder;
use mekanism_gui::widgets::InnerScreen;
use mekanism_gui::widgets::controls::ScreenSwitch;
use mekanism_network::to_server::gui::GuiInteraction;
use mekanism_screens::screen::MekanismScreen;
use mekanism_screens::screens::FilterRowData;
use mod_api::{BlockPos, Text};

use crate::lang;
use crate::packets;
use crate::qio::dashboard::send_frequency_select;
use crate::qio::frequency::{FrequencyView, frequency_text, frequency_tooltip};

/// How many filters the list shows at once (`GuiQIOFilterHandler.FILTER_COUNT`).
pub const FILTER_COUNT: i32 = 3;

/// The gap between the exporter's two switches (`GuiQIOExporter.GAP`).
pub const GAP: i32 = 1;

/// Where each element of a filter handler goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilterHandlerGeometry {
    /// The panel's width.
    pub image_width: i32,
}

impl FilterHandlerGeometry {
    /// The geometry of a panel `image_width` wide.
    pub const fn new(image_width: i32) -> Self {
        Self { image_width }
    }

    /// The frequency line: `(9, 16)`, `imageWidth - 18` by 12.
    pub fn frequency_screen(&self) -> Rect {
        Rect::new(9, 16, self.image_width - 18, 12)
    }

    /// The filter list's holder: `(9, 30)`, 204 by 68.
    pub fn list_holder(&self) -> Rect {
        Rect::new(9, 30, 204, 68)
    }

    /// The new-filter button's holder: `(9, 98)`, 204 by 22.
    pub fn button_holder(&self) -> Rect {
        Rect::new(9, 98, 204, 22)
    }

    /// The new-filter button: `(10, 99)`, 202 by 20.
    pub fn new_filter_button(&self) -> Rect {
        Rect::new(10, 99, 202, 20)
    }

    /// The list's scroll bar: `(213, 30)`, 90 tall.
    pub fn scroll_bar(&self) -> Rect {
        Rect::new(213, 30, 14, 90)
    }

    /// Filter row `index`'s button: `(10, 31 + 22 * index)`, 202 by 22.
    pub fn filter_row(&self, index: i32) -> Rect {
        Rect::new(10, 31 + index * 22, 202, 22)
    }

    /// The importer's switch: `(9, 122)`, `imageWidth - 18` wide.
    pub fn importer_switch(&self) -> Rect {
        Rect::new(9, 122, self.image_width - 18, 18)
    }

    /// The exporter's two switches: `toggleWidth = (imageWidth - 18) / 2 - GAP` each, the second
    /// starting `toggleWidth + 2 * GAP` past the first.
    pub fn exporter_switches(&self) -> [Rect; 2] {
        let toggle_width = (self.image_width - 18) / 2 - GAP;
        [
            Rect::new(9, 122, toggle_width, 18),
            Rect::new(9 + toggle_width + 2 * GAP, 122, toggle_width, 18),
        ]
    }
}

/// What a filter handler's screen reads and does, beyond the frequency line.
pub trait FilterHandler: Send + Sync {
    /// How many filters the block has (`filterManager::count`).
    fn filter_count(&self) -> i32;

    /// The row at `index` in the whole list, or `None` past the end (`filterManager.getFilter`
    /// and the row data `MovableFilterButton` shows).
    fn row(&self, index: usize) -> Option<FilterHandlerRow>;

    /// Whether the block imports or exports without a filter (`getImportWithoutFilter`,
    /// `getExportWithoutFilter`).
    fn skips_filter(&self) -> bool;

    /// The exporter's round-robin mode (`getRoundRobin`); the importer has none.
    fn round_robin(&self) -> bool {
        false
    }

    /// Opens the filter chooser for the row the caller picked, passing which filter kind
    /// (`GuiQIOFilterHandler.onClick`).
    fn open_filter(&self, row: usize);
}

/// One row of the block's filter list: package D4's [`FilterRowData`], which this block's manager
/// answers and package D3's movable row draws.
pub type FilterHandlerRow = mekanism_screens::screens::FilterRowData;

/// The list's source: the handler's manager behind D4's `FilterListSource`
/// (`GuiQIOFilterHandler.addGuiElements` reads `tile.getFilterManager()` the same way).
struct HandlerSource(Arc<dyn FilterHandler>);

impl mekanism_screens::screens::FilterListSource for HandlerSource {
    fn filter_count(&self) -> i32 {
        self.0.filter_count()
    }

    fn row(&self, index: usize) -> Option<FilterRowData> {
        self.0.row(index)
    }

    fn open_filter(&self, index: usize) {
        self.0.open_filter(index);
    }
}

/// Adds the handler's elements: the frequency line, the two holders, the new-filter button and the
/// list's scroll bar.
///
/// The three filter rows are [`movable_filter_rows`]: they need the filter manager's data, which
/// is package E16's, so the caller adds them when it has it.
pub fn add_filter_handler(
    screen: &mut MekanismScreen,
    pos: BlockPos,
    frequency: Arc<dyn FrequencyView>,
    mut new_filter: impl FnMut(&mut dyn mod_api::ClientHost) + Send + 'static,
) {
    let geometry = FilterHandlerGeometry::new(screen.frame().image_width);
    let mut tab = Tab::left(TabKind::QioFrequency);
    tab = tab
        .tooltip(|| Tooltip::line(Text::translate(lang::SET_FREQUENCY, Vec::new())))
        .on_click(move |host, _click| {
            send_frequency_select(host, Some(pos), None);
            true
        });
    screen.add_element(Box::new(tab));

    let line = geometry.frequency_screen();
    let text_frequency = Arc::clone(&frequency);
    let tooltip_frequency = Arc::clone(&frequency);
    screen.add_element(Box::new(
        InnerScreen::with_text(line.x, line.y, line.width, line.height, move || {
            frequency_text(text_frequency.as_ref())
        })
        .tooltip(move || frequency_tooltip(tooltip_frequency.as_ref())),
    ));

    let holder = geometry.list_holder();
    screen.add_element(Box::new(ElementHolder::new(
        holder.x,
        holder.y,
        holder.width,
        holder.height,
    )));
    let button_holder = geometry.button_holder();
    screen.add_element(Box::new(ElementHolder::new(
        button_holder.x,
        button_holder.y,
        button_holder.width,
        button_holder.height,
    )));

    let button = geometry.new_filter_button();
    screen.add_element(Box::new(mekanism_gui::button::TranslationButton::new(
        button,
        Text::translate(lang::BUTTON_NEW_FILTER, Vec::new()),
        move |host, _| {
            new_filter(host);
            true
        },
    )));
}

/// Adds the list's scroll bar (`GuiScrollBar`, `(213, 30)`, 90 tall) and the three filter rows
/// (`MovableFilterButton`, `(10, 31 + 22 * i)`, 202 by 22), each reading the bar's selection
/// (`GuiQIOFilterHandler.addGuiElements`).
///
/// A row's content is the block's filter manager ([`FilterHandler::row`]); its three presses are
/// Java's: the row opens its filter ([`FilterHandler::open_filter`]), the two arrows ask the server
/// to move the filter (to the top or bottom with Shift held) and the radio asks it to switch the
/// filter on or off. The list itself is package D4's
/// [`add_filter_list`](mekanism_screens::screens::add_filter_list), which `GuiFilterHolder` shares.
pub fn add_filter_list(
    screen: &mut MekanismScreen,
    pos: BlockPos,
    filters: Arc<dyn FilterHandler>,
) {
    mekanism_screens::screens::add_filter_list(
        screen,
        pos,
        mekanism_screens::screens::FilterListGeometry::QIO_HANDLER,
        Arc::new(HandlerSource(filters)),
    );
}

/// `GuiScrollableElement.getCurrentSelection` for a three-row page.
pub fn filter_row_selection(persistence: &ScrollPersistence, count: i32) -> i32 {
    mekanism_screens::screens::filter_row_selection(persistence, count, FILTER_COUNT)
}

/// The up arrow's interaction (`if (index > 0)`).
pub fn move_up(index: usize, count: usize, shift: bool) -> Option<GuiInteraction> {
    mekanism_screens::screens::filter_move_up(index, count, shift)
}

/// The down arrow's interaction (`if (index < filterManager.count() - 1)`).
pub fn move_down(index: usize, count: usize, shift: bool) -> Option<GuiInteraction> {
    mekanism_screens::screens::filter_move_down(index, count, shift)
}

/// How many of the three rows a list of `count` filters shows from `selection`.
pub fn visible_filter_rows(count: i32, selection: i32) -> i32 {
    mekanism_screens::screens::visible_filter_rows(count, selection, FILTER_COUNT)
}

/// The three filter rows' rectangles (`MovableFilterButton`): `(10, 31 + 22 * i)`, 202 by 22,
/// which [`add_filter_list`] adds the rows at.
pub fn filter_row_rects(image_width: i32) -> [Rect; FILTER_COUNT as usize] {
    let geometry = FilterHandlerGeometry::new(image_width);
    [
        geometry.filter_row(0),
        geometry.filter_row(1),
        geometry.filter_row(2),
    ]
}

/// The importer's "import without filter" switch (`GuiQIOImporter.addGuiElements`).
pub fn add_importer_switch(
    screen: &mut MekanismScreen,
    pos: BlockPos,
    handler: Arc<dyn FilterHandler>,
) {
    let rect = FilterHandlerGeometry::new(screen.frame().image_width).importer_switch();
    let state = Arc::clone(&handler);
    screen.add_element(Box::new(ScreenSwitch::new(
        rect.x,
        rect.y,
        rect.width,
        Text::translate(lang::QIO_IMPORT_WITHOUT_FILTER, Vec::new()),
        move || state.skips_filter(),
        Box::new(move |ctx, _click| {
            packets::send_gui_interaction(
                ctx.host,
                pos,
                mekanism_network::to_server::gui::GuiInteraction::QioToggleImportWithoutFilter,
                0,
            );
            true
        }),
    )));
}

/// The exporter's two switches: "export without filter" and "round robin"
/// (`GuiQIOExporter.addGuiElements`).
pub fn add_exporter_switches(
    screen: &mut MekanismScreen,
    pos: BlockPos,
    handler: Arc<dyn FilterHandler>,
) {
    let [first, second] =
        FilterHandlerGeometry::new(screen.frame().image_width).exporter_switches();
    let skip_state = Arc::clone(&handler);
    screen.add_element(Box::new(ScreenSwitch::new(
        first.x,
        first.y,
        first.width,
        Text::translate(lang::QIO_EXPORT_WITHOUT_FILTER, Vec::new()),
        move || skip_state.skips_filter(),
        Box::new(move |ctx, _click| {
            packets::send_gui_interaction(
                ctx.host,
                pos,
                mekanism_network::to_server::gui::GuiInteraction::QioToggleExportWithoutFilter,
                0,
            );
            true
        }),
    )));
    let round_robin_state = Arc::clone(&handler);
    screen.add_element(Box::new(ScreenSwitch::new(
        second.x,
        second.y,
        second.width,
        Text::translate(lang::QIO_EXPORTER_ROUND_ROBIN, Vec::new()),
        move || round_robin_state.round_robin(),
        Box::new(move |ctx, _click| {
            packets::send_gui_interaction(
                ctx.host,
                pos,
                mekanism_network::to_server::gui::GuiInteraction::RoundRobinButton,
                0,
            );
            true
        }),
    )));
}

use mekanism_gui::window::filter::{
    FilterChildren, FilterExtras, FilterKind, FilterWindow, FuzzyExtras,
};
use mekanism_menus::selected_window::WindowType;
use mekanism_network::filter::FilterValue;
use mekanism_screens::screen::{WindowQueue, registry::ElementSources};

struct OpenFilters {
    sources: ElementSources,
    pos: BlockPos,
    width: i32,
    queue: WindowQueue,
}

impl OpenFilters {
    fn values(&self) -> Vec<FilterValue> {
        let Some(bytes) = self.sources.payloads.get(0) else {
            return Vec::new();
        };
        match mod_api::wire::Reader::new(&bytes).take() {
            Ok(values) => values,
            Err(error) => {
                log::warn!("Invalid QIO filter list: {error:?}");
                Vec::new()
            }
        }
    }
    fn edit(&self, filter: FilterValue, new: bool) {
        use mekanism_network::to_server::filter::*;
        let (kind, text) = match &filter {
            FilterValue::QioItemStack { .. } => (FilterKind::QioItemStack, None),
            FilterValue::QioModId { mod_id, .. } => (FilterKind::QioModId, Some(mod_id.clone())),
            FilterValue::QioTag { tag_name, .. } => (FilterKind::QioTag, Some(tag_name.clone())),
            _ => return,
        };
        let pos = self.pos;
        let mut children = FilterChildren::empty();
        children.text = text;
        let draft = Arc::new(std::sync::Mutex::new(filter.clone()));
        if kind == FilterKind::QioItemStack {
            let slot = draft.clone();
            children.on_slot = Some(Box::new(move |host, _, _| {
                let Some(held) = host
                    .local_player()
                    .and_then(|p| p.container_menu(host))
                    .and_then(|m| m.carried(host))
                    .flatten()
                else {
                    return false;
                };
                let Some(name) = held.item().id(host) else {
                    return false;
                };
                let Ok(id) = mod_api::Identifier::parse(name) else {
                    return false;
                };
                if let FilterValue::QioItemStack { item, .. } = &mut *slot.lock().unwrap() {
                    *item = id
                }
                true
            }));
            let toggle = draft.clone();
            let read = draft.clone();
            children.extras = FilterExtras::fuzzy(FuzzyExtras {
                fuzzy_mode: Arc::new(move || {
                    matches!(
                        &*read.lock().unwrap(),
                        FilterValue::QioItemStack {
                            fuzzy_mode: true,
                            ..
                        }
                    )
                }),
                on_toggle_fuzzy: Box::new(move |_, _| {
                    if let FilterValue::QioItemStack { fuzzy_mode, .. } =
                        &mut *toggle.lock().unwrap()
                    {
                        *fuzzy_mode = !*fuzzy_mode;
                    }
                    true
                }),
            });
        }
        let old = filter.clone();
        children.on_cancel = Box::new(move |host| {
            if !new {
                super::live::sent(
                    edit_filter_channel()
                        .map(|c| c.send(host, &EditFilter::delete(pos, old.clone()))),
                );
            }
        });
        children.on_save = Box::new(move |host, text| {
            let mut edited = draft.lock().unwrap().clone();
            match &mut edited {
                FilterValue::QioModId { mod_id, .. } if !text.is_empty() => {
                    *mod_id = text.to_owned()
                }
                FilterValue::QioTag { tag_name, .. } if !text.is_empty() => {
                    *tag_name = text.to_owned()
                }
                FilterValue::QioItemStack { item, .. } if item.as_str() != "minecraft:air" => {}
                _ => return,
            }
            if new {
                super::live::sent(new_filter_channel().map(|c| {
                    c.send(
                        host,
                        &NewFilter {
                            pos,
                            filter: edited,
                        },
                    )
                }));
            } else {
                super::live::sent(edit_filter_channel().map(|c| {
                    c.send(
                        host,
                        &EditFilter {
                            pos,
                            filter: filter.clone(),
                            edited: Some(edited),
                        },
                    )
                }));
            }
        });
        self.queue.lock().unwrap().push(
            FilterWindow::new(
                kind,
                Text::translate(kind.label_key(), vec![]),
                new,
                self.width,
            )
            .spec(WindowType::Unspecified, children),
        );
    }
}

impl FilterHandler for OpenFilters {
    fn filter_count(&self) -> i32 {
        self.values().len() as i32
    }
    fn row(&self, index: usize) -> Option<FilterHandlerRow> {
        use mekanism_gui::button::FilterFamily;
        let values = self.values();
        let value = values.get(index)?;
        let (family, text) = match value {
            FilterValue::QioItemStack { item, .. } => (FilterFamily::ItemStack, item.as_str()),
            FilterValue::QioModId { mod_id, .. } => (FilterFamily::ModId, mod_id.as_str()),
            FilterValue::QioTag { tag_name, .. } => (FilterFamily::Tag, tag_name.as_str()),
            _ => return None,
        };
        Some(FilterHandlerRow {
            id: index as u64,
            enabled: value.is_enabled(),
            has_filter: !text.is_empty() && text != "minecraft:air",
            family,
            descriptor: Some(Text::literal(text)),
            secondary: None,
            stacks: Vec::new(),
        })
    }
    fn skips_filter(&self) -> bool {
        // TileEntityQIOImporter.java:35 starts enabled, TileEntityQIOExporter.java:70 disabled.
        self.sources
            .data
            .get(5)
            .map_or(self.sources.menu == "mekanism:qio_importer", |n| n != 0)
    }
    fn round_robin(&self) -> bool {
        self.sources.data.get(6).unwrap_or(0) != 0
    }
    fn open_filter(&self, index: usize) {
        if let Some(filter) = self.values().get(index) {
            self.edit(filter.clone(), false);
        }
    }
}

impl FrequencyView for OpenFilters {
    fn frequency_name(&self) -> Option<String> {
        self.stats().name
    }
    fn total_items(&self) -> i64 {
        self.stats().count
    }
    fn item_capacity(&self) -> i64 {
        self.stats().count_capacity
    }
    fn total_types(&self) -> i32 {
        self.stats().types
    }
    fn type_capacity(&self) -> i32 {
        self.stats().type_capacity
    }
}
impl OpenFilters {
    fn stats(&self) -> mekanism_network::to_client::qio::FrequencyStats {
        let Some(bytes) = self.sources.payloads.get(1) else {
            return Default::default();
        };
        match mod_api::wire::Reader::new(&bytes).take() {
            Ok(stats) => stats,
            Err(error) => {
                log::warn!("Invalid QIO statistics: {error:?}");
                Default::default()
            }
        }
    }
}
pub(super) fn live_filters(screen: &mut MekanismScreen, sources: &ElementSources) {
    let Some(pos) = sources.pos.map(super::live::pos) else {
        return;
    };
    let width = screen.frame().image_width;
    let filters = Arc::new(OpenFilters {
        sources: sources.clone(),
        pos,
        width,
        queue: screen.window_queue(),
    });
    let editor = filters.clone();
    add_filter_handler(screen, pos, filters.clone(), move |_| {
        use mekanism_gui::window::filter::{QIO_FILTER_ENTRIES, filter_select_with};
        let chosen = editor.clone();
        let spec = filter_select_with(
            width,
            &QIO_FILTER_ENTRIES,
            WindowType::Unspecified,
            move |host, filter| match mekanism_network::filter::filter_value(host, &filter) {
                Ok(value) => {
                    chosen.edit(value, true);
                    true
                }
                Err(error) => {
                    log::error!("mekanism: QIO filter editor at {:?}: {error}", chosen.pos);
                    false
                }
            },
        );
        editor.queue.lock().unwrap().push(spec);
    });
    add_filter_list(screen, pos, filters.clone());
    if sources.menu == "mekanism:qio_importer" {
        add_importer_switch(screen, pos, filters)
    } else {
        add_exporter_switches(screen, pos, filters)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_handler_measures_its_list_and_its_buttons_the_way_java_does() {
        // The handler's panel is 236 wide (176 + 60), which is what `imageWidth` is inside it.
        let geometry = FilterHandlerGeometry::new(236);
        assert_eq!(geometry.frequency_screen(), Rect::new(9, 16, 218, 12));
        assert_eq!(geometry.list_holder(), Rect::new(9, 30, 204, 68));
        assert_eq!(geometry.button_holder(), Rect::new(9, 98, 204, 22));
        assert_eq!(geometry.new_filter_button(), Rect::new(10, 99, 202, 20));
        // Three 22-pixel rows start one pixel into the holder.
        assert_eq!(geometry.filter_row(0), Rect::new(10, 31, 202, 22));
        assert_eq!(geometry.filter_row(1), Rect::new(10, 53, 202, 22));
        assert_eq!(geometry.filter_row(2), Rect::new(10, 75, 202, 22));
        assert_eq!(FILTER_COUNT, 3);
        // The bar is 14 wide at the holder's right edge, 90 tall.
        assert_eq!(geometry.scroll_bar(), Rect::new(213, 30, 14, 90));
    }

    #[test]
    fn the_importers_switch_spans_the_panel_and_the_exporters_are_halves() {
        let geometry = FilterHandlerGeometry::new(236);
        assert_eq!(geometry.importer_switch(), Rect::new(9, 122, 218, 18));
        // `toggleWidth = (236 - 18) / 2 - 1` = 108; the second starts at `9 + 108 + 2`.
        let [first, second] = geometry.exporter_switches();
        assert_eq!(first, Rect::new(9, 122, 108, 18));
        assert_eq!(second, Rect::new(119, 122, 108, 18));
        // The two spans meet with `2 * GAP` between them, as Java's `9 + toggleWidth + 2 * GAP`.
        assert_eq!(second.x - first.right(), 2 * GAP);
    }

    #[test]
    fn an_odd_panel_width_still_gets_two_equal_switches() {
        // `imageWidth - 18` is 217, an odd number, so Java's integer division truncates:
        // `(235 - 18) / 2 - 1` = 108 - 1 = 107.
        let geometry = FilterHandlerGeometry::new(235);
        let [first, second] = geometry.exporter_switches();
        assert_eq!(first.width, 107);
        assert_eq!(second.width, 107);
        assert_eq!(second.x, 9 + 107 + 2);
        assert!(second.right() <= 235);
    }

    #[test]
    fn the_three_rows_show_a_frequency_with_n_filters_from_the_scrolled_position() {
        // `FilterButton.getFilter` hides a row whose `index + selection` is past the count, so a
        // frequency with one filter shows one of the three rows.
        assert_eq!(visible_filter_rows(1, 0), 1);
        assert_eq!(visible_filter_rows(2, 0), 2);
        assert_eq!(visible_filter_rows(3, 0), 3);
        assert_eq!(visible_filter_rows(0, 0), 0);
        // Scrolled to the fourth filter (selection 3) of five: two rows are left.
        assert_eq!(visible_filter_rows(5, 3), 2);
        assert_eq!(visible_filter_rows(5, 4), 1);
        assert_eq!(visible_filter_rows(5, 5), 0);
        // A count under a page does not scroll at all (`getCurrentSelection` returns 0).
        let persistence = ScrollPersistence::new();
        assert_eq!(filter_row_selection(&persistence, 3), 0);
        persistence.set_scroll(0.5);
        // `GuiScrollableElement.java:86-88,104-106`: `((5 - 3 + 0.5) * 0.5) as i32 == 1`.
        assert_eq!(filter_row_selection(&persistence, 5), 1);
        // The three rows are where Java puts them, one past the holder's top.
        assert_eq!(
            filter_row_rects(236),
            [
                Rect::new(10, 31, 202, 22),
                Rect::new(10, 53, 202, 22),
                Rect::new(10, 75, 202, 22)
            ]
        );
    }

    #[test]
    fn the_move_arrows_ask_for_the_interaction_java_does() {
        // Up: `if (index > 0)`, to the top with Shift held; down: `if (index < count - 1)`.
        assert_eq!(move_up(0, 4, false), None);
        assert_eq!(move_up(0, 4, true), None);
        assert_eq!(move_up(2, 4, false), Some(GuiInteraction::MoveFilterUp));
        assert_eq!(move_up(2, 4, true), Some(GuiInteraction::MoveFilterToTop));
        assert_eq!(
            move_down(3, 4, false),
            None,
            "the last filter has nowhere to go"
        );
        assert_eq!(move_down(1, 4, false), Some(GuiInteraction::MoveFilterDown));
        assert_eq!(
            move_down(1, 4, true),
            Some(GuiInteraction::MoveFilterToBottom)
        );
        assert_eq!(move_up(1, 0, false), None, "an empty list moves nothing");
    }
}
