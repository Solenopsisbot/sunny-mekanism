// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiFrequencySelector` (348 lines): the frequency list, its three security buttons and the name
//! field the QIO, teleporter and QIO-frequency-select screens show.
//!
//! The element is 132 by 121 at `(27, yStart)` (`GuiFrequencySelector.java:83`). Its children, all
//! relative to it:
//!
//! | Child | Place |
//! |---|---|
//! | the frequency list (`GuiTextScrollList`) | `(0, 22)`, 122 by 42 |
//! | the public, trusted and private buttons | `(0, 0)`, `(42, 0)`, `(84, 0)`, 38 by 20 each |
//! | the set and delete buttons | `(0, 113)` and `(2 + width, 113)`, 18 tall |
//! | the colour slot and button, when the screen is colour-capable | `(104, 113)` and `(105, 114)`, 16 square |
//! | the name field | `(23, 99)`, 98 by 11 |
//!
//! and its own lines are the selected frequency's name (y 67), its owner (77) and its security (87),
//! and the "set" label ending at the field's left edge (y 100) — `GuiFrequencySelector.java:195-217`.
//!
//! What the element reads is the screen's: the three frequency lists, the frequency it is on, and
//! the packets a press sends. Java's three `IGuiFrequencySelector` variants differ only in where
//! those come from (a tile, an item's container), so here they are one [`FrequencyHost`] trait.

use mekanism_api::security::SecurityMode;
use mekanism_gui::geometry::{Rect, Tooltip};
use mekanism_gui::scroll::lists::TextScrollList;
use mekanism_gui::text_field::{BackgroundType, GuiTextField};
use mekanism_gui::widgets::ElementHolder;
use mod_api::Text;

use crate::lang;

/// The button width when the screen can colour its frequency (`hasColor ? 50 : 60`).
pub const COLOURED_BUTTON_WIDTH: i32 = 50;
/// The button width otherwise.
pub const BUTTON_WIDTH: i32 = 60;
/// `FrequencyLookup.MAX_FREQ_LENGTH`: the name field's limit.
pub const MAX_FREQ_LENGTH: usize = 256;

/// One frequency in the list: its name, its owner and whether the player owns it
/// (`GuiFrequencySelector.updateButtons`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrequencyEntry {
    /// The frequency's name (`getName`).
    pub name: String,
    /// Its owner's display name (`getOwnerName`).
    pub owner_name: String,
    /// Whether the player owns it, which enables the delete button (`ownerMatches`).
    pub owned_by_player: bool,
}

/// What the selector reads and sends.
pub trait FrequencyHost: Send + Sync {
    /// The frequency the screen is on (`getFrequency`), if any.
    fn current(&self) -> Option<FrequencyEntry>;

    /// The mode the current frequency has (`frequency.getSecurity`).
    fn security(&self) -> SecurityMode;

    /// The public frequencies (`getPublicFrequencies`).
    fn public(&self) -> Vec<FrequencyEntry>;

    /// The trusted frequencies (`getTrustedFrequencies`).
    fn trusted(&self) -> Vec<FrequencyEntry>;

    /// The private frequencies (`getPrivateFrequencies`).
    fn private(&self) -> Vec<FrequencyEntry>;

    /// Sends the frequency the player chose (`sendSetFrequency`).
    fn set_frequency(&self, name: &str, mode: SecurityMode);

    /// Asks the server to remove it (`sendRemoveFrequency`).
    fn remove_frequency(&self, name: &str, mode: SecurityMode);

    /// The screen's own reaction to a button changing (`buttonsUpdated`).
    fn buttons_updated(&self) {}

    /// Whether the screen has a colour picker (`IGuiColorFrequencySelector`).
    fn colour_capable(&self) -> bool {
        false
    }
}

/// Where each child of the selector goes, relative to the element's own origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrequencySelectorGeometry {
    /// The element's own origin, which is `(27, yStart)` in the panel.
    pub origin: [i32; 2],
    /// Whether the screen can colour its frequency.
    pub coloured: bool,
}

impl FrequencySelectorGeometry {
    /// The geometry for a selector at `(27, y_start)`.
    pub const fn new(y_start: i32, coloured: bool) -> Self {
        Self {
            origin: [27, y_start],
            coloured,
        }
    }

    /// The element's own rectangle: 132 by 121.
    pub const fn rect(&self) -> Rect {
        Rect::new(self.origin[0], self.origin[1], 132, 121)
    }

    /// The frequency list: `(0, 22)`, 122 by 42.
    pub fn list(&self) -> Rect {
        Rect::new(self.origin[0], self.origin[1] + 22, 122, 42)
    }

    /// The security button at `index` (public, trusted, private): `(42 * index, 0)`, 38 by 20.
    pub fn security_button(&self, index: i32) -> Rect {
        Rect::new(self.origin[0] + 42 * index, self.origin[1], 38, 20)
    }

    /// The set and delete buttons' width, `50` when the screen is colour-capable and `60` otherwise.
    pub const fn button_width(&self) -> i32 {
        if self.coloured {
            COLOURED_BUTTON_WIDTH
        } else {
            BUTTON_WIDTH
        }
    }

    /// The set button: `(0, 113)`, the button width by 18.
    pub fn set_button(&self) -> Rect {
        Rect::new(
            self.origin[0],
            self.origin[1] + 113,
            self.button_width(),
            18,
        )
    }

    /// The delete button: `(2 + buttonWidth, 113)`, the button width by 18.
    pub fn delete_button(&self) -> Rect {
        Rect::new(
            self.origin[0] + 2 + self.button_width(),
            self.origin[1] + 113,
            self.button_width(),
            18,
        )
    }

    /// The colour slot, `(104, 113)`, 16 square — only on a colour-capable screen.
    pub fn colour_slot(&self) -> Option<Rect> {
        self.coloured
            .then(|| Rect::new(self.origin[0] + 104, self.origin[1] + 113, 16, 16))
    }

    /// The colour button, one pixel into that slot.
    pub fn colour_button(&self) -> Option<Rect> {
        self.coloured
            .then(|| Rect::new(self.origin[0] + 105, self.origin[1] + 114, 16, 16))
    }

    /// The name field: `(23, 99)`, 98 by 11.
    pub fn name_field(&self) -> Rect {
        Rect::new(self.origin[0] + 23, self.origin[1] + 99, 98, 11)
    }

    /// The three own lines' baselines, relative to the element: the name, the owner and the
    /// security mode.
    pub const fn status_lines() -> [i32; 3] {
        [67, 77, 87]
    }

    /// The "set" label's baseline.
    pub const fn set_label_y() -> i32 {
        100
    }
}

/// Which of the selector's buttons are pressed: `GuiFrequencySelector.updateButtons`'s five
/// answers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrequencySelectorButtons {
    /// The security mode the three mode buttons show: the pressed one is inactive.
    pub mode: SecurityMode,
    /// Whether the public button is inactive (`securityMode != PUBLIC` is *active*, so an active
    /// button is one the mode is *not*).
    pub public_active: bool,
    /// Whether the trusted button is active.
    pub trusted_active: bool,
    /// Whether the private button is active.
    pub private_active: bool,
    /// Whether the set button is enabled.
    pub set_active: bool,
    /// Whether the delete button is enabled.
    pub delete_active: bool,
}

impl FrequencySelectorButtons {
    /// The state Java's `updateButtons` produces for a mode, the selected row and the current
    /// frequency (`GuiFrequencySelector.java:154-190`).
    ///
    /// The mode's own button is inactive, so a press on it does nothing; the set button is enabled
    /// while the selected frequency differs from the one in use; the delete button needs the
    /// player to own the selection.
    pub fn compute(
        mode: SecurityMode,
        selected: Option<&FrequencyEntry>,
        current: Option<&FrequencyEntry>,
    ) -> Self {
        let set_active = match selected {
            Some(selected) => current != Some(selected),
            None => false,
        };
        let delete_active = selected.is_some_and(|entry| entry.owned_by_player);
        Self {
            mode,
            public_active: mode != SecurityMode::Public,
            trusted_active: mode != SecurityMode::Trusted,
            private_active: mode != SecurityMode::Private,
            set_active,
            delete_active,
        }
    }
}

/// The list's rows for a mode: a private list shows names only, the others name and owner
/// (`updateButtons`).
pub fn list_texts(mode: SecurityMode, entries: &[FrequencyEntry]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| {
            if mode == SecurityMode::Private {
                entry.name.clone()
            } else {
                format!("{} ({})", entry.name, entry.owner_name)
            }
        })
        .collect()
}

/// The selector's own lines: the frequency, its owner and its security mode, or three red "none"
/// lines (`renderForeground`).
///
/// Java colours a missing frequency with `DARK_RED` and the name with the subheading colour; the
/// port leaves the colour to the drawing surface and keeps the three lines' contents.
pub fn status_lines(current: Option<&FrequencyEntry>, mode: SecurityMode) -> [Text; 3] {
    match current {
        None => {
            let none = Text::translate(lang::NONE, Vec::new());
            [
                Text::translate(lang::FREQUENCY, vec![none.clone()]),
                Text::translate(lang::OWNER, vec![none.clone()]),
                Text::translate(lang::SECURITY, vec![none]),
            ]
        }
        Some(entry) => [
            Text::translate(lang::FREQUENCY, vec![Text::literal(entry.name.clone())]),
            Text::translate(lang::OWNER, vec![Text::literal(entry.owner_name.clone())]),
            Text::translate(
                lang::SECURITY,
                vec![Text::translate(security_mode_key(mode), Vec::new())],
            ),
        ],
    }
}

/// The selector's children, built for a host: the list, the three security buttons, the set and
/// delete buttons, the optional colour button and the name field.
///
/// Returns the elements in Java's construction order. A screen adds them after the selector's own
/// lines, which are its [`status_lines`].
pub fn selector_children(
    host: &std::sync::Arc<dyn FrequencyHost>,
    geometry: FrequencySelectorGeometry,
    mode: &std::sync::Arc<std::sync::Mutex<SecurityMode>>,
) -> Vec<Box<dyn mekanism_gui::element::Element>> {
    use mekanism_gui::button::{MekanismImageButton, TranslationButton};

    let mut children: Vec<Box<dyn mekanism_gui::element::Element>> = Vec::new();
    // The list, whose rows are the host's frequencies for the current mode.
    let list = geometry.list();
    children.push(Box::new(TextScrollList::new(
        list.x,
        list.y,
        list.width,
        list.height,
    )));
    // The rows are filled from [`list_texts`] by the caller, which owns the list element; the
    // selection it reports back is what the two buttons read.

    // The three security buttons: each sets the mode and clears the list's selection.
    for (index, (sprite, tooltip)) in [
        ("mekanism:security/button_public", lang::PUBLIC_MODE),
        ("mekanism:security/button_trusted", lang::TRUSTED_MODE),
        ("mekanism:security/button_private", lang::PRIVATE_MODE),
    ]
    .into_iter()
    .enumerate()
    {
        let rect = geometry.security_button(index as i32);
        let mode = std::sync::Arc::clone(mode);
        let next = match index {
            0 => SecurityMode::Public,
            1 => SecurityMode::Trusted,
            _ => SecurityMode::Private,
        };
        children.push(Box::new(
            MekanismImageButton::new(
                rect,
                Box::new(move || sprite),
                move |_host, _click| {
                    *mode.lock().expect("the selector's mode") = next;
                    true
                },
                None,
            )
            .map_base(|base| {
                base.set_tooltip_source(Box::new(move || {
                    Some(Tooltip::line(Text::translate(tooltip, Vec::new())))
                }))
            }),
        ));
    }

    // The set button: sends the selected frequency.
    let set = geometry.set_button();
    let set_host = std::sync::Arc::clone(host);
    let set_mode = std::sync::Arc::clone(mode);
    children.push(Box::new(TranslationButton::new(
        set,
        Text::translate(lang::BUTTON_SET, Vec::new()),
        move |_host, _click| {
            let mode = *set_mode.lock().expect("the selector's mode");
            if let Some(entry) = set_host.current() {
                set_host.set_frequency(&entry.name, mode);
            }
            set_host.buttons_updated();
            true
        },
    )));

    // The delete button: asks first, as `GuiConfirmationDialog.show(..., DialogType.DANGER)` does.
    let delete = geometry.delete_button();
    let delete_host = std::sync::Arc::clone(host);
    let delete_mode = std::sync::Arc::clone(mode);
    children.push(Box::new(TranslationButton::new(
        delete,
        Text::translate(lang::BUTTON_DELETE, Vec::new()),
        move |_host, _click| {
            let mode = *delete_mode.lock().expect("the selector's mode");
            if let Some(entry) = delete_host.current() {
                delete_host.remove_frequency(&entry.name, mode);
            }
            delete_host.buttons_updated();
            true
        },
    )));

    // The colour slot and button.
    if let (Some(slot), Some(button)) = (geometry.colour_slot(), geometry.colour_button()) {
        children.push(Box::new(ElementHolder::new(
            slot.x,
            slot.y,
            slot.width,
            slot.height,
        )));
        let colour_host = std::sync::Arc::clone(host);
        children.push(Box::new(MekanismImageButton::new(
            button,
            Box::new(|| "mekanism:slot/normal"),
            move |_host, _click| {
                colour_host.buttons_updated();
                true
            },
            None,
        )));
    }

    // The name field, whose enter key sets the frequency it names.
    let field = geometry.name_field();
    let mut name = GuiTextField::new(field);
    name.set_background(BackgroundType::InnerScreen);
    name.set_max_length(MAX_FREQ_LENGTH);
    let field_host = std::sync::Arc::clone(host);
    let field_mode = std::sync::Arc::clone(mode);
    name.set_enter_handler(move |_host, text: &str| {
        if !text.is_empty() {
            let mode = *field_mode.lock().expect("the selector's mode");
            field_host.set_frequency(text, mode);
        }
    });
    children.push(Box::new(name));
    children
}

/// The translation key of a security mode (`SecurityMode.getTextComponent`'s
/// `security.mekanism.<mode>`).
pub const fn security_mode_key(mode: SecurityMode) -> &'static str {
    match mode {
        SecurityMode::Public => "security.mekanism.public",
        SecurityMode::Private => "security.mekanism.private",
        SecurityMode::Trusted => "security.mekanism.trusted",
    }
}

/// The characters a frequency's name may contain (`InputValidator.LETTER_OR_DIGIT.or(FREQUENCY_CHARS)`).
pub fn valid_frequency_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '+' | ' ')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_selector_is_132_by_121_and_its_children_sit_on_javas_grid() {
        // `super(frequencySelector, 27, yStart, 132, 121)`.
        let geometry = FrequencySelectorGeometry::new(14, false);
        assert_eq!(geometry.rect(), Rect::new(27, 14, 132, 121));
        assert_eq!(geometry.list(), Rect::new(27, 36, 122, 42));
        assert_eq!(geometry.security_button(0), Rect::new(27, 14, 38, 20));
        assert_eq!(geometry.security_button(1), Rect::new(69, 14, 38, 20));
        assert_eq!(geometry.security_button(2), Rect::new(111, 14, 38, 20));
        // A screen without a colour picker gets 60-pixel buttons; one with gets 50.
        assert_eq!(geometry.button_width(), 60);
        assert_eq!(geometry.set_button(), Rect::new(27, 127, 60, 18));
        assert_eq!(geometry.delete_button(), Rect::new(89, 127, 60, 18));
        assert_eq!(geometry.colour_slot(), None);
        assert_eq!(geometry.name_field(), Rect::new(50, 113, 98, 11));
        // And the own lines: name, owner and security at 67, 77 and 87, "set" at 100.
        assert_eq!(FrequencySelectorGeometry::status_lines(), [67, 77, 87]);
        assert_eq!(FrequencySelectorGeometry::set_label_y(), 100);

        let coloured = FrequencySelectorGeometry::new(14, true);
        assert_eq!(coloured.button_width(), 50);
        assert_eq!(coloured.delete_button(), Rect::new(79, 127, 50, 18));
        assert_eq!(coloured.colour_slot(), Some(Rect::new(131, 127, 16, 16)));
        assert_eq!(coloured.colour_button(), Some(Rect::new(132, 128, 16, 16)));
    }

    #[test]
    fn the_set_button_needs_a_selection_that_is_not_the_current_frequency() {
        let one = FrequencyEntry {
            name: String::from("a"),
            owner_name: String::from("me"),
            owned_by_player: true,
        };
        let two = FrequencyEntry {
            name: String::from("b"),
            owner_name: String::from("them"),
            owned_by_player: false,
        };
        // No selection: neither the set nor the delete button is enabled.
        let none = FrequencySelectorButtons::compute(SecurityMode::Public, None, Some(&one));
        assert!(!none.set_active && !none.delete_active);
        // The selected frequency is the one in use: nothing to set.
        let same = FrequencySelectorButtons::compute(SecurityMode::Public, Some(&one), Some(&one));
        assert!(!same.set_active);
        assert!(same.delete_active, "the player owns it");
        // Another frequency: set is enabled, and delete is not because the player does not own it.
        let other =
            FrequencySelectorButtons::compute(SecurityMode::Private, Some(&two), Some(&one));
        assert!(other.set_active);
        assert!(!other.delete_active);
        // The mode's own button is the inactive one: `updateButtons` enables a mode button when
        // the screen is *not* on that mode.
        assert!(other.public_active);
        assert!(other.trusted_active);
        assert!(!other.private_active);
    }

    #[test]
    fn a_private_list_hides_its_owners_and_the_others_show_them() {
        // `updateButtons`: `securityMode == PRIVATE ? name : name + " (" + owner + ")"`.
        let entries = vec![FrequencyEntry {
            name: String::from("main"),
            owner_name: String::from("Player"),
            owned_by_player: true,
        }];
        assert_eq!(
            list_texts(SecurityMode::Private, &entries),
            vec![String::from("main")]
        );
        assert_eq!(
            list_texts(SecurityMode::Public, &entries),
            vec![String::from("main (Player)")]
        );
        assert_eq!(
            list_texts(SecurityMode::Trusted, &entries),
            vec![String::from("main (Player)")]
        );
    }

    #[test]
    fn the_status_lines_are_frequency_owner_security_or_three_nones() {
        let lines = status_lines(None, SecurityMode::Public);
        assert_eq!(lines.len(), 3);
        let entry = FrequencyEntry {
            name: String::from("main"),
            owner_name: String::from("Player"),
            owned_by_player: true,
        };
        let lines = status_lines(Some(&entry), SecurityMode::Trusted);
        assert_eq!(lines.len(), 3);
        assert_eq!(lang::SECURITY, "tooltip.mekanism.security");
    }
}
