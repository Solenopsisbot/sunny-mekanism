// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The QIO filter chooser and editors (`GuiQIOFilterHelper`, `GuiQIOFilterSelect`,
//! `GuiQIOItemStackFilter`, `GuiQIOTagFilter`, `GuiQIOModIDFilter`).

use super::{
    FilterChildren, FilterExtras, FilterKind, FilterWindow, FuzzyExtras, QIO_FILTER_ENTRIES,
    close_on_action, filter_select_with,
};
use crate::element::SlotClick;
use crate::window::WindowSpec;
use mekanism_content::filter::{Filter, FilterKind as ContentFilter};
use mekanism_menus::selected_window::WindowType;
use mekanism_network::to_server::filter::{NewFilter, new_filter_channel};
use mod_api::{BlockPos, ItemKey, ItemResource, ItemStack, MenuRef, Text};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

/// Opens the QIO filter chooser (`GuiQIOFilterSelect`) and queues the chosen filter editor
/// (`GuiQIOItemStackFilter`, `GuiQIOTagFilter`, or `GuiQIOModIDFilter`) when an entry is clicked.
pub fn chooser(
    width: i32,
    pos: BlockPos,
    menu: Option<MenuRef>,
    mut open: impl FnMut(WindowSpec) + Send + 'static,
) -> WindowSpec {
    let closed = Arc::new(AtomicBool::default());
    let chosen = closed.clone();
    let spec = filter_select_with(
        width,
        &QIO_FILTER_ENTRIES,
        WindowType::Unspecified,
        move |_, filter| {
            let Some(entry) = QIO_FILTER_ENTRIES
                .iter()
                .find(|entry| entry.kind.filter_type() == filter.filter_type())
            else {
                return false;
            };
            open(editor(width, pos, menu, entry.kind, filter));
            chosen.store(true, Ordering::Relaxed);
            true
        },
    );
    close_on_action(spec, closed)
}

type ItemField = Arc<Mutex<Option<ItemKey>>>;

fn item_click(menu: Option<MenuRef>, field: ItemField) -> SlotClick {
    Box::new(move |host, click, _| {
        let item = if click.has_shift_down() {
            None
        } else {
            let Some(stack) = menu.and_then(|m| m.carried(host)).flatten() else {
                return false;
            };
            Some(stack.item())
        };
        *field.lock().expect("qio item field poisoned") = item;
        true
    })
}

/// Builds a QIO filter editor window (`GuiQIOFilterHelper`).
pub fn editor(
    width: i32,
    pos: BlockPos,
    menu: Option<MenuRef>,
    kind: FilterKind,
    mut filter: ContentFilter,
) -> WindowSpec {
    let input: ItemField = Default::default();
    let fuzzy = Arc::new(AtomicBool::new(false));
    let closed = Arc::new(AtomicBool::default());
    let mut children = FilterChildren::empty();

    if kind == FilterKind::QioItemStack {
        children.on_slot = Some(item_click(menu, input.clone()));
        let input_display = input.clone();
        children.stacks = Box::new(move || {
            input_display
                .lock()
                .expect("qio item field poisoned")
                .iter()
                .copied()
                .map(ItemStack::of)
                .collect()
        });
        let fuzzy_read = fuzzy.clone();
        let fuzzy_toggle = fuzzy.clone();
        children.extras = FilterExtras::fuzzy(FuzzyExtras {
            fuzzy_mode: Arc::new(move || fuzzy_read.load(Ordering::Relaxed)),
            on_toggle_fuzzy: Box::new(move |_, _| {
                fuzzy_toggle.fetch_xor(true, Ordering::Relaxed);
                true
            }),
        });
    }

    let cancel = closed.clone();
    children.on_cancel = Box::new(move |_| cancel.store(true, Ordering::Relaxed));
    let saved = closed.clone();
    children.on_save = Box::new(move |host, text| {
        match &mut filter {
            ContentFilter::QioItemStack(f) => {
                f.item_type = input
                    .lock()
                    .expect("qio item field poisoned")
                    .map(|item| ItemResource::of(&ItemStack::of(item)));
                f.fuzzy_mode = fuzzy.load(Ordering::Relaxed);
            }
            ContentFilter::QioTag(f) => {
                f.tag_name = text.to_owned();
            }
            ContentFilter::QioModId(f) => {
                f.mod_id = text.to_owned();
            }
            _ => return,
        }
        if filter.has_filter()
            && let Some(channel) = new_filter_channel()
        {
            // `GuiFilter.java:212-214`: send the complete filter to the server and close.
            let wire = match mekanism_network::filter::filter_value(host, &filter) {
                Ok(wire) => wire,
                Err(error) => {
                    log::error!("mekanism: new qio filter at {pos:?}: {error}");
                    return;
                }
            };
            let packet = NewFilter { pos, filter: wire };
            match channel.send(host, &packet) {
                Ok(_) => saved.store(true, Ordering::Relaxed),
                Err(error) => {
                    log::error!("mekanism: failed to send new qio filter at {pos:?}: {error:?}");
                }
            }
        }
    });

    let window = FilterWindow::new(
        kind,
        Text::translate(kind.label_key(), Vec::new()),
        true,
        width,
    );
    close_on_action(window.spec(WindowType::Unspecified, children), closed)
}
