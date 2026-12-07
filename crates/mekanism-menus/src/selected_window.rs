// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `SelectedWindowData` — which popup window a player has open in a Mekanism menu.
//!
//! A Mekanism screen has tabs that open popup windows (side configuration, upgrade, transporter
//! configuration, skin select, the QIO crafting windows), and the server needs to know which one
//! is open: the slots inside a window only "exist" for that window
//! ([`crate::slot::MenuSlot::exists`]), and shift-click skips a slot whose window is not open.
//!
//! The window's last screen position is client configuration (`MekanismConfig.client.lastWindowPositions`,
//! package A4); the port keeps the data half and leaves the store to the caller.

use crate::sync::SyncOrdinal;

/// The QIO crafting window count (`IQIOCraftingWindowHolder.MAX_CRAFTING_WINDOWS`).
pub const MAX_CRAFTING_WINDOWS: i8 = 3;

/// A popup window a menu can have open, with how its position is saved (`SelectedWindowData.WindowType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WindowType {
    /// The side colour picker.
    Color,
    /// A confirmation prompt.
    Confirmation,
    /// One of the QIO crafting windows; `extra_data` picks which.
    Crafting,
    /// The MekaSuit helmet's module window.
    MekaSuitHelmet,
    /// The recipe book; vanilla tracks its own open state, which is why pinning is manual here.
    RecipeBook,
    /// Renaming a frequency or a personal storage.
    Rename,
    /// The skin selector.
    SkinSelect,
    /// Side configuration.
    SideConfig,
    /// Transporter configuration.
    TransporterConfig,
    /// The upgrade window.
    Upgrade,
    /// A window with no server-side state and no saved position.
    Unspecified,
}

impl WindowType {
    /// Every window type, in ordinal order (`WindowType.VALUES`).
    pub const VALUES: [Self; 11] = [
        Self::Color,
        Self::Confirmation,
        Self::Crafting,
        Self::MekaSuitHelmet,
        Self::RecipeBook,
        Self::Rename,
        Self::SkinSelect,
        Self::SideConfig,
        Self::TransporterConfig,
        Self::Upgrade,
        Self::Unspecified,
    ];

    /// The configuration name the window's last position is saved under, `None` when it has none
    /// (`saveName`).
    pub const fn save_name(self) -> Option<&'static str> {
        match self {
            Self::Color => Some("color"),
            Self::Confirmation => Some("confirmation"),
            Self::Crafting => Some("crafting"),
            Self::MekaSuitHelmet => Some("mekasuit_helmet"),
            Self::RecipeBook => Some("recipe_book"),
            Self::Rename => Some("rename"),
            Self::SkinSelect => Some("skin_select"),
            Self::SideConfig => Some("side_config"),
            Self::TransporterConfig => Some("transporter_config"),
            Self::Upgrade => Some("upgrade"),
            Self::Unspecified => None,
        }
    }

    /// Whether the player may pin the window (`canPin`).
    pub const fn can_pin(self) -> bool {
        matches!(
            self,
            Self::Crafting | Self::SideConfig | Self::TransporterConfig | Self::Upgrade
        )
    }

    /// How many distinct windows of this type there are (`maxData`): three crafting windows, one of
    /// everything else.
    pub const fn max_data(self) -> i8 {
        match self {
            Self::Crafting => MAX_CRAFTING_WINDOWS,
            _ => 1,
        }
    }

    /// Whether `extra_data` names one of this type's windows (`isValid`).
    pub const fn is_valid(self, extra_data: i8) -> bool {
        extra_data >= 0 && extra_data < self.max_data()
    }

    /// The exact configuration key the window's position is saved under, or `None` when the window
    /// has no saved position (`getSaveName`): `crafting` is suffixed with the window's index, the
    /// single-window types are not.
    pub fn save_key(self, extra_data: i8) -> Option<String> {
        let save_name = self.save_name()?;
        if self.max_data() == 1 {
            Some(save_name.to_owned())
        } else {
            Some(format!("{save_name}{extra_data}"))
        }
    }
}

impl SyncOrdinal for WindowType {
    fn ordinal(self) -> i32 {
        self as i32
    }

    fn from_ordinal(ordinal: i32) -> Option<Self> {
        Self::VALUES.get(usize::try_from(ordinal).ok()?).copied()
    }
}

/// Which popup window a player has open (`SelectedWindowData`): the type and which of that type's
/// windows it is.
///
/// Java's compact constructor clamps an out-of-range extra value to zero, which is what
/// [`SelectedWindowData::new`] does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SelectedWindowData {
    /// The window type.
    pub window_type: WindowType,
    /// Which of this type's windows, in `0..window_type.max_data()`.
    pub extra_data: i8,
}

/// The window that is always present (`SelectedWindowData.UNSPECIFIED`).
pub const UNSPECIFIED: SelectedWindowData = SelectedWindowData {
    window_type: WindowType::Unspecified,
    extra_data: 0,
};

impl SelectedWindowData {
    /// A window of type `window_type`, with `extra_data` naming which one.
    pub const fn new(window_type: WindowType, extra_data: i8) -> Self {
        if window_type.is_valid(extra_data) {
            Self {
                window_type,
                extra_data,
            }
        } else {
            Self {
                window_type,
                extra_data: 0,
            }
        }
    }

    /// The only window of `window_type`.
    pub const fn of(window_type: WindowType) -> Self {
        Self::new(window_type, 0)
    }

    /// The configuration key this window's position is saved under, `None` when it has none.
    pub fn save_key(&self) -> Option<String> {
        self.window_type.save_key(self.extra_data)
    }
}

impl Default for SelectedWindowData {
    fn default() -> Self {
        UNSPECIFIED
    }
}

/// A saved window position (`SelectedWindowData.WindowPosition`); [`i32::MAX`] means "never moved".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowPosition {
    /// The window's left edge in screen coordinates.
    pub x: i32,
    /// The window's top edge in screen coordinates.
    pub y: i32,
    /// Whether the player pinned it.
    pub pinned: bool,
}

/// The position returned when a window has never been moved (`getLastPosition`'s fallback).
pub const UNMOVED: WindowPosition = WindowPosition {
    x: i32::MAX,
    y: i32::MAX,
    pinned: false,
};

impl WindowPosition {
    /// Whether the window is still where the caller would put it (`x == i32::MAX`).
    pub const fn is_unmoved(self) -> bool {
        self.x == i32::MAX
    }
}

impl SyncOrdinal for u8 {
    fn ordinal(self) -> i32 {
        i32::from(self)
    }

    fn from_ordinal(ordinal: i32) -> Option<Self> {
        u8::try_from(ordinal).ok()
    }
}

/// The window indices a menu names in its packets (`MekanismContainer`'s window constants).
pub mod window {
    /// The transporter configuration window (`TRANSPORTER_CONFIG_WINDOW`).
    pub const TRANSPORTER_CONFIG: i32 = 0;
    /// The side configuration window (`SIDE_CONFIG_WINDOW`).
    pub const SIDE_CONFIG: i32 = 1;
    /// The upgrade window (`UPGRADE_WINDOW`).
    pub const UPGRADE: i32 = 2;
    /// The skin select window (`SKIN_SELECT_WINDOW`).
    pub const SKIN_SELECT: i32 = 3;
}

/// A menu's selected window, in the shape the two sides need it
/// (`MekanismContainer`'s `selectedWindow` field and its per-player map).
///
/// On the client there is one, its own; on the server there is one per player, because the same
/// menu type is open for several players of a shared machine. A single-player menu is 1:1, which is
/// why Java allocates the server map with a capacity of one.
#[derive(Default)]
pub struct SelectedWindows {
    client: Option<SelectedWindowData>,
    server: Vec<(u128, SelectedWindowData)>,
}

impl SelectedWindows {
    /// No window open on either side.
    pub fn new() -> Self {
        Self::default()
    }

    /// The client's open window (`getSelectedWindow`).
    pub fn client(&self) -> Option<SelectedWindowData> {
        self.client
    }

    /// Sets the client's window, returning whether it changed (`setSelectedWindow`), which is when
    /// the client sends its window-select packet to the server.
    pub fn set_client(&mut self, window: Option<SelectedWindowData>) -> bool {
        if self.client == window {
            return false;
        }
        self.client = window;
        true
    }

    /// The window player `player` has open (`getSelectedWindow(UUID)`).
    pub fn of(&self, player: u128) -> Option<SelectedWindowData> {
        self.server
            .iter()
            .find(|(found, _)| *found == player)
            .map(|(_, window)| *window)
    }

    /// Sets the window player `player` has open, `None` to clear it (`setSelectedWindow(UUID, …)`).
    pub fn set_of(&mut self, player: u128, window: Option<SelectedWindowData>) {
        match window {
            None => self.clear_of(player),
            Some(window) => match self.server.iter_mut().find(|(found, _)| *found == player) {
                Some(entry) => entry.1 = window,
                None => self.server.push((player, window)),
            },
        }
    }

    /// Forgets player `player`'s window (`clearSelectedWindow`), which a closing menu does.
    pub fn clear_of(&mut self, player: u128) {
        self.server.retain(|(found, _)| *found != player);
    }

    /// How many players have a window open, for a test or a diagnostic.
    pub fn tracked_players(&self) -> usize {
        self.server.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_types_keep_mekanisms_save_names_and_pinning() {
        // `SelectedWindowData.WindowType`'s own table.
        assert_eq!(WindowType::Crafting.save_name(), Some("crafting"));
        assert_eq!(
            WindowType::MekaSuitHelmet.save_name(),
            Some("mekasuit_helmet")
        );
        assert_eq!(WindowType::Unspecified.save_name(), None);
        assert!(WindowType::Upgrade.can_pin());
        assert!(!WindowType::RecipeBook.can_pin());
        assert!(!WindowType::Color.can_pin());
        assert_eq!(WindowType::Crafting.max_data(), 3);
        assert_eq!(WindowType::Upgrade.max_data(), 1);
    }

    #[test]
    fn a_crafting_window_key_carries_its_index_and_a_single_window_key_does_not() {
        assert_eq!(
            WindowType::Crafting.save_key(2).as_deref(),
            Some("crafting2")
        );
        assert_eq!(
            WindowType::Crafting.save_key(0).as_deref(),
            Some("crafting0")
        );
        assert_eq!(WindowType::Upgrade.save_key(0).as_deref(), Some("upgrade"));
        assert_eq!(WindowType::Unspecified.save_key(0), None);
    }

    #[test]
    fn an_out_of_range_extra_value_becomes_the_first_window() {
        // `SelectedWindowData`'s compact constructor.
        assert_eq!(
            SelectedWindowData::new(WindowType::Crafting, 3),
            SelectedWindowData::of(WindowType::Crafting)
        );
        assert_eq!(
            SelectedWindowData::new(WindowType::Crafting, -1),
            SelectedWindowData::of(WindowType::Crafting)
        );
        assert_eq!(
            SelectedWindowData::new(WindowType::Crafting, 2),
            SelectedWindowData {
                window_type: WindowType::Crafting,
                extra_data: 2
            }
        );
        // A single-window type only accepts 0.
        assert_eq!(
            SelectedWindowData::new(WindowType::Upgrade, 1),
            SelectedWindowData::of(WindowType::Upgrade)
        );
    }

    #[test]
    fn ordinals_round_trip_in_declaration_order() {
        for (index, window_type) in WindowType::VALUES.iter().enumerate() {
            assert_eq!(window_type.ordinal(), index as i32);
            assert_eq!(WindowType::from_ordinal(index as i32), Some(*window_type));
        }
        assert_eq!(WindowType::from_ordinal(11), None);
        // `UNSPECIFIED` is the last ordinal, as in Java.
        assert_eq!(WindowType::from_ordinal(10), Some(WindowType::Unspecified));
    }

    #[test]
    fn the_client_and_each_player_have_their_own_window() {
        let mut windows = SelectedWindows::new();
        let upgrade = SelectedWindowData::of(WindowType::Upgrade);
        let side = SelectedWindowData::of(WindowType::SideConfig);
        assert!(windows.set_client(Some(upgrade)));
        // Setting the same window again changes nothing, so no packet is sent.
        assert!(!windows.set_client(Some(upgrade)));
        assert!(windows.set_client(Some(side)));
        assert_eq!(windows.client(), Some(side));

        windows.set_of(7, Some(upgrade));
        windows.set_of(9, Some(side));
        assert_eq!(windows.of(7), Some(upgrade));
        assert_eq!(windows.of(9), Some(side));
        assert_eq!(windows.tracked_players(), 2);
        windows.set_of(7, Some(side));
        assert_eq!(windows.of(7), Some(side));
        assert_eq!(windows.tracked_players(), 2);
        // Closing a menu forgets that player's window and nobody else's.
        windows.clear_of(7);
        assert_eq!(windows.of(7), None);
        assert_eq!(windows.of(9), Some(side));
    }
}
