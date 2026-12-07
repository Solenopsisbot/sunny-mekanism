// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The Isotopic Centrifuge (`TileEntityIsotopicCentrifuge`).
//!
//! A chemical in, a chemical out: a 10 000-unit input tank filled from the chemical slot at (5, 56),
//! a 10 000-unit output tank drained by the slot at (155, 56), and the charging slot at (155, 14).
//! The operation takes one tick, and the machine is **exponential**: a speed upgrade doubles the
//! operations per tick.
//!
//! What is its own, next to the recipe type (`mekanism:centrifuging`):
//!
//! - **the input tank lets a radioactive chemical escape**: Java's tank is built with
//!   `MekContainerHelper.radioactiveInputTankPredicate(() -> outputTank, this::getLevel)`, which
//!   allows extracting out of the input tank if it is not the external side *or* the output tank is
//!   empty and the chemical is radioactive. The port reads the same two conditions it can — the
//!   automation type and the output tank's emptiness; the radioactivity test needs the chemical
//!   data map, which the port's tanks cannot reach from a predicate (see the crate's gap file);
//! - **its bounding block** (`IBoundingBlock`, one cell above) is the block's own
//!   (`AttributeHasBounding::above_only`, package C1), not the machine value's.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `TRACKED_ERROR_TYPES` (five) | [`CENTRIFUGE_ERRORS`], Java's list order |
//! | `MAX_GAS = 10 * FluidType.BUCKET_VOLUME` | [`MAX_GAS`] |
//! | `TileEntityExponentialMachine` | `Machine::with_exponential_speed` |
//! | `getRecipe` → `findFirstRecipe(inputHandler)` | [`MachineRecipe::find`] |
//! | `createNewCachedRecipe` → `OneInputCachedRecipe` | [`MachineRecipe::cached`] |

use std::sync::Arc;

use mekanism_api::PreconditionError;
use mekanism_api::chemical::{
    AlwaysAllowAttributeValidator, BasicChemicalTank, ChemicalResource, ChemicalStack, ChemicalTank,
};
use mekanism_api::resource::ResourceContainer;
use mekanism_blocks::content::blocktype::types::block_type;
use mekanism_inventory::slot::{
    ChemicalInventorySlot, ContainerSlotType, EnergyInventorySlot, SlotOverlay,
};
use mekanism_machines::base::{Machine, MachineListener, MachineSlots, Recipes, Upgrades};
use mekanism_machines::conversions::EnergyConversionTable;
use mekanism_machines::handlers::ChemicalInputSlot;
use mekanism_machines::recipe::{MachineRecipe, ProgressMachine};
use mekanism_recipes::basic::BasicCentrifugingRecipe;
use mekanism_recipes::cache::{CachedRecipe, OneInputCachedRecipe, RecipeError};
use mod_api::{Host, ServerHost};

use crate::handlers::{ChemicalOutputSlot, chemical_of};
use crate::recipe::Held;

/// `TileEntityIsotopicCentrifuge.TRACKED_ERROR_TYPES`, in menu order.
pub const CENTRIFUGE_ERRORS: [RecipeError; 5] = [
    RecipeError::NOT_ENOUGH_ENERGY,
    RecipeError::NOT_ENOUGH_ENERGY_REDUCED_RATE,
    RecipeError::NOT_ENOUGH_INPUT,
    RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
    RecipeError::INPUT_DOESNT_PRODUCE_OUTPUT,
];

/// `TileEntityIsotopicCentrifuge.MAX_GAS`: `10 * FluidType.BUCKET_VOLUME`.
pub const MAX_GAS: i64 = 10 * 1000;

/// `TileEntityIsotopicCentrifuge`'s base ticks: the block type's
/// `withEnergyUsage(MekanismConfig.usage.isotopicCentrifuge)`, whose default is one.
pub const BASE_TICKS_REQUIRED: i32 = 1;

impl MachineRecipe for Held<BasicCentrifugingRecipe> {
    type Kind = ();

    fn find(machine: &Machine, (): (), _cache_index: i32) -> Option<Arc<Self>> {
        let chemical = machine.slots.chemical_input();
        let table = machine.table()?;
        table
            .centrifuging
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
                        .expect("the centrifuge's input tank"),
                ),
                RecipeError::NOT_ENOUGH_INPUT,
            )),
            Box::new(ChemicalOutputSlot::new(
                Arc::clone(
                    machine
                        .slots
                        .output_tank
                        .as_ref()
                        .expect("the centrifuge's output tank"),
                ),
                RecipeError::NOT_ENOUGH_OUTPUT_SPACE,
            )),
        ))
    }
}

/// The Isotopic Centrifuge (`TileEntityIsotopicCentrifuge`).
pub struct Centrifuge {
    /// The machine and its one recipe cache.
    pub machine: ProgressMachine<Held<BasicCentrifugingRecipe>>,
    /// `inputTank`: the uranium tank.
    pub input_tank: Arc<BasicChemicalTank>,
    /// `outputTank`: the enriched uranium.
    pub output_tank: Arc<BasicChemicalTank>,
}

impl Centrifuge {
    /// The centrifuge, with Java's slot layout: the chemical input slot at (5, 56), the output slot
    /// at (155, 56) and the charging slot at (155, 14).
    pub fn new(
        upgrades: Upgrades,
        recheck_offset: i32,
        recipes: Recipes,
    ) -> Result<Self, PreconditionError> {
        let block_type = block_type("mekanism:isotopic_centrifuge").expect("a declared machine");
        let listener = MachineListener::new();
        let output_tank = Arc::new(BasicChemicalTank::output(
            MAX_GAS,
            Some(listener.contents()),
        )?);
        // `BasicChemicalTank.create(MAX_GAS, radioactiveInputTankPredicate(() -> outputTank,
        // this::getLevel), alwaysTrueBi, this::containsRecipe, ChemicalAttributeValidator
        // .ALWAYS_ALLOW, …)`.
        let input_tank = {
            let recipes = recipes.clone();
            let output_for_extract = Arc::clone(&output_tank);
            Arc::new(BasicChemicalTank::create_full(
                MAX_GAS,
                move |_chemical: &ChemicalResource, automation| {
                    // Not the external side, or the output tank is empty: Java's radioactive
                    // escape hatch, minus the data-map test the predicate cannot make.
                    !automation.is_external() || output_for_extract.as_stack().resource().is_none()
                },
                |_, _| true,
                move |_host: &dyn Host, chemical: &ChemicalResource| {
                    let stack = ChemicalStack::new(chemical.id().clone(), 1);
                    recipes
                        .table()
                        .is_some_and(|table| table.centrifuging.cache.contains_input(&stack))
                },
                None,
                None,
                Some(Arc::new(AlwaysAllowAttributeValidator)),
                Some(listener.contents()),
            )?)
        };
        // `inputSlot = ChemicalInventorySlot.fill(inputTank, listener, 5, 56)`, minus.
        let input_slot = ChemicalInventorySlot::fill(
            Arc::clone(&input_tank) as Arc<dyn ChemicalTank>,
            Some(listener.contents()),
            5,
            56,
        );
        input_slot
            .handler()
            .base()
            .set_slot_type(ContainerSlotType::Input)
            .set_slot_overlay(Some(SlotOverlay::Minus));
        // `outputSlot = ChemicalInventorySlot.drain(outputTank, listener, 155, 56)`, plus.
        let output_slot = ChemicalInventorySlot::drain(
            Arc::clone(&output_tank) as Arc<dyn ChemicalTank>,
            Some(listener.contents()),
            155,
            56,
        );
        output_slot
            .handler()
            .base()
            .set_slot_type(ContainerSlotType::Output)
            .set_slot_overlay(Some(SlotOverlay::Plus));
        let mut machine = Machine::with_recipes(
            block_type,
            &CENTRIFUGE_ERRORS,
            BASE_TICKS_REQUIRED,
            MachineSlots::of(None, None)
                .with_chemical(Arc::clone(&input_slot), Arc::clone(&input_tank))
                .with_chemical_output(Arc::clone(&output_slot), Arc::clone(&output_tank)),
            upgrades,
            recheck_offset,
            recipes.clone(),
            listener.clone(),
        )?
        .with_exponential_speed();
        let container = machine.energy_container();
        machine.slots.energy = Some(EnergyInventorySlot::fill_or_convert(
            container,
            Arc::new(EnergyConversionTable::new(recipes)),
            Some(listener.contents()),
            155,
            14,
        ));
        Ok(Self {
            machine: ProgressMachine::new(machine, ()),
            input_tank,
            output_tank,
        })
    }

    /// `TileEntityIsotopicCentrifuge.onUpdateServer`.
    pub fn tick(&mut self, host: &mut dyn ServerHost) -> bool {
        self.machine.tick(host)
    }

    /// The chemical the output tank holds (`outputTank.getStack`).
    pub fn stored(&self) -> ChemicalStack {
        chemical_of(&self.output_tank)
    }

    /// Whether the input tank takes `chemical` (`containsRecipe`, its validator).
    pub fn accepts_chemical(&self, chemical: &ChemicalResource) -> bool {
        let stack = ChemicalStack::new(chemical.id().clone(), 1);
        self.machine
            .machine
            .table()
            .is_some_and(|table| table.centrifuging.cache.contains_input(&stack))
    }
}
