// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiQIODriveArray` (31 lines): the drive array's screen.
//!
//! It is a `GuiMekanismTile` 40 pixels taller than a vanilla panel, with the block's slots laid out
//! by the menu (`dynamicSlots = true`), the frequency tab on the left, and the frequency's data
//! screen — its name and the two bars D3b's `QioFrequencyDataScreen` frames — at `(15, 19)`,
//! `imageWidth - 32` by 46 (`GuiQIODriveArray.java:24-27`). Its foreground text is the title and
//! the inventory label and nothing else, drawn before the tile's own (`:30-35`).
//!
//! The bars the data screen frames are D2's `GuiDigitalBar`s: the item count over its capacity and
//! the type count over its capacity (`GuiQIOFrequencyDataScreen`). Their rectangles are
//! [`mekanism_gui::custom::frequency_bar_rects`].

use mekanism_gui::custom::QioFrequencyDataScreen;
use mekanism_gui::geometry::Rect;
use mekanism_screens::screen::MekanismScreen;
use mod_api::{BlockPos, Text};

use crate::lang;
use crate::qio::dashboard::send_frequency_select;

/// The data screen's rectangle inside the drive array's panel: `(15, 19)`, `imageWidth - 32` by 46.
pub fn data_screen_rect(image_width: i32) -> Rect {
    Rect::new(15, 19, image_width - 32, 46)
}

/// Adds the drive array's elements: the frequency tab and the frequency's data screen.
///
/// `frequency_name` is the network's name as the data screen shows it (E16's
/// `tile::getQIOFrequency()`), `None` while the array has no frequency.
pub fn add_drive_array(
    screen: &mut MekanismScreen,
    pos: BlockPos,
    frequency_name: impl Fn() -> Option<Text> + Send + 'static,
) {
    let image_width = screen.frame().image_width;
    let mut tab = mekanism_gui::tab::Tab::left(mekanism_gui::tab::TabKind::QioFrequency);
    tab = tab
        .tooltip(|| {
            mekanism_gui::geometry::Tooltip::line(Text::translate(lang::SET_FREQUENCY, Vec::new()))
        })
        .on_click(move |host, _click| {
            send_frequency_select(host, Some(pos), None);
            true
        });
    screen.add_element(Box::new(tab));
    let screen_rect = data_screen_rect(image_width);
    screen.add_element(Box::new(QioFrequencyDataScreen::new(
        screen_rect.x,
        screen_rect.y,
        screen_rect.width,
        screen_rect.height,
        frequency_name,
    )));
}

// The generic tabs a tile screen gets — the upgrade, redstone, security and experience ones — are
// package D4's `add_standard_tabs`, called by the caller beside this function; the drive array
// declares no tab of its own but the frequency one.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_screen_sits_fifteen_in_and_nineteen_down() {
        // `GuiQIODriveArray`: `new GuiQIOFrequencyDataScreen(this, 15, 19, imageWidth - 32, 46, ...)`.
        assert_eq!(data_screen_rect(176), Rect::new(15, 19, 144, 46));
        // The two bars inside it are `GuiDigitalBar`s at +11 and +83, 50 wide and 6 tall.
        let bars = mekanism_gui::custom::frequency_bar_rects(data_screen_rect(176));
        assert_eq!(bars[0], Rect::new(26, 39, 48, 6));
        assert_eq!(bars[1], Rect::new(98, 39, 48, 6));
    }
}
