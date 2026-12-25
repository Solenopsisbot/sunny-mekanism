# Carry-over: Mekanism's assets and data

Mekanism 10.8.0 on its `26.3` branch (`mekanism-src/`) already targets Minecraft 26.3, so this carry is a
copy, not an upgrade: no pack-format bump, no `items/` move, no recipe-shape change. What needs deciding is
which files Sunrise reads today, which need Rust code in the mod first, and which have no counterpart at all.

Everything below was produced by [`tools/carry_over.py`](../tools/carry_over.py) against `mekanism-src` @
`ae01d09a`, and checked against the Sunrise checkout at `sunrise/`. The per-file source of truth is
`mods/carry-report.json` (`mods/carry-report.md` is the same list for reading), both regenerable and gitignored.

## Running it

```sh
python3 tools/carry_over.py             # writes mods/ and both reports
python3 tools/carry_over.py --dry-run    # classify, print the totals, write nothing
```

It is idempotent: the four managed folders of every mod and the two reports are deleted and rebuilt, and two
runs produce a byte-identical tree (verified by sha1 of the whole output). Standard library only.

```
mods/<mod>/assets/ · data/    the content mod's files (what the game loads)
mods/<mod>/needs_code/        valid 26.3 data Sunrise cannot read until the mod has Rust code
mods/<mod>/outside/           a namespace a content mod may not hold, or a kind with no reader
mods/carry-report.json|.md    every path: source module, kind, status, reason, warnings
```

The mods are `mekanism`, `mekanism_generators`, `mekanism_tools`, `mekanism_additions`. Mekanism's resource
namespaces are `mekanism`, `mekanismgenerators`, `mekanismtools`, `mekanismadditions`, so **each mod's
`sunrise-mod.toml` must list its Java namespace** (`namespaces = ["mekanism"]`, …): the file namespace is what
the package fence checks (`sunrise/crates/sunrise-mod-package/src/content.rs:77`), and the
Sunrise id differs from it in three of the four.

Files are routed by **namespace**, not by the module that generated them. Mekanism's modules write into each
other's namespaces (`mekanismgenerators` writes `data/mekanism/tags/mekanism/chemical/*`), and a namespace may
be owned by one mod only, so such a file lands in the mod that owns the namespace and the report says
`source_module: mekanism_generators, mod: mekanism`.

Seven paths arrived from two or three modules. Tag files are merged (`values` combined, first-seen order) and
the two `mekanism:supported_modules` data-map files have their `values` merged; both are listed under
`changed` in the report.

## Totals

| | files |
|---|---|
| read from the checkout | 12,967 |
| written to `assets/` or `data/` | 9,635 |
| withheld in `needs_code/` | 3,219 |
| kept in `outside/` | 26 |
| skipped | 79 (25 not resource paths, 54 dead folders) |

| mod | assets | data | needs_code | outside | skipped |
|---|---|---|---|---|---|
| `mekanism` | 2,485 | 3,247 | 2,636 | 12 | 62 |
| `mekanism_generators` | 280 | 124 | 12 | 6 | 3 |
| `mekanism_tools` | 380 | 244 | 42 | 3 | 10 |
| `mekanism_additions` | 766 | 2,109 | 529 | 5 | 4 |

## Counts by kind

| kind | files | reads today | note |
|---|---|---|---|
| blockstates | 500 | yes | `variants`/`multipart` only; no `neoforge:definition_type` |
| block models (JSON) | 740 | 739 | 82 `neoforge:composite` and 11 `neoforge:obj`, both baked natively; 1 custom loader withheld |
| models (`.obj`/`.mtl`) | 35 | yes | read by the `neoforge:obj` loader |
| textures (+`.mcmeta`) | 1,525 | yes | animations are 26.3 format |
| item model definitions | 763 | 709 | 54 use a custom type (below) |
| lang | 328 | 324 | 82 per module; 4 `ry_UA.json` are outside (upper case) |
| sounds | 54 + 3 `sounds.json` | yes | |
| particles | 5 | yes | `assets/<ns>/particles/<name>.json` |
| equipment | 8 | yes | 26.3 equipment assets |
| atlases | 5 | yes | 4 additions under `assets/minecraft/atlases/`; 1 mod atlas (`mekanism:entity/robit`) through `register_texture_atlases` |
| render/ | 4 | yes | plain textures the mod's code opens by path |
| recipes | 3,955 | 967 | 2,988 need a serializer (below) |
| advancements | 3,635 | yes | 18 name a Mekanism trigger (inert until it is registered); 3,522 carry a recipe-unlock reward |
| loot tables | 483 | yes | 481 vanilla kinds; 2 use a Mekanism function |
| item/block/… tags | 642 | 605 | 27 tags of Mekanism's own registries + 10 in other mods' namespaces |
| worldgen | 43 | 0 | 21 configured features, 22 placed features, all custom types |
| biome modifiers | 13 | yes | `neoforge:add_features` |
| structure modifiers | 7 | 0 | custom modifier type; the four NeoForge kinds are read |
| damage types | 6 | yes | synchronized registry, read from mods |
| trim materials | 12 | yes | synchronized registry, read from mods |
| data maps | 9 | 3 | NeoForge's built-in maps read; the mod's own need a registered map |
| datapack registries | 89 + 27 tags | 0 | `mekanism:chemical`, `mekanism:upgrade`, `mekanism:robit_skin` |
| GLSL core shaders | 4 | 0 | Sunrise draws in WGSL |

## What Sunrise reads as it is

- **Assets**: blockstates, block models (vanilla, `neoforge:composite`, `neoforge:obj`), item model definitions
  of `minecraft:` types and `neoforge:fluid_container`, textures, `.mcmeta`, lang, `sounds.json` and its
  `.ogg`s, particle definitions, equipment assets, `assets/minecraft/atlases/` and mod atlases.
- **Data**: recipes of `minecraft:` serializers whose conditions and tags resolve; loot tables of vanilla loot
  kinds; advancements; tags in own namespaces and in `data/{minecraft,c,neoforge}/tags/`; `data/<ns>/worldgen/`
  of vanilla feature types; `data/<ns>/neoforge/biome_modifier/`; the four NeoForge structure-modifier types;
  `data/<ns>/damage_type/` and `data/<ns>/trim_material/` (synchronized registries, read from mods at
  `sunrise/crates/sunrise-sim/src/lan/data.rs:274`); data-map contributions to NeoForge's
  built-in maps in any namespace.

## What needs code in the mod

### Recipe serializers: 3,955 files, 29 types

An unregistered serializer does not skip a recipe: it refuses **the whole recipe load**
(`sunrise/crates/sunrise-sim/src/crafting/mod_kinds.rs:35`,
`sunrise/crates/sunrise-sim/src/crafting/registration_tests.rs:23`). So none of these may ship
until its type exists.

Machine recipes (24 types, 2,887 files): `register_recipe_type` + `register_raw_recipe_serializer`
(`sunrise/crates/sunrise-mod-vocab/src/parts/recipe_serializers.rs:66`,
`sunrise/crates/sunrise-mod-api/src/parts/crafting_recipes.rs:17`), then read them with
`host.recipes_of_type` (`sunrise/crates/sunrise-mod-vocab/src/host/recipes.rs:33`); the file's
JSON arrives as the recipe's own data, so the mod decodes it itself.

| serializer | recipes | | serializer | recipes |
|---|---|---|---|---|
| `mekanism:painting` | 592 | | `mekanism:rotary` | 20 |
| `mekanism:pigment_extracting` | 539 | | `mekanism:pigment_mixing` | 16 |
| `mekanism:sawing` | 496 | | `mekanism:reaction` | 14 |
| `mekanism:enriching` | 403 | | `mekanism:crystallizing` | 10 |
| `mekanism:crushing` | 394 | | `mekanism:washing` | 7 |
| `mekanism:injecting` | 110 | | `mekanism:chemical_infusing` | 5 |
| `mekanism:combining` | 106 | | `mekanism:separating` | 3 |
| `mekanism:metallurgic_infusing` | 39 | | `mekanism:energy_conversion` | 2 |
| `mekanism:purifying` | 28 | | `mekanism:evaporating` | 2 |
| `mekanism:oxidizing` | 25 | | `mekanism:centrifuging` | 2 |
| `mekanism:chemical_conversion` | 24 | | `mekanism:activating` | 2 |
| `mekanism:nucleosynthesizing` | 23 | | `mekanism:compressing` | 2 |
| `mekanism:dissolution` | 23 | | | |

Crafting-table serializers (5 types, 101 files) are `CraftingRecipeKind`s instead
(`sunrise/docs/modding/src/crafting-recipe-kinds.md`):

| serializer | recipes | what it is |
|---|---|---|
| `mekanism:mek_data` | 86 | shaped recipe whose result carries Mekanism's item data (`MekanismShapedRecipe`) |
| `mekanismtools:paxel` | 12 | shaped paxel recipe (`PaxelRecipe`) |
| `mekanism:bin_insert` | 1 | dynamic crafting rule |
| `mekanism:bin_extract` | 1 | dynamic crafting rule |
| `mekanism:clear_configuration` | 1 | dynamic crafting rule |

Mekanism also registers `mekanism:liquification` and `mekanism:wrapped_smelter` in code
(`src/main/java/mekanism/common/registries/MekanismRecipeSerializersInternal.java:122`, `:129`); no carried file
uses them today.

118 recipes carry a `mekanism:mod_version_loaded` condition, a load condition Mekanism registers in code. They
are withheld with their condition; implementing it is `Registrar::register_load_condition`
(`sunrise/crates/sunrise-mod-vocab/src/parts/load_conditions.rs:22`).

### Custom item-model types: 54 files, 55 nodes

Unknown item-model types fail to decode and the item draws the missing model
(`sunrise/crates/sunrise-assets/src/item_model.rs:883`); `neoforge:fluid_container` is the one
NeoForge type the engine owns (`sunrise/crates/sunrise-assets/src/item_model.rs:882`).

| type | files | route |
|---|---|---|
| `neoforge:trimmed_armor` | 24 | expanded by `expand_trimmed_armor` into `minecraft:select` on `minecraft:trim_material` using prepared and carried palettes |
| `mekanismtools:shield` | 12 | `register_special_model_renderer` |
| `mekanism:energy_cube` | 5 | `register_special_model_renderer` |
| `mekanism:fluid_tank` | 5 | `register_special_model_renderer` |
| `mekanism:color_modulation_unit` | 4 | `register_special_model_renderer` |
| `mekanism:component_item` | 2 | `register_item_models` |
| `mekanismgenerators:wind_generator_model` | 1 | `register_special_model_renderer` |
| `mekanism:robit` | 1 | `register_special_model_renderer` |
| `mekanism:qio_drive_item` | 1 | `register_item_models` |

Three further item definitions name a foreign `property` (`mekanism:crafting_formula`, `mekanism:client_radiation`,
`mekanism:config_card`). Foreign properties decode to the closest vanilla behaviour, so those files are carried
and reported with a warning: they draw their `on_false`/fallback until `item_model_property` handles them.

### Worldgen types: 43 files

Every configured feature is `mekanism:ore` (20) or `mekanism:disk` (1), and all 22 placed features use the
`mekanism:disableable` placement modifier, with `mekanism:configurable*` number providers under `count` and
`height_range`. Both kinds are registrable in code — `register_feature_type` and `register_placement_modifier_type`
(`sunrise/crates/sunrise-mod-vocab/src/parts/features.rs:32`, `:48`) — except the number
providers, which have no registration (see [gaps/carry-over.md](gaps/carry-over.md)); they can be rewritten to
vanilla `constant`/`uniform` with Mekanism's config values baked in. Until then the ores do not generate. The 13
`neoforge:add_features` biome modifiers are carried and load; they name features the game does not have, and a
modifier naming an unknown feature is skipped with a warning.

### Datapack registries: 89 entries, 27 tags

`mekanism:chemical` (68 entries: 65 in `mekanism`, 3 in `mekanismgenerators`), `mekanism:robit_skin` (13),
`mekanism:upgrade` (8), plus their tags. The schema can express them: `DatapackFieldKind` has `Dispatch` (a
per-entry `type`), `Record`, `List`, `Map`, `Optional`, `IntProvider` and `BlockStateProvider`
(`sunrise/crates/sunrise-mod-vocab/src/world/datapack_registry.rs:35`, `:104`, `:116`), declared
through `declare_datapack_registry`
(`sunrise/crates/sunrise-mod-api/src/parts/datapack_registries.rs:70`). What is missing is the
declaration and the mod's reader, not the API; the files are already at the documented layout
(`data/mekanism/mekanism/chemical/<name>.json` = registry `mekanism:chemical`, entry `mekanism:<name>`).

### Data maps: 6 files

`mekanism:supported_modules` (items, two merged files) and `mekanism:mekasuit_absorption` (damage types) need a
`DataMap` registered through `data_map_types`; `mekanism:chemical/chemical_attribute_*` sit on a registry that
does not exist yet. NeoForge's own maps are read (`neoforge:flammable`, `parrot_imitations`,
`vibration_frequencies` at `sunrise/crates/sunrise-mod-vocab/src/parts/data_maps.rs:92`), and
the fence admits a mod's contributions to them in any namespace
(`sunrise/crates/sunrise-mod-package/src/content.rs:100`), so those 3 files carry.

### Loot functions, structure modifiers, block-model loaders

- 2 loot tables use `mekanism:personal_storage_contents`; an unknown loot type refuses the loot load, so they are
  withheld until `register_loot_function_type`
  (`sunrise/crates/sunrise-mod-vocab/src/parts/loot_types.rs:24`) exists.
- 7 `neoforge:structure_modifier` files use `mekanismadditions:baby_mob_spawn`, a custom modifier type. The game
  reads the four NeoForge kinds (`sunrise/crates/sunrise-sim/src/mod_content_structures.rs:43`)
  and has no way for a mod to register another; see [gaps/carry-over.md](gaps/carry-over.md).
- One block model uses the `mekanism:energy_cube` loader; `register_model_loaders` + `bake_model_loader` is the
  route (`sunrise/crates/sunrise-mod-vocab/src/hooks/register_model_loaders.rs:77`).
- 18 advancements name a Mekanism trigger. The files load; the triggers need `player_trigger_criterion`
  registrations (`sunrise/crates/sunrise-mod-vocab/src/host/player_progress.rs:118`) before
  they can complete.

## No Sunrise counterpart (`outside/`)

| files | what | why |
|---|---|---|
| 4 | `assets/mekanism/shaders/core/` (`.vsh`, `.fsh`) | GLSL core shaders; Sunrise draws in WGSL (`sunrise-shader-api`), so they are a rewrite, not a carry |
| 4 | `assets/*/lang/ry_UA.json` | an upper-case path part: `check_path` (`sunrise/crates/sunrise-mod-package/src/content.rs:32`) refuses it, and vanilla has no `ry_UA` locale file |
| 8 | `assets/emi/*` | EMI viewer integration |
| 10 | `data/{framedblocks,create,per-viam-invenire,projecte}/…` | tags in namespaces a content mod may not own |
| 54 | — | skipped, not carried: 12 `female_gender_mod` armour data, 4 `texts/splashes.txt`, 29 CraftTweaker `.zs`, 5 ComputerCraft help files, 4 files at a namespace root |

## Two structural prerequisites

**1. Blocks and items are not declared.** A content mod's blocks and items are declared in
`data/<ns>/sunrise/block/*.json` and `item/*.json` (a 26.3 template plus overrides); Mekanism registers them in
Java. Nothing in this carry creates them, so the 500 blockstates, 763 item definitions, 740 models and 1,525
textures currently draw nothing, and no recipe can be crafted. That is the "registrations" step of the port
(`sunrise/docs/modpacks.md`, step 3): one declaration per block and item, from Mekanism's Java
registration code (or a game oracle). Recipe loading is safe meanwhile — a recipe's result id is not validated at
load (`sunrise/crates/sunrise-sim/src/crafting.rs:116`) — and tags naming unregistered ids drop
those entries.

**2. Ingredients' tags must exist.** A recipe naming an undefined tag fails **the whole recipe load**
(`sunrise/crates/sunrise-mod-vocab/src/__private/ingredient_parser.rs:144`), and 499 of
Mekanism's vanilla-type recipes name a `c:` convention tag. All 499 resolve: the game ships NeoForge's
convention tags itself, 540 of them in
`sunrise/crates/sunrise-world/data/convention_tags.json`, injected as the lowest tag layer
(`sunrise/crates/sunrise-world/src/tag_layers/convention.rs:13`). The script reads that
file and checks every ingredient tag against it plus vanilla's prepared tags
(`sunrise/.local/sunrise-client/26.3/data/minecraft/tags/item`) and the carried files, so no tag file is
generated and the check stays correct if the game's set changes. A missing one is reported, not guessed: an
unresolved tag withholds its recipe.

## Licence

Mekanism is MIT (`mekanism-src/LICENSE`, `README.md` "License"), Copyright (c) 2017-2025 Aidan C. Brady, and the
MIT text covers the assets as well ("Mekanism is licensed under the MIT license…"). The artwork is credited in
`README.md`'s Credits to CyanideX, Ridanisaurus, Cheapshot and Archadia; no per-texture licence file or notice
exists in the repository, and no sound or texture carries an exception. Every ported Rust file preserves the MIT
copyright notice; the carried JSON/PNG/OGG files are Mekanism's, MIT.

## What is not carried

- Any Java code, `META-INF/`, `pack.mcmeta`, `.cache` files: not resources.
- The datagen "compat" trees' recipes are carried under the mod that owns their namespace and withheld like any
  other custom recipe; their load conditions (`neoforge:mod_loaded` on AE2, Biomes O' Plenty, BWG, Farmer's
  Delight) fail in a world without those mods, as they do on NeoForge.
- No `sunrise-mod.toml` inside `mods/`. Each module's manifest lives in `crates/<crate>/sunrise-mod.toml`,
  and [`tools/package_smod.py`](../tools/package_smod.py) combines carried `assets/`/`data/`, crate-authored
  `data/`, manifests, icons, and rewritten crate source closures into `.smod` archives.
