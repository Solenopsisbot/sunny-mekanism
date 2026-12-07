// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! Which slot art a menu slot gets, and the slot list a screen declares.
//!
//! `GuiMekanism.addSlots` (`GuiMekanism.java:712-767`) walks the menu's slots and gives each a
//! `GuiSlot`: the art comes from the slot's side-configuration `DataType` when the machine has
//! one, else from the slot's own `ContainerSlotType`, and an output slot is skipped entirely by a
//! screen that draws its own output. The art itself is package D3's (`element/slot`);
//! what is decided here is *which* art, plus the position, the window a virtual slot belongs to
//! and its overlay, which is everything the screen needs to draw and hit-test the slot.

use mekanism_components::side_config::DataType;
use mekanism_inventory::slot::{ContainerSlotType, SlotOverlay};
use mekanism_menus::selected_window::SelectedWindowData;

/// The size of a slot's art, border included (`SlotType.SLOT_SIZE`).
pub const SLOT_SIZE: i32 = 18;
/// How far left and up of the menu slot's own corner the art starts: the art includes the
/// border, so the item sits one pixel in (`GuiMekanism.java:721`).
pub const SLOT_ART_OFFSET: i32 = 1;

/// One slot's art, by the sprite id package D3's `GuiSlot` draws (`mekanism:slot/<name>`).
///
/// This is the choice `SlotType.get(DataType)` makes, named by its sprite so the port does not
/// have to grow a second copy of D3's enum: `SlotType.java:17-27` declares the nine names, and
/// `getTexture` prefixes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SlotArt {
    /// `SlotType.NORMAL`, an ordinary slot.
    Normal,
    /// `SlotType.DARK`, a slot drawn on a dark background.
    Dark,
    /// `SlotType.POWER`, an energy slot.
    Power,
    /// `SlotType.EXTRA`, the extra (container) slot.
    Extra,
    /// `SlotType.INPUT`, the first input slot.
    Input,
    /// `SlotType.INPUT_2`, the second input slot.
    Input2,
    /// `SlotType.OUTPUT`, the first output slot.
    Output,
    /// `SlotType.OUTPUT_2`, the second output slot.
    Output2,
    /// `SlotType.INNER_HOLDER_SLOT`, a slot drawn inside an element holder.
    InnerHolderSlot,
}

impl SlotArt {
    /// The art's name (`SlotType`'s constant name, lowercased).
    pub const fn name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Dark => "dark",
            Self::Power => "power",
            Self::Extra => "extra",
            Self::Input => "input",
            Self::Input2 => "input_2",
            Self::Output => "output",
            Self::Output2 => "output_2",
            Self::InnerHolderSlot => "inner_holder_slot",
        }
    }

    /// The GUI sprite id D3's `GuiSlot` draws (`SlotType.getTexture`).
    pub fn sprite(self) -> String {
        format!("mekanism:slot/{}", self.name())
    }

    /// The art a side-configuration data type asks for (`SlotType.get`).
    pub const fn of_data_type(data_type: DataType) -> Self {
        match data_type {
            DataType::Input | DataType::Input1 => Self::Input,
            DataType::Input2 => Self::Input2,
            DataType::Output | DataType::Output1 => Self::Output,
            DataType::Output2 => Self::Output2,
            DataType::Energy => Self::Power,
            DataType::Extra => Self::Extra,
            _ => Self::Normal,
        }
    }
}

/// One slot of a menu, as its screen knows it: where the art goes, which window it belongs to, its
/// overlay, and which art.
///
/// A slot without a window is always shown; a slot with one exists only while that window is the
/// menu's selected window ([`SelectedWindowData`]), which is also what the server validates
/// against (`MenuSlot::exists`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotSpec {
    /// The slot's corner in the menu (`Slot.x`/`Slot.y`).
    pub position: [i32; 2],
    /// The art, `None` for a slot the screen draws no frame for (a skipped output slot, or an
    /// ignored slot: `GuiMekanism.java:724-738`).
    pub art: Option<SlotArt>,
    /// The window that must be open for the slot to exist, for a virtual slot
    /// (`IVirtualSlot.getLinkedWindow`).
    pub window: Option<SelectedWindowData>,
    /// The overlay drawn over the item (`SlotOverlay`).
    pub overlay: Option<SlotOverlay>,
}

impl SlotSpec {
    /// An ordinary slot with `art` at `position`, always shown.
    pub fn new(position: [i32; 2], art: SlotArt) -> Self {
        Self {
            position,
            art: Some(art),
            window: None,
            overlay: None,
        }
    }

    /// A slot that is only shown while `window` is selected.
    pub fn in_window(position: [i32; 2], art: SlotArt, window: SelectedWindowData) -> Self {
        Self {
            position,
            art: Some(art),
            window: Some(window),
            overlay: None,
        }
    }

    /// With `overlay` drawn over the item.
    pub fn with_overlay(mut self, overlay: Option<SlotOverlay>) -> Self {
        self.overlay = overlay;
        self
    }

    /// Where the slot's art starts, which includes its border (`x - 1`, `y - 1`).
    pub const fn art_position(&self) -> [i32; 2] {
        [
            self.position[0] - SLOT_ART_OFFSET,
            self.position[1] - SLOT_ART_OFFSET,
        ]
    }

    /// Whether the slot exists while `selected` is the open window
    /// (`IVirtualSlot` linked to an open window).
    pub fn exists(&self, selected: Option<&SelectedWindowData>) -> bool {
        match self.window.as_ref() {
            None => true,
            Some(window) => selected == Some(window),
        }
    }
}

/// The art a menu slot gets, from the machine's side configuration when it has one and from the
/// slot's own type otherwise (`GuiMekanism.addSlots`, `GuiMekanism.java:717-739`).
///
/// `skip_output` is the screen's `skipOutputSlotRender`: an output slot is then not drawn at all,
/// because the screen paints its own output.
pub fn slot_art(
    data_type: Option<DataType>,
    slot_type: ContainerSlotType,
    skip_output: bool,
) -> Option<SlotArt> {
    if let Some(data_type) = data_type {
        if skip_output && data_type.can_output() {
            return None;
        }
        return Some(SlotArt::of_data_type(data_type));
    }
    match slot_type {
        ContainerSlotType::Input | ContainerSlotType::Extra => Some(SlotArt::Normal),
        ContainerSlotType::Output => {
            if skip_output {
                None
            } else {
                Some(SlotArt::Normal)
            }
        }
        ContainerSlotType::Power => Some(SlotArt::Power),
        ContainerSlotType::Normal | ContainerSlotType::Validity => Some(SlotArt::Normal),
        // `IGNORED`: the slot gets no element at all.
        ContainerSlotType::Ignored => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_data_type_names_the_art_its_slot_gets() {
        // `SlotType.get`: input and its first variant share art, as output and its first do.
        assert_eq!(SlotArt::of_data_type(DataType::Input), SlotArt::Input);
        assert_eq!(SlotArt::of_data_type(DataType::Input1), SlotArt::Input);
        assert_eq!(SlotArt::of_data_type(DataType::Input2), SlotArt::Input2);
        assert_eq!(SlotArt::of_data_type(DataType::Output), SlotArt::Output);
        assert_eq!(SlotArt::of_data_type(DataType::Output1), SlotArt::Output);
        assert_eq!(SlotArt::of_data_type(DataType::Output2), SlotArt::Output2);
        assert_eq!(SlotArt::of_data_type(DataType::Energy), SlotArt::Power);
        assert_eq!(SlotArt::of_data_type(DataType::Extra), SlotArt::Extra);
        // Everything else, `NONE` and the combined input-output types included, is normal.
        for other in [DataType::None, DataType::InputOutput] {
            assert_eq!(SlotArt::of_data_type(other), SlotArt::Normal);
        }
    }

    #[test]
    fn a_slots_art_starts_one_pixel_left_and_up() {
        // `GuiMekanism.java:740`: `new GuiSlot(type, this, slot.x - 1, slot.y - 1)`.
        let spec = SlotSpec::new([44, 35], SlotArt::Input);
        assert_eq!(spec.art_position(), [43, 34]);
        assert_eq!(spec.art, Some(SlotArt::Input));
        assert_eq!(SlotArt::Input.sprite(), "mekanism:slot/input");
        assert_eq!(SLOT_SIZE, 18);
    }

    #[test]
    fn a_screen_that_draws_its_own_output_skips_output_slots() {
        // `skipOutputSlotRender`: no art for an output, by data type or by slot type.
        assert_eq!(
            slot_art(Some(DataType::Output), ContainerSlotType::Output, true),
            None
        );
        assert_eq!(slot_art(None, ContainerSlotType::Output, true), None);
        // Its inputs are still drawn.
        assert_eq!(
            slot_art(None, ContainerSlotType::Input, true),
            Some(SlotArt::Normal)
        );
        assert_eq!(
            slot_art(Some(DataType::Output), ContainerSlotType::Output, false),
            Some(SlotArt::Output)
        );
    }

    #[test]
    fn an_ignored_slot_gets_no_element() {
        // `GuiMekanism.java:737-738`: `IGNORED` continues without adding anything.
        assert_eq!(slot_art(None, ContainerSlotType::Ignored, false), None);
        assert_eq!(
            slot_art(None, ContainerSlotType::Validity, false),
            Some(SlotArt::Normal)
        );
        assert_eq!(
            slot_art(None, ContainerSlotType::Power, false),
            Some(SlotArt::Power)
        );
        assert_eq!(
            slot_art(None, ContainerSlotType::Extra, false),
            Some(SlotArt::Normal)
        );
    }

    #[test]
    fn a_window_slot_only_exists_while_its_window_is_the_open_one() {
        use mekanism_menus::selected_window::WindowType;
        let upgrade = SelectedWindowData::of(WindowType::Upgrade);
        let side = SelectedWindowData::of(WindowType::SideConfig);
        let spec = SlotSpec::in_window([152, 8], SlotArt::Normal, upgrade);
        assert!(spec.exists(Some(&upgrade)));
        assert!(!spec.exists(Some(&side)));
        assert!(!spec.exists(None));
        // A slot with no window is always there.
        assert!(SlotSpec::new([8, 8], SlotArt::Normal).exists(None));
    }
}
