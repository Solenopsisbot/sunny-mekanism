// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Combiner (`TileEntityCombiner`).
//!
//! Two items in, one out: a main input and an *extra* input, both item slots, both read by B6's
//! `TwoInputCachedRecipe`. What is its own is the second slot's role in the machine's rules:
//!
//! - its validator asks the *pair* (`containsRecipeBA(mainInputSlot.resource(), itemType)`: is there
//!   a recipe with this item as the extra input and what the main slot holds as the main one), and
//!   the main slot asks `containsRecipeAB(itemType, extraInputSlot.resource())` in return;
//! - it is `ContainerSlotType.EXTRA`, so the menu colours it as a secondary input;
//! - its missing input is its own error, `NOT_ENOUGH_SECONDARY_INPUT`, not the main slot's.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` | [`COMBINER_ERRORS`] |
//! | `BASE_TICKS_REQUIRED = 10 * 20` | [`COMBINER_BASE_TICKS`] |
//! | `configComponent.setupItemIOExtraConfig(main, output, extra, energy)` | [`Combiner::new`]'s slots |
//! | `getRecipe` → `findFirstRecipe(inputHandler, extraInputHandler)` | [`MachineRecipe::find`] |
//! | `createNewCachedRecipe` → `TwoInputCachedRecipe` | [`MachineRecipe::cached`] |

use std::sync::{Arc, OnceLock};

use mekanism_api::PreconditionError;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_inventory::slot::{
    ContainerSlotType, EnergyInventorySlot, InputInventorySlot, OutputInventorySlot,
};
use mekanism_recipes::basic::BasicCombinerRecipe;
use mekanism_recipes::cache::{CachedRecipe, RecipeError, TwoInputCachedRecipe};
use mod_api::{ItemResource, ItemStack, ServerHost};

use crate::base::{Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use crate::conversions::EnergyConversionTable;
use crate::handlers::{ItemInputSlot, ItemOutputSlot};
use crate::recipe::{MachineRecipe, ProgressMachine};

/// `TileEntityCombiner.TRACKED_ERROR_TYPES`, in menu order.
pub const COMBINER_ERRORS: [RecipeError; 5] = [
    RecipeError::NOT_ENOUGH_ENERGY,
    RecipeError::NOT_ENOUGH_INPUT,
    RecipeError::NOT_ENOUGH_SECONDARY_INPUT,
    RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
    RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
];

/// `TileEntityCombiner.BASE_TICKS_REQUIRED`: `10 * SharedConstants.TICKS_PER_SECOND`.
pub const COMBINER_BASE_TICKS: i32 = 10 * 20;

impl MachineRecipe for BasicCombinerRecipe {
    type Kind = ();

    fn find(machine: &Machine, _kind: (), cache_index: i32) -> Option<Arc<Self>> {
        let main = machine
            .slots
            .process(cache_index)
            .expect("the combiner's item slots")
            .item_input();
        let extra = machine.slots.extra_item_input();
        let table = machine.table()?;
        table
            .combining
            .cache
            .find_first_recipe(&main, &extra)
            .map(Arc::clone)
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
            .expect("the combiner's main input and output");
        Box::new(TwoInputCachedRecipe::new(
            recipe,
            machine.viewers.predicate(),
            Box::new(ItemInputSlot::new(
                process.input.clone(),
                RecipeError::NOT_ENOUGH_INPUT,
            )),
            Box::new(ItemInputSlot::new(
                Arc::clone(
                    machine
                        .slots
                        .extra_input
                        .as_ref()
                        .expect("the combiner's extra input"),
                ),
                RecipeError::NOT_ENOUGH_SECONDARY_INPUT,
            )),
            Box::new(ItemOutputSlot::new(
                process.output.clone(),
                RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
            )),
        ))
    }
}

/// The Combiner (`TileEntityCombiner`).
pub struct Combiner {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<BasicCombinerRecipe>,
}

impl Combiner {
    /// The combiner, with Java's slot layout: the main input at (64, 17), the extra input at
    /// (64, 53), the output at (116, 35) and the charging slot at (39, 35).
    ///
    /// Each input's validator asks about the pair, so the two slots are built through a cell each
    /// holds: `mainInputSlot`'s closure reads `extraInputSlot` and the other way round, which Java
    /// gets for free because the fields are assigned before any item arrives.
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type("mekanism:combiner").expect("a declared machine");
        let listener = MachineListener::new();
        let main_cell: Arc<OnceLock<Arc<mekanism_inventory::slot::BasicInventorySlot>>> =
            Arc::new(OnceLock::new());
        let extra_cell: Arc<OnceLock<Arc<mekanism_inventory::slot::BasicInventorySlot>>> =
            Arc::new(OnceLock::new());

        // `InputInventorySlot.at((itemType, _) -> containsRecipeAB(itemType,
        // extraInputSlot.resource()), this::containsRecipeA, …)`.
        let main_input = {
            let recipes = recipes.clone();
            let extra_cell = Arc::clone(&extra_cell);
            InputInventorySlot::at_validated(
                move |_host, resource| {
                    let Some(stack) = resource.to_stack(1) else {
                        return false;
                    };
                    let extra = extra_cell.get().and_then(|slot| slot.as_item_stack());
                    contains_recipe_ab(&recipes, &Some(stack), &extra)
                },
                Some(listener.contents()),
                64,
                17,
            )
        };
        main_cell.get_or_init(|| Arc::clone(main_input.base()));
        // `InputInventorySlot.at((itemType, _) -> containsRecipeBA(mainInputSlot.resource(),
        // itemType), this::containsRecipeB, …)`.
        let extra_input = {
            let recipes = recipes.clone();
            let main_cell = Arc::clone(&main_cell);
            InputInventorySlot::at_validated(
                move |_host, resource| {
                    let Some(stack) = resource.to_stack(1) else {
                        return false;
                    };
                    let main = main_cell.get().and_then(|slot| slot.as_item_stack());
                    contains_recipe_ba(&recipes, &main, &Some(stack))
                },
                Some(listener.contents()),
                64,
                53,
            )
        };
        extra_cell.get_or_init(|| Arc::clone(extra_input.base()));
        extra_input.base().set_slot_type(ContainerSlotType::Extra);
        let output = OutputInventorySlot::at(Some(listener.contents()), 116, 35);
        let mut machine = Machine::with_recipes(
            block_type,
            &COMBINER_ERRORS,
            COMBINER_BASE_TICKS,
            MachineSlots::new(Arc::clone(main_input.base()), Arc::clone(output.base()))
                .with_extra_input(Arc::clone(extra_input.base())),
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
            39,
            35,
        ));
        Ok(Self {
            machine: ProgressMachine::new(machine, ()),
        })
    }

    /// `TileEntityCombiner.onUpdateServer`.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.machine.tick(host)
    }

    /// Whether the main input slot would accept `item`, given what the extra slot holds
    /// (`containsRecipeAB`).
    pub fn accepts_main(&self, item: &ItemResource) -> bool {
        let Some(stack) = item.to_stack(1) else {
            return false;
        };
        contains_recipe_ab(
            &self.machine.machine.recipes,
            &Some(stack),
            &self.machine.machine.slots.extra_item_input(),
        )
    }

    /// Whether the extra input slot would accept `item`, given what the main slot holds
    /// (`containsRecipeBA`).
    pub fn accepts_extra(&self, item: &ItemResource) -> bool {
        let Some(stack) = item.to_stack(1) else {
            return false;
        };
        contains_recipe_ba(
            &self.machine.machine.recipes,
            &self.machine.machine.slots.item_input(),
            &Some(stack),
        )
    }
}

/// A cell a slot validator uses to see the machine's other input, which Java reads from the tile's
/// field.
pub type SlotCell = Arc<OnceLock<Arc<mekanism_inventory::slot::BasicInventorySlot>>>;

/// Whether the type has a recipe whose main input is `input` and whose extra input is `extra`
/// (`containsRecipeAB`), ignoring the amounts the machine holds.
pub fn contains_recipe_ab(
    recipes: &Recipes,
    input: &Option<ItemStack>,
    extra: &Option<ItemStack>,
) -> bool {
    if input.is_none() {
        return false;
    }
    recipes
        .table()
        .is_some_and(|table| table.combining.cache.contains_input_ab(input, extra))
}

/// Whether the type has a recipe whose main input is `main` and whose extra input is `input`
/// (`containsRecipeBA`).
pub fn contains_recipe_ba(
    recipes: &Recipes,
    main: &Option<ItemStack>,
    input: &Option<ItemStack>,
) -> bool {
    if input.is_none() {
        return false;
    }
    recipes
        .table()
        .is_some_and(|table| table.combining.cache.contains_input_ba(main, input))
}
