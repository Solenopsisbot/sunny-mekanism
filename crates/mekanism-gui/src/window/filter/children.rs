// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The widgets a filter editor is built from: the text field under its screen, the slot with the
//! filter's stack, the save/delete and cancel buttons, the back button a new filter has in place of
//! a close button (`GuiTextFilter.init`, `GuiFilter.init`, `GuiFilter`'s constructor), and the
//! kind's own extras ([`FilterExtras`]: the miner's replacement slot and toggle, the sorter's
//! colour, default, range and size controls, the item-stack editors' fuzzy toggle).
//!
//! A filter's *data* is package E21's and its payloads are package C5's, so the data and the
//! actions arrive as [`FilterChildren`]: the stacks the slot cycles, the text the field starts
//! with, and what the buttons do. Everything else — the rectangles, the validators, the character
//! transformer, the maximum length and the labels — is Mekanism's and lives here.

use super::{FILTER_SCREEN_WIDTH, FILTER_SLOT_OFFSET, FilterGeometry, FilterKind};
use crate::button::{ColorButton, MekanismImageButton, TranslationButton};
use crate::element::{ClickEvent, Element, SharedSource, SlotClick};
use crate::geometry::{Rect, Tooltip};
use crate::slot::{GuiSequencedSlotDisplay, GuiSlot, SlotType, StackSource};
use crate::text_field::GuiTextField;
use mekanism_api::lang::MekanismLang;
use mekanism_api::text::{EnumColor, HasTextComponent, LangEntry, TextArg};
use mekanism_util::text::input_validator;
use mekanism_util::text::{OnOff, YesNo};
use mod_api::{ClientHost, ItemStack, Text};
use std::sync::{Arc, Mutex};

/// What the confirm handler of a filter's text field does (`Consumer<GuiTextField> enterHandler`).
pub type TextAction = Box<dyn FnMut(&mut dyn ClientHost, &str) + Send>;
/// What a filter window's cancel, delete or save button does (`IClickable`).
pub type SaveAction = Box<dyn FnMut(&mut dyn ClientHost, &str) + Send>;
/// What the cancel or delete button does.
pub type CancelAction = Box<dyn FnMut(&mut dyn ClientHost) + Send>;
/// A press on one of a filter window's own extra controls (`IClickable`).
pub type ExtraPress = Box<dyn FnMut(&mut dyn ClientHost, &ClickEvent) -> bool + Send>;
/// Told a sorter filter's two range fields whenever either changes (`rangeSetter`), so the screen
/// can read the pair back when it validates a save (`validateAndSaveSorterFilter`).
pub type RangeSetter = Box<dyn FnMut(&str, &str) + Send>;

/// The filter's data and the actions its widgets run.
pub struct FilterChildren {
    /// The stacks the slot display cycles (`filter.asSlotDisplay(...).resolveForStacks`).
    pub stacks: Box<dyn Fn() -> Vec<ItemStack> + Send>,
    /// Selects the block matched by an item filter.
    pub on_slot: Option<SlotClick>,
    /// The text the field starts with (`filter.getTagName()`, `getModID()`, the ore dictionary
    /// text); `None` for the item-stack filters, which have no field.
    pub text: Option<String>,
    /// Runs when the field is confirmed (`configureDigitalInput(this::setText)`).
    pub on_text: TextAction,
    /// Runs for the cancel (a new filter) or delete (an edited one) button.
    pub on_cancel: CancelAction,
    /// Runs for the save button, with the field's text (`validateAndSave`).
    pub on_save: SaveAction,
    /// What the window's kind adds to the generic frame (`GuiMinerFilterHelper.addMinerDefaults`,
    /// `GuiQIOItemStackFilter.init`, `GuiSorterFilterHelper.addSorterDefaults`).
    pub extras: FilterExtras,
}

impl FilterChildren {
    /// Children with no data and buttons that do nothing, for a caller that only shows the frame.
    pub fn empty() -> Self {
        Self {
            stacks: Box::new(Vec::new),
            on_slot: None,
            text: None,
            on_text: Box::new(|_host, _text| {}),
            on_cancel: Box::new(|_host| {}),
            on_save: Box::new(|_host, _text| {}),
            extras: FilterExtras::none(),
        }
    }
}

/// A miner filter's extras (`GuiMinerFilterHelper.addMinerDefaults`): the block a broken one is
/// replaced with, and the toggle that says whether it is at all.
pub struct MinerExtras {
    /// The item the replacement slot shows (`new ItemStack(getFilter().replaceTarget)`).
    pub replace_target: StackSource,
    /// A press on the replacement slot (`GuiFilter.getHandleClickSlot(NOT_EMPTY_BLOCK, itemType ->
    /// getFilter().replaceTarget = itemType.getItem())`): the slot takes the carried block, or
    /// nothing while Shift is held, and writes it to the filter.
    pub on_replace_slot: SlotClick,
    /// Writes the dropped block item to the filter being edited.
    pub on_replace_drop: crate::slot::BlockDrop,
    /// Whether a broken block is replaced (`getFilter().requiresReplacement`).
    pub requires_replacement: SharedSource<bool>,
    /// Flips the replacement flag (`filter.requiresReplacement = !filter.requiresReplacement`).
    pub on_toggle_replacement: ExtraPress,
}

/// A fuzzy toggle (`GuiQIOItemStackFilter.init`'s 11 by 11 `button/fuzzy`, which
/// `GuiSorterItemStackFilter.init` adds too).
pub struct FuzzyExtras {
    /// Whether the filter matches loosely (`getFilter().fuzzyMode`).
    pub fuzzy_mode: SharedSource<bool>,
    /// Flips it (`filter.fuzzyMode = !filter.fuzzyMode`).
    pub on_toggle_fuzzy: ExtraPress,
}

/// A logistical sorter filter's extras (`GuiSorterFilterHelper.addSorterDefaults`): the colour
/// swatch, the "allow default" toggle, the two stack-size fields and the size-mode toggle.
pub struct SorterExtras {
    /// The filter's colour (`getFilter().color`), read every frame; `None` for no colour.
    pub color: SharedSource<Option<EnumColor>>,
    /// A left press on the swatch (`filter.color = event.hasShiftDown() ? null :
    /// TransporterUtils.increment(filter.color)`).
    pub on_color: ExtraPress,
    /// A right press on the swatch (`filter.color = TransporterUtils.decrement(filter.color)`).
    pub on_color_right: ExtraPress,
    /// Whether an item matching no filter is accepted (`getFilter().allowDefault`).
    pub allow_default: SharedSource<bool>,
    /// Flips it (`filter.allowDefault = !filter.allowDefault`).
    pub on_toggle_default: ExtraPress,
    /// The smallest total a request needs, which the first field starts with (`filter.min`).
    pub min: i32,
    /// The largest total a request takes, which the second field starts with (`filter.max`).
    pub max: i32,
    /// Told both fields' text whenever either changes (`rangeSetter`); the screen reads its copy
    /// at save time and validates the pair with
    /// [`validate_sorter_range`](super::validate_sorter_range).
    pub on_range: RangeSetter,
    /// Whether the request is sized by the bounds (`getFilter().sizeMode`).
    pub size_mode: SharedSource<bool>,
    /// Flips it (`filter.sizeMode = !filter.sizeMode`).
    pub on_toggle_size_mode: ExtraPress,
    /// Whether the filter matches a single item (`isSingleItem()`).
    pub single_item: SharedSource<bool>,
    /// Whether the filter is enabled (`getFilter().isEnabled()`).
    pub enabled: SharedSource<bool>,
}

/// What a filter window's kind adds to the generic frame, one set per family.
///
/// Java's editors are subclasses whose `init` calls `super.init()` and then their family's helper;
/// the port keeps one frame and appends the family's widgets at Java's coordinates, in Java's
/// order: the miner's, then the sorter's, then the fuzzy toggle (which the sorter's item-stack
/// editor adds last, `GuiSorterItemStackFilter.init`).
#[derive(Default)]
pub struct FilterExtras {
    /// The miner family's replacement slot and exclamation toggle.
    pub miner: Option<MinerExtras>,
    /// The fuzzy toggle of the QIO and sorter item-stack editors.
    pub fuzzy: Option<FuzzyExtras>,
    /// The logistical sorter's colour, default, range and size controls.
    pub sorter: Option<SorterExtras>,
}

impl FilterExtras {
    /// No extras: every tag and mod-id editor, and the oredictionificator.
    pub fn none() -> Self {
        Self::default()
    }

    /// A miner filter's two controls.
    pub fn miner(extras: MinerExtras) -> Self {
        Self {
            miner: Some(extras),
            ..Self::default()
        }
    }

    /// A QIO or sorter item-stack filter's fuzzy toggle.
    pub fn fuzzy(extras: FuzzyExtras) -> Self {
        Self {
            fuzzy: Some(extras),
            ..Self::default()
        }
    }

    /// A sorter filter's four controls.
    pub fn sorter(extras: SorterExtras) -> Self {
        Self {
            sorter: Some(extras),
            ..Self::default()
        }
    }

    /// Adds the sorter's controls to a set that already has the fuzzy toggle
    /// (`GuiSorterItemStackFilter` has both).
    pub fn with_sorter(mut self, extras: SorterExtras) -> Self {
        self.sorter = Some(extras);
        self
    }
}

/// One line an extra control draws beside itself, at a window-relative place
/// (`renderForeground`'s `drawScrollingString(..., maxLengthPad 2)`).
pub struct FilterLine {
    /// The line's text.
    pub text: Text,
    /// Its left edge.
    pub x: i32,
    /// Its top.
    pub y: i32,
    /// The width it scrolls in.
    pub width: i32,
}

impl FilterExtras {
    /// The lines the extras draw in the window's foreground, read every frame (`OnOff.of(...)` and
    /// the two range labels).
    pub fn lines(
        &self,
        kind: FilterKind,
        window_width: i32,
    ) -> Box<dyn Fn() -> Vec<FilterLine> + Send> {
        let fuzzy = self.fuzzy.as_ref().map(|fuzzy| {
            let source = Arc::clone(&fuzzy.fuzzy_mode);
            // `GuiQIOItemStackFilter`: `(159, 20)` as wide as the window less 161;
            // `GuiSorterItemStackFilter`: `(159, 71)` as wide as the window less 159.
            let (y, width) = if kind == FilterKind::SorterItemStack {
                (71, window_width - 159)
            } else {
                (20, window_width - 161)
            };
            move || {
                vec![FilterLine {
                    text: OnOff::of(source()).text_component(),
                    x: 159,
                    y,
                    width,
                }]
            }
        });
        let sorter = self.sorter.as_ref().map(|sorter| {
            let allow = Arc::clone(&sorter.allow_default);
            let size_mode = Arc::clone(&sorter.size_mode);
            let single_item = Arc::clone(&sorter.single_item);
            move || {
                // `renderSorterForeground`: "allow default" at (159, 20), MIN and MAX beside the
                // fields at `30 + getScreenWidth()` and the size mode at (159, 58).
                let mut lines = vec![
                    FilterLine {
                        text: OnOff::of(allow()).text_component(),
                        x: 159,
                        y: 20,
                        width: window_width - 161,
                    },
                    // `MIN.translate("")` and `MAX.translate("")`: Java passes an empty argument so
                    // the keys' trailing spaces line the numbers up.
                    FilterLine {
                        text: MekanismLang::Min.translate_args(&[TextArg::from(Text::literal(""))]),
                        x: SORTER_LABEL_X,
                        y: 32,
                        width: SORTER_LABEL_WIDTH,
                    },
                    FilterLine {
                        text: MekanismLang::Max.translate_args(&[TextArg::from(Text::literal(""))]),
                        x: SORTER_LABEL_X,
                        y: 44,
                        width: SORTER_LABEL_WIDTH,
                    },
                ];
                lines.push(if single_item() && size_mode() {
                    // `SORTER_FILTER_SIZE_MODE.translateColored(EnumColor.RED, OnOff.ON)`: the size
                    // mode cannot be used while the sorter takes one item at a time.
                    FilterLine {
                        text: MekanismLang::SorterFilterSizeMode.translate_colored_args(
                            EnumColor::Red,
                            &[TextArg::from(OnOff::ON.text_component())],
                        ),
                        x: 159,
                        y: 58,
                        width: window_width - 159,
                    }
                } else {
                    FilterLine {
                        text: OnOff::of(size_mode()).text_component(),
                        x: 159,
                        y: 58,
                        width: window_width - 161,
                    }
                });
                lines
            }
        });
        Box::new(move || {
            let mut lines = Vec::new();
            if let Some(fuzzy) = &fuzzy {
                lines.extend(fuzzy());
            }
            if let Some(sorter) = &sorter {
                lines.extend(sorter());
            }
            lines
        })
    }
}

/// Where a sorter's MIN and MAX labels start: `30 + getScreenWidth()`
/// (`GuiSorterFilterHelper.renderSorterForeground`).
pub const SORTER_LABEL_X: i32 = 30 + FILTER_SCREEN_WIDTH;
/// How wide they are: `173 - screenEnd`, the right edge of the 173-pixel miner-width panel.
pub const SORTER_LABEL_WIDTH: i32 = 173 - SORTER_LABEL_X;

/// The sprite a fuzzy toggle draws (`Mekanism.rl("button/fuzzy")`).
pub const FUZZY: &str = "mekanism:button/fuzzy";
/// The sprite an "allow default" toggle draws (`Mekanism.rl("button/default")`).
pub const DEFAULT: &str = "mekanism:button/default";
/// The sprite a size-mode toggle draws (`Mekanism.rl("button/silk_touch")`).
pub const SIZE_MODE: &str = "mekanism:button/silk_touch";
/// The sprite a miner filter's replacement toggle draws (`Mekanism.rl("button/exclamation")`).
pub const EXCLAMATION: &str = "mekanism:button/exclamation";

/// Where a filter's text field sits: `relativeX + 31, relativeY + 4 + screenHeight`, as wide as
/// the screen less 4, and 12 high (`GuiTextFilter.init`).
pub fn text_field_rect(geometry: FilterGeometry) -> Rect {
    Rect::new(
        geometry.window.x + 31,
        geometry.window.y + 4 + geometry.screen.height,
        FILTER_SCREEN_WIDTH - 4,
        12,
    )
}

/// The character validator of a filter's text field (`getInputValidator`): a tag allows a resource
/// location and the wildcards, a mod id a namespace and the wildcards, and the oredictionificator
/// a whole resource location.
pub const fn validator(kind: FilterKind) -> fn(char) -> bool {
    match kind {
        FilterKind::MinerTag | FilterKind::QioTag | FilterKind::SorterTag => tag_character,
        FilterKind::MinerModId | FilterKind::QioModId | FilterKind::SorterModId => mod_id_character,
        _ => input_validator::resource_location,
    }
}

/// A tag filter's characters: a resource location or a wildcard
/// (`InputValidator.RESOURCE_LOCATION.or(WILDCARD_CHARS)`).
fn tag_character(c: char) -> bool {
    input_validator::resource_location(c) || input_validator::wildcard_char(c)
}

/// A mod-id filter's characters: a namespace or a wildcard
/// (`InputValidator.RL_NAMESPACE.or(WILDCARD_CHARS)`).
fn mod_id_character(c: char) -> bool {
    input_validator::rl_namespace(c) || input_validator::wildcard_char(c)
}

/// The transformer every filter text field applies: an upper-case letter becomes its lower-case
/// form (`GuiTextFilter.getInputTransformer`).
pub fn lowercase_character(c: char) -> char {
    if c.is_ascii_uppercase() {
        c.to_ascii_lowercase()
    } else {
        c
    }
}

/// Whether a new filter shows a back button, because it came from a filter chooser
/// (`hasFilterSelect`: every kind but the oredictionificator).
pub const fn has_filter_select(kind: FilterKind) -> bool {
    !matches!(kind, FilterKind::Oredictionificator)
}

/// The widgets a filter editor adds to its window (`GuiFilter.init` and `GuiTextFilter.init`), in
/// the order Java adds them: the back button, the buttons, the slot, the stack display, the text
/// field, then the extras [`FilterExtras`] carries.
pub fn build(
    kind: FilterKind,
    geometry: FilterGeometry,
    is_new: bool,
    children: FilterChildren,
) -> Vec<Box<dyn Element>> {
    let mut widgets: Vec<Box<dyn Element>> = Vec::new();
    // Two buttons run the cancel action (the back button a new filter has and its cancel), so the
    // action is shared rather than moved into one of them.
    let cancel_action: Arc<Mutex<CancelAction>> = Arc::new(Mutex::new(children.on_cancel));
    if is_new && has_filter_select(kind) {
        // `new MekanismImageButton(gui, relativeX + 6, relativeY + 6, 11, rl("button/back"), ...)`,
        // which opens the chooser again and closes this window.
        let back_cancel = Arc::clone(&cancel_action);
        let back = MekanismImageButton::square(
            geometry.window.x + 6,
            geometry.window.y + 6,
            11,
            BACK,
            move |host, _click| {
                if let Ok(mut cancel) = back_cancel.lock() {
                    cancel(host);
                }
                true
            },
        )
        .map_base(|base| base.set_tooltip_source(Box::new(|| Some(back_tooltip()))));
        widgets.push(Box::new(back));
    }
    // The cancel (new) or delete (edited) button, then save (`GuiFilter.init`).
    let cancel_label = if is_new {
        "button.mekanism.cancel"
    } else {
        "button.mekanism.delete"
    };
    let left_cancel = Arc::clone(&cancel_action);
    widgets.push(Box::new(TranslationButton::new(
        geometry.left_button,
        Text::translate(cancel_label, Vec::new()),
        move |host, _click| {
            if let Ok(mut cancel) = left_cancel.lock() {
                cancel(host);
            }
            true
        },
    )));
    // The save button reads the field's text, which arrives through the cell the field reports to.
    let text_cell: Arc<Mutex<String>> =
        Arc::new(Mutex::new(children.text.clone().unwrap_or_default()));
    let save_cell = Arc::clone(&text_cell);
    let mut save = children.on_save;
    widgets.push(Box::new(TranslationButton::new(
        geometry.right_button,
        MekanismLang::ButtonSave.translate(),
        move |host, _click| {
            let text = save_cell
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .clone();
            save(host, &text);
            true
        },
    )));
    // The slot of the filter's stack, hoverable because the menu does not draw a stack in it
    // (`setRenderHover(true)`), and the display that cycles the stacks it matches.
    let mut slot =
        GuiSlot::new(SlotType::Normal, geometry.slot.x, geometry.slot.y).set_render_hover(true);
    if let Some(click) = children.on_slot {
        slot = slot.click(click);
    }
    widgets.push(Box::new(slot));
    widgets.push(Box::new(GuiSequencedSlotDisplay::new(
        geometry.slot.x + 1,
        geometry.slot.y + 1,
        children.stacks,
    )));
    // The text field under the screen, focused on open in Java (`GuiTextFilter.init`).
    if kind.has_text_field() {
        let mut field = GuiTextField::new(text_field_rect(geometry));
        field.set_max_length(mekanism_content::filter::sorter::MAX_LENGTH);
        field.set_input_validator(validator(kind));
        field.set_input_transformer(lowercase_character);
        let cell = Arc::clone(&text_cell);
        field.set_responder(move |value| {
            if let Ok(mut text) = cell.lock() {
                *text = value.to_owned();
            }
        });
        let mut field = field.configure_digital_input(children.on_text);
        if let Some(text) = children.text {
            field.set_text(&text);
        }
        widgets.push(Box::new(field));
    }
    let FilterExtras {
        miner,
        fuzzy,
        sorter,
    } = children.extras;
    if let Some(miner) = miner {
        widgets.extend(miner_widgets(geometry, miner));
    }
    if let Some(sorter) = sorter {
        widgets.extend(sorter_widgets(geometry, sorter));
    }
    if let Some(fuzzy) = fuzzy {
        widgets.push(fuzzy_widget(kind, geometry, fuzzy));
    }
    widgets
}

/// The miner's two controls (`GuiMinerFilterHelper.addMinerDefaults`): an 18-pixel replacement
/// slot at `(relativeX + 148, relativeY + getSlotOffset())` and a 14-pixel exclamation toggle at
/// `(relativeX + 148, relativeY + 45)`.
fn miner_widgets(geometry: FilterGeometry, extras: MinerExtras) -> Vec<Box<dyn Element>> {
    let x = geometry.window.x + 148;
    let mut toggle = extras.on_toggle_replacement;
    let requires = Arc::clone(&extras.requires_replacement);
    vec![
        Box::new(
            GuiSlot::new(SlotType::Normal, x, geometry.window.y + FILTER_SLOT_OFFSET)
                .set_render_hover(true)
                .stored(extras.replace_target)
                .click(extras.on_replace_slot)
                .on_block_drop(extras.on_replace_drop),
        ),
        Box::new(
            MekanismImageButton::square(
                x,
                geometry.window.y + 45,
                14,
                EXCLAMATION,
                move |host, click| toggle(host, click),
            )
            .with_toggle_tooltip(
                move || requires(),
                MekanismLang::MinerRequireReplace
                    .translate_args(&[TextArg::from(YesNo::YES.text_component())]),
                MekanismLang::MinerRequireReplace
                    .translate_args(&[TextArg::from(YesNo::NO.text_component())]),
            ),
        ),
    ]
}

/// The sorter's four controls (`GuiSorterFilterHelper.addSorterDefaults`): an 18-pixel colour slot
/// at `(relativeX + 7, relativeY + getSlotOffset() + 25)` with a 16 by 16 swatch in it, an 11-pixel
/// default toggle at `(relativeX + 148, relativeY + 18)`, the two 20 by 11 range fields at
/// `(relativeX + 174, relativeY + 31)` and `+ 43`, and an 11-pixel size-mode toggle at
/// `(relativeX + 148, relativeY + 56)`.
fn sorter_widgets(geometry: FilterGeometry, extras: SorterExtras) -> Vec<Box<dyn Element>> {
    let window = geometry.window;
    let slot = Rect::new(window.x + 7, window.y + FILTER_SLOT_OFFSET + 25, 18, 18);
    let mut on_color = extras.on_color;
    let mut on_color_right = extras.on_color_right;
    let mut on_default = extras.on_toggle_default;
    let mut on_size_mode = extras.on_toggle_size_mode;
    let mut on_range = extras.on_range;
    let single_item = Arc::clone(&extras.single_item);
    let enabled = Arc::clone(&extras.enabled);

    // The two fields share their text: either answering gives the other's latest value to
    // `rangeSetter` (`minField`/`maxField`'s responder pair).
    let range = Arc::new(Mutex::new((extras.min.to_string(), extras.max.to_string())));
    let report: Arc<Mutex<RangeSetter>> =
        Arc::new(Mutex::new(Box::new(move |min: &str, max: &str| {
            on_range(min, max)
        })));
    let digits = super::ABSOLUTE_MAX_STACK_SIZE.to_string().len();
    let field = |y: i32, value: String, first: bool| -> Box<dyn Element> {
        let mut text = GuiTextField::new(Rect::new(window.x + 174, y, 20, 11));
        text.set_max_length(digits);
        text.set_input_validator(input_validator::digit);
        text.set_text(&value);
        let cell = Arc::clone(&range);
        let report = Arc::clone(&report);
        text.set_responder(move |value| {
            let pair = {
                let Ok(mut range) = cell.lock() else {
                    return;
                };
                if first {
                    range.0 = value.to_owned();
                } else {
                    range.1 = value.to_owned();
                }
                (range.0.clone(), range.1.clone())
            };
            if let Ok(mut report) = report.lock() {
                report(&pair.0, &pair.1);
            }
        });
        Box::new(text)
    };

    vec![
        Box::new(GuiSlot::new(SlotType::Normal, slot.x, slot.y)),
        Box::new(ColorButton::new(
            Rect::new(slot.x + 1, slot.y + 1, 16, 16),
            extras.color,
            move |host, click| on_color(host, click),
            Some(Box::new(move |host, click| on_color_right(host, click))),
        )),
        Box::new(
            MekanismImageButton::square(
                window.x + 148,
                window.y + 18,
                11,
                DEFAULT,
                move |host, click| on_default(host, click),
            )
            .map_base(|base| {
                base.set_tooltip_source(Box::new(|| {
                    Some(Tooltip::line(MekanismLang::FilterAllowDefault.translate()))
                }))
            }),
        ),
        // The minimum first, then the maximum (`addSorterDefaults`).
        field(window.y + 31, extras.min.to_string(), true),
        field(window.y + 43, extras.max.to_string(), false),
        Box::new(
            MekanismImageButton::square(
                window.x + 148,
                window.y + 56,
                11,
                SIZE_MODE,
                move |host, click| on_size_mode(host, click),
            )
            .with_toggle_tooltip(
                move || single_item() && enabled(),
                MekanismLang::SorterSizeModeConflict.translate(),
                MekanismLang::SorterSizeMode.translate(),
            ),
        ),
    ]
}

/// The fuzzy toggle both item-stack editors add (`GuiQIOItemStackFilter.init` at
/// `relativeY + 18`, `GuiSorterItemStackFilter.init` at `relativeY + 68`).
fn fuzzy_widget(
    kind: FilterKind,
    geometry: FilterGeometry,
    extras: FuzzyExtras,
) -> Box<dyn Element> {
    let offset = if kind == FilterKind::SorterItemStack {
        68
    } else {
        18
    };
    let mut toggle = extras.on_toggle_fuzzy;
    Box::new(
        MekanismImageButton::square(
            geometry.window.x + 148,
            geometry.window.y + offset,
            11,
            FUZZY,
            move |host, click| toggle(host, click),
        )
        .map_base(|base| {
            base.set_tooltip_source(Box::new(|| {
                Some(Tooltip::line(MekanismLang::FuzzyMode.translate()))
            }))
        }),
    )
}

/// The back button's sprite (`Mekanism.rl("button/back")`).
pub const BACK: &str = "mekanism:button/back";

/// The tooltip a filter's back button shows (`TooltipUtils.BACK`).
pub fn back_tooltip() -> Tooltip {
    Tooltip::line(MekanismLang::Back.translate())
}

const _: () = {
    // The wildcard characters a tag or mod-id filter accepts, kept next to the validators.
    let _ = input_validator::wildcard_char('*');
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::filter::FilterKind;

    #[test]
    fn a_filter_field_sits_under_its_screen() {
        // `GuiTextFilter.init`: x + 31, y + 4 + screen height, screen width - 4, 12 high.
        let geometry = FilterKind::MinerTag.geometry(176);
        let rect = text_field_rect(geometry);
        assert_eq!(
            rect,
            Rect::new(geometry.window.x + 31, geometry.window.y + 4 + 42, 112, 12)
        );
        let ore = FilterKind::Oredictionificator.geometry(176);
        assert_eq!(text_field_rect(ore).y, ore.window.y + 4 + 52);
        assert_eq!(text_field_rect(ore).width, 112);
    }

    #[test]
    fn the_validators_are_mekanisms() {
        // `GuiTagFilter`: a resource location or a wildcard; `GuiModIDFilter`: a namespace or a
        // wildcard; the oredictionificator: a resource location only.
        assert!(validator(FilterKind::MinerTag)('/'));
        assert!(validator(FilterKind::MinerTag)('*'));
        assert!(!validator(FilterKind::MinerTag)('A'));
        assert!(validator(FilterKind::SorterModId)('_'));
        assert!(validator(FilterKind::SorterModId)('#'));
        assert!(!validator(FilterKind::SorterModId)('/'));
        assert!(validator(FilterKind::Oredictionificator)(':'));
        assert!(!validator(FilterKind::Oredictionificator)('*'));
        assert_eq!(lowercase_character('A'), 'a');
        assert_eq!(lowercase_character('1'), '1');
        assert!(has_filter_select(FilterKind::QioItemStack));
        assert!(!has_filter_select(FilterKind::Oredictionificator));
        assert_eq!(BACK, "mekanism:button/back");
        assert!(!back_tooltip().lines.is_empty());
    }
}
