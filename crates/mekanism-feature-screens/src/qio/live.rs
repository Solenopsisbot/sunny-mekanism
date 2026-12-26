// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The screen factories read data belonging to the opening the engine gave them.

use super::{
    dashboard::{DashboardKind, add_dashboard},
    frequency::FrequencyView,
    viewer::QioViewerMenu,
};
use mekanism_config::{
    MekanismConfig,
    types::{ListSortType, SortDirection},
};
use mekanism_gui::scroll::lists::ScrollableSlot;
use mekanism_network::{
    to_client::qio::{ClientView, ViewerRow, client_view},
    to_server::qio,
};
use mekanism_screens::screen::{
    MekanismScreen,
    registry::{ElementSources, MenuData, ScreenCatalog},
};
use mod_api::{BlockPos, ClientHost, MenuOpening, MenuRef};
use std::sync::{Arc, Mutex};

pub fn register(registrar: &mut dyn mod_api::Registrar) -> Result<(), String> {
    let mut catalog = ScreenCatalog::new();
    for kind in crate::frames::feature_screens() {
        match kind.menu.as_str() {
            "mekanism:qio_dashboard" | "mekanism:portable_qio_dashboard" => {
                catalog.insert(kind.with_elements(Arc::new(dashboard)))
            }
            "mekanism:qio_drive_array" => {
                let blueprint = kind.blueprint.with_inventory([8, 84 + 40]);
                catalog.insert(
                    mekanism_screens::screen::registry::ScreenKind::new(kind.menu, blueprint)
                        .with_elements(Arc::new(drive_array)),
                );
            }
            "mekanism:qio_redstone_adapter" => {
                let blueprint = kind.blueprint.with_inventory([8, 84 + 26]);
                catalog.insert(
                    mekanism_screens::screen::registry::ScreenKind::new(kind.menu, blueprint)
                        .with_elements(Arc::new(redstone_adapter)),
                );
            }
            "mekanism:qio_frequency_select_tile" => {
                catalog.insert(kind.with_elements(Arc::new(super::frequency_select::tile)))
            }
            "mekanism:qio_frequency_select_item" => {
                catalog.insert(kind.with_elements(Arc::new(item_frequency_select)))
            }
            "mekanism:qio_importer" | "mekanism:qio_exporter" => {
                catalog.insert(kind.with_elements(Arc::new(super::filter_handler::live_filters)))
            }
            _ => {}
        }
    }
    catalog.register(registrar)
}

fn decode_frequency_stats(
    payloads: &mekanism_menus::client::MenuPayloads,
) -> mekanism_network::to_client::qio::FrequencyStats {
    let Some(bytes) = payloads.get(1) else {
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

fn drive_array(screen: &mut MekanismScreen, sources: &ElementSources) {
    let Some(tile) = sources.pos else { return };
    let payloads = sources.payloads.clone();
    super::drive_array::add_drive_array(screen, pos(tile), move || {
        decode_frequency_stats(&payloads)
            .name
            .map(mod_api::Text::literal)
    });
}

struct LiveAdapterFrequency {
    payloads: mekanism_menus::client::MenuPayloads,
}

impl FrequencyView for LiveAdapterFrequency {
    fn frequency_name(&self) -> Option<String> {
        decode_frequency_stats(&self.payloads).name
    }
    fn total_items(&self) -> i64 {
        decode_frequency_stats(&self.payloads).count
    }
    fn item_capacity(&self) -> i64 {
        decode_frequency_stats(&self.payloads).count_capacity
    }
    fn total_types(&self) -> i32 {
        decode_frequency_stats(&self.payloads).types
    }
    fn type_capacity(&self) -> i32 {
        decode_frequency_stats(&self.payloads).type_capacity
    }
}

struct LiveRedstoneAdapter {
    values: mekanism_tile::menu_data::MenuValues,
    frequency: Arc<LiveAdapterFrequency>,
}

impl super::redstone_adapter::RedstoneAdapterView for LiveRedstoneAdapter {
    fn frequency(&self) -> Arc<dyn FrequencyView> {
        Arc::clone(&self.frequency) as Arc<dyn FrequencyView>
    }
    fn inverted(&self) -> bool {
        matches!(
            self.values.extra_field::<bool>("inverted"),
            mekanism_tile::menu_data::MenuField::Value(true)
        )
    }
    fn fuzzy_mode(&self) -> mod_api::Text {
        let fuzzy = matches!(
            self.values.extra_field::<bool>("fuzzy"),
            mekanism_tile::menu_data::MenuField::Value(true)
        );
        mod_api::Text::translate(
            if fuzzy {
                "generic.mekanism.yes"
            } else {
                "generic.mekanism.no"
            },
            Vec::new(),
        )
    }
    fn item_type(&self) -> Option<mod_api::ItemStack> {
        self.values
            .payload::<Option<mod_api::ItemStack>>("item_type")
            .flatten()
    }
    fn item_name(&self) -> Option<mod_api::Text> {
        None
    }
    fn count(&self) -> i64 {
        match self.values.extra_field::<i64>("count") {
            mekanism_tile::menu_data::MenuField::Value(v) => v,
            _ => 0,
        }
    }
    fn stored_count(&self) -> i64 {
        match self.values.extra_field::<i64>("stored_count") {
            mekanism_tile::menu_data::MenuField::Value(v) => v,
            _ => 0,
        }
    }
    fn has_frequency(&self) -> bool {
        self.frequency.frequency_name().is_some()
    }
    fn set_item(&self, _stack: Option<mod_api::ItemStack>) {}
}

fn redstone_adapter(screen: &mut MekanismScreen, sources: &ElementSources) {
    use mekanism_tile::menu_data::{MenuPlan, MenuShape, MenuValues};
    let Some(tile) = sources.pos else { return };
    let data = sources.data.clone();
    let payloads = sources.payloads.clone();
    let plan = MenuPlan::of(&MenuShape {
        leading: vec![("security", 1)],
        active: true,
        extras: vec![
            ("count", 2),
            ("fuzzy", 1),
            ("inverted", 1),
            ("stored_count", 2),
        ],
        payloads: vec!["item_type"],
        ..Default::default()
    });
    let payload_src = payloads.clone();
    let values = MenuValues::with_payloads(
        plan,
        Arc::new(move |slot| data.get(slot)),
        Arc::new(move |i| payload_src.get(i as i16)),
    );
    let view = Arc::new(LiveRedstoneAdapter {
        values,
        frequency: Arc::new(LiveAdapterFrequency { payloads }),
    });
    super::redstone_adapter::add_redstone_adapter(screen, pos(tile), view);
}

struct EmptyItemFrequencyHost;

impl crate::parts::frequency_selector::FrequencyHost for EmptyItemFrequencyHost {
    fn current(&self) -> Option<crate::parts::frequency_selector::FrequencyEntry> {
        None
    }
    fn security(&self) -> mekanism_api::security::SecurityMode {
        mekanism_api::security::SecurityMode::Public
    }
    fn public(&self) -> Vec<crate::parts::frequency_selector::FrequencyEntry> {
        Vec::new()
    }
    fn trusted(&self) -> Vec<crate::parts::frequency_selector::FrequencyEntry> {
        Vec::new()
    }
    fn private(&self) -> Vec<crate::parts::frequency_selector::FrequencyEntry> {
        Vec::new()
    }
    fn set_frequency(&self, _name: &str, _mode: mekanism_api::security::SecurityMode) {}
    fn remove_frequency(&self, _name: &str, _mode: mekanism_api::security::SecurityMode) {}
    fn colour_capable(&self) -> bool {
        true
    }
}

fn item_frequency_select(screen: &mut MekanismScreen, sources: &ElementSources) {
    use mekanism_menus::container_type::ContainerTarget;
    use mekanism_network::to_server::button::ClickedItemButton;
    let hand = match ContainerTarget::read(&sources.extra) {
        Ok((ContainerTarget::Item { hand }, _)) => Some(hand),
        _ => None,
    };
    let mode = Arc::new(Mutex::new(mekanism_api::security::SecurityMode::Public));
    super::frequency_select::add_frequency_select(
        screen,
        super::frequency_select::FrequencySelectKind::Item,
        Arc::new(EmptyItemFrequencyHost),
        mode,
        move |host| {
            if let Some(hand) = hand {
                crate::packets::send_item_button(host, hand, ClickedItemButton::BackButton);
            }
        },
    );
}

pub(super) fn pos([x, y, z]: [i32; 3]) -> BlockPos {
    BlockPos::new(x, y, z)
}

fn dashboard(screen: &mut MekanismScreen, sources: &ElementSources) {
    let Some(token) = sources.opening else { return };
    let store = client_view(token);
    let kind = if let Some(tile) = sources.pos {
        DashboardKind::Tile { pos: pos(tile) }
    } else {
        use mekanism_menus::container_type::ContainerTarget;
        match ContainerTarget::read(&sources.extra) {
            Ok((ContainerTarget::Item { hand }, offset)) => {
                match mod_api::wire::Reader::decode(&sources.extra[offset..]) {
                    Ok(data) => {
                        *PORTABLE_BULK.lock().unwrap() = Some((token, Arc::downgrade(&store), data))
                    }
                    Err(error) => {
                        log::warn!("Invalid portable QIO opening data: {error:?}");
                        return;
                    }
                }
                DashboardKind::Portable { hand }
            }
            _ => return,
        }
    };
    let live = Arc::new(Dashboard {
        token,
        kind,
        data: sources.data.clone(),
        store,
        search: Mutex::default(),
    });
    add_dashboard(
        screen,
        kind,
        live.clone(),
        live,
        None,
        screen.frame().gui_height,
    );
}

struct Dashboard {
    token: MenuOpening,
    kind: DashboardKind,
    data: MenuData,
    store: Arc<Mutex<ClientView>>,
    search: Mutex<String>,
}

impl Dashboard {
    fn rows(&self) -> Vec<ViewerRow> {
        let search = self.search.lock().unwrap().to_lowercase();
        let mut rows: Vec<_> = self
            .store
            .lock()
            .unwrap()
            .rows
            .iter()
            .filter(|row| row.name.as_str().contains(&search))
            .cloned()
            .collect();
        let sort = self.sort_type();
        rows.sort_by(|a, b| {
            let order = match sort {
                ListSortType::Size => a.count.cmp(&b.count),
                ListSortType::Mod => a.name.namespace().cmp(b.name.namespace()),
                ListSortType::Name => a.name.path().cmp(b.name.path()),
                ListSortType::RegistryName => a.name.as_str().cmp(b.name.as_str()),
            };
            order
                .then_with(|| a.name.as_str().cmp(b.name.as_str()))
                .then(a.uuid.cmp(&b.uuid))
        });
        if self.sort_direction() == SortDirection::Descending {
            rows.reverse()
        }
        rows
    }
}

impl FrequencyView for Dashboard {
    fn frequency_name(&self) -> Option<String> {
        self.store.lock().unwrap().frequency_name.clone()
    }
    fn total_items(&self) -> i64 {
        self.store
            .lock()
            .unwrap()
            .rows
            .iter()
            .map(|row| row.count)
            .sum()
    }
    fn item_capacity(&self) -> i64 {
        self.store.lock().unwrap().count_capacity
    }
    fn total_types(&self) -> i32 {
        self.store.lock().unwrap().rows.len() as i32
    }
    fn type_capacity(&self) -> i32 {
        self.store.lock().unwrap().type_capacity
    }
}

pub(super) fn sent<T, E: std::fmt::Debug>(result: Option<Result<T, E>>) -> bool {
    match result {
        Some(Ok(_)) => true,
        Some(Err(error)) => {
            log::debug!("QIO action refused: {error:?}");
            false
        }
        None => {
            log::debug!("Missing QIO channel");
            false
        }
    }
}

impl QioViewerMenu for Dashboard {
    fn item_list(&self) -> Vec<ScrollableSlot> {
        self.rows()
            .into_iter()
            .map(|r| ScrollableSlot::new(r.stack, r.count))
            .collect()
    }
    fn total_items(&self) -> i64 {
        FrequencyView::total_items(self)
    }
    fn count_capacity(&self) -> i64 {
        self.item_capacity()
    }
    fn total_types(&self) -> i32 {
        FrequencyView::total_types(self)
    }
    fn type_capacity(&self) -> i32 {
        FrequencyView::type_capacity(self)
    }
    fn sort_type(&self) -> ListSortType {
        MekanismConfig::client()
            .qio_item_viewer_sort_type
            .get_or_default()
    }
    fn set_sort_type(&self, sort: ListSortType) {
        MekanismConfig::client().qio_item_viewer_sort_type.set(sort);
    }
    fn sort_direction(&self) -> SortDirection {
        MekanismConfig::client()
            .qio_item_viewer_sort_direction
            .get_or_default()
    }
    fn set_sort_direction(&self, dir: SortDirection) {
        MekanismConfig::client()
            .qio_item_viewer_sort_direction
            .set(dir);
    }
    fn update_search(&self, text: &str) {
        *self.search.lock().unwrap() = text.to_owned()
    }
    fn pause_sorting(&self, _paused: bool) {}
    fn shift_click_into_frequency(&self) -> bool {
        self.data.get(2).unwrap_or(1) != 0
    }
    fn toggle_target_direction(&self, host: &mut dyn ClientHost) {
        if let DashboardKind::Tile { pos } = self.kind {
            crate::packets::send_gui_interaction(
                host,
                pos,
                mekanism_network::to_server::gui::GuiInteraction::TargetDirectionButton,
                0,
            );
        }
    }
    fn slot_clicked(
        &self,
        host: &mut dyn ClientHost,
        index: Option<usize>,
        button: i32,
        shift: bool,
    ) -> bool {
        let Some(menu) = host
            .local_player()
            .and_then(|player| player.container_menu(host))
        else {
            return false;
        };
        if menu.opening(host) != Some(self.token) {
            return false;
        }
        if let Some(held) = menu.carried(host).flatten() {
            let count = match button {
                0 => held.count() as i32,
                1 => 1,
                _ => return false,
            };
            return sent(
                qio::qio_slot_place_channel().map(|c| c.send(host, &qio::QioSlotPlace { count })),
            );
        }
        let rows = self.rows();
        let Some(row) = index.and_then(|i| rows.get(i)) else {
            return false;
        };
        if shift {
            return sent(qio::qio_slot_shift_take_channel().map(|c| {
                c.send(
                    host,
                    &qio::QioSlotShiftTake {
                        type_uuid: row.uuid,
                    },
                )
            }));
        }
        let max = i64::from(mekanism_network::qio::stack_size(
            host,
            &mod_api::ItemResource::of(&row.stack),
        ));
        if max <= 0 {
            return false;
        }
        let size = row.count.min(max) as i32;
        let count = match button {
            0 => size,
            1 => (size / 2).max(1),
            2 => 1,
            _ => return false,
        };
        sent(qio::qio_slot_take_channel().map(|c| {
            c.send(
                host,
                &qio::QioSlotTake {
                    type_uuid: row.uuid,
                    count,
                },
            )
        }))
    }
}

type Slots = Mutex<Vec<Option<mod_api::ItemStack>>>;
static CRAFTING: Mutex<Option<(MenuRef, std::sync::Weak<Slots>)>> = Mutex::new(None);

type PendingBulk = (
    MenuOpening,
    std::sync::Weak<Mutex<ClientView>>,
    Option<mekanism_network::to_client::qio::PortableSnapshot>,
);
static PORTABLE_BULK: Mutex<Option<PendingBulk>> = Mutex::new(None);

pub fn tick(host: &dyn ClientHost) {
    let bulk = PORTABLE_BULK.lock().unwrap().take();
    if let Some((token, store, data)) = bulk
        && let Some(store) = store.upgrade()
        && host
            .local_player()
            .and_then(|p| p.container_menu(host))
            .and_then(|menu| menu.opening(host))
            == Some(token)
        && let Err(error) = store.lock().unwrap().initialize_bulk(host, data)
    {
        log::warn!("Portable QIO inventory refused: {error}");
    }

    let bound = CRAFTING.lock().unwrap().clone();
    if let Some((menu, slots)) = bound
        && let Some(slots) = slots.upgrade()
        && host.local_player().and_then(|p| p.container_menu(host)) == Some(menu)
    {
        let mut slots = slots.lock().unwrap();
        for (i, data) in slots.iter_mut().enumerate() {
            *data = menu.slot(host, i).flatten();
        }
    }
}

pub(super) fn crafting_tab(screen: &mut MekanismScreen) {
    use crate::parts::{
        ToggleTab,
        crafting_window_tab::{CRAFTING_ICON, TAB_COLOUR},
    };
    use mekanism_gui::window::{CraftingInputs, CraftingWindow, WindowSlot};
    let Some(menu) = screen.menu() else { return };
    let data = Arc::new(Mutex::new(vec![None; 30]));
    *CRAFTING.lock().unwrap() = Some((menu, Arc::downgrade(&data)));
    let queue = screen.window_queue();
    let width = screen.frame().image_width;
    // A virtual slot's view lives exactly as long as the window holding it.
    let mut open: [std::sync::Weak<()>; 3] = Default::default();
    screen.add_element(Box::new(
        ToggleTab::new(
            -26,
            34,
            true,
            TAB_COLOUR,
            CRAFTING_ICON,
            CRAFTING_ICON,
            || false,
        )
        .on_click(move |_, _| {
            let Some(index) = open.iter().position(|w| w.strong_count() == 0) else {
                return false;
            };
            let active = Arc::new(());
            open[index] = Arc::downgrade(&active);
            let slots = std::array::from_fn(|cell| {
                let at = index * 10 + cell;
                let data = data.clone();
                let active = active.clone();
                WindowSlot {
                    menu_slot: at,
                    view: Box::new(move || {
                        let _keep_window_alive = &active;
                        let mut view = mekanism_gui::slot::VirtualSlotView::new();
                        view.stack = data.lock().unwrap()[at].clone();
                        view
                    }),
                    press: Some(Box::new(move |host, click, _| {
                        let action = if click.has_shift_down() {
                            mod_api::MenuClick::QuickMove { slot: at }
                        } else {
                            mod_api::MenuClick::Pickup {
                                slot: Some(at),
                                button: match click.button {
                                    0 => mod_api::MouseButton::Left,
                                    1 => mod_api::MouseButton::Right,
                                    _ => return false,
                                },
                            }
                        };
                        menu.click(host, &[action])
                    })),
                }
            });
            let inputs = CraftingInputs {
                slots,
                on_clear: Box::new(move |host, shift| {
                    sent(qio::qio_clear_crafting_window_channel().map(|ch| {
                        ch.send(
                            host,
                            &qio::QioClearCraftingWindow {
                                window: index as i8,
                                to_player_inv: shift,
                            },
                        )
                    }))
                }),
            };
            queue.lock().unwrap().push(CraftingWindow::with_inputs(
                index as i8,
                (width - 124) / 2,
                15,
                inputs,
            ));
            true
        }),
    ));
}
