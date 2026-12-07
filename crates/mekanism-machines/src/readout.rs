// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What package D5a's machine screens read from these machines.
//!
//! D5a's screens take a [`MachineReadout`] instead of a tile, because package E did not exist when
//! it was written, and marked the gap `LATER(E1)` in `crates/mekanism-machine-screens/PORTING.md`.
//! This module is that wiring: the five suppliers a screen asks for, over this crate's
//! [`Machine`].
//!
//! | Java | Here |
//! |---|---|
//! | `tile.energyContainer()` | the machine's `MachineEnergyContainer` |
//! | `tile.getWarningCheck(error)` | C3's `Errors::warning_check` |
//! | `tile::getActive` | the tile state's `active.current()` |
//! | `tile.getScaledProgress()` | the saved counter over the live ticks |
//! | `tile.energyContainer().getEnergyPerTick()` | the energy container's per-tick rate |
//!
//! `getEnergyUsed`/`usedEnergy` (the energy tab's other constructor) is not written: every screen of
//! these seven machines builds its energy tab from `getActive` and the energy per tick
//! (`GuiEnergyTab(gui, container, tile::getActive)`), so [`MachineReadout::energy_used`] stays
//! `None` and the readout answers the same line Java does.
//!
//! The progress counter is the tile state's `progress`, which the machine's own tick copies from
//! the cache's live counter (`ProgressMonitor::persist`) before the frame is drawn — the same value
//! Java's `getSavedOperatingTicks` reports.
//!
//! # The same readout on a client with no tile
//!
//! A screen opened on a client has no machine behind it: it has the menu's data slots
//! (`MenuData`, `docs/gaps/port-w22.md`'s `data_slots` row) and nothing else. [`menu_shape`] states
//! once what each of E1's seven machines tracks, [`menu_plan`] lays its values out from each one's
//! width, [`menu_readout`] decodes them, and [`screen_elements`] is the `addGuiElements` builder a
//! registration hands `ScreenKind::with_elements`.
//!
//! The server's half is the same layout: [`Machine::track_container`] tracks the values the
//! machine's own pieces give it, and the round-trip tests beside these functions check that the
//! machine each constructor builds lays its plan out exactly as [`menu_plan`] does.

use std::sync::Arc;

use mekanism_machine_screens::electric;
use mekanism_machine_screens::processing;
use mekanism_machine_screens::readout::{MachineReadout, TankKind, menu_values, tracked_tank};
use mekanism_recipes::cache::RecipeError;
use mekanism_screens::screen::MekanismScreen;
use mekanism_screens::screen::registry::{ElementSources, ScreenElements};
use mekanism_tile::menu_data::{MenuPlan, MenuShape};
use mod_api::BlockPos;

use crate::advanced::ADVANCED_ELECTRIC_ERRORS;
use crate::advanced::MAX_GAS;
use crate::base::Machine;
use crate::combiner::COMBINER_ERRORS;
use crate::electric::ELECTRIC_ERRORS;
use crate::infuser::INFUSER_ERRORS;
use crate::infuser::MAX_INFUSE;
use crate::sawmill::NOT_ENOUGH_SPACE_SECONDARY_OUTPUT;
use crate::sawmill::SAWMILL_ERRORS;

/// The screen readout of `machine`, with its tanks and modes left to the screen's own arguments.
pub fn machine_readout(machine: &Machine) -> MachineReadout {
    let energy = machine.energy_container();
    let progress_state = machine.state.clone_handle();
    let active_state = machine.state.clone_handle();
    let ticks = Arc::clone(&machine.ticks);
    let rates = machine.energy.clone();
    MachineReadout::new(
        energy,
        Arc::clone(&machine.errors),
        Arc::new(move || active_state.lock().active.current()),
        Arc::new(move || {
            let progress = progress_state.lock().progress;
            progress as f32 / ticks.ticks_required().max(1) as f32
        }),
        Arc::new(move || rates.energy_per_tick()),
    )
}

// ============================================================================================
// The client's half: a screen built from the menu's tracked values
// ============================================================================================

/// The values each of E1's seven menus tracks, as a [`MenuShape`]: what the machine has, stated
/// once for both halves of the layout.
///
/// `TileEntityMekanism.addContainerTrackers` (`TileEntityMekanism.java:925-968`) walks the redstone
/// set, the tanks and the energy container, then `TileEntityRecipeMachine
/// .java:172-178` adds the tracked errors with `hasXpContainment` and
/// `TileEntityProgressMachine.java:80-84` the progress pair. The port also tracks `getActive`,
/// because a client holds no copy of the machine (`mekanism_tile::menu_data`'s module doc).
///
/// The error lists are the machine's own `TRACKED_ERROR_TYPES` and the tank count is what its
/// `getInitialChemicalTanks` adds — the two pieces the seven differ in.
pub fn menu_shape(menu: &str) -> Option<MenuShape> {
    let (errors, chemical_tanks) = errors_and_tanks(menu)?;
    Some(MenuShape {
        // Every machine block carries `AttributeRedstone`, an upgrade-support tag and an active
        // state (`MekanismBlockTypes`' `MachineBuilder` rows).
        redstone: true,
        chemical_tanks,
        energy: Some(true),
        last_energy_received: true,
        errors: errors.len(),
        xp_containment: true,
        progress: true,
        active: true,
        ..MenuShape::default()
    })
}

/// The tracked errors and the chemical-tank count `menu`'s machine has — the two pieces the seven
/// differ in, from which both halves of the layout come.
pub(crate) fn errors_and_tanks(menu: &str) -> Option<(&'static [RecipeError], usize)> {
    let shape: (&'static [RecipeError], usize) = match menu {
        // `TileEntityElectricMachine.TRACKED_ERROR_TYPES`, no chemical tank.
        "mekanism:enrichment_chamber" | "mekanism:crusher" | "mekanism:energized_smelter" => {
            (&ELECTRIC_ERRORS, 0)
        }
        // `TileEntityAdvancedElectricMachine`: one `chemicalTank` (`MAX_GAS` units).
        "mekanism:osmium_compressor" => (&ADVANCED_ELECTRIC_ERRORS, 1),
        "mekanism:precision_sawmill" => (&SAWMILL_ERRORS, 0),
        "mekanism:combiner" => (&COMBINER_ERRORS, 0),
        // `TileEntityMetallurgicInfuser`: one `infusionTank` (`MAX_INFUSE` units).
        "mekanism:metallurgic_infuser" => (&INFUSER_ERRORS, 1),
        _ => return None,
    };
    Some(shape)
}

/// The tracked errors `menu`'s machine shows a lamp for, in menu order (`TRACKED_ERROR_TYPES`).
pub fn error_types(menu: &str) -> Option<&'static [RecipeError]> {
    errors_and_tanks(menu).map(|(errors, _)| errors)
}

/// Where each of `menu`'s tracked values sits in the menu's data slots, from the machine's shape.
///
/// The client's half of the one layout: [`Machine::track_container`] tracks the values through the
/// plan of its own shape, and a screen decodes them through this one.
pub fn menu_plan(menu: &str) -> Option<MenuPlan> {
    menu_shape(menu).map(|shape| MenuPlan::of(&shape))
}

/// The menu file's `data_slots`: [`TrackedList::next_slot`] for the list the machine tracks
/// (`docs/gaps/port-w22.md`, "`data_slots` is a value count").
///
/// [`TrackedList::next_slot`]: mekanism_tile::menu_data::TrackedList::next_slot
pub fn tracked_slots(menu: &str) -> Option<i32> {
    menu_plan(menu).map(|plan| plan.width())
}

/// The readout of `menu`'s tracked values: what Java's screen reads from its tile, from the menu's
/// live data slots instead.
///
/// The warning lamps are the machine's `TRACKED_ERROR_TYPES` answered out of the slots
/// (`MachineReadout::from_values`), the energy container is [`MenuEnergy`] over them, and the
/// arrow's fill is the tracked progress pair.
///
/// [`MenuEnergy`]: mekanism_machine_screens::readout::MenuEnergy
pub fn menu_readout(menu: &str, sources: &ElementSources) -> Option<MachineReadout> {
    let plan = menu_plan(menu)?;
    let errors = error_types(menu)?;
    let values = menu_values(plan, sources);
    Some(MachineReadout::from_values(&values, errors.iter().copied()))
}

/// The elements of `menu`'s screen (`addGuiElements`) as a catalog registration's builder: Java's
/// own class over the opening's tracked values (`ScreenKind::with_elements`).
pub fn screen_elements(menu: &str) -> Option<ScreenElements> {
    let plan = menu_plan(menu)?;
    let errors = error_types(menu)?;
    let name = menu.to_owned();
    Some(Arc::new(
        move |screen: &mut MekanismScreen, sources: &ElementSources| {
            let values = menu_values(plan.clone(), sources);
            let read = MachineReadout::from_values(&values, errors.iter().copied());
            match name.as_str() {
                // `GuiElectricMachine.addGuiElements`, shared by the Enrichment Chamber, the
                // Crusher and the Energized Smelter.
                "mekanism:enrichment_chamber"
                | "mekanism:crusher"
                | "mekanism:energized_smelter" => electric::electric_machine(screen, &read),
                // `GuiAdvancedElectricMachine.addGuiElements`: the same four, with the secondary
                // chemical bar over `tile.chemicalTank`.
                "mekanism:osmium_compressor" => {
                    let tank = tracked_tank(&values, 0, MAX_GAS, TankKind::Chemical);
                    electric::advanced_electric_machine(screen, &read, &tank);
                }
                // `GuiPrecisionSawmill.addGuiElements`: the wide output slot, which warns on the
                // sawmill's own second output as well as on `NOT_ENOUGH_OUTPUT_SPACE`.
                "mekanism:precision_sawmill" => {
                    electric::precision_sawmill(screen, &read, NOT_ENOUGH_SPACE_SECONDARY_OUTPUT)
                }
                "mekanism:combiner" => electric::combiner(screen, &read),
                // `GuiMetallurgicInfuser.addGuiElements`: the infusion bar and its dump button,
                // which sends to the block the opening names.
                "mekanism:metallurgic_infuser" => {
                    let tank = tracked_tank(&values, 0, MAX_INFUSE, TankKind::Chemical);
                    let pos = sources.pos.map_or_else(
                        || BlockPos::new(0, 0, 0),
                        |[x, y, z]| BlockPos::new(x, y, z),
                    );
                    processing::metallurgic_infuser(screen, &read, pos, &tank);
                }
                _ => {}
            }
        },
    ))
}
