# Mekanism Recipe Lookup Package B7 — Porting Ledger

Upstream: `mekanism-src/src/main/java/mekanism/common/recipe/` (Mekanism 10.8.0,
branch `26.3`, commit `ae01d09a`). Sunrise reference: `sunrise`
(`crates/sunrise-mod-vocab`, `crates/sunrise-mod-api`).

Package B7 of [../mekanism-map.md](../mekanism-map.md) §4: recipe lookup caches and the recipe type
registry. Java: 74 files, 5,183 lines. Rust: `crates/mekanism-recipe-lookup`, 16 files, 3,756 lines
(tests included). Packages B5 (`mekanism-recipes`, the recipe contracts), B5b (`basic/`,
`ingredients/`) and B6 (`cache/`, `display/`, `book/`) came first; [§6](#6-what-b9-and-c3-receive)
is the hand-over.

Method for the counts:

```sh
cd mekanism-src/src/main/java/mekanism/common/recipe && find . -name '*.java' | wc -l
find . -name '*.java' -exec cat {} + | wc -l
cd crates/mekanism-recipe-lookup && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. The recipe type registry (`MekanismRecipeType.java`, 414 lines + `IMekanismRecipeTypeProvider`)

| Java | Lines | Decision & target | Note |
|---|---:|---|---|
| `MekanismRecipeType.java` | 414 | **Ported** → `recipe_type::RecipeType` (the type's recipes), `table::{RecipeTable, load}` (all 27 types, the load, the swap) and `table::{reload, table, clear, on_tags_updated}` (the reload policy) | The 27-type generic collapses to one struct field per type; the lazy `initialized` flag and the `Level` parameter are gone because the table is built in `tags_updated` where the data is final. |
| `MekanismRecipeType.getRecipesUncached` (smelting synthesis, `:340-356`) + `WrappedSmelterRecipe.java` | 117 + 27 | **Not ported** — see [§3](#3-shape-decisions) | The Energized Smelter reads `minecraft:smelting` directly; the engine already types it. |
| `IMekanismRecipeTypeProvider.java` | 70 | **Ported as methods** → `RecipeType::{find_first, contains, recipes}` | The interface is four delegates to `getRecipeType()`; Rust reaches the type directly. |
| `MekanismRecipeType.checkIncompleteRecipes` / `logMissingTags` | ~20 | **Ported** → `table::load` logs each parsed recipe's `MekanismRecipe::missing_tags()` with its file id | Java logs at `error` from a startup scan; the port logs at `warn` while reading the file, so the message carries the id it belongs to. |
| `MekanismRecipeType.clearCache` | 12 | **Ported** → `table::clear` and the `generation` every load increments | Java clears a field on each registered type; the port replaces one `Arc<RecipeTable>`, so a tick never sees half a table. |

## 2. The lookup caches (`lookup/`, 43 files, 2,417 lines)

| Java | Lines | Decision & target | Note |
|---|---:|---|---|
| `lookup/cache/InputRecipeCache.java` | 93 | **Ported as type aliases** → `lookup::{SingleItem, SingleFluid, SingleChemical, DoubleItem, ItemChemical, FluidChemical, EitherSideChemical, ItemFluidChemical}` | Java's eight static nested classes exist to bind generics; Rust's type aliases over `InputKind` do the same with no class per shape. |
| `lookup/cache/AbstractInputRecipeCache.java` | 95 | **Ported as private helpers** → the `contains_side`/`contains_pairing`/`contains_grouping` functions in `single.rs`, `double.rs`, `triple.rs` | The `initialized` flag and the `Level` argument drop out (see §1). |
| `lookup/cache/SingleInputRecipeCache.java` | 186 | **Ported** → `lookup::single::SingleInputCache` | `containsInput`, `findFirstRecipe`, `findTypeBasedRecipe` and its two-argument form; the `CheckRecipeType` functional interfaces fold into closures. |
| `lookup/cache/DoubleInputRecipeCache.java` | 255 | **Ported** → `lookup::double::DoubleInputCache` | The four insertion predicates keep Java's asymmetric short circuits; `DoubleSameInputRecipeCache` is the `DoubleItem` alias. |
| `lookup/cache/TripleInputRecipeCache.java` | 245 | **Ported** → `lookup::triple::TripleInputCache` | One instantiation (`ItemFluidChemical`), as in Java. `findFirstRecipe` requires A and B but not C, as Java does. |
| `lookup/cache/EitherSideInputRecipeCache.java` | 150 | **Ported** → `lookup::either_side::EitherSideCache` | The two-order insertion check is kept verbatim, including its "a recipe combining two of the same ingredient" comment. |
| `lookup/cache/RotaryInputRecipeCache.java` | 126 | **Ported** → `lookup::rotary::RotaryInputCache` | A direction is filed only when the recipe has it; the machine's direction is B6's `RotaryCachedRecipe` concern. |
| `lookup/cache/type/IInputCache.java` | 66 | **Ported as methods** → `lookup::index::KeyIndex` | The interface's `contains`/`getRecipes`/`findFirstRecipe`/`mapInputs`/`clear` are the struct's methods. |
| `lookup/cache/type/BaseInputCache.java` | 85 | **Ported** → `lookup::index::{KeyIndex, map_selection}` | One `HashMap<K, Vec<Arc<R>>>`, filled in file order. |
| `lookup/cache/type/ItemInputCache.java` | 69 | **Ported** → `map_selection`'s three branches + `ItemKind` | The vanilla/simple/compound branches are the `Selection::{One, Any, All, Difference}` walk; see §3 for the component branch. |
| `lookup/cache/type/FluidInputCache.java` | 77 | **Ported** likewise → `FluidKind` | |
| `lookup/cache/type/ChemicalInputCache.java` | 35 | **Ported** likewise → `ChemicalKind` | Java expands a chemical ingredient exhaustively (chemicals carry no components) and never marks one complex; the port cannot enumerate the chemical registry (a datapack registry with no listing API), so an `intersection`/`difference` chemical ingredient goes to the fallback. No Mekanism data file has one (`grep mekanism:compound` over `datagen/generated` finds none). |
| `lookup/cache/type/ComponentSensitiveInputCache.java` | 122 | **Not ported** — see §3 and [../gaps/port-b7.md](../gaps/port-b7.md) | The port's ingredient kinds match by resource only. |
| `lookup/cache/package-info.java`, `lookup/cache/type/package-info.java` | 6 | **Dropped** | `@NullMarked`. |
| `lookup/IRecipeLookupHandler.java` | 157 | **Partly ported** → `machine::RecipeMachine` | The machine-facing contract is the two lookups a cache monitor needs plus the saved progress; the rest (`fillStackedContents`, `getRecipeBookType`, `RecipeContainers`) is menu/recipe-book glue for B9 and the machine base (C3). |
| `lookup/ISingleRecipeLookupHandler.java` | 64 | **Dropped as sugar** | Four default methods, each one call into `getRecipeType().getInputCache()`. A Rust machine holds the cache and calls it; see §3. |
| `lookup/IDoubleRecipeLookupHandler.java` | 108 | **Dropped as sugar**, same reason | The `containsRecipeAB`/`BA`/`A`/`B`/`findFirstRecipe` defaults are the cache's own methods. |
| `lookup/ITripleRecipeLookupHandler.java` | 130 | **Dropped as sugar**, same reason | |
| `lookup/IEitherSideRecipeLookupHandler.java` | 68 | **Dropped as sugar**, same reason | |
| `lookup/monitor/RecipeCacheLookupMonitor.java` | 339 | **Ported, minus the player bookkeeping** → `machine::{RecipeCaches, CacheSlot, RecipeMachine}` | `updateAndProcess`, `onChange`/`unpause`, `hasNoRecipe`, `invalidateCache` and the two holder lookups are ported. The XP/`recipesUsed`/`RecipeCrafted` half (`setRecipeUsed`, `awardUsedRecipesAndPopExperience`, `xpContainmentChanged`) is experience handling for the machine base and upgrades (C3/E-n), and the port has no `ServerPlayer` here to award to. |
| `lookup/monitor/FactoryRecipeCacheLookupMonitor.java` | 33 | **Ported** → `RecipeCaches::new(count)` (one slot per parallel input) | Java's subclass exists to map a factory's `cacheIndex` to its slot; the port's slot vector does that. |
| `lookup/monitor/ProgressRecipeCacheLookupMonitor.java` | 59 | **Deferred to C3** | Its overrides read a progress machine's ticks and count the operation's first tick; a progress machine does not exist yet. |
| `lookup/monitor/NucleosynthesizerRecipeCacheLookupMonitor.java` | 28 | **Deferred to C3** | Its one override is the nucleosynthesizer's operating-tick check. |
| `lookup/package-info.java`, `lookup/monitor/package-info.java` | 6 | **Dropped** | `@NullMarked`. |

## 3. Shape decisions, and why

- **One table, swapped whole.** Java keeps `cachedRecipes` on each registered type and clears the
  input caches through a static loop. The port builds every type into one `RecipeTable`, installed
  under one `RwLock<Option<Arc<RecipeTable>>>` and read by a machine as one `Arc` clone per tick.
  A reload bumps `generation`, so a machine holding a cached recipe from the old load rebuilds it
  (`CacheSlot::generation`) without any global "flush" flag (`WorldTickHandler.flushTagAndRecipeCaches`).
- **Built in `tags_updated`, not at first use.** `Host::recipes_of_type` and the tag tables are only
  final after the data load, and `tags_updated` is that boundary (`docs/recipes.md` §3.7). This is
  why no cache method takes a `Level`: there is no lazy init to trigger.
- **`InputKind` instead of three generics per cache.** Java passes `(HOLDER, STACK, INGREDIENT)`
  tuples; the port bundles each into one marker type (`ItemKind`, `FluidKind`, `ChemicalKind`), so a
  cache has one type parameter per *input*: `SingleInputCache<ItemKind, R>`,
  `TripleInputCache<ItemKind, FluidKind, ChemicalKind, R>`.
- **Function pointers, not Java's functional interfaces.** A cache is built with the recipe's
  ingredient extractor and its own `test` (`<BasicCrushingRecipe as SingleInputRecipe>::input` and
  `::test`), which is Java's `Function<RECIPE, INGREDIENT>` plus its `Predicate<STACK>` bound. The
  recipe's own test is used, not its ingredient's, so an orderless pair (`chemical_infusing`) or a
  three-part test (`reaction`) behaves as its class says.
- **The handler interfaces become the caches' methods.** Five files (527 lines) of default methods
  that forward one call to `getRecipeType().getInputCache()`; in Rust a machine holds the cache.
  Nothing is lost: `IRecipeLookupHandler`'s machine-facing half is `machine::RecipeMachine`.
- **Bucket order is file order; the fallback is a `Vec`.** Java's `complexRecipes` are a `HashSet`,
  so which complex recipe wins when several match is unspecified there. The port keeps the fallback
  in file order, which agrees with the bucket path and makes a test possible.
- **The component map is not ported.** `ComponentSensitiveInputCache` adds a
  `(resource, component map) → recipes` map for component-exact ingredients. The port's
  `ItemStackIngredient`/`FluidStackIngredient` match by resource (`ItemStackIngredient`, B5b), and
  their parsers refuse a component patch, so no recipe can be filed there; every such ingredient is
  `complex` today and the fallback's `test` decides. When the mod API grows component ingredients
  (Sunrise #7567) the map returns with `Selection`'s patch variant. A resource-only index is the
  correct index for the ingredients that exist — and it keeps a lookup to one hash probe.
- **The smelting synthesis is not ported.** Java copies every `minecraft:smelting` recipe into
  `mekanism:smelting` as a `WrappedSmelterRecipe` so the Energized Smelter's recipe book lists them
  (`MekanismRecipeType.java:340-356`, `WrappedSmelterRecipe.java:30-45`). The port reads
  `minecraft:smelting` directly for processing — the engine already gives its ingredient, result,
  experience and cooking time, which is all the wrapper holds. Folding vanilla's recipes into the
  mod's *lookup* table would also be wrong: a pack's own `mekanism:smelting` recipe must beat
  vanilla's for the same input, and file order across two types has no meaning. The one loss is
  the book tab, recorded as a gap.
- **Unplaceable recipes are kept, not filtered.** Java's `getRecipes` drops a recipe whose
  `placementInfo().isImpossibleToPlace()` (an ingredient that resolved to nothing). The port keeps
  it and logs its missing tags: such an ingredient accepts nothing, so every lookup answer is the
  same, and the recipe stays visible to the viewer and to a reload.

## 4. Conditions and serializer glue

| Java | Lines | Decision & target | Note |
|---|---:|---|---|
| `condition/MekanismRecipeConditions.java` | 15 | **Ported** → `condition::register_conditions` | `Registrar::register_load_condition` is the same hook NeoForge's condition codec registry is. |
| `condition/ModVersionLoadedCondition.java` | 36 | **Ported** → `condition::ModVersionLoadedCondition` + `condition::version::ComparableVersion` | The version comparison is Maven's `ComparableVersion` (what Java's `ComparableVersion` in Mekanism is), because a compat pack's threshold is written in those terms. The installed package list is captured at registration (`RegistrationContext::mods`), since a handler cannot reach the host. |
| `condition/ConditionExistsCondition.java` | 33 | **Ported, refusing** → `condition::ConditionExistsCondition` | A load-condition handler receives only its own arguments, so a nested condition cannot be evaluated. The port answers `false` (the gated files are skipped) with a warning; no Mekanism data file uses it. See [../gaps/port-b7.md](../gaps/port-b7.md). |
| `condition/package-info.java` | 3 | **Dropped** | `@NullMarked`. |
| `serializer/MekanismRecipeSerializer.java` | 142 | **Not ported as an object** | Every method builds a `RecipeSerializer` from the recipe class's `MapCodec`/`StreamCodec`. The port registers *raw* serializers (`types::register_recipe_types`), so the engine keeps the file's JSON and the port parses it with `Basic*::from_json`; there is no codec to build and nothing to write, because the engine relays the file's own JSON to a client. `RecipeMeta::write_into` (B5) is the only survivor and lives where the metadata does. |
| `serializer/RotaryRecipeSerializer.java` | 135 | **Not ported**, same reason | Its behaviour — one direction or both, and "at least a fluid to chemical or a chemical to fluid recipe must be provided" — is `BasicRotaryRecipe::from_json`'s (B5b), and the cache side (a direction is filed only when it exists) is `RotaryInputCache`. |
| `serializer/package-info.java` | 3 | **Dropped** | `@NullMarked`. |

## 5. Out of scope in this package

Not ported here, with where they belong:

- `bin/` (`BinInsertRecipe` 206, `BinExtractRecipe` 108, `BinRecipe` 21), `WrappedShapedRecipe` 61,
  `ClearConfigurationRecipe` 91: crafting recipes for the bins, the configuration card and
  Mekanism's data-component shaped recipe. They are crafting serializers, not machine recipe types;
  they need the item layer (E13) and the crafting path.
- `upgrade/` (640 lines: `RecipeUpgradeData`, `ResourceRecipeData`, `QIORecipeData`, …): the
  per-machine upgrade bookkeeping that a cached recipe's callbacks feed. It needs the machine base
  and the upgrade system (C3/E-n), and `RecipeUpgradeType` 12 lines is the only piece with no
  machine dependency.
- `display/slot/{ChemicalTankSlotDisplay, ChemicalConversionSlotDisplay}` (92 lines): displays, B6's
  `display` module; they are here because they name a chemical tank, which B6 drops with a
  `// GAP(#7566)` note.
- `ingredients/creator/` (212 lines: the three creators and `ChemicalIngredientCreator`): ingredient
  constructors used by machine code that builds an ingredient at runtime. B5b builds the three
  kinds from their JSON; a machine that needs one writes the JSON it means.
- `IRecipeViewerRecipeType`, `recipeViewerType()`: the recipe viewer's glue, package E12/D5.

## 6. What B9 and C3 receive

**For C3 (machine base).**

- **`RecipeCaches<R>` is the machine's recipe loop.** Give the machine one (a factory: one slot per
  parallel input) and call `update_and_process(machine, cache_index, host, table.generation())` each
  tick with `&mut dyn ServerHost`. It looks the recipe up through `RecipeMachine::get_recipe`,
  rebuilds the `Box<dyn CachedRecipe<R>>` through `RecipeMachine::create_new_cached_recipe` (which is
  where `set_on_finish` goes: experience, `recipesUsed`, `mark_for_save`), unpauses a cache whose
  inputs changed, and calls `process` with the slot's own `LegacyRandomSource`.
- **`CacheSlot::cached_mut()` is the configuration seam.** `CachedRecipeCore`'s setters
  (`set_can_holder_function` for redstone, `set_active`, `set_required_ticks`,
  `set_energy_requirements`, `set_baseline_max_operations`, `set_errors_changed`) are the machine's
  wiring through it; the port does not wrap them again.
- **`RecipeMachine` is the machine's side of the cache.** `get_recipe(cache_index)` reads the
  machine's slots/tanks and asks the type's cache — `<BasicEnrichingRecipe as
  SingleInputRecipe>::input`-style extractors are already installed in the table, so a machine only
  calls the cache method its type has (`find_first_recipe`, `find_first_recipe_using`,
  `contains_input_ab` for insertion predicates).
- **Insertion predicates.** A machine's "can this slot accept this resource" answers with
  `contains_input_a`/`_b`/`_c`, `contains_input_ab`/`_ba`, `contains_input_pair`, and the triple's
  `contains_input_abc`/`_bac`/`_cab`, with Java's asymmetry (pass the resource being inserted as the
  first argument; an empty second argument is `true`). These are `testType`-based, so a partial
  stack passes — the same rule the old menu code relies on.
- **A type's whole list** is `table.<type>.recipe_type.recipes()`, for the viewer, the book (D5) and
  `find_first`.
- **Still to port for C3**: the two `Progress`/`Nucleosynthesizer` monitors (`lookup/monitor/`,
  87 lines), which hook a progress machine's tick count; and the `lookup/`-level `RecipeContainers`
  glue (`IRecipeLookupHandler.getRecipeContainers`, `fillStackedContents`) which belongs to the menu
  (B9) as much as to the machine.

**For B9 (menus, sync).**

- `RecipeCacheLookupMonitor`'s `recipesUsed`/`setRecipeUsed`/`awardUsedRecipesAndPopExperience` and
  its `RECIPES_USED_CODEC` are the menu-side "what did this machine make" bookkeeping. The port has
  no per-player awarding here; C3's machine base owns the counter, and B9's menus read it.
- `IRecipeLookupHandler.getRecipeBookType()`/`getBookCategories()`/`fillStackedContents` are menu and
  recipe-book calls; the typed categories are already in `mekanism-recipes::book`, and the recipe
  book type id comes from the type id (`mekanism:crushing` → `MEKANISM_CRUSHING` in Java's
  `MekanismRecipeBookTypes`). The port's `types::RECIPE_TYPES` has the 27 ids a book registration
  needs.
- `MachineRecipe` sync: the port registers raw serializers, so the server sends the recipe file's own
  JSON; nothing in B7 has to build a sync payload.

## 7. Tests

24 tests, all against Mekanism's own data and rules:

- `lookup::index` (5): bucket order and file order, a tag filed per member, a compound filed and
  complex at once, an intersection/difference filed only as complex, an empty tag filed as nothing.
- `lookup::tests` (11): match-by-resource-then-count (`enriching/clay_ball.json`), first-in-file-order
  wins, an item tag per member, the complex fallback (`neoforge:difference`), item+chemical lookups
  with the insertion predicates (`compressing`), the orderless pair both ways and its file order
  (`chemical_infusing`), the reaction's three inputs selecting the recipe and then file order, and
  the rotary index holding only the directions a recipe has.
- `table` (3): a load parses each type and skips only the file that will not parse, every load gets
  its own generation, a missing-tag ingredient matches nothing but stays in the list.
- `condition` (3): a missing mod fails `mod_version_loaded` and its arguments are validated; a
  nested `condition_exists` skips the file.
- `condition::version` (2): 21 of Maven `ComparableVersion`'s own documented pairs (both directions),
  and a compat pack's `2.4.0` threshold against `2.4.0`, `2.5`, `2.4.0-beta1`, `2.4.0.1`.

Verification: `cargo check -p mekanism-recipe-lookup && cargo test -p mekanism-recipe-lookup &&
cargo clippy -p mekanism-recipe-lookup --all-targets -- -D warnings` (clean Linux sandbox).
