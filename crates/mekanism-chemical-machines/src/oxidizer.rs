// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Chemical Oxidizer (`TileEntityChemicalOxidizer`).
//!
//! An item in, a chemical out: an item input at (26, 36), a 10 000-unit *output* tank, the chemical
//! slot at (152, 55) that empties the tank into a container item, and the charging slot at (152, 14).
//! The operation takes 100 ticks (`5 * TICKS_PER_SECOND`) and fills the tank from the recipe's
//! output.
//!
//! What is its own, next to the recipe type:
//!
//! - **the output tank is a tank, not a slot** (`BasicChemicalTank.output(MAX_GAS, …)`): only the
//!   machine fills it, and the chemical slot drains it into the item the player puts there;
//! - **no item output** (`hasItemOutput()` is false), so `MachineSlots::output` is the chemical
//!   output slot itself;
//! - **the 100-tick operation with the shared one-input cache**: `OneInputCachedRecipe` over the
//!   item input and the tank output.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` (four) | [`OXIDIZER_ERRORS`], Java's list order |
//! | `MAX_GAS = 10 * FluidType.BUCKET_VOLUME` | [`MAX_GAS`] |
//! | `BASE_TICKS_REQUIRED = 5 * TICKS_PER_SECOND` | [`BASE_TICKS_REQUIRED`] |
//! | `gasTank = BasicChemicalTank.output(MAX_GAS, …)` | [`Oxidizer::new`] |
//! | `getRecipe` → `findFirstRecipe(inputHandler)` | [`MachineRecipe::find`] |
//! | `createNewCachedRecipe` → `OneInputCachedRecipe` | [`MachineRecipe::cached`] |

use std::sync::Arc;

use mekanism_api::PreconditionError;
use mekanism_api::chemical::{BasicChemicalTank, ChemicalStack, ChemicalTank};
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_inventory::slot::{ChemicalInventorySlot, EnergyInventorySlot, InputInventorySlot};
use mekanism_machines::base::{Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use mekanism_machines::conversions::EnergyConversionTable;
use mekanism_machines::handlers::ItemInputSlot;
use mekanism_machines::recipe::{MachineRecipe, ProgressMachine};
use mekanism_recipes::basic::BasicChemicalOxidizerRecipe;
use mekanism_recipes::cache::{CachedRecipe, OneInputCachedRecipe, RecipeError};
use mekanism_tile::prefab::Machines;
use mod_api::ServerHost;

use crate::handlers::ChemicalOutputSlot;
use crate::recipe::Held;

/// `TileEntityChemicalOxidizer.TRACKED_ERROR_TYPES`, in menu order: the electric machine's four.
pub const OXIDIZER_ERRORS: [RecipeError; 4] = Machines::ELECTRIC_ERRORS;

/// `TileEntityChemicalOxidizer.MAX_GAS`: `10 * FluidType.BUCKET_VOLUME`, 10 000 units.
pub const MAX_GAS: i64 = 10 * 1000;

/// `TileEntityChemicalOxidizer.BASE_TICKS_REQUIRED`: `5 * SharedConstants.TICKS_PER_SECOND`.
pub const BASE_TICKS_REQUIRED: i32 = 5 * 20;

impl MachineRecipe for Held<BasicChemicalOxidizerRecipe> {
    type Kind = ();

    fn find(machine: &Machine, (): (), _cache_index: i32) -> Option<Arc<Self>> {
        // The oxidizer has one recipe cache and no item output, so its input is the machine's own
        // slot rather than a process's set (`MachineSlots::process` needs both).
        let input = machine.slots.item_input();
        let table = machine.table()?;
        table
            .oxidizing
            .cache
            .find_first_recipe(&input)
            .map(|recipe| Arc::new(Held::new(Arc::clone(recipe))))
    }

    fn cached(
        machine: &Machine,
        (): (),
        _cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        Box::new(OneInputCachedRecipe::new(
            recipe,
            machine.viewers.predicate(),
            Box::new(ItemInputSlot::new(
                Arc::clone(
                    machine
                        .slots
                        .input
                        .as_ref()
                        .expect("the oxidizer's item input"),
                ),
                RecipeError::NOT_ENOUGH_INPUT,
            )),
            Box::new(ChemicalOutputSlot::new(
                Arc::clone(
                    machine
                        .slots
                        .output_tank
                        .as_ref()
                        .expect("the oxidizer's output tank"),
                ),
                RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
            )),
        ))
    }
}

/// The Chemical Oxidizer (`TileEntityChemicalOxidizer`).
pub struct Oxidizer {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<Held<BasicChemicalOxidizerRecipe>>,
    /// `gasTank`: the output tank.
    pub tank: Arc<BasicChemicalTank>,
}

impl Oxidizer {
    /// The oxidizer, with Java's slot layout: the item input at (26, 36), the chemical output slot
    /// at (152, 55) and the charging slot at (152, 14).
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type("mekanism:chemical_oxidizer").expect("a declared machine");
        let listener = MachineListener::new();
        // `gasTank = BasicChemicalTank.output(MAX_GAS, recipeCacheUnpauseListener)`.
        let tank = Arc::new(BasicChemicalTank::output(
            MAX_GAS,
            Some(listener.contents()),
        )?);
        // `InputInventorySlot.at(this::containsRecipe, …)`: the oxidizing cache knows the item.
        let input = {
            let recipes = recipes.clone();
            InputInventorySlot::at_validated(
                move |_host: &dyn mod_api::Host, resource: &mod_api::ItemResource| {
                    let Some(stack) = resource.to_stack(1) else {
                        return false;
                    };
                    recipes
                        .table()
                        .is_some_and(|table| table.oxidizing.cache.contains_input(&Some(stack)))
                },
                Some(listener.contents()),
                26,
                36,
            )
        };
        // `outputSlot = ChemicalInventorySlot.drain(gasTank, listener, 152, 55)`: the slot that
        // empties the tank into the item, not an item output.
        let chemical_output = ChemicalInventorySlot::drain(
            Arc::clone(&tank) as Arc<dyn ChemicalTank>,
            Some(listener.contents()),
            152,
            55,
        );
        let mut machine = Machine::with_recipes(
            block_type,
            &OXIDIZER_ERRORS,
            BASE_TICKS_REQUIRED,
            MachineSlots::of(Some(Arc::clone(input.base())), None)
                .with_chemical_output(Arc::clone(&chemical_output), Arc::clone(&tank)),
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?;
        let container = machine.energy_container();
        machine.slots.energy = Some(EnergyInventorySlot::fill_or_convert(
            container,
            Arc::new(EnergyConversionTable::new(recipes)),
            Some(listener.contents()),
            152,
            14,
        ));
        Ok(Self {
            machine: ProgressMachine::new(machine, ()),
            tank,
        })
    }

    /// `TileEntityChemicalOxidizer.onUpdateServer`.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.machine.tick(host)
    }

    /// The chemical the tank holds (`gasTank.getStack`).
    pub fn stored(&self) -> ChemicalStack {
        crate::handlers::chemical_of(&self.tank)
    }
}
