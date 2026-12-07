// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The panel each of the seven generator screens opens with (`client/gui`'s constructors).
//!
//! Six of them are `super(container, inv, title)` with `dynamicSlots = true`, which is vanilla's
//! 176 by 166 panel with the catalogue's own slots laid out by the screen. The two turbine screens
//! are wider:
//!
//! ```text
//! GuiIndustrialTurbine   DEFAULT_IMAGE_WIDTH + 14, DEFAULT_IMAGE_HEIGHT,
//!                        inventoryLabelX += 7, inventoryLabelY += 2, titleLabelY -= 1
//! GuiTurbineStats        DEFAULT_IMAGE_WIDTH + 14, DEFAULT_IMAGE_HEIGHT (EmptyTileContainer)
//! ```
//!
//! `turbine_stats` is an `EmptyTileContainer`, so its menu has no player inventory and the screen
//! draws no inventory label; its own lines are drawn at fixed places by
//! [`crate::turbine::turbine_stats`].
//!
//! **The elements are not added here.** Package D4's `ScreenCatalog` builds the panel and mounts the
//! element tree, but it has no seam for a package's elements (`docs/gaps/port-f1c.md`), so the
//! generator screens are registered as panels and the content package adds the elements of
//! [`crate::simple`] and [`crate::turbine`] when it builds its own screen.

use mekanism_screens::screen::registry::{ScreenCatalog, ScreenKind};
use mekanism_screens::screens::{DEFAULT_IMAGE_HEIGHT, DEFAULT_IMAGE_WIDTH, ScreenFrameSpec};

/// How much wider both turbine screens are (`super(..., DEFAULT_IMAGE_WIDTH + 14, ...)`).
pub const TURBINE_EXTRA_WIDTH: i32 = 14;
/// How far `GuiIndustrialTurbine` moves its inventory label right (`inventoryLabelX += 7`).
pub const TURBINE_INVENTORY_X: i32 = 7;
/// How far it moves the label down (`inventoryLabelY += 2`).
pub const TURBINE_INVENTORY_Y: i32 = 2;
/// How far it moves the title up (`titleLabelY -= 1`).
pub const TURBINE_TITLE_Y: i32 = -1;

/// The frame of the five single-block generators' screens: a vanilla panel whose own slots the
/// screen lays out (`dynamicSlots = true`).
pub const GENERATOR_FRAME: ScreenFrameSpec = ScreenFrameSpec::standard().dynamic();

/// `GuiIndustrialTurbine`'s panel.
pub const INDUSTRIAL_TURBINE_FRAME: ScreenFrameSpec = ScreenFrameSpec::sized(
    DEFAULT_IMAGE_WIDTH + TURBINE_EXTRA_WIDTH,
    DEFAULT_IMAGE_HEIGHT,
)
.dynamic()
.title_at([0, TURBINE_TITLE_Y])
.inventory_at([TURBINE_INVENTORY_X, TURBINE_INVENTORY_Y]);

/// `GuiTurbineStats`'s panel: the same width, with no player inventory (`EmptyTileContainer`).
pub const TURBINE_STATS_FRAME: ScreenFrameSpec = ScreenFrameSpec::sized(
    DEFAULT_IMAGE_WIDTH + TURBINE_EXTRA_WIDTH,
    DEFAULT_IMAGE_HEIGHT,
)
.empty();

/// Every screen this package declares, by its menu type's name (`mekanismgenerators:<block>`).
///
/// Seven Java screen classes open eight menus: `GuiSolarGenerator` is registered for both the Solar
/// Generator and the Advanced Solar Generator (`GeneratorsClientRegistration.java:117-118`).
pub const GENERATOR_SCREENS: [(&str, ScreenFrameSpec); 8] = [
    ("bio_generator", GENERATOR_FRAME),
    ("gas_burning_generator", GENERATOR_FRAME),
    ("heat_generator", GENERATOR_FRAME),
    ("solar_generator", GENERATOR_FRAME),
    ("advanced_solar_generator", GENERATOR_FRAME),
    ("wind_generator", GENERATOR_FRAME),
    ("industrial_turbine", INDUSTRIAL_TURBINE_FRAME),
    ("turbine_stats", TURBINE_STATS_FRAME),
];

/// The frame of the screen shown for `menu` (`mekanismgenerators:bio_generator`), if this package
/// declares one.
pub fn frame_of(menu: &str) -> Option<ScreenFrameSpec> {
    let name = menu.strip_prefix("mekanismgenerators:")?;
    GENERATOR_SCREENS
        .iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(_, frame)| *frame)
}

/// The [`ScreenKind`] of the screen shown for `menu`, if this package declares one.
pub fn screen_kind(menu: &str) -> Option<ScreenKind> {
    frame_of(menu).map(|frame| ScreenKind::new(menu.to_owned(), frame.blueprint()))
}

/// Registers every generator screen this package declares on `catalog`
/// (`GeneratorsClientRegistration.registerScreens`).
pub fn register(catalog: &mut ScreenCatalog) {
    for (name, frame) in GENERATOR_SCREENS {
        catalog.insert(ScreenKind::new(
            format!("mekanismgenerators:{name}"),
            frame.blueprint(),
        ));
    }
}
