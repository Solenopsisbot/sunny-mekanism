# Recipes: Mekanism 10.8.0 → a Rust design on `mod_api`

Scope: Mekanism's recipe system as it exists on its `26.3` branch (mod version 10.8.0), and how the port
represents it on Sunrise's mod API. Nothing here was built; this is a design with the file:line evidence for
every claim.

Paths, as in [gaps.md](gaps.md): `A/` = `mekanism-src/src/api/java/mekanism/`,
`M/` = `mekanism-src/src/main/java/mekanism/`,
`D/` = `mekanism-src/src/datagen/generated/mekanism/data/mekanism/recipe/`,
`V/` = `sunrise/crates/sunrise-mod-vocab/src/`, `H/` = `sunrise/crates/sunrise-mod-vocab/src/hooks/`,
`BOOK/` = `sunrise/docs/modding/src/`, `GAME/` = `sunrise/crates/sunrise-client/src/`.

What was read in Mekanism: the whole recipe API (`A/recipes/`, 187 files, 14 022 lines), the recipe type
registry `M/recipe/MekanismRecipeType.java`, the lookup caches `M/recipe/lookup/cache/`, the per-machine
plumbing `M/tile/prefab/TileEntityRecipeMachine.java`, `M/tile/prefab/TileEntityProgressMachine.java`,
`M/tile/prefab/TileEntityElectricMachine.java`, `M/recipe/lookup/monitor/RecipeCacheLookupMonitor.java`, and one
or more JSON files per type from `D/`. What was read in Sunrise: the recipe chapters of the modding book
(`BOOK/how-to/items/panel-recipes.md`, `recipe-rules.md`, `ingredient-kinds.md`, `ingredient-matching.md`,
`fluid-ingredients.md`, `reload-stable-recipes.md`, `recipe-filters.md`, `recipe-book-categories.md`,
`BOOK/crafting-recipe-kinds.md`, `BOOK/concepts/recipe-book-types.md`), the API surface in
`V/parts/`, `V/host/`, `V/item/`, `V/block/`, `V/content/` and the hook catalog in `H/`, plus the game's own
implementation of the mod-storage it reads (`GAME/game/blocks/machines/native_fluids.rs`,
`native_energy.rs`).

---

## 1. Inventory

### 1.1 The recipe types

27 types are declared in `A/recipes/MekanismRecipeTypes.java:47-101` (ids at `:47-73`, type holders at
`:75-101`), each registered at startup with a lookup cache in `M/recipe/MekanismRecipeType.java:138-216` and a
serializer in `A/recipes/MekanismRecipeSerializers.java` (keys at `:45-71`: the serializer path equals the type
path for all 27). Counts below are files whose `"type"` is that id, over every JSON under `D/` (1 968 files);
folder names are indicative only — datagen also nests them (`D/processing/<material>/…`, `D/painting/carpet/…`),
and the same folder holds vanilla-type recipes (`minecraft:crafting_shaped` 179, `crafting_shapeless` 26,
`smelting` 24, `blasting` 24).

| # | id (`mekanism:…`) | API class (basic impl) | Inputs | Outputs | Machines / users | JSON |
|---|---|---|---|---|---|---|
| 1 | `crushing` | `ItemStackToItemStackRecipe` (`BasicCrushingRecipe`) | 1 item | 1 item | Crusher, Crushing Factory | 255 |
| 2 | `enriching` | `ItemStackToItemStackRecipe` (`BasicEnrichingRecipe`) | 1 item | 1 item | Enrichment Chamber, Enriching Factory | 205 |
| 3 | `smelting` | `ItemStackToItemStackRecipe` (`BasicSmeltingRecipe`) | 1 item | 1 item | Energized Smelter, Smelting Factory, Robit | **0** (vanilla `minecraft:smelting` wrapped, see 1.3) |
| 4 | `chemical_infusing` | `ChemicalChemicalToChemicalRecipe` (`BasicChemicalInfuserRecipe`) | 2 chemicals (orderless) | 1 chemical | Chemical Infuser | 4 |
| 5 | `combining` | `CombinerRecipe` (`BasicCombinerRecipe`) | main item + extra item | 1 item | Combiner, Combining Factory | 106 |
| 6 | `separating` | `ElectrolysisRecipe` (`BasicElectrolysisRecipe`) | 1 fluid | 2 chemicals (left, right) + energy multiplier | Electrolytic Separator | 2 |
| 7 | `washing` | `FluidChemicalToChemicalRecipe` (`BasicWashingRecipe`) | 1 fluid + 1 chemical | 1 chemical | Chemical Washer | 7 |
| 8 | `evaporating` | `FluidToFluidRecipe` (`BasicEvaporatingRecipe`) | 1 fluid | 1 fluid | Thermal Evaporation Plant (multiblock) | 2 |
| 9 | `activating` | `ChemicalToChemicalRecipe` (`BasicActivatingRecipe`) | 1 chemical | 1 chemical | Solar Neutron Activator | 1 |
| 10 | `centrifuging` | `ChemicalToChemicalRecipe` (`BasicCentrifugingRecipe`) | 1 chemical | 1 chemical | Isotopic Centrifuge | 2 |
| 11 | `crystallizing` | `ChemicalCrystallizerRecipe` (`BasicChemicalCrystallizerRecipe`) | 1 chemical | 1 item (+ display-only "type" slot) | Chemical Crystallizer | 10 |
| 12 | `dissolution` | `ChemicalDissolutionRecipe` (`BasicChemicalDissolutionRecipe`) | 1 item + 1 chemical | 1 chemical | Chemical Dissolution Chamber | 23 |
| 13 | `compressing` | `ItemStackChemicalToItemStackRecipe` (`BasicCompressingRecipe`) | 1 item + 1 chemical | 1 item | Osmium Compressor, Compressing Factory | 2 |
| 14 | `purifying` | `ItemStackChemicalToItemStackRecipe` (`BasicPurifyingRecipe`) | 1 item + 1 chemical | 1 item | Purification Chamber, Purifying Factory | 28 |
| 15 | `injecting` | `ItemStackChemicalToItemStackRecipe` (`BasicInjectingRecipe`) | 1 item + 1 chemical | 1 item | Chemical Injection Chamber, Injecting Factory | 109 |
| 16 | `nucleosynthesizing` | `NucleosynthesizingRecipe` (`BasicNucleosynthesizingRecipe`) | 1 item + 1 chemical (`per_tick_usage`) + `duration` | 1 item | Antiprotonic Nucleosynthesizer | 23 |
| 17 | `energy_conversion` | `ItemStackToEnergyRecipe` (`BasicItemStackToEnergyRecipe`) | 1 item | energy (int) | any item→energy slot (`M/inventory/slot/EnergyInventorySlot.java`) | 2 |
| 18 | `chemical_conversion` | `ItemStackToChemicalRecipe` (`BasicChemicalConversionRecipe`) | 1 item | 1 chemical | any item→chemical slot (`M/inventory/slot/ChemicalInventorySlot.java`) | 24 |
| 19 | `oxidizing` | `ItemStackToChemicalRecipe` (`BasicChemicalOxidizerRecipe`) | 1 item | 1 chemical | Chemical Oxidizer | 25 |
| 20 | `pigment_extracting` | `ItemStackToChemicalRecipe` (`BasicPigmentExtractingRecipe`) | 1 item | 1 chemical (pigment) | Pigment Extractor | 275 |
| 21 | `pigment_mixing` | `ChemicalChemicalToChemicalRecipe` (`BasicPigmentMixingRecipe`) | 2 chemicals (orderless) | 1 chemical | Pigment Mixer | 16 |
| 22 | `metallurgic_infusing` | `ItemStackChemicalToItemStackRecipe` (`BasicMetallurgicInfuserRecipe`) | 1 item + 1 chemical (infuse type) | 1 item | Metallurgic Infuser, Infusing Factory | 30 |
| 23 | `painting` | `ItemStackChemicalToItemStackRecipe` (`BasicPaintingRecipe`) | 1 item + 1 chemical (pigment) | 1 item | Painting Machine | 288 |
| 24 | `reaction` | `PressurizedReactionRecipe` (`BasicPressurizedReactionRecipe`) | 1 item + 1 fluid + 1 chemical, `energy_required`, `duration` | item and/or chemical | Pressurized Reaction Chamber | 14 |
| 25 | `rotary` | `RotaryRecipe` (`BasicRotaryRecipe`) | fluid→chemical and/or chemical→fluid (both directions in one file) | the other | Rotary Condensentrator | 17 |
| 26 | `sawing` | `SawmillRecipe` (`BasicSawmillRecipe`) | 1 item | main item + chance item (`secondary_chance`) | Precision Sawmill, Sawing Factory | 157 |
| 27 | `liquification` | `ItemStackToFluidOptionalItemRecipe` (`BasicLiquificationRecipe`) | 1 item | 1 fluid (+ optional item) | Nutritional Liquifier | **0** (datagen creates none; `A/recipes/ItemStackToFluidOptionalItemRecipe.java:27`) |

Machines were found by `grep MekanismRecipeType.<TYPE>` over `M/tile`, `M/entity`, `M/content`; factories share
their base machine's type through `FactoryType` (`M/content/blocktype/FactoryType.java:29-37`) and
`TileEntity*Factory` (`M/tile/factory/`).

### 1.2 Recipe types outside the API's 27

| id | Class | Why it matters |
|---|---|---|
| `mekanism:mek_data` | `M/recipe/WrappedShapedRecipe.java` | Shaped crafting with data components, 85 files in `D/`. A crafting serializer, not a machine type. |
| `mekanism:bin_extract`, `mekanism:bin_insert` | `M/recipe/bin/BinExtractRecipe.java:20`, `BinInsertRecipe.java` | Special crafting recipes for the bins, 1 file each. |
| `mekanism:clear_configuration` | `M/recipe/ClearConfigurationRecipe.java` | Special crafting recipe, 1 file. |
| `mekanism:wrapped_smelter` | `M/recipe/WrappedSmelterRecipe.java:21` | Serializer that wraps a vanilla `SmeltingRecipe` as a `mekanism:smelting` recipe; never written to disk. |

### 1.3 What a machine's recipe file looks like

Field names come from `A/SerializationConstants.java`; the shapes below are from the datagen files.

```json
D/enriching/clay_ball.json
{"type":"mekanism:enriching","experience":0.1,"input":{"count":1,"ingredient":"minecraft:clay"},
 "output":{"count":4,"id":"minecraft:clay_ball"}}
```

Common to all: `experience` (float, default 0), `group` (string) and `category` (a book category name, e.g.
`"efficiency"`); the inputs and outputs are the field names below.

| Field | Used by | Shape |
|---|---|---|
| `input` | single-input types | `{"count": n, "ingredient": <item ingredient>}` |
| `output` | item/chemical/fluid-output types | item `{"id","count","components"}`, chemical/fluid `{"id","amount"}`, energy: an int |
| `main_input` / `extra_input` | `combining` | item ingredient |
| `item_input` / `chemical_input` / `fluid_input` | two- and three-input types | item ingredient; chemical `{"ingredient": …, "amount": n}`; fluid `{"ingredient": …, "amount": n}` |
| `left_input` / `right_input` | `chemical_infusing`, `pigment_mixing` | chemical |
| `left` / `right` (inside `output`) | `separating` | chemicals |
| `fluid_input` + `chemical_output` / `chemical_input` + `fluid_output` | `rotary` | either or both sides present |
| `per_tick_usage` | `injecting`, `purifying`, `compressing`, `metallurgic_infusing`, `painting`, `nucleosynthesizing`, `dissolution` | bool: the chemical is consumed each tick |
| `duration` | `nucleosynthesizing`, `reaction` | ticks |
| `energy_required` | `reaction` | extra energy per operation, on top of the machine's base rate (`A/recipes/PressurizedReactionRecipe.java:93-95`) |
| `secondary_output` + `secondary_chance` | `sawing` | chance item and its probability |
| `energy_multiplier` (see `A/recipes/ElectrolysisRecipe.java:53`) | `separating` | int ≥ 1 |

Item ingredients are NeoForge `SizedIngredient` JSON, so they carry the standard shapes seen in the data:
`"minecraft:clay"`, `"#c:dusts/wood"`, `{"neoforge:ingredient_type":"neoforge:difference","base":…,"subtracted":…}`
(`D/painting/carpet/light_gray.json`), `{"neoforge:ingredient_type":"neoforge:intersection","children":[…]}`.

`mekanism:smelting` has no data of its own: `MekanismRecipeType.getRecipesUncached` (`M/recipe/MekanismRecipeType.java:340-356`)
appends every vanilla `minecraft:smelting` recipe to the smelting type, unwrapping plain `SmeltingRecipe`s into a
`BasicSmeltingRecipe` with the same ingredient, output and experience (`M/recipe/WrappedSmelterRecipe.java:30-45`).
The port does not need that synthesis at all: the engine already lists `minecraft:smelting` with typed
ingredients, results, `experience` and `cooking_time` (`V/item/crafting.rs:146-169`).

---

## 2. Ingredient and output model

### 2.1 Mekanism's three ingredient kinds

All three implement `InputIngredient` (`A/recipes/ingredients/InputIngredient.java:10-38`): `test(stack)`,
`testType(type)`, `getMatchingInstance(stack)`, `getNeededAmount(type)`, `hasNoMatchingInstances()`,
`logMissingTags()`, `display()`.

| Kind | Class | Backing | Amount |
|---|---|---|---|
| Item | `ItemStackIngredient` (`:31-137`), a wrapper over NeoForge `SizedIngredient` | a vanilla `Ingredient`: item, `#tag`, list, or a custom kind (compound, intersection, difference, data-component) | `count` |
| Fluid | `FluidStackIngredient` (`:22`) over `SizedFluidIngredient` and NeoForge `FluidIngredient` | fluid, `#tag`, list, `neoforge:compound`/`intersection`/`difference` | `amount` (mB) |
| Chemical | `ChemicalStackIngredient` (`:52`) = `ChemicalIngredient` + `amount` | Mekanism's own sealed `ChemicalIngredient` (`A/recipes/ingredients/chemical/ChemicalIngredient.java:20`): `SimpleChemicalIngredient` (a `HolderSet`, i.e. one chemical or a `#tag`), `Compound` (union), `Intersection`, `Difference`, `CustomDisplay` | `amount` (chemical units) |

Chemical ingredients are *not* Minecraft `Ingredient`s: they have their own registered type codecs
(`M/registries/MekanismChemicalIngredientTypes.java:20-25`: `single`, `compound`, `difference`, `intersection`,
`custom_display`) and their own JSON: `{"ingredient": "mekanism:hydrogen", "amount": 250}` or
`{"ingredient": {"type":"mekanism:compound","ingredients":[…]}, "amount": 500}`
(`A/recipes/ingredients/ChemicalStackIngredient.java:33-50`). They can be expanded exhaustively, because chemicals
carry no components (`ChemicalIngredient.generateChemicals`, `:57-59`), which is what lets Mekanism key its cache
by chemical.

### 2.2 Outputs

Outputs are templates, not assembled stacks: `ItemStackTemplate`, `ChemicalStackTemplate`, `FluidStackTemplate`
(the `26.3` template type), plus `int` for energy (`A/recipes/ItemStackToEnergyRecipe.java:42-46`) and one
composite type per recipe family:

| Composite | Where | Members |
|---|---|---|
| `SawmillRecipe.ChanceOutput` | `A/recipes/SawmillRecipe.java:87-111` | main output, max secondary, rolled secondary, `nextSecondaryOutput()` (a new draw per operation) |
| `ElectrolysisRecipe.ElectrolysisRecipeOutput` | `A/recipes/ElectrolysisRecipe.java:80-103` | `left`, `right` chemicals |
| `PressurizedReactionRecipe.PressurizedReactionRecipeOutput` | `A/recipes/PressurizedReactionRecipe.java:160-238` | optional item + optional chemical, at least one |
| `ItemStackToFluidOptionalItemRecipe.FluidOptionalItemOutput` | `A/recipes/ItemStackToFluidOptionalItemRecipe.java:42-66` | fluid + optional item |

Every recipe computes its output from the concrete inputs (`getOutput(input)`), so an addon can make an
input-dependent result. Mekanism itself ignores the argument.

### 2.3 On `mod_api`

Sunrise already has everything except chemicals, which the API explicitly expects a mod to define
(`BOOK/concepts/capabilities/own-capability.md`).

| Mekanism concept | Sunrise type | Notes |
|---|---|---|
| item ingredient | `Ingredient` (`V/item/crafting.rs:38-54`): `items: HashSet<String>`, `order: Vec<String>`, `children: Option<(Shape, Vec<Ingredient>)>`, `rule: Option<IngredientRule>`, `custom`, `display` | parsed once from JSON at load; `test(&self, host, stack)` at `:123` dispatches the game's own matcher and the `ingredient_test` hook |
| item ingredient shapes | `Shape::{Compound, Intersection, Difference, CustomDisplay}` (`:70-79`) and `IngredientRule::Components{patch, removed, strict}` (`:58-65`) | the NeoForge shapes seen in the data are all represented |
| item count | `Ingredient` has *no* count: the amount is the recipe's own field | keep Mekanism's `count` in the port's own ingredient struct, as Mekanism does with `SizedIngredient` |
| item output | `ItemStack` (`V/item/item_stack.rs:60-66`) with `item()`, `count()`, `components()` (`:346`), `damage()` | `components().as_nbt()` (`:29-31`) is the patch to index on |
| fluid ingredient | `FluidIngredient` (`V/block/fluid_capability.rs:123-190`) and `SizedFluidIngredient` (`:201-225`) | `from_json(json, &dyn DataLoadContext)` only (`:131`, `:212`); see `## recipes` in gaps.md |
| fluid output / stack | `FluidStack` (`:18`) | `key(): Option<FluidKey>`, `amount: u32`, optional components |
| chemical | **the port defines it**: `Chemical` table, `ChemicalStack{id, amount}`, `ChemicalResource`, `CHEMICALS: CapabilityKey<dyn ResourceHandler<ChemicalResource>>` (`CapabilityKey::new`, `V/item/capability.rs:17-26`) | the pattern is the book's own example, `BOOK/concepts/capabilities/own-capability.md` |
| chemical ingredient | the port's own enum, mirroring `ChemicalIngredient` | JSON is Mekanism's, so the parser is the port's |
| item/fluid capability | `ITEMS` (`V/item/capability.rs:96`), `FLUIDS` (`V/block/fluid_capability.rs:237`) | what a machine exposes to pipes |
| energy | `ENERGY` + `EnergyHandler` (`V/item/energy_capability.rs:12-27`), `u32` amounts | see `## map` in gaps.md (Mekanism keeps `long` amounts) |

Concretely, the port's chemical model (one module, `mekanism/src/chemical/mod.rs`):

```rust
/// One entry of the mod's chemical table (`mekanism:hydrogen`, `mekanism:dirty_osmium`, …).
pub struct ChemicalId(u16);                     // slot into the port's static table
pub struct Chemical { pub id: &'static str, pub tint: u32, pub light: u8, pub kind: ChemicalKind }

#[derive(Clone, PartialEq)] pub struct ChemicalStack { pub chemical: ChemicalId, pub amount: u32 }

/// The resource half of `ResourceHandler`: identity only, amount kept by the handler.
#[derive(Clone, PartialEq)] pub struct ChemicalResource(ChemicalId);
impl StackedResource for ChemicalResource {}    // V/content/attached_storage.rs:21

pub const CHEMICALS: CapabilityKey<dyn ResourceHandler<ChemicalResource>> =
    CapabilityKey::new("mekanism:chemicals");
```

`StackedResource` is what makes `AttachedStacks<ChemicalResource>` (`V/content/attached_storage.rs:45-200`,
codec written by the port like `FLUID_STACKS` at `:317`) usable as a tank for holders without a block entity.
Tank state for machines stays in the block entity's saved compound (§3.6), not in an attachment.

The parallel with the game's own two resources is deliberate: a capability handler is
`ResourceHandler<ItemResource>` or `ResourceHandler<FluidResource>` (`ItemResource::of(&ItemStack)`,
`V/content/resource.rs:148`; `FluidResource::of(&FluidStack)`, `V/block/fluid_capability.rs:72`), the bare
identity with no amount, and the amount is the handler's (`ITEMS`
at `V/item/capability.rs:96`, `FLUIDS` at `V/block/fluid_capability.rs:237`). `ChemicalResource(ChemicalId)` is
the third row of the same table, which is why the port's tanks, pipes and recipe handlers can share one shape.

Chemical ingredients in Rust:

```rust
pub enum ChemicalIngredient {
    Simple(Vec<ChemicalId>),                  // one chemical or a resolved tag
    Compound(Vec<ChemicalIngredient>),        // any child
    Intersection(Vec<ChemicalIngredient>),    // all children
    Difference(Box<ChemicalIngredient>, Box<ChemicalIngredient>),
}
pub struct ChemicalStackIngredient { pub ingredient: ChemicalIngredient, pub amount: u32 }

impl ChemicalStackIngredient {
    pub fn test(&self, stack: &ChemicalStack) -> bool {  // A/recipes/ingredients/ChemicalStackIngredient.java:93
        stack.amount >= self.amount && self.ingredient.matches(stack.chemical)
    }
    pub fn needed(&self, r: ChemicalId) -> u32 { if self.ingredient.matches(r) { self.amount } else { 0 } }
}
```

Chemical tags (`#mekanism:bio`, `#mekanism:water_vapor`, `#mekanism:colorable/*`) have no engine tag kind:
the port resolves them from its own compile-time table at load (gaps.md `## recipes`).

---

## 3. Rust module design

### 3.1 Layout

```
mekanism/src/
  recipe/
    mod.rs        type ids, the registration block, the published tables
    json.rs       the port's JSON readers (Mekanism's field names)
    ingredient.rs ChemicalStackIngredient + item/fluid adapters
    output.rs     ItemStackTemplate/ChemicalStackTemplate/FluidStackTemplate/ChanceOutput/energy
    kind.rs       one `impl RecipeKind` per type (the 27 rows of §1.1)
    table.rs      RecipeSet<T>: Arc<[R]> + index + generation
    index.rs      InputIndex: by ItemKey / (ItemKey, component patch) / FluidKey / ChemicalId
    cache.rs      CachedRecipe: select → calculate → consume/produce, with OperationTracker
    machine.rs    MachineSpec glue: where a machine's slots, tanks and energy live
  machine/        block entities and their parts (one file per machine family)
```

Nothing in `recipe/` reaches game internals: only `mod_api` names (`V/…` above).

### 3.2 Core types

```rust
/// A loaded recipe of one type, with the machine-facing contract Mekanism's
/// `MekanismRecipe` + `SingleInputRecipe`/`TwoInputMekRecipe` give (A/recipes/MekanismRecipe.java:14,
/// A/recipes/SingleInputRecipe.java:33, A/recipes/TwoInputMekRecipe.java:17).
pub trait Recipe: Send + Sync {
    fn id(&self) -> &str;                       // "mekanism:enriching/clay_ball"
    fn type_id(&self) -> &'static str;          // "mekanism:enriching"
    fn experience(&self) -> f32;                // A/recipes/MekanismRecipe.java:76
    fn book(&self) -> (&str, &str);             // (group, category), A/recipes/MekanismRecipe.java:42-49
    fn keys(&self, out: &mut RecipeKeys);       // what to index this recipe under
}

pub struct RecipeKeys { pub slots: [SlotKeys; 3] }   // one per input position, in recipe order
pub enum SlotKeys {
    Items(Vec<ItemKey>),                        // simple ingredients: the candidate set
    ItemsWithPatch(Vec<(ItemKey, PatchHash)>),  // component-exact ingredients
    Fluid(Vec<FluidKey>),
    Chemical(Vec<ChemicalId>),
    Complex,                                    // custom/inexact: matched every tick
}
```

Per type the port writes one `RecipeKind` (a `&'static dyn` resolved once at registration, never a string match
per tick):

```rust
pub struct ItemToItem { pub input: SizedItem, pub output: ItemStack, pub experience: f32 }  // crushing/enriching/smelting

impl Recipe for ItemToItem { … }

/// The typed view a cached recipe needs: Mekanism's `recipe::getInput`, `::getOutput`.
pub trait OneInput<R>: Recipe { type In; type Out;
    fn input(&self) -> &Ingredient<Self::In>;
    fn output(&self, host: &dyn Host, at: &Self::In) -> Self::Out;   // A/recipes/SingleInputRecipe.java:74
}
```

`ItemToItem` is one struct shared by `crushing`, `enriching` and `smelting` (`type_id` is the only difference),
exactly as Mekanism shares `ItemStackToItemStackRecipe` (`A/recipes/ItemStackToItemStackRecipe.java:21`). The
other families are shared the same way (§1.1 groups 13/14/15/22/23 into one struct; 4 and 21 into one; 1/2/3
into one).

### 3.3 Registration

```rust
const TYPES: &[(&str, &str)] = &[        // (type id, serializer id): the same path in Mekanism
    ("mekanism:crushing", "mekanism:crushing"), … 27 rows …
];

fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
    for (ty, ser) in TYPES {
        r.register_recipe_type(ty);                          // V/parts/crafting_recipes.rs:224
        r.register_raw_recipe_serializer(ser, ty);           // V/parts/recipe_serializers.rs:72
    }
    let book = r.recipe_book_type("mekanism:machines").unwrap();   // BOOK/concepts/recipe-book-types.md
    …
}
```

- `register_recipe_type` declares the type id; `register_raw_recipe_serializer` declares the serializer and, via
  `register_read_only_recipe_serializer` (`V/parts/recipe_serializers.rs:60`), maps it to that type. The engine
  publishes the file's JSON as `Recipe::json` and never tries to match it
  (`BOOK/crafting-recipe-kinds.md`, "For a machine whose recipes the mod reads itself").
- Both registrations are mandatory: an unregistered serializer refuses the **whole** recipe load naming the file,
  and an unregistered type is not listed (`BOOK/crafting-recipe-kinds.md`).
- A port that wants load-time validation can implement `RecipeSerializer` (`V/parts/recipe_serializers.rs:5-20`)
  itself instead of `Raw`: `decode(&self, json) -> Result<Value, String>`. `decode` sees no `Host`, so it can
  validate structure and numbers but not resolve items, fluids or chemicals; resolution stays in §3.5.
- Recipe book categories, one per machine screen that has a book (Mekanism registers one set per type,
  `M/registries/MekanismRecipeBookCategories.java`): `Hooks::recipe_book_categories`
  (`H/recipe_book_categories.rs:15`) pushes `RecipeBookCategory` values (`V/item/recipe_book.rs:28-50`) whose
  `displays` are built from `recipes_of_type`.

### 3.4 Reading the JSON

Two stages, because `decode` has no `Host` (see above) and `Host::recipe_ingredient` needs a world:

1. **`decode`** (load): `serde_json` into `RecipeJson` — the port's mirror of the fields in §1.3, with Mekanism's
   own defaults (`experience` 0, `count` 1, `amount` required, `per_tick_usage` false,
   `secondary_chance` 0 with a sanity check like `A/recipes/basic/BasicSawmillRecipe.java:53-70`). It returns a
   `Value` (the JSON text) plus a refusal reason when a number or shape is wrong. No registry access, so it is
   identical on native and wasm.
2. **`publish`** (after the data load, §3.7): for each `Recipe` from `recipes_of_type`:
   - items: `host.recipe_ingredient(&value["input"].to_string())` (`V/host/recipes.rs:41`) and
     `host.recipe_result(…)` (`:50`), exactly as `BOOK/how-to/items/reload-stable-recipes.md`'s example does;
   - fluids: the port's own reader over `host.fluid_key(id)` (`V/host/block_states.rs:14`),
     `host.tags().key(&id)` (`V/world/tags.rs:27`) + `host.tags().fluids(tag)` (`:54`) for `#tag`, and
     `host.fluid_in_tag` (`V/host/tags.rs:40`) for a membership test — the same three shapes
     `FluidIngredient::from_json` accepts, rebuilt without a `DataLoadContext` (gaps.md `## recipes`);
   - chemicals: the port's `ChemicalIngredient` parser (`mekanism:chemical` ids, `mekanism:compound` /
     `intersection` / `difference` / `custom_display` types) against the port's chemical table and tag table;
   - counts: `count`/`amount` are the recipe's, not the ingredient's, so they are kept beside the parsed
     `Ingredient`.

Anything malformed is skipped in file order with the file and reason logged, which is what
`reload-stable-recipes.md` prescribes; the recipes the port cannot represent do not take the load down.

### 3.5 The lookup index (Mekanism's speed, kept)

Mekanism builds one cache per type at first use, from the type's recipes, keyed by the *type* of each input
(`M/recipe/lookup/cache/SingleInputRecipeCache.java:20-40`, `DoubleInputRecipeCache`, `TripleInputRecipeCache`,
`EitherSideInputRecipeCache`, `RotaryInputRecipeCache`; registry in `M/recipe/lookup/cache/InputRecipeCache.java:26-93`).
Its primitive is `BaseInputCache` (`M/recipe/lookup/cache/type/BaseInputCache.java:17-80`): a `HashMap<KEY,
List<RecipeHolder>>`, plus `ComponentSensitiveInputCache` (`:28-122`) adding a
`ResourceKey → DataComponentMap → List` map for exact-component ingredients, plus a `complexRecipes` set for
ingredients that could not be mapped, which is scanned only when the map misses.

The port keeps that shape exactly, with the port's key types:

```rust
pub struct InputIndex<R> {
    simple:    HashMap<Key, SmallVec<[u32; 1]>>,          // Key = ItemKey | FluidKey | ChemicalId
    patched:   HashMap<(ItemKey, PatchHash), SmallVec<[u32; 1]>>,   // Item resource + exact components
    complex:   Vec<u32>,                                  // scanned on miss only
}

impl<R: Recipe> RecipeSet<R> {
    pub fn candidates<'a>(&'a self, key: &Key) -> impl Iterator<Item = &'a R> + 'a  // simple + patched
    pub fn complex(&self) -> impl Iterator<Item = &'a R> + 'a
}
```

Per-type instantiation mirrors Mekanism's eight cache classes:

| Mekanism cache | Port index | Used by |
|---|---|---|
| `SingleInputRecipeCache::SingleItem` | `InputIndex<ItemKey + patch>` | crushing, enriching, smelting, sawing, liquification, energy_conversion, chemical_conversion, oxidizing, pigment_extracting |
| `…::SingleFluid` | `InputIndex<FluidKey>` | separating, evaporating |
| `…::SingleChemical` | `InputIndex<ChemicalId>` | activating, centrifuging, crystallizing |
| `DoubleInputRecipeCache::ItemChemical` | `InputIndex` of two slots, primary item | compressing, purifying, injecting, metallurgic_infusing, painting, dissolution, nucleosynthesizing |
| `…::FluidChemical` | two slots, primary fluid | washing |
| `…::DoubleItem` | two item slots (`DoubleSameInputRecipeCache`) | combining |
| `EitherSideInputRecipeCache::EitherSideChemical` | one chemical index, both slots matched against it, order-insensitive | chemical_infusing, pigment_mixing |
| `TripleInputRecipeCache::ItemFluidChemical` | three slots | reaction |
| `RotaryInputRecipeCache` | fluid index + chemical index, one recipe in both | rotary |

Index construction (`initCache`) walks each recipe's `RecipeKeys` (§3.2) and files it under every key the
ingredient's **candidate set** names (`Ingredient::items`, `V/item/crafting.rs:40`, which the loader fills with
the resolved members of a `#tag`), so a tag ingredient is indexed per member and a lookup is one hash probe.
Shapes follow Mekanism's `ItemInputCache.mapIngredient` (`M/recipe/lookup/cache/type/ItemInputCache.java:22-62`):
`Shape::Compound` files each child (some may be simple), `Intersection` and `Difference` cannot be filed safely
and go to `complex`; component-exact ingredients (`IngredientRule::Components{strict: true}`) go into `patched`
under `(item, patch hash)`; `strict: false`, `custom` and `display`-only ingredients go into `complex`. On a miss,
`complex` is scanned with `Ingredient::test`; on a hit, the candidate list is tested in file order (Mekanism
returns the **first** match: `SingleInputRecipeCache.findFirstRecipe`, `:57-75`).

Two invariants worth stating because Mekanism relies on them:

- **Match, then count.** `BaseInputCache` lookups ignore amounts; the amount test happens in `recipe.test`
  (`ChemicalStackIngredient.test`, `:93-95`) or in the input handler's `getRecipeInput`
  (`A/recipes/inputs/InputResourceHandler.java:47-54`). The port does the same, so a partial stack still finds the
  recipe and then reports "not enough input".
- **Size checks never gate the index.** A machine with 1 of an item sees the recipe; the operation count comes out
  zero with a `NOT_ENOUGH_INPUT` error instead of "no recipe", which is what the machine's error display needs
  (`RecipeCacheLookupMonitor`, `M/recipe/lookup/monitor/RecipeCacheLookupMonitor.java:97-116`).

### 3.6 Running a recipe each tick, through transactions

Mekanism's machinery: the block entity owns a `CachedRecipe` per input slot
(`TileEntityRecipeMachine.recipeCacheLookupMonitor`, `M/tile/prefab/TileEntityRecipeMachine.java:51-59`), the
monitor picks and caches the recipe (`ICachedRecipeHolder.getUpdatedCache`,
`A/recipes/cache/ICachedRecipeHolder.java:18-60`), and `CachedRecipe.process`
(`A/recipes/cache/CachedRecipe.java:251-330`) runs one tick inside a NeoForge `Transaction`: compute how many
operations fit (`OperationTracker`, `:442-480`), spend energy, either finish (inputs → outputs, `finishProcessing`)
or use per-tick resources, commit; on a mismatch reset progress.

The port keeps the algorithm and the state machine, and maps the transaction onto Sunrise's:

- **The machine's own storage is the tick payload.** `block_entity_tick` (`H/block_entity_tick.rs:31`) hands the
  Part a mutable `event.entity` whose fields are `nbt`, `items` and `data`
  (`ModBlockEntityFields`, `V/item/containers.rs:29-33`); `event.pos` names the position. Mekanism's slots,
  tanks and energy buffer become exactly that: slots in `items` (a `ModContainer` of `V/item/containers.rs:235`
  declares them to the game), fluid tanks in `nbt["fluids"]` (the game's own layout:
  `GAME/game/blocks/machines/native_fluids.rs:131-176`), energy in `nbt["energy"]` (int;
  `GAME/game/blocks/machines/native_energy.rs:14-20`), chemical tanks in `nbt["chemical_tanks"]` in the same
  `{Chemical, Amount}` shape. The payload applies atomically when the callback returns
  (`BlockEntityTickReply`, `V/block/types.rs:26-34`), and `Unchanged` rolls this Part's edits back to its start
  (`V/block/types.rs:100-107`), so consume-and-produce is one commit without opening a transaction at all.
  This is also *required*, not just convenient: the capability lookups refuse the ticking entity
  ("the block entity is out of the world while it ticks"; `GAME/game/blocks/machines/native_energy.rs:44-96`,
  `native_fluids.rs:180-200`), so a machine cannot read its own buffer through `ENERGY`/`FLUIDS` during its tick.
- **Transactions are for other holders.** A machine that pushes output into a neighbour, or answers a capability
  write, uses `host.transaction(|host, tx| …)` (`V/item/transaction.rs:144-157`): `Ok` commits, `Err` aborts and
  restores. Simulation is a nested transaction whose closure returns `Err` after recording the moved amount
  (Mekanism's `tracker.openSimulation`, `A/recipes/cache/CachedRecipe.java:532-539`); the outer closure sees the
  captured number.
- **Never mix a transaction with the payload for this entity.** A transaction's before-image for a block entity is
  its stored state, while the payload is applied afterwards; a capability write to the machine's own chunk
  journaled inside the callback would be overwritten by the payload apply. The port's rule: this machine's fields
  are written on the payload, every other holder inside the transaction.

Tick outline (one function per machine family, the generic part in `cache.rs`):

```rust
fn machine_tick(ctx: &mut MachineTick<'_>, spec: &MachineSpec, table: &RecipeTable) {
    // 1. Read the machine's state from the payload alone (no host crossing).
    let input = spec.inputs(ctx);               // item/fluid/chemical keys + counts, energy amount

    // 2. Pick the recipe: a cheap fingerprint first, the index only when it changed.
    let fingerprint = input.fingerprint();      // (keys, counts, patch hashes, slot count)
    let mut cache = Cache::load(ctx.nbt);       // {recipe, no_recipe, ticks, fingerprint, generation}
    if cache.fingerprint != fingerprint || cache.generation != table.generation {
        cache.select(table, &input, spec);      // index -> candidates -> first match; a miss sets no_recipe
        cache.fingerprint = fingerprint;
    }
    let Some(recipe) = cache.recipe(table) else { ctx.set_state(Idle); return };

    // 3. Operations this tick, as CachedRecipe.calculateOperationsThisTick does it.
    let ops = spec.baseline_ops(ctx)            // factory parallel slots, speed upgrades
        .min(spec.energy_ops(ctx, recipe))      // floor(stored / cost), CachedRecipe.java:375-420
        .min(spec.input_ops(ctx, recipe))       // A/recipes/inputs/InputResourceHandler.java:71-98
        .min(spec.output_room(ctx, recipe));    // OutputHelper.calculateOperationsCanSupport

    if ops > 0 {
        spec.spend_energy(ctx, recipe, ops);    // charged per operation, before anything finishes
        if cache.ticks + 1 >= spec.ticks_required(ctx) {
            if spec.finish(ctx, recipe, ops) {
                cache.ticks = 0;                // inputs consumed, outputs written, experience awarded
            }
        } else if spec.advance_tick(ctx, recipe, ops) {
            cache.ticks += 1;                   // per_tick_usage chemical drained; a plain recipe just ticks
        }
    } else if !spec.inputs_match(ctx, recipe) {
        cache.ticks = 0;                        // mismatchedRecipe / resetProgress: the inputs are gone
    }
    // Blocked for energy or output space: progress stays (a pause, not a reset). Only an operation
    // count below zero resets it, as CachedRecipe.process does at :316-321; mismatchedRecipe (:565)
    // and resetProgress (:574) are the two ways the tracker reports that.
    ctx.store(cache);                           // nbt + data[progress] for the menu
}
```

Correspondences worth keeping, because the machines' error lamps and the GUI depend on them:

| Mekanism | Port |
|---|---|
| `CachedRecipe.OperationTracker.RecipeError` (`:599-627`) | the port's `RecipeError` enum: `NotEnoughEnergy`, `NotEnoughInput`, `NotEnoughSecondaryInput`, `NotEnoughLeftInput`, `NotEnoughRightInput`, `NotEnoughOutputSpace`, `InputDoesntProduceOutput`, `NotEnoughEnergyReducedRate` |
| `setErrorsChanged` → `TileEntityRecipeMachine.trackedErrors` (`:185-192`) | bit set in `data` slots, read by the machine's menu and screens |
| `savedOperatingTicks` / `loadSavedOperatingTicks` (`A/recipes/cache/CachedRecipe.java:244-249`) | `cache.ticks` in `nbt` |
| `hasNoRecipe` short circuit (`ICachedRecipeHolder.java:31-42`) | `cache.no_recipe`, cleared when the fingerprint changes |
| `recheckAllErrors` cadence, `RECIPE_CHECK_FREQUENCY = 100` (`M/tile/prefab/TileEntityRecipeMachine.java:46`) | countdown in `nbt`; when it elapses, do the full error pass instead of the short circuit |
| factory caches, one per input slot (`TileEntityFactory.getCachedRecipe`, `M/tile/factory/TileEntityFactory.java:337-350`) | `Vec<Cache>` of length `spec.parallel_inputs`, each with its own fingerprint and index |
| `ItemStackConstantChemicalToObjectCachedRecipe` (`:21-187`), Mekanism's "spread a fixed chemical over the recipe's ticks" | the port's `ConstantChemical` cache: `chemical_used_so_far` in `nbt`, `use = (base_total - used) / (ticks_required - ticks)` (`:160-171`) |

Chance outputs use an **independent** stream, as Mekanism does with its own `RandomSource.create()`
(`A/recipes/SawmillRecipe.java:36`): a `LegacyRandomSource` (`V/world/random.rs:54-61`) kept by the port, *not*
`host.level_random` (`V/host/level_ticking.rs:52`), so the world's draw order is untouched.
Mekanism's `nextSecondaryOutput()` per operation (`A/recipes/SawmillRecipe.java:103-110`) becomes one `next_double`
per operation, in the same order.

### 3.7 Loads, reloads, and what reaches a client

| Moment | What the port does | API |
|---|---|---|
| server startup | clear the published tables (`server_about_to_start`) | `Hooks::server_about_to_start` |
| first world open and every `/reload` | rebuild every `RecipeSet` from `recipes_of_type`, then swap under one lock; empty results replace old ones | `Hooks::tags_updated` (`H/tags_updated.rs:28`) + `Host::recipes_of_type` (`V/host/recipes.rs:31`) |
| server stopped | clear again | `Hooks::server_stopped` |
| player joins / after reload | ask the server to send the port's types to that player's Sunrise client | `Hooks::datapack_sync(player, &mut types)` (`H/datapack_sync.rs:20`) |
| client | its copy of the types arrives; `recipes_received` says so; `recipes_of_type` then returns the server's | `H/recipes_received.rs:20`, `V/host/recipes.rs:31` |

Why this shape: `tags_updated` is the documented "after the recipes and tags have been published" boundary
(`BOOK/how-to/items/reload-stable-recipes.md`, "Publish after the final server data"), and `recipes_of_type`
is the only way to read a mod-owned type (the engine's matcher refuses mod types with
`RecipeLookupError::NotMatchable`, `V/host/level_datapacks.rs:41-58`). A failed reload does not fire
`tags_updated`, so the previous table stays in force; that is the port's reload policy for free.

**Recipe viewer.** The engine draws the pages: `panel_recipes(mod_id, Option<RecipePage>)`
(`V/host/recipes.rs:126`) over `RecipePage`/`RecipeView`/`RecipeResult`/`RecipeLayout`
(`V/client/recipe_page.rs:24-160`). The port converts its own recipes to pages on the client, from the client's
table: `RecipeLayout::Grid` plus the view's `width`/`height` for the item+item machines, `Single` where one slot
suffices, and fluid wells for `washing`/`evaporating`/`separator`/`reaction`. Chemical amounts have no slot kind
(gaps.md `## recipes`).
The mod's own machine screens show the same pages beside the machine through the ordinary screen API, which is
how Mekanism's integrated viewer works (`M/client/recipe_viewer/`, one `RecipeViewerRecipeType` per type, e.g.
`M/tile/machine/TileEntityEnrichmentChamber.java:30-32`).

**Recipe book.** `Hooks::recipe_book_categories` (`H/recipe_book_categories.rs:15`) with
`RecipeBookCategory` (`V/item/recipe_book.rs:28-50`) per machine menu: `recipe_type` is the port's type,
`icon`/`secondary_icon` the machine and its upgrade, `book` the `recipe_book_type` registered at startup
(`BOOK/concepts/recipe-book-types.md`), `displays` one `RecipeBookDisplayEntry` per recipe with a
`RecipeBookDisplay::{Shapeless, Custom{slots, result, station}}` built from `Recipe::json`. Placement is the
port's job (`RecipeBookDisplayEntry::placement`), as in `BOOK/how-to/items/recipe-book-categories.md`.
Each machine menu is bound with `menu_recipe_book(menu, book, type, RecipeBookLayout::Mod, screen)`
(`V/parts/menus.rs:51-58`, `V/item/recipe_book_layout.rs:30`), and answers the click in
`Hooks::recipe_book_place` (`H/recipe_book_place.rs:36`) with `ServerHost::place_recipe_in_grid`
(`V/host/recipes.rs:82-99`), which is vanilla's `ServerPlaceRecipe` for the mod's own ghost slots — Mekanism's
`RecipeBookHandler` equivalent (`M/client/recipe_viewer/GhostIngredientHandler.java`).

### 3.8 Cost

- Index build: one hash insert per ingredient member per recipe, once per load. `D/` has 1 968 files; the
  biggest single key set (`pigment_extracting`'s 275 files, mostly tags) is a few thousand inserts.
- Per tick, per machine: one fingerprint compare (a small struct of keys/counts), and on a change one hash probe
  plus the candidate list; no allocation, no `Host` call, no string formatting. `RecipeSet` is `Arc`-shared, so
  a tick only borrows it.
- The payload edits are plain `Compound`/`Vec` writes; one chunk dirty mark per changed tick.
- The one expensive path is a `complex` miss (`Ingredient::test` per recipe), and it is bounded by the number of
  recipes of that type with custom or inexact ingredients — in `D/`, only the `neoforge:difference`/`intersection`
  painting and pigment recipes.

---

## 4. Gaps

The five rows are in [gaps.md](gaps.md) `## recipes`; each is one paragraph there and one line here.

**Blocking for the recipe layer (in the order they will bite):**

1. **A chemical slot and well in a recipe page.** `RecipeView` has item slots and fluid wells only
   (`V/client/recipe_page.rs:114-160`), while Mekanism's viewer shows the chemical amount beside every machine
   page (`A/recipes/display/recipe/`, e.g. `ChemicalInfusingRecipeDisplay`). Until the API grows a chemical well,
   the port's pages show chemicals as item icons with the amount in the `note` line and the machine's own screens
   draw the rest.
2. **Registry entries from code.** Chemicals, pigments, slurries, upgrades and robit skins are code-registered
   datapack-registry entries (`M/registries/MekanismDatapackRegistries.java:164-197`); Sunrise's
   `declare_datapack_registry` (`V/parts/datapack_registries.rs:57-66`) reads entries from JSON files only. The
   port's workaround is a build-time generated JSON set for `mekanism:chemical` — one file per chemical, no
   hand-editing, and the Rust table stays the source of truth.
3. **No host-side fluid ingredient parser.** `FluidIngredient::from_json` needs a `&dyn DataLoadContext`
   (`V/block/fluid_capability.rs:131`), which exists only inside data-load hooks (`V/world/phase.rs:714-750`), and
   the reload-stable cache is built in `tags_updated`. The port does what `BOOK/how-to/items/fluid-ingredients.md`
   describes by hand: `host.fluid_key` for a name, `Tags::key` + `Tags::fluids` for a `#tag`, `fluid_in_tag` for a
   membership test. Correct, but every fluid ingredient in the mod re-implements it.

**Blocking for the recipe book and for machines:**

4. **Tags for a mod's own registry.** `Tags` (`V/world/tags.rs:24-70`) covers items, fluids and blocks.
   Mekanism's chemical ingredients are mostly tags (`#mekanism:bio`, `#mekanism:water_vapor`,
   `#mekanism:colorable/*` — `D/metallurgic_infusing/clay_to_slime_block.json`), so the port keeps a chemical-tag
   table in Rust. A data pack that wants to add a chemical to `#mekanism:bio` cannot.
5. **A book category over `minecraft:smelting`.** `RecipeBookCategory::recipe_type` must be outside `minecraft:`
   and present in the table (`V/item/recipe_book.rs:31-32`), so the Energized Smelter's own book tab cannot list
   the 24 vanilla smelting recipes it runs (Mekanism copies them into its own type and shows them,
   `M/recipe/MekanismRecipeType.java:342-354`). Processing is unaffected: the smelter reads
   `minecraft:smelting` directly, which is exactly what Mekanism's wrapper produces.

**Recorded, not blocking:** the engine's refusal to match a mod-owned type (`NotMatchable`) is the design the book
documents, and the tick payload already gives a machine its own storage; both are written up in `gaps.md`
`## recipes` so the next reader does not re-derive them. `long` amounts are the storage row in `## map`: they do
not change the recipe layer (recipe amounts are `int` in the data), but every machine buffer and
`energy_conversion` output sits on them.
