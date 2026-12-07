// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Chemical Crystallizer (`TileEntityChemicalCrystallizer`).
//!
//! A chemical in, an item out: a 10 000-unit *input* tank filled from the chemical container slot
//! at (8, 65), the item output at (129, 57) and the charging slot at (152, 5). The operation takes
//! 200 ticks (`10 * TICKS_PER_SECOND`).
//!
//! What is its own, next to the recipe type:
//!
//! - **the item output exists and the item input does not** (`hasItemOutput()` is true): the input
//!   is the tank, so `MachineSlots::input` is `None` and the chemical slot fills the tank;
//! - **the tank only accepts a chemical a `crystallizing` recipe starts from**
//!   (`BasicChemicalTank.input(MAX_CHEMICAL, this::containsRecipe, …)`).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` (four) | [`CRYSTALLIZER_ERRORS`] |
//! | `MAX_CHEMICAL = 10 * FluidType.BUCKET_VOLUME` | [`MAX_CHEMICAL`] |
//! | `BASE_TICKS_REQUIRED = 10 * TICKS_PER_SECOND` | [`BASE_TICKS_REQUIRED`] |
//! | `inputTank = BasicChemicalTank.input(MAX_CHEMICAL, this::containsRecipe, …)` | [`Crystallizer::new`] |
//! | `getRecipe` → `findFirstRecipe(inputHandler)` | [`MachineRecipe::find`] |
//! | `createNewCachedRecipe` → `OneInputCachedRecipe` | [`MachineRecipe::cached`] |

use std::sync::Arc;

use mekanism_api::PreconditionError;
use mekanism_api::chemical::{BasicChemicalTank, ChemicalResource, ChemicalStack, ChemicalTank};
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_inventory::slot::{
    ChemicalInventorySlot, EnergyInventorySlot, OutputInventorySlot, SlotOverlay,
};
use mekanism_machines::base::{Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use mekanism_machines::conversions::EnergyConversionTable;
use mekanism_machines::handlers::{ChemicalInputSlot, ItemOutputSlot};
use mekanism_machines::recipe::{MachineRecipe, ProgressMachine};
use mekanism_recipes::basic::BasicChemicalCrystallizerRecipe;
use mekanism_recipes::cache::{CachedRecipe, OneInputCachedRecipe, RecipeError};
use mekanism_tile::prefab::Machines;
use mod_api::{Host, ServerHost};

use crate::recipe::Held;

/// `TileEntityChemicalCrystallizer.TRACKED_ERROR_TYPES`, in menu order: the electric machine's four.
pub const CRYSTALLIZER_ERRORS: [RecipeError; 4] = Machines::ELECTRIC_ERRORS;

/// `TileEntityChemicalCrystallizer.MAX_CHEMICAL`: `10 * FluidType.BUCKET_VOLUME`, 10 000 units.
pub const MAX_CHEMICAL: i64 = 10 * 1000;

/// `TileEntityChemicalCrystallizer.BASE_TICKS_REQUIRED`:
/// `10 * SharedConstants.TICKS_PER_SECOND`.
pub const BASE_TICKS_REQUIRED: i32 = 10 * 20;

impl MachineRecipe for Held<BasicChemicalCrystallizerRecipe> {
    type Kind = ();

    fn find(machine: &Machine, (): (), _cache_index: i32) -> Option<Arc<Self>> {
        let chemical = machine.slots.chemical_input();
        let table = machine.table()?;
        table
            .crystallizing
            .cache
            .find_first_recipe(&chemical)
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
            Box::new(ChemicalInputSlot::new(
                Arc::clone(
                    machine
                        .slots
                        .tank
                        .as_ref()
                        .expect("the crystallizer's input tank"),
                ),
                RecipeError::NOT_ENOUGH_INPUT,
            )),
            Box::new(ItemOutputSlot::new(
                Arc::clone(
                    machine
                        .slots
                        .output
                        .as_ref()
                        .expect("the crystallizer's output"),
                ),
                RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
            )),
        ))
    }
}

/// The Chemical Crystallizer (`TileEntityChemicalCrystallizer`).
pub struct Crystallizer {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<Held<BasicChemicalCrystallizerRecipe>>,
    /// `inputTank`: the tank the chemical slot fills.
    pub tank: Arc<BasicChemicalTank>,
}

impl Crystallizer {
    /// The crystallizer, with Java's slot layout: the chemical input slot at (8, 65), the item
    /// output at (129, 57) and the charging slot at (152, 5).
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type("mekanism:chemical_crystallizer").expect("a declared machine");
        let listener = MachineListener::new();
        // `BasicChemicalTank.input(MAX_CHEMICAL, this::containsRecipe, recipeCacheListener)`.
        let tank = {
            let recipes = recipes.clone();
            Arc::new(BasicChemicalTank::input(
                MAX_CHEMICAL,
                move |_host: &dyn Host, chemical: &ChemicalResource| {
                    let stack = ChemicalStack::new(chemical.id().clone(), 1);
                    recipes
                        .table()
                        .is_some_and(|table| table.crystallizing.cache.contains_input(&stack))
                },
                Some(listener.contents()),
            )?)
        };
        // `inputSlot = ChemicalInventorySlot.fill(inputTank, listener, 8, 65)`, with `+` overlay.
        let chemical_input = ChemicalInventorySlot::fill(
            Arc::clone(&tank) as Arc<dyn ChemicalTank>,
            Some(listener.contents()),
            8,
            65,
        );
        chemical_input
            .handler()
            .base()
            .set_slot_overlay(Some(SlotOverlay::Plus));
        let output = OutputInventorySlot::at(Some(listener.contents()), 129, 57);
        let mut machine = Machine::with_recipes(
            block_type,
            &CRYSTALLIZER_ERRORS,
            BASE_TICKS_REQUIRED,
            MachineSlots::of(None, Some(Arc::clone(output.base())))
                .with_chemical(Arc::clone(&chemical_input), Arc::clone(&tank)),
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
            5,
        ));
        Ok(Self {
            machine: ProgressMachine::new(machine, ()),
            tank,
        })
    }

    /// `TileEntityChemicalCrystallizer.onUpdateServer`.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.machine.tick(host)
    }

    /// The chemical the tank holds (`inputTank.getStack`).
    pub fn stored(&self) -> ChemicalStack {
        crate::handlers::chemical_of(&self.tank)
    }

    /// Whether the tank would take `chemical` (`containsRecipe`, its validator).
    pub fn accepts_chemical(&self, chemical: &ChemicalResource) -> bool {
        let stack = ChemicalStack::new(chemical.id().clone(), 1);
        self.machine
            .machine
            .table()
            .is_some_and(|table| table.crystallizing.cache.contains_input(&stack))
    }
}
