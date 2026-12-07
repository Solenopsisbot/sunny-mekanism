// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Precision Sawmill (`TileEntityPrecisionSawmill`).
//!
//! One item in, a main output and a chance-based secondary output out. Java's class is
//! `TileEntityProgressMachine<SawmillRecipe>` plus one thing of its own: the **second** output
//! slot, and the warning it lights when that slot is full. `OutputHelper.getOutputHandler(mainSlot,
//! mainError, secondarySlot, secondaryError)` is the shape, so the machine tracks five errors where
//! the electric machines track four.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `NOT_ENOUGH_SPACE_SECONDARY_OUTPUT_ERROR` | [`NOT_ENOUGH_SPACE_SECONDARY_OUTPUT`] |
//! | `TRACKED_ERROR_TYPES` | [`SAWMILL_ERRORS`] |
//! | `BASE_TICKS_REQUIRED = 10 * 20` | [`SAWMILL_BASE_TICKS`] |
//! | `outputHandler = OutputHelper.getOutputHandler(…, secondaryOutputSlot, …)` | [`ChanceOutputSlot`] |
//! | `getRecipe` → `findFirstRecipe(inputHandler)` | [`MachineRecipe::find`] below |
//! | `createNewCachedRecipe` → `OneInputCachedRecipe` | the same |
//!
//! The chance is drawn from the cache's own stream, never the level's: B6's `ChanceOutput` compares
//! a draw with the recipe's `secondary_chance`, and B7's `RecipeCaches` gives each cache index its
//! own `LegacyRandomSource` (`docs/recipes.md` §3.6), which is the draw order Java's static
//! `SawmillRecipe.RANDOM` produces.
//!
//! The two output slots are drawn as one wide slot in the screen
//! (`GuiPrecisionSawmill.skipOutputSlotRender`) and warned on both errors; that is package D5a's
//! `electric::precision_sawmill`, which this crate feeds through [`ProgressMachine::readout`].

use std::sync::Arc;

use mekanism_api::PreconditionError;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_inventory::slot::{EnergyInventorySlot, InputInventorySlot, OutputInventorySlot};
use mekanism_recipes::basic::BasicSawmillRecipe;
use mekanism_recipes::cache::{CachedRecipe, OneInputCachedRecipe, RecipeError};
use mod_api::ServerHost;

use crate::base::{LookupKind, Machine, MachineListener, MachineSlots, Recipes, Upgrades, accepts};
use crate::conversions::EnergyConversionTable;
use crate::handlers::{ChanceOutputSlot, ItemInputSlot};
use crate::recipe::{MachineRecipe, ProgressMachine};

/// `TileEntityPrecisionSawmill.NOT_ENOUGH_SPACE_SECONDARY_OUTPUT_ERROR`.
pub const NOT_ENOUGH_SPACE_SECONDARY_OUTPUT: RecipeError =
    RecipeError::create("mekanism:not_enough_space_secondary_output");

/// `TileEntityPrecisionSawmill.TRACKED_ERROR_TYPES`, in menu order.
pub const SAWMILL_ERRORS: [RecipeError; 5] = [
    RecipeError::NOT_ENOUGH_ENERGY,
    RecipeError::NOT_ENOUGH_INPUT,
    RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
    NOT_ENOUGH_SPACE_SECONDARY_OUTPUT,
    RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
];

/// `TileEntityPrecisionSawmill.BASE_TICKS_REQUIRED`: `10 * SharedConstants.TICKS_PER_SECOND`.
pub const SAWMILL_BASE_TICKS: i32 = 10 * 20;

impl MachineRecipe for BasicSawmillRecipe {
    type Kind = ();

    fn find(machine: &Machine, _kind: (), cache_index: i32) -> Option<Arc<Self>> {
        let input = machine
            .slots
            .process(cache_index)
            .expect("the sawmill's item slots")
            .item_input();
        let table = machine.table()?;
        table.sawing.cache.find_first_recipe(&input).map(Arc::clone)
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
            .expect("the sawmill's item input and output");
        let secondary = process
            .secondary_output
            .as_ref()
            .expect("the sawmill's second output slot");
        Box::new(OneInputCachedRecipe::<Self>::new(
            recipe,
            machine.viewers.predicate(),
            Box::new(ItemInputSlot::new(
                process.input.clone(),
                RecipeError::NOT_ENOUGH_INPUT,
            )),
            Box::new(ChanceOutputSlot::new(
                process.output.clone(),
                RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
                Arc::clone(secondary),
                NOT_ENOUGH_SPACE_SECONDARY_OUTPUT,
            )),
        ))
    }
}

/// The Precision Sawmill (`TileEntityPrecisionSawmill`).
pub struct Sawmill {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<BasicSawmillRecipe>,
}

impl Sawmill {
    /// The sawmill, with Java's slot layout: the input at (56, 17), the main output at (116, 35),
    /// the chance output at (132, 35) and the charging slot at (56, 53).
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type("mekanism:precision_sawmill").expect("a declared machine");
        let listener = MachineListener::new();
        let input = InputInventorySlot::at_validated(
            accepts(recipes.clone(), LookupKind::Sawing),
            Some(listener.contents()),
            56,
            17,
        );
        let output = OutputInventorySlot::at(Some(listener.contents()), 116, 35);
        let secondary = OutputInventorySlot::at(Some(listener.contents()), 132, 35);
        let mut machine = Machine::with_recipes(
            block_type,
            &SAWMILL_ERRORS,
            SAWMILL_BASE_TICKS,
            MachineSlots::new(Arc::clone(input.base()), Arc::clone(output.base()))
                .with_secondary_output(Arc::clone(secondary.base())),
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
            56,
            53,
        ));
        Ok(Self {
            machine: ProgressMachine::new(machine, ()),
        })
    }

    /// `TileEntityPrecisionSawmill.onUpdateServer`.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.machine.tick(host)
    }

    /// The secondary output slot's own recipe error, which package D5a's sawmill screen warns on
    /// (`electric::precision_sawmill`'s `secondary_output_error`).
    pub const fn secondary_output_error(&self) -> RecipeError {
        NOT_ENOUGH_SPACE_SECONDARY_OUTPUT
    }
}
