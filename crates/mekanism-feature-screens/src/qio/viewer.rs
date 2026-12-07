// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiQIOItemViewer` (251 lines): the QIO item viewer every dashboard is.
//!
//! The viewer is a panel whose size follows the client config's slot grid
//! ([`crate::frames::viewer_frame`]) and whose elements are laid out around that grid: the
//! frequency line and its tooltip on top, the search field under it, the item grid with its scroll
//! bar, the sort drop-down and direction toggle beneath the grid, and four side tabs — the
//! shift-click direction, whether rejects go to the inventory, whether the search field takes
//! focus, and the crafting windows.
//!
//! Three behaviours are the viewer's own rather than an element's:
//!
//! - **the search field's accepted characters** (`GuiQIOItemViewer.isValidSearchChar`): the game's
//!   letters and digits plus Mekanism's own specials and the four query prefixes;
//! - **the resize controls' bounds** (`resize`): the grid grows or shrinks by one and is clamped to
//!   `SLOTS_X_MIN..SLOTS_X_MAX` and `SLOTS_Y_MIN..slots_y_max(gui height)`, and a viewer whose
//!   configured rows no longer fit shrinks itself on the next layout (`repositionElements`);
//! - **shift pauses the sort** while it is held, because a shift-click is a bulk transfer
//!   (`keyPressed`/`keyReleased`).
//!
//! `recreateViewer` — replacing the whole screen and menu when the grid changes, carrying the
//! search text and the open windows over — is the game's job here: a menu type's screen is built
//! from data, not by constructing another screen (see `PORTING.md` §4).

use std::sync::Arc;

use mekanism_config::MekanismConfig;
use mekanism_config::types::{
    ListSortType, QIO_SLOTS_X_MAX, QIO_SLOTS_X_MIN, QIO_SLOTS_Y_MAX, QIO_SLOTS_Y_MIN, SortDirection,
};
use mekanism_gui::custom::{ResizeControls, ResizeType};
use mekanism_gui::geometry::Rect;
use mekanism_gui::scroll::lists::{ScrollableSlot, SlotScroll};
use mekanism_gui::text::TEXT_ACTIVE_BUTTON;
use mekanism_gui::text_field::{BackgroundType, GuiTextField};
use mekanism_gui::widgets::InnerScreen;
use mekanism_gui::widgets::controls::{
    DigitalIconToggle, Dropdown, DropdownOption, IconToggleOption,
};
use mekanism_screens::screen::MekanismScreen;
use mod_api::Text;

use crate::lang;
use crate::parts::ToggleTab;
use crate::parts::toggle_tab::{
    CONFIG_TAB_COLOUR, CRAFTING_IN, CRAFTING_OUT, TARGET_DIRECTION_COLOUR,
};
use crate::qio::frequency::{FrequencyView, frequency_text, frequency_tooltip};

/// The viewer's search field's maximum length (`setMaxLength(50)`).
pub const SEARCH_MAX_LENGTH: usize = 50;

/// The characters the search field accepts on top of letters and digits
/// (`GuiQIOItemViewer.ALLOWED_SPECIAL_CHARS`).
pub const ALLOWED_SPECIAL_CHARS: [char; 11] =
    ['_', ' ', '-', '/', '.', '"', '\'', '|', '(', ')', ':'];

/// The four query prefixes the field also accepts (`QueryType.getPrefixChars()`), in the QIO
/// search parser's declaration order (`mekanism_qio::search::QueryType`).
pub const QUERY_PREFIX_CHARS: [char; 4] = ['~', '@', '$', '#'];

/// `QIOItemViewerContainer.getSlotsYMax`: as many rows as five percent of the GUI's scaled height
/// leaves room for, at least two and at most 48.
pub fn slots_y_max(gui_scaled_height: i32) -> i32 {
    // `Mth.ceil(height * 0.05 - 8) + 1`, clamped to `SLOTS_Y_MIN..=SLOTS_Y_MAX`.
    let rows = ((f64::from(gui_scaled_height) * 0.05) - 8.0).ceil() as i32 + 1;
    rows.clamp(QIO_SLOTS_Y_MIN, QIO_SLOTS_Y_MAX)
}

/// `GuiQIOItemViewer.isAllowedSpecialChar`: one of Mekanism's specials or a query prefix, inside
/// the BMP (Java rejects anything outside it).
pub fn is_allowed_special_char(c: char) -> bool {
    ALLOWED_SPECIAL_CHARS.contains(&c) || QUERY_PREFIX_CHARS.contains(&c)
}

/// `GuiQIOItemViewer.isValidSearchChar`: a special, a digit or a letter.
pub fn is_valid_search_char(c: char) -> bool {
    is_allowed_special_char(c) || c.is_ascii_digit() || c.is_alphabetic()
}

/// Where each element of a QIO item viewer goes, from the panel's size and the configured grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewerGeometry {
    /// The panel's width (`imageWidth`).
    pub image_width: i32,
    /// The panel's height (`imageHeight`).
    pub image_height: i32,
    /// How many item slots the grid is wide (`MekanismConfig.client.qioItemViewerSlotsX`).
    pub slots_x: i32,
    /// How many it is tall.
    pub slots_y: i32,
}

impl ViewerGeometry {
    /// The geometry for a panel and a configured grid.
    pub const fn new(image_width: i32, image_height: i32, slots_x: i32, slots_y: i32) -> Self {
        Self {
            image_width,
            image_height,
            slots_x,
            slots_y,
        }
    }

    /// The frequency line's inner screen: `(7, 15)`, `imageWidth - 16` by 12.
    pub fn frequency_screen(&self) -> Rect {
        Rect::new(7, 15, self.image_width - 16, 12)
    }

    /// The search field: `(50, 15 + 12 + 3)`, `imageWidth - 50 - 10` by 10.
    pub fn search_field(&self) -> Rect {
        Rect::new(50, 30, self.image_width - 60, 10)
    }

    /// The item grid: `(7, SLOTS_START_Y)`, `slots_x` by `slots_y` 18-pixel cells plus the bar's
    /// 18 pixels.
    pub fn slot_scroll(&self) -> Rect {
        Rect::new(
            7,
            crate::frames::SLOTS_START_Y,
            self.slots_x * 18 + 18,
            self.slots_y * 18,
        )
    }

    /// The sort drop-down: `imageWidth - 63`, one pixel under the grid, 41 wide.
    pub fn sort_dropdown(&self) -> Rect {
        Rect::new(
            self.image_width - 63,
            crate::frames::SLOTS_START_Y + self.slots_y * 18 + 1,
            41,
            12,
        )
    }

    /// The sort-direction toggle: 12 square, one pixel under the grid, 9 + 12 from the right edge.
    pub fn sort_direction_toggle(&self) -> Rect {
        Rect::new(
            self.image_width - 9 - 12,
            crate::frames::SLOTS_START_Y + self.slots_y * 18 + 1,
            12,
            12,
        )
    }

    /// The shift-click direction tab: the panel's left edge at y 60 (`GuiTargetDirectionTab`).
    pub fn target_direction_tab(&self) -> Rect {
        Rect::new(-26, 60, 26, 18)
    }

    /// The rejects-destination tab: the left edge, 35 pixels up from the bottom.
    pub fn rejects_tab(&self) -> Rect {
        Rect::new(-26, self.image_height - 35, 26, 18)
    }

    /// The search-focus tab: the panel's right edge at y 6.
    pub fn search_focus_tab(&self) -> Rect {
        Rect::new(self.image_width, 6, 26, 18)
    }

    /// The crafting-window tab: the left edge at y 34.
    pub fn crafting_tab(&self) -> Rect {
        Rect::new(-26, 34, 26, 18)
    }

    /// The resize controls: the left edge, half way down the scaled window
    /// (`(scaledHeight / 2) - topPos`, which is the panel's own y when the panel is centred).
    pub fn resize_controls(&self, gui_scaled_height: i32) -> Rect {
        Rect::new(-26, gui_scaled_height / 2, 26, 40)
    }

    /// The "search" label's baseline: `(4, 31)`, right-aligned into the gap before the field
    /// (`drawScrollingString(..., LIST_SEARCH, 4, 31, RIGHT, ..., searchField.getRelativeX() - 4, 3, false)`).
    pub fn search_label(&self) -> [i32; 2] {
        [4, 31]
    }
}

/// What the viewer reads from its menu (`QIOItemViewerContainer`), package E16's and B9's.
///
/// The menu owns the item list, the counts, the synced sort type and direction, the search text and
/// the shift-click destination; the port asks rather than reaching into a menu it cannot name.
pub trait QioViewerMenu: Send + Sync {
    /// The rows the grid draws, after the search and sort (`getQIOItemList`).
    fn item_list(&self) -> Vec<ScrollableSlot>;

    /// How many items the network holds (`getTotalItems`).
    fn total_items(&self) -> i64;

    /// How many it can hold (`getCountCapacity`).
    fn count_capacity(&self) -> i64;

    /// How many distinct types it holds (`getTotalTypes`).
    fn total_types(&self) -> i32;

    /// How many distinct types it can hold (`getTypeCapacity`).
    fn type_capacity(&self) -> i32;

    /// The synced sort type (`getSortType`).
    fn sort_type(&self) -> ListSortType;

    /// Stores a new sort type (`setSortType`).
    fn set_sort_type(&self, sort: ListSortType);

    /// The synced sort direction (`getSortDirection`).
    fn sort_direction(&self) -> SortDirection;

    /// Stores a new sort direction (`setSortDirection`).
    fn set_sort_direction(&self, direction: SortDirection);

    /// Sends the search text to the server (`updateSearch(text, true)`).
    fn update_search(&self, text: &str);

    /// Pauses or resumes sorting while Shift is held (`pauseSorting`).
    fn pause_sorting(&self, paused: bool);

    /// Whether a shift-click goes into the frequency rather than the player's inventory
    /// (`shiftClickIntoFrequency`).
    fn shift_click_into_frequency(&self) -> bool;

    /// Flips the shift-click destination (`toggleTargetDirection`).
    fn toggle_target_direction(&self, host: &mut dyn mod_api::ClientHost);

    /// Takes, places or shift-takes the row at `index` (`ISlotClickHandler`'s three packets).
    fn slot_clicked(
        &self,
        host: &mut dyn mod_api::ClientHost,
        index: Option<usize>,
        button: i32,
        shift: bool,
    ) -> bool;
}

/// A sort type as the drop-down draws it (`ListSortType implements IDropdownEnum`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SortChoice(pub ListSortType);

impl DropdownOption for SortChoice {
    fn short_name(&self) -> Text {
        use mekanism_api::text::HasTranslationKey;
        Text::translate(self.0.translation_key(), Vec::new())
    }

    fn tooltip(&self) -> Vec<Text> {
        vec![Text::translate(
            self.0.tooltip_translation_key(),
            Vec::new(),
        )]
    }
}

/// The sort direction as the icon toggle draws it (`SortDirection implements IToggleEnum`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectionChoice(pub SortDirection);

impl DirectionChoice {
    /// The two options, in `SortDirection`'s order.
    pub const ALL: [Self; 2] = [
        Self(SortDirection::Ascending),
        Self(SortDirection::Descending),
    ];
}

impl IconToggleOption for DirectionChoice {
    fn icon(&self) -> &'static str {
        match self.0 {
            SortDirection::Ascending => "mekanism:button/arrow_up",
            SortDirection::Descending => "mekanism:button/arrow_down",
        }
    }

    fn tooltip(&self) -> Text {
        Text::translate(self.0.tooltip_translation_key(), Vec::new())
    }
}

/// The viewer's elements, built for a screen of `geometry`'s panel.
pub struct ViewerElements {
    /// Where each one goes.
    pub geometry: ViewerGeometry,
}

impl ViewerElements {
    /// The elements of a viewer whose panel is `geometry`'s.
    pub const fn new(geometry: ViewerGeometry) -> Self {
        Self { geometry }
    }

    /// Adds the viewer's elements to `screen`, in Java's order, and sets the screen's own lines.
    ///
    /// `frequency` supplies the line's name and the network's counts; `menu` the grid, the sort
    /// state and the search text's destination; `gui_scaled_height` places the resize controls.
    #[allow(clippy::too_many_arguments)]
    pub fn add(
        &self,
        screen: &mut MekanismScreen,
        menu: Arc<dyn QioViewerMenu>,
        frequency: Arc<dyn FrequencyView>,
        gui_scaled_height: i32,
    ) {
        let geometry = self.geometry;
        // The frequency line and its tooltip (`GuiQIOItemViewer.addGuiElements`'s first element).
        let text_frequency = Arc::clone(&frequency);
        let tooltip_frequency = Arc::clone(&frequency);
        let line = InnerScreen::with_text(
            geometry.frequency_screen().x,
            geometry.frequency_screen().y,
            geometry.frequency_screen().width,
            geometry.frequency_screen().height,
            move || frequency_text(text_frequency.as_ref()),
        )
        .tooltip(move || frequency_tooltip(tooltip_frequency.as_ref()));
        screen.add_element(Box::new(line));

        // The search field: no offset, the element-holder background, a 50-character limit, the
        // viewer's characters, white text, and every change reported to the menu.
        let field = geometry.search_field();
        let mut search = GuiTextField::new(field);
        search.set_offset(0, -1);
        search.set_input_validator(is_valid_search_char);
        search.set_background(BackgroundType::ElementHolder);
        search.set_max_length(SEARCH_MAX_LENGTH);
        search.set_text_color(TEXT_ACTIVE_BUTTON);
        let search_menu = Arc::clone(&menu);
        search.set_responder(move |text| search_menu.update_search(text));
        screen.add_element(Box::new(search));

        // The item grid (`GuiSlotScroll`), whose clicks are the menu's take/place/shift-take.
        let grid = geometry.slot_scroll();
        let list_menu = Arc::clone(&menu);
        let click_menu = Arc::clone(&menu);
        let slots = SlotScroll::new(
            grid.x,
            grid.y,
            geometry.slots_x,
            geometry.slots_y,
            move || list_menu.item_list(),
            Box::new(move |index, button, shift, host| {
                click_menu.slot_clicked(host, index, button, shift); // A refused click changes nothing.
            }),
        );
        screen.add_element(Box::new(slots));

        // The sort drop-down and the direction toggle.
        let dropdown = geometry.sort_dropdown();
        let sort_menu = Arc::clone(&menu);
        let set_menu = Arc::clone(&menu);
        screen.add_element(Box::new(Dropdown::new(
            dropdown.x,
            dropdown.y,
            dropdown.width,
            ListSortType::ALL.map(SortChoice).to_vec(),
            move || SortChoice(sort_menu.sort_type()),
            move |choice: SortChoice| set_menu.set_sort_type(choice.0),
        )));
        let toggle = geometry.sort_direction_toggle();
        let read_menu = Arc::clone(&menu);
        let write_menu = Arc::clone(&menu);
        screen.add_element(Box::new(DigitalIconToggle::new(
            toggle.x,
            toggle.y,
            toggle.width,
            toggle.height,
            DirectionChoice::ALL.to_vec(),
            move || DirectionChoice(read_menu.sort_direction()),
            move |choice: DirectionChoice| write_menu.set_sort_direction(choice.0),
        )));

        // The shift-click direction tab: `button/crafting_in` while shift-clicks go into the
        // frequency, `crafting_out` while they go to the window (`GuiTargetDirectionTab`).
        let tab = geometry.target_direction_tab();
        let direction_menu = Arc::clone(&menu);
        let press_menu = Arc::clone(&menu);
        screen.add_element(Box::new(
            ToggleTab::new(
                tab.x,
                tab.y,
                true,
                TARGET_DIRECTION_COLOUR,
                CRAFTING_IN,
                CRAFTING_OUT,
                move || direction_menu.shift_click_into_frequency(),
            )
            .tooltips(
                Text::translate(lang::QIO_TRANSFER_TO_WINDOW, Vec::new()),
                Text::translate(lang::QIO_TRANSFER_TO_FREQUENCY, Vec::new()),
            )
            .on_click(move |host, _click| {
                press_menu.toggle_target_direction(host);
                true
            }),
        ));

        // Whether rejects go to the inventory: the client config's value, toggled in place.
        let rejects = geometry.rejects_tab();
        screen.add_element(Box::new(
            ToggleTab::new(
                rejects.x,
                rejects.y,
                true,
                CONFIG_TAB_COLOUR,
                "mekanism:button/recipe_viewer_inventory",
                "mekanism:button/recipe_viewer_frequency",
                || {
                    MekanismConfig::client()
                        .qio_rejects_to_inventory
                        .get_or_default()
                },
            )
            .tooltips(
                Text::translate(lang::QIO_REJECTS_TO_INVENTORY, Vec::new()),
                Text::translate(lang::QIO_REJECTS_TO_FREQUENCY, Vec::new()),
            )
            .on_click(|_host, _click| {
                let config = MekanismConfig::client();
                let value = config.qio_rejects_to_inventory.get_or_default();
                config.qio_rejects_to_inventory.set(value);
                true
            }),
        ));

        // Whether the search field takes the focus by itself (`qioAutoFocusSearchBar`).
        let focus = geometry.search_focus_tab();
        screen.add_element(Box::new(
            ToggleTab::new(
                focus.x,
                focus.y,
                false,
                CONFIG_TAB_COLOUR,
                "mekanism:button/searchbar_autofocus_off",
                "mekanism:button/searchbar_autofocus_on",
                || {
                    MekanismConfig::client()
                        .qio_auto_focus_search_bar
                        .get_or_default()
                },
            )
            .tooltips(
                Text::translate(lang::QIO_SEARCH_MANUAL_FOCUS, Vec::new()),
                Text::translate(lang::QIO_SEARCH_AUTO_FOCUS, Vec::new()),
            )
            .on_click(|_host, _click| {
                let config = MekanismConfig::client();
                let value = config.qio_auto_focus_search_bar.get_or_default();
                config.qio_auto_focus_search_bar.set(!value);
                true
            }),
        ));

        // The resize controls: one row per press, bounded by the config's grid and the GUI's height.
        let resize = geometry.resize_controls(gui_scaled_height);
        screen.add_element(Box::new(ResizeControls::new(
            resize.y,
            || {
                MekanismConfig::client()
                    .qio_item_viewer_slots_y
                    .get_or_default()
            },
            QIO_SLOTS_Y_MIN,
            slots_y_max(gui_scaled_height),
            move |resize_type, adjust_max| resize_grid(resize_type, adjust_max, gui_scaled_height),
        )));

        // The crafting windows' tab.
        super::live::crafting_tab(screen);
    }
}

/// `GuiQIOItemViewer.resize`: one row or column more or less, or all the way to the limit when the
/// press came with the "adjust max" modifier.
///
/// Java writes the answer into the client config and saves it, then recreates the viewer; here the
/// config is written and the answer says whether anything changed, so the caller can rebuild.
pub fn resize_grid(resize_type: ResizeType, adjust_max: bool, gui_scaled_height: i32) -> bool {
    let client = MekanismConfig::client();
    let (width, height) = match resize_type {
        ResizeType::ExpandX => (
            Some(if adjust_max {
                QIO_SLOTS_X_MAX
            } else {
                client.qio_item_viewer_slots_x.get_or_default() + 1
            }),
            None,
        ),
        ResizeType::ShrinkX => (
            Some(if adjust_max {
                QIO_SLOTS_X_MIN
            } else {
                client.qio_item_viewer_slots_x.get_or_default() - 1
            }),
            None,
        ),
        ResizeType::ExpandY => (
            None,
            Some(if adjust_max {
                slots_y_max(gui_scaled_height)
            } else {
                client.qio_item_viewer_slots_y.get_or_default() + 1
            }),
        ),
        ResizeType::ShrinkY => (
            None,
            Some(if adjust_max {
                QIO_SLOTS_Y_MIN
            } else {
                client.qio_item_viewer_slots_y.get_or_default() - 1
            }),
        ),
    };
    if width.is_none() && height.is_none() {
        return false;
    }
    if let Some(width) = width {
        client
            .qio_item_viewer_slots_x
            .set(width.clamp(QIO_SLOTS_X_MIN, QIO_SLOTS_X_MAX));
    }
    if let Some(height) = height {
        client
            .qio_item_viewer_slots_y
            .set(height.clamp(QIO_SLOTS_Y_MIN, slots_y_max(gui_scaled_height)));
    }
    true
}

/// `GuiQIOItemViewer.repositionElements`: the rows the config asks for may no longer fit the
/// window, in which case the viewer shrinks to the tallest that does.
///
/// Returns the row count the viewer should use now, which is the config's own when it fits.
pub fn fitted_rows(configured: i32, gui_scaled_height: i32) -> i32 {
    configured.min(slots_y_max(gui_scaled_height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_field_takes_mekanisms_specials_and_the_query_prefixes_but_not_punctuation() {
        // `ALLOWED_SPECIAL_CHARS` plus `QueryType.getPrefixChars()`, then letters and digits.
        for c in ALLOWED_SPECIAL_CHARS {
            assert!(is_valid_search_char(c), "{c} is one of Mekanism's specials");
        }
        for c in QUERY_PREFIX_CHARS {
            assert!(is_valid_search_char(c));
        }
        assert!(is_valid_search_char('a'));
        assert!(is_valid_search_char('7'));
        // A character outside those sets is refused, so the field cannot type a query it cannot
        // parse.
        for c in ['!', '*', '\\', '=', '%', '<'] {
            assert!(!is_valid_search_char(c), "{c} is not accepted");
        }
    }

    #[test]
    fn the_grid_is_bounded_by_the_windows_height() {
        // `getSlotsYMax` = `clamp(ceil(height * 0.05 - 8) + 1, 2, 48)`.
        assert_eq!(slots_y_max(480), 17);
        assert_eq!(slots_y_max(240), 5);
        // A tiny window still has the minimum's two rows...
        assert_eq!(slots_y_max(100), QIO_SLOTS_Y_MIN);
        // ...and a 4K one stops at the maximum.
        assert_eq!(slots_y_max(2160), QIO_SLOTS_Y_MAX);
        // A viewer configured for 20 rows shrinks to 17 in a 480-pixel window.
        assert_eq!(fitted_rows(20, 480), 17);
        assert_eq!(fitted_rows(4, 480), 4);
    }

    #[test]
    fn the_elements_sit_where_the_viewer_puts_them() {
        // `calcWidth` = `16 + 8 * 18 + 18` = 178, `calcHeight` = `43 + 4 * 18 + 96` = 211.
        let geometry = ViewerGeometry::new(178, 211, 8, 4);
        assert_eq!(geometry.frequency_screen(), Rect::new(7, 15, 162, 12));
        // The search field starts under the frequency line: `15 + 12 + 3` = 30.
        assert_eq!(geometry.search_field(), Rect::new(50, 30, 118, 10));
        // The grid starts at `SLOTS_START_Y`, 18 pixels per column plus the bar's own 18.
        assert_eq!(geometry.slot_scroll(), Rect::new(7, 43, 162, 72));
        // The sort controls sit one pixel under the grid, at `imageWidth - 63` and
        // `imageWidth - 9 - 12`.
        assert_eq!(geometry.sort_dropdown(), Rect::new(115, 116, 41, 12));
        assert_eq!(
            geometry.sort_direction_toggle(),
            Rect::new(157, 116, 12, 12)
        );
        // The four side tabs: left edge at 60 and 34 and 35 up from the bottom, right edge at 6.
        assert_eq!(geometry.target_direction_tab(), Rect::new(-26, 60, 26, 18));
        assert_eq!(geometry.crafting_tab(), Rect::new(-26, 34, 26, 18));
        assert_eq!(geometry.rejects_tab(), Rect::new(-26, 211 - 35, 26, 18));
        assert_eq!(geometry.search_focus_tab(), Rect::new(178, 6, 26, 18));
        // The resize controls start half way down the scaled window.
        assert_eq!(geometry.resize_controls(480), Rect::new(-26, 240, 26, 40));
        // The search label is right-aligned into the gap before the field.
        assert_eq!(geometry.search_label(), [4, 31]);
    }

    #[test]
    fn the_sort_dropdown_and_toggle_name_their_options() {
        use mekanism_api::text::HasTranslationKey;
        assert_eq!(ListSortType::ALL.len(), 4);
        assert_eq!(
            SortChoice(ListSortType::Name).0.translation_key(),
            "qio.mekanism.sort_name"
        );
        assert_eq!(
            SortChoice(ListSortType::RegistryName)
                .0
                .tooltip_translation_key(),
            "qio.mekanism.sort_registry_name.desc"
        );
        // `SortDirection`'s two icons are the up and down arrows.
        assert_eq!(
            DirectionChoice(SortDirection::Ascending).icon(),
            "mekanism:button/arrow_up"
        );
        assert_eq!(
            DirectionChoice(SortDirection::Descending).icon(),
            "mekanism:button/arrow_down"
        );
        assert_eq!(DirectionChoice::ALL.len(), 2);
    }
}
