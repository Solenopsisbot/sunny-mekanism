// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The panel each machine screen opens with (`client/gui/machine/*`'s constructors).
//!
//! All thirty screens are `AbstractContainerScreen` subclasses with `dynamicSlots = true`, so their
//! panel is vanilla's 176 by 166 unless their constructor says otherwise, and their own elements
//! place the menu's slots. The four that differ:
//!
//! | Mekanism | Panel |
//! |---|---|
//! | `GuiPRC` | `DEFAULT_IMAGE_HEIGHT + 5` |
//! | `GuiFormulaicAssemblicator` | `DEFAULT_IMAGE_HEIGHT + 64` |
//! | `GuiDigitalMiner` | `DEFAULT_IMAGE_HEIGHT + 76` |
//! | `GuiDigitalMinerConfig` | `GuiFilterHolder`'s: `DEFAULT_IMAGE_WIDTH + 100` by `+ 88` |
//! | `GuiAntiprotonicNucleosynthesizer` | `DEFAULT_IMAGE_WIDTH + 20`, `+ 27` |
//! | `GuiOredictionificator` | `DEFAULT_IMAGE_WIDTH + 60`, `+ 64` |
//! | `GuiLogisticalSorter` | `GuiFilterHolder`'s: `DEFAULT_IMAGE_WIDTH + 100` by `+ 88` |
//! | `GuiFactory` | 34 wider at ULTIMATE tier, 11 taller with a secondary resource bar, 21 taller when sawing |
//!
//! The label offsets are each constructor's own (`titleLabelY -= 2` and friends), and the label
//! boxes — the width a long title or inventory label scrolls in — are each
//! `drawForegroundText`'s `renderTitleTextWithOffset`/`renderInventoryText(end)` argument, which the
//! family modules apply.
//!
//! **The factory is the one screen whose panel is not a constant.** `GuiFactory` reads its tier, so
//! [`factory_frame`] takes the three answers `TileEntityFactory` gives: its process count and
//! whether it is the ultimate tier, whether it has a secondary resource bar, and whether it is a
//! sawing factory. E4's `mekanism-factories` fills them from the factory's own tier and kind. Every
//! other screen's frame is a constant.

use mekanism_screens::screen::registry::{ScreenCatalog, ScreenKind};
use mekanism_screens::screens::{DEFAULT_IMAGE_HEIGHT, DEFAULT_IMAGE_WIDTH, ScreenFrameSpec};

/// `GuiPRC`'s extra height (`DEFAULT_IMAGE_HEIGHT + 5`).
pub const PRC_EXTRA_HEIGHT: i32 = 5;
/// `GuiFormulaicAssemblicator`'s extra height.
pub const FORMULAIC_ASSEMBLICATOR_EXTRA_HEIGHT: i32 = 64;
/// `GuiDigitalMiner`'s extra height.
pub const DIGITAL_MINER_EXTRA_HEIGHT: i32 = 76;
/// `GuiAntiprotonicNucleosynthesizer`'s extra width.
pub const NUCLEOSYNTHESIZER_EXTRA_WIDTH: i32 = 20;
/// `GuiAntiprotonicNucleosynthesizer`'s extra height.
pub const NUCLEOSYNTHESIZER_EXTRA_HEIGHT: i32 = 27;
/// `GuiOredictionificator`'s extra width.
pub const OREDICTIONIFICATOR_EXTRA_WIDTH: i32 = 60;
/// `GuiOredictionificator`'s extra height and `inventoryLabelX` shift.
pub const OREDICTIONIFICATOR_EXTRA_HEIGHT: i32 = 64;
/// The width `GuiOredictionificator` moves its inventory label right.
pub const OREDICTIONIFICATOR_INVENTORY_X: i32 = 30;
/// `GuiFilterHolder`'s extra width, which `GuiDigitalMinerConfig` inherits.
pub const FILTER_HOLDER_EXTRA_WIDTH: i32 = 100;
/// `GuiFilterHolder`'s extra height.
pub const FILTER_HOLDER_EXTRA_HEIGHT: i32 = 88;
/// The width `GuiFilterHolder` moves its inventory label right.
pub const FILTER_HOLDER_INVENTORY_X: i32 = 50;
/// How much wider an ULTIMATE factory's panel is (`GuiFactory`'s `imageWidth += 34`).
pub const FACTORY_ULTIMATE_EXTRA_WIDTH: i32 = 34;
/// How much taller a factory with a secondary resource bar is.
pub const FACTORY_SECONDARY_EXTRA_HEIGHT: i32 = 11;
/// How much taller a sawing factory is.
pub const FACTORY_SAWING_EXTRA_HEIGHT: i32 = 21;
/// The `inventoryLabelX` shift of an ULTIMATE factory's panel.
pub const FACTORY_ULTIMATE_INVENTORY_X: i32 = 18;

/// What `GuiFactory`'s constructor reads from its machine (E4's `TileEntityFactory`).
///
/// E4's [`mekanism-factories`] fills it from a [`mekanism_blocks::content::blocktype::FactoryTier`]
/// and the factory kind: `tier` is the tier's ordinal (BASIC, ADVANCED, ELITE, ULTIMATE), whose
/// `processes` is 3, 5, 7 and 9; `secondary_resource_bar` is `hasSecondaryResourceBar()` and
/// `sawing` is `instanceof TileEntitySawingFactory`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FactoryLayout {
    /// The tier's ordinal: 0 BASIC, 1 ADVANCED, 2 ELITE, 3 ULTIMATE.
    pub tier: usize,
    /// `tile.hasSecondaryResourceBar()`: whether the chemical bar and dump button are drawn.
    pub secondary_resource_bar: bool,
    /// `tile instanceof TileEntitySawingFactory`.
    pub sawing: bool,
}

impl FactoryLayout {
    /// The BASIC tier, no secondary bar, not sawing.
    pub const fn basic() -> Self {
        Self {
            tier: 0,
            secondary_resource_bar: false,
            sawing: false,
        }
    }

    /// The ELITE tier.
    pub const fn elite() -> Self {
        Self {
            tier: 2,
            secondary_resource_bar: false,
            sawing: false,
        }
    }

    /// The ULTIMATE tier.
    pub const fn ultimate() -> Self {
        Self {
            tier: 3,
            secondary_resource_bar: false,
            sawing: false,
        }
    }

    /// `FactoryTier.processes`: 3, 5, 7 or 9.
    pub const fn processes(&self) -> i32 {
        match self.tier {
            0 => 3,
            1 => 5,
            2 => 7,
            _ => 9,
        }
    }

    /// Whether the machine is the ultimate tier (`tier == FactoryTier.ULTIMATE`).
    pub const fn is_ultimate(&self) -> bool {
        self.tier == 3
    }

    /// The panel's width (`imageWidth`).
    pub const fn width(&self) -> i32 {
        if self.is_ultimate() {
            DEFAULT_IMAGE_WIDTH + FACTORY_ULTIMATE_EXTRA_WIDTH
        } else {
            DEFAULT_IMAGE_WIDTH
        }
    }

    /// The panel's height (`imageHeight`).
    pub const fn height(&self) -> i32 {
        if self.secondary_resource_bar {
            DEFAULT_IMAGE_HEIGHT + FACTORY_SECONDARY_EXTRA_HEIGHT
        } else if self.sawing {
            DEFAULT_IMAGE_HEIGHT + FACTORY_SAWING_EXTRA_HEIGHT
        } else {
            DEFAULT_IMAGE_HEIGHT
        }
    }

    /// How far the inventory label moves right (`GuiFactory`'s `inventoryLabelX += 18` at ULTIMATE).
    pub const fn inventory_x(&self) -> i32 {
        if self.is_ultimate() {
            FACTORY_ULTIMATE_INVENTORY_X
        } else {
            0
        }
    }

    /// How far the inventory label moves down: 2 with a secondary resource bar or sawing, else 3
    /// (`GuiFactory`'s constructor).
    pub const fn inventory_y(&self) -> i32 {
        if self.secondary_resource_bar || self.sawing {
            2
        } else {
            3
        }
    }

    /// Where the first progress arrow's column starts (`baseX`): 55, 35, 29 or 27 by tier.
    pub const fn base_x(&self) -> i32 {
        match self.tier {
            0 => 55,
            1 => 35,
            2 => 29,
            _ => 27,
        }
    }

    /// How far apart two progress arrows are (`baseXMult`): 38, 26 or 19 by tier.
    pub const fn base_x_mult(&self) -> i32 {
        match self.tier {
            0 => 38,
            1 => 26,
            _ => 19,
        }
    }

    /// The width of the power bar's column (`imageWidth - 12`).
    pub const fn power_bar_x(&self) -> i32 {
        self.width() - 12
    }

    /// The power bar's height: 73 for a sawing factory, else 52.
    pub const fn power_bar_height(&self) -> i32 {
        if self.sawing { 73 } else { 52 }
    }

    /// The chemical bar's width: 172 at ULTIMATE, else 138.
    pub const fn secondary_bar_width(&self) -> i32 {
        if self.is_ultimate() { 172 } else { 138 }
    }

    /// The dump button's x: 182 at ULTIMATE, else 148.
    pub const fn dump_button_x(&self) -> i32 {
        if self.is_ultimate() { 182 } else { 148 }
    }

    /// The frame this factory's screen opens with.
    pub fn frame(&self) -> ScreenFrameSpec {
        ScreenFrameSpec::sized(self.width(), self.height())
            .title_at([0, -2])
            .inventory_at([self.inventory_x(), self.inventory_y()])
            .dynamic()
    }
}

/// What `GuiFactory` draws per process: one arrow's fill and one warning (`getScaledProgress(1, i)`
/// and `getWarningCheck(INPUT_DOESNT_PRODUCE_OUTPUT, i)`).
///
/// The arrows are the only part of the screen that is not shared, because each process has its own
/// cache: E4's factory supplies one entry per process, so a process whose input cannot produce its
/// output warns on its own arrow.
#[derive(Clone, Default)]
pub struct FactoryProcesses {
    /// One arrow's fill, in process order.
    pub progress: Vec<crate::readout::ProgressSource>,
    /// One arrow's warning, in process order.
    pub warnings: Vec<mekanism_inventory::warning::WarningSupplier>,
}

impl FactoryProcesses {
    /// `count` processes that report no progress and warn on nothing (a screen with no machine).
    pub fn empty(count: usize) -> Self {
        Self {
            progress: (0..count)
                .map(|_| std::sync::Arc::new(|| 0.0f32) as crate::readout::ProgressSource)
                .collect(),
            warnings: (0..count)
                .map(|_| {
                    std::sync::Arc::new(|| false) as mekanism_inventory::warning::WarningSupplier
                })
                .collect(),
        }
    }
}

/// `GuiFactory`'s frame for a machine with `layout`.
pub fn factory_frame(layout: &FactoryLayout) -> ScreenFrameSpec {
    layout.frame()
}

/// Every machine screen's frame, by its menu type's name (`mekanism:<block name>`).
///
/// Thirty-one Java screens open thirty-five menus, because `GuiElectricMachine` is shared by three
/// machines and `GuiAdvancedElectricMachine` by three more. The factory is the one screen missing
/// from the table: its panel follows its tier, so it is not a constant ([`factory_frame`]).
pub const MACHINE_SCREENS: [(&str, ScreenFrameSpec); 34] = [
    // `GuiElectricMachine`: three machines share it (`registerElectricScreen`).
    ("enrichment_chamber", MACHINE_ELECTRIC),
    ("energized_smelter", MACHINE_ELECTRIC),
    ("crusher", MACHINE_ELECTRIC),
    // `GuiAdvancedElectricMachine`: three machines share it (`registerAdvancedElectricScreen`).
    ("chemical_injection_chamber", MACHINE_ELECTRIC),
    ("osmium_compressor", MACHINE_ELECTRIC),
    ("purification_chamber", MACHINE_ELECTRIC),
    ("combiner", MACHINE_ELECTRIC),
    // `GuiPrecisionSawmill`: a standard panel, its own wide output slot, output art skipped.
    ("precision_sawmill", MACHINE_SAWMILL),
    // `GuiSolarNeutronActivator`: `inventoryLabelY += 2`, `titleLabelY -= 2`.
    (
        "solar_neutron_activator",
        ScreenFrameSpec::standard()
            .dynamic()
            .title_at([0, -2])
            .inventory_at([0, 2]),
    ),
    // `GuiChemicalOxidizer`: `titleLabelY -= 1`.
    (
        "chemical_oxidizer",
        ScreenFrameSpec::standard().dynamic().title_at([0, -1]),
    ),
    // `GuiChemicalInfuser`: `inventoryLabelY += 2`, `titleLabelY -= 1`.
    (
        "chemical_infuser",
        ScreenFrameSpec::standard()
            .dynamic()
            .title_at([0, -1])
            .inventory_at([0, 2]),
    ),
    // `GuiChemicalWasher`: `titleLabelY -= 2`.
    (
        "chemical_washer",
        ScreenFrameSpec::standard().dynamic().title_at([0, -2]),
    ),
    // `GuiChemicalDissolutionChamber`: `titleLabelY -= 2`.
    (
        "chemical_dissolution_chamber",
        ScreenFrameSpec::standard().dynamic().title_at([0, -2]),
    ),
    // `GuiChemicalCrystallizer`: `titleLabelY -= 2`.
    (
        "chemical_crystallizer",
        ScreenFrameSpec::standard().dynamic().title_at([0, -2]),
    ),
    // `GuiIsotopicCentrifuge`: `inventoryLabelY += 2`, `titleLabelY -= 2`.
    (
        "isotopic_centrifuge",
        ScreenFrameSpec::standard()
            .dynamic()
            .title_at([0, -2])
            .inventory_at([0, 2]),
    ),
    // `GuiPRC`: 5 taller.
    (
        "pressurized_reaction_chamber",
        ScreenFrameSpec::sized(DEFAULT_IMAGE_WIDTH, DEFAULT_IMAGE_HEIGHT + PRC_EXTRA_HEIGHT)
            .dynamic(),
    ),
    // `GuiElectrolyticSeparator`: a standard panel.
    ("electrolytic_separator", MACHINE_ELECTRIC),
    // `GuiMetallurgicInfuser`: a standard panel.
    ("metallurgic_infuser", MACHINE_ELECTRIC),
    // `GuiPaintingMachine`: `titleLabelY -= 2`, `inventoryLabelY += 2`.
    (
        "painting_machine",
        ScreenFrameSpec::standard()
            .dynamic()
            .title_at([0, -2])
            .inventory_at([0, 2]),
    ),
    // `GuiPigmentExtractor`: a standard panel.
    ("pigment_extractor", MACHINE_ELECTRIC),
    // `GuiPigmentMixer`: `inventoryLabelY += 2`, `titleLabelY -= 1`.
    (
        "pigment_mixer",
        ScreenFrameSpec::standard()
            .dynamic()
            .title_at([0, -1])
            .inventory_at([0, 2]),
    ),
    // `GuiNutritionalLiquifier`: a standard panel.
    ("nutritional_liquifier", MACHINE_ELECTRIC),
    // `GuiSeismicVibrator`: a standard panel.
    ("seismic_vibrator", MACHINE_ELECTRIC),
    // `GuiFuelwoodHeater`: a standard panel.
    ("fuelwood_heater", MACHINE_ELECTRIC),
    // `GuiResistiveHeater`: `inventoryLabelY += 2`.
    (
        "resistive_heater",
        ScreenFrameSpec::standard().dynamic().inventory_at([0, 2]),
    ),
    // `GuiElectricPump`: `titleLabelY -= 1`, `inventoryLabelY += 2`.
    (
        "electric_pump",
        ScreenFrameSpec::standard()
            .dynamic()
            .title_at([0, -1])
            .inventory_at([0, 2]),
    ),
    // `GuiFluidicPlenisher`: `titleLabelY -= 1`, `inventoryLabelY += 2`.
    (
        "fluidic_plenisher",
        ScreenFrameSpec::standard()
            .dynamic()
            .title_at([0, -1])
            .inventory_at([0, 2]),
    ),
    // `GuiRotaryCondensentrator`: `titleLabelY -= 2`.
    (
        "rotary_condensentrator",
        ScreenFrameSpec::standard().dynamic().title_at([0, -2]),
    ),
    // `GuiAntiprotonicNucleosynthesizer`: 20 wider, 27 taller, `inventoryLabelY += 1`.
    (
        "antiprotonic_nucleosynthesizer",
        ScreenFrameSpec::sized(
            DEFAULT_IMAGE_WIDTH + NUCLEOSYNTHESIZER_EXTRA_WIDTH,
            DEFAULT_IMAGE_HEIGHT + NUCLEOSYNTHESIZER_EXTRA_HEIGHT,
        )
        .dynamic()
        .inventory_at([0, 1]),
    ),
    // `GuiFormulaicAssemblicator`: 64 taller.
    (
        "formulaic_assemblicator",
        ScreenFrameSpec::sized(
            DEFAULT_IMAGE_WIDTH,
            DEFAULT_IMAGE_HEIGHT + FORMULAIC_ASSEMBLICATOR_EXTRA_HEIGHT,
        )
        .dynamic(),
    ),
    // `GuiDigitalMiner`: 76 taller.
    (
        "digital_miner",
        ScreenFrameSpec::sized(
            DEFAULT_IMAGE_WIDTH,
            DEFAULT_IMAGE_HEIGHT + DIGITAL_MINER_EXTRA_HEIGHT,
        )
        .dynamic(),
    ),
    // `GuiDigitalMinerConfig`: `GuiFilterHolder`'s panel, `inventoryLabelX += 50`.
    (
        "digital_miner_config",
        ScreenFrameSpec::sized(
            DEFAULT_IMAGE_WIDTH + FILTER_HOLDER_EXTRA_WIDTH,
            DEFAULT_IMAGE_HEIGHT + FILTER_HOLDER_EXTRA_HEIGHT,
        )
        .dynamic()
        .inventory_at([FILTER_HOLDER_INVENTORY_X, 0]),
    ),
    // `GuiOredictionificator`: 60 wider, 64 taller, `inventoryLabelX += 30`.
    (
        "oredictionificator",
        ScreenFrameSpec::sized(
            DEFAULT_IMAGE_WIDTH + OREDICTIONIFICATOR_EXTRA_WIDTH,
            DEFAULT_IMAGE_HEIGHT + OREDICTIONIFICATOR_EXTRA_HEIGHT,
        )
        .dynamic()
        .inventory_at([OREDICTIONIFICATOR_INVENTORY_X, 0]),
    ),
    // `GuiLogisticalSorter`: `GuiFilterHolder`'s panel, 100 wider and 88 taller, with its
    // inventory label 50 to the right (`GuiFilterHolder.java:31-35`).
    (
        "logistical_sorter",
        ScreenFrameSpec::sized(
            DEFAULT_IMAGE_WIDTH + FILTER_HOLDER_EXTRA_WIDTH,
            DEFAULT_IMAGE_HEIGHT + FILTER_HOLDER_EXTRA_HEIGHT,
        )
        .dynamic()
        .inventory_at([FILTER_HOLDER_INVENTORY_X, 0]),
    ),
];

/// The standard machine panel: 176 by 166, no label offsets, laying its own slots out
/// (`GuiMekanismTile`'s constructor with `dynamicSlots = true`).
pub const MACHINE_ELECTRIC: ScreenFrameSpec = ScreenFrameSpec::standard().dynamic();

/// `GuiPrecisionSawmill`'s panel: the standard one, with the screen drawing its own output slots
/// (`skipOutputSlotRender()`), which is a blueprint flag and not a frame one — see
/// [`mekanism_screens::screen::Blueprint::skip_output_slots`].
pub const MACHINE_SAWMILL: ScreenFrameSpec = ScreenFrameSpec::standard().dynamic();

/// The frame of the screen shown for `menu` (`mekanism:<name>`), the factory aside.
pub fn frame_of(menu: &str) -> Option<ScreenFrameSpec> {
    let name = menu.strip_prefix("mekanism:")?;
    MACHINE_SCREENS
        .iter()
        .find(|(candidate, _)| *candidate == name)
        .map(|(_, frame)| *frame)
}

/// The [`ScreenKind`] of the screen shown for `menu`, if this package declares one.
///
/// A factory's panel depends on its machine, so `mekanism:factory` is the caller's
/// ([`factory_kind`]).
pub fn screen_kind(menu: &str) -> Option<ScreenKind> {
    frame_of(menu).map(|frame| ScreenKind::new(menu.to_owned(), frame.blueprint()))
}

/// The [`ScreenKind`] of a factory's screen, whose panel follows its tier.
pub fn factory_kind(layout: &FactoryLayout) -> ScreenKind {
    ScreenKind::new("mekanism:factory", factory_frame(layout).blueprint())
}

/// Registers every machine screen this package declares, the factory aside, on `catalog`.
///
/// **The elements are not added here.** `ScreenCatalog`'s factory builds the panel and mounts the
/// element tree (package D4's `open_screen`), but it has no seam for a package's elements — the
/// machine package must add them when it builds its own screen (`docs/gaps/port-d5a.md`). Until
/// then a registered screen opens its panel and its tabs, which is what package D4 gives it.
pub fn register(catalog: &mut ScreenCatalog) {
    for (name, frame) in MACHINE_SCREENS {
        catalog.insert(ScreenKind::new(
            format!("mekanism:{name}"),
            frame.blueprint(),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_machine_screen_declares_javas_panel_size() {
        // Each number is `Gui<T>Screen`'s `super(container, inv, title[, width, height])` call.
        for (menu, frame) in MACHINE_SCREENS {
            let expected = match menu {
                "pressurized_reaction_chamber" => (176, 171),
                "antiprotonic_nucleosynthesizer" => (196, 193),
                "formulaic_assemblicator" => (176, 230),
                "digital_miner" => (176, 242),
                "digital_miner_config" => (276, 254),
                "logistical_sorter" => (276, 254),
                "oredictionificator" => (236, 230),
                _ => (176, 166),
            };
            assert_eq!(
                (frame.width, frame.height),
                expected,
                "{menu}'s panel is not its constructor's"
            );
            // Every machine screen lays its own slots out (`dynamicSlots = true`).
            assert!(frame.dynamic_slots, "{menu} does not place its own slots");
            assert!(!frame.empty, "{menu} shows a player inventory");
        }
    }

    #[test]
    fn the_labels_are_where_each_constructor_moved_them() {
        // `GuiChemicalInfuser`: `inventoryLabelY += 2`, `titleLabelY -= 1`, so 6 - 1 and 72 + 2.
        let infuser = frame_of("mekanism:chemical_infuser").unwrap().blueprint();
        assert_eq!(infuser.title_label, [8, 5]);
        assert_eq!(infuser.inventory_label, [8, 74]);
        // `GuiIsotopicCentrifuge`/`GuiSolarNeutronActivator`/`GuiPaintingMachine`: `titleLabelY -= 2`,
        // `inventoryLabelY += 2`.
        let centrifuge = frame_of("mekanism:isotopic_centrifuge")
            .unwrap()
            .blueprint();
        assert_eq!(centrifuge.title_label, [8, 4]);
        assert_eq!(centrifuge.inventory_label, [8, 74]);
        // `GuiDigitalMinerConfig`: `GuiFilterHolder`'s `inventoryLabelX += 50` on a 254-tall panel.
        let miner_config = frame_of("mekanism:digital_miner_config")
            .unwrap()
            .blueprint();
        assert_eq!(miner_config.inventory_label, [58, 160]);
        // `GuiOredictionificator`: `inventoryLabelX += 30` on a 230-tall panel.
        let oredictionificator = frame_of("mekanism:oredictionificator").unwrap().blueprint();
        assert_eq!(oredictionificator.inventory_label, [38, 136]);
        // `GuiAntiprotonicNucleosynthesizer`: `inventoryLabelY += 1` on a 193-tall panel.
        let nucleosynthesis = frame_of("mekanism:antiprotonic_nucleosynthesizer")
            .unwrap()
            .blueprint();
        assert_eq!(nucleosynthesis.inventory_label, [8, 100]);
    }

    #[test]
    fn each_menu_name_belongs_to_one_screen() {
        let mut names: Vec<&str> = MACHINE_SCREENS.iter().map(|(name, _)| *name).collect();
        names.sort_unstable();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count, "a menu name is declared twice");
        // The three `GuiElectricMachine` machines and the three
        // `GuiAdvancedElectricMachine` ones each share a screen.
        assert!(frame_of("mekanism:enrichment_chamber").is_some());
        // `GuiLogisticalSorter`: `GuiFilterHolder`'s `inventoryLabelX += 50` on a 254-tall panel.
        let sorter = frame_of("mekanism:logistical_sorter").unwrap().blueprint();
        assert_eq!(sorter.inventory_label, [58, 160]);
        // A name without the namespace is not a menu type, and unknown machines have no screen.
        assert!(frame_of("enrichment_chamber").is_none());
        assert!(frame_of("mekanism:nucleosynthesis_reactor").is_none());
    }

    #[test]
    fn a_factorys_panel_follows_its_tier_and_its_bars() {
        // `GuiFactory`: `imageWidth += 34` at ULTIMATE; `imageHeight += 11` with a secondary
        // resource bar, `+ 21` when sawing; `inventoryLabelY += 2` for either, else `+= 3`;
        // `inventoryLabelX += 18` at ULTIMATE; `titleLabelY -= 2`.
        let basic = FactoryLayout::basic();
        assert_eq!((basic.width(), basic.height()), (176, 166));
        let basic_frame = factory_frame(&basic).blueprint();
        assert_eq!(basic_frame.title_label, [8, 4]);
        // `166 - 94 + 3` = 75.
        assert_eq!(basic_frame.inventory_label, [8, 75]);

        let ultimate = FactoryLayout::ultimate();
        assert_eq!((ultimate.width(), ultimate.height()), (210, 166));
        assert_eq!(
            factory_frame(&ultimate).blueprint().inventory_label,
            [26, 75]
        );

        let enriched = FactoryLayout {
            secondary_resource_bar: true,
            ..FactoryLayout::basic()
        };
        assert_eq!(enriched.height(), 177);
        // `177 - 94 + 2` = 85.
        assert_eq!(
            factory_frame(&enriched).blueprint().inventory_label,
            [8, 85]
        );
        let sawing = FactoryLayout {
            sawing: true,
            ..FactoryLayout::basic()
        };
        assert_eq!(sawing.height(), 187);
        assert_eq!(sawing.power_bar_height(), 73);
        assert_eq!(basic.power_bar_height(), 52);
        // The bar's column is the panel's width less 12, and the progress columns are the tier's.
        assert_eq!(ultimate.power_bar_x(), 198);
        assert_eq!(basic.secondary_bar_width(), 138);
        assert_eq!(ultimate.secondary_bar_width(), 172);
        assert_eq!(basic.dump_button_x(), 148);
        assert_eq!(ultimate.dump_button_x(), 182);
        // The four tiers' process counts and their two progress columns.
        assert_eq!(
            [
                FactoryLayout::basic().processes(),
                FactoryLayout { tier: 1, ..basic }.processes(),
                FactoryLayout::elite().processes(),
                FactoryLayout::ultimate().processes()
            ],
            [3, 5, 7, 9]
        );
        assert_eq!(
            [
                FactoryLayout::basic().base_x(),
                FactoryLayout { tier: 1, ..basic }.base_x(),
                FactoryLayout::elite().base_x(),
                FactoryLayout::ultimate().base_x()
            ],
            [55, 35, 29, 27]
        );
        assert_eq!(
            [
                FactoryLayout::basic().base_x_mult(),
                FactoryLayout { tier: 1, ..basic }.base_x_mult(),
                FactoryLayout::elite().base_x_mult(),
                FactoryLayout::ultimate().base_x_mult()
            ],
            [38, 26, 19, 19]
        );
        // `GuiFactory` reads the tier once; every other answer follows from it.
        assert!(FactoryLayout::ultimate().is_ultimate());
        assert!(!FactoryLayout::elite().is_ultimate());
    }

    #[test]
    fn the_catalog_gets_one_screen_per_menu() {
        let mut catalog = ScreenCatalog::new();
        register(&mut catalog);
        assert_eq!(catalog.kinds().len(), MACHINE_SCREENS.len());
        let chamber = catalog.kind("mekanism:enrichment_chamber").unwrap();
        assert_eq!(chamber.blueprint.width, 176);
        assert!(chamber.blueprint.dynamic_slots);
        // The factory is the caller's, because its panel is not a constant.
        assert!(catalog.kind("mekanism:factory").is_none());
        let factory = factory_kind(&FactoryLayout::ultimate());
        assert_eq!(factory.blueprint.width, 210);
    }
}
