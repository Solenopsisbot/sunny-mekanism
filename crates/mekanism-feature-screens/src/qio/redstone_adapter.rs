// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiQIORedstoneAdapter` (105 lines): the block that emits a comparator signal when the network
//! holds enough of one item.
//!
//! Its panel is 26 pixels taller than a vanilla one. The elements, from
//! `GuiQIORedstoneAdapter.addGuiElements`:
//!
//! | Element | Place |
//! |---|---|
//! | the frequency tab | the left edge, `(-26, 6)` |
//! | the item slot | `(7, 30)`, 18 by 18, hovered and clicked like a slot |
//! | the invert toggle | `(9, 64)`, 14 by 14 |
//! | the fuzzy toggle | `(9, 80)`, 14 by 14 |
//! | the frequency line and its tooltip | `(7, 16)`, `imageWidth - 15` by 12 |
//! | the status screen | `(27, 30)`, `imageWidth - 35` by 64, four lines, no format |
//! | the count field | `(29, 80)`, `imageWidth - 39` by 12, digits only, ten characters |
//!
//! and its foreground draws the item the adapter watches at `(8, 31)`, one pixel into its slot
//! (`:99-102`). The status screen's four lines are the item's name (or the red "undefined" line),
//! the comparison this adapter makes against its count, the stored count while it has a frequency,
//! and the fuzzy mode (`:84-92`).

use std::sync::Arc;

use mekanism_gui::button::{MekanismImageButton, ToggleButton};
use mekanism_gui::geometry::{Rect, Tooltip};
use mekanism_gui::slot::{GuiSlot, SlotType};
use mekanism_gui::text_field::GuiTextField;
use mekanism_gui::widgets::InnerScreen;
use mekanism_network::to_server::gui::GuiInteraction;
use mekanism_screens::screen::MekanismScreen;
use mod_api::{BlockPos, ItemStack, Text};

use crate::format;
use crate::lang;
use crate::packets;
use crate::qio::dashboard::send_frequency_select;
use crate::qio::frequency::{FrequencyView, frequency_text, frequency_tooltip};

/// Where each element of a redstone adapter's screen goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RedstoneAdapterGeometry {
    /// The panel's width.
    pub image_width: i32,
}

impl RedstoneAdapterGeometry {
    /// The geometry of a panel `image_width` wide.
    pub const fn new(image_width: i32) -> Self {
        Self { image_width }
    }

    /// The item slot: `(7, 30)`, 18 by 18.
    pub const fn item_slot(&self) -> Rect {
        Rect::new(7, 30, 18, 18)
    }

    /// The invert toggle: `(9, 64)`, 14 square.
    pub const fn invert_toggle(&self) -> Rect {
        Rect::new(9, 64, 14, 14)
    }

    /// The fuzzy toggle: `(9, 80)`, 14 square.
    pub const fn fuzzy_toggle(&self) -> Rect {
        Rect::new(9, 80, 14, 14)
    }

    /// The frequency line: `(7, 16)`, `imageWidth - 15` by 12.
    pub fn frequency_screen(&self) -> Rect {
        Rect::new(7, 16, self.image_width - 15, 12)
    }

    /// The status screen: `(27, 30)`, `imageWidth - 35` by 64.
    pub fn status_screen(&self) -> Rect {
        Rect::new(27, 30, self.image_width - 35, 64)
    }

    /// The count field: `(29, 80)`, `imageWidth - 39` by 12.
    pub fn count_field(&self) -> Rect {
        Rect::new(29, 80, self.image_width - 39, 12)
    }

    /// Where the watched item is drawn: `(8, 31)`, one pixel into its slot.
    pub const fn item_icon(&self) -> [i32; 2] {
        [8, 31]
    }
}

/// What the redstone adapter's screen reads (`TileEntityQIORedstoneAdapter`).
pub trait RedstoneAdapterView: Send + Sync {
    /// The frequency the block is on.
    fn frequency(&self) -> Arc<dyn FrequencyView>;

    /// Whether the comparison is inverted (`isInverted`).
    fn inverted(&self) -> bool;

    /// The fuzzy mode's name (`getFuzzyMode`).
    fn fuzzy_mode(&self) -> Text;

    /// The item it watches (`getItemType`), empty while none is set.
    fn item_type(&self) -> Option<ItemStack>;

    /// The watched item's display name (`itemType.getHoverName()`), `None` while none is set.
    fn item_name(&self) -> Option<Text>;

    /// The count it compares against (`getCount`).
    fn count(&self) -> i64;

    /// How much of that item the network holds (`getStoredCount`).
    fn stored_count(&self) -> i64;

    /// Whether the adapter has a frequency at all (`getQIOFrequency() != null`).
    fn has_frequency(&self) -> bool;

    /// Sets the watched item (`QIO_REDSTONE_ADAPTER_STACK`).
    fn set_item(&self, stack: Option<ItemStack>);
}

/// The status screen's four lines (`GuiQIORedstoneAdapter.drawForegroundText`'s supplier).
pub fn status_lines(view: &dyn RedstoneAdapterView) -> Vec<Text> {
    let mut lines = Vec::with_capacity(4);
    let item = view.item_name();
    lines.push(match item {
        None => Text::translate(lang::QIO_ITEM_TYPE_UNDEFINED, Vec::new()),
        Some(name) => name,
    });
    // The comparison: `< count` while inverted, `>= count` otherwise
    // (`GENERIC_LESS_THAN`/`GENERIC_GREATER_EQUAL` around `QIO_TRIGGER_COUNT`).
    let match_key = if view.inverted() {
        lang::GENERIC_LESS_THAN
    } else {
        lang::GENERIC_GREATER_EQUAL
    };
    lines.push(Text::translate(
        match_key,
        vec![Text::translate(
            lang::QIO_TRIGGER_COUNT,
            vec![Text::literal(format::count(view.count()))],
        )],
    ));
    // The stored count only while there is an item and a frequency.
    if view.item_type().is_some() && view.has_frequency() {
        lines.push(Text::translate(
            lang::QIO_STORED_COUNT,
            vec![Text::literal(format::count(view.stored_count()))],
        ));
    }
    lines.push(Text::translate(
        lang::QIO_FUZZY_MODE,
        vec![view.fuzzy_mode()],
    ));
    lines
}

/// Adds the redstone adapter's elements.
pub fn add_redstone_adapter(
    screen: &mut MekanismScreen,
    pos: BlockPos,
    view: Arc<dyn RedstoneAdapterView>,
) {
    let geometry = RedstoneAdapterGeometry::new(screen.frame().image_width);

    let mut tab = mekanism_gui::tab::Tab::left(mekanism_gui::tab::TabKind::QioFrequency);
    tab = tab
        .tooltip(|| Tooltip::line(Text::translate(lang::SET_FREQUENCY, Vec::new())))
        .on_click(move |host, _click| {
            send_frequency_select(host, Some(pos), None);
            true
        });
    screen.add_element(Box::new(tab));

    // The watched item's slot: hovered, and clicked with the carried stack — a shift-click clears
    // it (`GuiQIORedstoneAdapter.java:42-54`).
    let slot = geometry.item_slot();
    let click_view = Arc::clone(&view);
    let mut item_slot = GuiSlot::new(SlotType::Normal, slot.x, slot.y).set_render_hover(true);
    item_slot = item_slot.click(move |_host, click, _double| {
        // A shift-click empties the slot; a plain click sets it to the carried stack.
        click_view.set_item(if click.has_shift_down() {
            None
        } else {
            click_view.item_type()
        });
        true
    });
    screen.add_element(Box::new(item_slot));

    // The invert and fuzzy toggles (`GuiQIORedstoneAdapter.java:59-64`, `ToggleButton.java:15-16`).
    let invert = geometry.invert_toggle();
    let invert_state = Arc::clone(&view);
    let invert_view = Arc::clone(&view);
    screen.add_element(Box::new(ToggleButton::new(
        invert.x,
        invert.y,
        invert.width,
        "mekanism:button/toggle",
        "mekanism:button/toggle_flipped",
        move || invert_state.inverted(),
        move |host, _click| {
            packets::send_gui_interaction(host, pos, GuiInteraction::InverseButton, 0);
            !invert_view.inverted()
        },
        Text::translate(lang::REDSTONE_ADAPTER_TOGGLE_SIGNAL, Vec::new()),
    )));
    let fuzzy = geometry.fuzzy_toggle();
    screen.add_element(Box::new(
        MekanismImageButton::new(
            fuzzy,
            Box::new(|| "mekanism:button/fuzzy"),
            move |host, _click| {
                packets::send_gui_interaction(
                    host,
                    pos,
                    GuiInteraction::QioRedstoneAdapterFuzzy,
                    0,
                );
                true
            },
            None,
        )
        .map_base(|base| {
            base.set_tooltip_source(Box::new(|| {
                Some(Tooltip::line(Text::translate(lang::FUZZY_MODE, Vec::new())))
            }))
        }),
    ));

    // The frequency line, then the status screen.
    let line = geometry.frequency_screen();
    let frequency = view.frequency();
    let text_frequency = Arc::clone(&frequency);
    let tooltip_frequency = Arc::clone(&frequency);
    screen.add_element(Box::new(
        InnerScreen::with_text(line.x, line.y, line.width, line.height, move || {
            frequency_text(text_frequency.as_ref())
        })
        .tooltip(move || frequency_tooltip(tooltip_frequency.as_ref())),
    ));
    let status = geometry.status_screen();
    let status_view = Arc::clone(&view);
    screen.add_element(Box::new(
        InnerScreen::with_text(status.x, status.y, status.width, status.height, move || {
            status_lines(status_view.as_ref())
        })
        .clear_format(),
    ));

    // The count field: digits only, ten characters, entered into a packet.
    let field = geometry.count_field();
    let mut count = GuiTextField::new(field)
        .configure_digital_input(move |host, text| {
            if text.is_empty() {
                return;
            }
            match text.parse::<i64>() {
                Ok(value) => {
                    packets::send_gui_interaction(
                        host,
                        pos,
                        GuiInteraction::QioRedstoneAdapterCount,
                        value.min(i64::from(i32::MAX)) as i32,
                    );
                }
                Err(error) => log::error!("invalid QIO redstone adapter count: {error}"),
            }
        })
        .clear_on_submit();
    count.set_input_validator(|c| c.is_ascii_digit());
    count.set_max_length(10);
    screen.add_element(Box::new(count));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_adapter_puts_its_slot_and_toggles_down_the_left() {
        // `GuiQIORedstoneAdapter`: `DEFAULT_IMAGE_HEIGHT + 26`, `dynamicSlots = true`.
        let geometry = RedstoneAdapterGeometry::new(176);
        assert_eq!(geometry.item_slot(), Rect::new(7, 30, 18, 18));
        // The two toggles are 14 square at y 64 and 80, two pixels right of the slot's border.
        assert_eq!(geometry.invert_toggle(), Rect::new(9, 64, 14, 14));
        assert_eq!(geometry.fuzzy_toggle(), Rect::new(9, 80, 14, 14));
        // The frequency line spans the panel but for 15 pixels; the status screen starts at the
        // slot's right edge and stops 8 pixels from the panel's own.
        assert_eq!(geometry.frequency_screen(), Rect::new(7, 16, 161, 12));
        assert_eq!(geometry.status_screen(), Rect::new(27, 30, 141, 64));
        assert_eq!(geometry.count_field(), Rect::new(29, 80, 137, 12));
        // The watched item is drawn one pixel into its slot, as `drawForegroundText` does.
        assert_eq!(geometry.item_icon(), [8, 31]);
    }
}
