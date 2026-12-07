// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `TileEntityPressurizedReactionChamber`: an item, a fluid and a chemical in, an item and/or a
//! chemical out (`mekanism:reaction`).
//!
//! What is special here is that the *recipe* sets two numbers the machine runs at: its duration
//! becomes the operation's base ticks (so the same chamber takes 100 ticks for one recipe and 900
//! for another), and its `energy_required` is added to the block type's energy per tick. Java reads
//! both in `onCachedRecipeChanged`; the port reads them through [`crate::recipe::upcoming_recipe`]
//! before the cache rebuilds, so the tick that changes recipe already runs at the new numbers.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` | [`REACTION_ERRORS`] |
//! | `BASE_DURATION = 5 * TICKS_PER_SECOND` | [`BASE_DURATION`] |
//! | `MAX_FLUID`/`MAX_GAS = 10 * BUCKET_VOLUME` | [`crate::tanks::REACTION_MAX_GAS`] |
//! | `inputFluidTank`/`inputGasTank`/`outputGasTank` | [`PressurizedReactionChamber::input_fluid_tank`] and friends |
//! | `onCachedRecipeChanged`'s duration and energy | [`PressurizedReactionChamber::sync_recipe`] |
//! | `MachineEnergyContainer.input(this, BASE_ENERGY_CALCULATOR, …)` | [`EnergySpec::RecipeEnergy`], which the machine builds in its constructor |

use std::sync::Arc;

use crate::Held;
use mekanism_api::PreconditionError;
use mekanism_api::chemical::{BasicChemicalTank, ChemicalResource, ChemicalStack, ChemicalTank};
use mekanism_api::resource::ResourceContainer;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_containers::fluid::BasicFluidTank;
use mekanism_inventory::slot::{
    ABSOLUTE_MAX_STACK_SIZE, EnergyInventorySlot, InputInventorySlot, OutputInventorySlot,
};
use mekanism_machine_screens::MachineReadout;
use mekanism_machine_screens::readout::{TankKind, tracked_tank};
use mekanism_machines::base::{
    EnergySpec, Machine, MachineListener, MachineSlots, Recipes, Upgrades,
};
use mekanism_machines::handlers::{ChemicalInputSlot, ItemInputSlot};
use mekanism_machines::recipe::{MachineRecipe, ProgressMachine};
use mekanism_recipes::basic::BasicPressurizedReactionRecipe;
use mekanism_recipes::cache::{CachedRecipe, PressurizedReactionCachedRecipe, RecipeError};
use mekanism_recipes::pressurized_reaction::PressurizedReactionRecipe;
use mekanism_screens::screen::MekanismScreen;
use mekanism_tile::menu_data::{BaseValues, MenuPlan, MenuValues, TrackedList};
use mod_api::{FluidStack, ItemStack, ServerHost};

use crate::handlers::{FluidInputSlot, ReactionOutput};
use crate::tanks;

/// The errors the reaction chamber tracks, in menu order.
pub const REACTION_ERRORS: [RecipeError; 7] = [
    RecipeError::NOT_ENOUGH_ENERGY,
    RecipeError::create("mekanism:not_enough_item_input"),
    RecipeError::create("mekanism:not_enough_fluid_input"),
    RecipeError::create("mekanism:not_enough_chemical_input"),
    RecipeError::create("mekanism:not_enough_space_item_output"),
    RecipeError::create("mekanism:not_enough_space_gas_output"),
    RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
];

/// `TileEntityPressurizedReactionChamber.BASE_DURATION`: five seconds, and the duration of a
/// machine with no recipe.
pub const BASE_DURATION: i32 = 100;

/// The block this machine is declared as.
pub const BLOCK_ID: &str = "mekanism:pressurized_reaction_chamber";

impl MachineRecipe for Held<BasicPressurizedReactionRecipe> {
    type Kind = ();

    fn find(machine: &Machine, _kind: (), _cache_index: i32) -> Option<Arc<Self>> {
        let item = machine.slots.item_input();
        let fluid = machine.slots.fluid_input();
        let chemical = machine.slots.chemical_input();
        let table = machine.table()?;
        table
            .reaction
            .cache
            .find_first_recipe(&item, &fluid, &chemical)
            .map(|recipe| Arc::new(Held::new(Arc::clone(recipe))))
    }

    fn cached(
        machine: &Machine,
        _kind: (),
        _cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        let item_slot = Arc::clone(machine.slots.input.as_ref().expect("the item input"));
        let output_slot = Arc::clone(machine.slots.output.as_ref().expect("the item output"));
        let fluid = Arc::clone(
            machine
                .slots
                .fluid_tank
                .as_ref()
                .expect("the fluid input tank"),
        );
        let gas = Arc::clone(
            machine
                .slots
                .tank
                .as_ref()
                .expect("the chemical input tank"),
        );
        let output_gas = Arc::clone(
            machine
                .slots
                .output_tank
                .as_ref()
                .expect("the chemical output tank"),
        );
        Box::new(PressurizedReactionCachedRecipe::new(
            recipe,
            machine.viewers.predicate(),
            Box::new(ItemInputSlot::new(
                item_slot,
                RecipeError::create("mekanism:not_enough_item_input"),
            )),
            Box::new(FluidInputSlot::new(
                fluid,
                RecipeError::create("mekanism:not_enough_fluid_input"),
            )),
            Box::new(ChemicalInputSlot::new(
                gas,
                RecipeError::create("mekanism:not_enough_chemical_input"),
            )),
            Box::new(ReactionOutput::new(
                output_slot,
                RecipeError::create("mekanism:not_enough_space_item_output"),
                output_gas,
                RecipeError::create("mekanism:not_enough_space_gas_output"),
            )),
        ))
    }
}

/// The Pressurized Reaction Chamber (`TileEntityPressurizedReactionChamber`).
pub struct PressurizedReactionChamber {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<Held<BasicPressurizedReactionRecipe>>,
    /// The fluid it reacts (`inputFluidTank`).
    pub input_fluid_tank: Arc<BasicFluidTank>,
    /// The chemical it reacts (`inputGasTank`).
    pub input_gas_tank: Arc<BasicChemicalTank>,
    /// The chemical it makes (`outputGasTank`).
    pub output_gas_tank: Arc<BasicChemicalTank>,
    /// The item input (54, 40).
    pub input_slot: Arc<InputInventorySlot>,
    /// The item output (116, 40).
    pub output_slot: Arc<OutputInventorySlot>,
    /// The charging slot (141, 22).
    pub energy_slot: Arc<EnergyInventorySlot>,
    /// `recipeEnergyRequired`: the selected recipe's own energy per tick.
    recipe_energy_required: i32,
    /// The recipe the numbers above came from.
    recipe: Option<Arc<Held<BasicPressurizedReactionRecipe>>>,
}

impl PressurizedReactionChamber {
    /// The chamber at Java's slot coordinates.
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type(BLOCK_ID).expect("a declared machine");
        let listener = MachineListener::new();
        // `inputFluidTank = BasicFluidTank.input(MAX_FLUID, (fluidType, _) ->
        // containsRecipeBAC(inputSlot.resource(), fluidType, inputGasTank.resource()), …)`.
        let input_fluid_tank = tanks::reaction_fluid_tank(
            tanks::REACTION_MAX_GAS,
            &recipes,
            Some(listener.contents()),
        );
        let output_gas_tank =
            tanks::output_gas_tank(tanks::REACTION_MAX_GAS, Some(listener.contents()));
        let validator_recipes = recipes.clone();
        let input_gas_tank = tanks::radioactive_input_tank(
            tanks::REACTION_MAX_GAS,
            Arc::clone(&output_gas_tank),
            move |_host: &dyn mod_api::Host, chemical: &ChemicalResource| {
                tanks::reaction_recipe_uses(&validator_recipes, chemical)
            },
            Some(listener.contents()),
        );
        let item_recipes = recipes.clone();
        let insert_recipes = recipes.clone();
        let gas = Arc::clone(&input_gas_tank);
        let fluid = Arc::clone(&input_fluid_tank);
        let input = InputInventorySlot::at_with_insert_predicate(
            ABSOLUTE_MAX_STACK_SIZE,
            move |item, _| {
                let gas = gas
                    .resource()
                    .map(|r| ChemicalStack::new(r.id().clone(), 1))
                    .unwrap_or_default();
                let fluid = fluid.resource().map(|r| r.to_stack(1));
                insert_recipes.table().is_some_and(|table| {
                    table
                        .reaction
                        .cache
                        .contains_input_abc(&item.to_stack(1), &fluid, &gas)
                })
            },
            move |_, item| {
                item_recipes
                    .table()
                    .is_some_and(|table| table.reaction.cache.contains_input_a(&item.to_stack(1)))
            },
            Some(listener.contents()),
            54,
            40,
        );
        let output = OutputInventorySlot::at(Some(listener.contents()), 116, 40);
        // The chamber's chemical input tank is the recipe's second chemical and its output tank is
        // the third: `MachineSlots`' `tank` and `output_tank`, and neither has an inventory slot.
        let slots = MachineSlots::of(
            Some(Arc::clone(input.base())),
            Some(Arc::clone(output.base())),
        )
        .with_tank(Arc::clone(&input_gas_tank))
        // `getChemicalTanks()`' order: `getInitialChemicalTanks` adds the input tank and then the
        // output one, and neither has an inventory slot, so the order is stated here
        // (`docs/gaps/port-w32.md`).
        .with_chemical_tank_order(vec![
            Arc::clone(&input_gas_tank),
            Arc::clone(&output_gas_tank),
        ])
        // `getFluidTanks()`' order for the menu, the same way round.
        .with_fluid_tank_order(vec![Arc::clone(&input_fluid_tank)]);
        let mut machine = Machine::with_recipes(
            block_type,
            &REACTION_ERRORS,
            BASE_DURATION,
            slots,
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?
        .with_energy_spec(EnergySpec::RecipeEnergy)?;
        machine.slots.fluid_tank = Some(Arc::clone(&input_fluid_tank));
        machine.slots.output_tank = Some(Arc::clone(&output_gas_tank));
        let energy_slot = EnergyInventorySlot::fill_or_convert(
            machine.energy_container(),
            Arc::new(mekanism_machines::conversions::EnergyConversionTable::new(
                recipes,
            )),
            Some(listener.contents()),
            141,
            22,
        );
        machine.slots.energy = Some(Arc::clone(&energy_slot));
        let chamber = Self {
            machine: ProgressMachine::new(machine, ()),
            input_fluid_tank,
            input_gas_tank,
            output_gas_tank,
            input_slot: input,
            output_slot: output,
            energy_slot,
            recipe_energy_required: 0,
            recipe: None,
        };
        chamber.refresh_energy();
        Ok(chamber)
    }

    /// `onUpdateServer`: the selected recipe's duration and energy, then the recipe loop. The
    /// chamber has no container slot that moves anything but the charging one.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.sync_recipe(host);
        self.machine.tick(host)
    }

    /// `onCachedRecipeChanged`: the recipe's duration becomes the operation's base ticks and its
    /// energy is added to the per-tick cost.
    fn sync_recipe(&mut self, host: &dyn mod_api::Host) {
        let next = crate::recipe::upcoming_recipe(&self.machine);
        if !crate::recipe::changed(self.recipe.as_ref(), next.as_ref()) {
            let _ = host;
            return;
        }
        let (duration, energy) = match &next {
            Some(recipe) => (recipe.duration(), recipe.energy_required()),
            None => (BASE_DURATION, 0),
        };
        self.recipe_energy_required = energy;
        self.recipe = next;
        // `baseTicksRequired = recipeDuration`, then `recalculateUpgrades` if it changed, which
        // also refreshes the energy container; otherwise only the container is updated.
        self.set_base_ticks_required(duration);
        self.refresh_energy();
    }

    /// `baseTicksRequired = base`, with the speed upgrade applied to it
    /// (`TileEntityPressurizedReactionChamber.onCachedRecipeChanged`).
    pub fn set_base_ticks_required(&mut self, base: i32) {
        if self.machine.machine.progress.base_ticks_required() == base {
            return;
        }
        self.machine.machine.progress = mekanism_tile::prefab::Progress::new(base);
        self.machine.recalculate_upgrades();
    }

    /// `getRecipeEnergyRequired`.
    pub const fn recipe_energy_required(&self) -> i32 {
        self.recipe_energy_required
    }

    /// `BASE_ENERGY_CALCULATOR = base + recipeEnergyRequired`
    /// (`TileEntityPressurizedReactionChamber.java:89,166-168`): the container adds the selected
    /// recipe's own energy to the block type's usage, upgraded the ordinary way.
    pub fn refresh_energy(&self) {
        self.machine
            .machine
            .energy_readings()
            .set_recipe_energy(self.recipe_energy_required);
        self.machine.machine.refresh_energy();
    }

    /// The values the chamber's menu tracks: a progress recipe machine's base list, which is the
    /// whole of `TileEntityPressurizedReactionChamber.addContainerTrackers` — it overrides none.
    pub fn tracked_values(&self) -> BaseValues {
        self.machine.machine.menu_values()
    }

    /// The chamber's tracked list: the base tile's alone
    /// (`TileEntityPressurizedReactionChamber` overrides no trackers).
    pub fn track_container(&self, tracked: &mut TrackedList) -> MenuPlan {
        self.machine.machine.track_container(tracked);
        self.machine.machine.menu_plan()
    }

    /// The layout of the values [`Self::track_container`] tracks, for the client's decode.
    pub fn menu_plan(&self) -> MenuPlan {
        self.machine.machine.menu_plan()
    }

    /// `GuiPRC.addGuiElements`' read of the tracked values: the chamber's own three recipe errors
    /// and its three tanks.
    pub fn add_elements(
        &self,
        screen: &mut MekanismScreen,
        read: &MachineReadout,
        values: &MenuValues,
    ) {
        let fluid = tracked_tank(values, 0, crate::tanks::REACTION_MAX_GAS, TankKind::Fluid);
        let chemical = tracked_tank(
            values,
            0,
            crate::tanks::REACTION_MAX_GAS,
            TankKind::Chemical,
        );
        let gas_out = tracked_tank(
            values,
            1,
            crate::tanks::REACTION_MAX_GAS,
            TankKind::Chemical,
        );
        mekanism_machine_screens::chemical::pressurized_reaction_chamber(
            screen,
            read,
            mekanism_machine_screens::chemical::PrcErrors {
                fluid_input: RecipeError::create("mekanism:not_enough_fluid_input"),
                chemical_input: RecipeError::create("mekanism:not_enough_chemical_input"),
                gas_output_space: RecipeError::create("mekanism:not_enough_space_gas_output"),
            },
            &fluid,
            &chemical,
            &gas_out,
        );
    }
}

/// `containsRecipeCAB`: whether a recipe takes this chemical with the item and fluid the machine
/// holds (the input tank's own insertion rule).
pub fn accepts_chemical_with(
    recipes: &Recipes,
    chemical: &ChemicalResource,
    item: Option<ItemStack>,
    fluid: Option<FluidStack>,
) -> bool {
    let stack = ChemicalStack::new(chemical.id().clone(), 1);
    recipes.table().is_some_and(|table| {
        table
            .reaction
            .cache
            .contains_input_abc(&item, &fluid, &stack)
    })
}

/// A chemical tank as the trait object the slots take.
pub fn dynamic_tank(tank: &Arc<BasicChemicalTank>) -> Arc<dyn ChemicalTank> {
    Arc::clone(tank) as Arc<dyn ChemicalTank>
}
