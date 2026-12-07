// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Opening, mounting and closing a Mekanism screen.
//!
//! A Mekanism screen reaches the game through three seams, because Sunrise splits what Java's
//! `Screen` keeps in one object:
//!
//! - the **menu type's screen factory** (`MenusRegistrar::register_menu_screen`) builds the
//!   [`MenuScreen`] for one opening: the layout the game draws slots and items from, and the draw
//!   callback that paints the panel;
//! - **`screen_init_post`** mounts the element tree's widget, which draws the tree, its windows
//!   and their tooltips and takes the input;
//! - **`screen_closing`** drops the screen's state.
//!
//! **The elements are the kind's own** ([`ScreenKind::elements`]). Java's screen builds them in
//! `init`/`addGuiElements`, from its tile; here the machine package that knows the tile hands the
//! catalog a builder, and this module runs it once per opening with the [`ElementSources`] the
//! opening has (what `MenuScreenOpen` carried, and the menu's live data slots).
//!
//! The element tree is one object, so all three reach it through [`SharedScreen`]. It is keyed by
//! the menu the server opened (its window id and type), which is what tells a rebuild of the same
//! screen — a resize that recreates the widgets — from a new opening.
//!
//! Mekanism keeps the open windows and the selected window on the screen object too, because the
//! menu's attachment holders do not exist yet (Sunrise #7741): the server is told the selected
//! window by `window_select` (package C5's payload token), and what must outlive one screen — each
//! window's last position — is the client config (package D1's `window::positions`).

use std::sync::{Arc, Mutex};

use mekanism_gui::screen::ScreenFrame;
use mekanism_menus::client::MenuPayloads;
use mod_api::client::widgets::ScreenWidgets;
use mod_api::{
    ClientHost, DrawContext, MenuOpening, MenuScreen, MenuScreenOpen, MenusRegistrar, ScreenView,
    Text,
};

use crate::screen::layout::menu_screen_layout;
use crate::screen::widget::ScreenWidgetAdapter;
use crate::screen::{Blueprint, MekanismScreen, SharedScreen};

/// A screen kind's own elements (`GuiMekanism.init`'s `addGuiElements()`).
///
/// Called once for each opening, on the new screen, before the game mounts it: the builder adds
/// the elements its Java class adds, reading the [`ElementSources`] the opening has. It runs on
/// the client, inside the menu type's screen factory.
pub type ScreenElements = Arc<dyn Fn(&mut MekanismScreen, &ElementSources) + Send + Sync>;

/// What one opening hands a [`ScreenKind`]'s element builder: the answers `MenuScreenOpen`
/// carried, and the menu's live data slots.
///
/// Java's screen reads the tile it was opened for (`tile.energyContainer()`,
/// `tile.getScaledProgress()`, `tile.isSorting()`); Sunrise's client has the opening and the
/// menu's data slots, so a builder takes those and closes over what its machine package reads.
#[derive(Clone, Debug)]
pub struct ElementSources {
    /// The server's container id for this opening (`MenuScreenOpen::window`).
    pub window: i32,
    /// The active menu type's namespaced identifier (`MenuScreenOpen::menu`).
    pub menu: String,
    /// The verified mod block whose container opens this menu, if any.
    pub block: Option<String>,
    /// The position the opening supplied, or its verified clicked opener.
    ///
    /// A tab that sends a `GuiInteraction` names it (`PacketGuiInteract`'s `pos`, Java's
    /// `tile.getBlockPos()`); a menu no block opened has none.
    pub pos: Option<[i32; 3]>,
    /// The number of physical container slots (`MenuScreenOpen::backing_slots`).
    pub backing_slots: usize,
    /// The number of appended player inventory slots (`MenuScreenOpen::player_slots`).
    pub player_slots: usize,
    /// The declared live data slot count (`MenuScreenOpen::data_slots`).
    pub data_slots: usize,
    /// The server's one-time payload for this opening, empty when none matched.
    pub extra: Vec<u8>,
    /// The menu's live data slots, filled from each frame.
    pub data: MenuData,
    /// The opening token of the menu this screen was built for (`MenuRef::opening`): the key the
    /// payload store and the client's payload handler use. `None` for a peer without menu-extra
    /// revision 3, or a host with no local menu.
    pub opening: Option<MenuOpening>,
    /// The opening's payload values, by property index (`menus::client::MenuPayloads`): the wide
    /// values a machine's menu tracks, which no data slot carries.
    pub payloads: MenuPayloads,
}

/// A menu's live data slots (`AbstractContainerMenu.getData`, `MekanismContainer.trackedData`).
///
/// The server writes them with `setData`/`broadcastChanges` and the client's menu carries the
/// last values it received (`MenuScreenFrame::data`). A screen's element builders run once, when
/// the screen opens, while what they read changes every tick: so the values live here, one handle
/// per opening, which the open screen fills from each frame before it draws the elements that
/// read it.
#[derive(Clone, Debug, Default)]
pub struct MenuData {
    slots: Arc<Mutex<Vec<i32>>>,
}

impl MenuData {
    /// No values yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the values with one frame's data slots (`MenuScreenFrame::data`).
    pub fn set(&self, slots: &[i32]) {
        let mut values = self.slots.lock().expect("the menu's data is poisoned");
        values.clear();
        values.extend_from_slice(slots);
    }

    /// The value the menu last received for `slot`, while the frame that carried it is the last
    /// one (`AbstractContainerMenu.getData`).
    pub fn get(&self, slot: usize) -> Option<i32> {
        self.slots
            .lock()
            .expect("the menu's data is poisoned")
            .get(slot)
            .copied()
    }

    /// Every value the last frame carried, in slot order.
    pub fn snapshot(&self) -> Vec<i32> {
        self.slots
            .lock()
            .expect("the menu's data is poisoned")
            .clone()
    }
}

/// One menu type a Mekanism screen is shown for, and what that screen looks like.
#[derive(Clone)]
pub struct ScreenKind {
    /// The menu type's namespaced id (`mekanism:enrichment_chamber`).
    pub menu: String,
    /// The panel, the slots and the labels.
    pub blueprint: Blueprint,
    /// The screen's own elements, for the kind whose Java class builds some (`addGuiElements`);
    /// `None` shows the panel, the slots and the labels only.
    pub elements: Option<ScreenElements>,
}

impl ScreenKind {
    /// A screen of `menu` with `blueprint`'s layout and no elements of its own.
    pub fn new(menu: impl Into<String>, blueprint: Blueprint) -> Self {
        Self {
            menu: menu.into(),
            blueprint,
            elements: None,
        }
    }

    /// With the elements its Java class adds in `addGuiElements`, built for each opening.
    pub fn with_elements(mut self, elements: ScreenElements) -> Self {
        self.elements = Some(elements);
        self
    }
}

impl std::fmt::Debug for ScreenKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScreenKind")
            .field("menu", &self.menu)
            .field("blueprint", &self.blueprint)
            .field("elements", &self.elements.is_some())
            .finish()
    }
}

impl PartialEq for ScreenKind {
    /// Two kinds are the same screen when they show the same menu with the same panel. The
    /// builders are closures, which have no identity to compare, so they do not take part.
    fn eq(&self, other: &Self) -> bool {
        self.menu == other.menu && self.blueprint == other.blueprint
    }
}

impl Eq for ScreenKind {}

/// The Mekanism screens a mod shows, by menu type.
#[derive(Clone, Debug, Default)]
pub struct ScreenCatalog {
    kinds: Vec<ScreenKind>,
}

impl ScreenCatalog {
    /// An empty catalog.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `kind`, replacing a screen already declared for the same menu.
    pub fn insert(&mut self, kind: ScreenKind) {
        match self.kinds.iter_mut().find(|shown| shown.menu == kind.menu) {
            Some(shown) => *shown = kind,
            None => self.kinds.push(kind),
        }
    }

    /// The screen declared for `menu`, if any.
    pub fn kind(&self, menu: &str) -> Option<&ScreenKind> {
        self.kinds.iter().find(|kind| kind.menu == menu)
    }

    /// Every declared screen.
    pub fn kinds(&self) -> &[ScreenKind] {
        &self.kinds
    }

    /// Registers a factory for every declared menu type (`RegisterMenuScreensEvent`).
    pub fn register(&self, registrar: &mut dyn MenusRegistrar) -> Result<(), String> {
        let catalog = Arc::new(self.clone());
        for menu in self.kinds.iter().map(|kind| kind.menu.clone()) {
            let catalog = Arc::clone(&catalog);
            let factory_menu = menu.clone();
            registrar.register_menu_screen(
                &menu,
                Arc::new(move |host: &dyn ClientHost, open: MenuScreenOpen<'_>| {
                    if open.menu != factory_menu {
                        return None;
                    }
                    open_screen(&catalog, host, open)
                }),
            )?;
        }
        Ok(())
    }
}

/// The screen the game currently has mounted, if it is a Mekanism one.
///
/// One entry per opening: the menu's window id and type identify it, so a rebuild of the same
/// screen reuses its element tree instead of starting over (Mekanism's `rebuildWidgets` keeps its
/// windows and its elements' persistent data, and a resize is not a new screen).
struct OpenScreen {
    /// The menu type, which is what the hooks that see a screen are given.
    menu: String,
    screen: SharedScreen,
}

static OPEN: Mutex<Option<OpenScreen>> = Mutex::new(None);

fn lock_open() -> std::sync::MutexGuard<'static, Option<OpenScreen>> {
    OPEN.lock().expect("the open screen is poisoned")
}

/// Forgets the open screen, saving its windows' positions (`removed`,
/// `GuiMekanism.java:92-103`).
fn close_screen(open: OpenScreen) {
    if let Ok(screen) = open.screen.lock() {
        let positions = screen.elements().positions();
        for window in screen.elements().windows() {
            window.save_position(positions);
        }
    }
}

/// The `MenuScreen` for one opening: its layout, its panel, and the state the widget will drive.
fn open_screen(
    catalog: &ScreenCatalog,
    host: &dyn ClientHost,
    open: MenuScreenOpen<'_>,
) -> Option<MenuScreen> {
    let kind = catalog.kind(open.menu)?;
    let blueprint = kind.blueprint.clone();
    let title = match open.title {
        Some(title) => title.clone(),
        // A menu the server gave no title to shows its type, as the engine's own screens do.
        None => Text::literal(open.menu),
    };
    let inventory = Text::translate("container.inventory", Vec::new());
    let menu = host
        .local_player()
        .and_then(|player| player.container_menu(host));

    // The panel's place is known once the game draws it (`MenuScreenFrame.origin`) or builds its
    // widgets (`ScreenView.rect`); the opening starts at the origin and is corrected there.
    let frame = ScreenFrame::new(
        0,
        0,
        blueprint.width,
        blueprint.height,
        320,
        240,
        host.millis(),
    );
    let mut screen = MekanismScreen::new(frame, blueprint.clone(), title, inventory);
    screen.set_menu(menu);
    // The slots that belong to a window are shown and hidden by the menu type's name.
    screen.set_menu_id(open.menu);
    let data = MenuData::new();
    // The opening token the payload store is keyed by, resolved here because its document says
    // to: the payload handler and this builder must name the same opening (`item/menu.rs`).
    let opening = menu.and_then(|menu| menu.opening(host));
    // The kind's own elements, built once for this opening (`addGuiElements`, `GuiMekanism.init`).
    if let Some(elements) = &kind.elements {
        elements(&mut screen, &element_sources(&open, data.clone(), opening));
    }
    let screen: SharedScreen = Arc::new(Mutex::new(screen));
    let mut layout = menu_screen_layout(&blueprint, None, open.backing_slots);
    crate::tile::mount_recipe_book(open.menu, &mut layout);

    // A new opening replaces whatever was open, saving the old windows' places.
    if let Some(previous) = lock_open().take() {
        close_screen(previous);
    }
    // The previous entry was taken, so nothing else can race this write.
    *lock_open() = Some(OpenScreen {
        menu: kind.menu.clone(),
        screen: Arc::clone(&screen),
    });

    let draw_screen = Arc::clone(&screen);
    let draw_data = data;
    Some(
        MenuScreen::new(layout).with_draw(move |_host, frame, draw| {
            // The elements read the menu's values during this frame's draw, so they are updated
            // first (the widget draws after this callback, in the same frame).
            draw_data.set(frame.data);
            if let Ok(mut model) = draw_screen.lock() {
                let [width, height] = draw.size();
                model.fit(frame.origin, [width, height]);
                model.update_menu_frame(frame.data);
                model.render_background(draw);
            }
        }),
    )
}

/// What one opening hands a [`ScreenKind`]'s element builder.
fn element_sources(
    open: &MenuScreenOpen<'_>,
    data: MenuData,
    opening: Option<MenuOpening>,
) -> ElementSources {
    ElementSources {
        window: open.window,
        menu: open.menu.to_owned(),
        block: open.block.map(str::to_owned),
        pos: open.pos,
        backing_slots: open.backing_slots,
        player_slots: open.player_slots,
        data_slots: open.data_slots,
        extra: open.extra.to_vec(),
        data,
        opening,
        // A menu with no token still builds: its payloads are simply never written (a peer
        // without menu-extra revision 3), so the builder answers empty values.
        payloads: opening.map_or_else(MenuPayloads::default, mekanism_menus::client::payloads),
    }
}

/// Mounts the element tree's widget on the screen that has just been built
/// (`ScreenEvent.Init.Post`).
///
/// Called from the mod's `Hooks::screen_init_post`. Anything that is not a Mekanism screen, or a
/// Mekanism screen that has not been through its factory, is left alone.
pub fn on_screen_init_post(screen: &ScreenView<'_>, widgets: &mut dyn ScreenWidgets) {
    let Some(menu) = screen.menu else {
        return;
    };
    let mut open = lock_open();
    let Some(open) = open.as_mut() else {
        return;
    };
    if open.menu != menu {
        return;
    }
    if let Ok(mut model) = open.screen.lock() {
        let frame = model.frame();
        model.fit(
            [screen.rect[0], screen.rect[1]],
            [frame.gui_width as f32, frame.gui_height as f32],
        );
    }
    widgets.add_widget(Box::new(ScreenWidgetAdapter::new(Arc::clone(&open.screen))));
}

/// Draws the hovered element's and window's tooltips, after the game has drawn the menu's items,
/// their tooltips and the carried stack (`ScreenEvent.Render.Post`).
pub fn on_screen_render_post(draw: &mut dyn DrawContext, screen: &ScreenView<'_>) {
    let Some(menu) = screen.menu else {
        return;
    };
    let state = {
        let mut open = lock_open();
        let Some(open) = open.as_mut() else {
            return;
        };
        if open.menu != menu {
            return;
        }
        Arc::clone(&open.screen)
    };
    let [width, height] = draw.size();
    let mouse = [
        screen.mouse[0].floor() as i32,
        screen.mouse[1].floor() as i32,
    ];
    if let Ok(mut model) = state.lock() {
        model.fit([screen.rect[0], screen.rect[1]], [width, height]);
        model.render_tooltips(draw, mouse);
    }
}

/// Forgets a screen the game is closing (`ScreenEvent.Closing`).
pub fn on_screen_closing(screen: &ScreenView<'_>) {
    let Some(menu) = screen.menu else {
        return;
    };
    let mut open = lock_open();
    if open.as_ref().is_some_and(|open| open.menu == menu)
        && let Some(previous) = open.take()
    {
        close_screen(previous);
    }
}

/// The screen the game has mounted, if it is a Mekanism one.
pub fn open_screen_state() -> Option<SharedScreen> {
    lock_open().as_ref().map(|open| Arc::clone(&open.screen))
}

/// Runs `f` with the open Mekanism screen, if there is one.
pub fn with_open_screen<R>(f: impl FnOnce(&mut MekanismScreen) -> R) -> Option<R> {
    let screen = open_screen_state()?;
    let mut screen = screen.lock().unwrap_or_else(|poison| poison.into_inner());
    Some(f(&mut screen))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_gui::element::{Element, ElementState};
    use mekanism_gui::geometry::Rect;

    /// A client with nothing on screen and a clock at zero: the opening only asks for the local
    /// player's menu and the time it started.
    struct StubClient;
    impl mod_api::Host for StubClient {}
    mod_api::impl_host_areas!(StubClient);
    impl ClientHost for StubClient {}
    mod_api::impl_client_host_areas!(StubClient, except(client_input, menus));
    impl mod_api::prelude::ClientInputClientHost for StubClient {
        fn millis(&self) -> u64 {
            0
        }
    }
    impl mod_api::prelude::MenusClientHost for StubClient {
        fn local_player(&self) -> Option<mod_api::PlayerRef> {
            None
        }
    }

    /// An element a builder adds, so the test can count what reached the screen.
    struct Added(ElementState);

    impl Element for Added {
        fn state(&self) -> &ElementState {
            &self.0
        }

        fn state_mut(&mut self) -> &mut ElementState {
            &mut self.0
        }
    }

    /// `GuiMekanism.init` runs `addGuiElements` once for the opening, with the answers the opening
    /// carries (`MenuScreenOpen`): a kind registered with a builder gets those, adds to the new
    /// screen, and reads the menu's live values from the handle the builder was given.
    #[test]
    fn a_kinds_elements_are_built_once_with_the_openings_answers() {
        let seen: Arc<Mutex<Option<ElementSources>>> = Arc::new(Mutex::new(None));
        let record = Arc::clone(&seen);
        let mut catalog = ScreenCatalog::new();
        catalog.insert(
            ScreenKind::new("mekanism:factory", Blueprint::standard()).with_elements(Arc::new(
                move |screen: &mut MekanismScreen, sources: &ElementSources| {
                    *record.lock().expect("the test's record") = Some(sources.clone());
                    screen.add_element(Box::new(Added(ElementState::new(Rect::new(8, 8, 16, 16)))));
                },
            )),
        );
        let opened = open_screen(
            &catalog,
            &StubClient,
            MenuScreenOpen {
                window: 7,
                menu: "mekanism:factory",
                block: Some("mekanism:basic_smelting_factory"),
                pos: Some([10, 64, -3]),
                title: None,
                backing_slots: 5,
                player_slots: 36,
                declared_player_slots: 0,
                data_slots: 2,
                extra: &[1, 2],
            },
        );
        assert!(opened.is_some(), "the menu's kind opens its screen");

        let sources = seen
            .lock()
            .expect("the test's record")
            .take()
            .expect("the builder ran once");
        assert_eq!(sources.window, 7);
        assert_eq!(sources.menu, "mekanism:factory");
        assert_eq!(
            sources.block.as_deref(),
            Some("mekanism:basic_smelting_factory")
        );
        assert_eq!(sources.pos, Some([10, 64, -3]));
        assert_eq!(sources.backing_slots, 5);
        assert_eq!(sources.player_slots, 36);
        assert_eq!(sources.data_slots, 2);
        assert_eq!(sources.extra, [1, 2]);

        // The element the builder added is on the screen the opening registered.
        let children = with_open_screen(|screen| screen.root().state().children().len());
        assert_eq!(children, Some(1));

        // One handle carries the menu's values to the readouts the builder made: the values here
        // are the data slots a frame arrived with (`MenuScreenFrame::data`).
        sources.data.set(&[5, 0x10]);
        assert_eq!(sources.data.get(0), Some(5));
        assert_eq!(sources.data.get(1), Some(0x10));
        assert_eq!(sources.data.get(2), None);
        assert_eq!(sources.data.snapshot(), [5, 0x10]);
        // A frame with fewer values replaces the last one's, as the client's menu does.
        sources.data.set(&[9]);
        assert_eq!(sources.data.get(1), None);
        assert_eq!(sources.data.snapshot(), [9]);
    }

    /// The opening's payload store is the one the client's handler wrote into: a builder handed
    /// this opening's [`ElementSources`] reads the values `menus::client::apply` recorded for it,
    /// and a menu with no token gets an empty store so its builder still runs.
    #[test]
    fn an_openings_payload_store_sees_what_the_client_applied() {
        let opening = mod_api::__private::game::menu_opening(41_001, 501);
        assert!(!mekanism_menus::client::apply(opening, &[(2, vec![7, 8])]));
        let open = MenuScreenOpen {
            window: 41_001,
            menu: "mekanism:factory",
            block: None,
            pos: Some([0, 64, 0]),
            title: None,
            backing_slots: 0,
            player_slots: 36,
            declared_player_slots: 0,
            data_slots: 3,
            extra: &[],
        };
        let sources = element_sources(&open, MenuData::new(), Some(opening));
        assert_eq!(sources.opening, Some(opening));
        assert_eq!(sources.payloads.get(2), Some(vec![7, 8]));
        assert_eq!(sources.payloads.get(3), None);

        let none = element_sources(&open, MenuData::new(), None);
        assert_eq!(none.opening, None);
        assert!(none.payloads.snapshot().is_empty());
    }
}
