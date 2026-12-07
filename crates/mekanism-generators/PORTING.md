# Porting ledger: package F1a — Mekanism Generators, the module core

Upstream: `mekanism-src/src/generators/java/mekanism/generators/` (Mekanism
10.8.0, branch `26.3`, commit `ae01d09a`). MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts
with Mekanism's notice.

Package F1a of [`../docs/mekanism-map.md`](../docs/mekanism-map.md) §4 (F1/F2): the generators
module's core — registries, config, base, block types, items, slots, network, blocks, advancements,
gear, the `common/` root and the six simple generators (`common/tile/`). The industrial turbine
(F1b), the fission reactor (F2a) and the fusion reactor (F2b) are their own crates; the client half
(F1c) is another.

Rust lives in `crates/mekanism-generators`.

Method for the counts:

```sh
cd mekanism-src/src/generators/java/mekanism/generators
wc -l common/config/*.java common/registries/*.java common/base/*.java \
      common/block/attribute/*.java common/block/BlockReactorGlass.java \
      common/content/blocktype/*.java common/content/MekanismGeneratorsMultiblocks.java \
      common/content/gear/mekasuit/*.java common/item/*.java common/network/*.java \
      common/network/to_server/*.java common/slot/*.java common/advancements/*.java \
      common/Generators*.java common/GeneratorTags.java common/MekanismGenerators.java \
      common/tile/TileEntity{AdvancedSolar,Bio,Gas,Heat,ReactorGlass,Solar,Wind}*.java \
      common/tile/TileEntityGenerator.java | tail -1
cd crates/mekanism-generators && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. What this package owns

| Mekanism | Lines | Here | Note |
|---|---:|---|---|
| `common/config/{GeneratorsConfig,GeneratorsStorageConfig,GeneratorsGearConfig,GeneratorsConfigTranslations,MekanismGeneratorsConfig}` | 331 | [`config`] | all three files, every path/range/comment; storage and gear entries included |
| `common/registries/GeneratorsBlocks` | 82 | [`blocks`], [`ids`] | one `BlockDecl` per block, prefab class and map colour |
| `common/registries/GeneratorsBlockTypes` | 231 | [`block_types`] | the six generators' types, and the turbine's, fission's and fusion's as registration data |
| `common/registries/{GeneratorsTileEntityTypes,GeneratorsContainerTypes,GeneratorsSounds,GeneratorsFluids,GeneratorsItems,GeneratorsDataComponents,GeneratorsModules,GeneratorsDamageTypes,GeneratorsDatapackRegistries,GeneratorsCreativeTabs,GeneratorsBuilders}` | 325 | [`ids`], [`menus`], [`sounds`], [`components`], [`modules`], [`network`], [`builders`] | ids and declarations; the registration call itself is the core's |
| `common/content/blocktype/{Generator,BlockShapes}` | 194 | [`block_types`], [`shapes`] | the whole shape table, including the turbine's, fission's and fusion's shapes |
| `common/content/MekanismGeneratorsMultiblocks` | 28 | [`multiblocks`] | the three type ids and which crate fills each |
| `common/block/BlockReactorGlass` | 20 | [`blocks::reactor_glass_skip_rendering`] | data rule instead of a class override |
| `common/block/attribute/AttributeStateFissionPortMode` | 85 | [`attributes`] | the `mode` property and its three modes |
| `common/slot/FluidFuelInventorySlot` | 100 | [`slots`] | the two predicates, `fill_or_burn`, and both fuel-value calculators |
| `common/network` + `to_server` | 201 | [`network`] | both payloads, their enums and the per-tile dispatch |
| `common/item/{ItemHohlraum,ItemTurbineBlade}` | 57 | [`items`] | capacity/fill rules and the sneak-bypass rule |
| `common/content/gear/mekasuit/*` | 137 | [`gear`] | both units' arithmetic |
| `common/advancements/GeneratorsAdvancements` | 20 | [`advancements`] | the four ids and the tree |
| `common/{GeneratorsLang,GeneratorTags,GeneratorsChemicalConstants,GeneratorsProfilerConstants}` | 314 | [`lang`], [`tags`], [`chemical_constants`], [`profiler`] | every lang key of the module, including the turbines' and reactors' |
| `common/tile/TileEntityGenerator` | 84 | [`generator`] | the energy buffer, the active flag and `GeneratorEnv` |
| `common/tile/TileEntitySolarGenerator` | 164 | [`solar`] | one panel |
| `common/tile/TileEntityAdvancedSolarGenerator` | 139 | [`solar`] | nine panels |
| `common/tile/TileEntityWindGenerator` | 176 | [`wind`] | height multiplier, clearance, blacklisted dimension |
| `common/tile/TileEntityHeatGenerator` | 261 | [`heat`] | boost, lava burn, Carnot conversion |
| `common/tile/TileEntityGasGenerator` | 173 | [`gas`] | fullness-scaled burn, energy density |
| `common/tile/TileEntityBioGenerator` | 136 | [`bio`] | one mB a tick, all-or-nothing |
| `common/tile/TileEntityReactorGlass` | 20 | [`block_types::reactor_glass`] | a structural block; the tile is the multiblock framework's |
| `common/MekanismGenerators` | 101 | this module | the module id, name and build-command list |

## 2. The public API the other four generator crates take

Everything below is `pub`. The five agents code against these *before* the crates meet, so the
shapes are fixed here and listed with the module they live in.

| What another crate needs | Where | Notes |
|---|---|---|
| the module id and id builders (`block_id`, `item_id`, `fluid_id`, `menu_id`, `sound_id`, `tile_type_id`, `advancement_id`) | [`ids`] | `GENERATORS_MOD_ID`, `id(path)`, `rl(path)` |
| **every** block id, item id, fluid id, chemical id, sound id, menu id, block-entity id, component id, module id, advancement id, damage type, multiblock type id | [`ids`] | `BLOCKS`, `TILE_TYPES`, `MENUS`, `FLUIDS`, `CHEMICALS`, `SOUNDS`, `COMPONENTS`, `MODULES`, `ADVANCEMENTS`, `MULTIBLOCKS`, `BUILD_COMMANDS` and the named constants |
| the three config files and their values | [`config`] | `MekanismGeneratorsConfig::new()` → `generators`, `gear`, `storage`; `GeneratorsConfig`'s 48 values, `GeneratorsStorageConfig`, `GeneratorsGearConfig` |
| **every** block type (`BlockType`) | [`block_types`] | `heat_generator()`, `solar_generator()`, `advanced_solar_generator()`, `wind_generator()`, `bio_generator()`, `gas_burning_generator()`, `turbine_types()`, `fission_types()`, `fusion_types()`, `reactor_glass()`, `all()`, `by_block(id)` |
| **every** shape, with the facings | [`shapes`] | `heat_generator()`, `wind_generator()`, `bio_generator()`, `solar_generator()`, `gas_burning_generator()`, `advanced_solar_generator()` (all `&[(Direction, VoxelShape)]`), `control_rod_assembly()`, `fuel_assembly()`, `turbine_rotor()` (`VoxelShape`) |
| every menu's layout | [`menus`] | `BIO_GENERATOR`, …, `INDUSTRIAL_TURBINE`, `FISSION_REACTOR`, `TURBINE_STATS`, `FUSION_*`, `ALL`, `by_name` |
| sounds, as `SoundEventKey` and as an `AttributeSound` | [`sounds`] | `heat_generator()`, `solar_generator()`, `wind_generator()`, `bio_generator()`, `gas_burning_generator()`, `fission_reactor()`, `fusion_reactor()`, `subtitle_key(path)` |
| the module's own attributes | [`attributes`] | `AttributeStateFissionPortMode`, `FissionPortMode` |
| the module's tags | [`tags`] | `block_items::{STRUCTURES_TURBINE,STRUCTURES_REACTORS,STRUCTURES_FISSION,STRUCTURES_FUSION}`, `fluids::*`, `chemicals::*`, `NO_WIND` |
| the two payloads' wire types and dispatch | [`network`] | `GeneratorsGuiInteract`, `GeneratorsTileButtonPress`, `GuiInteraction::effect(tile, extra)`, `ClickedGeneratorsTileButton::menu(tile)`, `GuiEffect`, `TileKind`, `TilePane`, `register` |
| the module's lang keys | [`lang`] | `GeneratorsLang` (every key of the module, ~140) |
| the two multiblock type ids | [`multiblocks`] | `TURBINE`, `FISSION_REACTOR`, `FUSION_REACTOR`, `TYPES`, `by_name`, `structure_tag_of(block_id)` |
| the four `/mek build` plans | [`builders`] | `turbine()`, `turbine_mini()`, `fission()`, `fusion()`, `all()`, `BuildPlan`, `fission_column_block`, `turbine_coil_bounds` |
| the fuel-slot rules and both fuel calculators | [`slots`] | `heat_fuel_value`, `bio_fuel_value`, `can_extract`, `can_insert`, `fill_or_burn`, `fluid_resource`, `SlotCoords` |
| the Hohlraum's and blade's rules | [`items`] | `hohlraum_accepts`, `hohlraum_bar_visible`, `hohlraum_ready`, `blade_sneak_bypasses` |
| the two MekaSuit units' arithmetic | [`gear`] | `solar_recharge`, `geothermal_charge`, `highest_scaled_degrees`, `geothermal_damage_absorption`, `FluidLeg` |
| the Hohlraum readout lines, the logic adapters' tooltips | [`components`] | `logic_type_tooltip`, `active_cooling_tooltip`, `hohlraum_state_line` |
| the advancement tree | [`advancements`] | `HEAT_GENERATOR`, `SOLAR_GENERATOR`, `WIND_GENERATOR`, `BURN_THE_GAS`, `ALL`, `by_name` |

### How the turbine's, fission's and fusion's crates take the config

The turbine and the fission reactor take [`GeneratorsConfig`] itself, behind the `Arc` the mod
registers, and read its keys at each use as Java's `MekanismGeneratorsConfig.generators.x.get()`
does — the turbine's are `turbine_blades_per_coil`, `turbine_vent_chemical_flow` (f64),
`turbine_disperser_chemical_flow` (f64), `condenser_rate`, `turbine_energy_capacity_per_volume`
(i64), `turbine_chemical_per_tank` (i64) and `turbine_energy_per_coil`; the fission reactor's are
`energy_per_fission_fuel` … `fission_post_meltdown_damage`.

The fusion reactor still takes a plain struct, F2b's `config::FusionConfig`, whose `Default` is the
registered default of each `fusion_reactor` key (`energy_per_fusion_fuel` …
`fusion_steam_per_injection`).

### What is *not* here, and stays another package's

- **The block entities' registration and ticks** (`common/registries/GeneratorsTileEntityTypes`,
  `TileEntityMekanism`'s saved state, capability exposure, the neighbour energy push): the core
  mod's (`LATER(core)`), exactly as for the machines of E1–E4. The generator *state and arithmetic*
  are here and are what a tick calls.
- **The menus' contract**: `menus` gives the layout; the screens are F1c's and the container class
  is B9's.
- **The turbine's, fission's and fusion's block entities, multiblocks and validators**: F1b, F2a and
  F2b. Their type ids, block types, shapes, sounds, menus and config are here.
- **The screens, models and renderers** (`client/`): F1c.

## 3. Shape decisions

1. **A config value's default is a plain number with the Java expression beside it.** Three
   defaults are computed from another package's constants — the turbine's
   `DEFAULT_ENERGY_PER_TURBINE_COIL` (from `TurbineValidator.MAX_BLADES`), fission's
   `postMeltdownDamage` (`0.75 × MAX_DAMAGE`) and fusion's two injection maxima
   (`Long.MAX_VALUE / MAX_INJECTION`). The constants they use are declared in [`config`]
   (`TURBINE_MAX_BLADES`, `TURBINE_MAX_BASE`, `CUBOID_MAX_SIZE`, `FISSION_MAX_DAMAGE`,
   `FUSION_MAX_INJECTION`) beside their owning package's `LATER` tag, and a test re-derives the
   turbine's coil default from them. When F1b/F2a/F2b land, only those five constants need to
   change to their crates' values.
2. **Upstream's unclosed `turbine` section is reproduced.** `GeneratorsConfig` pushes `turbine` and
   never pops it, so its fission, meltdown and fusion sections are *children* of `turbine` and
   their keys are `turbine.fission_reactor.*` and `turbine.fusion_reactor.*`. A pack's existing
   `generators.toml` has to load, so it stays; a test pins both section headers.
3. **A block type is data, and a block is a declaration over it.** `block_types` says what each
   block is (attributes, menu, shape, sound, storage); `blocks` gives each type its prefab class
   and map colour and folds the two into a `mod_api::Block` with
   `apply_declaration`. `blocks::all()` reads the type table, so the two cannot disagree.
4. **The generators' tick reads numbers, not the world.** `GeneratorEnv` carries the six readings a
   generator needs (sun brightness, sky, the world's heights, ultrawarm, lava sides, `c:no_wind`),
   so the arithmetic — solar brightness, the wind height slope, the Carnot conversion, the gas
   tank's fullness, the bio generator's all-or-nothing check — is a function of numbers, and one
   test per behaviour pins it against Java's values. Package E1 took the same reading for the
   recipes (`crates/mekanism-machines/PORTING.md` §3.8).
5. **The active light class is replaced, not added.** `Generator` adds `ACTIVE_LIGHT`, and the
   heat, bio and gas builders replace it with `ACTIVE_MELT_LIGHT` (13); the three power-from-the-sky
   generators replace it with `ACTIVE` (0). Because all three are `AttributeStateActive`, `add`
   replaces the one of that kind, which is what Java's `replace` does.
6. **The gas generator's buffer is not a storage-config value.** Java sizes it from hydrogen's
   `chemical_fuel` energy density (`withEnergyStorage(() -> multiplyClamped(1_000,
   hydrogenEnergyDensity()))`), so it is `multiplyClamped(1_000, 2) = 2_000` — hydrogen's shipped
   `chemical_attribute_fuel` entry is `energy: 2`, `maxBurnPerTick: 10` — and
   `GeneratorsStorageConfig` has only five entries, not six.
7. **The payloads carry an effect enum instead of a tile class.** Java's handlers cast the tile to
   four `TileEntity…` classes; the port's [`network`] turns that `instanceof` chain into
   `GuiInteraction::effect(TileKind, extra)` and `ClickedGeneratorsTileButton::menu(TilePane)`, which
   the crates that own those tiles call. That keeps the wire in this crate and the tiles in theirs.
8. **The bounding handlers pass the caller's host through.** `HandleBoundingBlock::handle` takes a
   `&dyn Host`; the wind and advanced-solar handlers ignore it for every cell but still hand it to
   the visitor, so no host is invented.

## 4. Deviations from Java

1. **`BlockReactorGlass` is a data rule.** Its only override is `skipRendering`, which Sunrise
   expresses as `BlockProperties::skip_rendering`
   ([`blocks::reactor_glass_skip_rendering`]).
2. **`TileEntityGenerator`'s neighbour push is the core's.** The cached `BlockCapabilityCache` list
   is E5's energy-output plumbing; the generator's own state is the energy container, and the
   generator's `produce` is the insert.
3. **`AttributeStateFissionPortMode`'s stream codec is not here.** The port mode's wire form is the
   block state's serialized name (`input`, `output_waste`, `output_coolant`) and a `u32` ordinal for
   a GUI's mode byte; both follow from [`attributes`] and no payload carries one yet.
4. **The gas-burning generator's energy density is a constant.** `ChemicalUtils.hydrogenEnergyDensity()`
   is a `chemical_fuel` data-map read; `block_types::HYDROGEN_ENERGY_DENSITY` is the shipped
   2 (`datagen/generated/mekanism/data/mekanism/data_maps/mekanism/chemical/chemical_attribute_fuel.json`)
   with the gap recorded (`docs/gaps/port-f1a.md`), and `GasGenerator::tick` takes the
   data-map read as a closure.
5. **`ItemHohlraum`'s bar reads the chemical container.** `ContainerType.CHEMICAL.isBarVisible` is
   E#11/'s container type; the rules the item needs are [`items::hohlraum_bar_visible`] and
   [`items::hohlraum_ready`].

## 5. Gaps

`docs/gaps/port-f1a.md`.

## 6. Verified

`timeout 900 cargo test -p mekanism-generators` (94 tests) and
`timeout 900 cargo clippy -p mekanism-generators --all-targets -- -D warnings -A clippy::needless_bool`
in the package's sandbox, on the branch head, after merging `main` (F1b, F1c, E3d).
