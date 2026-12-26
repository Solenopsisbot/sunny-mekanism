// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! P84 PA observer and end-to-end multiplayer sandbox suite: real multiplayer updates, world
//! lifecycle, and portable QIO interoperability (`mekanism-src@ae01d09a2753`).
//!
//! * Standalone `devrun` observer surface (`PA_CASE` selects `multiplayer-windows`,
//!   `multiplayer-lifecycle`, or `multiplayer-portable-qio`): links the QIO and security crates
//!   beside production `mekanism`, observes menu openings, lifecycle events, and client sync, and
//!   rejects an unbacked menu before publishing evidence. The portable scenario exercises a
//!   guest opening both unlinked and linked dashboards, losing access and reconnecting.
//! * Embedded `#[cfg(test)]` suite over shared `TestHost` + production `mekanism`,
//!   `mekanism-network`, `mekanism-qio`, `mekanism-menus`, `mekanism-security`, and
//!   `mekanism-tile` across distinct player UUIDs, distinct `MenuOpening` `(window_id, generation)`
//!   tokens, real wire payload delivery (`host.fake.payloads` + `Wire` decode), and real client
//!   routing:
//!   1. **Independent windows & concurrent changes**: Player A and Player B open independent
//!      container windows (`window_id` + `generation`) on shared machine/QIO state while an
//!      unentitled Player C is denied by private/trusted security; concurrent filter/panel
//!      mutations broadcast wire `mekanism:update_container` payloads ONLY to entitled live
//!      viewers, and `mekanism:update_tile` reaches ONLY same-dimension chunk watchers.
//!   2. **Window reuse & stale update rejection**: Close `(window_id = 7, generation = 1)` and
//!      reopen reusing the exact same numeric `window_id = 7` with `generation = 2`; verify a
//!      stale wire `UpdateContainer` / `ViewerPacket` / `kill_qio` carrying `(7, 1)` is rejected
//!      on client routing and never overwrites or clears the reopened `(7, 2)` window, and a late
//!      server `player_container_close` for `(7, 1)` leaves `(7, 2)` live.
//!   3. **Viewer removal, logout, and level/dimension change**: Closing Player B's window,
//!      changing Player B's dimension (Overworld -> Nether), or logging Player B out immediately
//!      retires Player B from `QioStore::viewers()`, `QIO_OPENINGS`, `TILE_OPENINGS`, and
//!      `PlayerState`, delivers `mekanism:kill_qio` / `mekanism:reset_client` as appropriate,
//!      emits ZERO subsequent updates to Player B, and keeps Player A's live QIO/machine/gear
//!      updates intact without corrupting Player A.
//!   4. **Portable QIO interoperability (`PortableHandGuard` + `GAP(B5)`)**: Player A uses a
//!      placed block `mekanism:qio_dashboard` while Player B uses a held
//!      `mekanism:portable_qio_dashboard` on the same shared `QIOFrequency`; live item inserts
//!      and extracts propagate over `mekanism:update_qio` between block dashboard and portable
//!      viewer, `Back` and mutable bound-hand grid writes explicitly refuse under `GAP(B5)`, and
//!      replacing Player B's held item triggers `PortableHandGuard::validate_or_close` (sending
//!      `mekanism:kill_qio`, retiring Player B from `QioStore`, closing the menu, and leaving the
//!      replacement stack completely untouched while Player A continues receiving live updates).

use mekanism::content::{lock_machine, machine_of};
use mekanism_api::resource::LargeResourceStack;
use mod_api::{
    ClientHost, ClientTickPostEvent, Compound, Hooks, Host, HostSide, HostTransaction, Identifier,
    ItemPlace, ItemResource, ItemStack, LevelRef, LevelTickPostEvent, MenuRef,
    PlayerChangedDimensionEvent, PlayerContainerCloseEvent, PlayerContainerOpenEvent,
    PlayerLoggedOutEvent, ServerHost, Tag, TransactionError,
};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

const DRIVE_UUID_MSB: i64 = 0x1111_2222_3333_4444;
const DRIVE_UUID_LSB: i64 = 0x5555_6666_7777_8888;
const DRIVE_STORED_COUNT: i64 = 10;
const BASE_DRIVE_COUNT_CAP: i64 = 16_000;
const BASE_DRIVE_TYPES_CAP: i32 = 128;

fn stack(host: &dyn Host, id: &str, count: u32) -> ItemStack {
    let id = Identifier::parse(id).unwrap_or_else(|error| panic!("{id}: {error:?}"));
    let key = host
        .item_key(&id)
        .unwrap_or_else(|| panic!("{id:?} is not a registry item"));
    ItemStack::new(key, count).unwrap_or_else(|| panic!("{id:?} x {count}: an empty stack"))
}

fn patched_portable_drive(host: &dyn Host) -> ItemStack {
    let mut drive = stack(host, "mekanism:qio_drive_base", 1);
    let patch = Compound::from([
        (
            "mekanism:drive_metadata".into(),
            Tag::compound([
                ("count", Tag::Long(DRIVE_STORED_COUNT)),
                ("types", Tag::Int(1)),
                (
                    "capacity",
                    Tag::compound([
                        ("count", Tag::Long(BASE_DRIVE_COUNT_CAP)),
                        ("types", Tag::Int(BASE_DRIVE_TYPES_CAP)),
                    ]),
                ),
            ]),
        ),
        (
            "mekanism:drive_contents".into(),
            Tag::LongArray(vec![DRIVE_UUID_MSB, DRIVE_UUID_LSB, DRIVE_STORED_COUNT]),
        ),
    ]);
    drive
        .apply_components(&patch)
        .unwrap_or_else(|error| panic!("apply portable QIO drive patch: {error:?}"));
    drive
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CaseKind {
    Windows,
    Lifecycle,
    PortableQio,
}

impl CaseKind {
    fn from_env() -> Self {
        let name = std::env::var("PA_CASE").expect("the PA runner sets PA_CASE");
        match name.as_str() {
            "multiplayer-windows" => Self::Windows,
            "multiplayer-lifecycle" => Self::Lifecycle,
            "multiplayer-portable-qio" => Self::PortableQio,
            other => panic!("{other} is not a multiplayer PA case"),
        }
    }

    fn guest_menu(self) -> &'static str {
        match self {
            Self::Windows => "mekanism:enrichment_chamber",
            Self::Lifecycle => "mekanism:qio_drive_array",
            Self::PortableQio => "mekanism:portable_qio_dashboard",
        }
    }

    fn expected_menu(self) -> (&'static str, usize) {
        match self {
            Self::Windows => ("mekanism:qio_importer", 2),
            Self::Lifecycle | Self::PortableQio => ("mekanism:qio_dashboard", 30),
        }
    }
}

fn reopen() -> bool {
    std::env::var_os("PA_REOPEN").is_some()
}

struct OpenSession {
    player: u128,
    menu: MenuRef,
    level: LevelRef,
    pos: [i32; 3],
}

const NETWORK: &str = "PAStorage";
const DRIVE_ID: u128 = ((DRIVE_UUID_MSB as u128) << 64) | DRIVE_UUID_LSB as u128;

fn linked_slot() -> usize {
    if reopen() { 8 } else { 7 }
}

fn linked_signal() -> PathBuf {
    let marker = PathBuf::from(std::env::var_os("PA_RESULT").unwrap());
    marker.with_file_name(if reopen() {
        "linked-reopen"
    } else {
        "linked-first"
    })
}

struct Linked {
    store: std::sync::Arc<mekanism_qio::frequency::QioStore>,
    dashboard: ItemResource,
    invalidated: bool,
    closed: bool,
}

fn seed_linked(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], uuid: u128) -> Linked {
    use mekanism_api::security::SecurityMode;
    use mekanism_components::{data::FrequencyAware, registry::descriptors};
    use mekanism_qio::{
        drive::QioDriveKey, driver::QioVariant, frequency::QioFrequency,
        global_lookup::QioGlobalItemLookup,
    };
    use mekanism_security::{Frequency, FrequencyType, frequency::manager::with_manager};

    let entity = host
        .block_entity(level, [pos[0] + 1, pos[1], pos[2]])
        .unwrap();
    let machine = machine_of(host, entity).expect("resident drive array");
    let slot = {
        let mut guard = lock_machine(&machine);
        let QioVariant::DriveArray(array) = guard.qio_tile_mut().unwrap().variant() else {
            panic!("expected drive array")
        };
        array.drive_slots()[0].clone()
    };
    let drive = slot.resource().expect("seeded array slot");
    assert_eq!(drive, ItemResource::of(&patched_portable_drive(host)));
    // Resolve the UUID already on disk without replacing the world's global lookup.
    let diamond = ItemResource::of(&stack(host, "minecraft:diamond", 1));
    let lookup = QioGlobalItemLookup::from_saved([(DRIVE_ID, diamond.clone())], []);
    let network = QioFrequency::new(
        NETWORK,
        Some(uuid),
        "GuestB",
        SecurityMode::Private,
        std::sync::Arc::new(lookup),
    )
    .unwrap();
    let identity = network.base().identity().unwrap();
    let store = network.store().clone();
    store
        .add_drive(host, QioDriveKey::new(entity, 0), slot, &drive)
        .unwrap();
    assert_eq!(store.stored(&diamond), DRIVE_STORED_COUNT);
    with_manager(|manager| {
        manager
            .lookup_for_identity::<QioFrequency>(host, FrequencyType::Qio, &identity, Some(uuid))
            .expect("production QIO controller")
            .add_frequency(network);
    })
    .expect("production frequency manager");

    let mut held = stack(host, CaseKind::PortableQio.guest_menu(), 1);
    held.set(&descriptors::OWNER, uuid).unwrap();
    held.set(
        &descriptors::QIO_FREQUENCY,
        FrequencyAware::from_identity(identity),
    )
    .unwrap();
    let dashboard = ItemResource::of(&held);
    let place = ItemPlace::PlayerSlot {
        player: uuid,
        slot: linked_slot() as i32,
    };
    assert_eq!(place.amount(host), 0);
    host.player(uuid)
        .unwrap()
        .set_inventory_slot(host, linked_slot() as u32, Some(held))
        .unwrap();
    Linked {
        store,
        dashboard,
        invalidated: false,
        closed: false,
    }
}

#[derive(Default)]
struct GuestSession {
    opening: Option<(u128, MenuRef)>,
    linked: Option<Linked>,
    portable_slot: Option<(usize, ItemResource)>,
    changed_dimension: bool,
    completed: bool,
}

#[derive(Default)]
pub struct MultiplayerObserver {
    open: Mutex<Option<OpenSession>>,
    guest: Mutex<GuestSession>,
    seeded: AtomicBool,
    done: AtomicBool,
    client_synced: AtomicBool,
}

impl MultiplayerObserver {
    fn seed_first_open(
        &self,
        host: &mut dyn ServerHost,
        kind: CaseKind,
        level: LevelRef,
        pos: [i32; 3],
    ) {
        match kind {
            CaseKind::Windows => {
                let entity = host
                    .block_entity(level, pos)
                    .unwrap_or_else(|| panic!("qio_importer resident at {pos:?}"));
                let value =
                    machine_of(host, entity).expect("qio_importer has a live MachineAttachment");
                let iron = ItemResource::of(&stack(host, "minecraft:iron_ingot", 1));
                let contents = LargeResourceStack::of(iron, 3).expect("iron_ingot x 3");
                let aborted = host.transaction(|host, tx| -> Result<(), ()> {
                    let window = lock_machine(&value)
                        .upgrades()
                        .expect("qio_importer upgrade component");
                    window
                        .output_slot()
                        .base()
                        .set_contents(contents.clone(), Some((host, tx)))
                        .expect("aborted upgrade output seed");
                    Err(())
                });
                assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
                host.transaction(|host, tx| -> Result<(), ()> {
                    let window = lock_machine(&value)
                        .upgrades()
                        .expect("qio_importer upgrade component");
                    window
                        .output_slot()
                        .base()
                        .set_contents(contents.clone(), Some((host, tx)))
                        .expect("commit upgrade output seed");
                    Ok(())
                })
                .expect("multiplayer-windows first-open upgrade seed");
                entity.set_changed(host).expect("mark qio_importer changed");
            }
            CaseKind::PortableQio => {
                let drive_pos = [pos[0] + 1, pos[1], pos[2]];
                let drive_entity = host
                    .block_entity(level, drive_pos)
                    .unwrap_or_else(|| panic!("qio_drive_array resident at {drive_pos:?}"));
                let drive = patched_portable_drive(host);
                let aborted = host.transaction(|host, tx| -> Result<(), ()> {
                    drive_entity
                        .set_item_slot(host, tx, 0, Some(drive.clone()))
                        .expect("aborted portable drive seed");
                    Err(())
                });
                assert!(matches!(aborted, Err(TransactionError::Aborted(()))));
                assert_eq!(drive_entity.item_slot(host, 0), Ok(None));
                host.transaction(|host, tx| -> Result<(), ()> {
                    drive_entity
                        .set_item_slot(host, tx, 0, Some(drive.clone()))
                        .expect("commit portable drive seed");
                    Ok(())
                })
                .expect("multiplayer-portable-qio first-open drive seed");
                drive_entity
                    .set_changed(host)
                    .expect("mark qio_drive_array changed");
            }
            CaseKind::Lifecycle => {}
        }
    }

    fn verify_live_state(
        &self,
        host: &mut dyn ServerHost,
        kind: CaseKind,
        menu: MenuRef,
        level: LevelRef,
        pos: [i32; 3],
    ) {
        match kind {
            CaseKind::Windows => {
                assert_eq!(
                    ItemPlace::MenuSlot { menu, slot: 0 }.amount(host),
                    0,
                    "qio_importer upgrade input slot 0 must be empty"
                );
                assert_eq!(
                    ItemPlace::MenuSlot { menu, slot: 1 }.amount(host),
                    3,
                    "qio_importer upgrade output slot 1 must hold iron_ingot x 3"
                );
            }
            CaseKind::PortableQio => {
                let drive_pos = [pos[0] + 1, pos[1], pos[2]];
                let drive_entity = host
                    .block_entity(level, drive_pos)
                    .unwrap_or_else(|| panic!("qio_drive_array resident at {drive_pos:?}"));
                let expected = patched_portable_drive(host);
                assert_eq!(
                    drive_entity.item_slot(host, 0),
                    Ok(Some(expected)),
                    "qio_drive_array slot 0 must hold the patched portable QIO drive"
                );
            }
            CaseKind::Lifecycle => {}
        }
    }
    fn refused(
        &self,
        host: &mut dyn ServerHost,
        menu: MenuRef,
        menu_type: &str,
        expected_slots: usize,
    ) -> Option<String> {
        if menu.still_valid(host) != Some(true) {
            return Some(format!(
                "menu refused: {menu_type} opening is not valid on server"
            ));
        }
        if expected_slots > 0
            && let Some(slot) =
                (0..expected_slots).find(|&slot| menu.slot_backing(host, slot).is_none())
        {
            return Some(format!(
                "menu refused: {menu_type} slot {slot} has no live place on this engine build"
            ));
        }
        None
    }

    fn mark(&self, phase: &str) {
        let path = PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(path, phase).expect("write server PA marker");
    }

    fn mark_client(&self, value: &str) {
        let marker =
            PathBuf::from(std::env::var_os("PA_RESULT").expect("the runner sets PA_RESULT"));
        std::fs::write(marker.with_extension("client"), value).expect("write client PA marker");
        self.client_synced.store(true, Ordering::Relaxed);
    }
}

#[mod_api::sunrise_mod]
impl Hooks for MultiplayerObserver {
    fn player_container_open(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerContainerOpenEvent<'_>,
    ) {
        let kind = CaseKind::from_env();
        if event.menu_type == kind.guest_menu() {
            let Some(menu) = event.menu else { return };
            let guard = self.open.lock().expect("open lock");
            let Some(open) = guard.as_ref() else { return };
            assert_ne!(open.player, event.player, "guest must be a separate player");
            assert_eq!(open.menu.still_valid(host), Some(true));
            self.guest.lock().expect("guest lock").opening = Some((event.player, menu));
            return;
        }
        let (expected_menu, expected_slots) = kind.expected_menu();
        if event.menu_type != expected_menu {
            return;
        }
        let (Some(menu), Some(pos)) = (event.menu, event.pos) else {
            return;
        };
        let Some(level) = host.level(event.dimension) else {
            return;
        };
        if let Some(reason) = self.refused(host, menu, expected_menu, expected_slots) {
            eprintln!("{expected_menu}: {reason}");
            self.done.store(true, Ordering::Relaxed);
            self.mark(&reason);
            return;
        }
        if !reopen() && !self.seeded.swap(true, Ordering::AcqRel) {
            self.seed_first_open(host, kind, level, pos);
        }
        *self.open.lock().expect("open lock") = Some(OpenSession {
            player: event.player,
            menu,
            level,
            pos,
        });
    }

    fn player_container_close(
        &self,
        host: &mut dyn ServerHost,
        event: &mut PlayerContainerCloseEvent<'_>,
    ) {
        let Some(closed) = event.menu else {
            return;
        };
        if CaseKind::from_env() != CaseKind::Lifecycle {
            let mut guest = self.guest.lock().expect("guest lock");
            if guest.opening == Some((event.player.uuid(), closed)) {
                if CaseKind::from_env() == CaseKind::PortableQio {
                    if let Some(linked) = guest.linked.as_mut() {
                        assert!(linked.invalidated, "linked viewer closed prematurely");
                        linked.closed = true;
                        return;
                    }
                    let Some((slot, opening)) = guest.portable_slot.as_ref() else {
                        return;
                    };
                    let Some(selected) = event.player.selected_slot(host) else {
                        return;
                    };
                    let original = ItemPlace::PlayerSlot {
                        player: event.player.uuid(),
                        slot: *slot as i32,
                    };
                    let unchanged = selected != *slot
                        && original.amount(host) == 1
                        && original.resource(host).as_ref() == Some(opening);
                    guest.completed = unchanged;
                } else {
                    guest.completed = true;
                }
            }
        }
        let mut guard = self.open.lock().expect("open lock");
        if guard
            .as_ref()
            .is_some_and(|open| open.player == event.player.uuid() && open.menu == closed)
        {
            *guard = None;
        }
    }

    fn player_logged_out(&self, _host: &mut dyn ServerHost, event: &mut PlayerLoggedOutEvent<'_>) {
        if CaseKind::from_env() == CaseKind::Lifecycle {
            let mut guest = self.guest.lock().expect("guest lock");
            if guest
                .opening
                .is_some_and(|(player, _)| player == event.player)
            {
                guest.completed = reopen() || guest.changed_dimension;
            }
        }
        let mut guard = self.open.lock().expect("open lock");
        if guard
            .as_ref()
            .is_some_and(|open| open.player == event.player)
        {
            *guard = None;
        }
    }

    fn player_changed_dimension(
        &self,
        _host: &mut dyn ServerHost,
        event: &mut PlayerChangedDimensionEvent<'_>,
    ) {
        if CaseKind::from_env() == CaseKind::Lifecycle {
            let mut guest = self.guest.lock().expect("guest lock");
            if guest
                .opening
                .is_some_and(|(player, _)| player == event.player)
            {
                guest.changed_dimension =
                    event.from == "minecraft:overworld" && event.to == "minecraft:the_nether";
            }
        }
        let mut guard = self.open.lock().expect("open lock");
        if guard
            .as_ref()
            .is_some_and(|open| open.player == event.player)
        {
            *guard = None;
        }
    }

    fn level_tick_post(&self, side: HostSide<'_>, event: &mut LevelTickPostEvent) {
        let HostSide::Server(host) = side else {
            return;
        };
        if self.done.load(Ordering::Relaxed) {
            return;
        }
        {
            let mut guest = self.guest.lock().expect("guest lock");
            if !guest.completed {
                // open_mod_menu fires the open hook before the item binds its slots.
                // Observe the live binding on the next server tick, before the hand changes.
                if let Some((uuid, menu)) = guest.opening
                    && guest.portable_slot.is_none()
                    && CaseKind::from_env() == CaseKind::PortableQio
                    && let Some(player) = host.player(uuid)
                    && menu.still_valid(host) == Some(true)
                    && (0..30).all(|slot| {
                        matches!(
                            menu.slot_backing(host, slot),
                            Some(mod_api::MenuSlotBacking::Place(
                                mod_api::MenuSlotPlace::HeldItem {
                                    hand: mod_api::Hand::Main,
                                    ..
                                }
                            ))
                        )
                    })
                {
                    let hand = ItemPlace::PlayerHand {
                        player: uuid,
                        hand: mod_api::Hand::Main,
                    };
                    if let Some(item) = hand.resource(host)
                        && item.item().id(host) == Some(CaseKind::PortableQio.guest_menu())
                    {
                        guest.portable_slot = player.selected_slot(host).map(|slot| (slot, item));
                    }
                }
                return;
            }
        }
        let (menu, level, pos) = {
            let guard = self.open.lock().expect("open lock");
            let Some(open) = guard.as_ref() else {
                return;
            };
            (open.menu, open.level, open.pos)
        };
        if event.level != level || menu.still_valid(host) != Some(true) {
            return;
        }
        assert!(
            host.block_entity(level, pos).is_some(),
            "multiplayer block entity vanished at {pos:?}"
        );
        if CaseKind::from_env() == CaseKind::PortableQio {
            let mut guest = self.guest.lock().unwrap();
            let (uuid, opening) = guest.opening.unwrap();
            let Some(linked) = guest.linked.as_mut() else {
                guest.linked = Some(seed_linked(host, level, pos, uuid));
                return;
            };
            let player = host.player(uuid).unwrap();
            if !linked.invalidated {
                if !linked_signal().is_file() {
                    return;
                }
                assert_eq!(player.container_menu(host), Some(opening));
                assert_eq!(player.selected_slot(host), Some(linked_slot()));
                assert!(linked.store.viewers().contains(&player));
                linked.invalidated = true;
                drop(guest);
                if reopen() {
                    use mekanism_qio::frequency::QioFrequency;
                    use mekanism_security::{
                        FrequencyKey, FrequencyType, frequency::manager::with_manager,
                    };
                    with_manager(|manager| {
                        let lookup = manager
                            .lookup_for_frequency::<QioFrequency>(
                                host,
                                FrequencyType::Qio,
                                mekanism_api::security::SecurityMode::Private,
                                Some(uuid),
                            )
                            .unwrap();
                        assert!(lookup.remove(&FrequencyKey::Name(NETWORK.into()), uuid, host));
                    })
                    .unwrap();
                } else {
                    let replacement = stack(host, "minecraft:stone", 7);
                    player
                        .set_inventory_slot(host, linked_slot() as u32, Some(replacement))
                        .unwrap();
                }
                return;
            }
            if !linked.closed {
                return;
            }
            assert!(!linked.store.viewers().contains(&player));
            assert_ne!(player.container_menu(host), Some(opening));
            let hand = ItemPlace::PlayerHand {
                player: uuid,
                hand: mod_api::Hand::Main,
            };
            assert_eq!(player.selected_slot(host), Some(linked_slot()));
            if reopen() {
                assert!(linked.store.removed());
                assert_eq!(hand.resource(host).as_ref(), Some(&linked.dashboard));
                assert_eq!(hand.amount(host), 1);
            } else {
                assert_eq!(
                    hand.resource(host),
                    Some(ItemResource::of(&stack(host, "minecraft:stone", 1)))
                );
                assert_eq!(hand.amount(host), 7);
                assert_eq!(linked.store.total_count(), DRIVE_STORED_COUNT);
            }
            let (slot, original) = guest.portable_slot.as_ref().unwrap();
            let place = ItemPlace::PlayerSlot {
                player: uuid,
                slot: *slot as i32,
            };
            assert_eq!(place.resource(host).as_ref(), Some(original));
            assert_eq!(place.amount(host), 1);
        }
        self.verify_live_state(host, CaseKind::from_env(), menu, level, pos);
        self.done.store(true, Ordering::Relaxed);
        self.mark(if reopen() { "reopen" } else { "first open" });
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        let synced = self.client_synced.load(Ordering::Relaxed);
        if synced && CaseKind::from_env() != CaseKind::PortableQio {
            return;
        }
        let Some(player) = host.local_player() else {
            return;
        };
        let Some(menu) = player.container_menu(host) else {
            return;
        };
        let kind = CaseKind::from_env();
        let Some(id) = menu.kind(host).flatten() else {
            return;
        };
        if synced {
            if id != kind.guest_menu()
                || player.selected_slot(host) != Some(linked_slot())
                || linked_signal().is_file()
            {
                return;
            }
            let Some(token) = menu.opening(host) else {
                return;
            };
            let view = mekanism_network::to_client::qio::client_view(token);
            let view = view.lock().unwrap();
            if view.frequency_name.is_none() {
                return;
            }
            assert_eq!(view.frequency_name.as_deref(), Some(NETWORK));
            assert_eq!(view.count_capacity, BASE_DRIVE_COUNT_CAP);
            assert_eq!(view.type_capacity, BASE_DRIVE_TYPES_CAP);
            assert_eq!(view.rows.len(), 1);
            let row = &view.rows[0];
            assert_eq!(row.uuid, DRIVE_ID);
            assert_eq!(row.stack, stack(host, "minecraft:diamond", 1));
            assert_eq!(row.count, DRIVE_STORED_COUNT);
            std::fs::write(linked_signal(), NETWORK).unwrap();
            return;
        }
        if id == kind.guest_menu() {
            if kind == CaseKind::PortableQio {
                // Menu order is the three crafting grids, then the main inventory and hotbar.
                // Number-key swaps must not move the item that owns this opening.
                let selected = player.selected_slot(host).expect("selected hotbar slot");
                let swap = mod_api::MenuClick::Swap {
                    slot: 30,
                    with: mod_api::SwapWith::Hotbar(selected.try_into().expect("hotbar index")),
                };
                assert!(menu.click(host, &[swap]), "submit protected hotbar swap");
            }
            self.mark_client(kind.guest_menu());
        } else if id == kind.expected_menu().0 {
            self.mark_client("synced");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism::Mekanism;
    use mekanism::base::player_state::PlayerState;
    use mekanism::content::MachineAttachment;
    use mekanism::qio_actions::{
        ItemButtonOutcome, PortableCloseOutcome, PortableDashboardRefusal, PortableHandGuard,
        handle_item_button,
    };
    use mekanism::server::{
        EJECTOR_PANEL_PROPERTY, ENERGY_PANEL_PROPERTY, EjectorPanelSnapshot, EnergyPanelSnapshot,
        SIDE_CONFIG_PANEL_PROPERTY, SideConfigPanelSnapshot,
    };
    use mekanism_api::RelativeSide;
    use mekanism_api::security::{
        BLOCK_OWNER, BLOCK_SECURITY, OwnerObject, SecurityMode, SecurityObject,
    };
    use mekanism_components::data::SecurityModeName;
    use mekanism_components::qio::{DriveCapacity, DriveContents, DriveMetadata};
    use mekanism_components::registry::descriptors;
    use mekanism_components::side_config::{DataType, TransmissionType};
    use mekanism_content::filter::{FilterKind, qio::QioItemStackFilter};
    use mekanism_menus::client::MenuPayloads;
    use mekanism_menus::container_type::ids::{PORTABLE_QIO_DASHBOARD, QIO_DASHBOARD};
    use mekanism_network::codec::GearType;
    use mekanism_network::filter::FilterValue;
    use mekanism_network::property::PropertyData;
    use mekanism_network::to_client::player_data::{
        PLAYER_DATA_ID, RESET_CLIENT_ID, ResetPlayerClient,
        send_reset_to_all as send_player_reset_to_all,
        send_reset_to_tracking as send_player_reset_to_tracking,
        send_to_tracking as send_player_data_to_tracking,
    };
    use mekanism_network::to_client::qio::{
        ClientView, KILL_QIO_ID, UPDATE_ITEM_VIEWER_ID, ViewerPacket, ViewerRow,
        send as send_qio_viewer_packet,
    };
    use mekanism_network::to_client::tile::{
        UPDATE_CONTAINER_ID, UPDATE_TILE_ID, UpdateContainer, UpdateTile, send_update_tile,
    };
    use mekanism_network::to_server::button::ClickedItemButton;
    use mekanism_network::to_server::gui::{
        GuiInteraction, PanelTracker, apply_filter_interaction, container_tracking,
    };
    use mekanism_qio::drive::{QioDriveKey, QioDriveSlot, drive_stack_with};
    use mekanism_qio::frequency::QioStore;
    use mekanism_security::{FrequencyIdentity, FrequencyType};
    use mekanism_test_host::TestHost;
    use mekanism_tile::component::config::TileComponentConfig;
    use mekanism_tile::component::ejector::TileComponentEjector;
    use mekanism_tile::component::host::{ComponentHost, DetachedHost};
    use mekanism_tile::facts::TileFacts;
    use mekanism_tile::gui_interaction::{self, TileInteraction};
    use mekanism_tile::state::SharedState;
    use mod_api::prelude::*;
    use mod_api::{
        AttachmentHolder, BlockEntityAccess, BlockEntityItemError, BlockEntityRef,
        BlockEntityScope, BlockEntitySideScope, BlockEntityView, BlockKey, BlockPos, BlockState,
        ChunkRef, DimensionKey, Direction, GameMode, Hand, JavaString, MenuOpening, ModEntry,
        ModMenuOpen, PlayerRef, RegistrationContext, ResidentBlockEntity, ServerTickPhase, Text,
        TransactionContext, TransactionScopeError, TransactionUnavailable,
    };
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    /// Global test serialization gate because `Mekanism` holds process-wide session/opening maps
    /// (`QIO_OPENINGS`, `TILE_OPENINGS`, `PlayerState::client()`, `mekanism_menus::client`).
    use crate::REGISTRY_LOCK as SUITE_LOCK;

    type SecurityEntryMap = HashMap<(DimensionKey, [i32; 3]), (u128, SecurityMode)>;

    /// Shared per-block security capability table for verifying private/trusted access denial
    /// through production `Mekanism::player_container_open` -> `BlockSecurityUtils::can_access`.
    #[derive(Clone, Default)]
    struct BlockSecurityTable {
        entries: Arc<Mutex<SecurityEntryMap>>,
    }

    #[derive(Clone)]
    struct BlockSecurityEntry {
        owner: u128,
        mode: SecurityMode,
    }

    impl OwnerObject for BlockSecurityEntry {
        fn owner_uuid(&self, _host: &dyn Host) -> Option<u128> {
            Some(self.owner)
        }
        fn owner_name(&self, _host: &dyn Host) -> Option<String> {
            None
        }
        fn set_owner_uuid(
            &self,
            _host: &mut dyn ServerHost,
            _owner: Option<u128>,
            _tx: Option<&TransactionContext>,
        ) {
        }
    }

    impl SecurityObject for BlockSecurityEntry {
        fn security_mode(&self, _host: &dyn Host) -> SecurityMode {
            self.mode
        }
        fn set_security_mode(
            &self,
            _host: &mut dyn ServerHost,
            _mode: SecurityMode,
            _tx: Option<&TransactionContext>,
        ) {
        }
    }

    /// Delegates every production `Mekanism` hook while letting `with_mods` skip `register` so
    /// `Mekanism::register` runs **once** inside `install_parts_fixture` (matching
    /// `crates/mekanism/src/server.rs:1328-1333`), keeping every `OnceLock` payload channel token
    /// and menu attachment key on the installed load epoch.
    struct MekanismFixture {
        run_register: bool,
    }

    #[mod_api::__subscriptions]
    impl Hooks for MekanismFixture {
        fn register(&self, r: &mut dyn mod_api::Registrar, ctx: &RegistrationContext) {
            if self.run_register {
                Mekanism.register(r, ctx);
            }
        }
        fn blocks(&self, ctx: &RegistrationContext, event: &mut mod_api::BlocksEvent<'_>) {
            Mekanism.blocks(ctx, event);
        }
        fn server_started(
            &self,
            host: &mut dyn ServerHost,
            event: &mut mod_api::ServerStartedEvent,
        ) {
            Mekanism.server_started(host, event);
        }
        fn server_stopped(
            &self,
            host: &mut dyn ServerHost,
            event: &mut mod_api::ServerStoppedEvent,
        ) {
            Mekanism.server_stopped(host, event);
        }
        fn player_container_open(
            &self,
            host: &mut dyn ServerHost,
            event: &mut PlayerContainerOpenEvent<'_>,
        ) {
            Mekanism.player_container_open(host, event);
        }
        fn player_container_close(
            &self,
            host: &mut dyn ServerHost,
            event: &mut PlayerContainerCloseEvent<'_>,
        ) {
            Mekanism.player_container_close(host, event);
        }
        fn player_logged_out(
            &self,
            host: &mut dyn ServerHost,
            event: &mut PlayerLoggedOutEvent<'_>,
        ) {
            Mekanism.player_logged_out(host, event);
        }
        fn player_changed_dimension(
            &self,
            host: &mut dyn ServerHost,
            event: &mut PlayerChangedDimensionEvent<'_>,
        ) {
            Mekanism.player_changed_dimension(host, event);
        }
    }

    /// Companion mod registering `BLOCK_OWNER`/`BLOCK_SECURITY` offers beside production
    /// `Mekanism` so private/trusted denial runs through real `BlockSecurityUtils`.
    struct SecurityCapMod {
        run_register: bool,
        security: BlockSecurityTable,
        secured_blocks: &'static [&'static str],
    }

    #[mod_api::__subscriptions]
    impl Hooks for SecurityCapMod {
        fn register(&self, r: &mut dyn mod_api::Registrar, _ctx: &RegistrationContext) {
            if !self.run_register {
                return;
            }
            for &id in self.secured_blocks {
                let block = r.block_key(id);
                let table_owner = self.security.clone();
                r.block_capability(&BLOCK_OWNER, &block, move |_, at, _, _, offer| {
                    let dim = at.level.dimension();
                    if let Some(&(owner, mode)) =
                        table_owner.entries.lock().unwrap().get(&(dim, at.pos))
                    {
                        let entry = BlockSecurityEntry { owner, mode };
                        offer.offer(move || Box::new(entry));
                    }
                });
                let table_sec = self.security.clone();
                r.block_capability(&BLOCK_SECURITY, &block, move |_, at, _, _, offer| {
                    let dim = at.level.dimension();
                    if let Some(&(owner, mode)) =
                        table_sec.entries.lock().unwrap().get(&(dim, at.pos))
                    {
                        let entry = BlockSecurityEntry { owner, mode };
                        offer.offer(move || Box::new(entry));
                    }
                });
            }
        }
    }

    /// Runs `body` in an isolated child process so process-wide `OnceLock` payload channels and
    /// menu attachment keys registered by production `Mekanism::register` always match this test's
    /// `install_parts_fixture` epoch (matching `crates/mekanism/src/server.rs:1336`).
    fn run_in_child(env_key: &str, body: impl FnOnce()) {
        if std::env::var_os(env_key).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    std::thread::current().name().unwrap(),
                    "--nocapture",
                ])
                .env(env_key, "1")
                .status()
                .unwrap();
            assert!(status.success(), "child test {env_key} failed");
            return;
        }
        body();
    }

    fn with_multiplayer_world<R>(
        env_key: &str,
        secured_blocks: &'static [&'static str],
        f: impl FnOnce(&mut TestHost, &BlockSecurityTable) -> R,
    ) {
        run_in_child(env_key, || {
            let _guard = SUITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let security = BlockSecurityTable::default();
            let make_mods = |run_register: bool| {
                vec![
                    ModEntry::new("mekanism", Box::new(MekanismFixture { run_register })),
                    ModEntry::new(
                        "p84_security",
                        Box::new(SecurityCapMod {
                            run_register,
                            security: security.clone(),
                            secured_blocks,
                        }),
                    ),
                ]
            };
            mod_api::testing::with_mods(make_mods(false).into(), || {
                let mut declared_blocks: Vec<String> = Vec::new();
                {
                    use mod_api::__private::game::RegistrationContextNew;
                    let _guard = mod_api::__private::RegistrationGuard::open();
                    mod_api::dispatch_blocks(&RegistrationContext::new(), &mut |listen| {
                        assert!(listen(&mut |declaration| {
                            declared_blocks.push(declaration.answer.id);
                            Ok(())
                        }));
                    });
                }
                for fluid in mekanism::fluids::all() {
                    let rid = fluid.entry.registry_id();
                    let id = format!("{}:{}", rid.namespace_str(), rid.path_str());
                    if !declared_blocks.iter().any(|existing| existing == &id) {
                        declared_blocks.push(id);
                    }
                }
                for extra in [
                    "minecraft:air",
                    "minecraft:stone",
                    "mekanism:bounding_block",
                ] {
                    if !declared_blocks.iter().any(|id| id == extra) {
                        declared_blocks.push(extra.to_owned());
                    }
                }
                mod_api::__private::part_tests::install_parts_fixture(&make_mods(true)).unwrap();
                let block_refs: Vec<&str> = declared_blocks.iter().map(String::as_str).collect();
                mekanism_test_host::resolve_all_block_parts(&block_refs);
                mod_api::__private::resolve_block_entity_types(
                    [
                        "mekanism:enrichment_chamber",
                        "mekanism:qio_importer",
                        "mekanism:qio_exporter",
                        "mekanism:qio_dashboard",
                        "mekanism:qio_drive_array",
                    ],
                    |_| Some(()),
                )
                .expect("resolve multiplayer BE types");

                let mut host = TestHost::default();
                let overworld = host.fake.level.level();
                host.index_attachments(AttachmentHolder::Level(overworld));
                let mut items: Vec<Identifier> = [
                    "minecraft:stone",
                    "minecraft:diamond",
                    "minecraft:iron_ingot",
                    "minecraft:emerald",
                    "minecraft:diamond_sword",
                    "mekanism:qio_drive_base",
                    "mekanism:portable_qio_dashboard",
                ]
                .into_iter()
                .map(|id| Identifier::parse(id).expect("valid test item id"))
                .collect();
                items.extend(
                    mekanism::items::all()
                        .into_iter()
                        .map(|item| Identifier::parse(&item.id).expect("valid declared item id")),
                );
                items.extend(
                    declared_blocks
                        .iter()
                        .map(|id| Identifier::parse(id).expect("valid declared block item id")),
                );
                for fluid in mekanism::fluids::all() {
                    if fluid.properties.world_fluid.bucket {
                        let rid = fluid.entry.registry_id();
                        let bucket = format!("{}:{}_bucket", rid.namespace_str(), rid.path_str());
                        items.push(Identifier::parse(&bucket).expect("valid fluid bucket id"));
                    }
                }
                items.sort_by(|a, b| a.as_str().cmp(b.as_str()));
                items.dedup();
                host.fake.registries.resolve_items(items).unwrap();
                for (id, max) in [
                    ("minecraft:stone", 64),
                    ("minecraft:diamond", 64),
                    ("minecraft:iron_ingot", 64),
                    ("minecraft:emerald", 64),
                    ("minecraft:diamond_sword", 1),
                    ("mekanism:qio_drive_base", 1),
                    ("mekanism:portable_qio_dashboard", 1),
                ] {
                    host.fake.registries.item_component(
                        id,
                        "minecraft:max_stack_size",
                        Tag::Int(max),
                    );
                }
                host.fake.resolve_entity_types().unwrap();

                mod_api::dispatch_server_started(&mut host, false);
                let _ = f(&mut host, &security);
                mod_api::dispatch_server_stopped(&mut host, false);
                mekanism::player_state().clear(false);
                PlayerState::client().clear(false);
            });
        });
    }

    struct TestResidentData {
        id: String,
        nbt: Compound,
        data_slots: Vec<i32>,
        items: Vec<Option<ItemStack>>,
    }

    impl ResidentBlockEntity for TestResidentData {
        fn id(&self) -> &str {
            &self.id
        }
        fn data_slots(&self) -> &[i32] {
            &self.data_slots
        }
        fn set_data_slot(&mut self, slot: u32, value: i32) -> bool {
            let Some(entry) = self.data_slots.get_mut(slot as usize) else {
                return false;
            };
            if *entry == value {
                return false;
            }
            *entry = value;
            true
        }
        fn set_data_slots(&mut self, data: &[i32]) -> bool {
            if self.data_slots == data {
                return false;
            }
            self.data_slots = data.to_vec();
            true
        }
        fn nbt(&self) -> &Compound {
            &self.nbt
        }
        fn set_nbt(&mut self, key: JavaString, value: Option<Tag>) -> bool {
            match value {
                Some(v) => self.nbt.insert(key, v).is_none(),
                None => self.nbt.remove(&key).is_some(),
            }
        }
        fn item_slots(&self) -> usize {
            self.items.len()
        }
        fn item_slot(&self, _: u32) -> Option<(&str, u32)> {
            None
        }
        fn copy_item_slot(&self, slot: u32) -> Option<ItemStack> {
            self.items.get(slot as usize).and_then(Clone::clone)
        }
        fn set_item_slot(
            &mut self,
            slot: u32,
            stack: Option<ItemStack>,
        ) -> Result<bool, BlockEntityItemError> {
            let slots = self.items.len() as u32;
            let entry = self
                .items
                .get_mut(slot as usize)
                .ok_or(BlockEntityItemError::SlotOutOfBounds { slot, slots })?;
            let changed = *entry != stack;
            *entry = stack;
            Ok(changed)
        }
        fn set_client_update_fields(&mut self, _: Compound) {}
    }

    struct DynBeAccess<'a> {
        host: &'a mut dyn ServerHost,
        entity: BlockEntityRef,
        state: BlockState,
        data: &'a mut TestResidentData,
    }

    impl BlockEntityAccess for DynBeAccess<'_> {
        fn with_view(&mut self, f: &mut dyn FnMut(BlockEntityView<'_>)) {
            f(BlockEntityView::new(self.entity, self.state, self.data));
        }
        fn host(&mut self) -> &mut dyn ServerHost {
            self.host
        }
        fn with_current_transaction_scope(
            &mut self,
            _: &mut dyn for<'loan> FnMut(
                &'loan mut dyn BlockEntityAccess,
                &'loan TransactionContext,
            ),
        ) -> Result<(), TransactionUnavailable> {
            Err(TransactionUnavailable)
        }
        fn with_transaction_scope(
            &mut self,
            _: &mut dyn for<'loan> FnMut(
                &'loan mut dyn BlockEntityAccess,
                &'loan TransactionContext,
            ) -> bool,
        ) -> Result<bool, TransactionScopeError> {
            Err(TransactionScopeError::Unavailable)
        }
    }

    struct TestBeAccess<'a> {
        host: &'a mut TestHost,
        entity: BlockEntityRef,
        state: BlockState,
        data: TestResidentData,
    }

    impl BlockEntityAccess for TestBeAccess<'_> {
        fn with_view(&mut self, f: &mut dyn FnMut(BlockEntityView<'_>)) {
            f(BlockEntityView::new(
                self.entity,
                self.state,
                &mut self.data,
            ));
        }
        fn host(&mut self) -> &mut dyn ServerHost {
            self.host
        }
        fn with_current_transaction_scope(
            &mut self,
            _: &mut dyn for<'loan> FnMut(
                &'loan mut dyn BlockEntityAccess,
                &'loan TransactionContext,
            ),
        ) -> Result<(), TransactionUnavailable> {
            Err(TransactionUnavailable)
        }
        fn with_transaction_scope(
            &mut self,
            callback: &mut dyn for<'loan> FnMut(
                &'loan mut dyn BlockEntityAccess,
                &'loan TransactionContext,
            ) -> bool,
        ) -> Result<bool, TransactionScopeError> {
            let entity = self.entity;
            let state = self.state;
            let data = &mut self.data;
            let outcome = self.host.transaction(|host, tx| -> Result<bool, ()> {
                let mut inner = DynBeAccess {
                    host,
                    entity,
                    state,
                    data,
                };
                if callback(&mut inner, tx) {
                    Ok(true)
                } else {
                    Err(())
                }
            });
            match outcome {
                Ok(committed) => Ok(committed),
                Err(TransactionError::Aborted(())) => Ok(false),
                Err(_) => Err(TransactionScopeError::Unavailable),
            }
        }
    }

    fn install_machine(
        host: &mut TestHost,
        level: LevelRef,
        id: &'static str,
        pos: [i32; 3],
    ) -> (BlockEntityRef, MachineAttachment) {
        let block_key: BlockKey = host
            .block_key(id)
            .unwrap_or_else(|| panic!("missing block key for {id}"));
        let state = mod_api::__private::block_state_from_ordinal(block_key, 0);
        host.state_properties
            .entry(state)
            .or_default()
            .insert("facing".to_owned(), "north".to_owned());
        host.block_states_at.insert((level, pos), state);
        host.fake.level.set_block(pos, id);
        host.fake.level.block_entity(pos).of_type(id);
        let entity = host.block_entity(level, pos).expect("placed block entity");
        host.index_attachments(AttachmentHolder::BlockEntity(entity));
        let engine_slots = match id {
            "mekanism:enrichment_chamber" => 3,
            "mekanism:qio_drive_array" => 12,
            "mekanism:qio_dashboard" => 30,
            _ => 0,
        };
        for slot in 0..engine_slots {
            host.slots.insert((entity, slot as u32), Ok(None));
        }
        let kind = entity.kind(&host.fake).expect("BE type kind");
        let mut access = TestBeAccess {
            host,
            entity,
            state,
            data: TestResidentData {
                id: id.to_owned(),
                nbt: Compound::new(),
                data_slots: Vec::new(),
                items: vec![None; engine_slots],
            },
        };
        mod_api::dispatch_block_entity_on_load(mod_api::__private::BlockEntityOnLoadCall {
            id: kind,
            subject: BlockEntitySideScope::Server(BlockEntityScope::new(&mut access)),
        });
        let value = machine_of(host, entity).expect("production MachinePart installs machine");
        (entity, value)
    }

    fn open_block_menu(
        host: &mut TestHost,
        player: PlayerRef,
        dimension: &str,
        menu_type: &str,
        pos: [i32; 3],
        window_id: i32,
        generation: u64,
    ) -> (MenuRef, MenuOpening) {
        let level = host.level(dimension).expect("level open");
        let entity = host.block_entity(level, pos).expect("block entity at pos");
        let menu = mod_api::__private::game::menu_ref(player, window_id, generation);
        let opening = mod_api::__private::game::menu_opening(window_id, generation);
        host.index_attachments(AttachmentHolder::Menu(menu));
        host.opened_block_menus
            .insert(player.uuid(), (entity, menu));
        match menu_type {
            "mekanism:qio_importer" | "mekanism:qio_exporter" => {
                host.menu_block_slots
                    .insert(menu, (entity, vec![None, None]));
                host.menu_player_slot_base.insert(menu, 2);
            }
            "mekanism:enrichment_chamber" => {
                host.menu_block_slots
                    .insert(menu, (entity, vec![None, None, Some(0), Some(1), Some(2)]));
                host.menu_player_slot_base.insert(menu, 5);
            }
            _ => {
                host.menu_player_slot_base.insert(menu, 30);
            }
        }
        mod_api::dispatch_player_container_open(
            host,
            player.uuid(),
            "Player",
            dimension,
            menu_type,
            Some(pos),
            Some(menu),
        );
        (menu, opening)
    }

    fn close_block_menu(
        host: &mut TestHost,
        player: PlayerRef,
        menu_type: &str,
        pos: [i32; 3],
        menu: MenuRef,
    ) {
        if host
            .opened_block_menus
            .get(&player.uuid())
            .is_some_and(|&(_, open)| open == menu)
        {
            host.opened_block_menus.remove(&player.uuid());
        }
        mod_api::dispatch_player_container_close(host, player, menu_type, Some(pos), Some(menu));
    }

    fn tick_server_end(host: &mut TestHost) {
        mekanism::server::server_tick(
            host,
            ServerTickPhase::ServerTickEnd {
                world_running: true,
            },
        );
    }

    fn qio_add(
        host: &mut TestHost,
        store: &Arc<QioStore>,
        item: &ItemResource,
        amount: i32,
    ) -> i32 {
        host.transaction(|host, tx| store.add_item(host, tx, item, amount))
            .unwrap()
    }

    fn qio_remove(
        host: &mut TestHost,
        store: &Arc<QioStore>,
        item: &ItemResource,
        amount: i32,
    ) -> i32 {
        host.transaction(|host, tx| store.remove_by_type(host, tx, item, amount))
            .unwrap()
    }

    fn qio_filter(host: &TestHost, item_id: &str) -> FilterKind {
        let key = host
            .fake
            .item_key(&Identifier::parse(item_id).unwrap())
            .unwrap();
        let res = ItemResource::of(&ItemStack::new(key, 1).unwrap());
        FilterKind::QioItemStack(QioItemStackFilter::with(true, Some(res), false))
    }

    /// Simulates one client's local payload router for `mekanism:update_container`: verifies the
    /// packet's recipient UUID, checks the client's active `MenuOpening` (window + generation)
    /// and non-spectator state (`PacketUpdateContainer#handle`, `tile.rs:145-159`), and applies
    /// decoded properties ONLY on exact `(window_id, generation)` match.
    fn route_container_packet_to_client(
        client_player: PlayerRef,
        live_opening: Option<MenuOpening>,
        is_spectator: bool,
        client_store: &MenuPayloads,
        recipient: PlayerRef,
        wire_bytes: &[u8],
    ) -> bool {
        if recipient != client_player {
            return false;
        }
        let decoded = mod_api::wire::Reader::decode::<UpdateContainer>(wire_bytes)
            .expect("wire UpdateContainer decodes");
        if live_opening != Some(decoded.menu) || is_spectator {
            return false;
        }
        for datum in &decoded.data {
            if let PropertyData::ByteArray { property, value } = datum {
                client_store.set(*property, value.clone());
            }
        }
        true
    }

    /// Simulates one client's local payload router for `mekanism:update_qio` and
    /// `mekanism:kill_qio` (`qio.rs:51-103`): checks recipient UUID and exact `(window_id,
    /// generation)` opening match before applying item deltas or clearing the view.
    fn route_qio_packet_to_client(
        host: &TestHost,
        client_player: PlayerRef,
        live_opening: Option<MenuOpening>,
        client_view: &mut ClientView,
        channel_id: &str,
        recipient: PlayerRef,
        wire_bytes: &[u8],
    ) -> bool {
        if recipient != client_player {
            return false;
        }
        match channel_id {
            UPDATE_ITEM_VIEWER_ID => {
                let packet = mod_api::wire::Reader::decode::<ViewerPacket>(wire_bytes)
                    .expect("wire ViewerPacket decodes");
                if live_opening != Some(packet.opening) {
                    return false;
                }
                let changes = packet
                    .items
                    .into_iter()
                    .map(|(uuid, stack, count)| {
                        let id = stack.item().id(host).expect("QIO item id");
                        ViewerRow {
                            uuid,
                            name: Identifier::parse(id).expect("valid item id"),
                            stack,
                            count,
                        }
                    })
                    .collect();
                client_view.apply(
                    packet.replace,
                    packet.frequency_name,
                    changes,
                    packet.count_capacity,
                    packet.type_capacity,
                );
                true
            }
            KILL_QIO_ID => {
                let opening = mod_api::wire::Reader::decode::<MenuOpening>(wire_bytes)
                    .expect("wire kill_qio decodes");
                if live_opening != Some(opening) {
                    return false;
                }
                client_view.clear();
                true
            }
            _ => false,
        }
    }

    /// Creates a shared public `QioFrequency` backed by an installed base QIO drive (16,000 items /
    /// 128 types) on `drive_pos` and selects it on `dashboard_entity`.
    fn setup_shared_qio_frequency(
        host: &mut TestHost,
        level: LevelRef,
        owner: PlayerRef,
        freq_name: &str,
        drive_pos: [i32; 3],
        dashboard_pos: [i32; 3],
    ) -> (
        mod_api::BlockEntityRef,
        mod_api::BlockEntityRef,
        Arc<QioStore>,
    ) {
        let (drive_entity, _) = install_machine(host, level, "mekanism:qio_drive_array", drive_pos);
        let (dash_entity, dash_machine) =
            install_machine(host, level, "mekanism:qio_dashboard", dashboard_pos);
        for slot in 0..30 {
            host.slots.insert((dash_entity, slot), Ok(None));
        }

        let identity =
            FrequencyIdentity::named(freq_name, SecurityModeName::Public, Some(owner.uuid()))
                .expect("valid QIO frequency name");

        let store = {
            let mut guard = lock_machine(&dash_machine);
            let tile = guard.qio_tile_mut().expect("dashboard QioTile");
            tile.tick_frequency(host, level, dashboard_pos);
            tile.frequency().set_frequency_from_data(
                host,
                FrequencyType::Qio,
                &identity,
                Some(owner.uuid()),
            );
            tile.tick_frequency(host, level, dashboard_pos);
            let _ = tile
                .dashboard_viewer(host, level, dash_entity)
                .expect("dashboard viewer binds slots and resolves shared frequency");
            tile.store()
                .expect("dashboard must resolve the live shared QioStore")
        };

        let drive_key = host
            .fake
            .item_key(&Identifier::parse("mekanism:qio_drive_base").unwrap())
            .unwrap();
        let drive_base = ItemResource::of(&ItemStack::of(drive_key));
        let drive_res = drive_stack_with(
            &drive_base,
            DriveContents::EMPTY,
            DriveMetadata {
                count: 0,
                types: 0,
                capacity: DriveCapacity {
                    count: 16_000,
                    types: 128,
                },
            },
        )
        .expect("patched drive stack");
        let drive_slot = QioDriveSlot::new(0, 0, 0);
        drive_slot
            .slot()
            .set_contents(LargeResourceStack::of(drive_res.clone(), 1).unwrap(), None)
            .unwrap();
        store
            .add_drive(
                host,
                QioDriveKey::new(drive_entity, 0),
                drive_slot,
                &drive_res,
            )
            .expect("attach QIO drive to shared frequency");

        (drive_entity, dash_entity, store)
    }

    // -------------------------------------------------------------------------
    // 1. Independent windows & concurrent changes + security/chunk entitlement
    // -------------------------------------------------------------------------
    #[test]
    fn independent_windows_and_concurrent_changes_only_reach_entitled_live_viewers() {
        with_multiplayer_world(
            "P84_TEST_WINDOWS",
            &["mekanism:qio_importer", "mekanism:enrichment_chamber"],
            |host, security| {
                let overworld = host.fake.level.level();
                let nether_ref = LevelRef::new(overworld.epoch(), DimensionKey::NETHER);
                host.extra_levels.push(nether_ref);

                host.fake.players.join(1001, 101, overworld);
                host.fake.players.join(1002, 102, overworld);
                host.fake.players.join(1003, 103, overworld);
                host.fake.players.join(1004, 104, nether_ref);
                let player_a = host.player(1001).unwrap();
                let player_b = host.player(1002).unwrap();
                let player_c = host.player(1003).unwrap();
                let player_nether = host.player(1004).unwrap();

                // 1a) Shared QIO importer with Public access for A & B, plus a Private machine
                // denying unentitled Player C (`MekanismContainer.java:647-690`).
                let importer_pos = [4, 64, 8];
                let (_imp_entity, imp_machine) =
                    install_machine(host, overworld, "mekanism:qio_importer", importer_pos);
                security.entries.lock().unwrap().insert(
                    (DimensionKey::OVERWORLD, importer_pos),
                    (player_a.uuid(), SecurityMode::Public),
                );

                let f_stone = qio_filter(host, "minecraft:stone");
                let f_diamond = qio_filter(host, "minecraft:diamond");
                let f_iron = qio_filter(host, "minecraft:iron_ingot");

                let filters = lock_machine(&imp_machine)
                    .filter_manager()
                    .expect("QIO importer exposes FilterManager");
                filters.lock().unwrap().add_filter(f_stone);

                // Player A and Player B open independent windows with distinct window_id + gen.
                let (menu_a, opening_a) = open_block_menu(
                    host,
                    player_a,
                    "minecraft:overworld",
                    "mekanism:qio_importer",
                    importer_pos,
                    1,
                    11,
                );
                let (menu_b, opening_b) = open_block_menu(
                    host,
                    player_b,
                    "minecraft:overworld",
                    "mekanism:qio_importer",
                    importer_pos,
                    2,
                    22,
                );

                // Player C attempts to open a PRIVATE machine owned by Player A -> refused!
                let private_pos = [6, 64, 8];
                let (_priv_entity, _priv_machine) =
                    install_machine(host, overworld, "mekanism:qio_importer", private_pos);
                security.entries.lock().unwrap().insert(
                    (DimensionKey::OVERWORLD, private_pos),
                    (player_a.uuid(), SecurityMode::Private),
                );
                let (_menu_c, opening_c) = open_block_menu(
                    host,
                    player_c,
                    "minecraft:overworld",
                    "mekanism:qio_importer",
                    private_pos,
                    3,
                    33,
                );

                let store_a = MenuPayloads::default();
                let store_b = MenuPayloads::default();
                let store_c = MenuPayloads::default();

                // Tick 1: initial snapshots reach ONLY entitled live viewers A and B; Player C
                // receives ZERO packets because `Mekanism` denied the Private opening!
                host.fake.payloads.clear();
                tick_server_end(host);
                let mut got_a = 0usize;
                let mut got_b = 0usize;
                let mut got_c = 0usize;
                for record in &host.fake.payloads {
                    if record.id.0 != UPDATE_CONTAINER_ID {
                        continue;
                    }
                    assert_ne!(
                        record.player, player_c,
                        "private-denied Player C must receive ZERO container payloads"
                    );
                    if route_container_packet_to_client(
                        player_a,
                        Some(opening_a),
                        false,
                        &store_a,
                        record.player,
                        &record.bytes,
                    ) {
                        got_a += 1;
                    }
                    if route_container_packet_to_client(
                        player_b,
                        Some(opening_b),
                        false,
                        &store_b,
                        record.player,
                        &record.bytes,
                    ) {
                        got_b += 1;
                    }
                    if route_container_packet_to_client(
                        player_c,
                        Some(opening_c),
                        false,
                        &store_c,
                        record.player,
                        &record.bytes,
                    ) {
                        got_c += 1;
                    }
                }
                assert_eq!((got_a, got_b, got_c), (1, 1, 0));

                // Concurrent mutations before next tick: Player A adds diamond & iron filters,
                // Player B moves iron (index 2) to top -> final order [iron, stone, diamond].
                {
                    let mut guard = filters.lock().unwrap();
                    assert!(guard.add_filter(f_diamond));
                    assert!(guard.add_filter(f_iron));
                    assert!(apply_filter_interaction(
                        &mut guard,
                        GuiInteraction::MoveFilterToTop,
                        2,
                    ));
                }
                let expected_final =
                    mekanism_network::filter::filter_values(host, &filters.lock().unwrap())
                        .unwrap();
                assert_eq!(expected_final.len(), 3);

                host.fake.payloads.clear();
                tick_server_end(host);
                let mut recipients = Vec::new();
                for record in &host.fake.payloads {
                    if record.id.0 != UPDATE_CONTAINER_ID {
                        continue;
                    }
                    recipients.push(record.player.uuid());
                    route_container_packet_to_client(
                        player_a,
                        Some(opening_a),
                        false,
                        &store_a,
                        record.player,
                        &record.bytes,
                    );
                    route_container_packet_to_client(
                        player_b,
                        Some(opening_b),
                        false,
                        &store_b,
                        record.player,
                        &record.bytes,
                    );
                }
                recipients.sort_unstable();
                assert_eq!(recipients, vec![player_a.uuid(), player_b.uuid()]);
                for store in [&store_a, &store_b] {
                    let decoded = mod_api::wire::Reader::decode::<Vec<FilterValue>>(
                        &store.get(0).expect("property 0 filter list"),
                    )
                    .unwrap();
                    assert_eq!(decoded, expected_final);
                }

                // Switch importer security to Private mid-session: Player B loses entitlement on
                // the very next tick and receives ZERO further updates while Player A stays live!
                security.entries.lock().unwrap().insert(
                    (DimensionKey::OVERWORLD, importer_pos),
                    (player_a.uuid(), SecurityMode::Private),
                );
                {
                    let mut guard = filters.lock().unwrap();
                    assert!(apply_filter_interaction(
                        &mut guard,
                        GuiInteraction::MoveFilterDown,
                        0,
                    ));
                }
                let post_revoke =
                    mekanism_network::filter::filter_values(host, &filters.lock().unwrap())
                        .unwrap();
                host.fake.payloads.clear();
                tick_server_end(host);
                let post_recipients: Vec<u128> = host
                    .fake
                    .payloads
                    .iter()
                    .filter(|r| r.id.0 == UPDATE_CONTAINER_ID)
                    .map(|r| {
                        route_container_packet_to_client(
                            player_a,
                            Some(opening_a),
                            false,
                            &store_a,
                            r.player,
                            &r.bytes,
                        );
                        r.player.uuid()
                    })
                    .collect();
                assert_eq!(
                    post_recipients,
                    vec![player_a.uuid()],
                    "revoked Player B must receive ZERO updates while owner Player A receives the final value"
                );
                assert_eq!(
                    mod_api::wire::Reader::decode::<Vec<FilterValue>>(&store_a.get(0).unwrap())
                        .unwrap(),
                    post_revoke
                );

                close_block_menu(
                    host,
                    player_a,
                    "mekanism:qio_importer",
                    importer_pos,
                    menu_a,
                );
                close_block_menu(
                    host,
                    player_b,
                    "mekanism:qio_importer",
                    importer_pos,
                    menu_b,
                );

                // 1b) Concurrent machine panel sync (side config + ejector + energy) AND
                // `PacketUpdateTile` chunk-watcher filtering across dimensions.
                let chamber_pos = [20, 64, -20]; // chunk (1, -2)
                let (chamber_entity, chamber_machine) =
                    install_machine(host, overworld, "mekanism:enrichment_chamber", chamber_pos);
                let comp_host: Arc<dyn ComponentHost> =
                    Arc::new(DetachedHost::facing(Direction::North));
                let types = [TransmissionType::Item, TransmissionType::Energy];
                let config = Arc::new(TileComponentConfig::new(Arc::clone(&comp_host), &types));
                let ejector = Arc::new(
                    TileComponentEjector::new(Arc::clone(&comp_host))
                        .set_output_data(&config, &types),
                );
                gui_interaction::install(
                    chamber_entity,
                    Arc::new(TileInteraction::new(
                        comp_host,
                        TileFacts::default(),
                        SharedState::empty(),
                        Arc::clone(&config),
                        Arc::clone(&ejector),
                    )),
                );

                let (ch_menu_a, ch_open_a) = open_block_menu(
                    host,
                    player_a,
                    "minecraft:overworld",
                    "mekanism:enrichment_chamber",
                    chamber_pos,
                    4,
                    41,
                );
                let (ch_menu_b, ch_open_b) = open_block_menu(
                    host,
                    player_b,
                    "minecraft:overworld",
                    "mekanism:enrichment_chamber",
                    chamber_pos,
                    5,
                    52,
                );
                let tracking = container_tracking().expect("panel tracking installed");
                for viewer in [player_a, player_b] {
                    tracking.start_tracking(host, viewer, chamber_entity, 0, PanelTracker::Ejector);
                    tracking.start_tracking(
                        host,
                        viewer,
                        chamber_entity,
                        1,
                        PanelTracker::SideConfig,
                    );
                }
                host.fake.payloads.clear();
                config
                    .config_for(TransmissionType::Item)
                    .unwrap()
                    .set_data_type(DataType::Output, RelativeSide::Right);
                ejector.set_strict_input(true);
                {
                    let guard = lock_machine(&chamber_machine);
                    guard
                        .energy_container()
                        .unwrap()
                        .set_energy(9_876, None)
                        .unwrap();
                }
                tick_server_end(host);
                let ch_store_a = MenuPayloads::default();
                let ch_store_b = MenuPayloads::default();
                for record in &host.fake.payloads {
                    if record.id.0 != UPDATE_CONTAINER_ID {
                        continue;
                    }
                    route_container_packet_to_client(
                        player_a,
                        Some(ch_open_a),
                        false,
                        &ch_store_a,
                        record.player,
                        &record.bytes,
                    );
                    route_container_packet_to_client(
                        player_b,
                        Some(ch_open_b),
                        false,
                        &ch_store_b,
                        record.player,
                        &record.bytes,
                    );
                }
                for store in [&ch_store_a, &ch_store_b] {
                    let en = mod_api::wire::Reader::decode::<EnergyPanelSnapshot>(
                        &store.get(ENERGY_PANEL_PROPERTY as i16).unwrap(),
                    )
                    .unwrap();
                    assert_eq!(en.stored, 9_876);
                    let ej = mod_api::wire::Reader::decode::<EjectorPanelSnapshot>(
                        &store.get(EJECTOR_PANEL_PROPERTY as i16).unwrap(),
                    )
                    .unwrap();
                    assert!(ej.strict_input);
                    let sc = mod_api::wire::Reader::decode::<SideConfigPanelSnapshot>(
                        &store.get(SIDE_CONFIG_PANEL_PROPERTY as i16).unwrap(),
                    )
                    .unwrap();
                    let item_row = sc
                        .entries
                        .iter()
                        .find(|r| r.transmission == TransmissionType::Item.ordinal() as u8)
                        .unwrap();
                    assert_eq!(
                        item_row.sides[RelativeSide::Right.ordinal()],
                        DataType::Output.ordinal() as u8
                    );
                }

                // `PacketUpdateTile` reaches ONLY Overworld chunk (1, -2) watchers (A & B), never
                // Overworld non-tracker C or same-chunk Nether player!
                host.chunk_watchers
                    .insert(ChunkRef::new(overworld, [1, -2]), vec![player_a, player_b]);
                host.chunk_watchers
                    .insert(ChunkRef::new(overworld, [2, -2]), vec![player_c]);
                host.chunk_watchers
                    .insert(ChunkRef::new(nether_ref, [1, -2]), vec![player_nether]);
                let mut tag = Compound::new();
                tag.insert("active".into(), Tag::Byte(1));
                tag.insert("color".into(), Tag::String("aqua".into()));
                host.fake.payloads.clear();
                let sent = send_update_tile(
                    host,
                    overworld,
                    BlockPos::new(chamber_pos[0], chamber_pos[1], chamber_pos[2]),
                    tag.clone(),
                )
                .unwrap()
                .unwrap();
                assert_eq!(sent, 2);
                let tile_recipients: Vec<u128> = host
                    .fake
                    .payloads
                    .iter()
                    .filter(|r| r.id.0 == UPDATE_TILE_ID)
                    .map(|r| {
                        let decoded =
                            mod_api::wire::Reader::decode::<UpdateTile>(&r.bytes).unwrap();
                        assert_eq!(decoded.update_tag, tag);
                        r.player.uuid()
                    })
                    .collect();
                assert_eq!(tile_recipients, vec![player_a.uuid(), player_b.uuid()]);

                close_block_menu(
                    host,
                    player_a,
                    "mekanism:enrichment_chamber",
                    chamber_pos,
                    ch_menu_a,
                );
                close_block_menu(
                    host,
                    player_b,
                    "mekanism:enrichment_chamber",
                    chamber_pos,
                    ch_menu_b,
                );
            },
        );
    }

    // -------------------------------------------------------------------------
    // 2. Window reuse & stale update rejection (same numeric window_id, new gen)
    // -------------------------------------------------------------------------
    #[test]
    fn window_reuse_with_new_generation_rejects_stale_container_and_qio_updates() {
        with_multiplayer_world("P84_TEST_REUSE", &[], |host, _security| {
            let overworld = host.fake.level.level();
            host.fake.players.join(2001, 201, overworld);
            let player_a = host.player(2001).unwrap();
            host.player_game_modes.insert(player_a, GameMode::Survival);

            // 2a) Machine container (`PacketUpdateContainer`): open window_id=7, gen=1.
            let importer_pos = [10, 64, 10];
            let (_entity, machine) =
                install_machine(host, overworld, "mekanism:qio_importer", importer_pos);
            let filters = lock_machine(&machine)
                .filter_manager()
                .expect("importer FilterManager");
            let f_stone = qio_filter(host, "minecraft:stone");
            let f_diamond = qio_filter(host, "minecraft:diamond");
            let f_emerald = qio_filter(host, "minecraft:emerald");
            filters.lock().unwrap().add_filter(f_stone);

            let (old_menu, old_opening) = open_block_menu(
                host,
                player_a,
                "minecraft:overworld",
                "mekanism:qio_importer",
                importer_pos,
                7,
                1,
            );
            host.fake.payloads.clear();
            tick_server_end(host);
            let stale_packet = host
                .fake
                .payloads
                .iter()
                .find(|r| r.id.0 == UPDATE_CONTAINER_ID && r.player == player_a)
                .expect("initial wire UpdateContainer for (7, 1)")
                .bytes
                .clone();

            // Close (7, 1), mutate filter to [diamond], and REOPEN reusing EXACT window_id = 7
            // with new generation = 2!
            close_block_menu(
                host,
                player_a,
                "mekanism:qio_importer",
                importer_pos,
                old_menu,
            );
            filters.lock().unwrap().replace_filters(vec![f_diamond]);
            let expected_gen2 =
                mekanism_network::filter::filter_values(host, &filters.lock().unwrap()).unwrap();

            let (new_menu, new_opening) = open_block_menu(
                host,
                player_a,
                "minecraft:overworld",
                "mekanism:qio_importer",
                importer_pos,
                7,
                2,
            );
            assert_ne!(
                old_opening, new_opening,
                "new generation distinguishes same window_id"
            );

            host.fake.payloads.clear();
            tick_server_end(host);
            let fresh_packet = host
                .fake
                .payloads
                .iter()
                .find(|r| r.id.0 == UPDATE_CONTAINER_ID && r.player == player_a)
                .expect("fresh wire UpdateContainer for (7, 2)")
                .bytes
                .clone();

            // Route fresh (7, 2) packet -> client store holds [diamond].
            let live_store = MenuPayloads::default();
            assert!(route_container_packet_to_client(
                player_a,
                Some(new_opening),
                false,
                &live_store,
                player_a,
                &fresh_packet,
            ));
            assert_eq!(
                mod_api::wire::Reader::decode::<Vec<FilterValue>>(&live_store.get(0).unwrap())
                    .unwrap(),
                expected_gen2
            );

            // Late / reordered wire packet carrying the SAME numeric window_id=7 and OLD gen=1
            // MUST be rejected and NEVER overwrite [diamond] with [stone]!
            assert!(
                !route_container_packet_to_client(
                    player_a,
                    Some(new_opening),
                    false,
                    &live_store,
                    player_a,
                    &stale_packet,
                ),
                "stale (window=7, gen=1) payload must be rejected by reopened (window=7, gen=2)"
            );
            assert_eq!(
                mod_api::wire::Reader::decode::<Vec<FilterValue>>(&live_store.get(0).unwrap())
                    .unwrap(),
                expected_gen2,
                "reopened window state must remain untouched after stale packet arrival"
            );

            // Server-side late close for old (7, 1) MUST NOT evict the reopened (7, 2) session!
            close_block_menu(
                host,
                player_a,
                "mekanism:qio_importer",
                importer_pos,
                old_menu,
            );
            filters.lock().unwrap().replace_filters(vec![f_emerald]);
            let expected_after_late_close =
                mekanism_network::filter::filter_values(host, &filters.lock().unwrap()).unwrap();
            host.fake.payloads.clear();
            tick_server_end(host);
            let live_update = host
                .fake
                .payloads
                .iter()
                .find(|r| r.id.0 == UPDATE_CONTAINER_ID && r.player == player_a)
                .expect("late close of (7, 1) must leave (7, 2) live and receiving updates")
                .bytes
                .clone();
            assert!(route_container_packet_to_client(
                player_a,
                Some(new_opening),
                false,
                &live_store,
                player_a,
                &live_update,
            ));
            assert_eq!(
                mod_api::wire::Reader::decode::<Vec<FilterValue>>(&live_store.get(0).unwrap())
                    .unwrap(),
                expected_after_late_close
            );
            close_block_menu(
                host,
                player_a,
                "mekanism:qio_importer",
                importer_pos,
                new_menu,
            );

            // 2b) QIO viewer (`mekanism:update_qio` & `mekanism:kill_qio`) reusing window_id = 9:
            // a late `kill_qio(9, 1)` or stale `ViewerPacket(9, 1)` cannot touch live `(9, 2)`.
            let (_drive, _dash, store) = setup_shared_qio_frequency(
                host,
                overworld,
                player_a,
                "reuse-qio",
                [12, 64, 10],
                [13, 64, 10],
            );
            let stone_key = host
                .fake
                .item_key(&Identifier::parse("minecraft:stone").unwrap())
                .unwrap();
            let diamond_key = host
                .fake
                .item_key(&Identifier::parse("minecraft:diamond").unwrap())
                .unwrap();
            let stone_res = ItemResource::of(&ItemStack::of(stone_key));
            let diamond_res = ItemResource::of(&ItemStack::of(diamond_key));
            qio_add(host, &store, &stone_res, 5);

            let (qio_old_menu, qio_old_open) = open_block_menu(
                host,
                player_a,
                "minecraft:overworld",
                QIO_DASHBOARD,
                [13, 64, 10],
                9,
                1,
            );
            host.fake.payloads.clear();
            tick_server_end(host);
            let stale_qio_bytes = host
                .fake
                .payloads
                .iter()
                .find(|r| r.id.0 == UPDATE_ITEM_VIEWER_ID && r.player == player_a)
                .expect("initial QIO snapshot for (9, 1)")
                .bytes
                .clone();

            close_block_menu(host, player_a, QIO_DASHBOARD, [13, 64, 10], qio_old_menu);
            qio_add(host, &store, &diamond_res, 12);

            let (qio_new_menu, qio_new_open) = open_block_menu(
                host,
                player_a,
                "minecraft:overworld",
                QIO_DASHBOARD,
                [13, 64, 10],
                9,
                2,
            );
            host.fake.payloads.clear();
            tick_server_end(host);
            let fresh_qio_bytes = host
                .fake
                .payloads
                .iter()
                .find(|r| r.id.0 == UPDATE_ITEM_VIEWER_ID && r.player == player_a)
                .expect("fresh QIO snapshot for (9, 2)")
                .bytes
                .clone();

            let mut qio_view = ClientView::default();
            assert!(route_qio_packet_to_client(
                host,
                player_a,
                Some(qio_new_open),
                &mut qio_view,
                UPDATE_ITEM_VIEWER_ID,
                player_a,
                &fresh_qio_bytes,
            ));
            assert_eq!(qio_view.rows.len(), 2);

            // Stale `ViewerPacket(9, 1)` (replace=true with only 1 item) MUST be rejected!
            assert!(!route_qio_packet_to_client(
                host,
                player_a,
                Some(qio_new_open),
                &mut qio_view,
                UPDATE_ITEM_VIEWER_ID,
                player_a,
                &stale_qio_bytes,
            ));
            assert_eq!(qio_view.rows.len(), 2);

            // Stale `kill_qio(9, 1)` MUST NOT clear `(9, 2)`!
            let mut kill_writer = mod_api::wire::Writer::new();
            kill_writer.put(&qio_old_open);
            assert!(!route_qio_packet_to_client(
                host,
                player_a,
                Some(qio_new_open),
                &mut qio_view,
                KILL_QIO_ID,
                player_a,
                kill_writer.bytes(),
            ));
            assert_eq!(qio_view.rows.len(), 2);

            close_block_menu(host, player_a, QIO_DASHBOARD, [13, 64, 10], qio_new_menu);
        });
    }

    // -------------------------------------------------------------------------
    // 3. Viewer removal, player logout, and level/dimension change
    // -------------------------------------------------------------------------
    #[test]
    fn viewer_removal_logout_and_dimension_change_stop_updates_for_player_b_only() {
        with_multiplayer_world("P84_TEST_LIFECYCLE", &[], |host, _security| {
            let overworld = host.fake.level.level();
            let nether_ref = LevelRef::new(overworld.epoch(), DimensionKey::NETHER);
            host.extra_levels.push(nether_ref);

            host.fake.players.join(3001, 301, overworld);
            host.fake.players.join(3002, 302, overworld);
            let player_a = host.player(3001).unwrap();
            let player_b = host.player(3002).unwrap();

            let (_drive, _dash, store) = setup_shared_qio_frequency(
                host,
                overworld,
                player_a,
                "lifecycle-qio",
                [20, 64, 20],
                [21, 64, 20],
            );
            let stone_key = host
                .fake
                .item_key(&Identifier::parse("minecraft:stone").unwrap())
                .unwrap();
            let diamond_key = host
                .fake
                .item_key(&Identifier::parse("minecraft:diamond").unwrap())
                .unwrap();
            let stone_res = ItemResource::of(&ItemStack::of(stone_key));
            let diamond_res = ItemResource::of(&ItemStack::of(diamond_key));
            qio_add(host, &store, &stone_res, 10);

            // Both Player A and Player B open the shared QIO dashboard.
            let (menu_a, open_a) = open_block_menu(
                host,
                player_a,
                "minecraft:overworld",
                QIO_DASHBOARD,
                [21, 64, 20],
                1,
                1,
            );
            let (menu_b, open_b) = open_block_menu(
                host,
                player_b,
                "minecraft:overworld",
                QIO_DASHBOARD,
                [21, 64, 20],
                2,
                2,
            );
            assert_eq!(store.viewers().len(), 2);

            let mut view_a = ClientView::default();
            let mut view_b = ClientView::default();
            host.fake.payloads.clear();
            tick_server_end(host);
            for record in &host.fake.payloads {
                route_qio_packet_to_client(
                    host,
                    player_a,
                    Some(open_a),
                    &mut view_a,
                    &record.id.0,
                    record.player,
                    &record.bytes,
                );
                route_qio_packet_to_client(
                    host,
                    player_b,
                    Some(open_b),
                    &mut view_b,
                    &record.id.0,
                    record.player,
                    &record.bytes,
                );
            }
            assert_eq!(view_a.rows.len(), 1);
            assert_eq!(view_b.rows.len(), 1);

            // --- 3a) Explicit window close by Player B ---
            close_block_menu(host, player_b, QIO_DASHBOARD, [21, 64, 20], menu_b);
            assert_eq!(
                store.viewers(),
                vec![player_a],
                "closing Player B's dashboard immediately removes Player B from QioStore viewers"
            );
            qio_add(host, &store, &stone_res, 5); // 10 -> 15
            host.fake.payloads.clear();
            tick_server_end(host);
            let recipients_3a: Vec<u128> = host
                .fake
                .payloads
                .iter()
                .filter(|r| r.id.0 == UPDATE_ITEM_VIEWER_ID)
                .map(|r| {
                    route_qio_packet_to_client(
                        host,
                        player_a,
                        Some(open_a),
                        &mut view_a,
                        &r.id.0,
                        r.player,
                        &r.bytes,
                    );
                    r.player.uuid()
                })
                .collect();
            assert_eq!(recipients_3a, vec![player_a.uuid()]);
            assert_eq!(view_a.rows[0].count, 15);
            assert_eq!(view_b.rows[0].count, 10);

            // --- 3b) Dimension change by Player B (Overworld -> Nether) ---
            let (menu_b2, open_b2) = open_block_menu(
                host,
                player_b,
                "minecraft:overworld",
                QIO_DASHBOARD,
                [21, 64, 20],
                2,
                3,
            );
            assert_eq!(store.viewers().len(), 2);
            host.fake.payloads.clear();
            tick_server_end(host);
            let mut view_b2 = ClientView::default();
            for record in &host.fake.payloads {
                route_qio_packet_to_client(
                    host,
                    player_b,
                    Some(open_b2),
                    &mut view_b2,
                    &record.id.0,
                    record.player,
                    &record.bytes,
                );
            }
            assert_eq!(view_b2.rows[0].count, 15);

            // Both players activate jetpacks; Player A tracks Player B.
            mekanism::player_state().update(player_a.uuid(), GearType::Jetpack, true);
            mekanism::player_state().update(player_b.uuid(), GearType::Jetpack, true);
            let entity_b = player_b.body(host).expect("player B body").entity();
            host.trackers.insert(entity_b, vec![player_a]);

            // Player B moves to the Nether!
            host.fake.players.get_mut(player_b.uuid()).unwrap().level = nether_ref;
            mod_api::dispatch_player_changed_dimension(
                host,
                player_b.uuid(),
                "PlayerB",
                "minecraft:overworld",
                "minecraft:the_nether",
            );
            assert!(
                !mekanism::player_state().is_jetpack_on(player_b.uuid()),
                "dimension change clears Player B's server PlayerState"
            );
            assert!(
                mekanism::player_state().is_jetpack_on(player_a.uuid()),
                "dimension change for Player B must NOT touch Player A's PlayerState"
            );

            // Notify trackers of Player B's reset, then run server tick: `update_qio_openings`
            // sees `!accessible_block_entity` (wrong dimension), sends `mekanism:kill_qio(2, 3)`
            // to Player B and closes Player B's container!
            host.fake.payloads.clear();
            assert_eq!(
                send_player_reset_to_tracking(host, entity_b, player_b.uuid()).unwrap(),
                Ok(1)
            );
            tick_server_end(host);
            let saw_kill_b = host.fake.payloads.iter().any(|r| {
                r.id.0 == KILL_QIO_ID
                    && r.player == player_b
                    && route_qio_packet_to_client(
                        host,
                        player_b,
                        Some(open_b2),
                        &mut view_b2,
                        &r.id.0,
                        r.player,
                        &r.bytes,
                    )
            });
            assert!(
                saw_kill_b,
                "dimension-changed Player B must receive kill_qio"
            );
            assert!(
                view_b2.rows.is_empty(),
                "kill_qio must clear Player B's client QIO view"
            );
            assert_ne!(
                player_b.container_menu(host),
                Some(menu_b2),
                "dimension-changed Player B must no longer hold the closed QIO menu"
            );
            assert_eq!(
                player_b
                    .container_menu(host)
                    .and_then(|menu| menu.container_id(host)),
                None,
                "dimension-changed Player B must have no active open container id"
            );
            let saw_reset_for_a = host.fake.payloads.iter().any(|r| {
                r.id.0 == RESET_CLIENT_ID
                    && r.player == player_a
                    && mod_api::wire::Reader::decode::<ResetPlayerClient>(&r.bytes).unwrap()
                        == ResetPlayerClient {
                            uuid: player_b.uuid(),
                        }
            });
            assert!(saw_reset_for_a);

            // Next tick cleans Player B out of `QIO_OPENINGS` -> `store.close_item_viewer(B)`.
            qio_add(host, &store, &diamond_res, 4);
            host.fake.payloads.clear();
            tick_server_end(host);
            assert_eq!(
                store.viewers(),
                vec![player_a],
                "Player B must be removed from QioStore viewers after dimension change"
            );
            let recipients_3b: Vec<u128> = host
                .fake
                .payloads
                .iter()
                .filter(|r| r.id.0 == UPDATE_ITEM_VIEWER_ID)
                .map(|r| {
                    route_qio_packet_to_client(
                        host,
                        player_a,
                        Some(open_a),
                        &mut view_a,
                        &r.id.0,
                        r.player,
                        &r.bytes,
                    );
                    r.player.uuid()
                })
                .collect();
            assert_eq!(recipients_3b, vec![player_a.uuid()]);
            assert_eq!(view_a.rows.len(), 2);

            // --- 3c) Player B returns, opens menu + gear, then logs out ---
            host.fake.players.get_mut(player_b.uuid()).unwrap().level = overworld;
            let (menu_b3, _open_b3) = open_block_menu(
                host,
                player_b,
                "minecraft:overworld",
                QIO_DASHBOARD,
                [21, 64, 20],
                2,
                4,
            );
            assert_eq!(store.viewers().len(), 2);

            // Gear state active on both A and B on Player A's client view.
            let (_, data_a) = mekanism::player_state().update(
                player_a.uuid(),
                GearType::GravitationalModulator,
                true,
            );
            let (_, data_b) =
                mekanism::player_state().update(player_b.uuid(), GearType::ScubaMask, true);
            let entity_b = player_b.body(host).expect("player B body").entity();
            host.trackers.insert(entity_b, vec![player_a]);
            host.fake.payloads.clear();
            assert_eq!(
                send_player_data_to_tracking(host, entity_b, &data_b).unwrap(),
                Ok(1)
            );
            assert_eq!(host.fake.payloads[0].id.0, PLAYER_DATA_ID);
            assert_eq!(host.fake.payloads[0].player, player_a);
            PlayerState::client().receive(host, data_a);
            PlayerState::client().receive(host, data_b);
            assert!(PlayerState::client().is_gravitational_modulation_on(player_a.uuid()));
            assert!(PlayerState::client().is_scuba_mask_on(player_b.uuid()));

            // Player B logs out: container closes, `player_logged_out` clears server `PlayerState`
            // and `key_map`, handle becomes stale, and `ResetPlayerClient(B)` clears ONLY B on
            // Player A's client!
            mekanism::key_map().update(player_b.uuid(), 1, true);
            close_block_menu(host, player_b, QIO_DASHBOARD, [21, 64, 20], menu_b3);
            mod_api::dispatch_player_logged_out(host, player_b.uuid(), "PlayerB");
            host.fake.players.get_mut(player_b.uuid()).unwrap().entity = 309; // stale epoch
            host.trackers.remove(&entity_b);

            assert!(!mekanism::player_state().is_scuba_mask_on(player_b.uuid()));
            assert!(mekanism::player_state().is_gravitational_modulation_on(player_a.uuid()));
            assert!(!mekanism::key_map().has(player_b.uuid(), 1));
            assert_eq!(store.viewers(), vec![player_a]);

            // Broadcast reset reaches Player A; applying it on Player A's client clears ONLY B!
            host.fake.payloads.clear();
            let _ = send_player_reset_to_all(host, player_b.uuid())
                .unwrap()
                .unwrap();
            let reset_for_a = host
                .fake
                .payloads
                .iter()
                .find(|r| r.id.0 == RESET_CLIENT_ID && r.player == player_a)
                .expect("Player A receives ResetPlayerClient for logged-out Player B");
            let decoded_reset =
                mod_api::wire::Reader::decode::<ResetPlayerClient>(&reset_for_a.bytes).unwrap();
            assert_eq!(decoded_reset.uuid, player_b.uuid());
            PlayerState::client().clear_player(decoded_reset.uuid, Some(player_a.uuid()));
            assert!(!PlayerState::client().is_scuba_mask_on(player_b.uuid()));
            assert!(
                PlayerState::client().is_gravitational_modulation_on(player_a.uuid()),
                "resetting logged-out Player B must never corrupt Player A's client state"
            );

            // Subsequent QIO item update reaches ONLY Player A, ZERO packets to logged-out Player B.
            qio_add(host, &store, &diamond_res, 6); // 4 -> 10
            host.fake.payloads.clear();
            tick_server_end(host);
            let final_recipients: Vec<u128> = host
                .fake
                .payloads
                .iter()
                .filter(|r| r.id.0 == UPDATE_ITEM_VIEWER_ID)
                .map(|r| {
                    route_qio_packet_to_client(
                        host,
                        player_a,
                        Some(open_a),
                        &mut view_a,
                        &r.id.0,
                        r.player,
                        &r.bytes,
                    );
                    r.player.uuid()
                })
                .collect();
            assert_eq!(final_recipients, vec![player_a.uuid()]);
            assert_eq!(
                view_a
                    .rows
                    .iter()
                    .find(|row| row.name.as_str() == "minecraft:diamond")
                    .map(|row| row.count),
                Some(10)
            );

            close_block_menu(host, player_a, QIO_DASHBOARD, [21, 64, 20], menu_a);
        });
    }

    // -------------------------------------------------------------------------
    // 4. Portable QIO interoperability + `PortableHandGuard` + `GAP(B5)`
    // -------------------------------------------------------------------------
    #[test]
    fn portable_qio_interoperates_with_block_dashboard_and_enforces_hand_guard_b5_boundary() {
        with_multiplayer_world("P84_TEST_PORTABLE_QIO", &[], |host, _security| {
            let overworld = host.fake.level.level();
            host.fake.players.join(4001, 401, overworld);
            host.fake.players.join(4002, 402, overworld);
            let player_a = host.player(4001).unwrap();
            let player_b = host.player(4002).unwrap();

            // Shared QIO frequency backed by a real drive array + block QIO dashboard for Player A.
            let (_drive, _dash, store) = setup_shared_qio_frequency(
                host,
                overworld,
                player_a,
                "shared-portable",
                [30, 64, 30],
                [31, 64, 30],
            );
            let diamond_key = host
                .fake
                .item_key(&Identifier::parse("minecraft:diamond").unwrap())
                .unwrap();
            let stone_key = host
                .fake
                .item_key(&Identifier::parse("minecraft:stone").unwrap())
                .unwrap();
            let sword_key = host
                .fake
                .item_key(&Identifier::parse("minecraft:diamond_sword").unwrap())
                .unwrap();
            let portable_key = host
                .fake
                .item_key(&Identifier::parse(PORTABLE_QIO_DASHBOARD).unwrap())
                .unwrap();

            let diamond_res = ItemResource::of(&ItemStack::of(diamond_key));

            // Player A opens the placed block QIO Dashboard (window 10, gen 1).
            let (block_menu_a, open_a) = open_block_menu(
                host,
                player_a,
                "minecraft:overworld",
                QIO_DASHBOARD,
                [31, 64, 30],
                10,
                1,
            );

            // Player B holds a Portable QIO Dashboard in Hand::Main, captures `PortableHandGuard`,
            // opens `mekanism:portable_qio_dashboard`, and joins the SAME shared `QioStore`.
            let mut portable_stack = ItemStack::new(portable_key, 1).unwrap();
            portable_stack
                .set(&descriptors::OWNER, player_b.uuid())
                .expect("stamp owner on portable dashboard");
            player_b
                .set_inventory_slot(host, 0, Some(portable_stack))
                .unwrap();
            let guard = PortableHandGuard::capture(host, player_b, Hand::Main)
                .expect("valid held portable dashboard captures guard");

            let portable_menu_type = host
                .fake
                .registries
                .menu_type(PORTABLE_QIO_DASHBOARD, 0)
                .expect("register portable_qio_dashboard menu type");
            let portable_menu_b = player_b
                .open_mod_menu(
                    host,
                    ModMenuOpen::new(portable_menu_type, Text::literal("Portable QIO")),
                )
                .unwrap()
                .expect("open portable dashboard menu");
            let open_b = portable_menu_b
                .opening(host)
                .expect("portable menu has live MenuOpening");
            store.open_item_viewer(player_b);
            assert_eq!(store.viewers().len(), 2);

            let mut view_a = ClientView::default();
            let mut view_b = ClientView::default();

            let sync_both = |host: &mut TestHost,
                             view_a: &mut ClientView,
                             view_b: &mut ClientView,
                             portable_live: bool,
                             replace_b: bool| {
                let portable_rows = store.stored_uuid_counts();
                host.fake.payloads.clear();
                tick_server_end(host);
                if portable_live && store.viewers().contains(&player_b) {
                    let items = portable_rows
                        .into_iter()
                        .map(|(uuid, count)| {
                            let res = store.lookup().type_by_uuid(uuid).unwrap();
                            (uuid, res.as_stack().clone(), count)
                        })
                        .collect();
                    let pkt = ViewerPacket {
                        opening: open_b,
                        replace: replace_b,
                        frequency_name: Some("shared-portable".into()),
                        items,
                        count_capacity: store.total_count_capacity(),
                        type_capacity: store.total_type_capacity(),
                    };
                    send_qio_viewer_packet(host, player_b, &pkt)
                        .unwrap()
                        .unwrap();
                }
                for record in &host.fake.payloads {
                    route_qio_packet_to_client(
                        host,
                        player_a,
                        Some(open_a),
                        view_a,
                        &record.id.0,
                        record.player,
                        &record.bytes,
                    );
                    if portable_live {
                        route_qio_packet_to_client(
                            host,
                            player_b,
                            Some(open_b),
                            view_b,
                            &record.id.0,
                            record.player,
                            &record.bytes,
                        );
                    }
                }
            };

            // 4a) Player A inserts 16 diamonds via block dashboard -> BOTH viewers see 16.
            qio_add(host, &store, &diamond_res, 16);
            sync_both(host, &mut view_a, &mut view_b, true, true);
            assert_eq!(view_a.rows.len(), 1);
            assert_eq!(view_a.rows[0].count, 16);
            assert_eq!(view_b.rows.len(), 1);
            assert_eq!(view_b.rows[0].count, 16);

            // 4b) Player B extracts 6 diamonds via portable dashboard -> BOTH viewers see 10!
            let taken = qio_remove(host, &store, &diamond_res, 6);
            assert_eq!(taken, 6);
            sync_both(host, &mut view_a, &mut view_b, true, false);
            assert_eq!(view_a.rows[0].count, 10);
            assert_eq!(view_b.rows[0].count, 10);

            // 4c) Explicit `GAP(B5)` boundary while the exact portable dashboard is still held:
            // Back & mutable bound-hand crafting-grid writes MUST refuse without mutating hand or
            // replacing Player B's active menu!
            assert!(matches!(
                guard.prepare_back(host),
                Err(PortableDashboardRefusal::MutableBoundHandUnsupported)
            ));
            assert_eq!(
                guard.write_grid_slot(host, 0, 0, Some(&ItemStack::of(stone_key))),
                Err(PortableDashboardRefusal::MutableBoundHandUnsupported)
            );
            assert_eq!(
                handle_item_button(host, player_b, Hand::Main, ClickedItemButton::BackButton)
                    .unwrap(),
                ItemButtonOutcome::RefusedPortableBack(
                    PortableDashboardRefusal::MutableBoundHandUnsupported
                )
            );
            assert_eq!(player_b.container_menu(host), Some(portable_menu_b));
            assert_eq!(
                guard.validate_or_close(host, portable_menu_b, Some(&store)),
                PortableCloseOutcome::StillValid
            );

            // 4d) Replacing Player B's held item triggers P70's `PortableHandGuard` close/kill
            // boundary, leaving the replacement diamond sword completely safe while Player A
            // continues receiving live updates!
            let replacement_sword = ItemStack::new(sword_key, 1).unwrap();
            player_b
                .set_inventory_slot(host, 0, Some(replacement_sword.clone()))
                .unwrap();

            host.fake.payloads.clear();
            assert_eq!(
                guard.validate_or_close(host, portable_menu_b, Some(&store)),
                PortableCloseOutcome::ClosedHandReplaced
            );
            assert_eq!(
                store.viewers(),
                vec![player_a],
                "replacing Player B's held item retires Player B from QioStore viewers"
            );
            assert_ne!(
                player_b.container_menu(host),
                Some(portable_menu_b),
                "Player B's portable menu must close on hand replacement"
            );
            assert_eq!(
                player_b
                    .container_menu(host)
                    .and_then(|menu| menu.container_id(host)),
                None,
                "closed portable dashboard must leave Player B with no active open container id"
            );
            let saw_portable_kill = host.fake.payloads.iter().any(|r| {
                r.id.0 == KILL_QIO_ID
                    && r.player == player_b
                    && route_qio_packet_to_client(
                        host,
                        player_b,
                        Some(open_b),
                        &mut view_b,
                        &r.id.0,
                        r.player,
                        &r.bytes,
                    )
            });
            assert!(
                saw_portable_kill,
                "replacing held portable dashboard must emit kill_qio for Player B's opening"
            );
            assert!(view_b.rows.is_empty());

            // Replacement diamond sword is completely untouched in Player B's main hand!
            assert_eq!(
                guard
                    .place()
                    .with_stack(host, |view| view.project())
                    .flatten(),
                Some(replacement_sword),
                "replacement stack in Player B's hand must remain untouched"
            );

            // Further shared QIO mutation (10 -> 4) delivers ONLY to Player A's block dashboard,
            // ZERO packets to Player B!
            let taken2 = qio_remove(host, &store, &diamond_res, 6);
            assert_eq!(taken2, 6);
            host.fake.payloads.clear();
            tick_server_end(host);
            let post_swap_recipients: Vec<u128> = host
                .fake
                .payloads
                .iter()
                .filter(|r| r.id.0 == UPDATE_ITEM_VIEWER_ID)
                .map(|r| {
                    route_qio_packet_to_client(
                        host,
                        player_a,
                        Some(open_a),
                        &mut view_a,
                        &r.id.0,
                        r.player,
                        &r.bytes,
                    );
                    r.player.uuid()
                })
                .collect();
            assert_eq!(post_swap_recipients, vec![player_a.uuid()]);
            assert_eq!(view_a.rows[0].count, 4);

            close_block_menu(host, player_a, QIO_DASHBOARD, [31, 64, 30], block_menu_a);
        });
    }
}
