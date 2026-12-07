// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The menu's live server side: one [`OpenMenu`] per opening (`MekanismContainer`'s server half).
//!
//! A registered [`MenuAttachments`] puts the server state on the menu handle. Machine
//! broadcasts locate it through a block index of weak references. The engine owns the
//! attachment's lifetime, including blockless menus and reused window ids.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

use crate::selected_window::SelectedWindows;
use mod_api::{
    AttachmentDescriptor, AttachmentError, AttachmentKey, ClientHost, Host, MenuRef, Registrar,
    ServerHost,
};

/// One opening of one menu, as the server keeps it while it is open.
///
/// No `Debug`: the selected windows are a shared cell, and a handle's own fields are the game's
/// (`MenuRef`'s `Debug` names them).
#[derive(Clone)]
pub struct OpenMenu {
    /// The live menu handle this opening's state belongs to.
    pub menu: MenuRef,
    /// The player the menu belongs to, as the open hook named them; the menu's values are sent to
    /// them (`host.players().player(uuid)`).
    pub player: u128,
    /// The dimension the menu's block is in, as `player_container_open` named it; `None` for an
    /// entry no open hook made.
    pub dimension: Option<String>,
    /// The block the menu is of, when it is a block's menu (`None` for an item's, an entity's or a
    /// mod's blockless one).
    pub pos: Option<[i32; 3]>,
    /// The menu type the opening is (`player_container_open`'s `menu_type`, e.g.
    /// `mekanism:digital_miner_config`), as the open hook named it.
    ///
    /// A block with two menus over one block entity — the miner's own menu and its configuration
    /// window — is two openings at one place, and this is what tells them apart: a machine's tick
    /// pushes to the openings that are not its own (`has_other_menu`).
    pub menu_type: Option<String>,
    /// How many data values the opener passed (`ModMenuOpen::data`'s length), when the opener told
    /// the map (`declared`).
    ///
    /// The engine syncs a block entity's data vector only to a block menu, so a blockless window
    /// over the block is fed by the mod itself, bounded by what its type declares
    /// (`MenuDataRefusal::InvalidIndex`, `docs/gaps/triage-port-11.md`).
    pub declared: Option<i32>,
    /// Which popup window this opening has open, in a shared cell because the write comes from the
    /// window-select payload handler, which is handed the menu's state and not the map
    /// (`mekanism_network::to_server::misc::MenuWindows`).
    pub selected: Arc<Mutex<SelectedWindows>>,
    /// Whether this opening has had its full payload set (`sendAllDataToRemote`).
    ///
    /// Shared, because the send reads it off [`OpeningAt`] and no longer holds the map's lock: the
    /// first broadcast takes it with `swap`, so exactly one send is the full one.
    pub values_sent: Arc<AtomicBool>,
}

impl OpenMenu {
    /// The opening's selected windows, locked, with a poisoned lock read as the value it last
    /// wrote.
    pub fn selected(&self) -> MutexGuard<'_, SelectedWindows> {
        self.selected
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

type Entry = Arc<Mutex<OpenMenu>>;
type BlockIndex = HashMap<(String, [i32; 3]), Vec<Weak<Mutex<OpenMenu>>>>;

fn lock<T>(cell: &Mutex<T>) -> MutexGuard<'_, T> {
    cell.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn block_index() -> &'static Mutex<BlockIndex> {
    static BLOCKS: OnceLock<Mutex<BlockIndex>> = OnceLock::new();
    BLOCKS.get_or_init(Mutex::default)
}

fn new_entry(
    menu: MenuRef,
    player: u128,
    dimension: Option<&str>,
    pos: Option<[i32; 3]>,
    menu_type: Option<&str>,
) -> Entry {
    Arc::new(Mutex::new(OpenMenu {
        menu,
        player,
        dimension: dimension.map(str::to_owned),
        pos,
        menu_type: menu_type.map(str::to_owned),
        declared: None,
        selected: Arc::default(),
        values_sent: Arc::default(),
    }))
}

fn index(entry: &Entry, add: bool) {
    let key = {
        let state = lock(entry);
        state.dimension.clone().zip(state.pos)
    };
    let Some(key) = key else { return };
    let mut blocks = lock(block_index());
    if add {
        blocks.entry(key).or_default().push(Arc::downgrade(entry));
    } else if let Some(menus) = blocks.get_mut(&key) {
        menus.retain(|other| other.strong_count() > 0 && !other.ptr_eq(&Arc::downgrade(entry)));
        if menus.is_empty() {
            blocks.remove(&key);
        }
    }
}

/// The two sides have separate, unsynced storage for an opening.
#[derive(Clone)]
enum MenuAttachment {
    /// The screen reads its own selection. A window change travels through the select packet.
    Client(Arc<Mutex<SelectedWindows>>),
    /// A machine's open callback supplies the server metadata.
    Server(Arc<Mutex<OpenMenu>>),
}

fn menu_descriptor() -> AttachmentDescriptor<MenuAttachment> {
    AttachmentDescriptor::new("mekanism:open_menu", || {
        MenuAttachment::Client(Arc::default())
    })
}

/// The menu accessors issued by common registration.
#[derive(Clone)]
pub struct MenuAttachments(AttachmentKey<MenuAttachment>);

fn registered() -> &'static Mutex<Option<MenuAttachments>> {
    static KEY: Mutex<Option<MenuAttachments>> = Mutex::new(None);
    &KEY
}

/// Register the opening's unsaved attachment during common registration.
pub fn register(registrar: &mut dyn Registrar) -> Result<MenuAttachments, String> {
    let key = registrar.register_attachment_type(menu_descriptor())?;
    let holders = MenuAttachments(key);
    *lock(registered()) = Some(holders.clone());
    Ok(holders)
}

/// The current registration's menu state accessors.
pub fn menu_attachments() -> Option<MenuAttachments> {
    lock(registered()).clone()
}

impl MenuAttachments {
    fn entry(&self, host: &dyn Host, menu: MenuRef) -> Result<Option<Entry>, AttachmentError> {
        self.0.read(host, menu.holder(), |value| match value {
            Some(MenuAttachment::Server(entry)) => Some(entry.clone()),
            _ => None,
        })
    }

    /// Bind a screen to the selection stored on its client-side opening.
    pub fn client_selection(
        &self,
        host: &mut dyn ClientHost,
        menu: MenuRef,
    ) -> Result<Arc<Mutex<SelectedWindows>>, AttachmentError> {
        self.0.get(host, menu.holder(), |state| match state {
            MenuAttachment::Client(selected) => selected.clone(),
            MenuAttachment::Server(entry) => lock(entry).selected.clone(),
        })
    }

    /// Initialize this opening exactly once. Repeated notices preserve its selection.
    pub fn opened(
        &self,
        host: &mut dyn ServerHost,
        menu: MenuRef,
        player: u128,
        dimension: Option<&str>,
        pos: Option<[i32; 3]>,
        menu_type: Option<&str>,
    ) -> Result<(), AttachmentError> {
        if self.entry(host, menu)?.is_none() {
            let entry = new_entry(menu, player, dimension, pos, menu_type);
            self.0
                .set(host, menu.holder(), MenuAttachment::Server(entry.clone()))?;
            index(&entry, true);
        }
        Ok(())
    }

    /// Read the current opening for a payload or machine action.
    pub fn get(&self, host: &dyn Host, menu: MenuRef) -> Result<Option<OpenMenu>, AttachmentError> {
        Ok(self.entry(host, menu)?.map(|entry| lock(&entry).clone()))
    }

    /// Bound machine broadcasts by the opener's data slot count.
    pub fn declared(
        &self,
        host: &dyn Host,
        menu: MenuRef,
        slots: i32,
    ) -> Result<(), AttachmentError> {
        let entry = self
            .entry(host, menu)?
            .ok_or(AttachmentError::MissingHolder)?;
        lock(&entry).declared = Some(slots);
        Ok(())
    }

    /// Called while the close event still lends the old menu handle.
    pub fn closed(&self, host: &mut dyn ServerHost, menu: MenuRef) -> Result<(), AttachmentError> {
        if let Some(MenuAttachment::Server(entry)) = self.0.remove(host, menu.holder())? {
            index(&entry, false);
        }
        Ok(())
    }
}

/// One opening of the block at `dimension` and `pos`, as a machine's tick sends to it.
///
/// `take_unsent` claims the opening's first full send: it answers `true` once and `false` after,
/// so the first broadcast after the menu opens carries `take_all` and every later one only what
/// moved (`MekanismContainer.sendAllDataToRemote`, then `broadcastChanges`).
#[derive(Clone)]
pub struct OpeningAt {
    /// The opening's handle, which `opening(host)` turns into the payload's token.
    pub menu: MenuRef,
    /// The player the menu belongs to.
    pub player: u128,
    /// The menu type the opening is, as the open hook named it: a machine skips its own and feeds
    /// the block's other windows (`has_other_menu`).
    pub menu_type: Option<String>,
    /// The number of data values the opener passed, when it told the map (`declared`): the bound a
    /// window's own push respects.
    pub declared: Option<i32>,
    values_sent: Arc<AtomicBool>,
}

impl OpeningAt {
    /// Whether this call is the opening's first, taking it in the same step.
    pub fn take_unsent(&self) -> bool {
        !self.values_sent.swap(true, Ordering::Relaxed)
    }
}

/// The openings of the block at `dimension` and `pos`, in the order they opened.
///
/// A machine whose block has two menus (the miner's configuration window) sends to both; a block
/// with none answers an empty list, which is the common case and costs one hash.
pub fn openings_at(dimension: &str, pos: [i32; 3]) -> Vec<OpeningAt> {
    let mut result = Vec::new();
    visit_block(dimension, pos, |entry| {
        result.push(OpeningAt {
            menu: entry.menu,
            player: entry.player,
            menu_type: entry.menu_type.clone(),
            declared: entry.declared,
            values_sent: entry.values_sent.clone(),
        });
        false
    });
    result
}

fn visit_block(dimension: &str, pos: [i32; 3], mut visit: impl FnMut(&OpenMenu) -> bool) -> bool {
    let blocks = lock(block_index());
    blocks
        .get(&(dimension.to_owned(), pos))
        .is_some_and(|menus| {
            menus
                .iter()
                .filter_map(Weak::upgrade)
                .any(|entry| visit(&lock(&entry)))
        })
}

/// Whether a block's next broadcast must include all tracked values.
pub fn has_unsent(dimension: &str, pos: [i32; 3]) -> bool {
    visit_block(dimension, pos, |entry| {
        !entry.values_sent.load(Ordering::Relaxed)
    })
}

/// Whether another menu type is receiving this block's data.
pub fn has_other_menu(dimension: &str, pos: [i32; 3], own: &str) -> bool {
    visit_block(dimension, pos, |entry| {
        entry.menu_type.as_deref().is_some_and(|kind| kind != own)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selected_window::{SelectedWindowData, WindowType};
    use mod_api::PlayerRef;
    use mod_api::prelude::ServicesServerHost;

    /// An online player's handle, from the test host's own player table.
    fn player() -> PlayerRef {
        let mut host = mod_api::testing::FakeHost::new();
        let level = mod_api::LevelRef::new(
            mod_api::WorldEpoch::new(1),
            mod_api::DimensionKey::OVERWORLD,
        );
        host.players.join(7, 1, level);
        host.players().server_players()[0]
    }

    /// Two menu handles the game would issue for two openings of one window id: created through
    /// the API's hidden constructor for the values only the game names, because `MenuRef`'s fields
    /// are private and a mod cannot build one. The two differ in the generation, which is what
    /// makes them two keys, as a reused window id is two openings.
    ///
    /// The map is process-wide and tests run in parallel, so each test takes its own generation
    /// band and asserts only about its own entries; nothing clears the map under another test.
    fn handles(first: u64, second: u64) -> (PlayerRef, MenuRef, MenuRef) {
        let player = player();
        (
            player,
            mod_api::__private::game::menu_ref(player, 3, first),
            mod_api::__private::game::menu_ref(player, 3, second),
        )
    }

    // FakeHost lends one attachment map for all holders. This fixture lends a separate
    // engine map for each live opening, including different generations of one window id.
    #[derive(Default)]
    struct MenuHost(HashMap<mod_api::Holder, mod_api::Attachments>);

    impl Host for MenuHost {}
    impl ServerHost for MenuHost {}
    mod_api::impl_host_areas!(MenuHost, except(mod_state));
    mod_api::impl_server_host_areas!(MenuHost);

    impl mod_api::prelude::ModStateHost for MenuHost {
        fn attachments(&mut self) -> &mut dyn mod_api::AttachmentStore {
            self
        }
        fn attachments_read(&self) -> &dyn mod_api::AttachmentStoreRead {
            self
        }
    }

    impl mod_api::AttachmentHost for MenuHost {
        fn validate_attachment(&self, _: &str, _: &str, _: bool) -> Result<(), AttachmentError> {
            Ok(())
        }
        fn lent_attachments(
            &self,
            holder: mod_api::Holder,
        ) -> Result<Option<&mod_api::Attachments>, AttachmentError> {
            self.0
                .get(&holder)
                .map(Some)
                .ok_or(AttachmentError::MissingHolder)
        }
        fn attachments(
            &mut self,
            holder: mod_api::Holder,
            _: mod_api::AttachmentAccess,
        ) -> Result<&mut mod_api::Attachments, AttachmentError> {
            self.0
                .get_mut(&holder)
                .ok_or(AttachmentError::MissingHolder)
        }
    }

    #[test]
    fn closing_an_old_generation_preserves_the_new_openings_selection() {
        // MekanismContainer.java:392-423 stores selection on the container instance.
        let key = MenuAttachments(mod_api::testing::install_attachment_fixture(
            "mekanism",
            menu_descriptor(),
        ));
        let (player, first, second) = handles(101, 102);
        let mut host = MenuHost::default();
        let pos = [42, 66, 13];
        let dimension = "minecraft:overworld";
        for (menu, kind) in [
            (first, WindowType::Upgrade),
            (second, WindowType::SideConfig),
        ] {
            host.0.insert(menu.holder(), Default::default());
            key.opened(
                &mut host,
                menu,
                player.uuid(),
                Some(dimension),
                Some(pos),
                None,
            )
            .unwrap();
            let entry = key.get(&host, menu).unwrap().unwrap();
            assert_eq!(entry.selected().of(player.uuid()), None);
            entry
                .selected()
                .set_of(player.uuid(), Some(SelectedWindowData::of(kind)));
        }
        key.closed(&mut host, first).unwrap();
        host.0.remove(&first.holder());
        assert_eq!(
            key.closed(&mut host, first),
            Err(AttachmentError::MissingHolder)
        );
        assert!(matches!(
            key.get(&host, first),
            Err(AttachmentError::MissingHolder)
        ));
        assert_eq!(
            key.get(&host, second)
                .unwrap()
                .unwrap()
                .selected()
                .of(player.uuid()),
            Some(SelectedWindowData::of(WindowType::SideConfig))
        );
        let at = openings_at(dimension, pos);
        assert_eq!(at.len(), 1);
        assert_eq!(at[0].menu, second);
        key.closed(&mut host, second).unwrap();
        assert!(openings_at(dimension, pos).is_empty());
    }

    fn fixture(menus: &[MenuRef]) -> (MenuAttachments, MenuHost) {
        let key = MenuAttachments(mod_api::testing::install_attachment_fixture(
            "mekanism",
            menu_descriptor(),
        ));
        let mut host = MenuHost::default();
        for menu in menus {
            host.0.insert(menu.holder(), Default::default());
        }
        (key, host)
    }

    /// The entry carries the block the menu is of, which is how `transfer_recipe` finds the
    /// machine again, and closing drops it (`player_container_close`).
    #[test]
    fn an_entry_names_the_block_and_goes_on_close() {
        let (player, menu, _) = handles(201, 202);
        let (key, mut host) = fixture(&[menu]);
        key.opened(
            &mut host,
            menu,
            player.uuid(),
            Some("minecraft:overworld"),
            Some([-3, 64, 9]),
            Some("minecraft:generic_9x3"),
        )
        .unwrap();
        let entry = key.get(&host, menu).unwrap().expect("the opening");
        assert_eq!(entry.menu, menu);
        assert_eq!(entry.dimension.as_deref(), Some("minecraft:overworld"));
        assert_eq!(entry.pos, Some([-3, 64, 9]));
        key.closed(&mut host, menu).unwrap();
        assert!(key.get(&host, menu).unwrap().is_none());
    }

    /// A menu with no block (an item's, an entity's) still gets an entry: its window state is
    /// the menu's, and only the machine lookups need a position.
    #[test]
    fn a_menu_with_no_block_is_still_tracked() {
        let (player, menu, _) = handles(301, 302);
        let (key, mut host) = fixture(&[menu]);
        key.opened(
            &mut host,
            menu,
            player.uuid(),
            Some("minecraft:the_nether"),
            None,
            Some("minecraft:generic_9x3"),
        )
        .unwrap();
        assert_eq!(
            key.get(&host, menu).unwrap().expect("the opening").pos,
            None
        );
        key.closed(&mut host, menu).unwrap();
    }

    /// A machine's tick finds its block's openings by dimension and position, and the first
    /// broadcast to one claims its full send: `take_unsent` is true once and false after
    /// (`sendAllDataToRemote` before `broadcastChanges`). Closing drops it from the index too.
    #[test]
    fn a_blocks_openings_are_found_by_place_and_the_first_send_is_claimed_once() {
        let (player, menu, other) = handles(401, 402);
        let (key, mut host) = fixture(&[menu, other]);
        let pos = [12, 65, -4];
        key.opened(
            &mut host,
            menu,
            player.uuid(),
            Some("minecraft:overworld"),
            Some(pos),
            Some("mekanism:digital_miner"),
        )
        .unwrap();
        assert!(has_unsent("minecraft:overworld", pos));

        let found = openings_at("minecraft:overworld", pos);
        let ours: Vec<&OpeningAt> = found.iter().filter(|open| open.menu == menu).collect();
        assert_eq!(ours.len(), 1, "the opening is at its block");
        assert_eq!(ours[0].player, player.uuid());
        assert!(ours[0].take_unsent(), "the first send is the full one");
        assert!(!has_unsent("minecraft:overworld", pos), "and only once");

        // Another block, another dimension, no openings.
        assert!(openings_at("minecraft:overworld", [12, 65, -3]).is_empty());
        assert!(openings_at("minecraft:the_nether", pos).is_empty());
        assert!(!has_unsent("minecraft:the_nether", pos));

        // Two openings of one block are two sends; one that closed is gone from the index.
        key.opened(
            &mut host,
            other,
            player.uuid(),
            Some("minecraft:overworld"),
            Some(pos),
            Some("mekanism:digital_miner"),
        )
        .unwrap();
        assert_eq!(
            openings_at("minecraft:overworld", pos)
                .iter()
                .filter(|open| open.menu == menu || open.menu == other)
                .count(),
            2
        );
        key.closed(&mut host, menu).unwrap();
        assert!(
            openings_at("minecraft:overworld", pos)
                .iter()
                .all(|open| open.menu != menu),
            "a closed opening is not sent to"
        );
        key.closed(&mut host, other).unwrap();
        assert!(openings_at("minecraft:overworld", pos).is_empty());
        assert!(!has_unsent("minecraft:overworld", pos));
    }

    /// A block's second, blockless window is told apart by the type the open hook named and the
    /// count its opener passed: the miner's own menu is not "another menu", its configuration
    /// window is, and the tick's push is bounded by that window's declared count
    /// (`DigitalMinerConfigContainer.java:24-32`; `docs/gaps/triage-port-11.md`).
    #[test]
    fn an_openings_type_and_declared_count_are_recorded_and_closing_drops_them() {
        let (player, own, config) = handles(501, 502);
        let (key, mut host) = fixture(&[own, config]);
        let dimension = "minecraft:overworld";
        let pos = [-8, 70, 3];

        key.opened(
            &mut host,
            own,
            player.uuid(),
            Some(dimension),
            Some(pos),
            Some("mekanism:digital_miner"),
        )
        .unwrap();
        assert!(
            !has_other_menu(dimension, pos, "mekanism:digital_miner"),
            "the block's own menu is not another one"
        );
        assert!(
            openings_at(dimension, pos)
                .iter()
                .all(|open| open.declared.is_none())
        );

        key.opened(
            &mut host,
            config,
            player.uuid(),
            Some(dimension),
            Some(pos),
            Some("mekanism:digital_miner_config"),
        )
        .unwrap();
        key.declared(&host, config, 14).unwrap();
        assert!(
            has_other_menu(dimension, pos, "mekanism:digital_miner"),
            "the configuration window is another menu over the same block"
        );

        let found = openings_at(dimension, pos);
        let window = found
            .iter()
            .find(|open| open.menu == config)
            .expect("the configuration window");
        assert_eq!(
            window.menu_type.as_deref(),
            Some("mekanism:digital_miner_config")
        );
        assert_eq!(window.declared, Some(14), "the opener's count, as passed");
        let mine = found
            .iter()
            .find(|open| open.menu == own)
            .expect("the miner's own menu");
        assert_eq!(mine.menu_type.as_deref(), Some("mekanism:digital_miner"));
        assert_eq!(
            mine.declared, None,
            "only the window's opener passes values"
        );

        key.closed(&mut host, config).unwrap();
        assert!(key.get(&host, config).unwrap().is_none());
        assert!(!has_other_menu(dimension, pos, "mekanism:digital_miner"));
        key.closed(&mut host, own).unwrap();
        assert!(openings_at(dimension, pos).is_empty());
    }
}
