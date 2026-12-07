// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiMekanismTile` (103 lines) and `GuiConfigurableTile` (33): the standard tabs a machine screen
//! gets.
//!
//! A machine's screen is its base screen plus the tabs its block type's attributes earn it: the
//! upgrade window, the recipe book, redstone control, security and experience containment, and for
//! a machine with a side configuration the two configuration tabs. All of them hang off the
//! panel's edges as package D1's [`Tab`]s, and each one's action is "send this interaction to the
//! machine" (package C5's payload token).
//!
//! Which tabs a machine gets is a fact of its block type ([`TileFacts`]) plus two of the tile's
//! own answers (whether it holds experience, and whether it has a recipe book), so the screen asks
//! for them rather than inheriting a class:
//!
//! ```ignore
//! let mut screen = MekanismScreen::new(frame, blueprint, title, inventory);
//! add_standard_tabs(&mut screen, pos, &tabs, Some(redstone), None);
//! ```
//!
//! The engine mounts the registered recipe book beside its target menu ([`mount_recipe_book`]).
//!
//! The security tab is [`TileSecurityTab`], over the tile's own security component (B3) with its
//! owner's settings; the side configuration's transmission type and the upgrade window's row count
//! come from the machine's components, through [`ConfigTabs::of`].

use std::sync::{Arc, Mutex};

use mekanism_api::lang::MekanismLang;
use mekanism_api::security::SecurityMode;
use mekanism_api::text::{EnumColor, HasTextComponent, LangEntry, TextArg};
use mekanism_gui::element::ClickEvent;
use mekanism_gui::geometry::Tooltip;
use mekanism_gui::tab::window::{self as window_tabs, WindowTabKind};
use mekanism_gui::tab::{Tab, TabKind};
use mekanism_gui::window::WindowSpec;
use mekanism_network::to_server::gui::GuiInteraction;
use mekanism_tile::RedstoneControl;
use mekanism_tile::TileFacts;
use mekanism_tile::component::{TileComponentConfig, TileComponentEjector, TileComponentSecurity};
pub use mekanism_util::text::OwnerDisplay;
use mod_api::{BlockPos, ClientHost, Text};

use crate::screen::MekanismScreen;

/// Mount the registered book on the menu that owns it, with the right-hand toggle at y 62
/// (GuiRecipeBookWindowTab.java:21–27).
pub fn mount_recipe_book(menu: &str, layout: &mut mod_api::MenuScreenLayout) {
    if let Some((book, _, _)) = mod_api::RecipeBookLayout::registered(menu) {
        layout.recipe_book = Some(book);
        layout.recipe_book_toggle = Some(mod_api::RecipeBookToggle {
            x: layout.width,
            y: 62.0,
            from: mod_api::ToggleOrigin::Menu,
        });
    }
}

/// Where the xp containment tab sits when the screen also has a recipe-book tab
/// (`GuiMekanismTile.java:116-119`).
pub const XP_TAB_Y_WITH_BOOK: i32 = 90;
/// How far up the xp containment tab moves when it takes the recipe book tab's place
/// (`GuiXpContainmentTab.java:44-47`).
pub const XP_TAB_BOOK_OFFSET: i32 = 28;
/// Where the security tab sits on the panel's right edge.
pub const SECURITY_TAB_Y: i32 = 34;
/// Where the energy cube's security tab sits, shifted up for its armour holder
/// (`GuiEnergyCube.java:31-34`).
pub const SECURITY_TAB_Y_ARMOR: i32 = 6;

/// What the machine answers about the tabs beyond its block type's attributes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TileTabs {
    /// The block type's attributes ([`TileFacts`]).
    pub facts: TileFacts,
    /// Whether the menu carries a recipe book (`recipeBookComponent != null`), which moves the xp
    /// containment tab up into its place.
    pub recipe_book: bool,
    /// Whether the tile holds experience a player can collect (`SupportsXpContainment`).
    pub xp_containment: bool,
    /// Whether the tile's security capability is present; a security desk answers no, so it gets
    /// no security tab of its own (`GuiMekanismTile.java:109-112`).
    pub security: bool,
    /// Whether the machine has a side configuration (`GuiConfigurableTile`'s bound), which adds
    /// the two configuration tabs: the side configuration on the left at y 6 and the transporter
    /// configuration at y 34.
    pub configurable: bool,
    /// Where the security tab sits on the panel's right edge: 34, or 6 on a screen whose armour
    /// holder takes that place (`SECURITY_TAB_Y_ARMOR`).
    pub security_y: i32,
}

impl TileTabs {
    /// The tabs of a machine whose block type declares `facts`.
    pub const fn of(facts: TileFacts) -> Self {
        Self {
            facts,
            recipe_book: false,
            xp_containment: false,
            security: facts.has_security,
            configurable: false,
            security_y: SECURITY_TAB_Y,
        }
    }

    /// With the security tab at `y` (`GuiSecurityTab`'s third argument).
    pub const fn with_security_y(mut self, y: i32) -> Self {
        self.security_y = y;
        self
    }

    /// With the security answer the machine's capability gives.
    pub const fn with_security(mut self, security: bool) -> Self {
        self.security = security;
        self
    }

    /// With a recipe book.
    pub const fn with_recipe_book(mut self, recipe_book: bool) -> Self {
        self.recipe_book = recipe_book;
        self
    }

    /// With experience a player can collect.
    pub const fn with_xp_containment(mut self, xp_containment: bool) -> Self {
        self.xp_containment = xp_containment;
        self
    }

    /// With a side configuration.
    pub const fn with_configurable(mut self, configurable: bool) -> Self {
        self.configurable = configurable;
        self
    }

    /// The y of the xp containment tab: 90, or 62 when it takes the recipe book tab's place.
    pub const fn xp_tab_y(&self) -> i32 {
        if self.recipe_book {
            XP_TAB_Y_WITH_BOOK
        } else {
            XP_TAB_Y_WITH_BOOK - XP_TAB_BOOK_OFFSET
        }
    }
}

/// The machine's redstone answer, which the redstone control tab's icon, tooltip and warnings
/// follow (`IRedstoneControl`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RedstoneTabState {
    /// The mode the machine follows (`getControlType`).
    pub control: RedstoneControl,
    /// Whether the machine sees a signal (`isRedstoneActivated`).
    pub activated: bool,
}

impl RedstoneTabState {
    /// The mode's icon sprite (`GuiRedstoneControlTab.getOverlay`).
    pub const fn sprite(&self) -> &'static str {
        match self.control {
            RedstoneControl::High => "mekanism:redstone_control/high",
            RedstoneControl::Low => "mekanism:redstone_control/low",
            RedstoneControl::Pulse => "mekanism:redstone_control/pulse",
            RedstoneControl::Disabled => "mekanism:redstone_control/disabled",
        }
    }

    /// The mode's translated name, which the tab's tooltip shows (`type.getTextComponent`).
    pub fn tooltip(&self) -> Tooltip {
        Tooltip::line(Text::translate(self.control.translation_key(), Vec::new()))
    }
}

/// What the configuration tabs open with: the two windows' initial state (C4's side
/// configuration) and the upgrade window's size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfigTabs {
    /// The transmission type the side configuration window opens on (`ISideConfiguration`'s
    /// active type).
    pub transmission: mekanism_components::TransmissionType,
    /// Whether the side configuration window shows its eject button (`ISideConfiguration`).
    pub ejection: Option<bool>,
    /// Whether the transporter configuration window has its strict-input button on
    /// (`ITransporterConfig`).
    pub strict_input: bool,
    /// How many upgrade rows the upgrade window lists
    /// (`GuiSupportedUpgrades.calculateNeededRows`).
    pub upgrade_rows: i32,
}

impl ConfigTabs {
    /// The configuration windows' state from the machine's components (`ISideConfiguration`).
    ///
    /// The side configuration opens on the first transmission type the machine supports
    /// (`getConfig().getTransmissions().getFirst()`, which is enum order — ENERGY, FLUID, CHEMICAL,
    /// ITEM, HEAT — because `TileComponentConfig` is handed an `EnumSet`), with its eject button
    /// live while that type's config can eject (`ConfigInfo.canEject`), and `GuiTransporterConfig`'s
    /// strict-input button is the ejector's (`ITransporterConfig.strictInput`).
    ///
    /// `upgrade_rows` is [`calculate_needed_rows`]' answer.
    pub fn of(
        config: &TileComponentConfig,
        ejector: Option<&TileComponentEjector>,
        upgrade_rows: i32,
    ) -> Option<Self> {
        let transmission = config.transmissions().first().copied()?;
        Some(Self {
            transmission,
            ejection: config.config_for(transmission).map(|info| info.can_eject()),
            strict_input: ejector.is_some_and(|ejector| ejector.strict_input()),
            upgrade_rows,
        })
    }
}

/// A machine's security mode, as the security tab shows and steps it (`GuiSecurityTab`).
pub trait SecurityTabState: Send + Sync {
    /// The mode's icon sprite (`GuiSecurityTab.getOverlay`).
    fn sprite(&self) -> &'static str;
    /// The tab's tooltip (`GuiSecurityTab.updateTooltip`).
    fn tooltip(&self) -> Tooltip;
    /// Steps the mode to the next one (`true`) or the previous one (`false`)
    /// (`GuiSecurityTab.onClick`).
    fn step(&self, next: bool);
    /// The steps queued for the server, oldest first, which the tab's press sends and clears
    /// (`NEXT_SECURITY_MODE`/`PREVIOUS_SECURITY_MODE`).
    fn take_steps(&self) -> Vec<bool> {
        Vec::new()
    }
}

/// `SecurityUtils.getFinalData`: the owner's settings win only while they override and are more
/// restrictive than the machine's own mode, and an answer that does not win carries no override
/// (`SecurityUtils.java:149-161`).
pub fn final_data(own: SecurityMode, owner: (SecurityMode, bool)) -> (SecurityMode, bool) {
    let (mode, overridden) = owner;
    if overridden && own.is_less_restrictive_than(mode) {
        (mode, true)
    } else {
        (own, false)
    }
}

/// What the security tab reads from the tile's security component (`ISecurityObject`'s three
/// answers, plus the mode).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TileSecurity {
    /// The machine's own mode (`getMode`).
    pub mode: SecurityMode,
    /// The owner's UUID (`getOwnerUUID`).
    pub owner: Option<u128>,
    /// The owner's last known name, which the client is told (`getOwnerName`).
    pub owner_name: Option<String>,
}

impl TileSecurity {
    /// The three answers of `security` (`GuiSecurityTab`'s `ISecurityObject`).
    pub fn of(security: &TileComponentSecurity) -> Self {
        Self {
            mode: security.mode(),
            owner: security.owner_uuid(),
            owner_name: security.owner_name(),
        }
    }
}

/// The security tab over a tile's own security component (`GuiSecurityTab`, `GuiMekanismTile`'s
/// `addSecurityTab`).
///
/// The mode and the owner are the tile's (B3's `TileComponentSecurity`); the owner's own settings,
/// which decide the override line, are the caller's closure, because they live in the player's
/// security frequency (`SecurityUtils.getData`).
pub struct TileSecurityTab {
    security: Arc<dyn Fn() -> TileSecurity + Send + Sync>,
    owner: Option<Arc<dyn Fn() -> (SecurityMode, bool) + Send + Sync>>,
    viewer: Option<u128>,
    steps: Arc<Mutex<Vec<bool>>>,
}

impl TileSecurityTab {
    /// The tab over `reads`, coloured for `viewer`'s own uuid, with no owner override known.
    pub fn new(reads: Arc<dyn Fn() -> TileSecurity + Send + Sync>, viewer: Option<u128>) -> Self {
        Self {
            security: reads,
            owner: None,
            viewer,
            steps: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// The tab over a tile's security component.
    pub fn of(security: Arc<TileComponentSecurity>, viewer: Option<u128>) -> Self {
        Self::new(Arc::new(move || TileSecurity::of(&security)), viewer)
    }

    /// The tab with the owner's settings (`SecurityData`: its mode and whether it overrides), which
    /// the override line and the icon follow.
    pub fn with_owner_data(
        mut self,
        owner: Arc<dyn Fn() -> (SecurityMode, bool) + Send + Sync>,
    ) -> Self {
        self.owner = Some(owner);
        self
    }

    /// The mode and the override flag `SecurityUtils.getFinalData(security, true)` answers.
    pub fn final_data(&self) -> (SecurityMode, bool) {
        let owner = self
            .owner
            .as_ref()
            .map_or((SecurityMode::Public, false), |owner| owner());
        final_data((self.security)().mode, owner)
    }

    /// The mode the icon and the tooltip show.
    pub fn mode(&self) -> SecurityMode {
        self.final_data().0
    }

    /// Whether the owner's settings override this machine's, which the tooltip's
    /// `SECURITY_OVERRIDDEN` line reports.
    pub fn overridden(&self) -> bool {
        self.final_data().1
    }

    fn lock_steps(&self) -> std::sync::MutexGuard<'_, Vec<bool>> {
        self.steps
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }
}

impl SecurityTabState for TileSecurityTab {
    /// `GuiSecurityTab.getOverlay`: the public, private or protected icon.
    fn sprite(&self) -> &'static str {
        match self.mode() {
            SecurityMode::Public => "mekanism:security/public",
            SecurityMode::Private => "mekanism:security/private",
            SecurityMode::Trusted => "mekanism:security/protected",
        }
    }

    /// `GuiSecurityTab.updateTooltip`: the mode, the owner and, while the owner's settings
    /// override, `SECURITY_OVERRIDDEN`.
    fn tooltip(&self) -> Tooltip {
        let security = (self.security)();
        let mode = self.mode();
        let mut lines = vec![
            MekanismLang::Security
                .translate_colored_args(EnumColor::Gray, &[TextArg::from(mode.lang_entry())]),
            OwnerDisplay::new(self.viewer, security.owner, security.owner_name, true)
                .text_component(),
        ];
        if self.overridden() {
            lines.push(MekanismLang::SecurityOverridden.translate_colored(EnumColor::Red));
        }
        Tooltip::new(lines)
    }

    /// `GuiSecurityTab.onClick`: left steps forward, right steps back; the press sends it.
    fn step(&self, next: bool) {
        self.lock_steps().push(next);
    }

    fn take_steps(&self) -> Vec<bool> {
        std::mem::take(&mut *self.lock_steps())
    }
}

/// `GuiSupportedUpgrades.calculateNeededRows`: how many rows the supported-upgrades strip needs
/// for `upgrade_count` upgrades whose label is `first_row_start` pixels wide.
///
/// The strip is 167 wide with a one-pixel border, and each upgrade takes 12 pixels: the first row
/// holds the ones that fit after the `UPGRADES_SUPPORTED` label, and each further row holds
/// [`UPGRADE_ROW_ROOM`]. An empty registry still needs one row (`GuiSupportedUpgrades.java:44-57`).
pub fn calculate_needed_rows(upgrade_count: usize, first_row_start: i32) -> i32 {
    if upgrade_count == 0 {
        return 1;
    }
    let first_row_room =
        ((UPGRADE_STRIP_WIDTH - first_row_start) / UPGRADE_ELEMENT_SIZE).max(0) as usize;
    if upgrade_count <= first_row_room {
        return 1;
    }
    let rest = upgrade_count - first_row_room;
    2 + (rest / UPGRADE_ROW_ROOM) as i32
}

/// The supported-upgrades strip's width (`GuiSupportedUpgrades.ELEMENT_WIDTH`).
pub const UPGRADE_STRIP_WIDTH: i32 = 167 - 2;
/// One upgrade's edge in the strip (`GuiSupportedUpgrades.ELEMENT_SIZE`).
pub const UPGRADE_ELEMENT_SIZE: i32 = 12;
/// How many upgrades a full row holds (`ROW_ROOM`).
pub const UPGRADE_ROW_ROOM: usize = (UPGRADE_STRIP_WIDTH / UPGRADE_ELEMENT_SIZE) as usize;

/// Adds the tabs a machine screen always has (`GuiMekanismTile.addGenericTabs`,
/// `GuiMekanismTile.java:88-122`).
///
/// `pos` is the machine's block position, which the tabs' interactions are sent to.
pub fn add_standard_tabs(
    screen: &mut MekanismScreen,
    pos: BlockPos,
    tabs: &TileTabs,
    redstone: Option<RedstoneTabState>,
    security: Option<Arc<dyn SecurityTabState>>,
    config: Option<ConfigTabs>,
) {
    let image_width = screen.frame().image_width;
    let gui_width = screen.frame().gui_width;
    // `GuiMekanismTile.addGenericTabs`: the upgrade window tab, on the right at y 6.
    if tabs.facts.supports_upgrades {
        let rows = config.map_or(1, |config| config.upgrade_rows);
        let spec = move || window_tabs::upgrade_spec(gui_width, rows);
        screen.add_element(Box::new(window_tab(screen, WindowTabKind::Upgrade, spec)));
    }
    // `GuiConfigurableTile.addGuiElements`: the side configuration and transporter tabs, on the
    // left at y 6 and y 34.
    if tabs.configurable
        && let Some(config) = config
    {
        let side = {
            let transmission = config.transmission;
            let ejection = config.ejection;
            move || window_tabs::side_configuration_spec(gui_width, transmission, ejection)
        };
        screen.add_element(Box::new(window_tab(
            screen,
            WindowTabKind::SideConfiguration,
            side,
        )));
        let strict = config.strict_input;
        screen.add_element(Box::new(window_tab(
            screen,
            WindowTabKind::TransporterConfiguration,
            move || window_tabs::transporter_configuration_spec(gui_width, strict),
        )));
    }
    if tabs.facts.supports_redstone
        && let Some(state) = redstone
    {
        screen.add_element(Box::new(redstone_tab(screen, pos, state)));
    }
    if tabs.security
        && let Some(state) = security
    {
        screen.add_element(Box::new(security_tab(
            image_width,
            tabs.security_y,
            pos,
            state,
        )));
    }
    if tabs.xp_containment {
        let y = tabs.xp_tab_y();
        let mut tab = Tab::at(TabKind::XpContainment, -26, y, 26, 18, true);
        tab = tab.sends(pos, GuiInteraction::CollectXp, None);
        screen.add_element(Box::new(tab));
    }
}

/// A tab that opens one of the screen's windows (`GuiWindowCreatorTab`: its press asks the
/// screen for the window, which the screen opens once the press is over).
fn window_tab(
    screen: &MekanismScreen,
    kind: WindowTabKind,
    spec: impl Fn() -> WindowSpec + Send + 'static,
) -> Tab {
    let queue = screen.window_queue();
    kind.tab(screen.frame().image_width, move |_host, _click| {
        let mut queue = queue.lock().expect("window queue poisoned");
        queue.push(spec());
        true
    })
}

/// The redstone control tab, with its three redstone warnings (`GuiMekanismTile.java:100-104`).
///
/// The warnings are conditions the warning tab lists, so they are registered with the screen's
/// tracker as the tab is built; a warning is raised while the mode needs a signal the machine does
/// not see.
fn redstone_tab(screen: &MekanismScreen, pos: BlockPos, state: RedstoneTabState) -> Tab {
    use mekanism_inventory::warning::WarningType;
    let RedstoneTabState { control, activated } = state;
    screen.track_warning(
        WarningType::RedstoneSignalAbsent,
        Arc::new(move || control == RedstoneControl::High && !activated),
    );
    screen.track_warning(
        WarningType::RedstoneSignalPresent,
        Arc::new(move || control == RedstoneControl::Low && !activated),
    );
    screen.track_warning(
        WarningType::RedstonePulseRequired,
        Arc::new(move || control == RedstoneControl::Pulse && !activated),
    );
    let sprite = state.sprite();
    let tooltip_control = state.control;
    Tab::right(TabKind::RedstoneControl, screen.frame().image_width)
        .overlay(move || sprite)
        .tooltip(move || {
            Tooltip::line(Text::translate(
                tooltip_control.translation_key(),
                Vec::new(),
            ))
        })
        .sends(
            pos,
            GuiInteraction::NextRedstoneControl,
            Some(GuiInteraction::PreviousRedstoneControl),
        )
}

/// The interaction a security-mode step sends (`GuiSecurityTab.onClick`'s two packets).
pub const fn security_interaction(next: bool) -> GuiInteraction {
    if next {
        GuiInteraction::NextSecurityMode
    } else {
        GuiInteraction::PreviousSecurityMode
    }
}

/// The security tab, whose mode comes from the tile's own security component.
///
/// A press steps the mode in the state and then sends every step it queued to the block
/// (`PacketGuiInteract` with `NEXT_SECURITY_MODE`/`PREVIOUS_SECURITY_MODE`), which is Java's
/// `onClick` minus its ownership test: the server checks the owner before it steps (`SecurityUtils`),
/// and a client that does not know the answer is refused there.
fn security_tab(image_width: i32, y: i32, pos: BlockPos, state: Arc<dyn SecurityTabState>) -> Tab {
    let sprite_state = Arc::clone(&state);
    let tooltip_state = Arc::clone(&state);
    let click_state = Arc::clone(&state);
    Tab::at(TabKind::Security, image_width, y, 26, 18, false)
        .overlay(move || sprite_state.sprite())
        .tooltip(move || tooltip_state.tooltip())
        .on_click(move |host: &mut dyn ClientHost, click: &ClickEvent| {
            if click.is_left() || click.is_right() {
                click_state.step(click.is_left());
                for next in click_state.take_steps() {
                    mekanism_gui::packets::send_gui_interaction(
                        host,
                        pos,
                        security_interaction(next),
                        0,
                    );
                }
                true
            } else {
                false
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_xp_tab_moves_into_the_recipe_books_place_when_there_is_no_book() {
        // `GuiXpContainmentTab`: `y -= 28` when the screen has no recipe book tab.
        let plain = TileTabs::of(TileFacts::default());
        assert_eq!(plain.xp_tab_y(), 62);
        assert_eq!(plain.with_recipe_book(true).xp_tab_y(), 90);
        assert_eq!(XP_TAB_Y_WITH_BOOK - XP_TAB_BOOK_OFFSET, 62);
    }

    #[test]
    fn a_machines_security_tab_is_the_capabilitys_answer() {
        let facts = TileFacts {
            has_security: true,
            ..TileFacts::default()
        };
        assert!(TileTabs::of(facts).security);
        assert!(!TileTabs::of(facts).with_security(false).security);
        // A block type without the attribute has no tab either.
        assert!(!TileTabs::of(TileFacts::default()).security);
    }

    #[test]
    fn a_configuration_tab_opens_the_window_its_state_describes() {
        // `GuiConfigurableTile` adds the two window tabs from `ConfigTabs`; the specs are package
        // D3b's, at `((guiWidth - 156) / 2, 15)` and `(guiWidth - 198) / 2, 15` for the upgrade.
        let config = ConfigTabs {
            transmission: mekanism_components::TransmissionType::Chemical,
            ejection: Some(true),
            strict_input: true,
            upgrade_rows: 3,
        };
        let side = mekanism_gui::tab::window::side_configuration_spec(
            320,
            config.transmission,
            config.ejection,
        );
        assert_eq!([side.x, side.y], [(320 - 156) / 2, 15]);
        let upgrade = mekanism_gui::tab::window::upgrade_spec(320, config.upgrade_rows);
        assert_eq!([upgrade.x, upgrade.y], [(320 - 198) / 2, 15]);
        // `GuiUpgradeWindow`: `76 + max(18, 12 * rows)`, which is 76 + 36 with three rows.
        assert_eq!(upgrade.height, 76 + 36);
    }

    #[test]
    fn the_redstone_tab_shows_the_mode_it_follows() {
        let state = RedstoneTabState {
            control: RedstoneControl::High,
            activated: true,
        };
        assert_eq!(state.sprite(), "mekanism:redstone_control/high");
        assert_eq!(
            RedstoneTabState {
                control: RedstoneControl::Pulse,
                ..state
            }
            .sprite(),
            "mekanism:redstone_control/pulse"
        );
        assert_eq!(
            RedstoneTabState {
                control: RedstoneControl::Disabled,
                activated: false,
            }
            .sprite(),
            "mekanism:redstone_control/disabled"
        );
        assert_eq!(
            RedstoneTabState {
                control: RedstoneControl::Low,
                activated: false,
            }
            .sprite(),
            "mekanism:redstone_control/low"
        );
    }

    #[test]
    fn the_security_tab_names_its_owner_and_the_line_its_owner_overrides() {
        // `GuiSecurityTab.updateTooltip`: `SECURITY.translateColored(GRAY, data.mode())`, then the
        // owner display, then `SECURITY_OVERRIDDEN` while the owner's settings win
        // (`SecurityUtils.getFinalData` only keeps them while they restrict more).
        let reads = Arc::new(|| TileSecurity {
            mode: SecurityMode::Trusted,
            owner: Some(7),
            owner_name: Some(String::from("Alice")),
        });
        let tab = TileSecurityTab::new(reads, Some(7))
            .with_owner_data(Arc::new(|| (SecurityMode::Private, true)));
        assert_eq!(tab.final_data(), (SecurityMode::Private, true));
        // `getOverlay` switches on `dataSource.securityMode()`, which is `getSecurityMode` →
        // `getEffectiveSecurityMode` → `getFinalData(...).mode()` (`SecurityUtils.java:180`,
        // `:201-203`): the owner's override wins, so the icon is the private one.
        assert_eq!(tab.sprite(), "mekanism:security/private");
        let tooltip = tab.tooltip();
        assert_eq!(tooltip.lines.len(), 3);
        // The mode line is the machine's effective mode, grey, with the mode's name as its argument.
        let mod_api::text::TextContent::Translatable { arguments, .. } = &tooltip.lines[0].content
        else {
            panic!("the first line is the mode: {:?}", tooltip.lines[0]);
        };
        assert_eq!(arguments.len(), 1);
        // The owner line names the viewer's own uuid in green (`OwnerDisplay`'s colouring).
        let mod_api::text::TextContent::Translatable { key, arguments, .. } =
            &tooltip.lines[1].content
        else {
            panic!("the second line is the owner: {:?}", tooltip.lines[1]);
        };
        assert_eq!(key, "owner.mekanism.format");
        assert_eq!(
            arguments[0].content,
            mod_api::text::TextContent::Literal(String::from("Alice"))
        );
        assert_eq!(arguments[0].style.color.as_deref(), Some("#75FF89"));
        // A tab whose owner does not override has two lines and the machine's own mode.
        let plain = TileSecurityTab::new(
            Arc::new(|| TileSecurity {
                mode: SecurityMode::Private,
                owner: Some(7),
                owner_name: Some(String::from("Alice")),
            }),
            None,
        );
        assert_eq!(plain.final_data(), (SecurityMode::Private, false));
        assert_eq!(plain.sprite(), "mekanism:security/private");
        assert_eq!(plain.tooltip().lines.len(), 2);
    }

    #[test]
    fn a_security_press_queues_one_step_for_the_server_to_apply() {
        // `GuiSecurityTab.onClick` sends `NEXT_SECURITY_MODE` on the left button and
        // `PREVIOUS_SECURITY_MODE` on the right; the port queues the step on the tab and the press
        // drains and sends it, because the state has no host.
        let tab = TileSecurityTab::new(
            Arc::new(|| TileSecurity {
                mode: SecurityMode::Public,
                owner: None,
                owner_name: None,
            }),
            None,
        );
        assert!(tab.take_steps().is_empty());
        tab.step(true);
        tab.step(false);
        assert_eq!(tab.take_steps(), vec![true, false]);
        assert!(tab.take_steps().is_empty(), "the queue is drained");
        assert_eq!(security_interaction(true), GuiInteraction::NextSecurityMode);
        assert_eq!(
            security_interaction(false),
            GuiInteraction::PreviousSecurityMode
        );
    }

    #[test]
    fn the_upgrade_strip_needs_a_row_per_dozen_upgrades_after_its_label() {
        // `GuiSupportedUpgrades.calculateNeededRows`: the strip is 165 wide inside its border, each
        // upgrade is 12, and the first row starts after the `UPGRADES_SUPPORTED` label. A label 46
        // pixels wide leaves `(165 - 46) / 12` = 9 upgrades in the first row, then full rows of 13.
        assert_eq!(calculate_needed_rows(0, 46), 1);
        assert_eq!(calculate_needed_rows(9, 46), 1);
        assert_eq!(calculate_needed_rows(10, 46), 2);
        // `2 + (count - 9) / 13`: 21 is the last count for two rows (`2 + 12 / 13`), and 22 — a
        // second row that is exactly full — already opens the third (`2 + 13 / 13`).
        assert_eq!(calculate_needed_rows(21, 46), 2);
        assert_eq!(calculate_needed_rows(22, 46), 3);
        assert_eq!(calculate_needed_rows(34, 46), 3);
        assert_eq!(calculate_needed_rows(35, 46), 4);
        assert_eq!(UPGRADE_STRIP_WIDTH, 165);
        assert_eq!(UPGRADE_ELEMENT_SIZE, 12);
        assert_eq!(UPGRADE_ROW_ROOM, 13);
        // A label wider than the strip would leave no room in the first row, so a registry of one
        // upgrade needs the second.
        assert_eq!(calculate_needed_rows(1, 200), 2);
    }

    #[test]
    fn the_side_configuration_opens_on_the_first_transmission_type_the_machine_has() {
        // `GuiSideConfiguration`: `setCurrentType(getConfig().getTransmissions().getFirst())`, and
        // its eject button is live while that type's config can eject; `GuiTransporterConfig`'s
        // strict-input button is the ejector's.
        //
        // `TileComponentConfig(tile, Set<TransmissionType>)` is handed an `EnumSet`, so
        // `getTransmissions()` lists the types in enum order — ENERGY, FLUID, CHEMICAL, ITEM, HEAT
        // (`TransmissionType.java:21-25`) — and the first of this machine's two is CHEMICAL.
        let config = TileComponentConfig::new(
            test_host(),
            &[
                mekanism_components::TransmissionType::Item,
                mekanism_components::TransmissionType::Chemical,
            ],
        );
        let ejector = TileComponentEjector::new(test_host());
        let tabs = ConfigTabs::of(&config, Some(&ejector), 2).unwrap();
        assert_eq!(
            tabs.transmission,
            mekanism_components::TransmissionType::Chemical
        );
        // `ConfigInfo()` starts with `canEject = true` (`ConfigInfo.java:35-37`), and the eject
        // button is live while `config.canEject()` (`GuiSideConfiguration.java:167`).
        assert_eq!(tabs.ejection, Some(true));
        assert!(!tabs.strict_input);
        assert_eq!(tabs.upgrade_rows, 2);
        ejector.set_strict_input(true);
        assert!(
            ConfigTabs::of(&config, Some(&ejector), 1)
                .unwrap()
                .strict_input
        );
        // GuiSideConfiguration.java:59 requires a first transmission to open.
        let empty = TileComponentConfig::new(test_host(), &[]);
        assert!(ConfigTabs::of(&empty, None, 1).is_none());
    }

    /// A component host that is not in a level (`TileComponentConfig`'s and
    /// `TileComponentEjector`'s three answers).
    fn test_host() -> Arc<dyn mekanism_tile::component::ComponentHost> {
        struct Host;
        impl mekanism_tile::component::ComponentHost for Host {
            fn facing(&self) -> mod_api::Direction {
                mod_api::Direction::North
            }
            fn mark_for_save(&self) {}
        }
        Arc::new(Host)
    }
}
