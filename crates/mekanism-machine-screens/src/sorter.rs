// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiLogisticalSorter` (92 Java lines) over `GuiFilterHolder` (91): the logistical sorter's
//! screen, which is a filter list with the sorter's four settings beside it.
//!
//! | Mekanism | Elements |
//! |---|---|
//! | `GuiFilterHolder` | inner screen (9, 17, 85, 140), element holder (95, 17, 158, 118), element holder (95, 135, 158, 22), scroll bar (253, 17, 140), four movable filter rows from (96, 18), 29 apart |
//! | `GuiLogisticalSorter` | slot (12, 136), new-filter button (96, 136, 156, 20), image buttons (12, 46), (12, 76) and (12, 106), colour button (13, 137, 16, 16), eight lines in the left screen |
//!
//! The panel is `GuiFilterHolder`'s: 100 wider and 88 taller than vanilla's, its inventory label
//! 50 to the right. **Four filters show at a time** (`GuiFilterHolder.FILTER_COUNT`), and the
//! scroll bar moves them.
//!
//! **The rows are package D4's** ([`add_filter_list`]): each reads the sorter's filter list from
//! the menu's `filters` payload, which the server rebuilds when the list moves, and the three
//! presses are Java's — the row opens its filter's editor, the arrows ask the server to move it
//! and the radio asks it to switch on or off. The chooser and the three editors
//! (`GuiSorterFilerSelect`, `GuiSorterItemStackFilter`, `GuiSorterTagFilter`, `GuiSorterModIDFilter`)
//! are built here from package D3's filter window kit, over a draft of the filter; a save
//! validates the size range (`validateAndSaveSorterFilter`) and sends `PacketNewFilter` or
//! `PacketEditFilter`.
//!
//! **The sorter's own four values** — auto-eject, round robin, single item and the default
//! colour — are the menu's data slots [`SORTER_VALUES`], which the server tracks under the same
//! names; the three image buttons and the colour button send the `GuiInteraction` that changes
//! each one.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use mekanism_api::lang::MekanismLang;
use mekanism_api::text::{EnumColor, HasTextComponent, LangEntry, TextArg};
use mekanism_gui::button::{ColorButton, FilterFamily, MekanismImageButton, TranslationButton};
use mekanism_gui::element::as_any;
use mekanism_gui::geometry::{Rect, TextAlignment, Tooltip};
use mekanism_gui::slot::{GuiSlot, SlotType};
use mekanism_gui::text;
use mekanism_gui::widgets::{ElementHolder, InnerScreen};
use mekanism_gui::window::WindowSpec;
use mekanism_gui::window::filter::{
    FilterChildren, FilterExtras, FilterKind, FilterSaveError, FilterWindow, FuzzyExtras,
    SORTER_FILTER_ENTRIES, SorterExtras, close_on_action, filter_select_with, status_ok,
    validate_sorter_range,
};
use mekanism_menus::selected_window::WindowType;
use mekanism_network::filter::{FilterValue, filter_value};
use mekanism_network::to_server::filter::{
    EditFilter, NewFilter, edit_filter_channel, new_filter_channel,
};
use mekanism_network::to_server::gui::GuiInteraction;
use mekanism_screens::screen::registry::{ElementSources, ScreenElements};
use mekanism_screens::screen::{MekanismScreen, WindowQueue};
use mekanism_screens::screens::{
    FilterListGeometry, FilterListSource, FilterRowData, add_filter_list,
};
use mekanism_tile::menu_data::{MenuField, MenuPlan, MenuShape, MenuValues};
use mekanism_util::text::OnOff;
use mekanism_util::text::text_utils::format_int;
use mekanism_util::transporter::{decrement, get_color_index, increment};
use mod_api::{BlockPos, ClientHost, Identifier, ItemKey, ItemStack, MenuRef, Text};

/// A filter editor's cancel action (`GuiFilter`'s cancel button and, for an edited filter, its
/// delete button), with the host the press runs on.
pub type CancelPress = Box<dyn FnMut(&mut dyn ClientHost) + Send>;

/// The layout of the sorter's menu values: the base tile's redstone set and active flag, then
/// the four settings ([`SORTER_VALUES`]) and the filter list's payload ([`FILTERS_PAYLOAD`]).
///
/// The server's tile tracks its list through this plan and the screen reads the opening through
/// the same one, so the two halves cannot drift (`TileEntityLogisticalSorter
/// .addContainerTrackers`, `:378-384`).
pub fn sorter_menu_plan() -> MenuPlan {
    MenuPlan::of(&MenuShape {
        redstone: true,
        active: true,
        extras: SORTER_VALUES.iter().map(|name| (*name, 1)).collect(),
        payloads: vec![FILTERS_PAYLOAD],
        ..MenuShape::default()
    })
}

/// The sorter's own tracked scalars, in the order `TileEntityLogisticalSorter
/// .addContainerTrackers` adds them (`:379-383`): the server's tile tracks them under these
/// names and this screen reads them back.
pub const SORTER_VALUES: [&str; 4] = ["auto_eject", "round_robin", "single_item", "color"];

/// The sorter's filter list as one payload value (`filterManager.addContainerTrackers`,
/// `TileEntityLogisticalSorter.java:384`): a `Vec<FilterValue>`'s `Wire` bytes.
pub const FILTERS_PAYLOAD: &str = "filters";

/// Where the sorter's left screen starts and how wide it is (`new GuiInnerScreen(this, 9, 17, 85,
/// 140)`): its lines are drawn relative to the panel, inside it.
const LEFT_SCREEN: [i32; 3] = [9, 17, 85];

/// The single-item button's sprite (`Mekanism.rl("button/single")`).
pub const SINGLE: &str = "mekanism:button/single";
/// The round-robin button's sprite (`Mekanism.rl("button/round_robin")`).
pub const ROUND_ROBIN: &str = "mekanism:button/round_robin";
/// The default-colour button's sprite, under the colour swatch
/// (`Mekanism.rl("button/auto_eject")` is the auto-eject button's; the swatch is drawn over the
/// slot at (12, 136)).
pub const AUTO_EJECT: &str = "mekanism:button/auto_eject";

/// `GuiLogisticalSorter`'s elements for one menu opening, from the values its menu tracks
/// (`ScreenElements`): `plan` is the sorter's layout, and the opening's data slots and payloads
/// are read through it.
pub fn logistical_sorter_elements(plan: MenuPlan) -> ScreenElements {
    Arc::new(
        move |screen: &mut MekanismScreen, sources: &ElementSources| {
            let Some(pos) = sources.pos else {
                // The sorter's menu is a block's, so an opening without one can send no button.
                return;
            };
            let values = crate::menu_values(plan.clone(), sources);
            logistical_sorter(screen, BlockPos::new(pos[0], pos[1], pos[2]), &values);
        },
    )
}

/// `GuiFilterHolder.addGuiElements` then `GuiLogisticalSorter.addGuiElements`: the two holders
/// and the left screen, the list's scroll bar and four rows, the slot art, the new-filter button,
/// the three settings buttons and the colour swatch; then the left screen's eight lines.
pub fn logistical_sorter(screen: &mut MekanismScreen, pos: BlockPos, values: &MenuValues) {
    screen.add_element(Box::new(InnerScreen::new(
        LEFT_SCREEN[0],
        LEFT_SCREEN[1],
        LEFT_SCREEN[2],
        140,
    )));
    screen.add_element(Box::new(ElementHolder::new(95, 17, 158, 118)));
    screen.add_element(Box::new(ElementHolder::new(95, 135, 158, 22)));

    let queue = screen.window_queue();
    let width = screen.frame().image_width;
    let list = Arc::new(FilterList {
        values: values.clone(),
        queue: Arc::clone(&queue),
        pos,
        width,
        single_item: single_item(values),
        menu: screen.menu(),
    });
    add_filter_list(
        screen,
        pos,
        FilterListGeometry::FILTER_HOLDER,
        list.clone() as Arc<dyn FilterListSource>,
    );

    // `new GuiSlot(SlotType.NORMAL, this, 12, 136).setRenderAboveSlots()`: the colour swatch's
    // frame, which is art and holds no item.
    screen.add_element(Box::new(
        GuiSlot::new(SlotType::Normal, 12, 136).set_render_above_slots(),
    ));
    let chooser_for = Arc::clone(&list);
    screen.add_element(Box::new(TranslationButton::new(
        Rect::new(96, 136, 156, 20),
        MekanismLang::ButtonNewFilter.translate(),
        move |_host, _click| {
            chooser_for.open_chooser();
            true
        },
    )));
    screen.add_element(Box::new(setting_button(
        12,
        46,
        SINGLE,
        MekanismLang::SorterSingleItemDescription,
        GuiInteraction::SingleItemButton,
        pos,
    )));
    screen.add_element(Box::new(setting_button(
        12,
        76,
        ROUND_ROBIN,
        MekanismLang::SorterRoundRobinDescription,
        GuiInteraction::RoundRobinButton,
        pos,
    )));
    screen.add_element(Box::new(setting_button(
        12,
        106,
        AUTO_EJECT,
        MekanismLang::SorterAutoEjectDescription,
        GuiInteraction::AutoEjectButton,
        pos,
    )));
    let default_color = color(values);
    let step_up = Arc::clone(&default_color);
    let step_down = Arc::clone(&default_color);
    screen.add_element(Box::new(ColorButton::new(
        Rect::new(13, 137, 16, 16),
        default_color,
        move |host, click| {
            // A shift press clears the colour (`-1`); a plain one steps to the next
            // (`TransporterUtils.increment`).
            let extra = if click.has_shift_down() {
                -1
            } else {
                get_color_index(increment(step_up()))
            };
            send(host, pos, GuiInteraction::ChangeColor, extra)
        },
        Some(Box::new(move |host, _click| {
            // A right press steps back (`TransporterUtils.decrement`).
            send(
                host,
                pos,
                GuiInteraction::ChangeColor,
                get_color_index(decrement(step_down())),
            )
        })),
    )));

    // `drawForegroundText`: the filter count, then each setting's name and its OnOff state,
    // scaled 0.8 and scrolling inside the left screen (`drawScreenText`).
    let count = {
        let values = values.clone();
        Arc::new(move || filter_count(&values))
    };
    let single = flag(values, "single_item");
    let round_robin = flag(values, "round_robin");
    let auto_eject = flag(values, "auto_eject");
    screen.root_mut().text_mut().extra = Some(Box::new(move |draw, time| {
        let mut line = |text: &Text, x: i32, y: i32| {
            text::draw_scaled_scrolling_string(
                draw,
                text,
                LEFT_SCREEN[0] + x,
                LEFT_SCREEN[1] + y,
                TextAlignment::Left,
                text::TEXT_SCREEN,
                LEFT_SCREEN[2] - x,
                12,
                5,
                false,
                0.8,
                time,
            );
        };
        line(
            &MekanismLang::FilterCount.translate_args(&[TextArg::from(format_int(count() as i64))]),
            0,
            4,
        );
        line(&MekanismLang::SorterSingleItem.translate(), 0, 19);
        line(&OnOff::of(single()).text_component(), 14, 32);
        line(&MekanismLang::SorterRoundRobin.translate(), 0, 49);
        line(&OnOff::of(round_robin()).text_component(), 14, 62);
        line(&MekanismLang::SorterAutoEject.translate(), 0, 79);
        line(&OnOff::of(auto_eject()).text_component(), 14, 92);
        line(&MekanismLang::SorterDefault.translate(), 0, 109);
    }));
}

/// One of the three settings buttons (`new MekanismImageButton(this, x, y, 14, rl(sprite), …)`),
/// which sends `interaction` for the sorter at `pos`.
fn setting_button(
    x: i32,
    y: i32,
    sprite: &'static str,
    description: MekanismLang,
    interaction: GuiInteraction,
    pos: BlockPos,
) -> MekanismImageButton {
    MekanismImageButton::square(x, y, 14, sprite, move |host, _click| {
        send(host, pos, interaction, 0)
    })
    .map_base(|base| {
        base.set_tooltip_source(Box::new(move || {
            Some(Tooltip::line(description.translate()))
        }))
    })
}

/// `PacketUtils.sendToServer(new PacketGuiInteract(interaction, tile, extra))`.
fn send(host: &mut dyn ClientHost, pos: BlockPos, interaction: GuiInteraction, extra: i32) -> bool {
    mekanism_gui::packets::send_gui_interaction(host, pos, interaction, extra)
}

/// The opening's filter list (`filterManager.getFilters()`), or none before it arrives.
fn filters(values: &MenuValues) -> Vec<FilterValue> {
    values
        .payload::<Vec<FilterValue>>(FILTERS_PAYLOAD)
        .unwrap_or_default()
}

/// One of the sorter's two-state settings as the menu last sent it; `false` until it arrives.
fn flag(values: &MenuValues, name: &'static str) -> Arc<dyn Fn() -> bool + Send + Sync> {
    let values = values.clone();
    Arc::new(move || matches!(values.extra_field::<bool>(name), MenuField::Value(true)))
}

fn single_item(values: &MenuValues) -> bool {
    matches!(
        values.extra_field::<bool>("single_item"),
        MenuField::Value(true)
    )
}

/// `tile.color` as the menu last sent it (`TransporterUtils.getColorIndex`, `-1` for none).
fn color(values: &MenuValues) -> Arc<dyn Fn() -> Option<EnumColor> + Send + Sync> {
    let values = values.clone();
    Arc::new(move || match values.extra_field::<i32>("color") {
        MenuField::Value(index) => mekanism_util::transporter::read_color(index),
        MenuField::Absent | MenuField::Unavailable => None,
    })
}

/// How many filters the list holds (`filterManager.count`), read from the opening's values.
pub fn filter_count(values: &MenuValues) -> usize {
    filters(values).len()
}

/// The filter list as D4's list reads it: the menu's `filters` payload for the count and the
/// rows, and the editors for a row's press.
struct FilterList {
    values: MenuValues,
    queue: WindowQueue,
    pos: BlockPos,
    width: i32,
    /// The sorter's single-item mode, read when the screen was built: the size-mode toggle's
    /// tooltip and red warning line depend on it (`GuiSorterFilterHelper.isSingleItem`).
    single_item: bool,
    menu: Option<MenuRef>,
}

impl FilterListSource for FilterList {
    fn filter_count(&self) -> i32 {
        filter_count(&self.values) as i32
    }

    /// `MovableFilterButton`'s view of the filter at `index`: its enabled flag, its family's
    /// tint, whether it names anything, and its colour on the 0.7-scaled second line
    /// (`FilterButton.renderForeground`'s `SorterFilter` arm). An item filter's stack and
    /// hover name need a host, which a row's read has none of (`docs/gaps/port-w22.md`).
    fn row(&self, index: usize) -> Option<FilterRowData> {
        let list = filters(&self.values);
        let filter = list.get(index)?;
        let (family, has_filter, text) = match filter {
            FilterValue::SorterItemStack { item, .. } => (
                FilterFamily::ItemStack,
                item.as_str() != "minecraft:air",
                item.as_str(),
            ),
            FilterValue::SorterTag { tag_name, .. } => {
                (FilterFamily::Tag, !tag_name.is_empty(), tag_name.as_str())
            }
            FilterValue::SorterModId { mod_id, .. } => {
                (FilterFamily::ModId, !mod_id.is_empty(), mod_id.as_str())
            }
            _ => return None,
        };
        Some(FilterRowData {
            id: index as u64,
            enabled: filter.is_enabled(),
            has_filter,
            family,
            descriptor: Some(Text::literal(text)),
            secondary: Some(color_name(filter)),
            stacks: Vec::new(),
        })
    }

    /// `GuiLogisticalSorter.onClick`: the filter's editor, over a draft of it.
    fn open_filter(&self, index: usize) {
        if let Some(filter) = filters(&self.values).get(index) {
            self.open(filter.clone(), false);
        }
    }
}

impl FilterList {
    /// `GuiSorterFilerSelect`: the chooser, whose entries open a new filter's editor.
    fn open_chooser(self: &Arc<Self>) {
        let list = Arc::clone(self);
        let closed = Arc::new(AtomicBool::new(false));
        let chosen = Arc::clone(&closed);
        let spec = filter_select_with(
            self.width,
            &SORTER_FILTER_ENTRIES,
            WindowType::Unspecified,
            move |host, filter| match filter_value(host, &filter) {
                Ok(value) => {
                    list.open(value, true);
                    chosen.store(true, Ordering::Relaxed);
                    true
                }
                Err(error) => {
                    log::error!("mekanism: sorter filter editor at {:?}: {error}", list.pos);
                    false
                }
            },
        );
        self.queue
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(close_on_action(spec, closed));
    }

    fn open(&self, filter: FilterValue, is_new: bool) {
        let Some(spec) = editor(
            self.width,
            self.pos,
            self.menu,
            filter,
            is_new,
            self.single_item,
        ) else {
            return;
        };
        self.queue
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .push(spec);
    }
}

/// The colour line of a sorter filter's row: `color.getName()`, or "none"
/// (`FilterButton.renderForeground`).
fn color_name(filter: &FilterValue) -> Text {
    match settings(filter).color {
        Some(color) => color.name(),
        None => MekanismLang::None.translate(),
    }
}

/// The sorter fields every one of the three filter kinds carries (`SorterFilter`).
struct Settings {
    enabled: bool,
    color: Option<EnumColor>,
    allow_default: bool,
    size_mode: bool,
    min: i32,
    max: i32,
}

fn settings(filter: &FilterValue) -> Settings {
    match filter {
        FilterValue::SorterItemStack {
            enabled,
            allow_default,
            size_mode,
            min,
            max,
            color,
            ..
        }
        | FilterValue::SorterModId {
            enabled,
            allow_default,
            size_mode,
            min,
            max,
            color,
            ..
        }
        | FilterValue::SorterTag {
            enabled,
            allow_default,
            size_mode,
            min,
            max,
            color,
            ..
        } => Settings {
            enabled: *enabled,
            color: *color,
            allow_default: *allow_default,
            size_mode: *size_mode,
            min: *min,
            max: *max,
        },
        _ => Settings {
            enabled: true,
            color: None,
            allow_default: false,
            size_mode: false,
            min: 0,
            max: 0,
        },
    }
}

/// Writes the size range back (`guiFilter.filter.min = min; … .max = max`).
fn set_range(filter: &mut FilterValue, min: i32, max: i32) {
    match filter {
        FilterValue::SorterItemStack {
            min: at, max: top, ..
        }
        | FilterValue::SorterModId {
            min: at, max: top, ..
        }
        | FilterValue::SorterTag {
            min: at, max: top, ..
        } => {
            *at = min;
            *top = max;
        }
        _ => {}
    }
}

/// One of the sorter's three editors (`GuiSorter*Filter.create`/`.edit`) over a draft of
/// `filter`: the filter window kit's frame with the sorter's controls, which write the draft.
/// `None` for a value that is not a sorter filter.
///
/// A save runs `validateAndSaveSorterFilter`: the filter must name something, the two size
/// fields must hold a range within vanilla's stack size, and the draft then leaves as
/// `PacketNewFilter` or `PacketEditFilter`. A failed check puts its message on the status line,
/// where it stays until the window closes (Java clears it after five seconds; this window has
/// no ticker, `docs/gaps/port-p21.md`).
#[allow(clippy::too_many_arguments)]
fn editor(
    width: i32,
    pos: BlockPos,
    menu: Option<MenuRef>,
    filter: FilterValue,
    is_new: bool,
    single_item: bool,
) -> Option<WindowSpec> {
    let kind = match filter {
        FilterValue::SorterItemStack { .. } => FilterKind::SorterItemStack,
        FilterValue::SorterModId { .. } => FilterKind::SorterModId,
        FilterValue::SorterTag { .. } => FilterKind::SorterTag,
        _ => return None,
    };
    let initial = settings(&filter);
    let draft = Arc::new(Mutex::new(filter.clone()));
    let color = Arc::new(Mutex::new(initial.color));
    let allow_default = Arc::new(Mutex::new(initial.allow_default));
    let size_mode = Arc::new(Mutex::new(initial.size_mode));
    let fuzzy = Arc::new(Mutex::new(matches!(
        filter,
        FilterValue::SorterItemStack {
            fuzzy_mode: true,
            ..
        }
    )));
    let range = Arc::new(Mutex::new((
        initial.min.to_string(),
        initial.max.to_string(),
    )));
    let item: Arc<Mutex<Option<ItemKey>>> = Arc::default();
    let closed = Arc::new(AtomicBool::new(false));
    let status = Arc::new(Mutex::new(status_ok()));

    let mut children = FilterChildren::empty();
    children.text = match &filter {
        FilterValue::SorterTag { tag_name, .. } => Some(tag_name.clone()),
        FilterValue::SorterModId { mod_id, .. } => Some(mod_id.clone()),
        _ => None,
    };
    if kind == FilterKind::SorterItemStack {
        // `getHandleClickSlot(NOT_EMPTY, this::setFilterStack)`: the slot takes the carried
        // stack's item.
        let slot_item = Arc::clone(&item);
        let slot_draft = Arc::clone(&draft);
        children.on_slot = Some(Box::new(move |host, _click, _| {
            let Some(stack) = menu.and_then(|menu| menu.carried(host)).flatten() else {
                return false;
            };
            let Some(name) = stack.item().id(host) else {
                return false;
            };
            let Ok(id) = Identifier::parse(name) else {
                return false;
            };
            if let FilterValue::SorterItemStack { item: at, .. } = &mut *slot_draft
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
            {
                *at = id;
            }
            *slot_item
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()) = Some(stack.item());
            true
        }));
        let item = Arc::clone(&item);
        children.stacks = Box::new(move || {
            item.lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .iter()
                .copied()
                .map(ItemStack::of)
                .collect()
        });
    }
    let sorter_extras = SorterExtras {
        color: {
            let color = Arc::clone(&color);
            Arc::new(move || *color.lock().unwrap_or_else(|poison| poison.into_inner()))
        },
        on_color: {
            let draft = Arc::clone(&draft);
            let color = Arc::clone(&color);
            Box::new(move |_, click| {
                // `event.hasShiftDown() ? null : TransporterUtils.increment(filter.color)`.
                let next = if click.has_shift_down() {
                    None
                } else {
                    increment(*color.lock().unwrap_or_else(|poison| poison.into_inner()))
                };
                *color.lock().unwrap_or_else(|poison| poison.into_inner()) = next;
                write_color(&draft, next);
                true
            })
        },
        on_color_right: {
            let draft = Arc::clone(&draft);
            let color = Arc::clone(&color);
            Box::new(move |_, _| {
                let next = decrement(*color.lock().unwrap_or_else(|poison| poison.into_inner()));
                *color.lock().unwrap_or_else(|poison| poison.into_inner()) = next;
                write_color(&draft, next);
                true
            })
        },
        allow_default: {
            let allow_default = Arc::clone(&allow_default);
            Arc::new(move || {
                *allow_default
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
            })
        },
        on_toggle_default: {
            let draft = Arc::clone(&draft);
            let allow_default = Arc::clone(&allow_default);
            Box::new(move |_, _| {
                let next = !*allow_default
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                *allow_default
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner()) = next;
                write_flag(&draft, Flag::AllowDefault, next);
                true
            })
        },
        min: initial.min,
        max: initial.max,
        on_range: {
            let range = Arc::clone(&range);
            Box::new(move |min, max| {
                *range.lock().unwrap_or_else(|poison| poison.into_inner()) =
                    (min.to_owned(), max.to_owned());
            })
        },
        size_mode: {
            let size_mode = Arc::clone(&size_mode);
            Arc::new(move || {
                *size_mode
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
            })
        },
        on_toggle_size_mode: {
            let draft = Arc::clone(&draft);
            let size_mode = Arc::clone(&size_mode);
            Box::new(move |_, _| {
                let next = !*size_mode
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                *size_mode
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner()) = next;
                write_flag(&draft, Flag::SizeMode, next);
                true
            })
        },
        single_item: Arc::new(move || single_item),
        enabled: {
            let draft = Arc::clone(&draft);
            Arc::new(move || {
                settings(&draft.lock().unwrap_or_else(|poison| poison.into_inner())).enabled
            })
        },
    };
    // `GuiSorterItemStackFilter.init` adds the fuzzy toggle after the sorter's controls; the
    // tag and mod-id editors have the sorter's alone.
    children.extras = if kind == FilterKind::SorterItemStack {
        FilterExtras::fuzzy(FuzzyExtras {
            fuzzy_mode: {
                let fuzzy = Arc::clone(&fuzzy);
                Arc::new(move || *fuzzy.lock().unwrap_or_else(|poison| poison.into_inner()))
            },
            on_toggle_fuzzy: {
                let draft = Arc::clone(&draft);
                let fuzzy = Arc::clone(&fuzzy);
                Box::new(move |_, _| {
                    let next = !*fuzzy.lock().unwrap_or_else(|poison| poison.into_inner());
                    *fuzzy.lock().unwrap_or_else(|poison| poison.into_inner()) = next;
                    if let FilterValue::SorterItemStack { fuzzy_mode, .. } =
                        &mut *draft.lock().unwrap_or_else(|poison| poison.into_inner())
                    {
                        *fuzzy_mode = next;
                    }
                    true
                })
            },
        })
        .with_sorter(sorter_extras)
    } else {
        FilterExtras::sorter(sorter_extras)
    };

    // The cancel (a new filter) closes the window; an edited filter's delete button also sends
    // the delete form of `PacketEditFilter` (`GuiFilter.init`).
    let cancel = closed.clone();
    let mut on_cancel: CancelPress = Box::new(move |_| cancel.store(true, Ordering::Relaxed));
    if !is_new {
        let original = filter.clone();
        on_cancel = Box::new(move |host| match edit_filter_channel() {
            Some(channel) => {
                if let Err(error) = channel.send(host, &EditFilter::delete(pos, original.clone())) {
                    log::error!("mekanism: could not delete a sorter filter at {pos:?}: {error:?}");
                }
            }
            None => log::debug!("edit_filter payload is not registered; the delete is local"),
        });
    }
    children.on_cancel = on_cancel;

    children.on_save = {
        let draft = Arc::clone(&draft);
        let range = Arc::clone(&range);
        let status = Arc::clone(&status);
        let closed = Arc::clone(&closed);
        let original = filter.clone();
        Box::new(move |host, text| {
            let fail = |reason: FilterSaveError| {
                *status.lock().unwrap_or_else(|poison| poison.into_inner()) =
                    Text::translate(reason.lang_key(), Vec::new());
            };
            let mut edited = draft
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .clone();
            // The text fields write their kind's name; an item filter must name an item.
            let missing = match &mut edited {
                FilterValue::SorterTag { tag_name, .. } => {
                    if text.is_empty() {
                        Some(FilterSaveError::NoTag)
                    } else {
                        *tag_name = text.to_owned();
                        None
                    }
                }
                FilterValue::SorterModId { mod_id, .. } => {
                    if text.is_empty() {
                        Some(FilterSaveError::NoModId)
                    } else {
                        *mod_id = text.to_owned();
                        None
                    }
                }
                FilterValue::SorterItemStack { item, .. } => {
                    (item.as_str() == "minecraft:air").then_some(FilterSaveError::NoItem)
                }
                _ => Some(FilterSaveError::NoItem),
            };
            if let Some(reason) = missing {
                fail(reason);
                return;
            }
            // `validateAndSaveSorterFilter`: both fields filled, the maximum at least the
            // minimum and at most `Item.ABSOLUTE_MAX_STACK_SIZE`.
            let (min, max) = match validate_sorter_range(
                &range
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .clone()
                    .0,
                &range
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .clone()
                    .1,
            ) {
                Ok(range) => range,
                Err(reason) => {
                    fail(reason);
                    return;
                }
            };
            set_range(&mut edited, min, max);
            let sent = if is_new {
                new_filter_channel().map(|channel| {
                    channel
                        .send(
                            host,
                            &NewFilter {
                                pos,
                                filter: edited,
                            },
                        )
                        .inspect_err(|error| {
                            log::error!(
                                "mekanism: could not send a new sorter filter at {pos:?}: {error:?}"
                            )
                        })
                })
            } else {
                edit_filter_channel().map(|channel| {
                    channel
                        .send(
                            host,
                            &EditFilter {
                                pos,
                                filter: original.clone(),
                                edited: Some(edited),
                            },
                        )
                        .inspect_err(|error| {
                            log::error!("mekanism: could not send an edited sorter filter at {pos:?}: {error:?}")
                        })
                })
            };
            match sent {
                Some(Ok(_)) => {
                    closed.store(true, Ordering::Relaxed);
                }
                // A refused send was logged above; the window stays open for another try.
                Some(Err(_)) => {}
                None => log::debug!("filter payloads are not registered; the save is local"),
            }
        })
    };

    let window = FilterWindow::new(
        kind,
        Text::translate(kind.label_key(), Vec::new()),
        is_new,
        width,
    );
    let spec = window.spec(WindowType::Unspecified, children);
    let spec = live_status(spec, Arc::clone(&status));
    Some(close_on_action(spec, closed))
}

/// A `SorterFilter` boolean the editor's toggles write.
enum Flag {
    AllowDefault,
    SizeMode,
}

fn write_color(draft: &Mutex<FilterValue>, color: Option<EnumColor>) {
    let mut draft = draft.lock().unwrap_or_else(|poison| poison.into_inner());
    match &mut *draft {
        FilterValue::SorterItemStack { color: at, .. }
        | FilterValue::SorterModId { color: at, .. }
        | FilterValue::SorterTag { color: at, .. } => *at = color,
        _ => {}
    }
}

fn write_flag(draft: &Mutex<FilterValue>, flag: Flag, value: bool) {
    let mut draft = draft.lock().unwrap_or_else(|poison| poison.into_inner());
    match (&mut *draft, flag) {
        (FilterValue::SorterItemStack { allow_default, .. }, Flag::AllowDefault)
        | (FilterValue::SorterModId { allow_default, .. }, Flag::AllowDefault)
        | (FilterValue::SorterTag { allow_default, .. }, Flag::AllowDefault) => {
            *allow_default = value
        }
        (FilterValue::SorterItemStack { size_mode, .. }, Flag::SizeMode)
        | (FilterValue::SorterModId { size_mode, .. }, Flag::SizeMode)
        | (FilterValue::SorterTag { size_mode, .. }, Flag::SizeMode) => *size_mode = value,
        _ => {}
    }
}

/// Gives the window's inner screen a status line that reads a shared value, so a failed save
/// can put its message there (`GuiFilter.filterSaveFailed`).
fn live_status(mut spec: WindowSpec, status: Arc<Mutex<Text>>) -> WindowSpec {
    // Checked before the child is taken out, so a first child of another kind stays as it was.
    if let Some(child) = spec.children.first_mut()
        && as_any(child.as_ref()).is::<InnerScreen>()
        && let Ok(inner) = (std::mem::replace(child, Box::new(InnerScreen::new(0, 0, 0, 0)))
            as Box<dyn std::any::Any>)
            .downcast::<InnerScreen>()
    {
        *child = Box::new((*inner).text({
            move || {
                vec![Text::translate(
                    "status.mekanism.format",
                    vec![
                        status
                            .lock()
                            .unwrap_or_else(|poison| poison.into_inner())
                            .clone(),
                    ],
                )]
            }
        }));
    }
    spec
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{elements, labels, screen_for};
    use mekanism_tile::menu_data::SlotSource;

    /// The sorter's menu layout, shared with the server's tile.
    fn plan() -> MenuPlan {
        sorter_menu_plan()
    }

    /// An opening's values with no data yet: every field is unavailable until a slot delivers.
    fn values() -> MenuValues {
        MenuValues::new(plan(), Arc::new(|_: usize| None) as SlotSource)
    }

    #[test]
    fn the_sorter_lists_four_filters_under_java_s_holder_and_settings() {
        // `GuiFilterHolder.addGuiElements`: the 85 by 140 inner screen at (9, 17), the list's
        // holder at (95, 17) 158 by 118, the button's holder at (95, 135) 158 by 22, the 14 by
        // 140 scroll bar at (253, 17) and four 156 by 29 rows from (96, 18), 29 apart.
        // `GuiLogisticalSorter.addGuiElements`: the slot at (12, 136), the 156 by 20 new-filter
        // button at (96, 136), the three 14-pixel buttons at (12, 46), (12, 76) and (12, 106),
        // and the 16 by 16 colour button at (13, 137).
        let mut screen = screen_for("mekanism:logistical_sorter");
        logistical_sorter(&mut screen, BlockPos::new(0, 64, 0), &values());
        let rows = (0..4)
            .map(|index| ("movable_filter_button", [96, 18 + 29 * index, 156, 29]))
            .collect::<Vec<_>>();
        let mut expected = vec![
            ("inner_screen", [9, 17, 85, 140]),
            ("element_holder", [95, 17, 158, 118]),
            ("element_holder", [95, 135, 158, 22]),
            ("scroll_bar", [253, 17, 14, 140]),
        ];
        expected.extend(rows);
        expected.extend([
            ("gui_slot", [12, 136, 18, 18]),
            ("translation_button", [96, 136, 156, 20]),
            ("image_button", [12, 46, 14, 14]),
            ("image_button", [12, 76, 14, 14]),
            ("image_button", [12, 106, 14, 14]),
            ("color_button", [13, 137, 16, 16]),
        ]);
        assert_eq!(elements(&screen), expected);
        // `GuiFilterHolder`: 100 wider, 88 taller, `inventoryLabelX += 50`; on a 254-tall panel.
        let frame = screen.frame();
        assert_eq!([frame.image_width, frame.image_height], [276, 254]);
        assert_eq!(labels(&screen).2, [58, 160]);
    }

    #[test]
    fn the_menu_carries_the_sorters_four_settings_after_the_base_values() {
        // `TileEntityMekanism.java:932-936` tracks the redstone set, the port adds `getActive`,
        // and `TileEntityLogisticalSorter.java:379-383` the three flags and the colour's index
        // (`TransporterUtils.getColorIndex`). The filter list (`:384`) is a payload: one
        // property index and no slot.
        let plan = plan();
        let names: Vec<&str> = plan.extras.iter().map(|extra| extra.name).collect();
        assert_eq!(names, ["auto_eject", "round_robin", "single_item", "color"]);
        assert_eq!(plan.redstone.map(|slots| slots.mode), Some(0));
        // The redstone set holds slots 0 to 2 and `getActive` slot 3, so the settings start
        // at 4: the colour is slot 7 and the list is eight slots wide.
        assert_eq!(plan.active, Some(3));
        assert_eq!(plan.extra("color").map(|extra| extra.slot), Some(7));
        assert_eq!(plan.width(), 8);
        assert_eq!(plan.payloads.len(), 1);
        assert_eq!(plan.payloads[0].property, 8);

        // The opening's slots, as the server wrote them: single item on, the colour aqua
        // (`EnumColor.AQUA` is the twelfth value, `EnumColor.java:26-43`).
        let delivered = MenuValues::new(
            plan,
            Arc::new(|slot: usize| {
                (slot == 6 || slot == 7).then_some(if slot == 6 { 1 } else { 11 })
            }),
        );
        assert!(single_item(&delivered));
        assert!(!flag(&delivered, "auto_eject")());
        assert_eq!(color(&delivered)(), Some(EnumColor::Aqua));
        // Before the colour arrives there is none to show.
        assert_eq!(color(&values())(), None);
        assert!(!single_item(&values()));
    }

    #[test]
    fn a_row_shows_a_sorter_filters_enabled_flag_family_and_colour() {
        // `FilterButton.renderForeground`: an item filter is indigo, a tag filter bright green and
        // a mod-id filter red; the second line is the filter's colour or "none"; the descriptor is
        // the tag or the mod id. An item filter with `minecraft:air` names nothing.
        let stone = FilterValue::SorterItemStack {
            enabled: true,
            allow_default: false,
            size_mode: false,
            min: 1,
            max: 8,
            color: Some(EnumColor::BrightGreen),
            item: Identifier::parse("minecraft:stone").unwrap(),
            fuzzy_mode: false,
        };
        let air = FilterValue::SorterItemStack {
            enabled: true,
            allow_default: false,
            size_mode: false,
            min: 1,
            max: 8,
            color: None,
            item: Identifier::parse("minecraft:air").unwrap(),
            fuzzy_mode: false,
        };
        let tag = FilterValue::SorterTag {
            enabled: false,
            allow_default: true,
            size_mode: false,
            min: 1,
            max: 64,
            color: None,
            tag_name: "c:ingots".to_owned(),
        };
        for (filter, family, enabled, has_filter, secondary) in [
            (
                &stone,
                FilterFamily::ItemStack,
                true,
                true,
                Some(EnumColor::BrightGreen.name()),
            ),
            (
                &air,
                FilterFamily::ItemStack,
                true,
                false,
                Some(MekanismLang::None.translate()),
            ),
            (
                &tag,
                FilterFamily::Tag,
                false,
                true,
                Some(MekanismLang::None.translate()),
            ),
        ] {
            let list = list_holding(filter);
            assert_eq!(list.filter_count(), 1);
            let row = list.row(0).expect("a sorter filter has a row");
            assert_eq!(row.family, family);
            assert_eq!((row.enabled, row.has_filter), (enabled, has_filter));
            assert_eq!(row.secondary, secondary);
            assert!(list.row(1).is_none(), "past the list's end");
        }
        assert_eq!(
            list_holding(&tag).row(0).unwrap().descriptor,
            Some(Text::literal("c:ingots"))
        );
        assert_eq!(
            list_holding(&stone).row(0).unwrap().descriptor,
            Some(Text::literal("minecraft:stone"))
        );
    }

    /// A list whose opening carries exactly `filter`, in the payload the plan gives it.
    fn list_holding(filter: &FilterValue) -> FilterList {
        let plan = plan();
        let property = plan.payloads[0].property;
        let filter = filter.clone();
        let values = MenuValues::with_payloads(
            plan,
            Arc::new(|_: usize| None) as SlotSource,
            Arc::new(move |at: i32| {
                (at == property).then(|| {
                    let mut writer = mod_api::wire::Writer::new();
                    writer.put(&vec![filter.clone()]);
                    writer.into_bytes()
                })
            }),
        );
        FilterList {
            values,
            queue: Arc::default(),
            pos: BlockPos::new(0, 64, 0),
            width: 276,
            single_item: false,
            menu: None,
        }
    }

    #[test]
    fn an_empty_or_inverted_size_range_is_refused_with_mekanisms_message() {
        // `validateAndSaveSorterFilter` and `GuiFilter.java:171-190`: both fields filled, the
        // maximum at least the minimum and at most 64.
        assert_eq!(validate_sorter_range("1", "64"), Ok((1, 64)));
        assert_eq!(
            validate_sorter_range("5", "3"),
            Err(FilterSaveError::MaxLessThanMin)
        );
        assert_eq!(
            validate_sorter_range("", "4"),
            Err(FilterSaveError::SizeMissing)
        );
        assert_eq!(
            validate_sorter_range("1", "65"),
            Err(FilterSaveError::OverSized)
        );
    }
}
