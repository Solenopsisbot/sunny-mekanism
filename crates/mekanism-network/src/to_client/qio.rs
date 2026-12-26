// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The QIO item viewer's payload: the frequency's contents, sent to a viewer whose window is
//! open, plus the "close the viewer" notice.
//!
//! QIO is package E16's; what travels is [`crate::qio::UUIDItemResourceWire`] and a count per
//! entry, with the frequency's two capacities.

use crate::qio::UUIDItemResourceWire;
use mod_api::{ClientHost, ItemStack, MenuOpening, MenuRef};
use mod_api::{PayloadId, PayloadRegistrar, PayloadSendError, PlayerRef, ServerHost};
use std::sync::{Arc, Mutex};

/// The contents of a QIO frequency, as its viewer shows them (`PacketUpdateItemViewer`).
#[derive(Clone, Debug, Default, PartialEq, Eq, mod_api::Wire)]
pub struct UpdateItemViewer {
    /// How many items the frequency can hold (`countCapacity`).
    pub count_capacity: i64,
    /// How many item types it can hold (`typeCapacity`).
    pub type_capacity: i32,
    /// How many of each entry it holds (`itemMap`): `UUIDItemResource` to a `VAR_LONG` count.
    pub item_map: Vec<(UUIDItemResourceWire, i64)>,
}

/// The payload's channel (`PacketUpdateItemViewer.TYPE`).
pub const UPDATE_ITEM_VIEWER_ID: &str = "mekanism:update_qio";

/// The "close the viewer" notice's channel (`Mekanism.rl("kill_qio")`).
pub const KILL_QIO_ID: &str = "mekanism:kill_qio";

/// Every update, including the initial inventory, belongs to one opening generation.
#[derive(Clone, Debug, mod_api::Wire)]
pub struct ViewerPacket {
    pub opening: MenuOpening,
    pub replace: bool,
    pub frequency_name: Option<String>,
    pub items: Vec<(u128, ItemStack, i64)>,
    pub count_capacity: i64,
    pub type_capacity: i32,
}

/// The portable opening has no MenuOpening token yet. Keep the complete
/// stacks, including components, just like subsequent ViewerPacket updates.
#[derive(Clone, Debug, mod_api::Wire)]
pub struct PortableSnapshot {
    pub name: String,
    pub items: Vec<(u128, ItemStack, i64)>,
    pub count_capacity: i64,
    pub type_capacity: i32,
}

fn viewer_rows(
    host: &dyn ClientHost,
    items: Vec<(u128, ItemStack, i64)>,
) -> Result<Vec<ViewerRow>, String> {
    let mut changes = Vec::with_capacity(items.len());
    for (uuid, stack, count) in items {
        let id = stack.item().id(host).ok_or("Missing QIO item")?;
        let name = mod_api::Identifier::parse(id).map_err(|e| format!("{e:?}"))?;
        changes.push(ViewerRow {
            uuid,
            name,
            stack,
            count,
        });
    }
    Ok(changes)
}

payload_token!(
    UPDATE_ITEM_VIEWER_CHANNEL,
    update_item_viewer_channel,
    ViewerPacket,
    ToClient
);
payload_token!(KILL_QIO, kill_qio_channel, MenuOpening, ToClient);

pub fn register(view: &mut PayloadRegistrar<'_>) {
    let channel = view.play_to_client_typed::<ViewerPacket>(
        PayloadId(UPDATE_ITEM_VIEWER_ID.to_owned()),
        |value, context| {
            let host = context.client_host().map_err(|e| format!("{e:?}"))?;
            if current_viewer(host, value.opening).is_some() {
                let changes = viewer_rows(host, value.items)?;
                client_view(value.opening).lock().unwrap().apply(
                    value.replace,
                    value.frequency_name,
                    changes,
                    value.count_capacity,
                    value.type_capacity,
                );
            }
            Ok(())
        },
    );
    install_once!(UPDATE_ITEM_VIEWER_CHANNEL, channel);
    let channel = view.play_to_client_typed::<MenuOpening>(
        PayloadId(KILL_QIO_ID.to_owned()),
        |opening, context| {
            let host = context.client_host().map_err(|e| format!("{e:?}"))?;
            if current_viewer(host, opening).is_some() {
                // `QIOItemViewerContainer.handleKill`: the lists and capacities are cleared, so a
                // close agrees with the snapshot and incremental state it replaces.
                client_view(opening).lock().unwrap().clear();
                host.close_screen(); // Already closing is a no-op.
            }
            Ok(())
        },
    );
    install_once!(KILL_QIO, channel);
}

fn current_viewer(host: &dyn ClientHost, opening: MenuOpening) -> Option<MenuRef> {
    let menu = host.local_player()?.container_menu(host)?;
    (menu.opening(host) == Some(opening)
        && matches!(
            menu.kind(host).flatten().as_deref(),
            Some("mekanism:qio_dashboard" | "mekanism:portable_qio_dashboard")
        ))
    .then_some(menu)
}

pub fn send(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    value: &ViewerPacket,
) -> Option<Result<mod_api::PayloadAccepted, PayloadSendError>> {
    Some(update_item_viewer_channel()?.send(host, player, value))
}

pub fn send_kill_item_viewer(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    opening: MenuOpening,
) -> Option<Result<mod_api::PayloadAccepted, PayloadSendError>> {
    Some(kill_qio_channel()?.send(host, player, &opening))
}

#[derive(Clone)]
pub struct ViewerRow {
    pub uuid: u128,
    pub name: mod_api::Identifier,
    pub stack: ItemStack,
    pub count: i64,
}

#[derive(Default)]
pub struct ClientView {
    initialized: bool,
    pub frequency_name: Option<String>,
    pub rows: Vec<ViewerRow>,
    pub count_capacity: i64,
    pub type_capacity: i32,
}

impl ClientView {
    /// Applies the inventory carried after a portable dashboard's hand prefix once.
    /// A full update may already have arrived before the first client tick.
    pub fn initialize_bulk(
        &mut self,
        host: &dyn ClientHost,
        data: Option<PortableSnapshot>,
    ) -> Result<(), String> {
        if self.initialized {
            return Ok(());
        }
        if let Some(data) = data {
            self.apply(
                true,
                Some(data.name),
                viewer_rows(host, data.items)?,
                data.count_capacity,
                data.type_capacity,
            );
        } else {
            self.clear();
        }
        Ok(())
    }
    /// Applies one server message (`QIOItemViewerContainer.handleUpdate`): a `replace` clears the
    /// rows first, so the initial snapshot and the later increments produce the same view the
    /// server holds.
    pub fn apply(
        &mut self,
        replace: bool,
        frequency_name: Option<String>,
        changes: Vec<ViewerRow>,
        count_capacity: i64,
        type_capacity: i32,
    ) {
        if replace {
            self.rows.clear();
        }
        self.frequency_name = frequency_name;
        self.update(changes, count_capacity, type_capacity);
    }

    /// `QIOItemViewerContainer.handleKill`: the network is gone, so nothing it showed survives.
    pub fn clear(&mut self) {
        self.rows.clear();
        self.frequency_name = None;
        self.count_capacity = 0;
        self.type_capacity = 0;
        self.initialized = true;
    }

    fn update(&mut self, changes: Vec<ViewerRow>, count_capacity: i64, type_capacity: i32) {
        self.initialized = true;
        for row in changes {
            if let Some(index) = self.rows.iter().position(|old| old.uuid == row.uuid) {
                if row.count == 0 {
                    self.rows.remove(index);
                } else {
                    self.rows[index] = row;
                }
            } else if row.count > 0 {
                self.rows.push(row);
            }
        }
        self.count_capacity = count_capacity;
        self.type_capacity = type_capacity;
    }
}

/// The screen and packet handler share only the current opening's inventory.
pub fn client_view(opening: MenuOpening) -> Arc<Mutex<ClientView>> {
    type View = Arc<Mutex<ClientView>>;
    static CURRENT: Mutex<Option<(MenuOpening, View)>> = Mutex::new(None);
    let mut current = CURRENT.lock().unwrap();
    if let Some((key, view)) = current.as_ref()
        && *key == opening
    {
        return view.clone();
    }
    let view = View::default();
    *current = Some((opening, view.clone()));
    view
}

/// The selected frequency's tooltip on a QIO filter handler.
#[derive(Clone, Debug, Default, PartialEq, Eq, mod_api::Wire)]
pub struct FrequencyStats {
    pub name: Option<String>,
    pub count: i64,
    pub count_capacity: i64,
    pub types: i32,
    pub type_capacity: i32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::__private::game::menu_opening;
    use mod_api::prelude::*;

    /// One stored form as the viewer shows it. The fake item table is process-wide and
    /// first-wins, so every test here resolves the same stone.
    fn row(host: &mut mod_api::testing::FakeHost, uuid: u128, count: i64) -> ViewerRow {
        let name = mod_api::Identifier::parse("minecraft:stone").unwrap();
        host.registries
            .resolve_items([name.clone()])
            .expect("resolve the viewer item");
        let stack = ItemStack::new(host.item_key(&name).unwrap(), 1).unwrap();
        ViewerRow {
            uuid,
            count,
            name,
            stack,
        }
    }

    // QIOFrequency.java:521–570 includes the new count even when the type was removed.
    #[test]
    fn zero_count_removes_only_the_matching_uuid() {
        let mut host = mod_api::testing::FakeHost::new();
        let first = row(&mut host, 7, 5);
        let second = row(&mut host, 8, 3);
        let removed = row(&mut host, 7, 0);
        let mut view = ClientView::default();
        view.update(vec![first, second], 64, 2);
        view.update(vec![removed], 64, 2);
        assert_eq!(
            view.rows
                .iter()
                .map(|r| (r.uuid, r.count))
                .collect::<Vec<_>>(),
            [(8, 3)]
        );
    }

    #[test]
    fn a_snapshot_and_its_increments_leave_one_agreed_view() {
        // PacketUpdateItemViewer.java:26-45, QIOItemViewerContainer.handleUpdate. The initial
        // snapshot replaces; increments merge by uuid; a kill clears what its opening showed.
        let mut host = mod_api::testing::FakeHost::new();
        let first = row(&mut host, 7, 5);
        let second = row(&mut host, 8, 3);
        let later = row(&mut host, 9, 2);
        let mut view = ClientView::default();
        view.apply(
            true,
            Some("storage".into()),
            vec![first, second.clone()],
            64,
            2,
        );
        view.apply(false, Some("storage".into()), vec![later], 128, 3);
        assert_eq!(
            view.rows
                .iter()
                .map(|r| (r.uuid, r.count))
                .collect::<Vec<_>>(),
            [(7, 5), (8, 3), (9, 2)]
        );
        assert_eq!((view.count_capacity, view.type_capacity), (128, 3));

        // A second snapshot is authoritative: what it omits is gone.
        view.apply(true, Some("storage".into()), vec![second], 64, 2);
        assert_eq!(view.rows.iter().map(|r| r.uuid).collect::<Vec<_>>(), [8]);

        view.clear();
        assert!(view.rows.is_empty());
        assert_eq!(view.frequency_name, None);
        assert_eq!((view.count_capacity, view.type_capacity), (0, 0));
    }

    #[test]
    fn a_close_for_a_stale_opening_leaves_the_live_view_alone() {
        // ViewerPacket and kill_qio both name their opening: a packet for an older generation is
        // dropped (`current_viewer`), so it cannot touch the view on screen.
        let mut host = mod_api::testing::FakeHost::new();
        let live = menu_opening(3, 2);
        let stale = menu_opening(3, 1);
        let handle = client_view(live);
        handle
            .lock()
            .unwrap()
            .apply(true, Some("live".into()), vec![row(&mut host, 7, 1)], 64, 1);
        assert!(
            std::sync::Arc::ptr_eq(&handle, &client_view(live)),
            "the live opening keeps its view"
        );
        let stale_view = client_view(stale);
        assert!(
            !std::sync::Arc::ptr_eq(&handle, &stale_view),
            "an older generation has its own view"
        );
        stale_view.lock().unwrap().clear();
        assert_eq!(
            handle.lock().unwrap().rows.len(),
            1,
            "clearing the stale view cannot reach the live one"
        );
    }
}
