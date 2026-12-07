// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! E3c's transfer machines: the family table's row for the machines that move a resource
//! ([`super::FAMILIES`]).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TileEntityElectricPump` | `TransferMachine::ElectricPump` |
//! | `TileEntityRotaryCondensentrator` | `TransferMachine::RotaryCondensentrator` |
//! | `TileEntityElectrolyticSeparator` | `TransferMachine::ElectrolyticSeparator` |
//! | `TileEntityPressurizedReactionChamber` | `TransferMachine::PressurizedReactionChamber` |
//! | `TileEntityFluidicPlenisher` | `TransferMachine::FluidicPlenisher` |
//! | `TileEntitySolarNeutronActivator` | `TransferMachine::SolarNeutronActivator` |
//! | `TileEntityAntiprotonicNucleosynthesizer` | `TransferMachine::Nucleosynthesizer` |
//! | `TileEntityDimensionalStabilizer` | `TransferMachine::DimensionalStabilizer` |
//!
//! A transfer machine's constructor already takes its upgrades, its error-recheck offset and the
//! recipe table, so `mekanism-transfer-machines` needs no driver entry point: this file is the
//! block id → constructor mapping ([`MachineFamily::machine_value`]) and `TransferTile`, the one
//! value C3's tick and this table share.
//!
//! # Why this family's rows are `TransferTile` and not [`machine_tile!`](super::machine_tile)
//!
//! `machine_tile!` covers a machine whose `saveAdditional` is the base's: it ticks with a host
//! alone and saves only `TileEntityMekanism`'s scalars. Every transfer machine saves keys of its own
//! (the plenisher's node sets and finished flag, the separator's dump modes, the stabilizer's chunk
//! grid, the rotary's direction, …), and three tick against their level and position as well (the
//! plenisher, the solar neutron activator and the stabilizer read the world around them), so their
//! tick is `TileTick`'s `on_update_server`, which has the place, and their saved keys are their own
//! `save`/`load`.

use crate::ReportError as _;
use mekanism_api::RelativeSide;
use mekanism_api::chemical::ChemicalResource;
use mekanism_api::energy::EnergyContainer;
use mekanism_api::fluid::FluidResource;
use mekanism_api::resource::ResourceContainer;
use mekanism_blocks::AttributeSet;
use mekanism_capabilities::holder::single::BasicSingleHolder;
use mekanism_capabilities::{EnergyHandlerManager, SideConfiguration};
use mekanism_machine_screens::MachineReadout;
use mekanism_machines::base::{Machine, Recipes, Upgrades};
use mekanism_recipes::cache::RecipeError;
use mekanism_screens::screen::MekanismScreen;
use mekanism_screens::screen::registry::ScreenElements;
use mekanism_screens::tile::TileTabs;
use mekanism_tile::component::upgrade::TileComponentUpgrade;
use mekanism_tile::facts::TileFacts;
use mekanism_tile::menu_data::{MenuPlan, MenuScalar, MenuValues, TrackedList};
use mekanism_tile::state::SharedState;
use mekanism_tile::tick::TileTick;
use mekanism_transfer_machines::nucleosynthesizer::Nucleosynthesizer;
use mekanism_transfer_machines::place::MachinePlace;
use mekanism_transfer_machines::plenisher::FluidicPlenisher;
use mekanism_transfer_machines::pump::ElectricPump;
use mekanism_transfer_machines::reaction::PressurizedReactionChamber;
use mekanism_transfer_machines::rotary::RotaryCondensentrator;
use mekanism_transfer_machines::separator::ElectrolyticSeparator;
use mekanism_transfer_machines::solar::SolarNeutronActivator;
use mekanism_transfer_machines::stabilizer::DimensionalStabilizer;
use mekanism_transfer_machines::{nucleosynthesizer, reaction, rotary, separator, solar};
use mod_api::{BlockState, Compound, Direction, Host, LevelRef, ServerHost};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU8, Ordering};

use super::storage::{MachineItemFace as Face, MachineStorageLayout};
use super::{MachineFamily, MachineMenu, MachineTile, recheck_offset};

// MekanismTileContainer.addSlots places the upgrade window before the tile's inventory.
const ONE: &[Option<usize>] = &[None, None, Some(0)];
const TWO: &[Option<usize>] = &[None, None, Some(0), Some(1)];
const THREE: &[Option<usize>] = &[None, None, Some(0), Some(1), Some(2)];
const FOUR: &[Option<usize>] = &[None, None, Some(0), Some(1), Some(2), Some(3)];
const FIVE: &[Option<usize>] = &[None, None, Some(0), Some(1), Some(2), Some(3), Some(4)];

const PUMP: [Face; 6] = [
    Face::CLOSED,
    Face::CLOSED,
    Face::CLOSED,
    Face::both(&[2]),
    Face::both(&[0]),
    Face::both(&[1]),
];

macro_rules! e3c_menus {
    ($($block:literal => ($slots:ident, $inputs:expr, $outputs:expr, $faces:expr)),+ $(,)?) => {
        pub const MACHINE_TILES: [&str; 8] = [$($block),+];
        pub static MENUS: [MachineMenu; MACHINE_TILES.len()] = [$(MachineMenu {
            block: $block,
            slots: $slots.len(),
            inputs: $inputs,
            outputs: $outputs,
        }),+];

        fn layout(block: &str) -> Option<MachineStorageLayout> {
            match block {
                $($block => Some(MachineStorageLayout::new($slots, $inputs, $outputs).with_faces(&$faces)),)+
                _ => None,
            }
        }
    };
}

// `LightConfigInfo.MACHINE` with `alwaysAllow` (TileEntityRotaryCondensentrator.java:132).
const ROTARY_FACES: [Face; 6] = Face::io(&[0, 2], &[1, 3], &[4], true);
// `TWO_OUTPUT_ITEM`: the container above, an output on each flank, the energy slot behind
// (TileEntityElectrolyticSeparator.java:150–154).
const SEPARATOR_FACES: [Face; 6] = [
    Face::both(&[0]),
    Face::both(&[1]),
    Face::both(&[2]),
    Face::both(&[3]),
    Face::CLOSED,
    Face::CLOSED,
];
const PRC_FACES: [Face; 6] = Face::io(&[0], &[1], &[2], false);
const ACTIVATOR_FACES: [Face; 6] = [
    Face::input(&[0]),
    Face::input(&[0]),
    Face::output(&[1]),
    Face::input(&[0]),
    Face::CLOSED,
    Face::input(&[0]),
];
const NUCLEOSYNTHESIZER_FACES: [Face; 6] = Face::io_extra(&[1], &[2], &[0], &[3]);
// TileEntityDimensionalStabilizer.java:86–87: only the energy slot, behind the block.
const STABILIZER_FACES: [Face; 6] = [
    Face::CLOSED,
    Face::CLOSED,
    Face::CLOSED,
    Face::both(&[0]),
    Face::CLOSED,
    Face::CLOSED,
];

// Handler-coordinate roles. Pump and plenisher fluid slots also release a container once
// it can no longer transfer (FluidInventorySlot.java:40–52).
e3c_menus! {
    "mekanism:electric_pump" => (THREE, &[0, 2], &[0, 1, 2], PUMP),
    "mekanism:rotary_condensentrator" => (FIVE, &[0, 1, 2, 3, 4], &[0, 1, 2, 3, 4], &ROTARY_FACES),
    "mekanism:electrolytic_separator" => (FOUR, &[0, 1, 2, 3], &[0, 1, 2, 3], &SEPARATOR_FACES),
    "mekanism:pressurized_reaction_chamber" => (THREE, &[0, 2], &[1, 2], &PRC_FACES),
    "mekanism:fluidic_plenisher" => (THREE, &[0, 2], &[0, 1, 2], PUMP),
    // AttachedSideConfig.SNA: LightConfigInfo.without(OUT_NO_EJECT, TOP)
    // (MekanismBlocks.java:745, AttachedSideConfig.java:151–156,239): every side is INPUT
    // (including Back) except Right = OUTPUT and Top = NONE.
    "mekanism:solar_neutron_activator" => (TWO, &[0, 1], &[0, 1], &ACTIVATOR_FACES),
    "mekanism:antiprotonic_nucleosynthesizer" => (FOUR, &[0, 1, 3], &[0, 2, 3], &NUCLEOSYNTHESIZER_FACES),
    "mekanism:dimensional_stabilizer" => (ONE, &[0], &[0], &STABILIZER_FACES),
}

/// E3c: the eight transfer machines.
pub struct E3c;

impl MachineFamily for E3c {
    fn menus(&self) -> &'static [MachineMenu] {
        &MENUS
    }

    fn storage_layout(&self, block: &str) -> Option<MachineStorageLayout> {
        layout(block)
    }

    fn machine_value(
        &self,
        host: &mut dyn ServerHost,
        block_id: &str,
        pos: [i32; 3],
        saved: Option<&Compound>,
    ) -> Option<Box<dyn MachineTile>> {
        let machine = machine(block_id, recheck_offset(pos), Recipes::installed())?;
        let mut tile = TransferTile::new(machine);
        if let Some(tag) = saved {
            MachineTile::load(&mut tile, host, tag);
        }
        Some(Box::new(tile))
    }

    /// The elements `Gui<Machine>.addGuiElements` adds, built once per opening from the menu's
    /// tracked values: the machine is built here (it needs no host) so the layout its plan states is
    /// the one the server tracked (`docs/gaps/port-w35.md`).
    ///
    /// The stabilizer answers `None`: its screen is `GuiDimensionalStabilizer`, which is not one of
    /// the machine screens this package draws (`crates/mekanism/src/content/menus.rs`'s
    /// `ELSEWHERE`).
    fn elements(&self, menu: &str) -> Option<ScreenElements> {
        machine(menu, 0, Recipes::installed())?.elements()
    }

    /// The width of the list each machine tracks, which is its menu file's `data_slots`.
    fn tracked_slots(&self, menu: &str) -> Option<i32> {
        Some(machine(menu, 0, Recipes::installed())?.menu_plan().width())
    }
}

/// One transfer machine's own class: the base machine this table reads and the three calls it makes
/// on the class (`TickEntityMekanism.onUpdateServer`, `saveAdditional`, `loadAdditional`).
///
/// An enum rather than a trait: the seven machines are all here, so the arms are one line each and
/// no crate outside this one learns a new trait.
enum TransferMachine {
    /// `TileEntityElectricPump`.
    ElectricPump(ElectricPump),
    /// `TileEntityRotaryCondensentrator`.
    RotaryCondensentrator(RotaryCondensentrator),
    /// `TileEntityElectrolyticSeparator`.
    ElectrolyticSeparator(ElectrolyticSeparator),
    /// `TileEntityPressurizedReactionChamber`.
    PressurizedReactionChamber(PressurizedReactionChamber),
    /// `TileEntityFluidicPlenisher`.
    FluidicPlenisher(FluidicPlenisher),
    /// `TileEntitySolarNeutronActivator`.
    SolarNeutronActivator(SolarNeutronActivator),
    /// `TileEntityAntiprotonicNucleosynthesizer`.
    Nucleosynthesizer(Nucleosynthesizer),
    /// `TileEntityDimensionalStabilizer`.
    DimensionalStabilizer(DimensionalStabilizer),
}

impl TransferMachine {
    /// The base machine: the state, energy buffer, slots, upgrades and saved scalars.
    fn base(&self) -> &Machine {
        match self {
            Self::ElectricPump(machine) => &machine.machine,
            Self::RotaryCondensentrator(machine) => &machine.machine.machine,
            Self::ElectrolyticSeparator(machine) => &machine.machine.machine,
            Self::PressurizedReactionChamber(machine) => &machine.machine.machine,
            Self::FluidicPlenisher(machine) => &machine.machine,
            Self::SolarNeutronActivator(machine) => &machine.machine.machine,
            Self::Nucleosynthesizer(machine) => &machine.machine.machine,
            Self::DimensionalStabilizer(machine) => &machine.machine,
        }
    }

    /// [`Self::base`]'s mutable mirror, for the recalculate.
    fn base_mut(&mut self) -> &mut Machine {
        match self {
            Self::ElectricPump(machine) => &mut machine.machine,
            Self::RotaryCondensentrator(machine) => &mut machine.machine.machine,
            Self::ElectrolyticSeparator(machine) => &mut machine.machine.machine,
            Self::PressurizedReactionChamber(machine) => &mut machine.machine.machine,
            Self::FluidicPlenisher(machine) => &mut machine.machine,
            Self::SolarNeutronActivator(machine) => &mut machine.machine.machine,
            Self::Nucleosynthesizer(machine) => &mut machine.machine.machine,
            Self::DimensionalStabilizer(machine) => &mut machine.machine,
        }
    }

    /// The machine's upgrade component (`IUpgradeTile.getComponent`), built by
    /// `Upgrades::for_block`, so `None` for a block that declares no `AttributeUpgradeSupport`.
    fn upgrades(&self) -> Option<TileComponentUpgrade> {
        self.base()
            .upgrades
            .component()
            .map(|upgrades| (**upgrades.component()).clone())
    }

    /// `recalculateUpgrades`: the class's own method where Java overrides it, the base machine's
    /// otherwise.
    ///
    /// | Machine | Java |
    /// |---|---|
    /// | electric pump | `TileEntityElectricPump.java:393-400` (the ticks and the output rate) |
    /// | electrolytic separator | `TileEntityElectrolyticSeparator.java:303-310` (the dump rate) |
    /// | fluidic plenisher | `TileEntityFluidicPlenisher.java:304-309` (the ticks) |
    /// | dimensional stabilizer | `TileEntityDimensionalStabilizer.java` (the energy container's rates) |
    fn recalculate_upgrades(&mut self) {
        match self {
            Self::ElectricPump(machine) => return machine.recalculate_upgrades(),
            Self::ElectrolyticSeparator(machine) => return machine.recalculate_upgrades(),
            Self::FluidicPlenisher(machine) => return machine.recalculate_upgrades(),
            Self::DimensionalStabilizer(machine) => return machine.recalculate_upgrades(),
            // These four override nothing: `TileEntityProgressMachine.recalculateUpgrades`'s own
            // numbers are `Machine::recalculate_upgrades`'.
            Self::RotaryCondensentrator(_)
            | Self::PressurizedReactionChamber(_)
            | Self::SolarNeutronActivator(_)
            | Self::Nucleosynthesizer(_) => {}
        }
        self.base_mut().recalculate_upgrades();
    }

    /// The class' own GUI arms (`IHasGasMode`, `IHasMode`, the stabilizer's chunk grid): the
    /// machine crate implements them over each value, and [`MachineTile::gui_arms`] hands this out
    /// to the handler that runs them before the base tile's.
    fn gui_arms(&mut self) -> &mut dyn mekanism_tile::gui_interaction::GuiArms {
        match self {
            Self::ElectricPump(machine) => machine,
            Self::RotaryCondensentrator(machine) => machine,
            Self::ElectrolyticSeparator(machine) => machine,
            Self::PressurizedReactionChamber(machine) => machine,
            Self::FluidicPlenisher(machine) => machine,
            Self::SolarNeutronActivator(machine) => machine,
            Self::Nucleosynthesizer(machine) => machine,
            Self::DimensionalStabilizer(machine) => machine,
        }
    }

    /// `onUpdateServer` of the class at the place it stands: `true` asks for an update packet. The
    /// machines that read no level ignore `place`.
    fn tick(&mut self, host: &mut dyn ServerHost, place: MachinePlace) -> bool {
        match self {
            Self::ElectricPump(machine) => machine.tick(host, place),
            Self::RotaryCondensentrator(machine) => machine.tick(host),
            Self::ElectrolyticSeparator(machine) => machine.tick(host),
            Self::PressurizedReactionChamber(machine) => machine.tick(host),
            Self::FluidicPlenisher(machine) => machine.tick(host, place),
            Self::SolarNeutronActivator(machine) => machine.tick(host, place),
            Self::Nucleosynthesizer(machine) => machine.tick(host),
            Self::DimensionalStabilizer(machine) => machine.tick(host, place),
        }
    }

    /// Sustained tile data supplements the base save, including progress for world machines.
    fn save_fields(&self, tag: &mut Compound) {
        match self {
            Self::ElectricPump(machine) => machine.save_fields(tag),
            Self::RotaryCondensentrator(machine) => machine.save_fields(tag),
            Self::ElectrolyticSeparator(machine) => machine.save_fields(tag),
            Self::FluidicPlenisher(machine) => machine.save_fields(tag),
            Self::DimensionalStabilizer(machine) => machine.save_fields(tag),
            Self::PressurizedReactionChamber(_)
            | Self::SolarNeutronActivator(_)
            | Self::Nucleosynthesizer(_) => {}
        }
    }

    fn load(&mut self, host: &dyn Host, tag: &Compound) {
        match self {
            Self::RotaryCondensentrator(machine) => machine.load(host, tag),
            Self::DimensionalStabilizer(machine) => machine.load(host, tag),
            Self::ElectricPump(machine) => machine.load(host, tag),
            Self::ElectrolyticSeparator(machine) => machine.load(host, tag),
            Self::FluidicPlenisher(machine) => machine.load(host, tag),
            Self::PressurizedReactionChamber(_)
            | Self::SolarNeutronActivator(_)
            | Self::Nucleosynthesizer(_) => self.base_mut().load_with_host(host, tag),
        }
    }

    /// The menu values this machine tracks (`addContainerTrackers`): the base tile's list and
    /// whatever the class appends to it, in Java's order.
    fn track_container(&self, tracked: &mut TrackedList) -> MenuPlan {
        match self {
            Self::ElectricPump(machine) => machine.track_container(tracked),
            Self::RotaryCondensentrator(machine) => machine.track_container(tracked),
            Self::ElectrolyticSeparator(machine) => machine.track_container(tracked),
            // The chamber and the activator override no trackers: the base list is the whole of
            // their `addContainerTrackers`.
            Self::PressurizedReactionChamber(machine) => machine.track_container(tracked),
            Self::FluidicPlenisher(machine) => machine.track_container(tracked),
            Self::SolarNeutronActivator(machine) => machine.track_container(tracked),
            Self::Nucleosynthesizer(machine) => machine.track_container(tracked),
            Self::DimensionalStabilizer(machine) => machine.track_container(tracked),
        }
    }

    /// The machine's own tracked scalar, by the name its menu tracks it under
    /// (`TileEntityMekanism`'s `Syncable*.create(this::getX, …)`).
    fn menu_value(&self, name: &str) -> Option<MenuScalar> {
        match self {
            Self::ElectricPump(machine) => machine.menu_value(name),
            Self::RotaryCondensentrator(machine) => machine.menu_value(name),
            Self::ElectrolyticSeparator(machine) => machine.menu_value(name),
            // The chamber and the activator own no value of their own.
            Self::PressurizedReactionChamber(_) | Self::SolarNeutronActivator(_) => None,
            Self::FluidicPlenisher(machine) => machine.menu_value(name),
            Self::Nucleosynthesizer(machine) => machine.menu_value(name),
            Self::DimensionalStabilizer(machine) => machine.menu_value(name),
        }
    }

    /// The layout of the values [`Self::track_container`] tracks, for the client's decode.
    fn menu_plan(&self) -> MenuPlan {
        match self {
            Self::ElectricPump(machine) => machine.menu_plan(),
            Self::RotaryCondensentrator(machine) => machine.menu_plan(),
            Self::ElectrolyticSeparator(machine) => machine.menu_plan(),
            Self::PressurizedReactionChamber(machine) => machine.menu_plan(),
            Self::FluidicPlenisher(machine) => machine.menu_plan(),
            Self::SolarNeutronActivator(machine) => machine.menu_plan(),
            Self::Nucleosynthesizer(machine) => machine.menu_plan(),
            Self::DimensionalStabilizer(machine) => machine.menu_plan(),
        }
    }

    /// The recipe errors the machine tracks, in `TRACKED_ERROR_TYPES`' order, which a screen's
    /// warning lamps read from the plan's slots ([`MachineReadout::from_values`]).
    fn error_types(&self) -> &'static [RecipeError] {
        match self {
            // The pump and the plenisher are not recipe machines: they track no lamp at all.
            Self::ElectricPump(_) | Self::FluidicPlenisher(_) => &[],
            Self::RotaryCondensentrator(_) => &rotary::ROTARY_ERRORS,
            Self::ElectrolyticSeparator(_) => &separator::SEPARATOR_ERRORS,
            Self::PressurizedReactionChamber(_) => &reaction::REACTION_ERRORS,
            Self::SolarNeutronActivator(_) => &solar::SOLAR_ERRORS,
            Self::Nucleosynthesizer(_) => &nucleosynthesizer::NUCLEOSYNTHESIZER_ERRORS,
            Self::DimensionalStabilizer(_) => &[],
        }
    }

    /// The screen elements this machine's Java class adds (`addGuiElements`), over the menu's
    /// tracked values.
    ///
    /// The tabs come first, as `super.addGuiElements()` adds them: the upgrade window every machine
    /// that supports upgrades has, and the two configuration windows the configurable screens
    /// declare (`GuiConfigurableTile`).
    fn add_elements(
        &self,
        screen: &mut MekanismScreen,
        read: &MachineReadout,
        values: &MenuValues,
        pos: Option<mod_api::BlockPos>,
    ) {
        let configurable = matches!(
            self,
            Self::ElectrolyticSeparator(_)
                | Self::PressurizedReactionChamber(_)
                | Self::SolarNeutronActivator(_)
        );
        let Some(pos) = pos else {
            log::error!("mekanism: transfer machine screen has no tile position");
            return;
        };
        let tabs = TileTabs::of(self.base().facts).with_configurable(configurable);
        mekanism_machine_screens::ScreenTabs::new(pos, tabs).add(screen);
        match self {
            Self::ElectricPump(machine) => machine.add_elements(screen, read, values),
            Self::RotaryCondensentrator(machine) => machine.add_elements(screen, read, values, pos),
            Self::ElectrolyticSeparator(machine) => machine.add_elements(screen, read, values, pos),
            Self::PressurizedReactionChamber(machine) => machine.add_elements(screen, read, values),
            Self::FluidicPlenisher(machine) => machine.add_elements(screen, read, values),
            Self::SolarNeutronActivator(machine) => machine.add_elements(screen, read, values),
            Self::Nucleosynthesizer(machine) => machine.add_elements(screen, read, values),
            // `GuiDimensionalStabilizer` is not one of this package's screens.
            Self::DimensionalStabilizer(_) => {}
        }
    }

    /// The elements of this machine's screen, or `None` for the one whose screen another package
    /// draws.
    fn elements(self) -> Option<ScreenElements> {
        if matches!(self, Self::DimensionalStabilizer(_)) {
            return None;
        }
        let machine = std::sync::Arc::new(self);
        let plan = machine.menu_plan();
        let errors = machine.error_types();
        Some(std::sync::Arc::new(move |screen, sources| {
            let values = mekanism_machine_screens::readout::menu_values(plan.clone(), sources);
            let read = MachineReadout::from_values(&values, errors.iter().copied());
            let pos = sources.pos.map(|[x, y, z]| mod_api::BlockPos::new(x, y, z));
            machine.add_elements(screen, &read, &values, pos);
        }))
    }
}

/// The machine `block_id` names, built from the recipe table in force: `None` for a block none of
/// these machines is.
///
/// `recheck_offset` is the tile's own error-recheck tick (`TileEntityRecipeMachine`'s random draw,
/// which the table derives from the block position until a load hook can draw one).
fn machine(block_id: &str, recheck_offset: i32, recipes: Recipes) -> Option<TransferMachine> {
    // The block type's own upgrade support: the tag's members and the component the machines
    // install through (`docs/briefs/wiring-10.md` § W50). Java builds the component from the
    // block's attribute in the base tile (`TileEntityMekanism.java:325-334`), so the tag table,
    // not a copy in this file, is what a machine supports.
    let block_type = mekanism_blocks::block_type(block_id)?;
    let upgrades = || Upgrades::for_block(block_type);
    Some(match block_id {
        "mekanism:electric_pump" => TransferMachine::ElectricPump(
            ElectricPump::new(upgrades(), recheck_offset, recipes)
                .reported(format_args!("construct {block_id}"))?,
        ),
        "mekanism:rotary_condensentrator" => TransferMachine::RotaryCondensentrator(
            RotaryCondensentrator::new(upgrades(), recheck_offset, recipes)
                .reported(format_args!("construct {block_id}"))?,
        ),
        "mekanism:electrolytic_separator" => TransferMachine::ElectrolyticSeparator(
            ElectrolyticSeparator::new(upgrades(), recheck_offset, recipes)
                .reported(format_args!("construct {block_id}"))?,
        ),
        "mekanism:pressurized_reaction_chamber" => TransferMachine::PressurizedReactionChamber(
            PressurizedReactionChamber::new(upgrades(), recheck_offset, recipes)
                .reported(format_args!("construct {block_id}"))?,
        ),
        "mekanism:fluidic_plenisher" => TransferMachine::FluidicPlenisher(
            FluidicPlenisher::new(upgrades(), recheck_offset, recipes)
                .reported(format_args!("construct {block_id}"))?,
        ),
        "mekanism:solar_neutron_activator" => TransferMachine::SolarNeutronActivator(
            SolarNeutronActivator::new(upgrades(), recheck_offset, recipes)
                .reported(format_args!("construct {block_id}"))?,
        ),
        "mekanism:antiprotonic_nucleosynthesizer" => TransferMachine::Nucleosynthesizer(
            Nucleosynthesizer::new(upgrades(), recheck_offset, recipes)
                .reported(format_args!("construct {block_id}"))?,
        ),
        "mekanism:dimensional_stabilizer" => TransferMachine::DimensionalStabilizer(
            // The chunk-ticket controller is the core mod's
            // (`Registrar::register_ticket_controller`, kept in `registration`), which
            // `registration::register` lands before `content::register` runs, so the stabilizer
            // joins with the one that forces and releases its grid's chunks
            // (`TileEntityDimensionalStabilizer`'s tickets).
            DimensionalStabilizer::new(
                upgrades(),
                recheck_offset,
                recipes,
                crate::registration::chunk_loader_controller(),
            )
            .reported(format_args!("construct {block_id}"))?,
        ),
        _ => return None,
    })
}

fn direction_to_u8(direction: Direction) -> u8 {
    match direction {
        Direction::Down => 0,
        Direction::Up => 1,
        Direction::North => 2,
        Direction::South => 3,
        Direction::West => 4,
        Direction::East => 5,
    }
}

fn u8_to_direction(raw: u8) -> Direction {
    match raw {
        0 => Direction::Down,
        1 => Direction::Up,
        2 => Direction::North,
        3 => Direction::South,
        4 => Direction::West,
        5 => Direction::East,
        _ => Direction::North,
    }
}

/// Builds the fixed-side [`EnergyHandlerManager`] for E3c tiles without `AttributeSideConfig`:
/// `ElectricPump` (`BACK_ONLY`, `TileEntityElectricPump.java:132`), `FluidicPlenisher`
/// (`BACK_ONLY`, `TileEntityFluidicPlenisher.java:111`), and `DimensionalStabilizer` (all 6 sides,
/// `TileEntityDimensionalStabilizer.java:81`).
fn fixed_energy_handler(
    machine: &TransferMachine,
    facing: &Arc<AtomicU8>,
    game_time: &Arc<AtomicI64>,
) -> Option<EnergyHandlerManager> {
    let supported_sides: Option<&[RelativeSide]> = match machine {
        TransferMachine::ElectricPump(_) | TransferMachine::FluidicPlenisher(_) => {
            Some(&[RelativeSide::Back])
        }
        TransferMachine::DimensionalStabilizer(_) => None,
        _ => return None,
    };
    let facing_ref = Arc::clone(facing);
    let holder = BasicSingleHolder::new(
        machine.base().energy_container(),
        Arc::new(move || u8_to_direction(facing_ref.load(Ordering::Relaxed))),
        None,
        None,
        supported_sides,
    );
    let clock = Arc::clone(game_time);
    Some(EnergyHandlerManager::new(Arc::new(holder), move || {
        clock.load(Ordering::Relaxed)
    }))
}

/// One transfer machine as this table's value: its own class and C3's tick order over it.
struct TransferTile {
    machine: TransferMachine,
    facing: Arc<AtomicU8>,
    game_time: Arc<AtomicI64>,
    fixed_energy: Option<EnergyHandlerManager>,
}

impl TransferTile {
    /// The machine's value.
    fn new(machine: TransferMachine) -> Self {
        let facing = Arc::new(AtomicU8::new(direction_to_u8(Direction::North)));
        let game_time = Arc::new(AtomicI64::new(0));
        let fixed_energy = fixed_energy_handler(&machine, &facing, &game_time);
        Self {
            machine,
            facing,
            game_time,
            fixed_energy,
        }
    }
}

impl MachineTile for TransferTile {
    fn facts(&self) -> TileFacts {
        self.machine.base().facts
    }

    fn state(&self) -> SharedState {
        self.machine.base().state.clone_handle()
    }

    fn attributes(&self) -> &AttributeSet {
        self.machine.base().attributes
    }

    fn energy_container(&self) -> Option<Arc<dyn EnergyContainer>> {
        self.machine
            .base()
            .has_energy()
            .then(|| self.machine.base().energy_container())
    }

    fn bind_energy_handler(
        &self,
        sides: Arc<dyn SideConfiguration>,
    ) -> Option<&EnergyHandlerManager> {
        self.fixed_energy
            .as_ref()
            .or_else(|| self.machine.base().bind_energy_handler(sides))
    }

    fn energy_handler(&self) -> Option<&EnergyHandlerManager> {
        self.fixed_energy
            .as_ref()
            .or_else(|| self.machine.base().energy_handler())
    }

    /// A transfer machine's own tick reads its level and position, which this host-only entry does
    /// not carry: [`Self::tick_server`]'s `on_update_server` is where the class ticks (and C3's
    /// order is the same either way).
    fn run(&mut self, _host: &mut dyn ServerHost) -> bool {
        false
    }

    fn tick_server(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        state: BlockState,
    ) -> bool {
        if let Some(facing) = MachineTile::attributes(self).facing(&*host, state) {
            self.facing
                .store(direction_to_u8(facing), Ordering::Relaxed);
        }
        mekanism_tile::tick::run(host, self, level, pos, state)
    }

    fn save(&self, tag: &mut Compound) {
        self.machine.base().save(tag);
        self.machine.save_fields(tag);
    }

    fn save_with_host(&self, host: &dyn mod_api::LevelHost, tag: &mut Compound) {
        self.machine.base().save_with_host(host, tag);
        self.machine.save_fields(tag);
    }

    fn load(&mut self, host: &mut dyn ServerHost, tag: &Compound) {
        // The machine's own `loadAdditional` reads the level and the registry through `host`, so
        // the compound is applied here, at the load, and not at the first tick.
        self.machine.load(&*host, tag);
    }

    /// The transfer machines' own GUI arms: the separator's gas modes (`IHasGasMode`), the rotary
    /// condensentrator's mode (`IHasMode`) and the stabilizer's chunk grid, which run before the
    /// base tile's.
    fn gui_arms(&mut self) -> Option<&mut dyn mekanism_tile::gui_interaction::GuiArms> {
        Some(self.machine.gui_arms())
    }

    /// The values the machine's menu tracks (`MekanismContainer.addContainerTrackers`): the base
    /// tile's list, then the class's own values, in Java's order.
    fn track_container(&self, tracked: &mut TrackedList) {
        self.machine.track_container(tracked);
    }

    /// The machine's own tracked scalar, read by the name its menu tracks it under
    /// (`SyncableInt.create(this::getX, …)`): W41's seam (`MenuPlan::track_machine`).
    fn menu_value(&self, name: &str) -> Option<MenuScalar> {
        self.machine.menu_value(name)
    }

    /// The machine's upgrade component (`IUpgradeTile.getComponent`): the one `Upgrades::for_block`
    /// built for its block type, `None` for a block without upgrade support.
    fn upgrades(&self) -> Option<TileComponentUpgrade> {
        self.machine.upgrades()
    }

    fn recipe_containers(&self) -> Option<mekanism_tile::menu_data::RecipeContainers> {
        // Only these two recipe types consume and produce items (chamber:137, nucleosynthesizer:124).
        match &self.machine {
            TransferMachine::PressurizedReactionChamber(_)
            | TransferMachine::Nucleosynthesizer(_) => self.machine.base().recipe_containers(),
            _ => None,
        }
    }

    fn container_slots(&self) -> Vec<Arc<mekanism_inventory::slot::BasicInventorySlot>> {
        self.machine.base().slots.container_slots()
    }

    /// The machine's fluid tanks (`getFluidTanks`): the machine's own slot list, in the order
    /// `tankId` counts them (the separator's water tank, the reaction chamber's, …).
    fn fluid_tanks(&self) -> Vec<Arc<dyn ResourceContainer<FluidResource>>> {
        super::fluid_tank_handles(self.machine.base().slots.fluid_tanks())
    }

    /// The machine's chemical tanks (`getChemicalTanks`): the separator's left tank, then its
    /// right (`TileEntityElectrolyticSeparator.java:197-198`), and every other class's in its own
    /// slot order.
    fn chemical_tanks(&self) -> Vec<Arc<dyn ResourceContainer<ChemicalResource>>> {
        super::chemical_tank_handles(self.machine.base().slots.chemical_tanks())
    }
}

impl TileTick for TransferTile {
    fn facts(&self) -> TileFacts {
        MachineTile::facts(self)
    }

    fn state(&self) -> SharedState {
        MachineTile::state(self)
    }

    fn attributes(&self) -> &AttributeSet {
        MachineTile::attributes(self)
    }

    /// `TileComponentUpgrade.tickServer`, then the class's own recalculate when it asks: step 3 of
    /// C3's order installs, and the machine's numbers follow in the same tick, before step 7's
    /// work (`TileComponentUpgrade.java:146-152`'s `setUpgrades` → `recalculateUpgrades`, the same
    /// one-tick flag `docs/gaps/port-w50.md` records).
    fn tick_upgrades(&mut self, host: &mut dyn ServerHost, _level: LevelRef, _pos: [i32; 3]) {
        let Some(upgrades) = self.machine.base().upgrades.component().cloned() else {
            return;
        };
        upgrades.tick_server(host);
        if upgrades.take_recalculated() {
            self.machine.recalculate_upgrades();
        }
    }

    fn on_update_server(
        &mut self,
        host: &mut dyn ServerHost,
        level: LevelRef,
        pos: [i32; 3],
        _state: BlockState,
    ) -> bool {
        self.machine.tick(host, MachinePlace::new(level, pos))
    }

    fn check_energy_tick(&mut self, host: &mut dyn ServerHost, level: LevelRef, _pos: [i32; 3]) {
        if self.energy_handler().is_some() {
            if let Some(time) = level.game_time(host) {
                self.game_time.store(time, Ordering::Relaxed);
                if let Some(manager) = &self.fixed_energy {
                    manager.last_energy_tracker().check_tick_changed();
                } else {
                    self.machine.base().check_energy_tick(time);
                }
            } else {
                log::warn!("Cannot rotate received energy without the resident level time");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use mod_api::testing::FakeHost;
    use mod_api::{JavaString, Tag};

    /// MekanismContainerTypes.java:117–121,130,134,140,143,153 registers tile containers.
    /// MekanismTileContainer.java:71–90 adds both upgrade slots before getInitialInventory.
    /// Each coordinate identifies the slot allocated by the Java constructor at that index.
    #[test]
    fn transfer_handlers_match_java_slots_and_automation_roles() {
        let pump = &[(28, 20), (28, 51), (143, 35)][..];
        let mut host = host();
        for (name, coords, inserts, extracts) in [
            // TileEntityElectricPump:136–141 and FluidicPlenisher:115–120.
            ("electric_pump", pump, &[0, 2][..], &[0, 1, 2][..]),
            ("fluidic_plenisher", pump, &[0, 2], &[0, 1, 2]),
            // TileEntityRotaryCondensentrator:132,192–201.
            (
                "rotary_condensentrator",
                &[(5, 25), (5, 56), (155, 25), (155, 56), (155, 5)],
                &[0, 1, 2, 3, 4],
                &[0, 1, 2, 3, 4],
            ),
            // TileEntityElectrolyticSeparator:151–155,209–218.
            (
                "electrolytic_separator",
                &[(26, 35), (59, 52), (101, 52), (143, 35)],
                &[0, 1, 2, 3],
                &[0, 1, 2, 3],
            ),
            // TileEntityPressurizedReactionChamber:125,172–181.
            (
                "pressurized_reaction_chamber",
                &[(54, 40), (116, 40), (141, 22)],
                &[0, 2],
                &[1, 2],
            ),
            // TileEntitySolarNeutronActivator:100,127–135.
            (
                "solar_neutron_activator",
                &[(5, 56), (155, 56)],
                &[0, 1],
                &[0, 1],
            ),
            // TileEntityAntiprotonicNucleosynthesizer:115,151–161.
            (
                "antiprotonic_nucleosynthesizer",
                &[(6, 69), (26, 40), (152, 40), (173, 69)],
                &[0, 1, 3],
                &[0, 2, 3],
            ),
            // TileEntityDimensionalStabilizer:85–88.
            ("dimensional_stabilizer", &[(143, 35)], &[0], &[0]),
        ] {
            let id = format!("mekanism:{name}");
            let machine = E3c.machine_value(&mut host, &id, [0; 3], None).unwrap();
            let layout = E3c.storage_layout(&id).unwrap();
            let handlers = machine.container_slots();
            assert_eq!(
                (layout.inputs, layout.outputs),
                (inserts, extracts),
                "{name}"
            );
            assert_eq!(&layout.block_slots[..2], &[None, None], "{name}");
            assert_eq!(layout.block_slots.len(), 2 + coords.len(), "{name}");
            assert_eq!(handlers.len(), coords.len(), "{name}");
            for (i, (&expected, slot)) in coords.iter().zip(handlers).enumerate() {
                assert_eq!(layout.block_slots[i + 2], Some(i), "{name}");
                assert_eq!((slot.gui_x(), slot.gui_y()), expected, "{name} handler {i}");
            }
        }
    }

    /// A host for the build-and-load path: Java's `loadAdditional` reads the level and the registry
    /// through one.
    fn host() -> mod_api::testing::FakeHost {
        mod_api::testing::FakeHost::new()
    }
    /// Every transfer machine whose screen this package draws builds its elements, and the
    /// stabilizer — `GuiDimensionalStabilizer`, which is not one of the machine screens — answers
    /// none, so the catalog keeps the panel its own package registers.
    #[test]
    fn every_transfer_screen_but_the_stabilizers_builds_its_elements() {
        for id in MACHINE_TILES {
            let elements = E3c.elements(id);
            if id == "mekanism:dimensional_stabilizer" {
                assert!(elements.is_none(), "{id}'s screen is another package's");
                continue;
            }
            assert!(elements.is_some(), "{id} built no elements");
            let tracked = E3c
                .tracked_slots(id)
                .unwrap_or_else(|| panic!("{id} tracks nothing"));
            assert!(tracked > 0, "{id} tracks no slots");
        }
        // A block this family does not drive answers nothing either way.
        assert!(E3c.elements("mekanism:teleporter").is_none());
        assert!(E3c.tracked_slots("mekanism:teleporter").is_none());
    }

    /// `MekanismBlocks`' machine rows and this table's list are the same transfer machines, in
    /// upstream order: a row here that C1 does not declare would leave a block entity with no
    /// block, and a machine C1 declares that is not here would be a block with no tile.
    #[test]
    fn the_e3c_table_names_c1s_transfer_machines() {
        for id in MACHINE_TILES {
            let block_type = mekanism_blocks::block_type(id)
                .unwrap_or_else(|| panic!("{id} is not a declared block type"));
            assert_eq!(block_type.tile_type(), Some(id), "{id}");
        }
        // `MekanismBlocks.java`'s rows, by line: the electric pump, the rotary condensentrator, the
        // electrolytic separator, the pressurized reaction chamber, the fluidic plenisher, the solar
        // neutron activator, the antiprotonic nucleosynthesizer and the dimensional stabilizer.
        assert_eq!(
            MACHINE_TILES,
            [
                "mekanism:electric_pump",
                "mekanism:rotary_condensentrator",
                "mekanism:electrolytic_separator",
                "mekanism:pressurized_reaction_chamber",
                "mekanism:fluidic_plenisher",
                "mekanism:solar_neutron_activator",
                "mekanism:antiprotonic_nucleosynthesizer",
                "mekanism:dimensional_stabilizer",
            ]
        );
    }

    /// Every row of this family builds its machine, and a block it does not drive builds none here
    /// (another family's machine, a block no family drives, a vanilla block).
    #[test]
    fn every_row_builds_a_machine_and_no_other_block_does() {
        for id in MACHINE_TILES {
            let machine = E3c.machine_value(&mut host(), id, [0, 0, 0], None);
            assert!(machine.is_some(), "{id} built no machine");
        }
        for id in [
            "mekanism:chemical_crystallizer",
            "mekanism:teleporter",
            "minecraft:furnace",
        ] {
            assert!(
                E3c.machine_value(&mut host(), id, [0, 0, 0], None)
                    .is_none(),
                "{id} is not one of E3c's machines"
            );
        }
    }

    /// `TileEntityRotaryCondensentrator.readSustainedData`'s own key, `mode`
    /// (`TileEntityRotaryCondensentrator.java:238`, `MODE`): the saved direction comes back out of
    /// the compound the machine loads, so a reloaded condensentrator keeps the way it was left.
    #[test]
    fn a_transfer_machines_own_saved_keys_round_trip() {
        let mut saved = Compound::default();
        saved.insert(JavaString::from("mode"), Tag::Byte(1));
        let machine = E3c
            .machine_value(
                &mut host(),
                "mekanism:rotary_condensentrator",
                [0, 0, 0],
                Some(&saved),
            )
            .expect("the rotary condensentrator is declared");
        let mut out = Compound::default();
        machine.save(&mut out);
        assert_eq!(
            out.get(&JavaString::from("mode")),
            Some(&Tag::Byte(1)),
            "the saved mode, written back"
        );
    }

    /// TileComponentUpgrade.java:257–262 and IListContainerType.java:80–108 save the
    /// upgrade output at component index 1. The rotary's gas result also has handler index
    /// 1 (TileEntityRotaryCondensentrator.java:195), and its mode is saved separately (:238).
    #[test]
    fn rotary_saves_its_upgrade_output_alongside_the_engine_inventory_and_mode() {
        let mut host = host();
        let block = "mekanism:rotary_condensentrator";
        let result = Tag::List(vec![Tag::compound([
            ("Slot", Tag::Byte(1)),
            ("id", Tag::String("minecraft:stone".into())),
            ("count", Tag::Int(3)),
        ])]);
        let mut saved = Compound::from([("mode".into(), Tag::Byte(1))]);
        let machine = E3c
            .machine_value(&mut host, block, [0; 3], Some(&saved))
            .unwrap();
        let upgrade = upgrade_stack(mekanism_api::upgrade::ids::SPEED);
        put(
            machine.upgrades().unwrap().output_slot().base(),
            upgrade.clone(),
        );
        saved.insert("Items".into(), result.clone());
        machine.save_with_host(&host, &mut saved);
        assert_eq!(saved.get(&"Items".into()), Some(&result));
        let rows = saved
            .get(&"component_upgrade".into())
            .unwrap()
            .get("items")
            .unwrap();
        let Tag::List(rows) = rows else {
            panic!("expected upgrade items")
        };
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].get("container"), Some(&Tag::Byte(1)));
        let loaded = E3c
            .machine_value(&mut host, block, [0; 3], Some(&saved))
            .unwrap();
        let component = loaded.upgrades().unwrap();
        assert!(component.input_slot().base().is_empty());
        assert_eq!(
            component.output_slot().base().as_item_stack(),
            Some(upgrade)
        );
        assert_eq!(
            loaded.menu_value(rotary::MODE),
            Some(MenuScalar::Bool(true))
        );
    }

    /// A machine whose own load reads the level and the registry (the plenisher's and the
    /// separator's do) applies its compound **at the load**, because `MachineTile::load` carries the
    /// host `block_entity_on_load` holds: a save right after the load already writes the machine's
    /// own keys (`TileEntityMekanism.loadAdditional` runs before the first tick).
    #[test]
    fn a_host_reading_load_applies_at_the_load() {
        let machine = machine("mekanism:fluidic_plenisher", 0, Recipes::installed())
            .expect("the fluidic plenisher is declared");
        let mut tile = TransferTile::new(machine);

        let mut saved = Compound::default();
        saved.insert(JavaString::from("finished"), Tag::Byte(1));
        MachineTile::load(&mut tile, &mut FakeHost::new(), &saved);

        let mut after = Compound::default();
        MachineTile::save(&tile, &mut after);
        assert_eq!(
            after.get(&JavaString::from("finished")),
            Some(&Tag::Byte(1)),
            "the completed fill survives the load"
        );
        assert_eq!(
            after.get(&JavaString::from("redstone")),
            Some(&Tag::Byte(0)),
            "the base's own keys are the machine's, written by the load itself"
        );
    }

    /// A machine's supported upgrades are its block type's tag members, read from the component the
    /// family built (`Upgrades::for_block`): the pump's tag names the filter, the stabilizer's names
    /// energy alone, the nucleosynthesizer's names no energy at all
    /// (`MekanismTags.Upgrades`, `data/mekanism/tags/mekanism/upgrade/upgrade_support/*.json`).
    #[test]
    fn a_machines_upgrades_are_its_block_types_tag() {
        for (id, tag) in [
            (
                "mekanism:electric_pump",
                "mekanism:upgrade_support/electric_pump",
            ),
            (
                "mekanism:dimensional_stabilizer",
                "mekanism:upgrade_support/dimensional_stabilizer",
            ),
            (
                "mekanism:antiprotonic_nucleosynthesizer",
                "mekanism:upgrade_support/nucleosynthesizer",
            ),
            (
                "mekanism:pressurized_reaction_chamber",
                "mekanism:upgrade_support/default_machine",
            ),
        ] {
            let machine = machine(id, 0, Recipes::installed())
                .unwrap_or_else(|| panic!("{id} built no machine"));
            let component = machine
                .upgrades()
                .unwrap_or_else(|| panic!("{id} has no upgrade component"));
            assert_eq!(component.supported_types(), tag, "{id}'s support tag");
        }
    }

    /// An installed upgrade reaches the class's own recalculate, not only the base machine's: the
    /// pump's operation length follows the speed upgrade through
    /// `TileEntityElectricPump.recalculateUpgrades`, which sets
    /// `ticksRequired = UpgradeUtils.getTicks(BASE_TICKS_REQUIRED, speed, totalInstalled)`
    /// (`TileEntityElectricPump.java:393-400`).
    ///
    /// `TileEntityElectricPump.BASE_TICKS_REQUIRED = 19` (`:83`), so one speed upgrade out of eight
    /// gives `19 * 10^(-1/8)` = 14.248 and `clampToInt` truncates to 14
    /// (`UpgradeUtils.java:75-86`). The install lands on the twenty-first tick
    /// (`TileComponentUpgrade.UPGRADE_TICKS_REQUIRED = 20`, `TileComponentUpgrade.java:87-96`).
    #[test]
    fn an_install_reaches_the_pumps_own_ticks_in_the_same_tick() {
        // The install asks the live `mekanism:upgrade` tags (`TileComponentUpgrade.java:213`);
        // the pump's shipped `electric_pump.json` lists `mekanism:speed`.
        let mut host = mekanism_test_host::TestHost::default();
        let machine = machine("mekanism:electric_pump", 0, Recipes::installed())
            .expect("the electric pump is declared");
        let component = machine
            .upgrades()
            .expect("the electric pump supports upgrades");
        let mut tile = TransferTile::new(machine);
        assert_eq!(pump_ticks(&tile), 19);
        put(
            component.input_slot().base(),
            upgrade_stack(mekanism_api::upgrade::ids::SPEED),
        );
        host.registry_entry_tags
            .entry(mekanism_api::registries::keys::UPGRADES.to_owned())
            .or_default()
            .entry(mekanism_api::upgrade::ids::SPEED.to_owned())
            .or_default()
            .insert(component.supported_types().to_owned());

        let mut installed_on = None;
        for tick in 1..=21 {
            TileTick::tick_upgrades(&mut tile, &mut host, level(), [0, 0, 0]);
            if component.upgrades_of(mekanism_api::upgrade::ids::SPEED) == 1 {
                installed_on.get_or_insert(tick);
            }
        }
        assert_eq!(installed_on, Some(21), "the install tick");
        assert_eq!(pump_ticks(&tile), 14);
    }

    /// The pump's operation length (`TileEntityElectricPump.ticksRequired`).
    fn pump_ticks(tile: &TransferTile) -> i32 {
        match &tile.machine {
            TransferMachine::ElectricPump(pump) => pump.ticks_required(),
            _ => panic!("the value is not the electric pump"),
        }
    }

    /// A stack of `minecraft:stick` carrying an upgrade type, which is the item an upgrade is
    /// installed as (`IUpgradeHelper.asStack`: an `ItemUpgrade` sets
    /// `MekanismDataComponents.UPGRADE_TYPE`).
    fn upgrade_stack(upgrade: &str) -> mod_api::ItemStack {
        use mod_api::prelude::ItemsHost;
        let id = mod_api::Identifier::parse("minecraft:stick").expect("a valid item id");
        let mut host = FakeHost::new();
        crate::test_items::resolve(&mut host);
        let key = host.item_key(&id).expect("the resolved test item");
        let mut stack = mod_api::ItemStack::new(key, 1).expect("a positive count");
        let mut patch = Compound::new();
        patch.insert(
            JavaString::from("mekanism:upgrade_type"),
            Tag::String(JavaString::from(upgrade)),
        );
        stack
            .apply_components(&patch)
            .expect("the upgrade type applies");
        stack
    }

    /// Puts `stack` in `slot` directly, as a player shift-clicking it in would (`setContents`).
    fn put(slot: &mekanism_inventory::slot::BasicInventorySlot, stack: mod_api::ItemStack) {
        let resource = mod_api::ItemResource::of(&stack);
        let contents =
            mekanism_api::resource::LargeResourceStack::of(resource, i64::from(stack.count()))
                .expect("a positive count");
        let _ = slot.set_contents(contents, None);
    }

    /// A level handle for the upgrade tick.
    fn level() -> mod_api::LevelRef {
        mod_api::LevelRef::new(
            mod_api::WorldEpoch::new(1),
            mod_api::DimensionKey::OVERWORLD,
        )
    }

    #[test]
    fn powered_transfer_tiles_expose_energy_and_sna_back_face_is_input() {
        let mut h = host();
        for id in MACHINE_TILES {
            let tile = E3c.machine_value(&mut h, id, [0, 64, 0], None).unwrap();
            if id == "mekanism:solar_neutron_activator" {
                assert!(tile.energy_container().is_none(), "{id} is unpowered");
                assert!(
                    tile.energy_handler().is_none(),
                    "{id} has no energy handler"
                );
            } else {
                assert!(tile.energy_container().is_some(), "{id} is powered");
            }
        }
        // ElectricPump / FluidicPlenisher: Back-only fixed energy handler (North -> Back = South).
        for id in ["mekanism:electric_pump", "mekanism:fluidic_plenisher"] {
            let tile = E3c.machine_value(&mut h, id, [0, 64, 0], None).unwrap();
            let handler = tile.energy_handler().expect("fixed-side energy handler");
            assert!(handler.resolve(Some(Direction::South)).is_some(), "{id}");
            assert!(handler.resolve(Some(Direction::North)).is_none(), "{id}");
        }
        // DimensionalStabilizer: all six sides accept energy.
        let stab = E3c
            .machine_value(&mut h, "mekanism:dimensional_stabilizer", [0, 64, 0], None)
            .unwrap();
        let stab_handler = stab.energy_handler().expect("stabilizer energy handler");
        for dir in [
            Direction::Down,
            Direction::Up,
            Direction::North,
            Direction::South,
            Direction::West,
            Direction::East,
        ] {
            assert!(stab_handler.resolve(Some(dir)).is_some());
        }
        // SolarNeutronActivator Back face is INPUT (handler 0) per AttachedSideConfig.SNA.
        assert_eq!(ACTIVATOR_FACES[3], Face::input(&[0]));
    }
}
