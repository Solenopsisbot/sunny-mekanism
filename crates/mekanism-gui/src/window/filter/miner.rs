// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The digital miner's create-filter chooser and editable filter.

use super::{
    FilterChildren, FilterExtras, FilterKind, FilterWindow, MINER_FILTER_ENTRIES, MinerExtras,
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

/// Queue the selected editor after the chooser closes, so both can use Java's UNSPECIFIED window.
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
        &MINER_FILTER_ENTRIES,
        WindowType::Unspecified,
        move |_, filter| {
            let Some(entry) = MINER_FILTER_ENTRIES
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

fn block_click(menu: Option<MenuRef>, field: ItemField) -> SlotClick {
    Box::new(move |host, click, _| {
        let item = if click.has_shift_down() {
            None
        } else {
            let Some(stack) = menu.and_then(|m| m.carried(host)).flatten() else {
                return false;
            };
            if host.item_block(stack.item()).is_none() {
                return false;
            }
            Some(stack.item())
        };
        *field.lock().expect("miner item field poisoned") = item;
        true
    })
}

fn editor(
    width: i32,
    pos: BlockPos,
    menu: Option<MenuRef>,
    kind: FilterKind,
    mut filter: ContentFilter,
) -> WindowSpec {
    let input: ItemField = Default::default();
    let replacement: ItemField = Default::default();
    let required = Arc::new(AtomicBool::default());
    let closed = Arc::new(AtomicBool::default());
    let mut children = FilterChildren::empty();
    if kind == FilterKind::MinerItemStack {
        children.on_slot = Some(block_click(menu, input.clone()));
        let input = input.clone();
        children.stacks = Box::new(move || {
            input
                .lock()
                .expect("miner item field poisoned")
                .iter()
                .copied()
                .map(ItemStack::of)
                .collect()
        });
    }
    let display = replacement.clone();
    let dropped = replacement.clone();
    let requires = required.clone();
    let toggle = required.clone();
    children.extras = FilterExtras::miner(MinerExtras {
        replace_target: Box::new(move || {
            display
                .lock()
                .expect("miner item field poisoned")
                .map(ItemStack::of)
        }),
        on_replace_slot: block_click(menu, replacement.clone()),
        on_replace_drop: Box::new(move |_, item| {
            *dropped.lock().expect("miner item field poisoned") = Some(item)
        }),
        requires_replacement: Arc::new(move || requires.load(Ordering::Relaxed)),
        on_toggle_replacement: Box::new(move |_, _| {
            toggle.fetch_xor(true, Ordering::Relaxed);
            true
        }),
    });
    let cancel = closed.clone();
    children.on_cancel = Box::new(move |_| cancel.store(true, Ordering::Relaxed));
    let saved = closed.clone();
    children.on_save = Box::new(move |host, text| {
        let resource = |item| ItemResource::of(&ItemStack::of(item));
        let miner = match &mut filter {
            ContentFilter::MinerItemStack(f) => {
                f.item_type = input
                    .lock()
                    .expect("miner item field poisoned")
                    .map(resource);
                &mut f.miner
            }
            ContentFilter::MinerTag(f) => {
                f.tag_name = text.to_owned();
                &mut f.miner
            }
            ContentFilter::MinerModId(f) => {
                f.mod_id = text.to_owned();
                &mut f.miner
            }
            _ => return,
        };
        miner.replace_target = replacement
            .lock()
            .expect("miner item field poisoned")
            .map(resource);
        miner.requires_replacement = required.load(Ordering::Relaxed);
        if filter.has_filter()
            && let Some(channel) = new_filter_channel()
        {
            // GuiFilter.java:212 sends the complete filter.
            let filter = match mekanism_network::filter::filter_value(host, &filter) {
                Ok(filter) => filter,
                Err(error) => {
                    log::error!("mekanism: new miner filter at {pos:?}: {error}");
                    return;
                }
            };
            let packet = NewFilter { pos, filter };
            match channel.send(host, &packet) {
                Ok(_) => saved.store(true, Ordering::Relaxed),
                Err(error) => {
                    log::error!("mekanism: failed to send new miner filter at {pos:?}: {error:?}");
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
