// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Pigment Extractor (`TileEntityPigmentExtractor`).
//!
//! One item in, one pigment out: a `mekanism:pigment_extracting` recipe turns a flower or a dye
//! into pigment, which the machine's 20 000-unit tank holds and a container item in the slot under
//! the gauge takes out.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` | [`PIGMENT_EXTRACTOR_ERRORS`] |
//! | `MAX_PIGMENT = 20 * FluidType.BUCKET_VOLUME` | [`MAX_PIGMENT`] |
//! | `BASE_TICKS_REQUIRED = 5 * 20` | [`PIGMENT_EXTRACTOR_BASE_TICKS`] |
//! | `BasicChemicalTank.output(MAX_PIGMENT, …)` | [`PigmentExtractor::new`] |
//! | `outputSlot = ChemicalInventorySlot.drain(pigmentTank, listener, 152, 55)` | the same machine's `chemical_output` slot |
//! | `onUpdateServer`'s `outputSlot.drainTankIntoSlot(null)` | [`Machine::fill_containers`] |
//! | `getRecipe` → `findFirstRecipe(inputHandler)` | [`MachineRecipe::find`] |
//! | `createNewCachedRecipe` → `OneInputCachedRecipe` | [`MachineRecipe::cached`] |

use std::sync::Arc;

use mekanism_api::PreconditionError;
use mekanism_api::chemical::{BasicChemicalTank, ChemicalStack, ChemicalTank};
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_inventory::slot::{ChemicalInventorySlot, EnergyInventorySlot, InputInventorySlot};
use mekanism_machines::base::{Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use mekanism_machines::conversions::EnergyConversionTable;
use mekanism_machines::handlers::{ItemInputSlot, chemical_of};
use mekanism_machines::recipe::{MachineRecipe, ProgressMachine};
use mekanism_recipe_lookup::table::RecipeTable;
use mekanism_recipes::basic::BasicPigmentExtractingRecipe;
use mekanism_recipes::cache::{CachedRecipe, OneInputCachedRecipe, RecipeError};
use mod_api::{ItemStack, ServerHost};

use crate::handlers::ChemicalTankOutput;
use crate::held::Held;
use crate::validators::item_accepts;

/// `TileEntityPigmentExtractor.TRACKED_ERROR_TYPES`, in menu order.
pub const PIGMENT_EXTRACTOR_ERRORS: [RecipeError; 4] = [
    RecipeError::NOT_ENOUGH_ENERGY,
    RecipeError::NOT_ENOUGH_INPUT,
    RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
    RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
];

/// `TileEntityPigmentExtractor.MAX_PIGMENT`: `20 * FluidType.BUCKET_VOLUME`.
pub const MAX_PIGMENT: i64 = 20 * 1000;

/// `TileEntityPigmentExtractor.BASE_TICKS_REQUIRED`: `5 * SharedConstants.TICKS_PER_SECOND`.
pub const PIGMENT_EXTRACTOR_BASE_TICKS: i32 = 5 * 20;

/// `containsRecipe`, the input slot's validator: a `mekanism:pigment_extracting` recipe reads it.
fn accepts_pigment_source(table: &RecipeTable, input: &Option<ItemStack>) -> bool {
    table.pigment_extracting.cache.contains_input(input)
}

impl MachineRecipe for Held<BasicPigmentExtractingRecipe> {
    type Kind = ();

    fn find(machine: &Machine, _kind: (), _cache_index: i32) -> Option<Arc<Self>> {
        let input = machine.slots.item_input();
        machine
            .table()
            .and_then(|table| {
                table
                    .pigment_extracting
                    .cache
                    .find_first_recipe(&input)
                    .cloned()
            })
            .map(|recipe| Arc::new(Held::new(recipe)))
    }

    fn cached(
        machine: &Machine,
        _kind: (),
        cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        let process = machine
            .slots
            .process(cache_index)
            .expect("the extractor's item slots");
        Box::new(OneInputCachedRecipe::new(
            recipe,
            machine.viewers.predicate(),
            Box::new(ItemInputSlot::new(
                process.input,
                RecipeError::NOT_ENOUGH_INPUT,
            )),
            Box::new(ChemicalTankOutput::new(
                Arc::clone(
                    machine
                        .slots
                        .output_tank
                        .as_ref()
                        .expect("the extractor's tank"),
                ),
                RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
            )),
        ))
    }
}

/// The pigment extractor (`TileEntityPigmentExtractor`).
pub struct PigmentExtractor {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<Held<BasicPigmentExtractingRecipe>>,
    /// `pigmentTank`: the tank the recipe fills.
    pub pigment_tank: Arc<BasicChemicalTank>,
    /// `outputSlot`: the container item the pigment is drained into.
    pub output_slot: Arc<ChemicalInventorySlot>,
    /// `inputSlot`.
    pub input_slot: Arc<InputInventorySlot>,
    /// `energySlot`.
    pub energy_slot: Arc<EnergyInventorySlot>,
}

impl PigmentExtractor {
    /// The extractor, with Java's layout: the item input at (26, 36), the pigment slot at (152, 55)
    /// and the charging slot at (152, 14).
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type("mekanism:pigment_extractor").expect("a declared machine");
        let listener = MachineListener::new();
        let pigment_tank = Arc::new(
            BasicChemicalTank::output(MAX_PIGMENT, Some(listener.contents()))
                .expect("a positive capacity"),
        );
        let input = InputInventorySlot::at_validated(
            item_accepts(recipes.clone(), accepts_pigment_source),
            Some(listener.contents()),
            26,
            36,
        );
        let dynamic: Arc<dyn ChemicalTank> = Arc::clone(&pigment_tank) as Arc<dyn ChemicalTank>;
        let output_slot = ChemicalInventorySlot::drain(dynamic, Some(listener.contents()), 152, 55);
        let mut machine = Machine::with_recipes(
            block_type,
            &PIGMENT_EXTRACTOR_ERRORS,
            PIGMENT_EXTRACTOR_BASE_TICKS,
            MachineSlots::of(Some(Arc::clone(input.base())), None)
                .with_chemical_output(Arc::clone(&output_slot), Arc::clone(&pigment_tank)),
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?;
        let container = machine.energy_container();
        let energy_slot = EnergyInventorySlot::fill_or_convert(
            container,
            Arc::new(EnergyConversionTable::new(recipes)),
            Some(listener.contents()),
            152,
            14,
        );
        machine.slots.energy = Some(Arc::clone(&energy_slot));
        Ok(Self {
            machine: ProgressMachine::new(machine, ()),
            pigment_tank,
            output_slot,
            input_slot: input,
            energy_slot,
        })
    }

    /// `TileEntityPigmentExtractor.onUpdateServer`: the charging slot fills the buffer, the pigment
    /// slot drains the tank into its container item, then the recipe cache runs.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.machine.tick(host)
    }

    /// The pigment in the tank, as the gauge reads it (`pigmentTank.resource()`).
    pub fn pigment(&self) -> ChemicalStack {
        chemical_of(&self.pigment_tank)
    }

    /// `getInputSlot()`.
    pub const fn input_slot(&self) -> &Arc<InputInventorySlot> {
        &self.input_slot
    }

    /// The machine's slots in Java's `getInitialInventory` order: the input, the output and the
    /// charging slot.
    pub fn menu_slots(&self) -> Vec<Arc<mekanism_inventory::slot::BasicInventorySlot>> {
        self.machine.machine.slots.menu_slots()
    }

    /// What a machine screen reads from this machine (package D5a's `MachineReadout`).
    pub fn readout(&self) -> mekanism_machine_screens::readout::MachineReadout {
        self.machine.readout()
    }
}
