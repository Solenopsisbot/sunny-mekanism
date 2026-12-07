// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The frames of the screens in this package: panel size, label offsets and whether the screen
//! lays its own slots out.
//!
//! Mekanism's screens pass their size to `GuiMekanism`'s constructor and then adjust the two label
//! positions; the menu type's own offset is the same number (`MekanismContainerTypes`'s
//! `.offset(x, y)` on a positional container), because the client frame and the server's slot
//! geometry are one declaration there. Here the frame is package D4's
//! [`ScreenFrameSpec`](mekanism_screens::screens::ScreenFrameSpec), so a screen in this package is
//! registered exactly like a machine screen.
//!
//! | Java | Java's size |
//! |---|---|
//! | `GuiQIOItemViewer` | `16 + slotsX * 18 + 18` by `43 + slotsY * 18 + 96`, from the client config |
//! | `GuiQIODriveArray` | `DEFAULT_IMAGE_WIDTH` by `DEFAULT_IMAGE_HEIGHT + 40` |
//! | `GuiQIOFilterHandler` | `+ 60` by `+ 74`, inventory label 30 right |
//! | `GuiQIORedstoneAdapter` | `+ 0` by `+ 26` |
//! | `GuiQIOItemFrequencySelect`, `GuiQIOTileFrequencySelect` | `DEFAULT_IMAGE_WIDTH` by `- 11`, title 1 up |
//! | `GuiDictionary` | `+ 0` by `+ 5`, title 1 up, inventory label 2 up |
//! | `GuiPersonalStorageItem` | `+ 0` by `+ 56` |
//! | `GuiPortableTeleporter` | `+ 0` by `+ 6`, title 2 up |
//! | `GuiSeismicReader` | `- 26` by `+ 16` |

use mekanism_config::MekanismConfig;
use mekanism_screens::screen::registry::ScreenKind;
use mekanism_screens::screens::{DEFAULT_IMAGE_HEIGHT, DEFAULT_IMAGE_WIDTH, ScreenFrameSpec};

/// `QIOItemViewerContainer.SLOTS_START_Y`: where the item grid starts.
pub const SLOTS_START_Y: i32 = 43;

/// One screen's menu type and its frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeatureFrame {
    /// The menu type's id (`mekanism:<name>`).
    pub menu: &'static str,
    /// The panel and its labels.
    pub spec: ScreenFrameSpec,
}

/// Every fixed-size screen in this package, by menu type.
///
/// The QIO item viewer's panel is not here: its size comes from the client config's slot
/// counts ([`viewer_frames`]), so it cannot be a `const`.
pub const FEATURE_SCREENS: [FeatureFrame; 12] = [
    // `GuiQIODriveArray`: `DEFAULT_IMAGE_HEIGHT + 40`, `dynamicSlots = true`.
    FeatureFrame {
        menu: "mekanism:qio_drive_array",
        spec: ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH, DEFAULT_IMAGE_HEIGHT + 40).dynamic(),
    },
    // `GuiQIOFilterHandler`: 60 wider, 74 taller, `inventoryLabelX += 30`, `dynamicSlots`.
    FeatureFrame {
        menu: "mekanism:qio_importer",
        spec: ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH + 60, DEFAULT_IMAGE_HEIGHT + 74)
            .dynamic()
            .inventory_at([30, 0]),
    },
    // `GuiQIOExporter`: the same frame as the importer (both extend the handler).
    FeatureFrame {
        menu: "mekanism:qio_exporter",
        spec: ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH + 60, DEFAULT_IMAGE_HEIGHT + 74)
            .dynamic()
            .inventory_at([30, 0]),
    },
    // `GuiQIORedstoneAdapter`: `DEFAULT_IMAGE_HEIGHT + 26`, `dynamicSlots = true`.
    FeatureFrame {
        menu: "mekanism:qio_redstone_adapter",
        spec: ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH, DEFAULT_IMAGE_HEIGHT + 26).dynamic(),
    },
    // `GuiQIOTileFrequencySelect`: `DEFAULT_IMAGE_HEIGHT - 11`, `titleLabelY -= 1`, empty container.
    FeatureFrame {
        menu: "mekanism:qio_frequency_select_tile",
        spec: ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH, DEFAULT_IMAGE_HEIGHT - 11)
            .title_at([0, -1])
            .empty(),
    },
    // `GuiQIOItemFrequencySelect`: the same frame as the tile selector, empty container.
    FeatureFrame {
        menu: "mekanism:qio_frequency_select_item",
        spec: ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH, DEFAULT_IMAGE_HEIGHT - 11)
            .title_at([0, -1])
            .empty(),
    },
    // `GuiDictionary`: `DEFAULT_IMAGE_HEIGHT + 5`, `inventoryLabelY -= 2`, `titleLabelY -= 1`.
    FeatureFrame {
        menu: "mekanism:dictionary",
        spec: ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH, DEFAULT_IMAGE_HEIGHT + 5)
            .dynamic()
            .title_at([0, -1])
            .inventory_at([0, -2]),
    },
    // `GuiPersonalStorageItem`: `DEFAULT_IMAGE_HEIGHT + 56`.
    FeatureFrame {
        menu: "mekanism:personal_storage_item",
        spec: ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH, DEFAULT_IMAGE_HEIGHT + 56).dynamic(),
    },
    // `GuiPortableTeleporter`: `DEFAULT_IMAGE_HEIGHT + 6`, `titleLabelY -= 2`, empty container.
    FeatureFrame {
        menu: "mekanism:portable_teleporter",
        spec: ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH, DEFAULT_IMAGE_HEIGHT + 6)
            .title_at([0, -2])
            .empty(),
    },
    // `GuiSeismicReader`: `DEFAULT_IMAGE_WIDTH - 26` by `DEFAULT_IMAGE_HEIGHT + 16`.
    FeatureFrame {
        menu: "mekanism:seismic_reader",
        spec: ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH - 26, DEFAULT_IMAGE_HEIGHT + 16),
    },
    // `GuiRobitMain`: the default frame, `dynamicSlots = true`, no label offsets.
    FeatureFrame {
        menu: "mekanism:main_robit",
        spec: ScreenFrameSpec::standard().dynamic(),
    },
    // `GuiRobit`: the default frame; `GuiRobitInventory` only moves the inventory label down one
    // and lays its slots out (`dynamicSlots = true`).
    FeatureFrame {
        menu: "mekanism:inventory_robit",
        spec: ScreenFrameSpec::standard().dynamic().inventory_at([0, 1]),
    },
];

/// The Robit's smelting, crafting and repair screens' frames.
///
/// They are separate constants because the smelting and crafting screens host a recipe book
/// (`GuiRobitSmelting`, `GuiRobitCrafting`) and the repair screen does **not** set
/// `dynamicSlots`, which changes the layout the game builds for them.
pub const ROBIT_RECIPE_SCREENS: [FeatureFrame; 2] = [
    // `GuiRobitSmelting`: `inventoryLabelY += 1`, `dynamicSlots = true`.
    FeatureFrame {
        menu: "mekanism:smelting_robit",
        spec: ScreenFrameSpec::standard().dynamic().inventory_at([0, 1]),
    },
    // `GuiRobitCrafting`: the same frame; its slots are the crafting grid's.
    FeatureFrame {
        menu: "mekanism:crafting_robit",
        spec: ScreenFrameSpec::standard().dynamic().inventory_at([0, 1]),
    },
];

/// `GuiRobitRepair`'s frame: `inventoryLabelY += 1`, and no `dynamicSlots`.
pub const ROBIT_REPAIR_SCREEN: FeatureFrame = FeatureFrame {
    menu: "mekanism:repair_robit",
    spec: ScreenFrameSpec::standard().inventory_at([0, 1]),
};

/// The QIO item viewer's width for `slots_x` columns (`GuiQIOItemViewer.calcWidth`): a 16-pixel
/// margin, one 18-pixel cell per column, and an 18-pixel margin.
pub fn viewer_width(slots_x: i32) -> i32 {
    16 + slots_x * 18 + 18
}

/// The QIO item viewer's height for `slots_y` rows (`GuiQIOItemViewer.calcHeight`): the grid's
/// start, one 18-pixel cell per row, and the 96 pixels below it.
pub fn viewer_height(slots_y: i32) -> i32 {
    SLOTS_START_Y + slots_y * 18 + 96
}

/// The QIO item viewer's frame from the client config, `titleLabelY -= 1`,
/// `inventoryLabelY += 1`, `dynamicSlots = true`.
pub fn viewer_frame(slots_x: i32, slots_y: i32) -> ScreenFrameSpec {
    ScreenFrameSpec::sized(viewer_width(slots_x), viewer_height(slots_y))
        .dynamic()
        .title_at([0, -1])
        .inventory_at([0, 1])
}

/// The QIO item viewer's frame with the client config's slot counts.
pub fn configured_viewer_frame() -> ScreenFrameSpec {
    let client = MekanismConfig::client();
    viewer_frame(
        client.qio_item_viewer_slots_x.get_or_default(),
        client.qio_item_viewer_slots_y.get_or_default(),
    )
}

/// The declared screens of this package as [`ScreenKind`]s, for a screen catalog.
///
/// The two QIO dashboards get the viewer's configurable frame ([`configured_viewer_frame`]).
pub fn feature_screens() -> Vec<ScreenKind> {
    let mut screens: Vec<ScreenKind> = FEATURE_SCREENS
        .iter()
        .chain(ROBIT_RECIPE_SCREENS.iter())
        .chain(std::iter::once(&ROBIT_REPAIR_SCREEN))
        .map(|frame| ScreenKind::new(frame.menu, frame.spec.blueprint()))
        .collect();
    let viewer = configured_viewer_frame().blueprint();
    screens.push(ScreenKind::new("mekanism:qio_dashboard", viewer.clone()));
    screens.push(ScreenKind::new("mekanism:portable_qio_dashboard", viewer));
    screens
}

/// The frame declared for `menu`, if it is one of this package's screens.
pub fn feature_screen(menu: &str) -> Option<ScreenFrameSpec> {
    FEATURE_SCREENS
        .iter()
        .chain(ROBIT_RECIPE_SCREENS.iter())
        .chain(std::iter::once(&ROBIT_REPAIR_SCREEN))
        .find(|frame| frame.menu == menu)
        .map(|frame| frame.spec)
        .or_else(|| match menu {
            "mekanism:qio_dashboard" | "mekanism:portable_qio_dashboard" => {
                Some(configured_viewer_frame())
            }
            _ => None,
        })
}

/// The QIO item viewer's drop-down x: `imageWidth - 63` (`GuiQIOItemViewer`'s constructor), which
/// is where the sort drop-down starts.
pub fn viewer_search_dropdown_x(image_width: i32) -> i32 {
    image_width - 63
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_viewer_is_sized_from_its_slot_grid() {
        // `calcWidth` = `16 + slotsX * 18 + 18`; `calcHeight` = `43 + slotsY * 18 + 96`.
        assert_eq!(viewer_width(8), 178);
        assert_eq!(viewer_height(4), 211);
        let frame = viewer_frame(8, 4);
        assert_eq!(frame.width, 178);
        assert_eq!(frame.height, 211);
        // `titleLabelY -= 1`, `inventoryLabelY += 1`: 6 - 1 and `211 - 94 + 1`.
        let blueprint = frame.blueprint();
        assert_eq!(blueprint.title_label, [8, 5]);
        assert_eq!(blueprint.inventory_label, [8, 118]);
        assert!(blueprint.dynamic_slots);
        // The sort drop-down starts 63 pixels before the panel's right edge.
        assert_eq!(viewer_search_dropdown_x(178), 115);
    }

    #[test]
    fn the_filter_handlers_labels_are_thirty_type_pixels_right() {
        // `GuiQIOFilterHandler`: `DEFAULT_IMAGE_WIDTH + 60` by `DEFAULT_IMAGE_HEIGHT + 74`,
        // `inventoryLabelX += 30`.
        let spec = feature_screen("mekanism:qio_exporter").expect("the exporter");
        assert_eq!((spec.width, spec.height), (236, 240));
        let blueprint = spec.blueprint();
        assert_eq!(blueprint.inventory_label, [38, 146]);
        assert_eq!(spec.blueprint().title_label, [8, 6]);
        // The importer shares the handler's frame.
        assert_eq!(
            feature_screen("mekanism:qio_importer"),
            Some(spec),
            "the importer extends the same handler"
        );
    }

    #[test]
    fn the_item_screens_move_their_labels_the_way_their_constructors_do() {
        // `GuiDictionary`: `DEFAULT_IMAGE_HEIGHT + 5`, `inventoryLabelY -= 2`, `titleLabelY -= 1`.
        let dictionary = feature_screen("mekanism:dictionary").expect("the dictionary");
        assert_eq!(dictionary.height, 171);
        let blueprint = dictionary.blueprint();
        assert_eq!(blueprint.title_label, [8, 5]);
        // `171 - 94 - 2` = 75.
        assert_eq!(blueprint.inventory_label, [8, 75]);
        // `GuiPortableTeleporter`: `+ 6` tall, `titleLabelY -= 2`.
        let teleporter = feature_screen("mekanism:portable_teleporter").expect("the teleporter");
        assert_eq!(teleporter.height, 172);
        assert_eq!(teleporter.blueprint().title_label, [8, 4]);
        // `GuiSeismicReader`: `DEFAULT_IMAGE_WIDTH - 26` by `DEFAULT_IMAGE_HEIGHT + 16`.
        let reader = feature_screen("mekanism:seismic_reader").expect("the seismic reader");
        assert_eq!((reader.width, reader.height), (150, 182));
        // The reader has no player inventory of its own to shift: it is a plain frame.
        assert!(!reader.dynamic_slots);
    }

    #[test]
    fn the_robit_screens_are_vanilla_sized_and_only_the_repair_one_keeps_the_games_slots() {
        let inventory = feature_screen("mekanism:inventory_robit").expect("the inventory");
        assert_eq!((inventory.width, inventory.height), (176, 166));
        assert!(inventory.dynamic_slots);
        // `GuiRobitRepair` never sets `dynamicSlots`.
        let repair = feature_screen("mekanism:repair_robit").expect("the repair screen");
        assert!(!repair.dynamic_slots);
        assert_eq!(repair.blueprint().inventory_label, [8, 73]);
    }

    #[test]
    fn every_declared_screen_is_reachable_by_its_menu_name() {
        let screens = feature_screens();
        // 12 fixed + the smelting and crafting robits + the repair one + the two dashboards.
        assert_eq!(screens.len(), 17);
        for kind in &screens {
            assert!(
                feature_screen(&kind.menu).is_some(),
                "{} is not reachable by name",
                kind.menu
            );
            assert!(kind.blueprint.slots.is_empty());
        }
        assert!(feature_screen("mekanism:crusher").is_none());
        assert!(feature_screen("qio_dashboard").is_none());
    }
}
