// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TileEntityElectrolyticSeparator`: splitting a fluid into two chemicals (`mekanism:separating`).
//!
//! Water in, hydrogen and oxygen out — or heavy water in, deuterium and oxygen. The two outputs go
//! to their own tanks, each of which dumps its contents on the player's command (`idle`,
//! `dumping_excess`, `dumping`).
//!
//! It is an exponential machine with *variable* energy: a speed upgrade doubles the operations a
//! tick completes, and a hydrogen operation pays one tick's energy rather than one operation's, so
//! its buffer is scaled by the operations a tick as well. That policy is B1's
//! `ElectroSeparatorEnergyContainer`, which the machine builds with
//! [`EnergySpec::ElectrolyticSeparator`]; [`ElectrolyticSeparator::refresh_energy`] publishes the
//! selected recipe's multiplier and whether it makes hydrogen, then asks the container to
//! recalculate.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` | [`SEPARATOR_ERRORS`] |
//! | `MAX_GAS = 2_400`, `MAX_FLUID = 24 * BUCKET_VOLUME` | [`crate::tanks::SEPARATOR_MAX_GAS`], [`crate::tanks::SEPARATOR_MAX_FLUID`] |
//! | `BASE_DUMP_RATE = 8` | [`BASE_DUMP_RATE`] |
//! | `leftTank`/`rightTank` (`BasicChemicalTank.output`) | [`ElectrolyticSeparator::left_tank`], [`ElectrolyticSeparator::right_tank`] |
//! | `dumpLeft`/`dumpRight` (`GasMode`) | [`ElectrolyticSeparator::dump_left`], [`ElectrolyticSeparator::dump_right`] |
//! | `onCachedRecipeChanged`'s multiplier and hydrogen flag | [`ElectrolyticSeparator::tick`] over [`crate::recipe::upcoming_recipe`] |
//! | `handleTank`/`ChemicalUtils.dump` | [`ElectrolyticSeparator::dump_tank`] |

use std::sync::Arc;

use mekanism_api::PreconditionError;
use mekanism_api::chemical::{BasicChemicalTank, ChemicalResource, ChemicalTank};
use mekanism_api::energy::EnergyContainer;
use mekanism_api::resource::ResourceContainer;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_config::MekanismConfig;
use mekanism_containers::fluid::BasicFluidTank;
use mekanism_inventory::slot::{ChemicalInventorySlot, EnergyInventorySlot, FluidInventorySlot};
use mekanism_machine_screens::MachineReadout;
use mekanism_machine_screens::readout::{TankKind, tracked_tank};
use mekanism_machines::base::{
    EnergySpec, Machine, MachineListener, MachineSlots, Recipes, Upgrades,
};
use mekanism_machines::recipe::{MachineRecipe, ProgressMachine};
use mekanism_recipes::basic::BasicElectrolysisRecipe;
use mekanism_recipes::cache::{CachedRecipe, OneInputCachedRecipe, RecipeError};
use mekanism_recipes::electrolysis::ElectrolysisRecipe;
use mekanism_screens::screen::MekanismScreen;
use mekanism_tile::menu_data::{BaseValues, MenuPlan, MenuScalar, MenuValues, TrackedList, track};

use crate::Held;
use mekanism_util::chemical::{DumpMode, dump};
use mod_api::{BlockPos, JavaString, ServerHost, Tag};

use crate::handlers::{ElectrolysisOutput, FluidInputSlot};
use crate::tanks;

/// The errors the separator tracks, in menu order.
pub const SEPARATOR_ERRORS: [RecipeError; 6] = [
    RecipeError::NOT_ENOUGH_ENERGY,
    RecipeError::NOT_ENOUGH_ENERGY_REDUCED_RATE,
    RecipeError::NOT_ENOUGH_INPUT,
    RecipeError::create("mekanism:not_enough_space_left_output"),
    RecipeError::create("mekanism:not_enough_space_right_output"),
    RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
];

/// `TileEntityElectrolyticSeparator.MAX_GAS`: each output tank's capacity.
pub const MAX_GAS: i64 = tanks::SEPARATOR_MAX_GAS;

/// `TileEntityElectrolyticSeparator.BASE_DUMP_RATE`: how much a tank dumps a tick before speed
/// upgrades multiply it.
pub const BASE_DUMP_RATE: i32 = 8;

/// The block this machine is declared as.
pub const BLOCK_ID: &str = "mekanism:electrolytic_separator";

/// The menu's name for `getEnergyUsed`, which the server tracks and the energy tab reads
/// (`TileEntityExponentialMachine.java:79-81`).
pub const ENERGY_USED: &str = "energy_used";

/// The menu's name for `dumpLeft`, which the server tracks and the buttons read.
pub const DUMP_LEFT: &str = "dump_left";

/// The menu's name for `dumpRight`.
pub const DUMP_RIGHT: &str = "dump_right";

/// `GasMode.BY_ID`'s id of `mode` (`ByIdMap.continuous(GasMode::ordinal, values(), ZERO)`), which
/// is what a `SyncableEnum` carries: `DumpMode` is `mekanism-util`'s type, so the port tracks the
/// id rather than the enum and decodes it with [`dump_mode_from_id`] (`docs/gaps/port-w35.md`).
pub const fn dump_mode_id(mode: DumpMode) -> i32 {
    match mode {
        DumpMode::Idle => 0,
        DumpMode::DumpingExcess => 1,
        DumpMode::Dumping => 2,
    }
}

/// `GasMode.BY_ID.apply(id)`: an id above the three modes is `IDLE`, as `OutOfBoundsStrategy.ZERO`
/// answers.
pub const fn dump_mode_from_id(id: i32) -> DumpMode {
    match id {
        1 => DumpMode::DumpingExcess,
        2 => DumpMode::Dumping,
        _ => DumpMode::Idle,
    }
}

impl MachineRecipe for Held<BasicElectrolysisRecipe> {
    type Kind = ();

    fn find(machine: &Machine, _kind: (), _cache_index: i32) -> Option<Arc<Self>> {
        let fluid = machine.slots.fluid_input();
        let table = machine.table()?;
        table
            .separating
            .cache
            .find_first_recipe(&fluid)
            .map(|recipe| Arc::new(Held::new(Arc::clone(recipe))))
    }

    fn cached(
        machine: &Machine,
        _kind: (),
        _cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        let fluid = Arc::clone(
            machine
                .slots
                .fluid_tank
                .as_ref()
                .expect("the separator's fluid tank"),
        );
        let left = Arc::clone(machine.slots.tank.as_ref().expect("the left tank"));
        let right = Arc::clone(machine.slots.output_tank.as_ref().expect("the right tank"));
        Box::new(OneInputCachedRecipe::new(
            recipe,
            machine.viewers.predicate(),
            Box::new(FluidInputSlot::new(fluid, RecipeError::NOT_ENOUGH_INPUT)),
            Box::new(ElectrolysisOutput::new(
                left,
                RecipeError::create("mekanism:not_enough_space_left_output"),
                right,
                RecipeError::create("mekanism:not_enough_space_right_output"),
            )),
        ))
    }
}

/// The Electrolytic Separator (`TileEntityElectrolyticSeparator`).
pub struct ElectrolyticSeparator {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<Held<BasicElectrolysisRecipe>>,
    /// The water tank (`fluidTank`).
    pub fluid_tank: Arc<BasicFluidTank>,
    /// The left output tank, hydrogen for water (`leftTank`).
    pub left_tank: Arc<BasicChemicalTank>,
    /// The right output tank, oxygen for water (`rightTank`).
    pub right_tank: Arc<BasicChemicalTank>,
    /// The container that fills the water tank (26, 35).
    pub fluid_slot: Arc<FluidInventorySlot>,
    /// The container that empties the left tank (59, 52).
    pub left_output_slot: Arc<ChemicalInventorySlot>,
    /// The container that empties the right tank (101, 52).
    pub right_output_slot: Arc<ChemicalInventorySlot>,
    /// The charging slot (143, 35).
    pub energy_slot: Arc<EnergyInventorySlot>,
    /// `dumpLeft`.
    pub dump_left: DumpMode,
    /// `dumpRight`.
    pub dump_right: DumpMode,
    /// `clientEnergyUsed`: the energy `updateAndProcessRecipe` measured leaving the buffer on the
    /// last tick, which `getEnergyUsed` answers and the energy tab shows
    /// (`TileEntityExponentialMachine.java:39-63`).
    client_energy_used: i32,
    /// `recipeEnergyMultiplier`: the selected recipe's `energy_multiplier`.
    recipe_energy_multiplier: i32,
    /// `isMakingHydrogen`: whether the selected recipe makes hydrogen.
    making_hydrogen: bool,
    /// `dumpRate`: `BASE_DUMP_RATE * baselineMaxOperations`.
    dump_rate: i32,
    /// The recipe the state above was taken from, so a change is noticed once.
    recipe: Option<Arc<Held<BasicElectrolysisRecipe>>>,
    /// `canFunction()`'s own half for this tick, which the cache cannot read yet.
    function_allowed: bool,
}

impl ElectrolyticSeparator {
    /// The machine at Java's slot coordinates.
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type(BLOCK_ID).expect("a declared machine");
        let listener = MachineListener::new();
        let fluid_tank = tanks::separator_fluid_tank(&recipes, Some(listener.contents()));
        let left_tank = tanks::output_gas_tank(MAX_GAS, Some(listener.contents()));
        let right_tank = tanks::output_gas_tank(MAX_GAS, Some(listener.contents()));
        let dynamic_fluid: Arc<dyn mekanism_api::fluid::FluidTank> =
            Arc::clone(&fluid_tank) as Arc<dyn mekanism_api::fluid::FluidTank>;
        let fluid_slot = FluidInventorySlot::fill(dynamic_fluid, Some(listener.contents()), 26, 35);
        let dynamic_left: Arc<dyn ChemicalTank> = Arc::clone(&left_tank) as Arc<dyn ChemicalTank>;
        let left_output_slot =
            ChemicalInventorySlot::drain(dynamic_left, Some(listener.contents()), 59, 52);
        let dynamic_right: Arc<dyn ChemicalTank> = Arc::clone(&right_tank) as Arc<dyn ChemicalTank>;
        let right_output_slot =
            ChemicalInventorySlot::drain(dynamic_right, Some(listener.contents()), 101, 52);
        let slots = MachineSlots::of(
            Some(Arc::clone(fluid_slot.handler().base())),
            Some(Arc::clone(left_output_slot.handler().base())),
        )
        .with_tank(Arc::clone(&left_tank))
        .with_chemical_output(Arc::clone(&right_output_slot), Arc::clone(&right_tank))
        // `getFluidTanks()`' order for the menu: the water tank is filled by its slot, which
        // `with_fluid` would also declare as the machine's fluid slot, and the menu reads only the
        // list (`docs/gaps/port-w32.md`).
        .with_fluid_tank_order(vec![Arc::clone(&fluid_tank)]);
        let mut machine = Machine::with_recipes(
            block_type,
            &SEPARATOR_ERRORS,
            1,
            slots,
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?
        .with_energy_spec(EnergySpec::ElectrolyticSeparator)?
        .with_exponential_speed();
        machine.slots.fluid_tank = Some(Arc::clone(&fluid_tank));
        machine.slots.fluid = Some(Arc::clone(&fluid_slot));
        let energy_slot = EnergyInventorySlot::fill_or_convert(
            machine.energy_container(),
            Arc::new(mekanism_machines::conversions::EnergyConversionTable::new(
                recipes,
            )),
            Some(listener.contents()),
            143,
            35,
        );
        machine.slots = machine
            .slots
            .with_energy(Arc::clone(&energy_slot))
            .with_container_slot_order(vec![
                Arc::clone(fluid_slot.handler().base()),
                Arc::clone(left_output_slot.handler().base()),
                Arc::clone(right_output_slot.handler().base()),
                Arc::clone(energy_slot.base()),
            ]);
        let separator = Self {
            machine: ProgressMachine::new(machine, ()),
            fluid_tank,
            left_tank,
            right_tank,
            fluid_slot,
            left_output_slot,
            right_output_slot,
            energy_slot,
            dump_left: DumpMode::Idle,
            dump_right: DumpMode::Idle,
            client_energy_used: 0,
            recipe_energy_multiplier: 1,
            making_hydrogen: false,
            dump_rate: BASE_DUMP_RATE,
            recipe: None,
            function_allowed: true,
        };
        separator.refresh_energy();
        Ok(separator)
    }

    /// `onUpdateServer`: the selected recipe's own numbers, the container moves, the recipe loop,
    /// then each tank's dump.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.sync_recipe(host);
        // `canFunction()`: the machine cannot run while both sides are at their dumping-excess
        // target. The base's cache gate is redstone alone until a machine's own gate lands
        // (docs/gaps/port-e3c.md), so the answer is kept for the caller and the screen.
        self.function_allowed = self.dumping_excess_allows(host);
        self.fluid_slot.fill_tank_in_place(host);
        self.left_output_slot.drain_tank_in_place(host);
        self.right_output_slot.drain_tank_in_place(host);
        // `TileEntityExponentialMachine.updateAndProcessRecipe` reads `prev` between
        // `super.onUpdateServer`'s container moves and the recipe loop
        // (`TileEntityExponentialMachine.java:39-46`), so the machine's own tick is split there,
        // as the nucleosynthesizer's is.
        self.machine.machine.fill_containers(host);
        let before = self.machine.machine.energy.amount_as_long();
        let ran = self.machine.process(host);
        let after = self.machine.machine.energy.amount_as_long();
        // The else branch is Java's: a tick with no cached recipe spent nothing.
        self.client_energy_used = if ran {
            i64::from(0).max(before - after).min(i64::from(i32::MAX)) as i32
        } else {
            0
        };
        self.dump_tank(host, Arc::clone(&self.left_tank), self.dump_left);
        self.dump_tank(host, Arc::clone(&self.right_tank), self.dump_right);
        // `process`'s answer is whether a recipe ran, not whether an update packet is wanted
        // (`TileEntityMekanism.onUpdateServer`).
        false
    }

    /// `onCachedRecipeChanged`: the selected recipe's energy multiplier and whether it is making
    /// hydrogen, taken before this tick's cache rebuild so the tick runs at the new recipe's rates.
    fn sync_recipe(&mut self, host: &dyn mod_api::Host) {
        let _ = host;
        let next = crate::recipe::upcoming_recipe(&self.machine);
        if !crate::recipe::changed(self.recipe.as_ref(), next.as_ref()) {
            return;
        }
        match &next {
            Some(recipe) => {
                self.recipe_energy_multiplier = recipe.energy_multiplier();
                self.making_hydrogen = recipe.is_hydrogen_electrolysis();
            }
            None => {
                self.recipe_energy_multiplier = 1;
                self.making_hydrogen = false;
            }
        }
        self.recipe = next;
        self.refresh_energy();
    }

    /// `recalculateUpgrades`: the dump rate follows the exponential baseline
    /// (`BASE_DUMP_RATE * getBaselineMaxOperations()`), and the energy container's rates follow the
    /// upgrade.
    pub fn recalculate_upgrades(&mut self) {
        self.machine.recalculate_upgrades();
        let baseline = self.machine.machine.ticks.baseline_max_operations();
        self.dump_rate = BASE_DUMP_RATE.saturating_mul(baseline);
        self.refresh_energy();
    }

    /// The separator's energy numbers, as `ElectroSeparatorEnergyContainer` computes them: the
    /// container reads the recipe's multiplier as the base usage and, while the machine makes
    /// hydrogen, its base rate and its operation-scaled buffer
    /// (`ElectroSeparatorEnergyContainer.java:17-33`).
    pub fn refresh_energy(&self) {
        let readings = self.machine.machine.energy_readings();
        readings.set_recipe_energy_multiplier(self.recipe_energy_multiplier);
        readings.set_making_hydrogen(self.making_hydrogen);
        self.machine.machine.refresh_energy();
    }

    /// `handleTank`: dump the tank's excess the way its mode says
    /// (`ChemicalUtils.dump(tank, mode, dumpRate, general.chemicalAutoEjectRate)`).
    fn dump_tank(&self, host: &mut dyn ServerHost, tank: Arc<BasicChemicalTank>, mode: DumpMode) {
        if tank.is_empty() || mode == DumpMode::Idle {
            return;
        }
        // `ChemicalUtils.dump(tank, mode, dumpRate, general.chemicalAutoEjectRate)`: the tank's own
        // contents change inside the tick's root transaction.
        let _ = dump(
            host,
            None,
            &*tank,
            mode,
            i64::from(self.dump_rate),
            i64::from(MekanismConfig::general().chemical_auto_eject_rate.get()),
        );
    }

    /// `canFunction()`'s own half: at least one side is not at its dumping-excess target.
    pub fn dumping_excess_allows(&self, host: &dyn mod_api::Host) -> bool {
        self.dump_left != DumpMode::DumpingExcess
            || self.dump_right != DumpMode::DumpingExcess
            || !self.at_dumping_excess_target(host, &self.left_tank)
            || !self.at_dumping_excess_target(host, &self.right_tank)
    }

    /// `atDumpingExcessTarget`: the tank is at `capacity * general.dumpExcessKeepRatio`.
    fn at_dumping_excess_target(&self, host: &dyn mod_api::Host, tank: &BasicChemicalTank) -> bool {
        let stored = tank.as_stack();
        let capacity = tank.capacity_as_long(host, stored.resource());
        let target = capacity as f64 * MekanismConfig::general().dump_excess_keep_ratio.get();
        tank.amount_as_long() >= mekanism_api::math::clamp_to_long(target)
    }

    /// `nextMode(tank)`: the next dumping mode of the left (0) or right (1) tank, reporting whether
    /// the machine has one.
    pub fn next_mode(&mut self, tank: i32) -> bool {
        match tank {
            0 => {
                self.dump_left = next_dump_mode(self.dump_left);
                self.machine.machine.mark_dirty();
                true
            }
            1 => {
                self.dump_right = next_dump_mode(self.dump_right);
                self.machine.machine.mark_dirty();
                true
            }
            _ => false,
        }
    }

    /// `setLeftOutputDumpingMode`.
    pub fn set_dump_left(&mut self, mode: DumpMode) {
        if self.dump_left != mode {
            self.dump_left = mode;
            self.machine.machine.mark_dirty();
        }
    }

    /// `setRightOutputDumpingMode`.
    pub fn set_dump_right(&mut self, mode: DumpMode) {
        if self.dump_right != mode {
            self.dump_right = mode;
            self.machine.machine.mark_dirty();
        }
    }

    /// Whether `canFunction()` lets the machine run this tick, redstone aside.
    pub const fn function_allowed(&self) -> bool {
        self.function_allowed
    }

    /// `isMakingHydrogen`.
    pub const fn is_making_hydrogen(&self) -> bool {
        self.making_hydrogen
    }

    /// `getRecipeEnergyMultiplier`, for a test or a screen.
    pub const fn recipe_energy_multiplier(&self) -> i32 {
        self.recipe_energy_multiplier
    }

    /// The two dumping modes into their saved names (`idle`, `dumping_excess`, `dumping`).
    pub fn save(&self, tag: &mut mod_api::Compound) {
        self.machine.save(tag);
        self.save_fields(tag);
    }

    /// Writes this tile's fields after the base machine has saved its state and upgrades.
    pub fn save_fields(&self, tag: &mut mod_api::Compound) {
        tag.insert(
            JavaString::from(mekanism_api::serialization_constants::DUMP_LEFT),
            Tag::String(JavaString::from(dump_mode_name(self.dump_left))),
        );
        tag.insert(
            JavaString::from(mekanism_api::serialization_constants::DUMP_RIGHT),
            Tag::String(JavaString::from(dump_mode_name(self.dump_right))),
        );
    }

    /// `readSustainedData`, and the hydrogen check a load runs: a separator that loaded with
    /// hydrogen in a tank and no cached recipe assumes it was making it.
    pub fn load(&mut self, host: &dyn mod_api::Host, tag: &mod_api::Compound) {
        self.machine.machine.load_with_host(host, tag);
        self.dump_left = dump_mode_from(tag, mekanism_api::serialization_constants::DUMP_LEFT);
        self.dump_right = dump_mode_from(tag, mekanism_api::serialization_constants::DUMP_RIGHT);
        if !self.making_hydrogen {
            self.making_hydrogen = holds_hydrogen(host, &self.left_tank, &self.right_tank);
            self.refresh_energy();
        }
    }

    /// `getEnergyUsed`: the energy the last tick spent, which the energy tab shows.
    pub const fn energy_used(&self) -> i32 {
        self.client_energy_used
    }

    /// The values the separator's menu tracks: an exponential recipe machine's base list.
    ///
    /// `TileEntityExponentialMachine` also tracks `getEnergyUsed` when its usage varies, which this
    /// machine's does; [`Self::track_container`] adds it after the base list.
    pub fn tracked_values(&self) -> BaseValues {
        self.machine.machine.menu_values()
    }

    /// `TileEntityElectrolyticSeparator.addContainerTrackers`
    /// (`TileEntityElectrolyticSeparator.java:381-386`): the base list, `getEnergyUsed`
    /// (`TileEntityExponentialMachine.java:79-81`), then each tank's `GasMode`.
    pub fn track_container(&self, tracked: &mut TrackedList) -> MenuPlan {
        let mut plan = track(tracked, &self.tracked_values());
        plan.track_machine(tracked, ENERGY_USED, self.client_energy_used);
        plan.track_machine(tracked, DUMP_LEFT, dump_mode_id(self.dump_left));
        plan.track_machine(tracked, DUMP_RIGHT, dump_mode_id(self.dump_right));
        plan
    }

    /// The machine's own tracked scalars, by the names the menu tracks them under: `getEnergyUsed`
    /// (`TileEntityExponentialMachine.java:79-81`) and each tank's `GasMode` as its `BY_ID` id
    /// (`TileEntityElectrolyticSeparator.java:381-386`).
    pub fn menu_value(&self, name: &str) -> Option<MenuScalar> {
        match name {
            ENERGY_USED => Some(MenuScalar::Int(self.client_energy_used)),
            DUMP_LEFT => Some(MenuScalar::Int(dump_mode_id(self.dump_left))),
            DUMP_RIGHT => Some(MenuScalar::Int(dump_mode_id(self.dump_right))),
            _ => None,
        }
    }

    /// The layout of the values [`Self::track_container`] tracks, for the client's decode.
    pub fn menu_plan(&self) -> MenuPlan {
        let mut tracked = TrackedList::new();
        self.track_container(&mut tracked)
    }

    /// `GuiElectrolyticSeparator.addGuiElements`, over the values the menu tracks: the energy tab,
    /// the fluid input, the two small output tanks, the power bar, the two-way progress arrow and
    /// the two dump-mode buttons.
    pub fn add_elements(
        &self,
        screen: &mut MekanismScreen,
        read: &MachineReadout,
        values: &MenuValues,
        pos: BlockPos,
    ) {
        // `GuiEnergyTab.create` picks the `tile::getEnergyUsed` source for a machine whose usage
        // varies (`GuiEnergyTab.java:22-27`), which this one's does
        // (`TileEntityElectrolyticSeparator.java:147`).
        let used = values.clone();
        let read = read
            .clone()
            .with_energy_used(Arc::new(move || i64::from(used.i32_at(ENERGY_USED))));
        let fluid = tracked_tank(
            values,
            0,
            crate::tanks::SEPARATOR_MAX_FLUID,
            TankKind::Fluid,
        );
        let left = tracked_tank(values, 0, MAX_GAS, TankKind::Chemical);
        let right = tracked_tank(values, 1, MAX_GAS, TankKind::Chemical);
        let left_modes = values.clone();
        let right_modes = values.clone();
        let tanks = mekanism_machine_screens::chemical::SeparatorTanks {
            fluid: &fluid,
            left: &left,
            right: &right,
        };
        let modes = mekanism_machine_screens::chemical::SeparatorModes {
            left: move || dump_mode_from_id(left_modes.i32_at(DUMP_LEFT)),
            right: move || dump_mode_from_id(right_modes.i32_at(DUMP_RIGHT)),
        };
        mekanism_machine_screens::chemical::electrolytic_separator(
            screen,
            &read,
            mekanism_machine_screens::chemical::SeparatorErrors {
                left_output_space: RecipeError::create("mekanism:not_enough_space_left_output"),
                right_output_space: RecipeError::create("mekanism:not_enough_space_right_output"),
            },
            pos,
            tanks,
            modes,
        );
    }
}

/// `GasMode`'s saved name.
pub const fn dump_mode_name(mode: DumpMode) -> &'static str {
    match mode {
        DumpMode::Idle => "idle",
        DumpMode::DumpingExcess => "dumping_excess",
        DumpMode::Dumping => "dumping",
    }
}

/// `GasMode` from its saved name (`StringRepresentable.fromEnum`); an unknown or missing name is
/// `IDLE`, as `getOrDefault` does.
pub fn dump_mode_from(tag: &mod_api::Compound, key: &str) -> DumpMode {
    match tag.get(&JavaString::from(key)) {
        Some(Tag::String(name)) => match name.to_string_lossy().as_str() {
            "dumping_excess" => DumpMode::DumpingExcess,
            "dumping" => DumpMode::Dumping,
            _ => DumpMode::Idle,
        },
        _ => DumpMode::Idle,
    }
}

/// `IIncrementalEnum.getNext`: idle → dumping_excess → dumping → idle.
pub const fn next_dump_mode(mode: DumpMode) -> DumpMode {
    match mode {
        DumpMode::Idle => DumpMode::DumpingExcess,
        DumpMode::DumpingExcess => DumpMode::Dumping,
        DumpMode::Dumping => DumpMode::Idle,
    }
}

/// `checkHydrogenOnLoad`: whether either output tank holds hydrogen.
fn holds_hydrogen(
    host: &dyn mod_api::Host,
    left: &BasicChemicalTank,
    right: &BasicChemicalTank,
) -> bool {
    let Some(hydrogen) = ChemicalResource::parse(mekanism_api::chemical::ids::HYDROGEN) else {
        return false;
    };
    let _ = host;
    [left, right].iter().any(|tank| {
        tank.as_stack()
            .resource()
            .is_some_and(|stored| *stored == hydrogen)
    })
}
