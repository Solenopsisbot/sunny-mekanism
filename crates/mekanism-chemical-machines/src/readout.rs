// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What package D5a's screens read from these machines.
//!
//! D5a's chemical screens take a [`MachineReadout`] and one [`TankView`] per gauge; the readout is
//! package E1's (`ProgressMachine::readout`), which builds it from the machine's energy container,
//! its tracked errors, its active flag, its progress and its energy per tick. What an E2 screen adds
//! is the tanks, and this module is that half:
//!
//! | Screen | Tanks |
//! |---|---|
//! | `GuiChemicalOxidizer` | [`chemical_view`] over `Oxidizer::tank` |
//! | `GuiChemicalInfuser` | three, over `Infuser::left_tank`/`output_tank`/`right_tank` |
//! | `GuiChemicalWasher` | `fluid_view` over `Washer::fluid_tank`, `chemical_view` over its input and output tanks |
//! | `GuiChemicalDissolutionChamber` | `chemical_view` over its two tanks |
//! | `GuiChemicalCrystallizer` | `chemical_view` over `Crystallizer::tank` |
//! | `GuiIsotopicCentrifuge` | `chemical_view` over its two tanks |
//!
//! The views are read every frame, so each closes over the tank's `Arc` and asks it then: a gauge
//! shows what the machine holds now, not what it held when the screen opened.
//!
//! **The fill sprite and its tint are not here.** Java's gauge asks the chemical's own `Chemical`
//! (`getIcon`, `getTint`), a datapack registry entry this crate cannot reach: the port has no
//! chemical-registry lookup yet (the crate's gap file). The view reports none, so a gauge draws its
//! frame and its level without the icon underneath; the resource line and the amount are exact.
//!
//! # The client half: a screen with no tile
//!
//! Java's screen holds its tile (`GuiChemicalOxidizer`'s `tile.gasTank`,
//! `tile.energyContainer()`); a Sunrise client has the opening and the menu's live data slots
//! (`MenuScreenFrame::data`, `docs/modding/src/how-to/world/machine-menu-data.md`). So the two tank
//! views above have a second form over the menu's values ([`menu_chemical_view`],
//! [`menu_fluid_view`]), and [`elements`] is the builder a menu type is registered with
//! (`MachineFamily::elements`, `ScreenKind::with_elements`):
//!
//! ```ignore
//! let elements = mekanism_chemical_machines::readout::elements("mekanism:chemical_oxidizer")?;
//! catalog.insert(catalog.kind("mekanism:chemical_oxidizer")?.clone().with_elements(elements));
//! ```
//!
//! **Both halves come from one layout.** [`elements`] builds the machine the menu belongs to and
//! takes its plan (`Machine::menu_plan`, the same `MenuPlan` the server's `TrackedList` is laid out
//! by, W32's seam) and the capacities of the tanks that machine built: a slot is never written down
//! twice, and a client gauge reads the amount the server tracked at the index the plan gives it.
//!
//! What a client gauge still cannot show is the tank's **resource type**: it travels as
//! `SyncableLargeResourceStack`'s payload half, which Sunrise's menu data has no channel for
//! (B9's row 2). The gauge draws its frame, its level and the amount; the name, the fill sprite and
//! its tint wait for that channel (`docs/gaps/port-w34.md`).

use std::sync::Arc;

use mekanism_api::chemical::BasicChemicalTank;
use mekanism_api::resource::ResourceContainer;
use mekanism_containers::fluid::BasicFluidTank;
use mekanism_gui::gauge::TankReadout;
use mekanism_machine_screens::chemical as chemical_screen;
use mekanism_machine_screens::electric;
use mekanism_machine_screens::readout::{MachineReadout, TankView, menu_values};
use mekanism_machines::base::{Machine, Recipes, Upgrades};
use mekanism_machines::electric::DEFAULT_MACHINE_UPGRADES;
use mekanism_machines::recipe::MachineRecipe;
use mekanism_recipes::basic::{BasicInjectingRecipe, BasicPurifyingRecipe};
use mekanism_screens::screen::MekanismScreen;
use mekanism_screens::screen::registry::{ElementSources, ScreenElements};
use mekanism_tile::menu_data::{MenuPlan, MenuValues};
use mod_api::ItemStack;

use crate::centrifuge::Centrifuge;
use crate::chambers::Chamber;
use crate::crystallizer::Crystallizer;
use crate::dissolution::DissolutionChamber;
use crate::infuser::Infuser;
use crate::oxidizer::Oxidizer;
use crate::recipe::Held;
use crate::washer::Washer;

/// A chemical tank as a D5a gauge or bar draws it (`GuiChemicalGauge`'s `() -> tank`).
pub fn chemical_view(tank: &Arc<BasicChemicalTank>) -> TankView {
    let tank = Arc::clone(tank);
    Arc::new(move || {
        let stored = tank.as_stack();
        // `capacity_as_long` asks the host (a datapack tank's capacity can depend on the resource);
        // a `BasicChemicalTank`'s is fixed, and a per-frame view has no host.
        let capacity = tank.inner().raw_capacity();
        match stored.resource() {
            Some(resource) => TankReadout {
                resource: Some(mekanism_api::chemical::translated_name(resource.id())),
                amount: stored.amount(),
                capacity,
                sprite: None,
                tint: 0xFFFF_FFFF,
            },
            None => TankReadout {
                amount: 0,
                capacity,
                ..TankReadout::empty()
            },
        }
    })
}

/// A fluid tank as a D5a gauge draws it (`GuiFluidGauge`'s `() -> tank`).
///
/// The fluid's name is `None`: Java asks vanilla's fluid for its description id
/// (`Fluid#getDescriptionId`), and neither `mod_api`'s `FluidResource` nor this crate's `Host` can
/// answer with the registry's name (the crate's gap file records it). The washer's gauge is the
/// only one that asks, and its level is exact; the tooltip's name line is the one thing missing.
pub fn fluid_view(tank: &Arc<BasicFluidTank>) -> TankView {
    let tank = Arc::clone(tank);
    Arc::new(move || {
        let stored = tank.as_stack();
        let capacity = tank.inner().raw_capacity();
        match stored.resource() {
            Some(_) => TankReadout {
                resource: None,
                amount: stored.amount(),
                capacity,
                sprite: None,
                tint: 0xFFFF_FFFF,
            },
            None => TankReadout {
                amount: 0,
                capacity,
                ..TankReadout::empty()
            },
        }
    })
}

// ============================================================================================
// The client half: the same screens over a menu's tracked values
// ============================================================================================

/// The base machine a menu's values come from (`TileEntityMekanism`'s own half).
///
/// A screen with no tile needs the machine's layout and its tanks, not its recipe loop: the trait is
/// the way to those from the eight machine types, which share no other interface.
trait Base {
    /// The machine's shared half: its slots, its tracked errors and the layout its menu tracks.
    fn base(&self) -> &Machine;
}

impl<R: MachineRecipe<Kind = ()>> Base for Chamber<R> {
    fn base(&self) -> &Machine {
        &self.machine.machine
    }
}

impl Base for Oxidizer {
    fn base(&self) -> &Machine {
        &self.machine.machine
    }
}

impl Base for Infuser {
    fn base(&self) -> &Machine {
        &self.machine.machine
    }
}

impl Base for DissolutionChamber {
    fn base(&self) -> &Machine {
        &self.machine.machine
    }
}

impl Base for Washer {
    fn base(&self) -> &Machine {
        &self.machine.machine
    }
}

impl Base for Crystallizer {
    fn base(&self) -> &Machine {
        &self.machine.machine
    }
}

impl Base for Centrifuge {
    fn base(&self) -> &Machine {
        &self.machine.machine
    }
}

/// The eight screens this crate's menus open, and the machine each one belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    /// `mekanism:purification_chamber` (`GuiAdvancedElectricMachine`).
    PurificationChamber,
    /// `mekanism:chemical_injection_chamber`, the same screen.
    InjectionChamber,
    /// `mekanism:chemical_oxidizer` (`GuiChemicalOxidizer`).
    Oxidizer,
    /// `mekanism:chemical_infuser` (`GuiChemicalInfuser`).
    Infuser,
    /// `mekanism:chemical_washer` (`GuiChemicalWasher`).
    Washer,
    /// `mekanism:chemical_dissolution_chamber` (`GuiChemicalDissolutionChamber`).
    DissolutionChamber,
    /// `mekanism:chemical_crystallizer` (`GuiChemicalCrystallizer`).
    Crystallizer,
    /// `mekanism:isotopic_centrifuge` (`GuiIsotopicCentrifuge`).
    Centrifuge,
}

impl Screen {
    /// The screen `menu` opens, or `None` for a menu type this crate does not draw.
    fn of(menu: &str) -> Option<Self> {
        Some(match menu {
            "mekanism:purification_chamber" => Self::PurificationChamber,
            "mekanism:chemical_injection_chamber" => Self::InjectionChamber,
            "mekanism:chemical_oxidizer" => Self::Oxidizer,
            "mekanism:chemical_infuser" => Self::Infuser,
            "mekanism:chemical_washer" => Self::Washer,
            "mekanism:chemical_dissolution_chamber" => Self::DissolutionChamber,
            "mekanism:chemical_crystallizer" => Self::Crystallizer,
            "mekanism:isotopic_centrifuge" => Self::Centrifuge,
            _ => return None,
        })
    }

    /// The machine the menu belongs to, built the way the block entity builds it: no upgrades, the
    /// recipe table in force, and a recheck offset of 0 because a client screen never rechecks a
    /// recipe (the recheck is the server tile's).
    fn machine(self) -> Result<Box<dyn Base>, crate::chambers::ChamberError> {
        let recipes = Recipes::installed();
        let upgrades = || Upgrades::none(&DEFAULT_MACHINE_UPGRADES);
        Ok(match self {
            Self::PurificationChamber => {
                Box::new(Chamber::<Held<BasicPurifyingRecipe>>::purification_chamber(
                    upgrades(),
                    0,
                    recipes,
                )?)
            }
            Self::InjectionChamber => Box::new(
                Chamber::<Held<BasicInjectingRecipe>>::injection_chamber(upgrades(), 0, recipes)?,
            ),
            Self::Oxidizer => Box::new(Oxidizer::new(upgrades(), 0, recipes)?),
            Self::Infuser => Box::new(Infuser::new(upgrades(), 0, recipes)?),
            Self::Washer => Box::new(Washer::new(upgrades(), 0, recipes)?),
            Self::DissolutionChamber => Box::new(DissolutionChamber::new(upgrades(), 0, recipes)?),
            Self::Crystallizer => Box::new(Crystallizer::new(upgrades(), 0, recipes)?),
            Self::Centrifuge => Box::new(Centrifuge::new(upgrades(), 0, recipes)?),
        })
    }
}

/// How many menu data slots the machine behind `menu` tracks (`TrackedList::next_slot`), which is
/// the menu file's `data_slots` (`docs/gaps/port-w22.md`: the port's count, not Java's).
///
/// `None` for a menu this crate does not draw.
pub fn tracked_slots(menu: &str) -> Option<i32> {
    menu_plan(menu).map(|plan| plan.width())
}

/// The layout `menu`'s machine tracks, which a client reads its values back through.
pub fn menu_plan(menu: &str) -> Option<MenuPlan> {
    Some(
        Screen::of(menu)?
            .machine()
            .inspect_err(|e| log::error!("Building {menu} screen: {e}"))
            .ok()?
            .base()
            .menu_plan(),
    )
}

/// A tank's amount as the menu tracked it (`ResourceAmount`'s two slots), for a screen with no
/// tile.
///
/// `capacity` is the machine's own: Java's client tile builds the same tank from the same constant
/// (`getInitialChemicalTanks`), while the tracked value is only the stack
/// (`SyncableLargeResourceStack`) — so the level is exact and the type is not there to name
/// (`docs/gaps/port-w34.md`).
pub fn menu_chemical_view(values: &MenuValues, index: usize, capacity: i64) -> TankView {
    let values = values.clone();
    Arc::new(move || TankReadout {
        resource: None,
        amount: values.chemical_amount(index),
        capacity,
        sprite: None,
        tint: 0xFFFF_FFFF,
    })
}

/// A fluid tank's amount as the menu tracked it; [`menu_chemical_view`]'s fluid half, whose name
/// line [`fluid_view`] cannot answer either (the crate's gap file).
pub fn menu_fluid_view(values: &MenuValues, index: usize, capacity: i64) -> TankView {
    let values = values.clone();
    Arc::new(move || TankReadout {
        resource: None,
        amount: values.fluid_amount(index),
        capacity,
        sprite: None,
        tint: 0xFFFF_FFFF,
    })
}

/// The elements `menu`'s screen builds (`addGuiElements`), from the menu's tracked values.
///
/// The builder runs once per opening with the opening's answers ([`ElementSources`]); the plan and
/// the tanks come from the machine this crate builds for `menu`, so the client decodes exactly the
/// slots the server tracked. `None` for a menu this crate does not draw, or for a machine that
/// would not build (which leaves the panel `mekanism_machine_screens::frames` registered).
pub fn elements(menu: &str) -> Option<ScreenElements> {
    let screen = Screen::of(menu)?;
    let machine = screen
        .machine()
        .inspect_err(|e| log::error!("Building {menu} screen: {e}"))
        .ok()?;
    let base = machine.base();
    let plan = base.menu_plan();
    let chemical: Vec<i64> = base
        .slots
        .chemical_tanks()
        .iter()
        .map(|tank| tank.inner().raw_capacity())
        .collect();
    let fluid: Vec<i64> = base
        .slots
        .fluid_tanks()
        .iter()
        .map(|tank| tank.inner().raw_capacity())
        .collect();
    let errors = base.errors.types();
    Some(Arc::new(
        move |ui: &mut MekanismScreen, sources: &ElementSources| {
            let values = menu_values(plan.clone(), sources);
            let read = MachineReadout::from_values(&values, errors.iter().copied());
            let chemical_capacity = |index: usize| chemical[index];
            let fluid_capacity = |index: usize| fluid[index];
            match screen {
                // `GuiAdvancedElectricMachine`: the gas bar is `tile.chemicalTank`.
                Screen::PurificationChamber | Screen::InjectionChamber => {
                    electric::advanced_electric_machine(
                        ui,
                        &read,
                        &menu_chemical_view(&values, 0, chemical_capacity(0)),
                    );
                }
                Screen::Oxidizer => chemical_screen::chemical_oxidizer(
                    ui,
                    &read,
                    &menu_chemical_view(&values, 0, chemical_capacity(0)),
                ),
                // `GuiChemicalInfuser`'s own order is left, centre, right, and the tanks' order is
                // `getInitialChemicalTanks`': left, right, centre
                // (`TileEntityChemicalInfuser.java:144-146`), so the centre gauge reads the plan's
                // third tank.
                Screen::Infuser => chemical_screen::chemical_infuser(
                    ui,
                    &read,
                    &menu_chemical_view(&values, 0, chemical_capacity(0)),
                    &menu_chemical_view(&values, 2, chemical_capacity(2)),
                    &menu_chemical_view(&values, 1, chemical_capacity(1)),
                ),
                // `GuiChemicalWasher`: the slurry input, the water, the slurry output.
                Screen::Washer => chemical_screen::chemical_washer(
                    ui,
                    &read,
                    &menu_chemical_view(&values, 0, chemical_capacity(0)),
                    &menu_fluid_view(&values, 0, fluid_capacity(0)),
                    &menu_chemical_view(&values, 1, chemical_capacity(1)),
                ),
                Screen::DissolutionChamber => chemical_screen::chemical_dissolution_chamber(
                    ui,
                    &read,
                    &menu_chemical_view(&values, 0, chemical_capacity(0)),
                    &menu_chemical_view(&values, 1, chemical_capacity(1)),
                ),
                // `GuiChemicalCrystallizer`: `tile.getEnergySlotX()` is the energy slot's own column
                // (`TileEntityChemicalCrystallizer.java:127`, `:140-142`).
                Screen::Crystallizer => chemical_screen::chemical_crystallizer(
                    ui,
                    &read,
                    &menu_chemical_view(&values, 0, chemical_capacity(0)),
                    &ore_info(),
                    ENERGY_SLOT_X,
                ),
                Screen::Centrifuge => chemical_screen::isotopic_centrifuge(
                    ui,
                    &read,
                    &menu_chemical_view(&values, 0, chemical_capacity(0)),
                    &menu_chemical_view(&values, 1, chemical_capacity(1)),
                ),
            }
        },
    ))
}

/// `TileEntityChemicalCrystallizer.getEnergySlotX()`: the charging slot's column
/// (`energySlot = EnergyInventorySlot.fillOrConvert(…, 152, 5)`), which the title ends at.
pub const ENERGY_SLOT_X: i32 = 152;

/// `GuiCrystallizerScreen.IOreInfo` as a client has it.
///
/// Java's preview reads the tile's tank (`inputTank.resource()`) and its cached recipe; neither
/// travels: the tank's type is a payload and a client has no recipe cache for a chemical it cannot
/// name (`docs/gaps/port-w34.md`). The preview therefore draws its box and its dark output slot with
/// no lines, which is also what Java draws while the tank is empty.
fn ore_info() -> chemical_screen::OreInfo {
    chemical_screen::OreInfo {
        input: Arc::new(|| None),
        preview: Arc::new(Vec::<ItemStack>::new),
        output: Arc::new(|| None),
    }
}
