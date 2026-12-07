# Mekanism Recipe Package B5 — Porting Ledger

Upstream: `mekanism-src/src/api/java/mekanism/api/recipes/` (Mekanism 10.8.0,
branch `26.3`, commit `ae01d09a`). Sunrise reference: `sunrise`
(`crates/sunrise-mod-vocab`, `crates/sunrise-mod-api`).

Package B5 of [../mekanism-map.md](../mekanism-map.md) §4: `MekanismRecipe` and the root recipe
types, `vanilla_input`, `inputs`, `outputs`. Java: 45 files, 3,456 lines. Rust:
`crates/mekanism-recipes`, 37 files, 4,430 lines (tests included).

Packages B5b (`basic/`, `ingredients/`), B6 (`cache/`'s cached recipes, `display/`, `book/`) and B7
(`common/recipe`) add modules to this same crate; [§4](#4-what-b5b-b6-and-b7-receive) is the
hand-over.

## 1. Root recipe types (`api/recipes/*.java`, 2,320 lines)

| Java file | Lines | Decision & target | Note |
|---|---:|---|---|
| `MekanismRecipe.java` | 78 | **Ported** → `mekanism_recipe::{MekanismRecipe, RecipeMeta, CommonInfo, BookInfo}` (`src/mekanism_recipe.rs`) | Holds common info, book info and experience. Vanilla `Recipe`'s matching/assembly plumbing and `placementInfo` are not part of the contract (see §3). |
| `SingleInputRecipe.java` (+ nested `ChemicalInputRecipe`, `FluidInputRecipe`, `ItemInputRecipe`) | 176 | **Ported** → `single_input::{SingleInputRecipe, ItemInputRecipe, FluidInputRecipe, ChemicalInputRecipe}` (`src/single_input.rs`) | `Stack`/`Ingredient` are associated types; the three nested classes become marker sub-traits pinning the stack kind. `output(input, random)` is `getOutput`. |
| `TwoInputMekRecipe.java` (+ `SimpleTwoInputRecipe`) | 85 | **Ported** → `two_input::{TwoInputMekRecipe, SimpleTwoInputRecipe}` (`src/two_input.rs`) | A stack/ingredient per side; `SimpleTwoInputRecipe` is a marker (Rust keeps the two sides apart). |
| `OrderlessTwoInputRecipe.java` | 55 | **Ported** → `orderless_two_input::OrderlessTwoInputRecipe` (`src/orderless_two_input.rs`) | Left/right accessors over the two-input trait; the order-insensitive lookup is B7's `EitherSideInputRecipeCache`. |
| `ItemStackToItemStackRecipe.java` | 64 | **Ported** → `item_stack_to_item_stack::ItemStackToItemStackRecipe` | `crushing`, `enriching`, `smelting`; the type id is per instance. `Factory` dropped (§3). |
| `ItemStackToChemicalRecipe.java` | 45 | **Ported** → `item_stack_to_chemical::ItemStackToChemicalRecipe` | `oxidizing`, `chemical_conversion`, `pigment_extracting`. |
| `ItemStackChemicalToObjectRecipe.java` | 81 | **Ported** → `item_chemical_to_object::ItemStackChemicalToObjectRecipe` | `per_tick_usage`, item/chemical accessors. |
| `ItemStackChemicalToItemStackRecipe.java` | 62 | **Ported** → `item_chemical_to_item_stack::ItemStackChemicalToItemStackRecipe` | `compressing`, `injecting`, `purifying`, `metallurgic_infusing`, `painting`. |
| `ChemicalToChemicalRecipe.java` | 43 | **Ported** → `chemical_to_chemical::ChemicalToChemicalRecipe` | `activating`, `centrifuging`. |
| `ChemicalChemicalToChemicalRecipe.java` | 68 | **Ported** → `chemical_chemical_to_chemical::ChemicalChemicalToChemicalRecipe` | `chemical_infusing`, `pigment_mixing`. |
| `FluidChemicalToChemicalRecipe.java` | 75 | **Ported** → `fluid_chemical_to_chemical::FluidChemicalToChemicalRecipe` | `washing`. |
| `FluidToFluidRecipe.java` | 39 | **Ported** → `fluid_to_fluid::FluidToFluidRecipe` | `evaporating`. |
| `CombinerRecipe.java` | 123 | **Ported** → `combiner::CombinerRecipe` | `main_input`/`extra_input`. `assemble` collapses into `output` (§3). |
| `ChemicalCrystallizerRecipe.java` | 85 | **Ported** → `chemical_crystallizer::ChemicalCrystallizerRecipe` | `getTypeDisplay` is presentation (B6). |
| `ChemicalDissolutionRecipe.java` | 66 | **Ported** → `chemical_dissolution::ChemicalDissolutionRecipe` | `dissolution`. |
| `ElectrolysisRecipe.java` (+ record `ElectrolysisRecipeOutput`) | 126 | **Ported** → `electrolysis::{ElectrolysisRecipe, ElectrolysisRecipeOutput}` | Output record with its JSON reader. `isHydrogenElectrolysis` drops the unused `ContextMap`. |
| `NucleosynthesizingRecipe.java` | 81 | **Ported** → `nucleosynthesizing::NucleosynthesizingRecipe` | `duration()`. |
| `ItemStackToEnergyRecipe.java` | 65 | **Ported** → `item_stack_to_energy::ItemStackToEnergyRecipe` | Output is `i32`. |
| `PressurizedReactionRecipe.java` (+ record `PressurizedReactionRecipeOutput`) | 246 | **Ported** → `pressurized_reaction::{PressurizedReactionRecipe, PressurizedReactionRecipeOutput}` | Tri-input trait with its own `test`/`output`; the record's JSON reader enforces "at least one output". |
| `RotaryRecipe.java` | 241 | **Ported** → `rotary::RotaryRecipe` | Both directions in one recipe; a missing direction is `None` rather than an exception. |
| `SawmillRecipe.java` (+ `ChanceOutput`) | 132 | **Ported** → `sawmill::{SawmillRecipe, ChanceOutput}` | `ChanceOutput` is Java's interface with its only implementation (`BasicSawmillRecipe.BasicChanceOutput`) folded in. |
| `ItemStackToFluidOptionalItemRecipe.java` (+ record `FluidOptionalItemOutput`) | 77 | **Ported** → `item_stack_to_fluid_optional_item::{ItemStackToFluidOptionalItemRecipe, FluidOptionalItemOutput}` | Output record with its JSON reader. |
| `MekanismRecipeTypes.java` | 103 | **Ported** → `types` (`src/types.rs`) | 27 `NAME_*` ids, the paired type/serializer table, `register_recipe_types`. |
| `MekanismRecipeSerializers.java` (+ `Names`) | 101 | **Ported** → `serializers::names` (`src/serializers.rs`) | All 27 serializer ids (the same paths as the types). |
| `package-info.java` | 3 | **Dropped** | `@NullMarked` annotation; Rust has `Option`. |

## 2. `vanilla_input/`, `inputs/`, `outputs/`

| Java file | Decision & target | Note |
|---|---|---|
| `vanilla_input/SingleChemicalRecipeInput.java` | **Ported** → `vanilla_input::SingleChemicalRecipeInput` | |
| `vanilla_input/BiChemicalRecipeInput.java` | **Ported** → `vanilla_input::BiChemicalRecipeInput` | `is_empty` is `left || right`, not "all empty". |
| `vanilla_input/BiItemRecipeInput.java` | **Ported** → `vanilla_input::BiItemRecipeInput` | `is_empty` is vanilla's default "all slots empty". |
| `vanilla_input/ReactionRecipeInput.java` | **Ported** → `vanilla_input::ReactionRecipeInput` | `is_empty` is "any of the three missing". |
| `vanilla_input/RotaryRecipeInput.java` | **Ported** → `vanilla_input::RotaryRecipeInput` | An enum of the two directions. |
| `vanilla_input/SingleFluidChemicalRecipeInput.java` | **Ported** → `vanilla_input::SingleFluidChemicalRecipeInput` | |
| `vanilla_input/SingleFluidRecipeInput.java` | **Ported** → `vanilla_input::SingleFluidRecipeInput` | |
| `vanilla_input/SingleItemChemicalRecipeInput.java` | **Ported** → `vanilla_input::SingleItemChemicalRecipeInput` | |
| `vanilla_input/{ChemicalRecipeInput,FluidRecipeInput,ItemChemicalRecipeInput,FluidChemicalRecipeInput}.java` | **Dropped** → each record's own `is_empty` | Java interfaces giving index-based `getItem`/`getFluid`/`getChemical` over vanilla's `RecipeInput`; the port matches recipes in mod memory, so the records expose fields instead. Their default `isEmpty` is folded into the record it belonged to. |
| `inputs/IInputHandler.java` | **Ported** → `inputs::{IInputHandler, Usage}` (`src/inputs/mod.rs`) | Java's three `calculateOperationsCanSupport` overloads become one method taking `Usage`. |
| `inputs/InputResourceHandler.java` | **Ported** → `inputs::InputResourceHandler` + one blanket `IInputHandler` impl (`src/inputs/resource_handler.rs`) | `tracker.openSimulation` is `OperationTracker::open_simulation`: a nested transaction that always aborts. |
| `inputs/InputHelper.java` | **Ported** → `inputs::{item_input, fluid_input, chemical_input}` + the three handler structs (same file as the trait) | Java's overloaded `getInputHandler` becomes three named functions. |
| `outputs/IOutputHandler.java` | **Ported** → `outputs::IOutputHandler` (`src/outputs/mod.rs`) | `handle_output` also takes the port's chance stream (the sawmill's per-operation draws). |
| `outputs/OutputHelper.java` | **Ported** → `outputs::{chemical_output, fluid_output, item_output, chance_output, reaction_output, fluid_optional_item_output, electrolysis_output}` + their handler structs (`src/outputs/helper.rs`) | Java's anonymous classes become structs over the containers; the shared insert/simulate helpers are private. |
| `outputs/package-info.java`, `inputs/package-info.java`, `vanilla_input/package-info.java` | **Dropped** | `@NullMarked`. |

## 3. Shape decisions, and why

- **Traits, not a class hierarchy.** Java's abstract classes become traits with associated types;
  each family trait pins the stack kinds and the output type. Concrete structs are B5b's
  (`basic/`), exactly as in Mekanism.
- **`getOutput` takes the port's chance stream.** `SawmillRecipe.getOutput` draws from a static
  `RandomSource.create()`; to keep one call shape for the one-input cache B6 will write, every
  family's `output` takes `&mut dyn RandomSource` and only the sawmill uses it. The stream is an
  independent `LegacyRandomSource` (`docs/recipes.md` §3.6), never `host.level_random`.
- **Empty stacks.** `ItemStack`/`FluidStack` have no empty value in the mod API, so the recipe
  layer's item and fluid stacks are `Option<…>`; a chemical stack is `ChemicalStack` (which has
  `EMPTY`). `stack::ResourceStack` is that row of Mekanism's `TypedInstance` table, written over
  the API's own `ItemResource`/`FluidResource`/`ChemicalResource` and counting amounts in `long`
  like the containers do; a recipe's `int` amount is narrowed once, where the handler meets the
  ingredient (`Ints.saturatedCast`). `SizedChemicalInstance::amount` stays the API's own chemical
  accessor; the port's trait names its amount method `amount_i64` so the two never collide.
- **Dropped: `Factory` functional interfaces.** They exist so a DFU codec can call a constructor.
  Rust's concrete recipes are built by their own constructors; nothing needs a function pointer.
- **Dropped: `assemble`/`matches`/`placementInfo`/`getSerializer`/`recipeBookCategory`.**
  Vanilla's `Recipe` plumbing, used only to let the vanilla recipe manager read and place a
  recipe. The port registers its types through the mod API's raw serializer, reads their JSON and
  matches in mod memory (`Host::recipes_of_type` reports `RecipeLookupError::NotMatchable` for a
  mod's type — `docs/recipes.md` §2.3). `group`, `showNotification` and `experience` stay, as
  `MekanismRecipe`'s own metadata.
- **Dropped: `display()`, `getOutputDefinition()`, `getOutputDisplay()`,
  `getInput().display()`.** Presentation, B6's (`api/recipes/display`).
- **`logMissingTags` → `MekanismRecipe::missing_tags`.** Java logs; the port returns the tag
  names so the loader logs them with the file it read.
- **`RecipeError` identity → a name.** Java compares markers by identity; a Rust value compares
  by its name, so a machine declares its own the way it names a lang key
  (`RecipeError::create("mymod:no_water")`).
- **`RecipeMeta` JSON.** Reads `show_notification` (default `true`), `category` (default `misc`),
  `group` (default `""`) and `experience` (default `0`, non-negative) — vanilla's
  `Recipe.CommonInfo.MAP_CODEC` and `Recipe.BookInfo.mapCodec`, whose field names and defaults
  were read from the 26.3 jar (`Recipe$CommonInfo`, `Recipe$BookInfo`). `write_into` omits
  defaults, as the codecs do.

## 4. What B5b, B6 and B7 receive

**B5b — `basic/` and `ingredients/`.**
- Implement `ingredient::InputIngredient` for `ItemStackIngredient` (count + `Ingredient`),
  `FluidStackIngredient` and `ChemicalStackIngredient`, over `stack::ResourceStack`. `display()`
  is B6's; `missing_tags()` is how a missing tag reaches the loader.
- Every `Basic*` struct implements the family trait for its recipe type and `MekanismRecipe`
  (`meta()`, `type_id()` from `types::NAME_*`). The JSON field names are documented on each
  family trait; read them with `json::*`.
- Item/fluid ingredient parsing after the data load is Sunrise #7567 (see
  [../gaps/port-b5.md](../gaps/port-b5.md)); until it lands, the port parses fluid ingredients
  itself.
- `ItemStackChemicalToObjectRecipe::item_input`/`chemical_input` duplicate
  `TwoInputMekRecipe::input_a`/`input_b`; a `Basic*` impl returns the field from both, one line
  each.
- Item outputs are `ItemStack`, not a template type: a template is an `ItemStack` with its count.
- `ChanceOutput::new(rand, chance, main, secondary)` is what `BasicSawmillRecipe::output` returns;
  draw `rand` only when `secondary_chance() > 0.0`, matching Java's
  `secondaryChance > 0 ? RANDOM.nextDouble() : 0`.

**B6 — `cache/`, `display/`, `book/`.**
- `cache` already holds `OperationTracker` and `RecipeError`; add `CachedRecipe`,
  `ICachedRecipeHolder`, `OneInputCachedRecipe`, `TwoInputCachedRecipe`,
  `OrderlessTwoInputCachedRecipe`, `PressurizedReactionCachedRecipe`, `RotaryCachedRecipe`,
  `ItemStackConstantChemicalToObjectCachedRecipe` to the same module.
- `OperationTracker::{new, current_max, max_for_energy, set_max_for_energy, has_errors_to_copy,
  errors, open_simulation}` are what `CachedRecipe.calculateOperationsThisTick` reads and writes.
- Book categories (`api/recipes/book`) supply the typed category each `RecipeMeta`'s
  `category: String` names; `RecipeMeta::DEFAULT_CATEGORY`/`BookInfo::DEFAULT_CATEGORY` is
  `misc`, the default every `BookInfo.mapCodec` uses.
- Displays are built from each family trait's accessors; `HandledOutput`/`getOutputDefinition`
  stay out of B5 on purpose so there is one place to add a chemical slot kind
  (`docs/recipes.md` §4, gap 1).

**B7 — `common/recipe`.**
- Register the 27 types with `types::register_recipe_types` in the mod's `register` hook, build
  one recipe set per type from `Host::recipes_of_type` in `tags_updated`, and keep the index
  (`docs/recipes.md` §3.5). The handler traits are already container-generic, so a machine only
  needs `inputs::{item_input, fluid_input, chemical_input}` and
  `outputs::{item_output, …}` with its own slots and tanks.
- `RecipeSerializer::write` (client sync) is B7's: `RecipeMeta::write_into` writes the shared part
  and the output records expose their fields.

## 5. B5b: `basic/` and `ingredients/`

Upstream: `api/recipes/basic/` (36 classes + 2 marker interfaces + `package-info`, 3,461 lines)
and `api/recipes/ingredients/` (4 files at the package root, 487 lines; the `chemical/` and
`creator/` subpackages are not this package — see below). Sunrise reference as in §1.

### 5.1 The ingredient kinds (`src/ingredient/`)

| Java file | Lines | Decision & target | Note |
|---|---:|---|---|
| `ingredients/InputIngredient.java` | 41 | **Ported** → `ingredient::InputIngredient` (`src/ingredient/mod.rs`) | Unchanged from B5; the kinds below implement it. |
| `ingredients/ItemStackIngredient.java` | 137 | **Ported** → `ingredient::ItemStackIngredient` (`src/ingredient/item.rs`) | `count` + a resource selection; matched by **item**, as `acceptsItem(holder)` is. `count` defaults to `1` (NeoForge's codec), must be positive. |
| `ingredients/FluidStackIngredient.java` | 133 | **Ported** → `ingredient::FluidStackIngredient` (`src/ingredient/fluid.rs`) | `amount` in millibuckets, defaulting to a bucket; matched by fluid key. The JSON walk is the port's own, `// GAP(#7567)`. |
| `ingredients/ChemicalStackIngredient.java` | 176 | **Ported** → `ingredient::ChemicalStackIngredient` (`src/ingredient/chemical.rs`) | `amount` **required** (no default). Chemical tags come from an injected table (gap, §5.4). |
| `ingredients/package-info.java` | 3 | **Dropped** | `@NullMarked`. |
| `ingredients/chemical/` (7 classes + `display/`) | 577 | **Deferred to B6/B7** | `ChemicalIngredient` and its `simple`/`compound`/`difference`/`intersection`/`custom_display` kinds are read here as shapes of a [`Selection`](crates/mekanism-recipes/src/ingredient/selection.rs) (`type: mekanism:compound` &c.); the `CustomDisplayChemicalIngredient` display is B6's and the creators' Java-side constructors are B7's. |
| `ingredients/creator/` (6 interfaces) | 796 | **Dropped** | Java's `IngredientCreatorAccess`/`I*IngredientCreator` are constructors with codecs, used by the serializers and by machine code that builds an ingredient at runtime. The port builds the three kinds from their `from_json` and their `new`; a machine that needs one writes the JSON it means (B7). |

All three kinds resolve `#tag`s **at parse time** through
[`context::RecipeContext`](crates/mekanism-recipes/src/context.rs), so matching needs no registry —
B5's `InputIngredient::test(&self, stack)` has no host to pass, and the port keeps it that way.
The shape walk (`ingredient::selection::parse`) reads a resource, a `#tag`, a list, and
NeoForge's `or`/`compound`/`intersection`/`difference` plus Mekanism's four chemical kinds; a tag
that resolves to nothing is kept in `missing_tags()` (Java's `logMissingTags`) and accepts nothing.

### 5.2 The concrete classes (`src/basic/`)

Java's 36 classes fall into 17 base classes; five bases serve more than one type, so the port
writes **one struct per base over a `RecipeKind` marker** and aliases Mekanism's class names onto
it (§5.3). Same JSON, same defaults, same validations.

| Java base (classes) | Port | JSON fields |
|---|---|---|
| `BasicItemStackToItemStackRecipe` (crushing, enriching, smelting) | `basic::item_to_item::BasicItemToItem<K>` | `input`, `experience`, `output` |
| `BasicItemStackToChemicalRecipe` (oxidizing, chemical_conversion, pigment_extracting) | `basic::item_to_chemical::BasicItemToChemical<K>` | `input`, `experience`, `output` |
| `BasicItemStackChemicalToItemStackRecipe` (compressing, injecting, purifying, metallurgic_infusing, painting) | `basic::item_chemical_to_item::BasicItemChemicalToItem<K>` | `item_input`, `chemical_input`, `per_tick_usage` (required), `experience`, `output` |
| `BasicChemicalToChemicalRecipe` (activating, centrifuging) | `basic::chemical_to_chemical::BasicChemicalToChemical<K>` | `input`, `experience`, `output` |
| `BasicChemicalChemicalToChemicalRecipe` (chemical_infusing, pigment_mixing) | `basic::chemical_chemical_to_chemical::BasicChemicalChemicalToChemical<K>` | `left_input`, `right_input`, `experience`, `output`; `test` is order-insensitive |
| `BasicFluidChemicalToChemicalRecipe` (washing) | `basic::washing::BasicWashingRecipe` | `fluid_input`, `chemical_input`, `experience`, `output` |
| `BasicFluidToFluidRecipe` (evaporating) | `basic::evaporating::BasicEvaporatingRecipe` | `input`, `experience`, `output` |
| `BasicCombinerRecipe` (combining) | `basic::combiner::BasicCombinerRecipe` | `main_input`, `extra_input`, `experience`, `output` |
| `BasicChemicalCrystallizerRecipe` (crystallizing) | `basic::crystallizer::BasicChemicalCrystallizerRecipe` | `input`, `type_display` (dropped: presentation), `experience`, `output` |
| `BasicChemicalDissolutionRecipe` (dissolution) | `basic::dissolution::BasicChemicalDissolutionRecipe` | `item_input`, `chemical_input`, `per_tick_usage`, `experience`, `output` |
| `BasicElectrolysisRecipe` (separating) | `basic::electrolysis::BasicElectrolysisRecipe` | `input`, `energy_multiplier` (positive, default 1), `experience`, `output` (`left`/`right`) |
| `BasicNucleosynthesizingRecipe` (nucleosynthesizing) | `basic::nucleosynthesizing::BasicNucleosynthesizingRecipe` | `item_input`, `chemical_input`, `per_tick_usage`, `duration` (required, positive), `experience`, `output` |
| `BasicItemStackToEnergyRecipe` (energy_conversion) | `basic::item_to_energy::BasicItemStackToEnergyRecipe` | `input`, `experience`, `output` (positive integer) |
| `BasicPressurizedReactionRecipe` (reaction) | `basic::pressurized_reaction::BasicPressurizedReactionRecipe` | `item_input`, `fluid_input`, `chemical_input`, `energy_required` (default 0), `duration` (positive), `experience`, `output` |
| `BasicRotaryRecipe` (rotary) — the codec lives in `main/…/RotaryRecipeSerializer` | `basic::rotary::BasicRotaryRecipe` | `fluid_input`, `chemical_input`, `chemical_output`, `fluid_output` (all optional; one complete direction required) |
| `BasicSawmillRecipe` (sawing) | `basic::sawmill::BasicSawmillRecipe` | `input`, `experience`, `main_output`, `secondary_output`, `secondary_chance`, with Java's four constructor rules |
| `BasicItemStackToFluidOptionalItemRecipe` (liquification) | `basic::liquification::BasicLiquificationRecipe` | `input`, `experience`, `output` (`fluid`, optional `item`) |
| `IBasicItemStackOutput.java`, `IBasicChemicalOutput.java` | **Dropped as interfaces** → `output_raw()` on the struct that owns the output | Serializer-only accessors; Rust needs no marker trait. |

Every class also carries `MekanismRecipe` (`meta()`, `type_id()` from `types::NAME_*`,
`missing_tags()` = its ingredients' unresolved tags) and its family trait.

### 5.3 Shape decisions

- **A marker type per recipe type instead of a constructor argument.** Java passes a `RecipeType`
  to the base class; the port makes it a `RecipeKind` type parameter (`TYPE_ID`), so
  `BasicCrushingRecipe` cannot be built with another type's id, and the five multi-type bases need
  one `impl` instead of five copies. `pub struct Crushing;` is the marker; the alias keeps
  Mekanism's class name, which is what a reader and B6/B7 code use.
- **`RecipeContext` is the crate's registry seam.** Item ids, fluid ids, item and fluid output
  stacks and tag tables come from it; production passes `HostContext` (the host plus the mod's
  chemical tag table), tests pass `test_support::TestContext`. This replaced the `&dyn Host`
  parameter on B5's two output records (`PressurizedReactionRecipeOutput::from_json`,
  `FluidOptionalItemOutput::from_json`), so a recipe's whole JSON is read through one seam.
- **`per_tick_usage`, `duration` and `output` are required where Java's codec says `fieldOf`.** A
  missing `per_tick_usage` is a missing field, not `false`; a missing `secondary_chance` is `0`,
  as `optionalFieldOf` makes it.
- **`getTypeDisplay()`/`type_display`** is read-and-dropped by the crystallizer parser: it is a
  `SlotDisplay`, B6's type. Everything else presentation-related (`display()`,
  `getOutputDisplay()`, `getSerializer()`, `equals`/`hashCode`) stays out.
- **Sawmill chance.** `output` draws `random.next_double()` only when `secondary_chance > 0`, in
  Mekanism's order, and hands the draw to `ChanceOutput`; a recipe with no secondary output makes
  no draw.

### 5.4 What B5b leaves open

- **Chemical tags** (`#mekanism:water_vapor`, `#mekanism:refined_obsidian`, `#mekanism:carbon`)
  have no mod API lookup: `context::ChemicalTagTable` is the injected table, and B7 fills it from
  the mod's own `data/mekanism/tags/chemical/*.json` once per load. Until it is filled, those
  ingredients report the tag missing and match nothing (Java's "Empty tag:" log).
- **Fluid ingredient parsing** is the port's own walk (`// GAP(#7567)`); when
  `Host::recipe_fluid_ingredient` lands, `FluidStackIngredient::from_json` can delegate.
- **Component-patched and custom item ingredients** are refused by the selection walk; no Mekanism
  recipe file carries one (`docs/gaps/port-b5b.md`).
- **A test host answering `Host::recipe_result`** would let the tests use `HostContext` directly
  instead of `TestContext`; both parse the same fields.

## 6. B6: `cache/`'s cached recipes, `display/` and `book/`

Upstream: `api/recipes/cache/` (1,483 lines), `api/recipes/display/` (1,211) and
`api/recipes/book/` (2,374), over the same commit as §1. Sunrise reference: the transaction API
(`crates/sunrise-mod-vocab/src/item/transaction.rs`), `RecipeBookDisplay`/`RecipeSlotDisplay`
(`item/recipe_display.rs`), `RecipePage`/`RecipeView` (`client/recipe_page.rs`) and
`RecipeBookCategory` (`item/recipe_book.rs`), all on main.

### 6.1 The cached recipes (`src/cache/`)

| Java file | Lines | Decision & target | Note |
|---|---:|---|---|
| `cache/CachedRecipe.java` | 627 | **Ported** → `cache::{CachedRecipe, CachedRecipeCore}` (`cache/cached_recipe.rs`, `cache/core.rs`) | The abstract class becomes a trait with Java's `process` as its default method; the fields and callbacks live in `CachedRecipeCore`. |
| `cache/CachedRecipeHelper.java` | 96 | **Ported** → `cache::{one_input_calculate_operations_this_tick, two_input_calculate_operations_this_tick}` | Two free functions, as Java's are static helpers. |
| `cache/ICachedRecipeHolder.java` | 117 | **Ported** → `cache::ICachedRecipeHolder` (`cache/holder.rs`) | Same default `get_updated_cache`; the port adds `set_cached_recipe` for the slot Java owns. |
| `cache/OneInputCachedRecipe.java` | 64 | **Ported** → `cache::OneInputCachedRecipe` (`cache/one_input.rs`) | |
| `cache/TwoInputCachedRecipe.java` | 87 | **Ported** → `cache::TwoInputCachedRecipe` (`cache/two_input.rs`) | |
| `cache/OrderlessTwoInputCachedRecipe.java` | 51 | **Ported** → `cache::OrderlessTwoInputCachedRecipe` (`cache/orderless_two_input.rs`) | Wraps the two-input cache and overrides only the calculate pass, as Java overrides `calculateOperations`. |
| `cache/PressurizedReactionCachedRecipe.java` | 116 | **Ported** → `cache::PressurizedReactionCachedRecipe` (`cache/pressurized_reaction.rs`) | |
| `cache/RotaryCachedRecipe.java` | 131 | **Ported** → `cache::RotaryCachedRecipe` (`cache/rotary.rs`) | One `mode_supplier`; a missing direction is `mismatchedRecipe`. |
| `cache/ItemStackConstantChemicalToObjectCachedRecipe.java` | 191 | **Ported** → `cache::ItemStackConstantChemicalToObjectCachedRecipe` + `cache::{ChemicalUsage, constant_use}` (`cache/constant_chemical.rs`) | The per-tick chemical spread, with Java's `ChemicalUsageMultiplier.constantUse`. |
| `cache/package-info.java` | 3 | **Dropped** | `@NullMarked`. |

### 6.2 The displays (`src/display/`)

| Java files | Decision & target | Note |
|---|---|---|
| `display/slot/{ChanceSlotDisplay,WithAmountSlotDisplay,EnergySlotDisplay,ForEnergyStacks,EnergyContentsFactory}.java` | **Ported as variants** → `display::SlotDisplay` (`display/mod.rs`) | `Chance`, `WithAmount` and `Energy` are variants; a plain `ChanceSlotDisplay.create` is `SlotDisplay::chance`. |
| `display/recipe/MekanismRecipeDisplay.java`, `OneInputRecipeDisplay.java`, `TwoInputRecipeDisplay.java`, `TwoInputPerTickRecipeDisplay.java`, `RotaryRecipeDisplay.java` | **Ported as structs** → `display::recipe::{OneInputRecipeDisplay, TwoInputRecipeDisplay, SawingRecipeDisplay, ElectrolysisRecipeDisplay, ReactionRecipeDisplay, CrystallizerRecipeDisplay}` | Java's marker interfaces become the struct shapes; `per_tick_secondary` is a field, and the rotary's two records are one-input displays. |
| the 27 `display/recipe/*RecipeDisplay.java` records | **Folded into the shape structs** (`display/recipe.rs`) | Each record's only difference is its `type()`, which is the recipe type (`MekanismRecipe::type_id`). Every constructor keeps Java's validation (non-negative experience, positive duration, multiplier ≥ 1). |

The conversion helpers map each shape to the mod API: `book_display()` gives a
`RecipeBookDisplay::Custom { slots, result, station }` inside a `RecipeBookDisplayEntry` (B7's job),
and `view()` gives a `RecipeView` with `Grid`/`Single` slots, results (with `RecipeResult::chance`
in percent) and fluid wells. `// GAP(#7566)` marks the chemical slot dropped from both, and
`// GAP(#7566)`-style notes mark the energy slot; see [../gaps/port-b6.md](../gaps/port-b6.md).

### 6.3 The book categories (`src/book/`, 2,374 Java lines)

| Java files | Decision & target | Note |
|---|---|---|
| `book/MekanismBookCategory.java` | **Ported** → `book::{MekanismBookCategory, BookIcon, default_book_category_id}` (`book/mod.rs`) | The interface's per-type methods plus icon fallbacks. |
| the 27 `book/*BookCategory.java` enums (+ their `*BookInfo` records) | **Ported** → the same 27 enums + `book::BookCategory`, generated by `book_category_kinds!` (`book/categories.rs`) | Names, enum order, icons (with Mekanism's item fallback), the enriching advancement folder, and `SmeltingBookCategory::from_vanilla`. The `*BookInfo` record is `crate::RecipeMeta`/`BookInfo` (B5). |

`MekanismBookCategory::book_category_id` is Java's `createHolder`: `mekanism:crushing` +
`efficiency` is `mekanism:crushing_efficiency`. Smelting is the exception: Java reuses vanilla's
cooking categories, Sunrise requires an id outside `minecraft:`, so the port uses
`mekanism:smelting_<name>` and its own tab.

`BookCategory::from_recipe(type_id, category)` is what turns
[`RecipeMeta`](src/mekanism_recipe.rs) `book.category` into the typed category; every type has a
`misc` category, which is why `BookInfo::DEFAULT_CATEGORY` is safe.

### 6.4 Shape decisions

- **A trait plus a core struct, not a base class.** Rust has no inheritance, so `CachedRecipe` is a
  trait whose four hooks (`calculate_operations_this_tick`, `is_input_valid`,
  `finish_processing` and the optional `setup_variable_values`/`use_resources`/`reset_cache`) are
  implemented by each shape, and `CachedRecipeCore` holds the one copy of the shared state and
  callbacks. Every shape implements `core()`/`core_mut()`, and `process` is the trait's default
  method (Java's `final process`).
- **Handlers are owned.** Java's cached recipes borrow their input and output handlers from the
  block entity. A Sunrise machine's slots live in the tick payload (`docs/recipes.md` §3.6), so a
  handler cannot borrow a machine field for the cache's lifetime; the shapes take
  `Box<dyn IInputHandler<…>>`/`Box<dyn IOutputHandler<…>>` and a machine hands over an owning
  handler. This changes no rule, only the storage.
- **The tick is one transaction.** `process` opens `host.transaction`; the closure returns `Ok`
  only on Java's two committing paths (finished, advanced) and `Err(NotCommitted)` otherwise, so
  every other path rolls back as Java's un-closed transaction does. Errors and the operating-tick
  counter are not transactional state and survive a rollback, as in Java.
- **Operations per tick are `min(baseline, energy, input, output room)`.** The energy pass is
  `CachedRecipeCore::calculate_operations_this_tick`; the input and output passes are the two
  helpers; the post-process pass and `capAtMaxForEnergy` run after them, and the reduced-rate
  marker is added only when the energy cap actually lowered the count.
- **Pause versus reset is preserved.** `mismatchedRecipe` (no input, the wrong input, a rotary
  recipe without the machine's direction) and a one-off input that ran dry lower the count to a
  negative marker and `process` resets progress; no energy, no output space and a per-tick
  chemical that ran dry are plain zeroes and keep it.
- **The constant-chemical spread is Java's formula.** `constant_use` is
  `max(clamp_to_int((base - used) / (ticks - operatingTicks)), 0)` with the `remaining < ticks`
  short-circuit, computed once per tick in `setup_variable_values`; running dry pauses.
- **`ChanceOutput`'s draws stay in the cached recipe's stream.** `calculate_operations_this_tick`
  and `finish_processing` both take the same `&mut dyn RandomSource`, which a machine keeps as its
  own `LegacyRandomSource` (never `host.level_random`); the sawmill's draw happens in the
  calculate pass, before the output-room check, as Java orders it.

### 6.5 What B7 receives

- **The machine loop.** B7 builds one `Box<dyn CachedRecipe<R>>` per cache index through its
  `ICachedRecipeHolder` implementation, calls `get_updated_cache` each tick, then `process` with a
  `LegacyRandomSource` it keeps beside the cache. `CachedRecipeCore`'s setters are the machine's
  configuration: redstone (`set_can_holder_function`), active state (`set_active`), ticks
  (`set_required_ticks`, `set_operating_ticks_changed`), energy (`set_energy_requirements`), speed
  (`set_baseline_max_operations`), warnings (`set_errors_changed`) and persistence
  (`load_saved_operating_ticks`; the constant-chemical cache adds `load_saved_usage_so_far`).
- **Errors.** `RecipeError` is the marker set (`RecipeError::NOT_ENOUGH_INPUT` &c.) B7 stores and
  shows; a set of one reduced-rate error does not pause, any other non-empty set does.
- **Displays.** Each recipe family's display is a plain struct; B7 builds it from the family
  trait's accessors (`InputIngredient::display` now exists, B6's addition) and the recipe's raw
  output, then calls `book_display()`/`view()`. `display::recipe::decompose_result` splits the
  sawmill's main and chance outputs.
- **Book categories.** `BookCategory::from_recipe(recipe.type_id(), recipe.category())` gives the
  typed category; `book_category_id()`, `primary_icon().item_id()` and `secondary_icon()` fill the
  `RecipeBookCategory` B7 registers, with `BookCategory::all_for(type_id)` its per-type list.
