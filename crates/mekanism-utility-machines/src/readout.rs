// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What the machines that are not progress machines hand package D5a's screens.
//!
//! A machine screen reads a [`MachineReadout`](mekanism_machine_screens::readout::MachineReadout):
//! the energy container, the warning lamps, the active flag, the progress and the energy per tick.
//! The heaters and the vibrator have no recipe, so their readout has no lamps and no progress; the
//! fuelwood heater has no energy buffer at all, which is [`NoEnergy`].
//!
//! **The second half is the client's.** A screen opening has no tile: it has the menu's live data
//! slots (`ElementSources::data`), which the block entity's values reach through the plan the server
//! tracked them with (`docs/gaps/port-w32.md`). [`menu_elements`] builds each of this family's eight
//! screens from that plan — the readout, the heat tab, the tanks and the machine's own elements —
//! and [`menu_slots`] answers the width the menu file declares.

use std::sync::Arc;

use mekanism_api::AutomationType;
use mekanism_api::energy::{EnergyContainer, EnergyTransferError};
use mekanism_gui::element::SharedSource;
use mekanism_machine_screens::oredictionificator;
use mekanism_machine_screens::processing;
use mekanism_machine_screens::readout::{
    BoolSource, IntSource, MachineReadout, TankKind, TankView, menu_values, tracked_tank,
};
use mekanism_machine_screens::simple::{self, HeatReadout};
use mekanism_machines::base::Recipes;
use mekanism_recipes::cache::RecipeError;
use mekanism_screens::screen::MekanismScreen;
use mekanism_screens::screen::registry::{ElementSources, ScreenElements};
use mekanism_tile::menu_data::MenuValues;
use mekanism_tile::prefab::Errors;
use mekanism_tile::state::SharedState;
use mod_api::{BlockPos, Compound, ServerHost, TransactionContext};

use crate::driver::UtilityMachine;

/// An energy container that is always empty and refuses everything: a machine whose block type
/// declares no energy (`TileEntityFuelwoodHeater`) still fills a screen's readout field.
pub struct NoEnergy;

impl EnergyContainer for NoEnergy {
    fn amount_as_long(&self) -> i64 {
        0
    }

    fn capacity_as_long(&self) -> i64 {
        0
    }

    fn set_energy(
        &self,
        _energy: i64,
        _tx: Option<(&mut dyn ServerHost, &TransactionContext)>,
    ) -> Result<(), EnergyTransferError> {
        Ok(())
    }

    fn insert_energy(
        &self,
        _amount: i32,
        _host: &mut dyn ServerHost,
        _tx: &TransactionContext,
        _automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        Ok(0)
    }

    fn extract_energy(
        &self,
        _amount: i32,
        _host: &mut dyn ServerHost,
        _tx: &TransactionContext,
        _automation_type: AutomationType,
    ) -> Result<i32, EnergyTransferError> {
        Ok(0)
    }
}

impl NoEnergy {
    /// The empty container as a machine screen takes it.
    pub fn container() -> Arc<dyn EnergyContainer> {
        Arc::new(Self)
    }
}

/// The lamps a machine without a recipe has: none tracked, so every warning check answers false.
pub fn no_errors() -> Arc<Errors> {
    Arc::new(Errors::new(std::iter::empty()))
}

/// The active flag a screen reads (`tile::getActive`), from the tile's state.
pub fn active_source(state: &SharedState) -> Arc<dyn Fn() -> bool + Send + Sync> {
    let state = state.clone_handle();
    Arc::new(move || state.lock().active.current())
}

/// The energy per tick a screen reads, from a fixed number.
pub fn per_tick_source(per_tick: i32) -> Arc<dyn Fn() -> i32 + Send + Sync> {
    Arc::new(move || per_tick)
}

/// The energy the machine used on its last tick (`tile::getEnergyUsed`), read live.
pub fn used_source(used: Arc<std::sync::atomic::AtomicI32>) -> Arc<dyn Fn() -> i64 + Send + Sync> {
    Arc::new(move || i64::from(used.load(std::sync::atomic::Ordering::Relaxed)))
}

/// A machine without an energy buffer's stored energy, which its save would never carry.
pub const fn no_energy_tag(_tag: &Compound) {}

// ============================================================================================
// The client half: a screen built from the menu's data slots
// ============================================================================================

/// How many menu data slots this family's machine for `menu` tracks (`TrackedList::next_slot`),
/// which is the menu file's `data_slots`.
///
/// The machine is built without a host — a machine's values are its block type's facts, its state
/// and its containers, none of which a host supplies — so both halves of the layout come from the
/// same value (`docs/gaps/port-w32.md`).
pub fn menu_slots(menu: &str) -> Option<i32> {
    Some(
        UtilityMachine::build(menu, [0, 0, 0], 0, Recipes::installed())?
            .menu_plan()
            .width(),
    )
}

/// The elements `menu`'s screen builds (`addGuiElements`), from the menu's tracked values
/// (`ScreenKind::with_elements`' builder).
///
/// `None` for a menu this family does not draw. The builder runs once per opening with the
/// opening's [`ElementSources`], builds the same [`MenuPlan`] the server tracked the values with and
/// hands the machine's screen its readout — [`MachineReadout::from_values`], the heat tab, the
/// tanks — so nothing here reads a tile.
pub fn menu_elements(menu: &str) -> Option<ScreenElements> {
    let machine = UtilityMachine::build(menu, [0, 0, 0], 0, Recipes::installed())?;
    let plan = machine.menu_plan();
    let errors: Vec<RecipeError> = machine.tracked_errors().to_vec();
    let screen = screen_of(machine.block_id())?;
    Some(Arc::new(
        move |model: &mut MekanismScreen, sources: &ElementSources| {
            let values = menu_values(plan.clone(), sources);
            let read = MachineReadout::from_values(&values, errors.iter().copied());
            let pos = position_of(sources);
            match screen {
                Screen::Vibrator => simple::seismic_vibrator(model, &read, pos),
                Screen::FuelwoodHeater => {
                    let heat = heat_readout(&values);
                    let burn = burn_time_source(&values);
                    // Java reads `tile.maxBurnTime` per frame; the screen module takes the value it
                    // had when the screen opened (`docs/gaps/port-w36.md`).
                    let maximum = values.i32_at("max_burn_time");
                    simple::fuelwood_heater(model, &read, &heat, burn, maximum);
                }
                Screen::ResistiveHeater => {
                    let heat = heat_readout(&values);
                    simple::resistive_heater(model, &read, &heat, move |host, usage| {
                        // `GuiTextField`'s `GuiInteraction.ENERGY_USAGE` with the field's number.
                        mekanism_gui::packets::send_gui_interaction(
                            host,
                            pos,
                            mekanism_network::to_server::gui::GuiInteraction::EnergyUsage,
                            usage,
                        );
                    });
                }
                Screen::Liquifier => {
                    let tank =
                        tracked_tank(&values, 0, crate::liquifier::MAX_FLUID, TankKind::Fluid);
                    processing::nutritional_liquifier(model, &read, &tank);
                }
                Screen::PigmentExtractor => {
                    let tank = tracked_tank(
                        &values,
                        0,
                        crate::pigment_extractor::MAX_PIGMENT,
                        TankKind::Chemical,
                    );
                    let colors =
                        processing::pigment_colors(processing::white(), output_color(&tank));
                    processing::pigment_extractor(model, &read, &tank, colors);
                }
                Screen::PigmentMixer => {
                    let left = tracked_tank(
                        &values,
                        0,
                        crate::pigment_mixer::MAX_INPUT_PIGMENT,
                        TankKind::Chemical,
                    );
                    let output = tracked_tank(
                        &values,
                        1,
                        crate::pigment_mixer::MAX_OUTPUT_PIGMENT,
                        TankKind::Chemical,
                    );
                    let right = tracked_tank(
                        &values,
                        2,
                        crate::pigment_mixer::MAX_INPUT_PIGMENT,
                        TankKind::Chemical,
                    );
                    let into_output = output_color(&output);
                    let left_colors = processing::pigment_colors(
                        processing::tank_color(&left),
                        Arc::clone(&into_output),
                    );
                    let right_colors =
                        processing::pigment_colors(processing::tank_color(&right), into_output);
                    processing::pigment_mixer(
                        model,
                        &read,
                        &left,
                        &output,
                        &right,
                        left_colors,
                        right_colors,
                    );
                }
                Screen::PaintingMachine => {
                    let tank = tracked_tank(
                        &values,
                        0,
                        crate::painting_machine::MAX_PIGMENT,
                        TankKind::Chemical,
                    );
                    let colors = processing::pigment_colors(
                        processing::tank_color(&tank),
                        processing::white(),
                    );
                    processing::painting_machine(model, &read, &tank, colors);
                }
                Screen::Oredictionificator => {
                    let did_process = {
                        let values = values.clone();
                        Arc::new(move || values.bool_at("did_process")) as BoolSource
                    };
                    oredictionificator::oredictionificator(
                        model,
                        &read,
                        // `filterManager::count`: the filter list is a `SyncableStreamCodec`
                        // payload and does not travel (`docs/gaps/port-w36.md`).
                        Arc::new(|| 0),
                        Arc::new(|_index| None),
                        did_process,
                        Arc::new(|| false),
                        |_host, _click| false,
                        Box::new(|_host, _id, _index| false),
                        Box::new(|_host, _index| false),
                    );
                }
            }
        },
    ))
}

/// The eight screens this family draws, from the machine's block id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    Vibrator,
    Liquifier,
    Oredictionificator,
    ResistiveHeater,
    FuelwoodHeater,
    PigmentExtractor,
    PigmentMixer,
    PaintingMachine,
}

fn screen_of(block_id: &str) -> Option<Screen> {
    Some(match block_id {
        "mekanism:seismic_vibrator" => Screen::Vibrator,
        "mekanism:nutritional_liquifier" => Screen::Liquifier,
        "mekanism:oredictionificator" => Screen::Oredictionificator,
        "mekanism:resistive_heater" => Screen::ResistiveHeater,
        "mekanism:fuelwood_heater" => Screen::FuelwoodHeater,
        "mekanism:pigment_extractor" => Screen::PigmentExtractor,
        "mekanism:pigment_mixer" => Screen::PigmentMixer,
        "mekanism:painting_machine" => Screen::PaintingMachine,
        _ => return None,
    })
}

/// The block position the opening carries (`MenuScreenOpen::pos`), or the origin for a menu no
/// block opened — a position the server refuses as a machine interaction.
fn position_of(sources: &ElementSources) -> BlockPos {
    sources.pos.map_or_else(
        || BlockPos::new(0, 0, 0),
        |[x, y, z]| BlockPos::new(x, y, z),
    )
}

/// `heatCapacitor.getTemperature()` (`TileEntityMekanism.java:947-953`'s pair) with the two losses
/// (`TileEntityFuelwoodHeater.java:123-124`), all from the menu's slots.
pub fn heat_readout(values: &MenuValues) -> HeatReadout {
    let temperature = values.clone();
    let transfer = values.clone();
    let environment = values.clone();
    HeatReadout::new(Arc::new(move || temperature_of(&temperature))).with_losses(
        Arc::new(move || transfer.f64_at("transfer_loss")),
        Arc::new(move || environment.f64_at("environment_loss")),
    )
}

/// The heat capacitor's temperature: the stored heat over its capacity, and `0` for a capacitor
/// that has reported no capacity yet.
fn temperature_of(values: &MenuValues) -> f64 {
    let capacity = values.heat_capacity();
    if capacity <= 0.0 {
        0.0
    } else {
        values.heat() / capacity
    }
}

/// `burnTime`, read every frame (`GuiFuelwoodHeater`'s flame and its `FUEL` line).
pub fn burn_time_source(values: &MenuValues) -> IntSource {
    let values = values.clone();
    Arc::new(move || values.i32_at("burn_time"))
}

/// A pigment arrow's output colour (`PigmentColorDetails.getColorTo`): the tank's pigment while it
/// holds one, else the recipe's — which the client has no copy of, so white.
fn output_color(tank: &TankView) -> SharedSource<u32> {
    let tank = Arc::clone(tank);
    Arc::new(move || processing::pigment_output_color(&tank(), None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mekanism_gui::element::Element;
    use mekanism_gui::screen::ScreenFrame;
    use mekanism_machine_screens::frames;
    use mekanism_screens::screen::registry::MenuData;
    use mod_api::Text;

    /// A 427 by 240 window with the panel of `menu`'s screen centred in it.
    fn frame_for(menu: &str) -> ScreenFrame {
        let size = frames::frame_of(menu).expect("a declared machine screen");
        ScreenFrame::new(
            (427 - size.width) / 2,
            (240 - size.height) / 2,
            size.width,
            size.height,
            427,
            240,
            0,
        )
    }

    /// The screen of `menu`, with its panel and its two labels and no elements yet.
    fn screen_for(menu: &str) -> MekanismScreen {
        let size = frames::frame_of(menu).expect("a declared machine screen");
        MekanismScreen::new(
            frame_for(menu),
            size.blueprint(),
            Text::literal("Machine"),
            Text::translate("container.inventory", Vec::new()),
        )
    }

    /// The opening's answers with `slots` as the menu's live data (`MenuScreenOpen` + `MenuData`).
    fn sources(menu: &str, slots: Vec<i32>) -> ElementSources {
        let data = MenuData::new();
        data.set(&slots);
        ElementSources {
            window: 1,
            menu: menu.to_owned(),
            block: Some(menu.to_owned()),
            pos: Some([37, 64, -37]),
            backing_slots: 1,
            player_slots: 36,
            data_slots: slots.len(),
            extra: Vec::new(),
            data,
            opening: None,
            payloads: Default::default(),
        }
    }

    /// Every element of `screen`'s tree, in the order the screen added them: its class and its
    /// rectangle in panel coordinates.
    fn elements(screen: &MekanismScreen) -> Vec<(&'static str, [i32; 4])> {
        screen
            .root()
            .state()
            .children()
            .iter()
            .map(|child| {
                let rect = child.rect();
                (
                    child.element_type(),
                    [rect.x, rect.y, rect.width, rect.height],
                )
            })
            .collect()
    }

    /// The data slots the server's list spells out for `menu`, applied in slot order.
    fn slots_of(menu: &str) -> Vec<i32> {
        let machine = UtilityMachine::build(menu, [0, 0, 0], 0, Recipes::installed())
            .expect("a machine of this family");
        let mut list = mekanism_tile::menu_data::TrackedList::new();
        machine.track_container(&mut list);
        let plan = machine.menu_plan();
        let mut slots = vec![0i32; usize::try_from(plan.width()).expect("a positive width")];
        for moved in &list.take_all().data {
            slots[usize::try_from(moved.slot).expect("a positive slot")] = moved.value;
        }
        slots
    }

    /// The screen `menu`'s builder mounts, from the slots the server's list spells out.
    fn built(menu: &str) -> Vec<(&'static str, [i32; 4])> {
        let mut screen = screen_for(menu);
        let sources = sources(menu, slots_of(menu));
        let builder = menu_elements(menu).expect("this family's screen");
        builder(&mut screen, &sources);
        elements(&screen)
    }

    /// `GuiSeismicVibrator`, `GuiFuelwoodHeater` and `GuiResistiveHeater`: the inner screen, the
    /// bar, the energy and heat tabs, the flame, the usage field and the warning tab, each at the
    /// coordinates the Java class names.
    #[test]
    fn the_simple_screens_build_their_elements_from_the_menu_s_slots() {
        assert_eq!(
            built("mekanism:seismic_vibrator"),
            [
                ("inner_screen", [16, 23, 112, 40]),
                ("bar", [164, 15, 6, 17]),
                ("tab", [-26, 137, 26, 26]),
            ]
        );
        // `GuiFuelwoodHeater`: the 80 by 28 inner screen, the 13 by 13 flame, the heat tab at
        // (-26, 109) and `addWarningTab`'s right-edge tab at (176, 109).
        assert_eq!(
            built("mekanism:fuelwood_heater"),
            [
                ("inner_screen", [48, 23, 80, 28]),
                ("progress", [144, 31, 13, 13]),
                ("tab", [-26, 109, 26, 26]),
                ("tab", [176, 109, 26, 26]),
            ]
        );
        // `GuiResistiveHeater`: the 80 by 42 inner screen, the short bar, the energy tab, the heat
        // tab, the 76 by 12 usage field at (50, 51) and the warning tab after it.
        assert_eq!(
            built("mekanism:resistive_heater"),
            [
                ("inner_screen", [48, 23, 80, 42]),
                ("bar", [164, 15, 6, 17]),
                ("tab", [-26, 137, 26, 26]),
                ("tab", [-26, 109, 26, 26]),
                ("text_field", [50, 51, 76, 12]),
                ("tab", [176, 109, 26, 26]),
            ]
        );
    }

    /// `GuiNutritionalLiquifier`, `GuiPigmentExtractor`, `GuiPigmentMixer` and
    /// `GuiPaintingMachine`: the gauges read the tracked tank amounts and the arrows the tracked
    /// progress.
    #[test]
    fn the_processing_screens_build_their_elements_from_the_menu_s_slots() {
        // The liquifier adds its output gauge before the bar (`GuiNutritionalLiquifier`).
        assert_eq!(
            built("mekanism:nutritional_liquifier"),
            [
                ("gauge", [133, 13, 18, 60]),
                ("bar", [115, 75, 54, 6]),
                ("tab", [-26, 137, 26, 26]),
                ("textured", [159, 44, 8, 9]),
                ("progress", [54, 40, 48, 8]),
            ]
        );
        assert_eq!(
            built("mekanism:pigment_extractor"),
            [
                ("bar", [115, 75, 54, 6]),
                ("tab", [-26, 137, 26, 26]),
                ("gauge", [131, 13, 18, 60]),
                ("progress", [64, 40, 48, 8]),
            ]
        );
        assert_eq!(
            built("mekanism:pigment_mixer"),
            [
                ("bar", [115, 75, 54, 6]),
                ("tab", [-26, 137, 26, 26]),
                ("gauge", [25, 13, 18, 60]),
                ("gauge", [79, 4, 18, 60]),
                ("gauge", [133, 13, 18, 60]),
                ("progress", [47, 39, 28, 8]),
                ("progress", [101, 39, 28, 8]),
            ]
        );
        assert_eq!(
            built("mekanism:painting_machine"),
            [
                ("bar", [164, 15, 6, 17]),
                ("tab", [-26, 137, 26, 26]),
                ("gauge", [25, 13, 18, 60]),
                ("progress", [64, 39, 48, 8]),
            ]
        );
    }

    /// `GuiOredictionificator`: the two holders, the scroll bar, the `didProcess` arrow, the
    /// new-filter button and three rows. The list itself is a payload, so the screen has its frame
    /// and no filters in it (`docs/gaps/port-w36.md`).
    #[test]
    fn the_oredictionificator_screen_keeps_its_list_frame() {
        assert_eq!(
            built("mekanism:oredictionificator"),
            [
                ("element_holder", [9, 17, 204, 68]),
                ("element_holder", [9, 85, 204, 22]),
                ("scroll_bar", [213, 17, 14, 90]),
                ("progress", [94, 119, 48, 8]),
                ("translation_button", [10, 86, 202, 20]),
                ("filter_button", [10, 18, 202, 22]),
                ("filter_button", [10, 40, 202, 22]),
                ("filter_button", [10, 62, 202, 22]),
            ]
        );
    }

    /// A menu this family does not draw has no builder, and every menu it does draw declares the
    /// slots its machine tracks.
    #[test]
    fn only_this_family_s_menus_have_a_builder() {
        assert!(menu_elements("mekanism:enrichment_chamber").is_none());
        assert!(menu_slots("mekanism:enrichment_chamber").is_none());
        for menu in [
            "mekanism:seismic_vibrator",
            "mekanism:nutritional_liquifier",
            "mekanism:oredictionificator",
            "mekanism:resistive_heater",
            "mekanism:fuelwood_heater",
            "mekanism:pigment_extractor",
            "mekanism:pigment_mixer",
            "mekanism:painting_machine",
        ] {
            assert!(menu_elements(menu).is_some(), "{menu}");
            assert_eq!(
                menu_slots(menu),
                Some(slots_of(menu).len() as i32),
                "{menu}: the declared width is the list's"
            );
        }
    }
}
