// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The editing model `GuiTextField` wraps: vanilla's `EditBox` without the widget.
//!
//! Mekanism's `GuiTextField` is a `GuiElement` around vanilla's `EditBox` (`ClearingEditBox`, which
//! adds the `§` colour marker when the screen asks for colours). The port cannot use a vanilla
//! widget, so the model is here: the value, the cursor, the selection, the scrolling display
//! position, the word-wise movement, the deletion and the allowed-character filter — the
//! arithmetic of `EditBox` 26.3, checked against its bytecode and decompiled source, with each
//! constant naming the method it comes from.
//!
//! **Widths.** Vanilla asks the font where a character sits; an input handler has no font, so the
//! model keeps the advances the last frame measured ([`EditModel::learn_width`]) and adds them up.
//! Minecraft's font is additive per character (there is no kerning), so a sum of advances is what
//! `Font.width` answers; a character that has never been drawn is zero pixels wide until the next
//! frame measures it, which only affects the scroll position of a character being typed.
//!
//! **Positions** are byte offsets into [`EditModel::value`], always on a character boundary.
//! Vanilla counts UTF-16 code units; lengths (and therefore the maximum length) are counted in
//! UTF-16 units so that [`EditModel::max_length`] means what Java's does.

use crate::text::LINE_HEIGHT;

/// GLFW's shift modifier (`GLFW_MOD_SHIFT`), the bit `mod_api::ClientModifiers::shift` reads.
pub const MOD_SHIFT: u32 = 1;
/// GLFW's control modifier (`GLFW_MOD_CONTROL`).
pub const MOD_CONTROL: u32 = 2;
/// GLFW's Alt modifier (`GLFW_MOD_ALT`).
pub const MOD_ALT: u32 = 4;
/// GLFW's Super/Command modifier (`GLFW_MOD_SUPER`), the edit shortcut on macOS
/// (`InputQuirks.REPLACE_CTRL_KEY_WITH_CMD_KEY`).
pub const MOD_SUPER: u32 = 8;

/// Vanilla's `EditBox.BACKWARDS`.
pub const BACKWARDS: i32 = -1;
/// Vanilla's `EditBox.FORWARDS`.
pub const FORWARDS: i32 = 1;
/// Vanilla's default text colour (`EditBox.DEFAULT_TEXT_COLOR`).
pub const DEFAULT_TEXT_COLOR: u32 = 0xFFE0_E0E0;
/// The colour text takes when the field is not editable (`textColorUneditable`).
pub const UNEDITABLE_TEXT_COLOR: u32 = 0xFF70_7070;
/// Vanilla's length for a new field (`EditBox`'s 32).
pub const DEFAULT_MAX_LENGTH: usize = 32;
/// The `§` marker Mekanism's colour-allowing field accepts on top of the allowed chat characters
/// (`ClearingEditBox.filterText`'s `c == 167`).
pub const SECTION_SIGN: char = '\u{a7}';
/// The cursor's height, `font.lineHeight + 1` (`TextCursorUtils.extractInsertCursor`).
pub const CURSOR_HEIGHT: i32 = LINE_HEIGHT + 1;
/// How long the cursor stays visible or hidden (`TextCursorUtils.CURSOR_BLINK_INTERVAL_MS`).
pub const CURSOR_BLINK_MS: u64 = 300;

/// The keys the editing model acts on, by vanilla's key name.
pub mod keys {
    /// Backspace (vanilla switches on the scancode `8`).
    pub const BACKSPACE: &str = "key.keyboard.backspace";
    /// Delete (vanilla switches on `127`).
    pub const DELETE: &str = "key.keyboard.delete";
    /// Home (vanilla switches on `0x4000004A`).
    pub const HOME: &str = "key.keyboard.home";
    /// End (vanilla switches on `0x4000004D`).
    pub const END: &str = "key.keyboard.end";
    /// Left arrow (vanilla switches on `0x4000004C`).
    pub const LEFT: &str = "key.keyboard.left";
    /// Right arrow (vanilla switches on `0x4000004F`).
    pub const RIGHT: &str = "key.keyboard.right";
    /// Select all (`InputWithModifiers.isSelectAll`: `Ctrl+A`).
    pub const SELECT_ALL: &str = "key.keyboard.a";
    /// Copy (`isCopy`: `Ctrl+C`).
    pub const COPY: &str = "key.keyboard.c";
    /// Paste (`isPaste`: `Ctrl+V`).
    pub const PASTE: &str = "key.keyboard.v";
    /// Cut (`isCut`: `Ctrl+X`).
    pub const CUT: &str = "key.keyboard.x";
    /// Return, which confirms and is also a selection key.
    pub const ENTER: &str = "key.keyboard.enter";
    /// Keypad Enter, the same.
    pub const KEYPAD_ENTER: &str = "key.keyboard.keypad.enter";
    /// Escape, which Mekanism's field lets through so the screen closes (`isEscape`).
    pub const ESCAPE: &str = "key.keyboard.escape";
    /// Tab, which Mekanism's field lets through so focus moves (`isCycleFocus`).
    pub const TAB: &str = "key.keyboard.tab";
}

/// Whether `modifiers` includes the edit shortcut: control, or command, which macOS substitutes
/// for it (`hasControlDown` and `hasControlDownWithQuirk`).
pub fn has_edit_shortcut(modifiers: u32) -> bool {
    modifiers & (MOD_CONTROL | MOD_SUPER) != 0
}

/// Whether `modifiers` includes Alt (`hasAltDown`).
pub fn has_alt(modifiers: u32) -> bool {
    modifiers & MOD_ALT != 0
}

/// Whether `modifiers` includes Shift (`hasShiftDown`).
pub fn has_shift(modifiers: u32) -> bool {
    modifiers & MOD_SHIFT != 0
}

/// The editing model of a text field (`EditBox`, without the widget).
#[derive(Clone, Debug)]
pub struct EditModel {
    value: String,
    max_length: usize,
    display_pos: usize,
    cursor_pos: usize,
    highlight_pos: usize,
    inner_width: i32,
    /// The advances the last frame measured (`Font.width`, one character at a time).
    widths: Vec<(char, f32)>,
    /// The colour of editable text (`textColor`).
    pub text_color: u32,
    /// The colour of text in a field that cannot be edited (`textColorUneditable`).
    pub uneditable_text_color: u32,
    editable: bool,
    /// Whether clicking elsewhere takes the focus away (`canLoseFocus`).
    pub can_lose_focus: bool,
    /// Whether `§` may be typed, which Mekanism's colour fields allow (`allowColors`).
    pub allow_colors: bool,
    /// Whether the text is drawn with a drop shadow (`textShadow`).
    pub text_shadow: bool,
    focused: bool,
}

impl Default for EditModel {
    fn default() -> Self {
        Self::new()
    }
}

impl EditModel {
    /// An empty field of vanilla's default length.
    pub fn new() -> Self {
        Self {
            value: String::new(),
            max_length: DEFAULT_MAX_LENGTH,
            display_pos: 0,
            cursor_pos: 0,
            highlight_pos: 0,
            inner_width: 0,
            widths: Vec::new(),
            text_color: DEFAULT_TEXT_COLOR,
            uneditable_text_color: UNEDITABLE_TEXT_COLOR,
            editable: true,
            can_lose_focus: true,
            allow_colors: false,
            text_shadow: true,
            focused: false,
        }
    }

    // ---- reading -------------------------------------------------------------------------

    /// The text (`getValue`).
    pub fn value(&self) -> &str {
        &self.value
    }

    /// The selected text (`getHighlighted`).
    pub fn highlighted(&self) -> &str {
        let (start, end) = self.selection();
        &self.value[start..end]
    }

    /// Where text is typed (`getCursorPosition`).
    pub const fn cursor_position(&self) -> usize {
        self.cursor_pos
    }

    /// The other end of the selection (`highlightPos`).
    pub const fn highlight_position(&self) -> usize {
        self.highlight_pos
    }

    /// The first character drawn (`displayPos`).
    pub const fn display_position(&self) -> usize {
        self.display_pos
    }

    /// The longest value a player can type (`getMaxLength`).
    pub const fn max_length(&self) -> usize {
        self.max_length
    }

    /// The width the visible text is cut to (`getInnerWidth`).
    pub const fn inner_width(&self) -> i32 {
        self.inner_width
    }

    /// Whether the field takes keys (`isEditable`).
    pub const fn editable(&self) -> bool {
        self.editable
    }

    /// Whether the field has focus (`isFocused`).
    pub const fn focused(&self) -> bool {
        self.focused
    }

    /// Whether the field consumes input: focused and editable (`canConsumeInput`, without the
    /// element's own visible/active).
    pub const fn can_consume_input(&self) -> bool {
        self.editable && self.focused
    }

    /// The selection's ends in order (`min(cursorPos, highlightPos)` and the maximum).
    fn selection(&self) -> (usize, usize) {
        (
            self.cursor_pos.min(self.highlight_pos),
            self.cursor_pos.max(self.highlight_pos),
        )
    }

    // ---- measuring -----------------------------------------------------------------------

    /// Records that `character` draws `width` pixels wide, which the field does once a frame.
    pub fn learn_width(&mut self, character: char, width: f32) {
        match self
            .widths
            .iter_mut()
            .find(|(known, _)| *known == character)
        {
            Some(entry) => entry.1 = width,
            None => self.widths.push((character, width)),
        }
    }

    /// The advance of `character` (`Font.width`), zero until it has been measured.
    pub fn char_width(&self, character: char) -> f32 {
        self.widths
            .iter()
            .find(|(known, _)| *known == character)
            .map_or(0.0, |(_, width)| *width)
    }

    /// The advance of `text` (`Font.width`).
    pub fn text_width(&self, text: &str) -> f32 {
        text.chars()
            .map(|character| self.char_width(character))
            .sum()
    }

    /// The longest start of `text` that fits `width` pixels, as a byte offset
    /// (`plainSubstrByWidth`).
    pub fn head_len(&self, text: &str, width: i32) -> usize {
        let mut total = 0.0;
        let mut end = 0;
        for (index, character) in text.char_indices() {
            total += self.char_width(character);
            if total > width as f32 {
                break;
            }
            end = index + character.len_utf8();
        }
        end
    }

    /// Where the longest end of `text` that fits `width` pixels starts (`plainTailByWidth`).
    pub fn tail_start(&self, text: &str, width: i32) -> usize {
        let mut total = 0.0;
        let mut start = text.len();
        for (index, character) in text.char_indices().rev() {
            total += self.char_width(character);
            if total > width as f32 {
                break;
            }
            start = index;
        }
        start
    }

    // ---- writing -------------------------------------------------------------------------

    /// Sets the width the visible text is cut to (`getInnerWidth`, which vanilla derives from the
    /// widget's width), and scrolls the display to the cursor.
    pub fn set_inner_width(&mut self, inner_width: i32) {
        self.inner_width = inner_width;
        self.scroll_to(self.cursor_pos);
    }

    /// Replaces the text, cutting it to the maximum length, and puts the cursor at the end
    /// (`setValue`).
    ///
    /// Returns the value Java hands its responder, which is the **untruncated** one (a quirk of
    /// `setValue`, which passes its parameter rather than the field).
    pub fn set_value(&mut self, value: &str) -> String {
        let units: Vec<u16> = value.encode_utf16().collect();
        self.value = if units.len() > self.max_length {
            String::from_utf16_lossy(&units[..self.max_length])
        } else {
            value.to_owned()
        };
        self.move_cursor_to_end(false);
        self.set_highlight_pos(self.cursor_pos);
        value.to_owned()
    }

    /// Sets the longest value a player can type, cutting the text if it is longer
    /// (`setMaxLength`).
    pub fn set_max_length(&mut self, length: usize) {
        self.max_length = length;
        let units: Vec<u16> = self.value.encode_utf16().collect();
        if units.len() > length {
            self.value = String::from_utf16_lossy(&units[..length]);
            self.cursor_pos = self.cursor_pos.min(self.value.len());
            self.highlight_pos = self.highlight_pos.min(self.value.len());
        }
    }

    /// Enables or disables typing (`setEditable`).
    pub fn set_editable(&mut self, editable: bool) {
        self.editable = editable;
    }

    /// Takes or gives focus (`setFocused`), which keeps the focus while it may not be lost.
    pub fn set_focused(&mut self, focused: bool) {
        if self.can_lose_focus || focused {
            self.focused = focused;
        }
    }

    /// Inserts `text` at the cursor over the selection (`insertText`), filtered to the allowed
    /// characters.
    ///
    /// Returns whether the value changed.
    pub fn insert_text(&mut self, text: &str) -> bool {
        let (start, end) = self.selection();
        // `maxLength - value.length() - (start - end)`: the selection frees its own length.
        let used = self.value.encode_utf16().count();
        let freed = utf16_len(&self.value[start..end]);
        let available = (self.max_length + freed).saturating_sub(used);
        if available == 0 {
            return false;
        }
        let filtered: Vec<u16> = self.filter_text(text).encode_utf16().collect();
        let mut keep = filtered.len();
        if available < keep {
            // Never split a surrogate pair: Java drops a whole code unit when the last kept one is
            // a high surrogate.
            keep = available;
            if is_high_surrogate_unit(filtered[keep - 1]) {
                keep -= 1;
            }
        }
        let inserted = String::from_utf16_lossy(&filtered[..keep]);
        if inserted.is_empty() && start == end {
            return false;
        }
        self.value.replace_range(start..end, &inserted);
        self.set_cursor_position(start + inserted.len());
        self.set_highlight_pos(self.cursor_pos);
        true
    }

    /// The characters this field accepts (`StringUtil.filterText`, or Mekanism's colour-allowing
    /// copy of it).
    pub fn filter_text(&self, text: &str) -> String {
        text.chars()
            .filter(|c| is_allowed_chat_character(*c) || (self.allow_colors && *c == SECTION_SIGN))
            .collect()
    }

    /// Deletes one character or one word in `direction` (`deleteText`).
    pub fn delete_text(&mut self, direction: i32, whole_word: bool) {
        if whole_word {
            self.delete_words(direction);
        } else {
            self.delete_chars(direction);
        }
    }

    /// Deletes to the next word boundary in `direction` (`deleteWords`).
    pub fn delete_words(&mut self, direction: i32) {
        if self.value.is_empty() {
            return;
        }
        if self.highlight_pos != self.cursor_pos {
            self.insert_text("");
            return;
        }
        let target = self.word_position(direction, self.cursor_pos);
        self.delete_chars_to_pos(target);
    }

    /// Deletes one character in `direction` (`deleteChars`).
    pub fn delete_chars(&mut self, direction: i32) {
        let target = self.cursor_pos_by(direction);
        self.delete_chars_to_pos(target);
    }

    /// Deletes from the cursor to `pos`, or the selection (`deleteCharsToPos`).
    pub fn delete_chars_to_pos(&mut self, pos: usize) {
        if self.value.is_empty() {
            return;
        }
        if self.highlight_pos != self.cursor_pos {
            self.insert_text("");
            return;
        }
        let start = pos.min(self.cursor_pos);
        let end = pos.max(self.cursor_pos);
        if start == end {
            return;
        }
        self.value.replace_range(start..end, "");
        self.set_cursor_position(start);
        self.set_highlight_pos(self.cursor_pos);
        self.move_cursor_to(start, false);
    }

    /// Moves the cursor by `direction` characters, extending the selection while `extend_selection`
    /// holds (`moveCursor`).
    pub fn move_cursor(&mut self, direction: i32, extend_selection: bool) {
        let target = self.cursor_pos_by(direction);
        self.move_cursor_to(target, extend_selection);
    }

    /// Moves the cursor to `pos` (`moveCursorTo`).
    pub fn move_cursor_to(&mut self, pos: usize, extend_selection: bool) {
        self.set_cursor_position(pos);
        if !extend_selection {
            self.set_highlight_pos(self.cursor_pos);
        }
        self.scroll_to(self.cursor_pos);
    }

    /// Moves the cursor to the start (`moveCursorToStart`).
    pub fn move_cursor_to_start(&mut self, extend_selection: bool) {
        self.move_cursor_to(0, extend_selection);
    }

    /// Moves the cursor to the end (`moveCursorToEnd`).
    pub fn move_cursor_to_end(&mut self, extend_selection: bool) {
        let end = self.value.len();
        self.move_cursor_to(end, extend_selection);
    }

    /// Clamps the cursor to the value (`setCursorPosition`) and scrolls the display to it.
    pub fn set_cursor_position(&mut self, pos: usize) {
        self.cursor_pos = clamp_to_char_boundary(&self.value, pos);
        self.scroll_to(self.cursor_pos);
    }

    /// Clamps the other end of the selection (`setHighlightPos`) and scrolls to it.
    pub fn set_highlight_pos(&mut self, pos: usize) {
        self.highlight_pos = clamp_to_char_boundary(&self.value, pos);
        self.scroll_to(self.highlight_pos);
    }

    /// Selects `start..end` (`selectWord`).
    pub fn select_range(&mut self, start: usize, end: usize) {
        self.move_cursor_to(start, false);
        self.set_highlight_pos(end);
    }

    /// Selects the whole value (`isSelectAll`'s branch of `keyPressed`).
    pub fn select_all(&mut self) {
        self.move_cursor_to_end(false);
        self.set_highlight_pos(0);
    }

    // ---- geometry of the text ------------------------------------------------------------

    /// The cursor's position `direction` characters away (`getCursorPos`,
    /// `Util.offsetByCodepoints`).
    pub fn cursor_pos_by(&self, direction: i32) -> usize {
        let index = self.value[..self.cursor_pos].chars().count() as i32;
        let total = self.value.chars().count() as i32;
        let target = (index + direction).clamp(0, total) as usize;
        self.value
            .char_indices()
            .nth(target)
            .map_or(self.value.len(), |(offset, _)| offset)
    }

    /// The cursor's position `direction` words away from `from` (`getWordPosition(dir, from,
    /// stripSpaces = true)`): a word is a run between spaces, and forward skips the spaces it
    /// lands on.
    pub fn word_position(&self, direction: i32, from: usize) -> usize {
        let mut result = clamp_to_char_boundary(&self.value, from);
        let reverse = direction < 0;
        for _ in 0..direction.unsigned_abs() {
            if reverse {
                while result > 0 && self.value[..result].ends_with(' ') {
                    result = previous_char_boundary(&self.value, result);
                }
                while result > 0 && !self.value[..result].ends_with(' ') {
                    result = previous_char_boundary(&self.value, result);
                }
            } else {
                match self.value[result..].find(' ') {
                    None => result = self.value.len(),
                    Some(offset) => {
                        result += offset;
                        while self.value[result..].starts_with(' ') {
                            result += 1;
                        }
                    }
                }
            }
        }
        result
    }

    /// Scrolls `display_pos` so the cursor at `pos` is inside the field (`scrollTo`).
    pub fn scroll_to(&mut self, pos: usize) {
        self.display_pos = self.display_pos.min(self.value.len());
        let from_display = &self.value[self.display_pos..];
        let shown = self.head_len(from_display, self.inner_width);
        let last_pos = self.display_pos + shown;
        if pos == self.display_pos {
            // `displayPos -= plainSubstrByWidth(value, innerWidth, true).length()`.
            let tail = self.tail_start(&self.value, self.inner_width);
            let tail_len = self.value.len() - tail;
            self.display_pos = self.display_pos.saturating_sub(tail_len);
        }
        if pos > last_pos {
            self.display_pos += pos - last_pos;
        } else if pos <= self.display_pos {
            // `displayPos -= displayPos - pos` (`EditBox.scrollTo`), which is `displayPos = pos`.
            self.display_pos = pos;
        }
        self.display_pos = clamp_to_char_boundary(&self.value, self.display_pos);
    }

    /// Where a click `mouse_x` pixels from the text's left edge puts the cursor
    /// (`findClickedPositionInText`).
    pub fn clicked_position(&self, mouse_x: i32) -> usize {
        let offset = mouse_x.min(self.inner_width).max(0);
        let shown = &self.value[self.display_pos..];
        self.display_pos + self.head_len(shown, offset)
    }

    /// The word a click selects (`selectWord`): the start and end of the word under the pointer.
    pub fn clicked_word(&self, mouse_x: i32) -> (usize, usize) {
        let position = self.clicked_position(mouse_x);
        (
            self.word_position(-1, position),
            self.word_position(1, position),
        )
    }
}

/// Vanilla's `StringUtil.isAllowedChatCharacter`: everything but `§`, the C0 controls and DEL.
pub fn is_allowed_chat_character(c: char) -> bool {
    c != SECTION_SIGN && c >= ' ' && c != '\u{7f}'
}

/// The number of UTF-16 code units in `text` (`String.length()`).
pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// Whether a UTF-16 unit is a high surrogate (`Character.isHighSurrogate`).
fn is_high_surrogate_unit(unit: u16) -> bool {
    (0xD800..=0xDBFF).contains(&unit)
}

/// `pos` moved back to the previous character's boundary.
fn previous_char_boundary(value: &str, pos: usize) -> usize {
    let mut index = pos;
    while index > 0 {
        index -= 1;
        if value.is_char_boundary(index) {
            return index;
        }
    }
    0
}

/// `pos` clamped into `value`, moved back to a character boundary.
fn clamp_to_char_boundary(value: &str, pos: usize) -> usize {
    let mut pos = pos.min(value.len());
    while pos > 0 && !value.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A model whose characters are five pixels wide, as a monospaced font measures them.
    fn sample(value: &str, inner_width: i32) -> EditModel {
        let mut model = EditModel::new();
        model.set_max_length(64);
        for c in 'a'..='z' {
            model.learn_width(c, 5.0);
        }
        model.learn_width(' ', 3.0);
        model.learn_width('.', 2.0);
        model.set_inner_width(inner_width);
        model.set_value(value);
        model
    }

    #[test]
    fn the_allowed_characters_are_vanillas() {
        // `StringUtil.isAllowedChatCharacter`: `§`, the C0 controls and DEL are refused.
        assert!(is_allowed_chat_character('a'));
        assert!(is_allowed_chat_character(' '));
        assert!(!is_allowed_chat_character(SECTION_SIGN));
        assert!(!is_allowed_chat_character('\u{1f}'));
        assert!(!is_allowed_chat_character('\u{7f}'));
        let mut model = EditModel::new();
        assert_eq!(model.filter_text("a§b\nc"), "abc");
        model.allow_colors = true;
        assert_eq!(model.filter_text("§4red"), "§4red");
    }

    #[test]
    fn words_are_split_at_spaces() {
        // `getWordPosition(1)`: forward stops at the space and skips the spaces it lands on.
        let model = sample("hello world  next", 100);
        assert_eq!(model.word_position(1, 0), 6);
        assert_eq!(model.word_position(1, 6), 13);
        assert_eq!(model.word_position(-1, 13), 6);
        assert_eq!(model.word_position(-1, 6), 0);
        assert_eq!(
            model.word_position(1, 13),
            17,
            "the value ends after `next`"
        );
        // `deleteWords` from the start removes "hello ".
        let mut model = sample("hello world", 100);
        model.move_cursor_to_start(false);
        model.delete_words(FORWARDS);
        assert_eq!(model.value(), "world");
        // Backwards from the end removes "world".
        model.move_cursor_to_end(false);
        model.delete_words(BACKWARDS);
        assert_eq!(model.value(), "");
    }

    #[test]
    fn inserting_counts_characters_and_frees_the_selection() {
        let mut model = EditModel::new();
        model.set_max_length(5);
        model.insert_text("abcdefgh");
        assert_eq!(model.value(), "abcde", "cut to the maximum length");
        assert_eq!(model.cursor_position(), 5);
        // A selection frees its own length: select all, then type two characters.
        model.select_all();
        model.insert_text("xy");
        assert_eq!(model.value(), "xy");
        assert_eq!(model.cursor_position(), 2);
        assert_eq!(model.highlight_position(), 2);
        // The field's own filter drops a newline and a `§`.
        model.insert_text("§\nz");
        assert_eq!(model.value(), "xyz");
    }

    #[test]
    fn a_value_keeps_the_cursor_at_the_end_and_scrolls_to_it() {
        // A 20-pixel field fits four 5-pixel characters, so the cursor scrolls the display
        // position forward until it is inside the field.
        let mut model = sample("", 20);
        model.set_value("abcdefghij");
        assert_eq!(model.cursor_position(), 10);
        assert!(model.display_position() > 0, "the view scrolled");
        assert!(
            model.value().len() - model.display_position() <= 4,
            "the cursor is inside the four characters the field shows"
        );
        // `setValue` reports the untruncated value, as Java passes its parameter to the responder.
        model.set_max_length(3);
        assert_eq!(model.set_value("abcdef"), "abcdef");
        assert_eq!(model.value(), "abc");
        assert_eq!(model.cursor_position(), 3);
    }

    #[test]
    fn a_click_lands_on_the_character_under_the_pointer() {
        // `findClickedPositionInText`: the pointer's offset from the text's left edge, cut to the
        // field's width, maps to the characters that fit.
        let model = sample("abcdef", 100);
        assert_eq!(model.clicked_position(0), 0);
        assert_eq!(model.clicked_position(4), 0);
        assert_eq!(model.clicked_position(5), 1);
        assert_eq!(model.clicked_position(12), 2);
        assert_eq!(model.clicked_position(-3), 0);
        let (start, end) = model.clicked_word(12);
        assert_eq!((start, end), (0, 6), "one word, so the whole value");
    }

    #[test]
    fn the_edit_shortcut_is_control_or_command() {
        assert!(has_edit_shortcut(MOD_CONTROL));
        assert!(has_edit_shortcut(MOD_SUPER));
        assert!(!has_edit_shortcut(MOD_SHIFT | MOD_ALT));
        assert!(has_shift(MOD_SHIFT));
        assert!(has_alt(MOD_ALT));
        assert_eq!(utf16_len("ab"), 2);
        assert_eq!(utf16_len("a😀"), 3);
        assert_eq!(CURSOR_HEIGHT, 10);
        assert_eq!(CURSOR_BLINK_MS, 300);
    }
}
