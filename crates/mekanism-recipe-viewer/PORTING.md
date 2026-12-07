# Porting ledger: package E12a — the recipe-viewer glue

Upstream: `mekanism-src/src/main/java/mekanism/client/recipe_viewer/` (Mekanism
10.8.0, branch `26.3`). MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts with Mekanism's
notice.

Package E12a of [../docs/mekanism-map.md](../docs/mekanism-map.md) §4: the 33 files of
`client/recipe_viewer`, 2,644 Java lines. Rust lives in `crates/mekanism-recipe-viewer`.

```sh
cd mekanism-src/src/main/java/mekanism/client/recipe_viewer
find . -name '*.java' | wc -l          # 33
find . -name '*.java' -exec cat {} + | wc -l   # 2,644
cd crates/mekanism-recipe-viewer && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. The shape, and why it is not Java's

Mekanism's package exists to feed two optional mods. `RecipeViewerRecipeType` is the table of
categories, the five `*RVRecipeType` records wrap one of them, and the rest is what a JEI or EMI
plugin needs: geometry queries over Minecraft's widget tree (`GuiElementHandler`,
`GhostIngredientHandler`), a transfer helper (`RVTransferUtils`, `QIOCraftingTransferHandler`),
synthetic multiblock recipes, progress handlers, arrow colours and search aliases.

Sunrise has neither JEI nor EMI. It has **one** recipe surface: a mod's page in the item panel
(`RecipesClientHost::panel_recipes`, `mod_api::RecipePage`), which the game draws with its own
slots, arrows, wells and buttons. So the port keeps what is viewer-independent and turns the
adapter's job into data:

| Mekanism | Here |
|---|---|
| `IRecipeViewerRecipeType` and its five records | [`category::RvRecipeType`](../crates/mekanism-recipe-viewer/src/category.rs): one type, five constructors |
| `RecipeViewerRecipeType` (the 32-entry table) | [`table`](../crates/mekanism-recipe-viewer/src/table.rs): every category with Java's exact ids, names, geometry and catalysts |
| what the JEI/EMI plugin did with a category | [`page`](../crates/mekanism-recipe-viewer/src/page.rs): a category and its recipes as a `RecipePage` — title, sub-tabs, views, and the recipe ids in page order |
| `RecipeViewerUtils`' clock | [`progress`](../crates/mekanism-recipe-viewer/src/progress.rs): the animated arrow and bar, and the one-a-second stack cycle |
| `GuiElementHandler`, `GhostIngredientHandler` | [`ghost`](../crates/mekanism-recipe-viewer/src/ghost.rs): the geometry, over data instead of client class trees |
| `RVTransferUtils`, `QIOCraftingTransferHandler` | [`transfer`](../crates/mekanism-recipe-viewer/src/transfer.rs): the pending-transfer registry, the Formulaic Assemblicator's slots, and the QIO grid's transfer plan |
| `recipe/BoilerRecipeViewerRecipe`, `recipe/SPSRecipeViewerRecipe` | [`synthetic`](../crates/mekanism-recipe-viewer/src/synthetic.rs) |
| `color/*` | [`color`](../crates/mekanism-recipe-viewer/src/color.rs) |
| `alias/MekanismAliases` | [`alias`](../crates/mekanism-recipe-viewer/src/alias.rs) |

Three consequences worth stating up front:

- **The category geometry is data, not a picture.** Java's `xOffset`/`yOffset`/`width`/`height`
  crop the *machine's* GUI behind the recipe. A Sunrise page has no machine behind it, so a page
  uses the category's identity, name and catalysts and leaves the offset unused. The values are
  ported and tested because they are what Java declares, not because a page draws them.
- **A recipe's slots still come from the recipe, not the category.** Package B6's display records
  (`mekanism_recipes::display::recipe`) build each recipe family's `RecipeView`; E12a only decides
  which category a recipe belongs to and which recipes a sub-tab shows. Java's adapters worked the
  same way: the category never built a slot layout, the adapter did.
- **The clock is an argument.** Java reads `Util.getMillis()` inside the handler; the port takes
  `millis`, so a screen decides which clock it animates on and the behaviour is testable.

## 2. Where each Java file went

### `type/` — 8 files, 567 lines

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `IRecipeViewerRecipeType` | 72 | **Ported** → `category::RvRecipeType`, `category::as_workstations` | `id`, `icon`/`iconStack`, `requiresHolder`, the four geometry values and `workstations` are the type's accessors. `recipeClass()` is Java's reflective naming of the recipe type; the port has `recipe_type()`. |
| `RecipeViewerRecipeType` | 184 | **Ported** → `table` | All 32 categories, in declaration order, with Java's geometry and catalysts; `by_id` and `by_recipe_type` index them. |
| `RVRecipeTypeWrapper` | 64 | **Ported as a constructor** → `RvRecipeType::wrapper` | The compact constructor's rule — the icon is a workstation, prepended to the alternatives — is `catalysts()`. |
| `SimpleRVRecipeType` | 55 | **Ported as a constructor** → `RvRecipeType::simple` | A texture icon; the catalysts are exactly the ones given (energy and chemical conversion). |
| `FakeRVRecipeType` | 52 | **Ported as a constructor** → `RvRecipeType::fake` | `requiresHolder` false, no recipe type; `iconIsWorkstation` is kept as the SPS needs it off. |
| `VanillaRVRecipeType` | 63 | **Ported as a constructor** → `RvRecipeType::vanilla` | Java's constant, unused geometry (`0, 0, 100, 100`); `getTextComponent`'s fake type string is replaced by the icon item's name, which a page can show. |
| `RotaryRVRecipeType` | 77 | **Ported as a constructor** → `RvRecipeType::rotary` | Both directions share `mekanism:rotary` and `-3, -12, 170, 64`. |
| `package-info.java` | 3 | **Dropped** | `@NullMarked`. |

### `interfaces/` — 4 files, 101 lines

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `IRecipeViewerGhostTarget` | 43 | **Ported** → `ghost::GhostTarget` | The border and the "which part of me is not covered" contract; the `IGhostIngredientConsumer` hierarchy is the viewer's, and Sunrise's viewer owns its own drop handling. |
| `IRecipeViewerIngredientHelper` | 20 | **Dropped** | It answers "which ingredient is under the mouse" for a viewer, over D1's element tree. Sunrise's panel drag gives the mod the drop point (`PanelEvent::Dropped { x, y }`) and no viewer queries another mod's elements. |
| `IRecipeViewerRecipeArea` | 35 | **Dropped** | JEI/EMI area glue: a `GuiElement` that names its categories and asks the viewer to draw their button. A Sunrise page is data; there is no element to mark. |
| `package-info.java` | 3 | **Dropped** | `@NullMarked`. |

### The root and `recipe/`, `color/`, `alias/`

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `RecipeViewerUtils` | 96 | **Partly ported** → `progress` | `CONSTANT_PROGRESS`, `FULL_BAR`, `progressHandler`, `barProgressHandler` (with `TICKS_REQUIRED`), `getCurrent`/`getIndex` and the explicit-plus-dynamic liquification list. `getStacksFor` is **dropped**: it builds Mekanism's chemical tank and chemical-conversion slot displays, which need a chemical slot the mod API does not have (Sunrise #7566; package B6 keeps `SlotDisplay::Chemical` and drops it at conversion). |
| `RVTransferUtils` | 55 | **Ported** → `transfer::{PendingTransfers, formulaic_input_slots, formulaic_crafting_slots, formulaic_slots}` | Java's `instanceof InputInventorySlot`/`FormulaicCraftingSlot` are the slot-type tags `ContainerSlotType::Input`/`Validity` in package B9. |
| `QIOCraftingTransferHandler` | 482 | **Partly ported** → `transfer::{plan_transfer, QioDecision, QioInput, QioInputPlan}` | The matching (displayed item first, then the accepted ones), the missing-input report, the set count (a bucket's stack size of one must not cap the others) and, when executing, the consumed sources. **Not ported**: `hasRoomToShuffle` (needs the frequency's totals and a simulated inventory; the server's own fill decides `NoRoom`) and the UUID-based second matching pass (the port's `ItemResource` already compares components, so the first pass is exact). The decision answers `RecipeTransferResult` through `QioDecision::result`. |
| `GuiElementHandler` | 114 | **Partly ported** → `ghost::{area_sticks_out, areas_for, gui_extra_areas}` | The geometry, over `AreaNode` data instead of `AbstractWidget`/`ContainerEventHandler`. `getClickableIngredientUnderMouse` is **dropped**: it walks the screen's focused element and hovered window to wrap the ingredient for JEI's click handling, and Sunrise's panel reports clicks itself. The extra areas feed `Hooks::screen_exclusion_areas`. |
| `GhostIngredientHandler` | 296 | **Partly ported** → `ghost::{GhostTarget, add_visible_areas, visible_area}` | The visible-area geometry — including Java's quirk of using the covering rectangle's height for the left and right pieces of the single-side cases — is ported and tested. The widget/window tree walk, the depth layering and the `TargetCreator` are **dropped**: they exist to hand JEI a list of rectangles, and a Sunrise viewer hit-tests the mod's own screen. |
| `INamedRVRecipe` | 7 | **Ported as a field** → `synthetic::{BoilerRecipe, SpsRecipe}::id` | The interface adds an id to a recipe that has no recipe type; a struct field does that. |
| `recipe/BoilerRecipeViewerRecipe` | 96 | **Ported** → `synthetic::{BoilerRecipe, boiler_recipes, boiler_recipes_from_config, HeatedCoolant, FluidTag, CASING_HEAT_CAPACITY}` | The heat arithmetic, the rounding of a coolant's amount, the heat-only recipe's temperature and both slot displays. The recipe-file codec is **dropped**: these recipes are computed, never read from a file. |
| `recipe/SPSRecipeViewerRecipe` | 57 | **Ported** → `synthetic::SpsRecipe` | One recipe, `inputPerAntimatter` polonium into one antimatter; the codec is dropped for the same reason. |
| `color/RecipeViewerColorDetails` (+ `Painting`, `PigmentExtractor`, `PigmentMixer`) | 98 | **Ported** → `color::{ChemicalSlot, ChemicalColors, PaintingColor, PigmentExtractorColor, PigmentMixerColor, WHITE}` | Java reads `Chemical#colorRepresentation` from the stack; the port takes the colour from a caller-supplied `ChemicalColors`, because the mod API has no chemical registry read (gap). |
| `alias/MekanismAliases` | 152 | **Ported** → `alias::{Alias, ALIASES, by_path}` | All 110 paths and words, with `Alias::key()` building `alias.mekanism.<path>` as `ResourceLocation#toLanguageKey` does. |
| `alias/MekanismAliasMapping` | 351 | **Dropped** | It maps content (items, blocks, block-item tags, modules, upgrades, container types) to aliases. The content registries are packages E13/E15/A8's and are not wired here, and the result only ever reaches JEI's or EMI's search. The vocabulary it uses is `alias::ALIASES`; when Sunrise's panel search can take aliases, the mapping is a table over content ids. |
| `alias/RVAliasHelper` | 145 | **Dropped** | The per-viewer registration helper: its defaults expand item/fluid/chemical tags through `HolderSet` lookups and end in JEI's and EMI's `addAlias` sinks. |
| `alias/IAliasMapping`, `alias/IAliasedTranslation` | 12 | **Dropped** | The two interfaces the dropped mapping and helper are expressed in. |
| `package-info.java` ×3 | 9 | **Dropped** | `@NullMarked`. |

## 3. What the next packages receive

- **The core mod (E12).** `table::ALL` is the category list; `page::category_page` turns a category
  and its recipes into a `RecipePage` for `panel_recipes`; `page::category_tabs` gives the
  sub-tabs; `progress::BarProgress` and `progress::progress_at` animate a preview;
  `synthetic::boiler_recipes_from_config` and `synthetic::SpsRecipe` supply the two fake
  categories' recipes. `LATER(E12)` notes mark where the core crate's viewer part goes.
- **Package E1.** `progress::liquification_recipes` takes the Nutritional Liquifier's dynamic-recipe
  lookup as a closure; until the machine exists only the explicit recipes show.
- **Package E16 / B9.** `transfer::plan_transfer` consumes `mekanism_qio::transfer::ItemTypeSource`
  and answers `RecipeTransferResult`; the executing side is E16's `QioItemViewer::fill` (or
  `server_fill`), which the game calls through `menu_transfer`.
- **Anything that draws Mekanism's screens.** `ghost::gui_extra_areas` feeds
  `Hooks::screen_exclusion_areas`; `ghost::GhostTarget` answers a drop point.

## 4. Verification

In the package's sandbox:

```sh
timeout 900 bin/abox 'cargo check -p mekanism-recipe-viewer --all-targets && cargo test -p mekanism-recipe-viewer && cargo clippy -p mekanism-recipe-viewer --all-targets -- -D warnings -A clippy::needless_bool'
```

Green: 47 tests, clippy clean. One test per behaviour, with the expected values read from the Java
table or the Java arithmetic, never from the Rust:

| Module | Tests | Behaviour |
|---|---:|---|
| `category` | 6 | a wrapper puts its machine first; a simple category lists only its catalysts; a fake adds its icon only when it is a workstation; a vanilla category's constant geometry; a rotary category; a factory expands into its tag or its base item plus four tiers |
| `table` | 6 | every category once; the processing machines picture one region; chemical conversion's six catalysts; the boiler's four parts and its texture icon; the SPS's pellet is not a catalyst; two categories can share one recipe type |
| `page` | 4 | tabs are the book categories with their primary icons; a vanilla category has none; a tab filters and keeps unfiled recipes, and a tab past the end shows the last; a lang-named category yields its key |
| `progress` | 4 | the arrow sweeps once per operation (and a zero length cannot divide); a bar shows the operation time as its tooltip; cycling slots change one a second; liquification appends the food items |
| `ghost` | 7 | `areaSticksOut` is strict; extra areas are the elements and grandchildren that leave the panel (a grandchild flush with it is not); a covered corner leaves two strips; an inner covering leaves four; a target keeps what the layers leave; a border is not drop area; windows add their areas |
| `transfer` | 8 | a transfer completes once with its answer; the formulaic assembler's inputs and grid; a matched recipe moves; a missing input names its cell; the amount is capped by what is available; a single-stack item does not cap the sets; executing names its sources; a matching grid and an impossible transfer are told apart |
| `synthetic` | 5 | the heat-only boiler recipe's temperature; each coolant's rounded amount; the SPS recipe; the steam slot is a chemical display; a synthetic id is a prefixed path |
| `color` | 4 | painting runs pigment→white; extracting white→pigment; the mixer between its two pigments and resets both; an unknown chemical draws white |
| `alias` | 3 | 110 aliases, no duplicate path; the key format; the words |

