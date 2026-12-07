# Porting ledger: package E4 — the factories

Upstream: `mekanism-src/src/main/java/mekanism/common/`
(`tile/factory/` and `content/blocktype/{Factory,FactoryType}.java`). Mekanism 10.8.0, branch
`26.3`, commit `ae01d09a`. MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts with Mekanism's
notice.

Package E4 of [../mekanism-map.md](../mekanism-map.md) §4: seven Java files, 1,874 lines — the nine
factory kinds at four tiers, over package E1's shared machine base. Rust lives in
`crates/mekanism-factories`.

Method for the counts:

```sh
cd mekanism-src/src/main/java/mekanism/common
wc -l tile/factory/*.java content/blocktype/Factory.java content/blocktype/FactoryType.java | tail -1
cd crates/mekanism-factories && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. Where the port went

| Mekanism | Lines | Target | Note |
|---|---:|---|---|
| `TileEntityFactory.java` | 855 | `factory::FactoryMachine`, `sorting`, `errors::ErrorTracker`, `monitor::ProcessMonitor` | the multi-process machine: the tick, the auto-sort, the per-process lamps and progress, the save keys |
| `TileEntityItemToItemFactory.java` | 74 | `factory::process_slots` | Java's per-family `addSlots`: one input and output per process at the tier's columns, the input slot's validator and insert predicate |
| `TileEntityItemStackToItemStackFactory.java` | 107 | `recipe::FactoryRecipe for ItemToItemRecipe` (E1's ), `factory::FactoryMachine::item_to_item` | smelting, enriching and crushing |
| `TileEntitySawingFactory.java` | 201 | `recipe::FactoryRecipe for BasicSawmillRecipe`, `FactoryMachine::sawing` | the per-process chance output and its own error |
| `TileEntityCombiningFactory.java` | 156 | `recipe::FactoryRecipe for BasicCombinerRecipe`, `FactoryMachine::combining` | the one extra slot every process shares |
| `TileEntityItemStackChemicalToItemStackFactory.java` | 317 | `recipe::ChemicalToItemRecipe`, `FactoryMachine::chemical` | compressing, injecting, purifying and infusing over the one shared tank, with the per-tick and statistical chemical rules |
| `Factory.java` | 76 | package C2's `BlockType::factory` (`mekanism_blocks`) | already ported there; this package reads the tier and kind off the block type |
| `FactoryType.java` | 85 | package C2's `mekanism_blocks::content::blocktype::FactoryType` | already ported there (nine kinds, serialized names, ordinals, base machine) |

Nothing was dropped: all nine kinds run, at all four tiers.

## 2. The base additions (E1's crate, one commit)

A factory is E1's machine looped over `processes` caches, and the base could not say *which* cache's
containers a lookup reads. Five additions to `crates/mekanism-machines`, all keyed on Java's own
`cacheIndex`:

| Addition | Why |
|---|---|
| `base::ProcessSlots` + `MachineSlots::process(index)`/`with_processes` | `getRecipeContainers(cacheIndex)`: cache *i* reads the *i*th process's input, output and chance output |
| `MachineRecipe::find`/`cached` take `cache_index` | Java's `getRecipe(cacheIndex)`/`createNewCachedRecipe(recipe, cacheIndex)` |
| `Machine::used_so_far_processes` + `used_so_far_for(index)` | `TileEntityFactory.usedSoFar` is an `int[]`, one per process |
| `Machine::statistical_usage` | the injecting/purifying factory's `ChemicalUsageMultiplier` draws `StatUtils.inversePoisson(mean)` |
| `advanced::cached_item_chemical(machine, cache_index, recipe, usage)` + `constant_usage` | the per-tick chemical shape takes the machine's usage rule; `infuser::cached_infusing` now delegates to it instead of keeping a second copy |
| `base::energy_attribute` carries `AttributeEnergy.base_multiplier` | the block type's buffer multiplier is a factory's process count (`scaleForFactory`); without it a factory's buffer held one process's operation and every process starved after a third of an operation |

## 3. Shape decisions

1. **One value, nine kinds, four families.** `factory::Factory` is the enum the core mod holds
   (`ItemToItem`, `Sawing`, `Combining`, `Chemical`); `Factory::new(FactoryType, FactoryTier, …)` is
   Java's `MekanismBlocks.getFactory(tier, type)` mapping, and every behaviour dispatches to the
   generic `FactoryMachine<R>`.
2. **The family is a type parameter, the kind a value.** `FactoryMachine<R: FactoryRecipe>` carries
   `kind: R::Kind`, exactly as E1's `ProgressMachine<R>` does, so a recipe lookup is checked against
   the cached-recipe shape at compile time and the factory type only picks which `R` is built.
3. **One cache per process, one adapter per cache.** B7's `RecipeCaches::new(processes)` drives the
   loop; the factory's own `RecipeMachine` adapter answers for `cache_index` — that process's recipe,
   cached recipe, lamp row and progress counter. Java's `FactoryRecipeCacheLookupMonitor` is the
   same object per index.
4. **The energy is shared, the spending is per process.** The block type's `AttributeEnergy` is the
   machine's scaled by the tier (`scaleForFactory`), so the buffer holds one operation per process
   while the per-tick rate is one operation's; `lastUsage` is the whole tick's spend, as Java's
   `prev - energyContainer.getAmountAsLong()`.
5. **The lamps are per process, with Java's global set.** `ErrorTracker` keeps one `Errors` row per
   process; `NOT_ENOUGH_ENERGY` (every kind) and `NOT_ENOUGH_SECONDARY_INPUT` (the kinds with a
   shared second input) are lit if *any* row reports them, and the machine's own single lamp list
   carries that union so the power bar and the chemical bar read it.
6. **The sort is a pure function over a lookup.** `sorting::sort_inventory` implements Java's four
   steps (group, `minPerSlot`, hand out empty processes, distribute) against a `SortLookup` trait, so
   the algorithm is tested with fixed answers and the machine supplies the real ones.
7. **The chemical usage rule is per kind.** Compressing and infusing spread `getBaseUsage` over the
   operation (`constant_use`); injecting and purifying draw `inversePoisson(chemicalPerTickMeanMultiplier)`
   a tick, because `usage.randomizedConsumption` defaults to **true**. The stream is the factory's own
   (`StatisticalUsage`), where Java draws from one static `RandomSource` shared by every machine.
8. **The screen is D5a's, fed by the factory.** `Factory::screen()` builds `FactoryScreen`: the
   `FactoryLayout` D5a's `GuiFactory` panel needs, the machine readout, one fill and one warning per
   arrow, and the tank view.

## 4. Deviations from Java

1. **`sortInventory` does not write the process's cached recipe.** Java's lazy `minPerSlot` calls
   `getRecipeForInput(..., updateCache = true)`, which replaces the cache with the recipe it found;
   the port only asks the type for the recipe (`find_for`). The next tick's normal cache update does
   the same work, because the sort's slot writes tell the listener and every cache is unpaused.
2. **The item's stack size is a host read at the sort's edge.** `item.getMaxStackSize()` is
   `Host::max_stack_size`, passed to the sort as a closure rather than read inside the algorithm.
3. **`dump()` returns the units removed.** Java's is void and tells the client through a container
   packet; the port returns the amount so the dump button's handler can build the same interaction
   result without B9's container types (E1's infuser records the same deviation).
4. **The experience and `recipesUsed` bookkeeping is not ported** (`IRecipeLookupHandler`'s XP half,
   `awardUsedRecipesAndPopExperience`, `getRecipesUsed`, `hpContainmentChanged`): package B7 records
   the same gap for every machine, because the port has no `ServerPlayer` here to award to.
5. **The computer methods are not ported** (`getEnergyUsage`, `getRecipeProgress`, `getInputSlot`,
   `getOutputSlot`, `getSecondaryOutputSlot`, `setAutoSort`, `validateValidProcess`). Computer
   integration is its own package (`integration/computer`), as E1 records for its own machines.
6. **`popExperience`, `fillStackedContents`, `preRemoveSideEffects`, `parseUpgradeData`,
   `getUpgradeData`, `isConfigurationDataCompatible`, the XP award path are not ported**: they are
   the menu/upgrade-data/XP plumbing that package B9 and the core mod own.
7. **The upgrade component's child compound is the tile's to write.** Java's `TileEntityFactory`
   is a `TileEntityMekanism`, whose `saveAdditional` walks its components
   (`TileEntityMekanism.java:325-334`, `TileComponentUpgrade.java:231-263`); the port's
   `Factory::save` writes the factory's own keys only, so
   `crates/mekanism/src/content/e4.rs`'s `FactoryTile` writes and reads `component_upgrade` beside
   it. The component itself comes from W50's `Upgrades::for_block(block_type)`, whose support list
   is the block type's tag — a factory block copies the machine's
   (`crates/mekanism-blocks/src/content/blocktype/mod.rs:199-201`, Java's `Factory.java:43`), so the
   enriching factory is `default_machine` and the purifying one `default_advanced_machine`
   (`MekanismBlockTypes.java:168`, `:241`; a factory's tier is not its tag — the advanced
   compressing factory's machine declares `default_machine` at `:208`).
   `TileComponentUpgrade`'s change reaches `Factory::recalculate_upgrades`
   (`TileEntityFactory.java:499-512`, `crates/mekanism-factories/src/factory.rs:894-911`).

## 5. Block containers and menus

The E4 family in `crates/mekanism/src/content/e4.rs` binds `Factory::menu_slots` to the
block's declared item container. The engine persists those indices in `Items`. The tile writes
its upgrade window with the host-aware component codec, and its per-process counters and sorting
flag with `Factory::save`. The factory menu files live in
`crates/mekanism/data/mekanism/sunrise/menu/*_factory.json`.

Java registers one variable-width menu (`MekanismContainerTypes.java:156`). Sunrise registers
each block's existing id as its concrete menu id. Each screen uses the tier's `GuiFactory` panel,
its kind's slots, and the live values in `src/menu.rs` for the arrows, bars and sorting tab.
`GuiFactory.java:33–55` and `FactoryContainer.java:15–28` determine the panel and inventory offsets.

## 6. Tests

`src/tests.rs` (10 tests) and the two inline `#[cfg(test)]` modules (`errors`, `monitor`,
`sorting`), all against Mekanism's own numbers:

- `a_basic_enriching_factory_runs_three_processes_at_once`: 200 ticks per process, three operations
  in one tick's worth of time, and three processes' energy spent.
- `each_process_keeps_its_own_progress`: only the processes with an input run; the arrows differ.
- `the_tier_sets_the_process_count_and_scales_the_buffer`: 3/5/7/9 processes and
  `usage × 200 × processes` of buffer.
- `a_factory_saves_one_progress_per_cache`: `cache<i>.progress` per process, `sorting` sustained, no
  single top-level `progress`.
- `the_auto_sort_spreads_a_stack_over_the_processes`: 60 cobblestone become 20/20/20 with sorting
  on and stay 60/0/0 with it off.
- `a_sawing_factory_gives_each_process_its_own_chance_stream`: main outputs every operation, the
  chance output on some.
- `a_compressing_factory_drains_its_chemical_per_tick_per_process`: one unit a tick per process,
  `MAX_GAS × processes` of tank, `used_so_far` as an `int[]`.
- `a_purifying_factory_draws_its_chemical_from_the_statistical_mean`: mean 10^(2·1) = 100 at eight
  speed upgrades, tens of units a tick where the compressing kind takes exactly 10.
- `the_nine_factory_types_map_onto_their_recipe_families`: all nine kinds' block ids, families,
  process counts, secondary-bar flag and screen shape.
- `a_combining_factory_reads_one_shared_extra_slot`, `an_infusing_factory_takes_the_recipe_s_chemical_once`,
  `the_lamps_are_per_process`, `the_screen_has_one_fill_and_one_warning_per_process`.

## 7. Verification

```sh
cargo check -p mekanism-factories -p mekanism-machine-screens --all-targets
cargo test -p mekanism-factories -p mekanism-machine-screens
cargo clippy -p mekanism-factories -p mekanism-machine-screens --all-targets -- -D warnings -A clippy::needless_bool
```
