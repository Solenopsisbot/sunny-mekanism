// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Chemical Dissolution Chamber (`TileEntityChemicalDissolutionChamber`).
//!
//! An item and a chemical in, a chemical out: the item input at (28, 36), a 10 000-unit input tank
//! filled from the chemical container slot at (8, 65), a 10 000-unit output tank drained by the slot
//! at (152, 55), and the charging slot at (152, 14). The operation takes 100 ticks.
//!
//! Three things are its own:
//!
//! - **the item and the chemical validate each other**: the input tank takes a chemical some recipe
//!   pairs with the item in the input slot (`containsRecipeBA(inputSlot.resource(), chemicalType)`)
//!   and the input slot takes an item some recipe pairs with the tank (`containsRecipeAB(itemType,
//!   injectTank.resource())`);
//! - **the chemical is drained per tick, with a saved total**: a `per_tick_usage` recipe runs B6's
//!   `ItemStackConstantChemicalToObjectCachedRecipe`, which draws statistical usage or spreads a fixed
//!   total according to the usage config. Its `usedSoFar` is
//!   saved as `used_so_far` and restored into the cache when it is rebuilt;
//! - **the chemical upgrade changes that total**: the block type declares the *advanced* upgrade
//!   tag, so `getBaseUsage` scales `baseTotalUsage` by speed and chemical upgrades, which
//!   [`Machine::recalculate_upgrades`] already does through the machine's [`Upgrades`].
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` (six) | [`DISSOLUTION_ERRORS`], Java's list order |
//! | `MAX_CHEMICAL = 10 * FluidType.BUCKET_VOLUME` | [`MAX_CHEMICAL`] |
//! | `BASE_TICKS_REQUIRED = 5 * TICKS_PER_SECOND` | [`BASE_TICKS_REQUIRED`] |
//! | `createNewCachedRecipe`'s two shapes | [`MachineRecipe::cached`] |
//! | `saveAdditional`/`loadAdditional`'s `used_so_far` | `Machine::save`/`Machine::load` |

use std::sync::Arc;
use std::sync::atomic::Ordering;

use mekanism_api::PreconditionError;
use mekanism_api::chemical::{BasicChemicalTank, ChemicalResource, ChemicalStack, ChemicalTank};
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_inventory::slot::{
    ChemicalInventorySlot, EnergyInventorySlot, InputInventorySlot, SlotOverlay,
};
use mekanism_machines::advanced::{chemical_usage, configure_chemical_usage};
use mekanism_machines::base::{Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use mekanism_machines::conversions::{ChemicalConversionTable, EnergyConversionTable};
use mekanism_machines::handlers::{ChemicalInputSlot, ItemInputSlot};
use mekanism_machines::recipe::{MachineRecipe, ProgressMachine};
use mekanism_recipes::basic::BasicChemicalDissolutionRecipe;
use mekanism_recipes::cache::{
    CachedRecipe, ItemStackConstantChemicalToObjectCachedRecipe, RecipeError, TwoInputCachedRecipe,
};
use mekanism_recipes::item_chemical_to_object::ItemStackChemicalToObjectRecipe;
use mekanism_util::stat::StatRandom;
use mod_api::{Host, ItemStack, ServerHost};

use crate::chambers::ChamberError;
use crate::handlers::{ChemicalOutputSlot, chemical_of};
use crate::recipe::Held;

/// `TileEntityChemicalDissolutionChamber.TRACKED_ERROR_TYPES`, in menu order.
pub const DISSOLUTION_ERRORS: [RecipeError; 6] = [
    RecipeError::NOT_ENOUGH_ENERGY,
    RecipeError::NOT_ENOUGH_ENERGY_REDUCED_RATE,
    RecipeError::NOT_ENOUGH_INPUT,
    RecipeError::NOT_ENOUGH_SECONDARY_INPUT,
    RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
    RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
];

/// `TileEntityChemicalDissolutionChamber.MAX_CHEMICAL`: `10 * FluidType.BUCKET_VOLUME`.
pub const MAX_CHEMICAL: i64 = 10 * 1000;

/// `TileEntityChemicalDissolutionChamber.BASE_TICKS_REQUIRED`: `5 * TICKS_PER_SECOND`.
pub const BASE_TICKS_REQUIRED: i32 = 5 * 20;

impl MachineRecipe for Held<BasicChemicalDissolutionRecipe> {
    type Kind = ();

    fn find(machine: &Machine, (): (), _cache_index: i32) -> Option<Arc<Self>> {
        let item = machine.slots.item_input();
        let chemical = machine.slots.chemical_input();
        let table = machine.table()?;
        table
            .dissolution
            .cache
            .find_first_recipe(&item, &chemical)
            .map(|recipe| Arc::new(Held::new(Arc::clone(recipe))))
    }

    fn cached(
        machine: &Machine,
        (): (),
        cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        let item = || {
            Box::new(ItemInputSlot::new(
                Arc::clone(
                    machine
                        .slots
                        .input
                        .as_ref()
                        .expect("the dissolution chamber's item input"),
                ),
                RecipeError::NOT_ENOUGH_INPUT,
            )) as Box<dyn mekanism_recipes::inputs::IInputHandler<Option<ItemStack>>>
        };
        let chemical = || {
            Box::new(ChemicalInputSlot::new(
                Arc::clone(
                    machine
                        .slots
                        .tank
                        .as_ref()
                        .expect("the dissolution chamber's input tank"),
                ),
                RecipeError::NOT_ENOUGH_SECONDARY_INPUT,
            )) as Box<dyn mekanism_recipes::inputs::IInputHandler<ChemicalStack>>
        };
        let output = || {
            Box::new(ChemicalOutputSlot::new(
                Arc::clone(
                    machine
                        .slots
                        .output_tank
                        .as_ref()
                        .expect("the dissolution chamber's output tank"),
                ),
                RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
            )) as Box<
                dyn mekanism_recipes::outputs::IOutputHandler<
                    <Held<BasicChemicalDissolutionRecipe> as mekanism_recipes::two_input::TwoInputMekRecipe>::Output,
                >,
            >
        };
        if recipe.per_tick_usage() {
            let saved = machine.used_so_far_for(cache_index);
            let changed = Arc::clone(&saved);
            let mut cached = ItemStackConstantChemicalToObjectCachedRecipe::new(
                recipe,
                machine.viewers.predicate(),
                item(),
                chemical(),
                chemical_usage(machine),
                move |used| changed.store(used, Ordering::Relaxed),
                output(),
            );
            cached.load_saved_usage_so_far(saved.load(Ordering::Relaxed));
            Box::new(cached)
        } else {
            Box::new(TwoInputCachedRecipe::new(
                recipe,
                machine.viewers.predicate(),
                item(),
                chemical(),
                output(),
            ))
        }
    }
}

/// The Chemical Dissolution Chamber (`TileEntityChemicalDissolutionChamber`).
pub struct DissolutionChamber {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<Held<BasicChemicalDissolutionRecipe>>,
    /// `injectTank`: the acid tank.
    pub input_tank: Arc<BasicChemicalTank>,
    /// `outputTank`: the slurry.
    pub output_tank: Arc<BasicChemicalTank>,
}

impl DissolutionChamber {
    /// The chamber, with Java's slot layout: the chemical slot at (8, 65), the item input at
    /// (28, 36), the output slot at (152, 55) and the charging slot at (152, 14).
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, ChamberError> {
        Ok(Self::with_usage(
            upgrades,
            recheck_offset,
            recipes,
            StatRandom::configured()?,
        )?)
    }

    pub(crate) fn with_usage(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
        stream: Option<StatRandom>,
    ) -> Result<Self, PreconditionError> {
        let block_type =
            block_type("mekanism:chemical_dissolution_chamber").expect("a declared machine");
        let listener = MachineListener::new();
        let input_cell: Arc<
            std::sync::OnceLock<Arc<mekanism_inventory::slot::BasicInventorySlot>>,
        > = Arc::new(std::sync::OnceLock::new());
        // `BasicChemicalTank.input(MAX_CHEMICAL, (chemicalType, _) ->
        // containsRecipeBA(inputSlot.resource(), chemicalType), this::containsRecipeB, …)`.
        let input_tank = {
            let recipes = recipes.clone();
            let items = Arc::clone(&input_cell);
            let validator = {
                let recipes = recipes.clone();
                move |_host: &dyn Host, chemical: &ChemicalResource| {
                    let stack = ChemicalStack::new(chemical.id().clone(), 1);
                    recipes
                        .table()
                        .is_some_and(|table| table.dissolution.cache.contains_input_b(&stack))
                }
            };
            Arc::new(BasicChemicalTank::input_with_insert(
                MAX_CHEMICAL,
                move |chemical: &ChemicalResource, _automation| {
                    let stack = ChemicalStack::new(chemical.id().clone(), 1);
                    let item = items.get().and_then(|slot| slot.as_item_stack());
                    recipes.table().is_some_and(|table| {
                        table.dissolution.cache.contains_input_ba(&item, &stack)
                    })
                },
                validator,
                Some(listener.contents()),
            )?)
        };
        let output_tank = Arc::new(BasicChemicalTank::output(
            MAX_CHEMICAL,
            Some(listener.contents()),
        )?);
        // `gasInputSlot = ChemicalInventorySlot.fillOrConvert(injectTank, this::getLevel,
        // listener, 8, 65)`, minus.
        let chemical_slot = ChemicalInventorySlot::fill_or_convert(
            Arc::clone(&input_tank) as Arc<dyn ChemicalTank>,
            Arc::new(ChemicalConversionTable::new(recipes.clone())),
            Some(listener.contents()),
            8,
            65,
        );
        chemical_slot
            .handler()
            .base()
            .set_slot_overlay(Some(SlotOverlay::Minus));
        // `inputSlot = InputInventorySlot.at((itemType, _) -> containsRecipeAB(itemType,
        // injectTank.resource()), this::containsRecipeA, recipeCacheListener, 28, 36)`.
        let item_input = {
            let recipes = recipes.clone();
            let tank = Arc::clone(&input_tank);
            InputInventorySlot::at_validated(
                move |_host: &dyn Host, resource: &mod_api::ItemResource| {
                    let Some(stack) = resource.to_stack(1) else {
                        return false;
                    };
                    let chemical = chemical_of(&tank);
                    recipes.table().is_some_and(|table| {
                        table
                            .dissolution
                            .cache
                            .contains_input_ab(&Some(stack), &chemical)
                    })
                },
                Some(listener.contents()),
                28,
                36,
            )
        };
        input_cell.get_or_init(|| Arc::clone(item_input.base()));
        // `outputSlot = ChemicalInventorySlot.drain(outputTank, listener, 152, 55)`, plus.
        let output_slot = ChemicalInventorySlot::drain(
            Arc::clone(&output_tank) as Arc<dyn ChemicalTank>,
            Some(listener.contents()),
            152,
            55,
        );
        output_slot
            .handler()
            .base()
            .set_slot_overlay(Some(SlotOverlay::Plus));
        let mut machine = Machine::with_recipes(
            block_type,
            &DISSOLUTION_ERRORS,
            BASE_TICKS_REQUIRED,
            MachineSlots::of(Some(Arc::clone(item_input.base())), None)
                .with_chemical(Arc::clone(&chemical_slot), Arc::clone(&input_tank))
                .with_chemical_output(Arc::clone(&output_slot), Arc::clone(&output_tank)),
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?
        .with_used_so_far();
        configure_chemical_usage(&mut machine, stream);
        let container = machine.energy_container();
        let energy_slot = EnergyInventorySlot::fill_or_convert(
            container,
            Arc::new(EnergyConversionTable::new(recipes)),
            Some(listener.contents()),
            152,
            14,
        );
        machine.slots = machine.slots.with_container_slot_order(vec![
            Arc::clone(chemical_slot.handler().base()),
            Arc::clone(item_input.base()),
            Arc::clone(output_slot.handler().base()),
            Arc::clone(energy_slot.base()),
        ]);
        machine.slots.energy = Some(energy_slot);
        Ok(Self {
            machine: ProgressMachine::new(machine, ()),
            input_tank,
            output_tank,
        })
    }

    /// `TileEntityChemicalDissolutionChamber.onUpdateServer`.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.machine.tick(host)
    }

    /// The chemical the current operation has spent (`usedSoFar`).
    pub fn used_so_far(&self) -> i32 {
        self.machine
            .machine
            .used_so_far
            .as_ref()
            .map_or(0, |used| used.load(Ordering::Relaxed))
    }

    /// The slurry the output tank holds (`outputTank.getStack`).
    pub fn stored(&self) -> ChemicalStack {
        chemical_of(&self.output_tank)
    }

    /// `dump()`: empties the output tank (the screen's dump button).
    pub fn dump(&self, host: &mut dyn ServerHost) -> i32 {
        crate::handlers::dump_tank(&self.output_tank, host)
    }

    /// Whether the input tank takes `chemical` next to the item the input slot holds
    /// (`containsRecipeBA(inputSlot.resource(), chemicalType)`).
    pub fn accepts_chemical(&self, chemical: &ChemicalResource) -> bool {
        let stack = ChemicalStack::new(chemical.id().clone(), 1);
        let item = self
            .machine
            .machine
            .slots
            .input
            .as_ref()
            .and_then(|slot| slot.as_item_stack());
        self.machine
            .machine
            .table()
            .is_some_and(|table| table.dissolution.cache.contains_input_ba(&item, &stack))
    }

    /// Whether the input slot takes `item` next to the chemical the tank holds
    /// (`containsRecipeAB(itemType, injectTank.resource())`).
    pub fn accepts_input(&self, item: &mod_api::ItemResource) -> bool {
        let Some(stack) = item.to_stack(1) else {
            return false;
        };
        let chemical = chemical_of(&self.input_tank);
        self.machine.machine.table().is_some_and(|table| {
            table
                .dissolution
                .cache
                .contains_input_ab(&Some(stack), &chemical)
        })
    }
}
