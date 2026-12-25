// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The mod's recipe table: every type's recipes and cache, rebuilt once per load
//! (`MekanismRecipeType.RECIPE_TYPES` as one object, `MekanismRecipeType.clearCache`).
//!
//! Where the table is built: `tags_updated`, the mod API's "the recipes and tags are published"
//! boundary (`docs/recipes.md` §3.7). The engine keeps a mod-owned type's recipe files but never
//! matches them (`RecipeLookupError::NotMatchable`), so the mod is the one that turns the JSON
//! into recipes — and it can only do that once the items, fluids and tags it names exist, which is
//! exactly this hook. A failed reload does not fire the hook, so the previous table stays in
//! force; that is the port's reload policy for free.
//!
//! How a type is read: `Host::recipes_of_type(id)` gives the files in file order, each with its
//! JSON (`Recipe::json`); each one is parsed by its `Basic*::from_json`, which resolves item ids,
//! fluid ids, tag members and chemical tags through [`RecipeContext`]. A file that will not parse
//! is logged with its id and reason and skipped — one bad data-pack file must not take the load
//! down (`docs/modding/src/how-to/items/reload-stable-recipes.md`). Every recipe that parsed is
//! logged when an ingredient names a tag the load resolved to nothing (Java's
//! `MekanismRecipe.logMissingTags`, called from `checkIncompleteRecipes`), because that recipe can
//! never match and its author wants to know.
//!
//! The one type that is not read from files alone: `mekanism:smelting`. Mekanism has no
//! `mekanism:smelting` file of its own; after the type's own files it copies every
//! `minecraft:smelting` recipe in as a `BasicSmeltingRecipe` under a synthetic id
//! (`MekanismRecipeType.java:340-356`, `WrappedSmelterRecipe.tryUnwrap`), so the Energized Smelter
//! finds vanilla's recipes through its own type and a pack's `mekanism:smelting` override, being
//! earlier in the list, wins ([`vanilla_smelting`]).

use crate::lookup::RecipeLookup;
use crate::lookup::double::{DoubleItem, FluidChemical, ItemChemical};
use crate::lookup::either_side::EitherSideChemical;
use crate::lookup::rotary::RotaryInputCache;
use crate::lookup::single::{SingleChemical, SingleFluid, SingleItem};
use crate::lookup::triple::ItemFluidChemical;
use crate::recipe_type::RecipeType;
use mekanism_recipes::basic::{
    BasicActivatingRecipe, BasicCentrifugingRecipe, BasicChemicalConversionRecipe,
    BasicChemicalCrystallizerRecipe, BasicChemicalDissolutionRecipe, BasicChemicalInfuserRecipe,
    BasicChemicalOxidizerRecipe, BasicCombinerRecipe, BasicCompressingRecipe, BasicCrushingRecipe,
    BasicElectrolysisRecipe, BasicEnrichingRecipe, BasicEvaporatingRecipe, BasicInjectingRecipe,
    BasicItemStackToEnergyRecipe, BasicLiquificationRecipe, BasicMetallurgicInfuserRecipe,
    BasicNucleosynthesizingRecipe, BasicPaintingRecipe, BasicPigmentExtractingRecipe,
    BasicPigmentMixingRecipe, BasicPressurizedReactionRecipe, BasicPurifyingRecipe,
    BasicRotaryRecipe, BasicSawmillRecipe, BasicSmeltingRecipe, BasicWashingRecipe,
};
use mekanism_recipes::context::{RecipeContext, ReloadRecipeHost};
use mekanism_recipes::json::RecipeJsonError;
use mekanism_recipes::mekanism_recipe::{BookInfo, CommonInfo, RecipeMeta};
use mekanism_recipes::pressurized_reaction::PressurizedReactionRecipe;
use mekanism_recipes::{
    MekanismRecipe, SingleInputRecipe, TwoInputMekRecipe, ingredient::ItemStackIngredient,
    ingredient::selection::Selection, types,
};
use mod_api::prelude::RecipesHost;
use mod_api::serde_json::Value;
use mod_api::{Host, Recipe, ReloadContext, TagsUpdateCause};
use std::sync::{
    Arc, RwLock,
    atomic::{AtomicU64, Ordering},
};

/// Vanilla's smelting type, whose recipes [`vanilla_smelting`] folds into `mekanism:smelting`.
pub const VANILLA_SMELTING: &str = "minecraft:smelting";

/// `RegistryUtils.synthetic(id, "mekanism_generated")`: the id a folded vanilla recipe is held
/// under (`Identifier.withPrefix("/mekanism_generated/")` on the vanilla recipe's id).
pub fn synthetic_smelting_id(vanilla_id: &str) -> String {
    match vanilla_id.split_once(':') {
        Some((namespace, path)) => format!("{namespace}:/mekanism_generated/{path}"),
        None => format!("minecraft:/mekanism_generated/{vanilla_id}"),
    }
}

/// `MekanismRecipeType.getRecipesUncached` for the smelting type (`MekanismRecipeType.java:340-356`).
///
/// Every `minecraft:smelting` recipe in file order, as the [`BasicSmeltingRecipe`] it is held as:
/// the engine's resolved ingredient, result, experience and book category and group
/// (`WrappedSmelterRecipe.tryUnwrap`, `WrappedSmelterRecipe.java:33-44`). A recipe whose
/// ingredient is empty is skipped, as Java skips it; one whose ingredient cannot be listed as
/// items (a custom predicate) or that has no result is skipped with a log line. The callers list
/// the type's own files first, so an override is found before the vanilla copy.
pub fn vanilla_smelting(
    context: &dyn RecipeContext,
    source: &dyn RecipeSource,
) -> Vec<(Arc<str>, Arc<BasicSmeltingRecipe>)> {
    let mut recipes = Vec::new();
    for file in source.recipes_of_type(VANILLA_SMELTING).iter() {
        let Some(ingredient) = file.ingredients.first() else {
            continue;
        };
        let items = match context.ingredient_items(ingredient) {
            Ok(items) => items,
            Err(error) => {
                log::warn!(
                    "{}: the ingredient of {} cannot be listed as items ({error:?}), so the Energized Smelter cannot run it",
                    types::NAME_SMELTING,
                    file.id
                );
                continue;
            }
        };
        if items.is_empty() {
            continue;
        }
        let Some(output) = file.results.first().cloned() else {
            log::warn!(
                "{}: {} has no result, so the Energized Smelter cannot run it",
                types::NAME_SMELTING,
                file.id
            );
            continue;
        };
        let selection = match items.len() {
            1 => Selection::One(items[0]),
            _ => Selection::Any(items.into_iter().map(Selection::One).collect()),
        };
        // One of the ingredient's item, as vanilla's smelting recipe consumes one (`from(ingredient)`).
        let Ok(input) = ItemStackIngredient::new(1, selection, Vec::new()) else {
            continue;
        };
        let meta = RecipeMeta {
            // `original.commonInfo`: the file's `show_notification`, true when absent.
            common: CommonInfo {
                show_notification: file
                    .json
                    .get("show_notification")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
            },
            // `new SmeltingBookInfo(SmeltingBookCategory.fromVanilla(original.category()), original.group())`.
            // The vanilla category's serialized name is Mekanism's (`fromVanilla` maps 1:1), and a
            // file that names none has vanilla's `misc`.
            book: BookInfo::new(
                file.json
                    .get("category")
                    .and_then(Value::as_str)
                    .unwrap_or(BookInfo::DEFAULT_CATEGORY),
                file.group.clone(),
            ),
            experience: file.experience.unwrap_or(0.0),
        };
        recipes.push((
            Arc::<str>::from(synthetic_smelting_id(&file.id).as_str()),
            Arc::new(BasicSmeltingRecipe::new(meta, input, output)),
        ));
    }
    recipes
}

/// Where a load's recipe files come from: the publication's context in play, a test's list in a
/// test.
///
/// Production passes the reload context's [`ReloadRecipeHost`]; the mod API's `recipes_of_type`
/// is the only source of a mod-owned type's files. A test passes its own list, so the parser and
/// the indexes are tested without a game. A host-backed load also exists for code that reads the
/// table outside the hook ([`RecipeTable::load`]'s callers in the machines' tests).
pub trait RecipeSource {
    /// `Host::recipes_of_type(kind)`: the type's recipes in file order.
    fn recipes_of_type(&self, kind: &str) -> Arc<[Recipe]>;
}

impl RecipeSource for &dyn Host {
    fn recipes_of_type(&self, kind: &str) -> Arc<[Recipe]> {
        <dyn Host>::recipes_of_type(*self, kind)
    }
}

impl RecipeSource for ReloadRecipeHost<'_> {
    fn recipes_of_type(&self, kind: &str) -> Arc<[Recipe]> {
        RecipesHost::recipes_of_type(self.0, kind)
    }
}

/// One type's recipes and cache, read from `files` in file order.
///
/// `parse` is the type's `Basic*::from_json`; `cache` builds the type's index over the recipes
/// that parsed. A file that fails to parse is skipped with a log line naming it, and a recipe
/// with an unresolved tag is logged and kept (it matches nothing, as in Java).
fn load<R, C>(
    id: &'static str,
    generation: u64,
    files: &[Recipe],
    context: &dyn RecipeContext,
    parse: fn(&dyn RecipeContext, &Value) -> Result<R, RecipeJsonError>,
    cache: impl Fn(&[Arc<R>]) -> C,
) -> RecipeLookup<R, C>
where
    R: MekanismRecipe + 'static,
{
    load_with(id, generation, files, context, parse, cache, Vec::new())
}

/// [`load`], with `extra` (the recipes a type holds besides its files, under their holder ids)
/// after the ones the files parsed to.
fn load_with<R, C>(
    id: &'static str,
    generation: u64,
    files: &[Recipe],
    context: &dyn RecipeContext,
    parse: fn(&dyn RecipeContext, &Value) -> Result<R, RecipeJsonError>,
    cache: impl Fn(&[Arc<R>]) -> C,
    extra: Vec<(Arc<str>, Arc<R>)>,
) -> RecipeLookup<R, C>
where
    R: MekanismRecipe + 'static,
{
    let mut recipes = Vec::with_capacity(files.len() + extra.len());
    for file in files {
        match parse(context, &file.json) {
            Ok(recipe) => {
                let missing = recipe.missing_tags();
                if !missing.is_empty() {
                    // Java: `logMissingTags` after `checkIncompleteRecipes` logs the recipe.
                    log::warn!(
                        "{}: recipe {} names {} tag(s) this load resolved to nothing and can never match: {}",
                        id,
                        file.id,
                        missing.len(),
                        missing.join(", ")
                    );
                }
                recipes.push((Arc::<str>::from(file.id.as_str()), Arc::new(recipe)));
            }
            Err(error) => {
                // One unreadable file is skipped, not fatal: the rest of the type still loads.
                log::warn!("{}: skipping recipe {}: {error}", id, file.id);
            }
        }
    }
    recipes.extend(extra);
    // The cache borrows the recipe list, so it is built from the type before the lookups pair up.
    let recipe_type = RecipeType::new(id, generation, recipes);
    let index = cache(recipe_type.recipes());
    RecipeLookup::new(recipe_type, index)
}

/// Every recipe type's recipes and input cache (`MekanismRecipeType.RECIPE_TYPES`).
///
/// One field per type, in `MekanismRecipeType`'s declaration order. A machine reads its own
/// field; the recipe book and the viewer read `field.recipe_type.recipes()`.
pub struct RecipeTable {
    /// The load this table came from; a machine compares it to invalidate its cached recipe.
    generation: u64,
    /// `crushing` — one item (`SingleItem`).
    pub crushing: RecipeLookup<BasicCrushingRecipe, SingleItem<BasicCrushingRecipe>>,
    /// `enriching` — one item.
    pub enriching: RecipeLookup<BasicEnrichingRecipe, SingleItem<BasicEnrichingRecipe>>,
    /// `smelting` — one item; the mod's own files (empty unless a pack adds one), then every
    /// vanilla `minecraft:smelting` recipe ([`vanilla_smelting`]).
    pub smelting: RecipeLookup<BasicSmeltingRecipe, SingleItem<BasicSmeltingRecipe>>,
    /// `chemical_infusing` — two chemicals in either order.
    pub chemical_infusing:
        RecipeLookup<BasicChemicalInfuserRecipe, EitherSideChemical<BasicChemicalInfuserRecipe>>,
    /// `combining` — two items.
    pub combining: RecipeLookup<BasicCombinerRecipe, DoubleItem<BasicCombinerRecipe>>,
    /// `separating` — one fluid.
    pub separating: RecipeLookup<BasicElectrolysisRecipe, SingleFluid<BasicElectrolysisRecipe>>,
    /// `washing` — one fluid and one chemical.
    pub washing: RecipeLookup<BasicWashingRecipe, FluidChemical<BasicWashingRecipe>>,
    /// `evaporating` — one fluid.
    pub evaporating: RecipeLookup<BasicEvaporatingRecipe, SingleFluid<BasicEvaporatingRecipe>>,
    /// `activating` — one chemical.
    pub activating: RecipeLookup<BasicActivatingRecipe, SingleChemical<BasicActivatingRecipe>>,
    /// `centrifuging` — one chemical.
    pub centrifuging:
        RecipeLookup<BasicCentrifugingRecipe, SingleChemical<BasicCentrifugingRecipe>>,
    /// `crystallizing` — one chemical.
    pub crystallizing: RecipeLookup<
        BasicChemicalCrystallizerRecipe,
        SingleChemical<BasicChemicalCrystallizerRecipe>,
    >,
    /// `dissolution` — one item and one chemical.
    pub dissolution:
        RecipeLookup<BasicChemicalDissolutionRecipe, ItemChemical<BasicChemicalDissolutionRecipe>>,
    /// `compressing` — one item and one chemical.
    pub compressing: RecipeLookup<BasicCompressingRecipe, ItemChemical<BasicCompressingRecipe>>,
    /// `purifying` — one item and one chemical.
    pub purifying: RecipeLookup<BasicPurifyingRecipe, ItemChemical<BasicPurifyingRecipe>>,
    /// `injecting` — one item and one chemical.
    pub injecting: RecipeLookup<BasicInjectingRecipe, ItemChemical<BasicInjectingRecipe>>,
    /// `nucleosynthesizing` — one item and one chemical.
    pub nucleosynthesizing:
        RecipeLookup<BasicNucleosynthesizingRecipe, ItemChemical<BasicNucleosynthesizingRecipe>>,
    /// `energy_conversion` — one item.
    pub energy_conversion:
        RecipeLookup<BasicItemStackToEnergyRecipe, SingleItem<BasicItemStackToEnergyRecipe>>,
    /// `chemical_conversion` — one item.
    pub chemical_conversion:
        RecipeLookup<BasicChemicalConversionRecipe, SingleItem<BasicChemicalConversionRecipe>>,
    /// `oxidizing` — one item.
    pub oxidizing:
        RecipeLookup<BasicChemicalOxidizerRecipe, SingleItem<BasicChemicalOxidizerRecipe>>,
    /// `pigment_extracting` — one item.
    pub pigment_extracting:
        RecipeLookup<BasicPigmentExtractingRecipe, SingleItem<BasicPigmentExtractingRecipe>>,
    /// `pigment_mixing` — two chemicals in either order.
    pub pigment_mixing:
        RecipeLookup<BasicPigmentMixingRecipe, EitherSideChemical<BasicPigmentMixingRecipe>>,
    /// `metallurgic_infusing` — one item and one chemical.
    pub metallurgic_infusing:
        RecipeLookup<BasicMetallurgicInfuserRecipe, ItemChemical<BasicMetallurgicInfuserRecipe>>,
    /// `painting` — one item and one chemical.
    pub painting: RecipeLookup<BasicPaintingRecipe, ItemChemical<BasicPaintingRecipe>>,
    /// `reaction` — one item, one fluid and one chemical.
    pub reaction: RecipeLookup<
        BasicPressurizedReactionRecipe,
        ItemFluidChemical<BasicPressurizedReactionRecipe>,
    >,
    /// `rotary` — fluid→chemical and/or chemical→fluid.
    pub rotary: RecipeLookup<BasicRotaryRecipe, RotaryInputCache<BasicRotaryRecipe>>,
    /// `sawing` — one item, one output plus a chance output.
    pub sawing: RecipeLookup<BasicSawmillRecipe, SingleItem<BasicSawmillRecipe>>,
    /// `liquification` — one item.
    pub liquification: RecipeLookup<BasicLiquificationRecipe, SingleItem<BasicLiquificationRecipe>>,
}

impl RecipeTable {
    /// Reads every type from `source` and parses it against `context`.
    ///
    /// The generation is taken from [`next_generation`], so a machine holding a recipe from an
    /// older table knows the world reloaded.
    pub fn load(context: &dyn RecipeContext, source: &dyn RecipeSource) -> Self {
        let generation = next_generation();
        macro_rules! ty {
            ($name:expr) => {
                source.recipes_of_type($name)
            };
        }
        Self {
            generation,
            crushing: load(
                types::NAME_CRUSHING,
                generation,
                &ty!(types::NAME_CRUSHING),
                context,
                BasicCrushingRecipe::from_json,
                |recipes| {
                    SingleItem::new(
                        recipes,
                        <BasicCrushingRecipe as SingleInputRecipe>::input,
                        <BasicCrushingRecipe as SingleInputRecipe>::test,
                    )
                },
            ),
            enriching: load(
                types::NAME_ENRICHING,
                generation,
                &ty!(types::NAME_ENRICHING),
                context,
                BasicEnrichingRecipe::from_json,
                |recipes| {
                    SingleItem::new(
                        recipes,
                        <BasicEnrichingRecipe as SingleInputRecipe>::input,
                        <BasicEnrichingRecipe as SingleInputRecipe>::test,
                    )
                },
            ),
            smelting: load_with(
                types::NAME_SMELTING,
                generation,
                &ty!(types::NAME_SMELTING),
                context,
                BasicSmeltingRecipe::from_json,
                |recipes| {
                    SingleItem::new(
                        recipes,
                        <BasicSmeltingRecipe as SingleInputRecipe>::input,
                        <BasicSmeltingRecipe as SingleInputRecipe>::test,
                    )
                },
                vanilla_smelting(context, source),
            ),
            chemical_infusing: load(
                types::NAME_CHEMICAL_INFUSING,
                generation,
                &ty!(types::NAME_CHEMICAL_INFUSING),
                context,
                BasicChemicalInfuserRecipe::from_json,
                |recipes| {
                    EitherSideChemical::new(
                        recipes,
                        <BasicChemicalInfuserRecipe as TwoInputMekRecipe>::input_a,
                        <BasicChemicalInfuserRecipe as TwoInputMekRecipe>::input_b,
                        <BasicChemicalInfuserRecipe as TwoInputMekRecipe>::test,
                    )
                },
            ),
            combining: load(
                types::NAME_COMBINING,
                generation,
                &ty!(types::NAME_COMBINING),
                context,
                BasicCombinerRecipe::from_json,
                |recipes| {
                    DoubleItem::new(
                        recipes,
                        <BasicCombinerRecipe as TwoInputMekRecipe>::input_a,
                        <BasicCombinerRecipe as TwoInputMekRecipe>::input_b,
                        <BasicCombinerRecipe as TwoInputMekRecipe>::test,
                    )
                },
            ),
            separating: load(
                types::NAME_SEPARATING,
                generation,
                &ty!(types::NAME_SEPARATING),
                context,
                BasicElectrolysisRecipe::from_json,
                |recipes| {
                    SingleFluid::new(
                        recipes,
                        <BasicElectrolysisRecipe as SingleInputRecipe>::input,
                        <BasicElectrolysisRecipe as SingleInputRecipe>::test,
                    )
                },
            ),
            washing: load(
                types::NAME_WASHING,
                generation,
                &ty!(types::NAME_WASHING),
                context,
                BasicWashingRecipe::from_json,
                |recipes| {
                    FluidChemical::new(
                        recipes,
                        <BasicWashingRecipe as TwoInputMekRecipe>::input_a,
                        <BasicWashingRecipe as TwoInputMekRecipe>::input_b,
                        <BasicWashingRecipe as TwoInputMekRecipe>::test,
                    )
                },
            ),
            evaporating: load(
                types::NAME_EVAPORATING,
                generation,
                &ty!(types::NAME_EVAPORATING),
                context,
                BasicEvaporatingRecipe::from_json,
                |recipes| {
                    SingleFluid::new(
                        recipes,
                        <BasicEvaporatingRecipe as SingleInputRecipe>::input,
                        <BasicEvaporatingRecipe as SingleInputRecipe>::test,
                    )
                },
            ),
            activating: load(
                types::NAME_ACTIVATING,
                generation,
                &ty!(types::NAME_ACTIVATING),
                context,
                BasicActivatingRecipe::from_json,
                |recipes| {
                    SingleChemical::new(
                        recipes,
                        <BasicActivatingRecipe as SingleInputRecipe>::input,
                        <BasicActivatingRecipe as SingleInputRecipe>::test,
                    )
                },
            ),
            centrifuging: load(
                types::NAME_CENTRIFUGING,
                generation,
                &ty!(types::NAME_CENTRIFUGING),
                context,
                BasicCentrifugingRecipe::from_json,
                |recipes| {
                    SingleChemical::new(
                        recipes,
                        <BasicCentrifugingRecipe as SingleInputRecipe>::input,
                        <BasicCentrifugingRecipe as SingleInputRecipe>::test,
                    )
                },
            ),
            crystallizing: load(
                types::NAME_CRYSTALLIZING,
                generation,
                &ty!(types::NAME_CRYSTALLIZING),
                context,
                BasicChemicalCrystallizerRecipe::from_json,
                |recipes| {
                    SingleChemical::new(
                        recipes,
                        <BasicChemicalCrystallizerRecipe as SingleInputRecipe>::input,
                        <BasicChemicalCrystallizerRecipe as SingleInputRecipe>::test,
                    )
                },
            ),
            dissolution: load(
                types::NAME_DISSOLUTION,
                generation,
                &ty!(types::NAME_DISSOLUTION),
                context,
                BasicChemicalDissolutionRecipe::from_json,
                |recipes| {
                    ItemChemical::new(
                        recipes,
                        <BasicChemicalDissolutionRecipe as TwoInputMekRecipe>::input_a,
                        <BasicChemicalDissolutionRecipe as TwoInputMekRecipe>::input_b,
                        <BasicChemicalDissolutionRecipe as TwoInputMekRecipe>::test,
                    )
                },
            ),
            compressing: load(
                types::NAME_COMPRESSING,
                generation,
                &ty!(types::NAME_COMPRESSING),
                context,
                BasicCompressingRecipe::from_json,
                |recipes| {
                    ItemChemical::new(
                        recipes,
                        <BasicCompressingRecipe as TwoInputMekRecipe>::input_a,
                        <BasicCompressingRecipe as TwoInputMekRecipe>::input_b,
                        <BasicCompressingRecipe as TwoInputMekRecipe>::test,
                    )
                },
            ),
            purifying: load(
                types::NAME_PURIFYING,
                generation,
                &ty!(types::NAME_PURIFYING),
                context,
                BasicPurifyingRecipe::from_json,
                |recipes| {
                    ItemChemical::new(
                        recipes,
                        <BasicPurifyingRecipe as TwoInputMekRecipe>::input_a,
                        <BasicPurifyingRecipe as TwoInputMekRecipe>::input_b,
                        <BasicPurifyingRecipe as TwoInputMekRecipe>::test,
                    )
                },
            ),
            injecting: load(
                types::NAME_INJECTING,
                generation,
                &ty!(types::NAME_INJECTING),
                context,
                BasicInjectingRecipe::from_json,
                |recipes| {
                    ItemChemical::new(
                        recipes,
                        <BasicInjectingRecipe as TwoInputMekRecipe>::input_a,
                        <BasicInjectingRecipe as TwoInputMekRecipe>::input_b,
                        <BasicInjectingRecipe as TwoInputMekRecipe>::test,
                    )
                },
            ),
            nucleosynthesizing: load(
                types::NAME_NUCLEOSYNTHESIZING,
                generation,
                &ty!(types::NAME_NUCLEOSYNTHESIZING),
                context,
                BasicNucleosynthesizingRecipe::from_json,
                |recipes| {
                    ItemChemical::new(
                        recipes,
                        <BasicNucleosynthesizingRecipe as TwoInputMekRecipe>::input_a,
                        <BasicNucleosynthesizingRecipe as TwoInputMekRecipe>::input_b,
                        <BasicNucleosynthesizingRecipe as TwoInputMekRecipe>::test,
                    )
                },
            ),
            energy_conversion: load(
                types::NAME_ENERGY_CONVERSION,
                generation,
                &ty!(types::NAME_ENERGY_CONVERSION),
                context,
                BasicItemStackToEnergyRecipe::from_json,
                |recipes| {
                    SingleItem::new(
                        recipes,
                        <BasicItemStackToEnergyRecipe as SingleInputRecipe>::input,
                        <BasicItemStackToEnergyRecipe as SingleInputRecipe>::test,
                    )
                },
            ),
            chemical_conversion: load(
                types::NAME_CHEMICAL_CONVERSION,
                generation,
                &ty!(types::NAME_CHEMICAL_CONVERSION),
                context,
                BasicChemicalConversionRecipe::from_json,
                |recipes| {
                    SingleItem::new(
                        recipes,
                        <BasicChemicalConversionRecipe as SingleInputRecipe>::input,
                        <BasicChemicalConversionRecipe as SingleInputRecipe>::test,
                    )
                },
            ),
            oxidizing: load(
                types::NAME_OXIDIZING,
                generation,
                &ty!(types::NAME_OXIDIZING),
                context,
                BasicChemicalOxidizerRecipe::from_json,
                |recipes| {
                    SingleItem::new(
                        recipes,
                        <BasicChemicalOxidizerRecipe as SingleInputRecipe>::input,
                        <BasicChemicalOxidizerRecipe as SingleInputRecipe>::test,
                    )
                },
            ),
            pigment_extracting: load(
                types::NAME_PIGMENT_EXTRACTING,
                generation,
                &ty!(types::NAME_PIGMENT_EXTRACTING),
                context,
                BasicPigmentExtractingRecipe::from_json,
                |recipes| {
                    SingleItem::new(
                        recipes,
                        <BasicPigmentExtractingRecipe as SingleInputRecipe>::input,
                        <BasicPigmentExtractingRecipe as SingleInputRecipe>::test,
                    )
                },
            ),
            pigment_mixing: load(
                types::NAME_PIGMENT_MIXING,
                generation,
                &ty!(types::NAME_PIGMENT_MIXING),
                context,
                BasicPigmentMixingRecipe::from_json,
                |recipes| {
                    EitherSideChemical::new(
                        recipes,
                        <BasicPigmentMixingRecipe as TwoInputMekRecipe>::input_a,
                        <BasicPigmentMixingRecipe as TwoInputMekRecipe>::input_b,
                        <BasicPigmentMixingRecipe as TwoInputMekRecipe>::test,
                    )
                },
            ),
            metallurgic_infusing: load(
                types::NAME_METALLURGIC_INFUSING,
                generation,
                &ty!(types::NAME_METALLURGIC_INFUSING),
                context,
                BasicMetallurgicInfuserRecipe::from_json,
                |recipes| {
                    ItemChemical::new(
                        recipes,
                        <BasicMetallurgicInfuserRecipe as TwoInputMekRecipe>::input_a,
                        <BasicMetallurgicInfuserRecipe as TwoInputMekRecipe>::input_b,
                        <BasicMetallurgicInfuserRecipe as TwoInputMekRecipe>::test,
                    )
                },
            ),
            painting: load(
                types::NAME_PAINTING,
                generation,
                &ty!(types::NAME_PAINTING),
                context,
                BasicPaintingRecipe::from_json,
                |recipes| {
                    ItemChemical::new(
                        recipes,
                        <BasicPaintingRecipe as TwoInputMekRecipe>::input_a,
                        <BasicPaintingRecipe as TwoInputMekRecipe>::input_b,
                        <BasicPaintingRecipe as TwoInputMekRecipe>::test,
                    )
                },
            ),
            reaction: load(
                types::NAME_REACTION,
                generation,
                &ty!(types::NAME_REACTION),
                context,
                BasicPressurizedReactionRecipe::from_json,
                |recipes| {
                    ItemFluidChemical::new(
                        recipes,
                        <BasicPressurizedReactionRecipe as PressurizedReactionRecipe>::solid_input,
                        <BasicPressurizedReactionRecipe as PressurizedReactionRecipe>::fluid_input,
                        <BasicPressurizedReactionRecipe as PressurizedReactionRecipe>::chemical_input,
                        <BasicPressurizedReactionRecipe as PressurizedReactionRecipe>::test,
                    )
                },
            ),
            rotary: load(
                types::NAME_ROTARY,
                generation,
                &ty!(types::NAME_ROTARY),
                context,
                BasicRotaryRecipe::from_json,
                RotaryInputCache::new,
            ),
            sawing: load(
                types::NAME_SAWING,
                generation,
                &ty!(types::NAME_SAWING),
                context,
                BasicSawmillRecipe::from_json,
                |recipes| {
                    SingleItem::new(
                        recipes,
                        <BasicSawmillRecipe as SingleInputRecipe>::input,
                        <BasicSawmillRecipe as SingleInputRecipe>::test,
                    )
                },
            ),
            liquification: load(
                types::NAME_LIQUIFICATION,
                generation,
                &ty!(types::NAME_LIQUIFICATION),
                context,
                BasicLiquificationRecipe::from_json,
                |recipes| {
                    SingleItem::new(
                        recipes,
                        <BasicLiquificationRecipe as SingleInputRecipe>::input,
                        <BasicLiquificationRecipe as SingleInputRecipe>::test,
                    )
                },
            ),
        }
    }

    /// The load this table was built from.
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

/// The next load's number: strictly increasing across the process, so a machine that cached a
/// recipe from load N never mistakes it for load N+1's (`clearCache`'s effect).
static GENERATION: AtomicU64 = AtomicU64::new(1);

fn next_generation() -> u64 {
    GENERATION.fetch_add(1, Ordering::Relaxed)
}

/// The installed table, swapped whole on every load (`MekanismRecipeType.cachedRecipes` +
/// `clearCache`).
///
/// A machine takes one `Arc` clone per tick, so a reload never waits for a tick to finish and a
/// tick never sees half a table.
static TABLE: RwLock<Option<Arc<RecipeTable>>> = RwLock::new(None);

/// The table in force, or `None` before the first load and after [`clear`].
pub fn table() -> Option<Arc<RecipeTable>> {
    TABLE
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// Builds every type's table from the reload context and its chemical tags and swaps it in.
///
/// This is the mod's `tags_updated` body: see [`on_tags_updated`] for the hook-shaped wrapper.
pub fn reload(context: &dyn ReloadContext) -> Arc<RecipeTable> {
    let tags = crate::tags::chemical_tags(context);
    let source = ReloadRecipeHost(context);
    let context = mekanism_recipes::HostContext::with_chemical_tags(&source, &tags);
    let table = Arc::new(RecipeTable::load(&context, &source));
    *TABLE
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Arc::clone(&table));
    table
}

/// The mod's `tags_updated` hook body: rebuild the table when the server's data is final.
///
/// `cause.should_update_static_data()` is false for a single player's client cause, because the
/// server thread next to it is the one that builds the table (`TagsUpdateCause`, the modding
/// book's reload-stable-recipe note); every other cause (a server's data load, a client's own
/// received tags in multiplayer) rebuilds it here.
pub fn on_tags_updated(
    context: &dyn ReloadContext,
    cause: TagsUpdateCause,
) -> Option<Arc<RecipeTable>> {
    // The crafting kinds read their prototypes and tag names from the same publication.
    mekanism_recipes::crafting::bind(context, cause);
    if !cause.should_update_static_data() {
        return None;
    }
    Some(reload(context))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestContext;
    use mod_api::prelude::{BlockStatesHost, KeysHost, RecipesHost, TagsHost};
    use mod_api::serde_json::json;
    use mod_api::{
        FluidKey, Identifier, Ingredient, IngredientKeysError, ItemKey, ItemStack, TagKey,
        TagMembers, Tags,
    };

    /// A load's recipe files, per type, as the host would list them.
    struct Files(Vec<(&'static str, &'static str, Value)>);

    impl RecipeSource for &Files {
        fn recipes_of_type(&self, kind: &str) -> Arc<[Recipe]> {
            let files: Vec<Recipe> = self
                .0
                .iter()
                .filter(|(file_kind, _, _)| *file_kind == kind)
                .map(|(file_kind, id, json)| Recipe::new(*id, *file_kind, Arc::new(json.clone())))
                .collect();
            files.into()
        }
    }

    fn files() -> Files {
        Files(vec![
            (
                types::NAME_ENRICHING,
                "mekanism:enriching/clay_ball",
                // `datagen/generated/mekanism/data/mekanism/recipe/enriching/clay_ball.json`.
                json!({
                    "type": "mekanism:enriching",
                    "experience": 0.1,
                    "input": {"count": 1, "ingredient": "minecraft:clay"},
                    "output": {"count": 4, "id": "minecraft:clay_ball"}
                }),
            ),
            (
                types::NAME_ENRICHING,
                "mekanism:enriching/broken",
                // A data pack's typo: the input has no ingredient. The type still loads.
                json!({"type": "mekanism:enriching", "input": {}, "output": {"id": "minecraft:stone"}}),
            ),
            (
                types::NAME_CRUSHING,
                "mekanism:crushing/missing_tag",
                // The tag is not bound, so the recipe can never match; it is kept and logged.
                json!({
                    "type": "mekanism:crushing",
                    "input": {"count": 1, "ingredient": "#test:absent"},
                    "output": {"id": "minecraft:stone"}
                }),
            ),
        ])
    }

    #[test]
    fn a_load_parses_each_type_and_skips_only_the_file_that_will_not_parse() {
        let table = RecipeTable::load(&TestContext::new(), &&files());
        assert_eq!(
            table.enriching.recipe_type.len(),
            1,
            "the broken file is skipped"
        );
        assert_eq!(
            table.crushing.recipe_type.len(),
            1,
            "a missing tag is not a refusal"
        );
        assert!(table.sawing.recipe_type.is_empty());
        // The recipes are in the type's own list, in file order, and the cache answers for them.
        let clay = crate::test_support::item("minecraft:clay", 1);
        let found = table
            .enriching
            .cache
            .find_first_recipe(&Some(clay))
            .expect("clay is enriched");
        assert_eq!(
            found.output_raw().item(),
            crate::test_support::item_key("minecraft:clay_ball")
        );
        assert_eq!(table.enriching.recipe_type.id(), types::NAME_ENRICHING);
    }

    #[test]
    fn every_load_gets_its_own_generation() {
        let first = RecipeTable::load(&TestContext::new(), &&files());
        let second = RecipeTable::load(&TestContext::new(), &&files());
        assert!(
            second.generation() > first.generation(),
            "{} then {}",
            first.generation(),
            second.generation()
        );
        assert_eq!(first.enriching.recipe_type.generation(), first.generation());
        assert_eq!(
            second.enriching.recipe_type.generation(),
            second.generation()
        );
    }

    #[test]
    fn a_missing_tag_ingredient_matches_nothing() {
        // Java's `hasNoMatchingInstances`: the tag resolved to nothing, so no stack matches. The
        // port keeps the recipe (file order and the viewer still see it) and it answers nothing.
        let table = RecipeTable::load(&TestContext::new(), &&files());
        let stone = crate::test_support::item("minecraft:stone", 1);
        assert!(!table.crushing.cache.contains_input(&Some(stone.clone())));
        assert!(
            table
                .crushing
                .cache
                .find_first_recipe(&Some(stone))
                .is_none()
        );
        // The recipe is still in the type's list (a reload of the same data keeps it there).
        assert_eq!(table.crushing.recipe_type.len(), 1);
    }

    fn smelting(id: &str, input: &str, output: &str, category: &str) -> Recipe {
        let mut file = Recipe::new(
            id,
            VANILLA_SMELTING,
            Arc::new(mod_api::serde_json::json!({"category": category})),
        );
        file.ingredients
            .push(mod_api::Ingredient::of(vec![input.to_owned()]));
        file.results.push(crate::test_support::item(output, 1));
        file.experience = Some(0.1);
        file
    }

    /// A `tags_updated` context: the recipe files of the load and the chemical tags, as the game
    /// lends the hook once the data is final.
    ///
    /// Only the seams a recipe load reads are scripted here; every other host read keeps the
    /// generated no-answer default.
    struct Load {
        files: Vec<Recipe>,
        chemical_tags: Vec<Identifier>,
    }

    impl Host for Load {}
    mod_api::impl_host_areas!(Load, except(tags, recipes, keys, block_states));

    impl TagsHost for Load {
        fn tags(&self) -> &dyn Tags {
            self
        }
    }

    impl Tags for Load {
        /// A real tag key from the fake host's table: a `#tag` ingredient in a future test of
        /// this context reads its key instead of the trait's `unimplemented!` default.
        fn key(&self, id: &Identifier) -> Option<TagKey> {
            crate::test_support::tag_key(id)
        }

        fn registry_tag_names(&self, registry: &Identifier) -> Option<Vec<Identifier>> {
            (registry.as_str() == crate::tags::CHEMICAL_REGISTRY)
                .then(|| self.chemical_tags.clone())
        }

        fn registry_tag(&self, registry: &Identifier, tag: &Identifier) -> TagMembers<Identifier> {
            if registry.as_str() == crate::tags::CHEMICAL_REGISTRY
                && self.chemical_tags.contains(tag)
            {
                TagMembers::Members(Vec::new())
            } else {
                TagMembers::Missing
            }
        }

        fn item_tag_names(&self) -> Option<Vec<Identifier>> {
            Some(Vec::new())
        }
    }

    impl KeysHost for Load {
        fn item_keys(&self) -> Vec<ItemKey> {
            crate::test_support::TEST_ITEMS
                .iter()
                .map(|item| crate::test_support::item_key(item))
                .collect()
        }
    }

    impl BlockStatesHost for Load {
        fn fluid_key(&self, _id: &str) -> Option<FluidKey> {
            None
        }
    }

    impl RecipesHost for Load {
        fn recipes_of_type(&self, kind: &str) -> Arc<[Recipe]> {
            self.files
                .iter()
                .filter(|file| file.kind == kind)
                .cloned()
                .collect()
        }

        fn recipe_result(&self, json: &str) -> Result<Option<ItemStack>, mod_api::RecipeJsonError> {
            let value: Value = mod_api::serde_json::from_str(json)
                .map_err(|_| mod_api::RecipeJsonError::InvalidJson)?;
            let Some(id) = value.get("id").and_then(Value::as_str) else {
                return Ok(None);
            };
            let count = value.get("count").and_then(Value::as_u64).unwrap_or(1);
            let count = u32::try_from(count)
                .ok()
                .filter(|count| (1..=99).contains(count));
            if !crate::test_support::TEST_ITEMS.contains(&id) {
                return Ok(None);
            }
            Ok(count.and_then(|count| ItemStack::new(crate::test_support::item_key(id), count)))
        }
    }

    impl ReloadContext for Load {
        fn item_key(&self, id: &Identifier) -> Option<ItemKey> {
            crate::test_support::TEST_ITEMS
                .iter()
                .any(|item| *item == id.as_str())
                .then(|| crate::test_support::item_key(id.as_str()))
        }

        fn recipe_ingredient_item_keys(
            &self,
            ingredient: &Ingredient,
        ) -> Result<Arc<[ItemKey]>, IngredientKeysError> {
            Ok(ingredient
                .order
                .iter()
                .filter(|item| crate::test_support::TEST_ITEMS.contains(&item.as_str()))
                .map(|item| crate::test_support::item_key(item))
                .collect())
        }
    }

    /// The published table and the crafting kinds' facts are process-wide: one publication
    /// test at a time.
    static PUBLICATION: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn the_first_load_publishes_the_table_with_vanillas_smelting_recipes_folded_in() {
        let _serial = PUBLICATION
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        clear_table_for_test();
        // `data/minecraft/recipe/stone.json`: cobblestone smelts to stone, `blocks`, 0.1 experience.
        let load = Load {
            files: vec![smelting(
                "minecraft:stone",
                "minecraft:cobblestone",
                "minecraft:stone",
                "blocks",
            )],
            chemical_tags: vec![Identifier::parse("mekanism:water_vapor").unwrap()],
        };
        let context: &dyn ReloadContext = &load;
        assert!(
            table().is_none(),
            "nothing is published before the first load"
        );
        let published = on_tags_updated(context, TagsUpdateCause::ServerDataLoad { reload: false })
            .expect("a server's data load publishes the table");
        assert!(Arc::ptr_eq(
            &published,
            &table().expect("the published table is in force")
        ));

        // `WrappedSmelterRecipe.tryUnwrap`: the vanilla recipe is in `mekanism:smelting` too.
        assert_eq!(published.smelting.recipe_type.len(), 1);
        let folded = &published.smelting.recipe_type.recipes()[0];
        let cobblestone = crate::test_support::item("minecraft:cobblestone", 1);
        assert!(SingleInputRecipe::test(
            folded.as_ref(),
            &Some(cobblestone.clone())
        ));
        assert_eq!(
            folded.output_raw(),
            &crate::test_support::item("minecraft:stone", 1)
        );
        assert_eq!(folded.experience(), 0.1);
        assert_eq!(folded.category(), "blocks");
        // `RegistryUtils.syntheticKey(holder.id(), "mekanism_generated")`.
        assert_eq!(
            published.smelting.recipe_type.holder_id(folded).as_deref(),
            Some("minecraft:/mekanism_generated/stone")
        );
        assert!(published.enriching.recipe_type.is_empty());
    }

    #[test]
    fn a_reload_without_a_recipe_stops_matching_it_and_keeps_a_packs_override_first() {
        let _serial = PUBLICATION
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        clear_table_for_test();
        // A pack's own `mekanism:smelting` file for the same input, `enriching/clay_ball.json`'s shape.
        let override_file = Recipe::new(
            "pack:iron_ore",
            types::NAME_SMELTING,
            Arc::new(json!({
                "type": "mekanism:smelting",
                "experience": 0.5,
                "input": {"count": 1, "ingredient": "minecraft:cobblestone"},
                "output": {"count": 1, "id": "minecraft:coal"}
            })),
        );
        let first = Load {
            files: vec![
                override_file.clone(),
                smelting(
                    "minecraft:stone",
                    "minecraft:cobblestone",
                    "minecraft:stone",
                    "blocks",
                ),
            ],
            chemical_tags: vec![],
        };
        let first: &dyn ReloadContext = &first;
        let published = on_tags_updated(first, TagsUpdateCause::ServerDataLoad { reload: false })
            .expect("a server's data load publishes the table");
        assert_eq!(
            published.smelting.recipe_type.len(),
            2,
            "the file, then the copy"
        );
        let cobblestone = Some(crate::test_support::item("minecraft:cobblestone", 1));
        // `getRecipes` lists the type's own files first, so `findFirstRecipe` returns the pack's.
        assert_eq!(
            published
                .smelting
                .cache
                .find_first_recipe(&cobblestone)
                .expect("cobblestone smelts")
                .output_raw()
                .item(),
            crate::test_support::item_key("minecraft:coal")
        );
        let coal = Some(crate::test_support::item("minecraft:coal", 1));
        assert!(
            published.smelting.cache.find_first_recipe(&coal).is_none(),
            "no vanilla recipe smelts coal"
        );

        // `/reload` after the pack dropped its file: a new generation, without the recipe.
        let second = Load {
            files: vec![],
            chemical_tags: vec![],
        };
        let second: &dyn ReloadContext = &second;
        let reloaded = on_tags_updated(second, TagsUpdateCause::ServerDataLoad { reload: true })
            .expect("a reload publishes the table");
        assert!(reloaded.generation() > published.generation());
        assert!(Arc::ptr_eq(
            &reloaded,
            &table().expect("the new table is in force")
        ));
        assert!(reloaded.smelting.recipe_type.is_empty());
        assert!(
            reloaded
                .smelting
                .cache
                .find_first_recipe(&cobblestone)
                .is_none()
        );

        // A single player window's own client cause leaves the server's table alone.
        assert!(
            on_tags_updated(
                second,
                TagsUpdateCause::ClientPacketReceived {
                    integrated_server: true
                }
            )
            .is_none()
        );
        assert!(Arc::ptr_eq(&reloaded, &table().unwrap()));
    }

    /// Start a publication test from no table. The mod never clears it: Java's
    /// `MekanismRecipeType.clearCache` runs on a reload (`ReloadListener.java:12`, not at
    /// shutdown), and the port's `tags_updated` publication replaces the table instead.
    fn clear_table_for_test() {
        *TABLE
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
    }
}
