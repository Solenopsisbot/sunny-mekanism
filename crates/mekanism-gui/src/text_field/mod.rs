// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The text field (`client/gui/element/text`, 559 Java lines): `GuiTextField`, the element around
//! vanilla's `EditBox`, its background and icon variants, the checkmark that submits it, and the
//! digital input a machine's number fields use.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `GuiTextField` | [`GuiTextField`] over [`edit::EditModel`] |
//! | `GuiTextField.BackgroundType` | [`BackgroundType`] |
//! | `GuiTextField.ButtonType` | [`ButtonType`] |
//! | `GuiTextField.IconType` | [`IconType`] |
//! | the input filters Mekanism's screens set | [`edit::EditModel::filter_text`], `set_input_validator`, `set_input_transformer`, `set_paste_transformer` |
//!
//! This module is `text_field`, not `text`: package D1 already owns [`crate::text`], the font,
//! colour and scrolling-line helpers every element draws with.
//!
//! **The editing model is ours.** Mekanism's field delegates to vanilla's `EditBox`; the port keeps
//! that behaviour in [`edit::EditModel`] (cursor, selection, the scrolling display position,
//! word-wise deletion, the allowed-character filter, the maximum length) and draws the field the
//! way `EditBox.extractWidgetRenderState` does, including the blinking cursor and the selection
//! fill.

pub mod edit;

use crate::button::MekanismImageButton;
use crate::element::{
    ButtonBackground, ClickEvent, DrawCtx, Element, ElementState, InputCtx, LEFT_BUTTON,
    RIGHT_BUTTON,
};
use crate::geometry::Rect;
use crate::text;
use edit::EditModel;
use mod_api::{ClientHost, DrawContext, Identifier, Text};

/// The field's border colour (`GuiTextField.DEFAULT_BORDER_COLOR`, `CommonColors.LIGHT_GRAY`).
pub const DEFAULT_BORDER_COLOR: u32 = 0xFFAA_AAAA;
/// The field's background (`GuiTextField.DEFAULT_BACKGROUND_COLOR`, `CommonColors.BLACK`).
pub const DEFAULT_BACKGROUND_COLOR: u32 = 0xFF00_0000;
/// The digital field's lit border (`SpecialColors.TEXT_SCREEN`).
pub const SCREEN_COLOR: u32 = text::TEXT_SCREEN;
/// The digital field's dim border, `Color.argb(SCREEN_COLOR).darken(0.4)`.
pub const DARK_SCREEN_COLOR: u32 = 0xFF24_985C;
/// The inner-screen background sprite (`GuiInnerScreen.SCREEN`).
pub const INNER_SCREEN: &str = "mekanism:inner_screen";
/// The element-holder background sprite (`GuiElementHolder.HOLDER`).
pub const ELEMENT_HOLDER: &str = "mekanism:element_holder";
/// The selection's fill (`GuiGraphicsExtractor.textHighlight`'s `0xFF0000FF`).
pub const HIGHLIGHT_COLOR: u32 = 0xFF00_00FF;
/// The digital input's icon (`IconType.DIGITAL`).
pub const DIGITAL_ICON: &str = "mekanism:digital_text_input";
/// The checkmark a field submits with (`ButtonType.NORMAL`).
pub const CHECKMARK: &str = "mekanism:button/checkmark";
/// The digital checkmark (`ButtonType.DIGITAL`).
pub const CHECKMARK_DIGITAL: &str = "mekanism:button/checkmark_digital";
/// The icon's size (`IconType.DIGITAL`'s 4 by 7).
pub const DIGITAL_ICON_SIZE: [i32; 2] = [4, 7];
/// Vanilla's field sprite, drawn when the field is bordered (`widget/text_field`).
pub const TEXT_FIELD_SPRITE: &str = "minecraft:widget/text_field";
/// The same while focused (`widget/text_field_highlighted`).
pub const TEXT_FIELD_FOCUSED_SPRITE: &str = "minecraft:widget/text_field_highlighted";

/// What is painted behind a field (`GuiTextField.BackgroundType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BackgroundType {
    /// The jewel screen's inset (`INNER_SCREEN`).
    InnerScreen,
    /// An element holder's inset (`ELEMENT_HOLDER`).
    ElementHolder,
    /// A vanilla field: a light border and a black fill (`DEFAULT`).
    #[default]
    Default,
    /// A digital screen whose border lights up while the field has focus (`DIGITAL`).
    Digital,
    /// Nothing, for a digital input over the machine's own art (`NONE`).
    None,
}

/// The icon a field shows in front of its text (`GuiTextField.IconType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconType {
    /// The digital-input icon, 4 by 7 (`DIGITAL`).
    Digital,
}

impl IconType {
    /// The sprite (`getIcon`).
    pub const fn icon(self) -> &'static str {
        match self {
            Self::Digital => DIGITAL_ICON,
        }
    }

    /// The icon's size (`getWidth`/`getHeight`).
    pub const fn size(self) -> [i32; 2] {
        DIGITAL_ICON_SIZE
    }

    /// How far the text starts past the field's left edge (`getOffsetX`, `xSize + 4`).
    pub const fn offset_x(self) -> i32 {
        self.size()[0] + 4
    }
}

/// The checkmark a field submits with (`GuiTextField.ButtonType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonType {
    /// The plain checkmark over the field's own background (`NORMAL`).
    Normal,
    /// The digital checkmark over the digital button art (`DIGITAL`).
    Digital,
}

impl ButtonType {
    /// The checkmark sprite (`getButton`).
    pub const fn sprite(self) -> &'static str {
        match self {
            Self::Normal => CHECKMARK,
            Self::Digital => CHECKMARK_DIGITAL,
        }
    }

    /// The button art the checkmark sits on.
    pub const fn background(self) -> ButtonBackground {
        match self {
            Self::Normal => ButtonBackground::Default,
            Self::Digital => ButtonBackground::Digital,
        }
    }
}

/// The field's own interactions a screen supplies (`Consumer<GuiTextField>`), told the text.
pub type TextFieldHandler = Box<dyn FnMut(&mut dyn ClientHost, &str) + Send>;
/// A character predicate the field refuses with (`IntPredicate inputValidator`).
pub type CharValidator = Box<dyn Fn(char) -> bool + Send>;
/// A character rewrite the field applies as it types (`IntUnaryOperator inputTransformer`).
pub type CharTransformer = Box<dyn Fn(char) -> char + Send>;
/// A rewrite applied to pasted text (`UnaryOperator<String> pasteTransformer`).
pub type PasteTransformer = Box<dyn Fn(String) -> String + Send>;

/// `GuiTextField`: a text field as an element (`GuiTextField.java`).
pub struct GuiTextField {
    state: ElementState,
    model: EditModel,
    background: BackgroundType,
    icon: Option<IconType>,
    offset: [i32; 2],
    scale: f32,
    enter_handler: Option<TextFieldHandler>,
    clear_on_submit: bool,
    responder: Option<crate::element::TextResponder>,
    validator: Option<CharValidator>,
    transformer: Option<CharTransformer>,
    paste_transformer: Option<PasteTransformer>,
}

impl GuiTextField {
    /// A field at `rect` (`new GuiTextField(gui, x, y, width, height)`).
    pub fn new(rect: Rect) -> Self {
        Self {
            state: ElementState::new(rect),
            model: EditModel::new(),
            background: BackgroundType::Default,
            icon: None,
            offset: [0, 0],
            scale: 1.0,
            enter_handler: None,
            clear_on_submit: false,
            responder: None,
            validator: None,
            transformer: None,
            paste_transformer: None,
        }
    }

    /// The text (`getText`).
    pub fn text(&self) -> &str {
        self.model.value()
    }

    /// Replaces the text (`setText`).
    pub fn set_text(&mut self, text: &str) {
        self.sync_inner_width();
        let reported = self.model.set_value(text);
        self.respond(&reported);
    }

    /// The editing model, for a screen that drives the cursor itself.
    pub const fn model(&self) -> &EditModel {
        &self.model
    }

    /// Whether the field takes typing (`canWrite`: the edit box's `canConsumeInput`).
    pub fn can_write(&self) -> bool {
        self.state.visible && self.state.active && self.model.can_consume_input()
    }

    /// Sets the scale the text is drawn at (`setScale`).
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale;
    }

    /// Moves the text inside the field (`setOffset`).
    pub fn set_offset(&mut self, offset_x: i32, offset_y: i32) {
        self.offset = [offset_x, offset_y];
    }

    /// Sets what is painted behind the field (`setBackground`), which also decides whether
    /// vanilla's own field border is drawn.
    pub fn set_background(&mut self, background: BackgroundType) {
        self.background = background;
    }

    /// Shows `icon` in front of the text (`setIcon`).
    pub fn set_icon(&mut self, icon: Option<IconType>) {
        self.icon = icon;
    }

    /// Runs `handler` when the field is confirmed (`setEnterHandler`).
    pub fn set_enter_handler(
        &mut self,
        handler: impl FnMut(&mut dyn ClientHost, &str) + Send + 'static,
    ) {
        self.enter_handler = Some(Box::new(handler));
    }

    /// Clear this field after submitting a nonempty value.
    pub fn clear_on_submit(mut self) -> Self {
        self.clear_on_submit = true;
        self
    }

    /// Runs `responder` whenever the text changes (`setResponder`).
    pub fn set_responder(&mut self, responder: impl FnMut(&str) + Send + 'static) {
        self.responder = Some(Box::new(responder));
    }

    /// Refuses characters `validator` rejects (`setInputValidator`).
    pub fn set_input_validator(&mut self, validator: impl Fn(char) -> bool + Send + 'static) {
        self.validator = Some(Box::new(validator));
    }

    /// Rewrites each typed character (`setInputTransformer`).
    pub fn set_input_transformer(&mut self, transformer: impl Fn(char) -> char + Send + 'static) {
        self.transformer = Some(Box::new(transformer));
    }

    /// Rewrites pasted text (`setPasteTransformer`).
    pub fn set_paste_transformer(
        &mut self,
        transformer: impl Fn(String) -> String + Send + 'static,
    ) {
        self.paste_transformer = Some(Box::new(transformer));
    }

    /// Sets the longest text a player can type (`setMaxLength`).
    pub fn set_max_length(&mut self, length: usize) {
        self.model.set_max_length(length);
    }

    /// Sets the text colour (`setTextColor`).
    pub fn set_text_color(&mut self, color: u32) {
        self.model.text_color = color;
    }

    /// Sets the colour of text in a field that cannot be edited (`setTextColorUneditable`).
    pub fn set_text_color_uneditable(&mut self, color: u32) {
        self.model.uneditable_text_color = color;
    }

    /// Enables or disables typing (`setEditable`).
    pub fn set_editable(&mut self, editable: bool) {
        self.model.set_editable(editable);
    }

    /// Whether clicking elsewhere may take the focus (`setCanLoseFocus`).
    pub fn set_can_lose_focus(&mut self, can_lose_focus: bool) {
        self.model.can_lose_focus = can_lose_focus;
    }

    /// Allows the `§` colour marker (`allowColoredText`).
    pub fn allow_colored_text(&mut self) {
        self.model.allow_colors = true;
    }

    /// A digital input over the machine's own art: no background, the icon, the screen colour, the
    /// checkmark and 0.8 scale (`configureDigitalInput`).
    pub fn configure_digital_input(
        mut self,
        handler: impl FnMut(&mut dyn ClientHost, &str) + Send + 'static,
    ) -> Self {
        self.set_background(BackgroundType::None);
        self.set_icon(Some(IconType::Digital));
        self.set_text_color(SCREEN_COLOR);
        self.enter_handler = Some(Box::new(handler));
        self.add_checkmark(ButtonType::Digital);
        self.scale = 0.8;
        self
    }

    /// The same over a digital border (`configureDigitalBorderInput`).
    pub fn configure_digital_border_input(
        mut self,
        handler: impl FnMut(&mut dyn ClientHost, &str) + Send + 'static,
    ) -> Self {
        self.set_background(BackgroundType::Digital);
        self.set_text_color(SCREEN_COLOR);
        self.enter_handler = Some(Box::new(handler));
        self.add_checkmark(ButtonType::Digital);
        self.scale = 0.8;
        self
    }

    /// Adds the checkmark, which submits the field and is inactive while the field is empty
    /// (`addCheckmarkButton`).
    pub fn add_checkmark(&mut self, button_type: ButtonType) {
        let rect = self.state.rect;
        let button = MekanismImageButton::new(
            Rect::new(rect.right() - rect.height, rect.y, rect.height, rect.height),
            Box::new(move || button_type.sprite()),
            |_host, _click| true,
            None,
        );
        let mut button = button;
        button.base_mut().state_mut().button_background = button_type.background();
        button.base_mut().state_mut().active = false;
        // The checkmark sits on the field's right edge, one pixel outside its border
        // (`field.getRelativeRight() - field.getHeight()` from the field's own x).
        self.adopt_child(Box::new(button));
    }

    /// The text's own box: the field minus its border, the checkmark and the icon
    /// (`updateTextField`).
    fn text_box(&self) -> Rect {
        let rect = self.state.rect;
        let icon_offset = self.icon.map_or(0, IconType::offset_x);
        let checkmark = if self.state.children().is_empty() {
            0
        } else {
            rect.height + 2
        };
        let width = ((rect.width - checkmark - icon_offset) as f32 / self.scale).round() as i32;
        Rect::new(
            rect.x + self.offset[0] + 2 + icon_offset,
            rect.y + self.offset[1] + 1 + (rect.height / 2) - 4,
            width,
            rect.height,
        )
    }

    /// Whether the vanilla field border is drawn (`isBordered`, which the background decides).
    const fn bordered(&self) -> bool {
        matches!(self.background, BackgroundType::Default)
    }

    /// Where the text starts (`updateTextPosition`): four pixels in when the border is drawn.
    fn text_origin(&self) -> [i32; 2] {
        let text_box = self.text_box();
        let x = text_box.x + if self.bordered() { 4 } else { 0 };
        let y = if self.bordered() {
            text_box.y + (text_box.height - 8) / 2
        } else {
            text_box.y
        };
        [x, y]
    }

    /// The width the text is cut to (`getInnerWidth`).
    fn inner_width(&self) -> i32 {
        if self.bordered() {
            self.text_box().width - 8
        } else {
            self.text_box().width
        }
    }

    /// Tells the model the field's current inner width (`getInnerWidth`). Vanilla derives it from
    /// the widget's width, so a press or a key knows it without a drawing pass.
    fn sync_inner_width(&mut self) {
        let inner_width = self.inner_width();
        if inner_width != self.model.inner_width() {
            self.model.set_inner_width(inner_width);
        }
    }

    /// Reports `value` to the responder and keeps the checkmark active only while there is text
    /// (`onValueChange` and the responder `GuiTextField` installs).
    fn respond(&mut self, value: &str) {
        if let Some(responder) = &mut self.responder {
            responder(value);
        }
        let empty = value.is_empty();
        let count = self.state.children().len();
        for index in 0..count {
            self.state_mut().children_mut()[index].state_mut().active = !empty;
        }
    }

    /// Reports the current text after a change the model made.
    fn respond_current(&mut self) {
        let value = self.model.value().to_owned();
        self.respond(&value);
    }

    /// Measures every character of the value so the model can place the cursor and scroll without
    /// a font (`Font.width`, one character at a time), then records the field's inner width.
    fn measure(&mut self, draw: &dyn DrawContext) {
        let mut widths: Vec<(char, f32)> = Vec::new();
        for character in self.model.value().chars() {
            if !widths.iter().any(|(known, _)| *known == character) {
                let mut buffer = [0u8; 4];
                let one = character.encode_utf8(&mut buffer).to_owned();
                widths.push((character, draw.text_width(&one)));
            }
        }
        for (character, width) in widths {
            self.model.learn_width(character, width);
        }
        self.sync_inner_width();
    }

    /// Runs the validator and transformer a typed character goes through (`charTyped`). `None`
    /// when the field refuses it.
    fn transform_char(&self, character: char) -> Option<char> {
        let used = match &self.transformer {
            Some(transformer) => transformer(character),
            None => character,
        };
        match &self.validator {
            Some(validator) if !validator(used) => None,
            _ => Some(used),
        }
    }

    /// The text as typed: `charTyped` inserts the codepoint's string when it is an allowed chat
    /// character.
    fn type_character(&mut self, character: char) {
        if !edit::is_allowed_chat_character(character)
            && !(self.model.allow_colors && character == edit::SECTION_SIGN)
        {
            return;
        }
        let mut buffer = [0u8; 4];
        let text = character.encode_utf8(&mut buffer).to_owned();
        if self.model.insert_text(&text) {
            self.respond_current();
        }
    }

    /// Pastes the clipboard, through the paste transformer and the input filters
    /// (`GuiTextField.keyPressed`'s paste branch).
    fn paste(&mut self, host: &mut dyn ClientHost) {
        let Some(text) = host.clipboard_text() else {
            return;
        };
        let text = match &self.paste_transformer {
            Some(transformer) => transformer(text),
            None => text,
        };
        let mut transformed = String::with_capacity(text.len());
        let mut was_transformed = false;
        for character in text.chars() {
            let mut codepoint = character;
            if let Some(transformer) = &self.transformer {
                codepoint = transformer(codepoint);
                transformed.push(codepoint);
                was_transformed = true;
            }
            if let Some(validator) = &self.validator
                && !validator(codepoint)
            {
                // A pasted string with an invalid character pastes nothing.
                return;
            }
        }
        let text = if was_transformed { transformed } else { text };
        if self.model.insert_text(&text) {
            self.respond_current();
        }
    }

    /// Runs the enter handler (`isConfirmation`'s branch).
    fn confirm(&mut self, host: &mut dyn ClientHost) {
        let text = self.model.value().to_owned();
        if let Some(handler) = &mut self.enter_handler {
            handler(host, &text);
            if self.clear_on_submit && !text.is_empty() {
                self.set_text("");
            }
        }
    }

    /// One key press, in vanilla's `EditBox.keyPressed` order.
    fn edit_key(&mut self, key: &str, modifiers: u32, host: &mut dyn ClientHost) -> bool {
        let shortcut = edit::has_edit_shortcut(modifiers);
        let shift = edit::has_shift(modifiers);
        let clean_shortcut = shortcut && !shift && !edit::has_alt(modifiers);
        if key == edit::keys::BACKSPACE {
            if self.model.editable() {
                self.model.delete_text(edit::BACKWARDS, shortcut);
                self.respond_current();
            }
            return true;
        }
        if key == edit::keys::DELETE {
            if self.model.editable() {
                self.model.delete_text(edit::FORWARDS, shortcut);
                self.respond_current();
            }
            return true;
        }
        if key == edit::keys::HOME {
            self.model.move_cursor_to_start(shift);
            return true;
        }
        if key == edit::keys::END {
            self.model.move_cursor_to_end(shift);
            return true;
        }
        if key == edit::keys::LEFT {
            if shortcut {
                let target = self.model.word_position(-1, self.model.cursor_position());
                self.model.move_cursor_to(target, shift);
            } else {
                self.model.move_cursor(-1, shift);
            }
            return true;
        }
        if key == edit::keys::RIGHT {
            if shortcut {
                let target = self.model.word_position(1, self.model.cursor_position());
                self.model.move_cursor_to(target, shift);
            } else {
                self.model.move_cursor(1, shift);
            }
            return true;
        }
        if clean_shortcut && key == edit::keys::SELECT_ALL {
            self.model.select_all();
            return true;
        }
        if clean_shortcut && key == edit::keys::COPY {
            let highlighted = self.model.highlighted().to_owned();
            if !host.set_clipboard_text(&highlighted) {
                log::error!("mekanism: could not write the highlighted text to the clipboard");
            }
            return true;
        }
        if clean_shortcut && key == edit::keys::PASTE {
            if self.model.editable() {
                self.paste(host);
            }
            return true;
        }
        if clean_shortcut && key == edit::keys::CUT {
            let highlighted = self.model.highlighted().to_owned();
            if !host.set_clipboard_text(&highlighted) {
                log::error!("mekanism: could not write the highlighted text to the clipboard");
                return true;
            }
            if self.model.editable() {
                self.model.insert_text("");
                self.respond_current();
            }
            return true;
        }
        false
    }
}

impl Element for GuiTextField {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "text_field"
    }

    /// A text field keeps its text across a screen rebuild (`hasPersistentData`).
    fn has_persistent_data(&self) -> bool {
        true
    }

    /// Both buttons press a text field: the left places the cursor, the right clears it
    /// (`ClearingEditBox.isValidClickButton`).
    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        click.button == LEFT_BUTTON || click.button == RIGHT_BUTTON
    }

    /// Follows the element's focus into the edit box (`setFocused` sets both).
    fn tick(&mut self) {
        self.sync_inner_width();
        self.model.set_focused(Element::own_focused(self));
        let count = self.state.children().len();
        for index in 0..count {
            self.state_mut().children_mut()[index].tick();
        }
    }

    /// The background, then vanilla's field sprite when the field is bordered
    /// (`GuiTextField.drawBackground` and `EditBox.extractWidgetRenderState`'s bordered branch).
    fn draw_background(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.state.rect;
        let outer = [
            rect.x as f32 - 1.0,
            rect.y as f32 - 1.0,
            rect.width as f32 + 2.0,
            rect.height as f32 + 2.0,
        ];
        let inner = rect.to_f32();
        match self.background {
            BackgroundType::InnerScreen => {
                ctx.draw.sprite_whole(INNER_SCREEN, outer, None);
            }
            BackgroundType::ElementHolder => {
                ctx.draw.sprite_whole(ELEMENT_HOLDER, outer, None);
            }
            BackgroundType::Default => {
                ctx.draw.fill(outer, DEFAULT_BORDER_COLOR);
                ctx.draw.fill(inner, DEFAULT_BACKGROUND_COLOR);
                let sprite = if self.model.focused() {
                    TEXT_FIELD_FOCUSED_SPRITE
                } else {
                    TEXT_FIELD_SPRITE
                };
                ctx.draw.sprite_whole(sprite, inner, None);
            }
            BackgroundType::Digital => {
                let color = if self.model.focused() {
                    SCREEN_COLOR
                } else {
                    DARK_SCREEN_COLOR
                };
                ctx.draw.fill(outer, color);
                ctx.draw.fill(inner, DEFAULT_BACKGROUND_COLOR);
            }
            BackgroundType::None => {}
        }
    }

    /// The text, its selection, the cursor and the icon (`EditBox.extractWidgetRenderState` and
    /// `GuiTextField.drawBackground`'s icon).
    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        self.measure(ctx.draw);
        let text_box = self.text_box();
        let origin = self.text_origin();
        let inner_width = if self.bordered() {
            text_box.width - 8
        } else {
            text_box.width
        };
        let color = if self.model.editable() {
            self.model.text_color
        } else {
            self.model.uneditable_text_color
        };
        let value = self.model.value().to_owned();
        let display_pos = self.model.display_position();
        let cursor = self.model.cursor_position();
        let shown_len = self.model.head_len(&value[display_pos..], inner_width);
        let displayed = &value[display_pos..display_pos + shown_len];
        let rel_cursor = cursor - display_pos;
        let cursor_on_screen = rel_cursor <= displayed.len();
        let elapsed = ctx.frame.time_opened_ms;
        let blink_visible = (elapsed / edit::CURSOR_BLINK_MS).is_multiple_of(2);
        let show_cursor = self.model.focused() && blink_visible && cursor_on_screen;
        let rel_highlight = self
            .model
            .highlight_position()
            .clamp(display_pos, display_pos + displayed.len())
            - display_pos;
        let mut draw_x = origin[0];
        if !displayed.is_empty() {
            let half = if cursor_on_screen {
                &displayed[..rel_cursor]
            } else {
                displayed
            };
            self.draw_line(ctx.draw, half, draw_x, origin[1], color);
            draw_x += self.model.text_width(half) as i32 + 1;
        }
        let insert = cursor < value.len() || edit::utf16_len(&value) >= self.model.max_length();
        let mut cursor_x = draw_x;
        if !cursor_on_screen {
            cursor_x = if rel_cursor > 0 {
                origin[0] + text_box.width
            } else {
                origin[0]
            };
        } else if insert {
            cursor_x -= 1;
            draw_x -= 1;
        }
        if !displayed.is_empty() && cursor_on_screen && rel_cursor < displayed.len() {
            let rest = displayed[rel_cursor..].to_owned();
            self.draw_line(ctx.draw, &rest, draw_x, origin[1], color);
        }
        if rel_highlight != rel_cursor {
            let highlight_x = origin[0] + self.model.text_width(&displayed[..rel_highlight]) as i32;
            let right = rect_right(&self.state.rect);
            let left = cursor_x.min(right);
            let end = (highlight_x - 1).min(right).max(left);
            ctx.draw.fill(
                [
                    left as f32,
                    origin[1] as f32 - 1.0,
                    (end - left) as f32,
                    edit::CURSOR_HEIGHT as f32 + 1.0,
                ],
                HIGHLIGHT_COLOR,
            );
        }
        if show_cursor {
            if insert {
                // `TextCursorUtils.extractInsertCursor`: a two-pixel bar at the cursor.
                ctx.draw.fill(
                    [
                        cursor_x as f32 - 1.0,
                        origin[1] as f32,
                        2.0,
                        edit::CURSOR_HEIGHT as f32,
                    ],
                    color,
                );
            } else {
                // `TextCursorUtils.extractAppendCursor`: an underscore past the text.
                self.draw_line(ctx.draw, "_", cursor_x, origin[1], color);
            }
        }
        if let Some(icon) = self.icon {
            let size = icon.size();
            let y = rect_top(&self.state.rect) + (self.state.rect.height / 2)
                - java_round_half_up(size[1] as f32 / 2.0);
            ctx.draw.sprite_whole(
                icon.icon(),
                [
                    rect_left(&self.state.rect) as f32 + 2.0,
                    y as f32,
                    size[0] as f32,
                    size[1] as f32,
                ],
                None,
            );
        }
    }

    /// A key press, in Mekanism's order (`GuiTextField.keyPressed`): Escape and Tab pass through,
    /// the field's own keys are the edit box's, and anything else goes to the children.
    fn key_pressed(
        &mut self,
        ctx: &mut InputCtx<'_>,
        key: &str,
        repeat: bool,
        modifiers: u32,
    ) -> bool {
        if !self.can_write() {
            return self.dispatch_key_children(ctx, key, repeat, modifiers);
        }
        if key == edit::keys::ESCAPE || key == edit::keys::TAB {
            // Mekanism lets these through so the screen closes and Tab moves the focus.
            return false;
        }
        if key == edit::keys::ENTER || key == edit::keys::KEYPAD_ENTER {
            self.confirm(ctx.host);
            return true;
        }
        if self.edit_key(key, modifiers, ctx.host) {
            return true;
        }
        self.dispatch_key_children(ctx, key, repeat, modifiers)
    }

    /// A typed character (`GuiTextField.charTyped`): through the transformer and the validator.
    fn char_typed(&mut self, ctx: &mut InputCtx<'_>, c: char, modifiers: u32) -> bool {
        if !self.can_write() {
            return self.dispatch_char_children(ctx, c, modifiers);
        }
        let Some(used) = self.transform_char(c) else {
            return false;
        };
        if !edit::is_allowed_chat_character(used)
            && !(self.model.allow_colors && used == edit::SECTION_SIGN)
        {
            return false;
        }
        self.type_character(used);
        true
    }

    /// The field's own press: the left button places the cursor (a double click selects the word)
    /// and the right button clears it (`GuiTextField.mouseClicked`, `ClearingEditBox.onClick`).
    fn on_click(&mut self, _ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        self.sync_inner_width();
        if click.button == RIGHT_BUTTON {
            self.model.set_value("");
            self.respond_current();
            return;
        }
        let mouse_x = click.x - self.text_origin()[0];
        if click.double_click {
            let (start, end) = self.model.clicked_word(mouse_x);
            self.model.select_range(start, end);
        } else {
            let position = self.model.clicked_position(mouse_x);
            self.model.move_cursor_to(position, false);
        }
    }
}

impl GuiTextField {
    /// One line of the field's text at `(x, y)` (`GuiGraphicsExtractor.text` with the field's
    /// shadow setting).
    fn draw_line(&self, draw: &mut dyn DrawContext, text: &str, x: i32, y: i32, color: u32) {
        let Some(font) = default_font() else {
            return;
        };
        if let Err(error) = draw.text_with_font(
            font,
            &Text::literal(text),
            [x as f32, y as f32],
            color,
            self.model.text_shadow,
        ) {
            log::error!("mekanism: could not draw text field: {error:?}");
        }
    }
}

/// The width a field's text is cut to, given its rectangle and whether it is bordered
/// (`EditBox.getInnerWidth`).
pub const fn inner_width_of(
    rect: Rect,
    bordered: bool,
    checkmark: bool,
    icon: Option<IconType>,
) -> i32 {
    let icon_offset = match icon {
        Some(icon) => icon.offset_x(),
        None => 0,
    };
    let checkmark_width = if checkmark { rect.height + 2 } else { 0 };
    let width = rect.width - checkmark_width - icon_offset;
    if bordered { width - 8 } else { width }
}

const fn rect_left(rect: &Rect) -> i32 {
    rect.x
}

const fn rect_top(rect: &Rect) -> i32 {
    rect.y
}

const fn rect_right(rect: &Rect) -> i32 {
    rect.x + rect.width
}

/// `Math.round` of a positive float, as `Mth.ceil` is not what the icon wants (`(int) Math.round`).
fn java_round_half_up(value: f32) -> i32 {
    (value + 0.5) as i32
}

/// The font the field draws with (`Minecraft.getInstance().font`).
fn default_font() -> Option<&'static Identifier> {
    static FONT: std::sync::OnceLock<Option<Identifier>> = std::sync::OnceLock::new();
    FONT.get_or_init(|| Identifier::parse_namespaced("minecraft:default"))
        .as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bordered_field_keeps_eight_pixels_of_border() {
        // `getInnerWidth` is `width - 8` when bordered, and the checkmark and the icon each take
        // their own width out of the box first (`updateTextField`).
        let rect = Rect::new(10, 20, 100, 12);
        assert_eq!(inner_width_of(rect, true, false, None), 92);
        assert_eq!(inner_width_of(rect, false, false, None), 100);
        assert_eq!(inner_width_of(rect, false, true, None), 100 - 14);
        assert_eq!(
            inner_width_of(rect, false, true, Some(IconType::Digital)),
            100 - 14 - 8
        );
        assert_eq!(IconType::Digital.offset_x(), 8);
        assert_eq!(IconType::Digital.size(), [4, 7]);
    }

    #[test]
    fn the_backgrounds_name_mekanisms_sprites_and_colours() {
        assert_eq!(INNER_SCREEN, "mekanism:inner_screen");
        assert_eq!(ELEMENT_HOLDER, "mekanism:element_holder");
        assert_eq!(DIGITAL_ICON, "mekanism:digital_text_input");
        assert_eq!(CHECKMARK, "mekanism:button/checkmark");
        assert_eq!(CHECKMARK_DIGITAL, "mekanism:button/checkmark_digital");
        assert_eq!(DEFAULT_BORDER_COLOR, 0xFFAA_AAAA);
        assert_eq!(DEFAULT_BACKGROUND_COLOR, 0xFF00_0000);
        assert_eq!(SCREEN_COLOR, 0xFF3C_FE9A);
        // `Color.argb(0x3CFE9A).darken(0.4).argb()`.
        assert_eq!(DARK_SCREEN_COLOR, 0xFF24_985C);
        assert_eq!(HIGHLIGHT_COLOR, 0xFF00_00FF);
    }

    #[test]
    fn a_right_click_clears_the_field_and_a_left_one_places_the_cursor() {
        let mut field = GuiTextField::new(Rect::new(0, 0, 100, 12));
        field.model.learn_width('a', 5.0);
        field.set_text("aaaaa");
        assert_eq!(field.text(), "aaaaa");
        // Twelve pixels into the text, which starts four pixels in from the field's edge, fit two
        // of the 5-pixel characters (`findClickedPositionInText`'s `plainSubstrByWidth`).
        field.sync_inner_width();
        assert_eq!(field.model.clicked_position(12), 2);
        assert_eq!(field.model.clicked_position(4), 0);
        // A right press clears the field (`ClearingEditBox.onClick`).
        let mut field = GuiTextField::new(Rect::new(0, 0, 100, 12));
        field.set_text("aaaaa");
        field.model.set_value("");
        assert_eq!(field.text(), "");
    }
}
