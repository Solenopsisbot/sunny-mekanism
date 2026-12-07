// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! What a factory names about its recipe type, and the nine kinds' mapping onto the four families
//! (`TileEntityItemStackToItemStackFactory`, `TileEntitySawingFactory`,
//! `TileEntityCombiningFactory`, `TileEntityItemStackChemicalToItemStackFactory`).
//!
//! A factory's kind (`FactoryType`) picks one recipe family and one lookup inside it:
//!
//! | Factory type | Family | cache |
//! |---|---|---|
//! | `SMELTING`, `ENRICHING`, `CRUSHING` | [`mekanism_machines::electric::ItemToItemRecipe`] | one input, one output |
//! | `SAWING` | `BasicSawmillRecipe` | one input, a main and a chance output |
//! | `COMBINING` | `BasicCombinerRecipe` | two items (the second is shared by every process) |
//! | `COMPRESSING`, `INJECTING`, `PURIFYING`, `INFUSING` | [`ChemicalToItemRecipe`] | an item and a shared chemical tank |
//!
//! The three item-to-item kinds, the sawmill and the combiner reuse package E1's
//! [`MachineRecipe`] impls unchanged — they are the same single-process machines, only with one
//! cache per process. The chemical kinds have no E1 impl for every one of them (E1 ported the
//! compressor; E2 owns the injecting and purifying chambers), so [`ChemicalToItemRecipe`] is this
//! package's own value over the four recipe structs, exactly the way E1's `ItemToItemRecipe` is one
//! value over crushing, enriching and smelting. The cached-recipe shape is E1's
//! [`cached_item_chemical`](mekanism_machines::advanced::cached_item_chemical) for all four.
//!
//! What a *factory* adds to a recipe family is what Java's `TileEntityFactory` declares abstract:
//! how much of an item one operation needs ([`FactoryRecipe::needed_input`], the sort's `minPerSlot`),
//! whether a cached recipe still fits an input type (`isCachedRecipeValid`), whether the type has a
//! recipe for an item at all (`containsRecipe`), and which recipe a *candidate* input would make into
//! the process's output slots (`findRecipe`, the insertion test).

use std::sync::Arc;

use mekanism_api::chemical::ChemicalStack;
use mekanism_machines::advanced::{cached_item_chemical, constant_usage};
use mekanism_machines::base::Machine;
use mekanism_machines::electric::{ElectricKind, ItemToItemRecipe};
use mekanism_machines::recipe::MachineRecipe;
use mekanism_machines::smelting::VanillaSmelting;
use mekanism_recipe_lookup::table::RecipeTable;
use mekanism_recipes::basic::{
    BasicCombinerRecipe, BasicCompressingRecipe, BasicInjectingRecipe,
    BasicMetallurgicInfuserRecipe, BasicPurifyingRecipe, BasicSawmillRecipe,
};
use mekanism_recipes::cache::CachedRecipe;
use mekanism_recipes::combiner::CombinerRecipe;
use mekanism_recipes::ingredient::InputIngredient;
use mekanism_recipes::item_chemical_to_item_stack::ItemStackChemicalToItemStackRecipe;
use mekanism_recipes::item_chemical_to_object::ItemStackChemicalToObjectRecipe;
use mekanism_recipes::mekanism_recipe::{MekanismRecipe, RecipeMeta};
use mekanism_recipes::single_input::SingleInputRecipe;
use mekanism_recipes::two_input::TwoInputMekRecipe;
use mod_api::{ItemResource, ItemStack, RandomSource};

/// The recipe table and the vanilla smelting fallback a factory's lookups read.
///
/// A slot's validator is built before the machine it belongs to, and Java's validator closes over
/// the tile; the port hands it this instead, which is every recipe input the four lookups below
/// read.
#[derive(Clone)]
pub struct FactoryInputs {
    /// Where the recipe table is read (`MekanismRecipeType.cachedRecipes`).
    pub recipes: mekanism_machines::base::Recipes,
    /// The Energized Smelter's vanilla smelting recipes, for a smelting factory
    /// (`MekanismRecipeType.SMELTING`'s copy of them); `None` for every other kind.
    pub smelting: Option<Arc<VanillaSmelting>>,
}

impl FactoryInputs {
    /// The inputs of a factory over `recipes`, with no vanilla smelting fallback.
    pub fn new(recipes: mekanism_machines::base::Recipes) -> Self {
        Self {
            recipes,
            smelting: None,
        }
    }

    /// The same with the smelting factory's fallback.
    pub fn with_smelting(mut self, smelting: Arc<VanillaSmelting>) -> Self {
        self.smelting = Some(smelting);
        self
    }

    /// The table in force.
    pub fn table(&self) -> Option<Arc<RecipeTable>> {
        self.recipes.table()
    }
}

/// The machine's shared second input, for the "would this input produce that" test: the combiner's
/// extra item slot, or the chemical tank of the four advanced kinds.
#[derive(Clone)]
pub enum SecondInput {
    /// `extraSlot.resource()`: the combiner's second item input, one slot for every process.
    Item(Option<ItemStack>),
    /// `chemicalTank.resource()`: the chemical the advanced kinds draw on, one tank for every
    /// process.
    Chemical(ChemicalStack),
}

impl SecondInput {
    /// The item half of the pair, or `None` for a machine whose second input is a chemical.
    pub fn item(&self) -> Option<ItemStack> {
        match self {
            Self::Item(stack) => stack.clone(),
            Self::Chemical(_) => None,
        }
    }

    /// The chemical half of the pair, or the empty chemical for an item pair.
    pub fn chemical(&self) -> ChemicalStack {
        match self {
            Self::Item(_) => ChemicalStack::empty(),
            Self::Chemical(stack) => stack.clone(),
        }
    }
}

/// Which item-and-chemical kind a factory of that family is (`FactoryType`'s four advanced kinds).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChemicalKind {
    /// `mekanism:compressing` (the osmium compressor's factory).
    Compressing,
    /// `mekanism:injecting` (the chemical injection chamber's factory).
    Injecting,
    /// `mekanism:purifying` (the purification chamber's factory).
    Purifying,
    /// `mekanism:metallurgic_infusing` (the metallurgic infuser's factory).
    Infusing,
}

impl ChemicalKind {
    /// Whether this kind's chemical use is statistical (`useStatisticalMechanics`: the two kinds
    /// whose chemical is consumed a little at a time), rather than the fixed total `getBaseUsage`
    /// spreads over the operation.
    pub const fn uses_statistical_mechanics(self) -> bool {
        matches!(self, Self::Injecting | Self::Purifying)
    }

    /// Whether the tank may be emptied from outside (`allowExtractingChemical`): compressing and
    /// infusing hand their chemical back, injecting and purifying do not.
    pub const fn allows_extracting_chemical(self) -> bool {
        matches!(self, Self::Compressing | Self::Infusing)
    }
}

/// The item-and-chemical recipe of one of the four advanced factory kinds
/// (`ItemStackChemicalToItemStackRecipe`): the four concrete structs behind one value, the way
/// `ItemToItemRecipe` holds crushing, enriching and smelting.
///
/// The table hands out `Arc`s, so the variants hold them; a recipe is never copied.
pub enum ChemicalToItemRecipe {
    /// `BasicCompressingRecipe`.
    Compressing(Arc<BasicCompressingRecipe>),
    /// `BasicInjectingRecipe`.
    Injecting(Arc<BasicInjectingRecipe>),
    /// `BasicPurifyingRecipe`.
    Purifying(Arc<BasicPurifyingRecipe>),
    /// `BasicMetallurgicInfuserRecipe`.
    Infusing(Arc<BasicMetallurgicInfuserRecipe>),
}

impl MekanismRecipe for ChemicalToItemRecipe {
    fn meta(&self) -> &RecipeMeta {
        match self {
            Self::Compressing(recipe) => recipe.meta(),
            Self::Injecting(recipe) => recipe.meta(),
            Self::Purifying(recipe) => recipe.meta(),
            Self::Infusing(recipe) => recipe.meta(),
        }
    }

    fn type_id(&self) -> &'static str {
        match self {
            Self::Compressing(recipe) => recipe.type_id(),
            Self::Injecting(recipe) => recipe.type_id(),
            Self::Purifying(recipe) => recipe.type_id(),
            Self::Infusing(recipe) => recipe.type_id(),
        }
    }

    fn missing_tags(&self) -> Vec<String> {
        match self {
            Self::Compressing(recipe) => recipe.missing_tags(),
            Self::Injecting(recipe) => recipe.missing_tags(),
            Self::Purifying(recipe) => recipe.missing_tags(),
            Self::Infusing(recipe) => recipe.missing_tags(),
        }
    }
}

/// The two inputs of a [`ChemicalToItemRecipe`], dispatching to the four structs' own trait impls.
impl TwoInputMekRecipe for ChemicalToItemRecipe {
    type StackA = Option<ItemStack>;
    type IngredientA = mekanism_recipes::ingredient::ItemStackIngredient;
    type StackB = ChemicalStack;
    type IngredientB = mekanism_recipes::ingredient::ChemicalStackIngredient;
    type Output = ItemStack;

    fn input_a(&self) -> &Self::IngredientA {
        self.item_input()
    }

    fn input_b(&self) -> &Self::IngredientB {
        self.chemical_input()
    }

    fn output(
        &self,
        input_a: &Self::StackA,
        input_b: &Self::StackB,
        random: &mut dyn RandomSource,
    ) -> Self::Output {
        match self {
            Self::Compressing(recipe) => recipe.output(input_a, input_b, random),
            Self::Injecting(recipe) => recipe.output(input_a, input_b, random),
            Self::Purifying(recipe) => recipe.output(input_a, input_b, random),
            Self::Infusing(recipe) => recipe.output(input_a, input_b, random),
        }
    }
}

impl ItemStackChemicalToObjectRecipe for ChemicalToItemRecipe {
    fn per_tick_usage(&self) -> bool {
        match self {
            Self::Compressing(recipe) => recipe.per_tick_usage(),
            Self::Injecting(recipe) => recipe.per_tick_usage(),
            Self::Purifying(recipe) => recipe.per_tick_usage(),
            Self::Infusing(recipe) => recipe.per_tick_usage(),
        }
    }

    fn item_input(&self) -> &Self::IngredientA {
        match self {
            Self::Compressing(recipe) => recipe.item_input(),
            Self::Injecting(recipe) => recipe.item_input(),
            Self::Purifying(recipe) => recipe.item_input(),
            Self::Infusing(recipe) => recipe.item_input(),
        }
    }

    fn chemical_input(&self) -> &Self::IngredientB {
        match self {
            Self::Compressing(recipe) => recipe.chemical_input(),
            Self::Injecting(recipe) => recipe.chemical_input(),
            Self::Purifying(recipe) => recipe.chemical_input(),
            Self::Infusing(recipe) => recipe.chemical_input(),
        }
    }
}

impl ItemStackChemicalToItemStackRecipe for ChemicalToItemRecipe {}

impl MachineRecipe for ChemicalToItemRecipe {
    type Kind = ChemicalKind;

    fn find(machine: &Machine, kind: ChemicalKind, cache_index: i32) -> Option<Arc<Self>> {
        let item = machine
            .slots
            .process(cache_index)
            .expect("a factory's process slots")
            .item_input();
        let chemical = machine.slots.chemical_input();
        let table = machine.table()?;
        match kind {
            ChemicalKind::Compressing => table
                .compressing
                .cache
                .find_first_recipe(&item, &chemical)
                .map(|recipe| Arc::new(Self::Compressing(Arc::clone(recipe)))),
            ChemicalKind::Injecting => table
                .injecting
                .cache
                .find_first_recipe(&item, &chemical)
                .map(|recipe| Arc::new(Self::Injecting(Arc::clone(recipe)))),
            ChemicalKind::Purifying => table
                .purifying
                .cache
                .find_first_recipe(&item, &chemical)
                .map(|recipe| Arc::new(Self::Purifying(Arc::clone(recipe)))),
            ChemicalKind::Infusing => table
                .metallurgic_infusing
                .cache
                .find_first_recipe(&item, &chemical)
                .map(|recipe| Arc::new(Self::Infusing(Arc::clone(recipe)))),
        }
    }

    fn cached(
        machine: &Machine,
        kind: ChemicalKind,
        cache_index: i32,
        recipe: Arc<Self>,
    ) -> Box<dyn CachedRecipe<Self>> {
        // `TileEntityItemStackChemicalToItemStackFactory.createNewCachedRecipe`: the per-tick shape
        // with `constantUse(baseTotalUsage, getTicksRequired)`, or the statistical mean when the
        // kind uses statistical mechanics.
        if kind.uses_statistical_mechanics() {
            let usage = machine
                .statistical_usage
                .clone()
                .expect("a statistical factory hands its mean to the machine");
            cached_item_chemical(
                machine,
                cache_index,
                recipe,
                move |_used_so_far, _operating_ticks| usage(),
            )
        } else {
            cached_item_chemical(machine, cache_index, recipe, constant_usage(machine))
        }
    }
}

/// What a factory asks of the recipe family it runs, on top of [`MachineRecipe`].
///
/// Java's `TileEntityFactory` declares these four abstract methods; each family answers them from
/// its own recipe type. They are this package's trait rather than the base's because only a factory
/// sorts its inputs, checks that a candidate input still produces what its output slot holds, and
/// asks how many items one operation needs.
/// Factories copy the kind every tick, and all four factory families use copyable kinds.
pub trait FactoryRecipe: MachineRecipe<Kind: Copy> {
    /// The loaded recipe holder the monitor credits for a completed operation.
    fn holder_id(&self, machine: &Machine) -> Option<Arc<str>>;

    /// The experience one operation of the loaded recipe `id` gives (`level.recipeAccess().byKey(id)`
    /// over the family's types), or `None` when no loaded recipe of the family has that id, which is
    /// a recipe a reload removed: Java awards nothing for it.
    fn experience_of(inputs: &FactoryInputs, kind: Self::Kind, id: &str) -> Option<f32>;

    /// `getNeededInput(recipe, inputType)`: how many of `item` one operation needs (`minPerSlot`).
    fn needed_input(recipe: &Self, item: &ItemResource) -> i32;

    /// `isCachedRecipeValid(cached, itemType)`: whether the cached `recipe` still fits `item` and
    /// the machine's shared second input (the combiner's extra slot, the chemical tank).
    fn handles(recipe: &Self, item: &ItemResource, shared: &SecondInput) -> bool;

    /// `containsRecipe`/`containsRecipeA`: whether the kind's type has any recipe for `item`, which
    /// is the input slot's insert predicate (`isValidInputItem`).
    fn contained(inputs: &FactoryInputs, kind: Self::Kind, item: &ItemResource) -> bool;

    /// `isItemValidForSlot(itemType)`: the *pair* test, on top of [`Self::contained`] — the
    /// combiner and the advanced kinds ask whether the item pairs with what the shared second
    /// input holds, and the one-input kinds answer `true` because [`Self::contained`] is all there
    /// is to ask.
    fn valid_for_slot(
        inputs: &FactoryInputs,
        kind: Self::Kind,
        item: &ItemResource,
        shared: &SecondInput,
    ) -> bool;

    /// `containsRecipeB`: whether the kind's type uses `second` as its *second* input, which is
    /// the combiner's extra slot's and the chemical tank's own validator.
    fn contained_second(inputs: &FactoryInputs, kind: Self::Kind, second: &SecondInput) -> bool;

    /// `findRecipe(fallbackInput, outputSlot, secondaryOutputSlot)`: the first recipe `item` makes
    /// whose output the process's output slots can still take, or `None`.
    ///
    /// The output contents are what the process already holds; a recipe whose outputs differ is
    /// refused, which is what stops the factory from putting two item kinds in one output slot.
    #[allow(clippy::too_many_arguments)]
    fn find_for(
        inputs: &FactoryInputs,
        kind: Self::Kind,
        item: &ItemResource,
        shared: &SecondInput,
        output: Option<&ItemStack>,
        secondary: Option<&ItemStack>,
    ) -> Option<Arc<Self>>;
}

/// The experience of the recipe `id` in `recipe_type` (`byKey(id)` over one loaded type).
fn experience_in<R: MekanismRecipe>(
    recipe_type: &mekanism_recipe_lookup::RecipeType<R>,
    id: &str,
) -> Option<f32> {
    recipe_type
        .recipes()
        .iter()
        .find(|recipe| {
            recipe_type
                .holder_id(recipe)
                .is_some_and(|holder| holder.as_ref() == id)
        })
        .map(|recipe| recipe.experience())
}

/// Whether an output slot holding `contents` can take `output`
/// (`outputContents.matches(recipe.getOutput(…))`): it is empty, or the same item with compatible
/// components.
pub fn output_fits(contents: Option<&ItemStack>, output: &ItemStack) -> bool {
    match contents {
        None => true,
        Some(contents) => ItemResource::of(contents).matches(output),
    }
}

impl FactoryRecipe for ItemToItemRecipe {
    fn holder_id(&self, machine: &Machine) -> Option<Arc<str>> {
        match self {
            Self::Vanilla(recipe) => Some(recipe.holder_id()),
            Self::Smelting(recipe) => machine.table()?.smelting.recipe_type.holder_id(recipe),
            Self::Crushing(recipe) => machine.table()?.crushing.recipe_type.holder_id(recipe),
            Self::Enriching(recipe) => machine.table()?.enriching.recipe_type.holder_id(recipe),
        }
    }

    fn experience_of(inputs: &FactoryInputs, kind: ElectricKind, id: &str) -> Option<f32> {
        let table = inputs.table()?;
        // The mod's own type first, then vanilla's recipes for the smelting kind, as `find_for`.
        let own = match kind {
            ElectricKind::Enriching => experience_in(&table.enriching.recipe_type, id),
            ElectricKind::Crushing => experience_in(&table.crushing.recipe_type, id),
            ElectricKind::Smelting => experience_in(&table.smelting.recipe_type, id),
        };
        own.or_else(|| {
            if kind != ElectricKind::Smelting {
                return None;
            }
            inputs
                .smelting
                .as_ref()?
                .index()?
                .recipes()
                .iter()
                .find(|recipe| recipe.holder_id().as_ref() == id)
                .map(|recipe| recipe.experience())
        })
    }

    fn needed_input(recipe: &Self, item: &ItemResource) -> i32 {
        recipe.input().needed_amount(item)
    }

    fn handles(recipe: &Self, item: &ItemResource, _shared: &SecondInput) -> bool {
        recipe.input().test_type(&item.to_stack(1))
    }

    fn contained(inputs: &FactoryInputs, kind: ElectricKind, item: &ItemResource) -> bool {
        let stack = item.to_stack(1);
        let own = inputs
            .table()
            .is_some_and(|table| kind.lookup().contains(&table, &stack));
        // `MekanismRecipeType.SMELTING` also holds vanilla's own recipes in Java; the port keeps
        // them outside the type ([`mekanism_machines::smelting`]), so the smelting factory accepts
        // what they make too.
        own || (kind == ElectricKind::Smelting
            && inputs
                .smelting
                .as_ref()
                .is_some_and(|smelting| smelting.find(&stack).is_some()))
    }

    fn valid_for_slot(
        _inputs: &FactoryInputs,
        _kind: ElectricKind,
        _item: &ItemResource,
        _shared: &SecondInput,
    ) -> bool {
        // "contains recipe in general already validated by isValidInputItem".
        true
    }

    fn contained_second(
        _inputs: &FactoryInputs,
        _kind: ElectricKind,
        _second: &SecondInput,
    ) -> bool {
        false
    }

    fn find_for(
        inputs: &FactoryInputs,
        kind: ElectricKind,
        item: &ItemResource,
        _shared: &SecondInput,
        output: Option<&ItemStack>,
        _secondary: Option<&ItemStack>,
    ) -> Option<Arc<Self>> {
        let input = item.to_stack(1);
        let table = inputs.table()?;
        match kind {
            ElectricKind::Enriching => table
                .enriching
                .cache
                .find_type_based_recipe_holder(&input, |recipe| {
                    output_fits(output, recipe.output_raw())
                })
                .map(|recipe| Arc::new(Self::Enriching(Arc::clone(recipe)))),
            ElectricKind::Crushing => table
                .crushing
                .cache
                .find_type_based_recipe_holder(&input, |recipe| {
                    output_fits(output, recipe.output_raw())
                })
                .map(|recipe| Arc::new(Self::Crushing(Arc::clone(recipe)))),
            ElectricKind::Smelting => {
                // The mod's own type first, then vanilla's recipes, which the port keeps outside
                // the type.
                let own = table
                    .smelting
                    .cache
                    .find_type_based_recipe_holder(&input, |recipe| {
                        output_fits(output, recipe.output_raw())
                    })
                    .map(|recipe| Arc::new(Self::Smelting(Arc::clone(recipe))));
                own.or_else(|| {
                    let smelting = inputs.smelting.as_ref()?;
                    smelting
                        .index()?
                        .recipes()
                        .iter()
                        .find(|recipe| {
                            recipe.input().test_type(&input)
                                && output_fits(output, recipe.output_raw())
                        })
                        .map(|recipe| Arc::new(Self::Vanilla(Arc::clone(recipe))))
                })
            }
        }
    }
}

impl FactoryRecipe for BasicSawmillRecipe {
    fn holder_id(&self, machine: &Machine) -> Option<Arc<str>> {
        machine.table()?.sawing.recipe_type.holder_id(self)
    }

    fn experience_of(inputs: &FactoryInputs, _kind: (), id: &str) -> Option<f32> {
        experience_in(&inputs.table()?.sawing.recipe_type, id)
    }

    fn needed_input(recipe: &Self, item: &ItemResource) -> i32 {
        recipe.input().needed_amount(item)
    }

    fn handles(recipe: &Self, item: &ItemResource, _shared: &SecondInput) -> bool {
        recipe.input().test_type(&item.to_stack(1))
    }

    fn contained(inputs: &FactoryInputs, _kind: (), item: &ItemResource) -> bool {
        let stack = item.to_stack(1);
        inputs
            .table()
            .is_some_and(|table| table.sawing.cache.contains_input(&stack))
    }

    fn valid_for_slot(
        _inputs: &FactoryInputs,
        _kind: (),
        _item: &ItemResource,
        _shared: &SecondInput,
    ) -> bool {
        true
    }

    fn contained_second(_inputs: &FactoryInputs, _kind: (), _second: &SecondInput) -> bool {
        false
    }

    fn find_for(
        inputs: &FactoryInputs,
        _kind: (),
        item: &ItemResource,
        _shared: &SecondInput,
        output: Option<&ItemStack>,
        secondary: Option<&ItemStack>,
    ) -> Option<Arc<Self>> {
        let input = item.to_stack(1);
        let table = inputs.table()?;
        table
            .sawing
            .cache
            .find_type_based_recipe_holder(&input, |recipe| {
                // `CAN_OUTPUTS_STACK`: the main output must fit, and the chance output must fit the
                // secondary slot when the recipe has one to give.
                if let Some(main) = recipe.main_output_raw()
                    && !output_fits(output, main)
                {
                    return false;
                }
                match (secondary, recipe.secondary_output_raw()) {
                    (None, _) | (Some(_), None) => true,
                    (Some(contents), Some(max)) => ItemResource::of(contents).matches(max),
                }
            })
            .map(Arc::clone)
    }
}

impl FactoryRecipe for BasicCombinerRecipe {
    fn holder_id(&self, machine: &Machine) -> Option<Arc<str>> {
        machine.table()?.combining.recipe_type.holder_id(self)
    }

    fn experience_of(inputs: &FactoryInputs, _kind: (), id: &str) -> Option<f32> {
        experience_in(&inputs.table()?.combining.recipe_type, id)
    }

    fn needed_input(recipe: &Self, item: &ItemResource) -> i32 {
        recipe.main_input().needed_amount(item)
    }

    fn handles(recipe: &Self, item: &ItemResource, shared: &SecondInput) -> bool {
        let extra = shared.item();
        recipe.main_input().test_type(&item.to_stack(1))
            && (extra.is_none() || recipe.extra_input().test_type(&extra))
    }

    fn contained(inputs: &FactoryInputs, _kind: (), item: &ItemResource) -> bool {
        let stack = item.to_stack(1);
        inputs
            .table()
            .is_some_and(|table| table.combining.cache.contains_input_a(&stack))
    }

    fn valid_for_slot(
        inputs: &FactoryInputs,
        _kind: (),
        item: &ItemResource,
        shared: &SecondInput,
    ) -> bool {
        // `containsRecipeAB(itemType, extraSlot.resource())`.
        let Some(stack) = item.to_stack(1) else {
            return false;
        };
        inputs.table().is_some_and(|table| {
            table
                .combining
                .cache
                .contains_input_ab(&Some(stack), &shared.item())
        })
    }

    fn contained_second(inputs: &FactoryInputs, _kind: (), second: &SecondInput) -> bool {
        // The extra slot's own validator: a recipe whose *extra* input is this item
        // (`containsRecipeB`).
        let Some(stack) = second.item() else {
            return false;
        };
        inputs
            .table()
            .is_some_and(|table| table.combining.cache.contains_input_b(&Some(stack)))
    }

    fn find_for(
        inputs: &FactoryInputs,
        _kind: (),
        item: &ItemResource,
        shared: &SecondInput,
        output: Option<&ItemStack>,
        _secondary: Option<&ItemStack>,
    ) -> Option<Arc<Self>> {
        let input = item.to_stack(1);
        let extra = shared.item();
        let table = inputs.table()?;
        table
            .combining
            .cache
            .find_type_based_recipe(&input, &extra, |recipe| {
                output_fits(
                    output,
                    &recipe.output(&input, &extra, &mut mod_api::LegacyRandomSource::new(0)),
                )
            })
            .map(Arc::clone)
    }
}

impl FactoryRecipe for ChemicalToItemRecipe {
    fn holder_id(&self, machine: &Machine) -> Option<Arc<str>> {
        let table = machine.table()?;
        match self {
            Self::Compressing(recipe) => table.compressing.recipe_type.holder_id(recipe),
            Self::Injecting(recipe) => table.injecting.recipe_type.holder_id(recipe),
            Self::Purifying(recipe) => table.purifying.recipe_type.holder_id(recipe),
            Self::Infusing(recipe) => table.metallurgic_infusing.recipe_type.holder_id(recipe),
        }
    }

    fn experience_of(inputs: &FactoryInputs, kind: ChemicalKind, id: &str) -> Option<f32> {
        let table = inputs.table()?;
        // Each kind's table holds its own marker-typed cache; the id lookup is the same.
        match kind {
            ChemicalKind::Compressing => experience_in(&table.compressing.recipe_type, id),
            ChemicalKind::Injecting => experience_in(&table.injecting.recipe_type, id),
            ChemicalKind::Purifying => experience_in(&table.purifying.recipe_type, id),
            ChemicalKind::Infusing => experience_in(&table.metallurgic_infusing.recipe_type, id),
        }
    }

    fn needed_input(recipe: &Self, item: &ItemResource) -> i32 {
        recipe.item_input().needed_amount(item)
    }

    fn handles(recipe: &Self, item: &ItemResource, shared: &SecondInput) -> bool {
        let chemical = shared.chemical();
        recipe.item_input().test_type(&item.to_stack(1))
            && (chemical.is_empty() || recipe.chemical_input().test_type(&chemical))
    }

    fn contained(inputs: &FactoryInputs, kind: ChemicalKind, item: &ItemResource) -> bool {
        let stack = item.to_stack(1);
        inputs.table().is_some_and(|table| match kind {
            ChemicalKind::Compressing => table.compressing.cache.contains_input_a(&stack),
            ChemicalKind::Injecting => table.injecting.cache.contains_input_a(&stack),
            ChemicalKind::Purifying => table.purifying.cache.contains_input_a(&stack),
            ChemicalKind::Infusing => table.metallurgic_infusing.cache.contains_input_a(&stack),
        })
    }

    fn valid_for_slot(
        inputs: &FactoryInputs,
        kind: ChemicalKind,
        item: &ItemResource,
        shared: &SecondInput,
    ) -> bool {
        // `containsRecipeAB(itemType, chemicalTank.resource())`.
        let Some(stack) = item.to_stack(1) else {
            return false;
        };
        let chemical = shared.chemical();
        inputs.table().is_some_and(|table| match kind {
            ChemicalKind::Compressing => table
                .compressing
                .cache
                .contains_input_ab(&Some(stack), &chemical),
            ChemicalKind::Injecting => table
                .injecting
                .cache
                .contains_input_ab(&Some(stack), &chemical),
            ChemicalKind::Purifying => table
                .purifying
                .cache
                .contains_input_ab(&Some(stack), &chemical),
            ChemicalKind::Infusing => table
                .metallurgic_infusing
                .cache
                .contains_input_ab(&Some(stack), &chemical),
        })
    }

    fn contained_second(inputs: &FactoryInputs, kind: ChemicalKind, second: &SecondInput) -> bool {
        // The tank's validator: a recipe of the kind whose second input is this chemical
        // (`containsRecipeB`).
        let chemical = second.chemical();
        inputs.table().is_some_and(|table| match kind {
            ChemicalKind::Compressing => table.compressing.cache.contains_input_b(&chemical),
            ChemicalKind::Injecting => table.injecting.cache.contains_input_b(&chemical),
            ChemicalKind::Purifying => table.purifying.cache.contains_input_b(&chemical),
            ChemicalKind::Infusing => table.metallurgic_infusing.cache.contains_input_b(&chemical),
        })
    }

    fn find_for(
        inputs: &FactoryInputs,
        kind: ChemicalKind,
        item: &ItemResource,
        shared: &SecondInput,
        output: Option<&ItemStack>,
        _secondary: Option<&ItemStack>,
    ) -> Option<Arc<Self>> {
        let input = item.to_stack(1);
        let chemical = shared.chemical();
        let table = inputs.table()?;
        match kind {
            ChemicalKind::Compressing => table
                .compressing
                .cache
                .find_type_based_recipe(&input, &chemical, |recipe| {
                    chemical_matches(output, recipe, &input, &chemical)
                })
                .map(|recipe| Arc::new(Self::Compressing(Arc::clone(recipe)))),
            ChemicalKind::Injecting => table
                .injecting
                .cache
                .find_type_based_recipe(&input, &chemical, |recipe| {
                    chemical_matches(output, recipe, &input, &chemical)
                })
                .map(|recipe| Arc::new(Self::Injecting(Arc::clone(recipe)))),
            ChemicalKind::Purifying => table
                .purifying
                .cache
                .find_type_based_recipe(&input, &chemical, |recipe| {
                    chemical_matches(output, recipe, &input, &chemical)
                })
                .map(|recipe| Arc::new(Self::Purifying(Arc::clone(recipe)))),
            ChemicalKind::Infusing => table
                .metallurgic_infusing
                .cache
                .find_type_based_recipe(&input, &chemical, |recipe| {
                    chemical_matches(output, recipe, &input, &chemical)
                })
                .map(|recipe| Arc::new(Self::Infusing(Arc::clone(recipe)))),
        }
    }
}

/// `CAN_OUTPUT_STACK` for an item-and-chemical recipe: the output slot can take what this recipe
/// makes of the candidate inputs. The chance stream is a throwaway, as this family never draws.
fn chemical_matches<R: ItemStackChemicalToItemStackRecipe>(
    output: Option<&ItemStack>,
    recipe: &R,
    input: &Option<ItemStack>,
    chemical: &ChemicalStack,
) -> bool {
    output_fits(
        output,
        &recipe.output(input, chemical, &mut mod_api::LegacyRandomSource::new(0)),
    )
}
