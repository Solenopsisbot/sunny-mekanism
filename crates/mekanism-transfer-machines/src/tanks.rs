// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The tanks these machines hold besides package E1's single chemical tank
//! (`getInitialFluidTanks`, `getInitialChemicalTanks`).
//!
//! | Mekanism | Here |
//! |---|---|
//! | `BasicFluidTank.output(MAX_FLUID, listener)` (pump) | [`output_fluid_tank`] |
//! | `BasicFluidTank.input(MAX_FLUID, this::containsRecipe, …)` (separator) | [`separator_fluid_tank`] |
//! | `BasicChemicalTank.output(MAX_GAS, …)` (separator, reaction chamber, solar) | [`output_gas_tank`] |
//! | `BasicChemicalTank.create(MAX_GAS, radioactiveInputTankPredicate(…), …)` | [`radioactive_input_tank`] |
//! | `BasicChemicalTank.create(CAPACITY, (_, type) -> !external \|\| mode, …)` (rotary) | [`rotary_gas_tank`] |
//! | `BasicFluidTank.create(CAPACITY, (_, type) -> !external \|\| !mode, …)` (rotary) | [`rotary_fluid_tank`] |

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use mekanism_api::AutomationType;
use mekanism_api::ContentsListener;
use mekanism_api::chemical::{
    AlwaysAllowAttributeValidator, BasicChemicalTank, ChemicalResource, ChemicalStack,
};
use mekanism_api::resource::ResourceContainer;
use mekanism_containers::fluid::BasicFluidTank;
use mekanism_machines::base::Recipes;
use mod_api::{FluidResource, Host};

/// One bucket of fluid (`FluidType.BUCKET_VOLUME`), the unit every fluid amount is in.
pub const BUCKET: i64 = 1000;

/// `TileEntityElectricPump.MAX_FLUID` and `TileEntityFluidicPlenisher.MAX_FLUID`: ten buckets.
pub const MAX_FLUID: i64 = 10 * BUCKET;

/// `TileEntityElectrolyticSeparator.MAX_GAS`: two thousand four hundred units of each chemical.
pub const SEPARATOR_MAX_GAS: i64 = 2_400;

/// `TileEntityElectrolyticSeparator.MAX_FLUID`: twenty-four buckets of water.
pub const SEPARATOR_MAX_FLUID: i64 = 24 * BUCKET;

/// `TileEntityPressurizedReactionChamber.MAX_GAS` and `.MAX_FLUID`: ten buckets.
pub const REACTION_MAX_GAS: i64 = 10 * BUCKET;

/// `TileEntityAntiprotonicNucleosynthesizer.MAX_GAS`: ten buckets.
pub const NUCLEOSYNTHESIZER_MAX_GAS: i64 = 10 * BUCKET;

/// `TileEntitySolarNeutronActivator.MAX_GAS`: ten buckets.
pub const SOLAR_MAX_GAS: i64 = 10 * BUCKET;

/// `TileEntityRotaryCondensentrator.CAPACITY`: ten buckets, of chemical and of fluid alike.
pub const ROTARY_CAPACITY: i64 = 10 * BUCKET;

/// The pump's own tank, which only it fills (`BasicFluidTank.output(MAX_FLUID, listener)`).
pub fn output_fluid_tank(listener: Option<Arc<dyn ContentsListener>>) -> Arc<BasicFluidTank> {
    Arc::new(BasicFluidTank::output(MAX_FLUID, listener).expect("a positive capacity"))
}

/// Whether the `separating` type has a recipe for `fluid`.
pub fn separating_recipe_for(recipes: &Recipes, fluid: &FluidResource) -> bool {
    let held = Some(fluid.to_stack(1));
    recipes
        .table()
        .is_some_and(|table| table.separating.cache.contains_input(&held))
}

/// The separator's water tank (`BasicFluidTank.input(MAX_FLUID, this::containsRecipe, …)`): it
/// takes a fluid the `separating` type has a recipe for.
pub fn separator_fluid_tank(
    recipes: &Recipes,
    listener: Option<Arc<dyn ContentsListener>>,
) -> Arc<BasicFluidTank> {
    let recipes = recipes.clone();
    Arc::new(
        BasicFluidTank::input(
            SEPARATOR_MAX_FLUID,
            move |_host: &dyn Host, fluid: &FluidResource| separating_recipe_for(&recipes, fluid),
            listener,
        )
        .expect("a positive capacity"),
    )
}

/// An output chemical tank (`BasicChemicalTank.output(capacity, listener)`).
pub fn output_gas_tank(
    capacity: i64,
    listener: Option<Arc<dyn ContentsListener>>,
) -> Arc<BasicChemicalTank> {
    Arc::new(BasicChemicalTank::output(capacity, listener).expect("a positive capacity"))
}

/// An input tank whose chemical some recipe uses as its input
/// (`BasicChemicalTank.create(MAX_GAS, …, this::containsRecipe, ChemicalAttributeValidator.ALWAYS_ALLOW, …)`).
pub fn recipe_input_tank(
    capacity: i64,
    contains_recipe: impl Fn(&dyn Host, &ChemicalResource) -> bool + Send + Sync + 'static,
    listener: Option<Arc<dyn ContentsListener>>,
) -> Arc<BasicChemicalTank> {
    Arc::new(
        BasicChemicalTank::input(capacity, contains_recipe, listener).expect("a positive capacity"),
    )
}

/// The reaction chamber's and the solar activator's input tank
/// (`BasicChemicalTank.create(MAX_GAS, MekContainerHelper.radioactiveInputTankPredicate(…), …,
/// ChemicalAttributeValidator.ALWAYS_ALLOW, listener)`).
///
/// The extraction rule is Java's first half — an external extractor may empty the input tank while
/// the output tank is empty — and its radiation half is a gap: the container's extraction predicate
/// is handed no host, so nothing can ask whether the chemical is radioactive
/// ([docs/gaps/port-e3c.md](../../docs/gaps/port-e3c.md)).
pub fn radioactive_input_tank(
    capacity: i64,
    output: Arc<BasicChemicalTank>,
    validator: impl Fn(&dyn Host, &ChemicalResource) -> bool + Send + Sync + 'static,
    listener: Option<Arc<dyn ContentsListener>>,
) -> Arc<BasicChemicalTank> {
    Arc::new(
        BasicChemicalTank::create_full(
            capacity,
            move |_chemical: &ChemicalResource, automation_type: AutomationType| {
                !automation_type.is_external() || output.is_empty()
            },
            |_chemical: &ChemicalResource, _automation_type: AutomationType| true,
            validator,
            None,
            None,
            Some(Arc::new(AlwaysAllowAttributeValidator)),
            listener,
        )
        .expect("a positive capacity"),
    )
}

/// The reaction chamber's fluid input tank (`BasicFluidTank.input(MAX_FLUID, (fluidType, _) ->
/// containsRecipeBAC(inputSlot.resource(), fluidType, inputGasTank.resource()), this::containsRecipeB,
/// …)`): a fluid some `reaction` recipe takes.
pub fn reaction_fluid_tank(
    capacity: i64,
    recipes: &Recipes,
    listener: Option<Arc<dyn ContentsListener>>,
) -> Arc<BasicFluidTank> {
    let recipes = recipes.clone();
    Arc::new(
        BasicFluidTank::input(
            capacity,
            move |_host: &dyn Host, fluid: &FluidResource| {
                let held = Some(fluid.to_stack(1));
                recipes
                    .table()
                    .is_some_and(|table| table.reaction.cache.contains_input_b(&held))
            },
            listener,
        )
        .expect("a positive capacity"),
    )
}

/// Whether any `reaction` recipe uses `chemical` as its chemical input (`containsRecipeC`).
pub fn reaction_recipe_uses(recipes: &Recipes, chemical: &ChemicalResource) -> bool {
    let stack = ChemicalStack::new(chemical.id().clone(), 1);
    recipes
        .table()
        .is_some_and(|table| table.reaction.cache.contains_input_c(&stack))
}

/// Whether any `nucleosynthesizing` recipe uses `chemical` as its chemical input
/// (`containsRecipeB`).
pub fn nucleosynthesizing_recipe_uses(recipes: &Recipes, chemical: &ChemicalResource) -> bool {
    let stack = ChemicalStack::new(chemical.id().clone(), 1);
    recipes
        .table()
        .is_some_and(|table| table.nucleosynthesizing.cache.contains_input_b(&stack))
}

/// Whether any `activating` recipe uses `chemical` as its input (`containsRecipe`).
pub fn activating_recipe_for(recipes: &Recipes, chemical: &ChemicalResource) -> bool {
    let stack = ChemicalStack::new(chemical.id().clone(), 1);
    recipes
        .table()
        .is_some_and(|table| table.activating.cache.contains_input(&stack))
}

/// The rotary condensentrator's chemical tank
/// (`BasicChemicalTank.create(CAPACITY, (_, type) -> !external || mode, …)`).
///
/// `mode` is `true` while the machine condenses a fluid into a chemical; the tank is the machine's
/// input only in the other direction.
pub fn rotary_gas_tank(
    mode: Arc<AtomicBool>,
    recipes: Recipes,
    listener: Option<Arc<dyn ContentsListener>>,
) -> Arc<BasicChemicalTank> {
    let extract_mode = Arc::clone(&mode);
    let insert_mode = Arc::clone(&mode);
    Arc::new(
        BasicChemicalTank::create_full(
            ROTARY_CAPACITY,
            move |_chemical: &ChemicalResource, automation_type: AutomationType| {
                !automation_type.is_external() || extract_mode.load(Ordering::Relaxed)
            },
            move |_chemical: &ChemicalResource, automation_type: AutomationType| {
                automation_type.is_internal() || !insert_mode.load(Ordering::Relaxed)
            },
            move |_host: &dyn Host, chemical: &ChemicalResource| {
                let stack = ChemicalStack::new(chemical.id().clone(), 1);
                recipes
                    .table()
                    .is_some_and(|table| table.rotary.cache.contains_input_chemical(&stack))
            },
            None,
            None,
            Some(Arc::new(AlwaysAllowAttributeValidator)),
            listener,
        )
        .expect("a positive capacity"),
    )
}

/// The rotary condensentrator's fluid tank
/// (`BasicFluidTank.create(CAPACITY, (_, type) -> !external || !mode, …)`).
pub fn rotary_fluid_tank(
    mode: Arc<AtomicBool>,
    recipes: Recipes,
    listener: Option<Arc<dyn ContentsListener>>,
) -> Arc<BasicFluidTank> {
    let extract_mode = Arc::clone(&mode);
    let insert_mode = Arc::clone(&mode);
    Arc::new(
        BasicFluidTank::create_full(
            ROTARY_CAPACITY,
            move |_fluid: &FluidResource, automation_type: AutomationType| {
                !automation_type.is_external() || !extract_mode.load(Ordering::Relaxed)
            },
            move |_fluid: &FluidResource, automation_type: AutomationType| {
                automation_type.is_internal() || insert_mode.load(Ordering::Relaxed)
            },
            move |_host: &dyn Host, fluid: &FluidResource| {
                let held = Some(fluid.to_stack(1));
                recipes
                    .table()
                    .is_some_and(|table| table.rotary.cache.contains_input_fluid(&held))
            },
            None,
            None,
            listener,
        )
        .expect("a positive capacity"),
    )
}
