# Porting ledger: package E1 — the simple processing machines

Upstream: `mekanism-src/src/main/java/mekanism/common/tile/machine/`
(Mekanism 10.8.0, branch `26.3`). MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts with
Mekanism's notice.

Package E1 of [../mekanism-map.md](../mekanism-map.md) §4: seven files, 751 Java lines — the four
32-line one-input machines, the Precision Sawmill, the Combiner and the Metallurgic Infuser. Rust
lives in `crates/mekanism-machines`.

Method for the counts:

```sh
cd mekanism-src/src/main/java/mekanism/common/tile/machine
wc -l TileEntity{EnergizedSmelter,EnrichmentChamber,Crusher,OsmiumCompressor,PrecisionSawmill,Combiner,MetallurgicInfuser}.java | tail -1
cd crates/mekanism-machines && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. Where the port went

| Mekanism | Lines | Target | Note |
|---|---:|---|---|
| `TileEntityEnrichmentChamber` | 32 | `electric::ElectricMachine::enrichment_chamber` | the constructor's block and `BASE_TICKS_REQUIRED`, and its type (`mekanism:enriching`) |
| `TileEntityCrusher` | 32 | `electric::ElectricMachine::crusher` | idem, `mekanism:crushing` |
| `TileEntityEnergizedSmelter` | 32 | `electric::ElectricMachine::energized_smelter` | idem, `mekanism:smelting` plus the vanilla fallback (`smelting`) |
| `TileEntityOsmiumCompressor` | 32 | `advanced::AdvancedMachine::osmium_compressor` | idem, `mekanism:compressing`; the frame is `TileEntityAdvancedElectricMachine` |
| `TileEntityPrecisionSawmill` | 182 | `sawmill::Sawmill` | the chance output slot, its own error, `BASE_TICKS_REQUIRED = 10 * 20` |
| `TileEntityCombiner` | 185 | `combiner::Combiner` | the extra input slot and the pair validators |
| `TileEntityMetallurgicInfuser` | 256 | `infuser::Infuser` | the infuse-type tank, its dump, `used_so_far` |

Nothing was dropped: all seven are behaviour over the same `ProgressMachine` loop.

## 2. The shared base

The three 32-line classes and the compressor are 32 lines because the work sits in
`TileEntityElectricMachine`/`TileEntityAdvancedElectricMachine`, which package C3 kept as "their
layer" (their error lists, their base ticks, `MAX_GAS`) and this package turns into a running
machine. Everything the seven share is one place:

| Piece | What it is | Reused by |
|---|---|---|
| `base::Machine` | the block type's facts, C3's `SharedState`, the tracked `Errors`, the `Progress` and its `ProgressMonitor`, B1's `MachineEnergyContainer` over `base::EnergyTile`, B8's slots (`MachineSlots`), the upgrade query (`Upgrades`), `used_so_far`, the `Recipes` provider, the `Viewers` recheck, `save`/`load` for the two extra keys and the upgrade component's child compound | every machine here, and E2–E4 |
| `base::Upgrades` | installed upgrades through a query (C4's component answers it) plus the datapack maxima, the component itself (`for_block`, `component`, `tick_upgrades`), and `recalculate_upgrades` | idem |
| `base::SharedTicks` | `ticksRequired`, `operationsPerTick` and `baseTotalUsage` as atomics, so the cached recipe, the energy container and a screen read the live numbers | idem |
| `base::MachineSlots` | the input, output, chance output, extra input, energy and chemical slots, `fill_energy`/`fill_chemical`, and the menu order | idem |
| `base::Recipes` | where the recipe table is read (`table::table()` in production, a fixed table in a test) | idem |
| `base::Viewers` | `shouldRecheckAllErrors`: a player is watching *and* this is the tile's recheck tick | idem |
| `recipe::ProgressMachine<R>` | `onUpdateServer` for one recipe type: fill the slots, run `RecipeCaches::update_and_process`, persist the counter | idem |
| `recipe::MachineRecipe` | what a machine names about its recipe type: `find` (the lookup) and `cached` (the shape) | idem |
| `handlers` | the `'static` input/output handlers B6's cached recipes need, over `Arc` slots and tank | idem |
| `conversions` | the `energy_conversion`/`chemical_conversion` tables an energy or chemical slot's `fillOrConvert` reads | idem |
| `smelting` | vanilla's `minecraft:smelting` recipes as one-input recipes, indexed by item | the smelter (and the smelted factory, E4) |
| `readout` | package D5a's `MachineReadout` over a machine | every machine screen |
| `readout` (client half) | the same readout from a menu's data slots: `menu_shape`/`menu_plan`/`menu_readout`, `tracked_slots`, `tracked_tank`, and the `screen_elements` builder `ScreenKind::with_elements` takes | the core mod's `content/e1.rs` (`MachineFamily::elements`/`tracked_slots`) |

### Shared base for E2–E4: what a new machine writes

A new machine is three pieces of code, all of them data:

1. **An `impl MachineRecipe`** for its recipe type — the type is B6's recipe struct
   (`BasicItemToItem`, `BasicCompressingRecipe`, …), and the impl names only the machine's own
   difference: `type Kind` (a small enum, `()` when one machine has the type to itself), `find`
   (one line over the type's cache: `table.<type>.cache.find_first_recipe(&input)`),
   and `cached` (the shape: `OneInputCachedRecipe`, `TwoInputCachedRecipe`,
   `ItemStackConstantChemicalToObjectCachedRecipe`, or the shared `advanced::cached_item_chemical`
   for an item-and-chemical machine). `ProgressMachine<R>` adds the six common settings
   (`apply_common_settings`, the live energy rate, the live ticks, the progress monitor) once.
2. **A constructor** that builds `Machine::with_recipes` — its block id, its tracked errors (C3's
   lists where the layer has one, a local `const` otherwise), its base ticks, its `MachineSlots` at
   Java's coordinates, its `Upgrades` — and then attaches the slots that wrap a container (energy,
   chemical, fluid) because those need the machine's container to exist first.
3. **A `tick`** that forwards to `ProgressMachine::tick` (plus one host read if the machine needs
   one, as the smelter's fallback does).

A machine with more than one cache index (a factory, E4) builds `RecipeCaches::new(processes)` and
loops; a machine with a new container kind extends `MachineSlots` and `fill_containers`. Nothing
else in this list is copied per machine: the handlers (`handlers`), the conversion tables
(`conversions`), the unpause listener (`MachineListener`), the save keys and the screen readout are
already shared, and a machine that needs a different cached-recipe shape gets it from package B6.

## 3. Shape decisions

1. **One machine value, one recipe type, one cache.** Java's four layers become `base::Machine`
   (state, containers, upgrades, save) + `recipe::ProgressMachine<R>` (the loop) + a
   `MachineRecipe` impl (the lookup and the cached-recipe shape). The recipe type is a Rust generic
   rather than a class parameter, so a machine names it once and the compiler checks the cached
   recipe shape against it.
2. **`MachineRecipe::Kind` tells two machines of one recipe type apart.** The Crusher, the
   Enrichment Chamber and the Energized Smelter all run a `BasicItemToItem`, so `find` needs to know
   which one it is answering for: `ElectricKind` carries that. A machine with a single recipe type
   uses `()`, and the recipe type's own value is the machine's field.
3. **The ticks and the energy are read live, not captured.** Java hands the cache
   `this::getTicksRequired` and `energyContainer::getEnergyPerTick`; the port hands the same over
   `base::SharedTicks` and the `MachineEnergyContainer`'s own clone, so installing a speed upgrade
   changes the running cache without rebuilding it. C3's `Progress::apply_settings` captures a
   snapshot instead, which is why [`recipe::ProgressMachine`] does not call it — it calls the same
   three `CachedRecipeCore` setters with closures over the shared numbers.
4. **`recalculate_upgrades` is the machine's, and C4's component calls it.** The speed upgrade's
   ticks and operations per tick, the chemical one operation drains and the energy container's rates
   are recomputed in `Machine::recalculate_upgrades`; it runs once at construction (so a machine
   built with upgrades already installed is right) and whenever the upgrade component changes.
5. **`used_so_far` is an `Arc<AtomicI32>`.** Java's field is written by a cached-recipe callback
   that has no host, so the machine keeps it where a `'static` closure can reach it and copies it
   into the saved state on the way out (`Machine::save`).
6. **The slots are built in Java's order.** The energy and chemical slots wrap the containers, so a
   constructor builds the `Machine` first and attaches those slots after it — Java's
   `getInitialEnergyContainer`/`getInitialChemicalTanks` before `getInitialInventory`. The Combiner's
   and the Infuser's slot validators ask about the *pair* of inputs, so each is handed its
   neighbour's slot through an `OnceLock` cell, as Java reads the tile's field.
7. **Vanilla smelting is an index, not a table.** The Energized Smelter's own type can be empty, so
   `smelting::SmeltingIndex` turns the host's `minecraft:smelting` list into one-input Mekanism
   recipes once per load (`Arc` identity decides) and the machine's `find` asks it second. The same
   index is what its input slot's validator asks, so a hopper can put an iron ore in.
8. **The screen readout is built from the machine.** D5a's `MachineReadout` takes five closures;
   `readout::machine_readout` gives it the energy container, the tracked errors, the active flag,
   the progress fraction and the energy per tick, so a screen package never sees a tile.

## 4. Deviations from Java

1. **The side config, the ejector, the upgrade component, the security component and the menu are
   the core mod's (`crates/mekanism`).** A machine here answers the questions those
   components ask (`Upgrades::for_block` builds the upgrade component itself and `Upgrades` queries
   it, `menu_slots` is
   `getInventorySlots`' order, `fill_containers` is the two slot fills) and the core crate owns the
   part, the component list and `TileMenuOwner`.
2. **The input slot's validator asks the type's cache, not the machine's current inputs, where
   Java's asks the pair.** The Infuser's and the Compressor's *tank* validators ask the pair through
   the cell or the existing slot; the item slots ask `containsRecipeA` (the type has any recipe for
   the item) rather than "a recipe with what the other slot holds", because the other slot's
   contents are not visible to a validator built before both exist. Minecraft's own insertion path
   re-checks the recipe when the cache rebuilds, so the observable difference is a slot that accepts
   one item too many and then makes no progress.
3. **The Energized Smelter's vanilla recipes are read by the machine, not folded into the type.**
   See [docs/gaps/port-e1.md](../../docs/gaps/port-e1.md) for the row; the consequence is that the
   recipe book's smelting tab still lists only the mod's own recipes (package B7's own note).
4. **A vanilla smelting recipe whose ingredient is a custom predicate is skipped**, with a log line,
   because a mod-memory recipe can only match on resolved item keys
   ([docs/gaps/port-e1.md](../../docs/gaps/port-e1.md)).
5. **`dump()` returns the amount it emptied.** Java's `dump()` is void and tells the client through
   a container packet; the port's `Infuser::dump` returns the units removed so a caller (the dump
   button's handler) can build the same interaction result without B9's container types.
6. **`getEnergyUsage`/`dumpChemical` (the computer peripheral methods) are not ported.** Computer
   integration is its own package (C3 records the same gap).
7. **The chemical upgrade's datapack maximum is a constant here.** `UpgradeMaxLookup` has no
   chemical maximum, so `base::DEFAULT_CHEMICAL_MAX` (8, Mekanism's default) stands in; the row is in
   [docs/gaps/port-e1.md](../../docs/gaps/port-e1.md).
8. **A tracked tank carries its amount and not its type.** `TileEntityMekanism.java:937-941` tracks
   a chemical tank as a `SyncableLargeResourceStack` (a registry entry *and* an amount, Java's one
   container property); the port's menu values are `i32` data slots, so the amount is two slots
   (`ResourceAmount`) and the type cannot travel (round 7's rule 3). A client gauge therefore fills
   to the amount and its capacity constant (`MAX_GAS`, `MAX_INFUSE`) but cannot name the chemical,
   draw its icon or tint the fill: `readout::tracked_tank` and
   [docs/gaps/port-w33.md](../../docs/gaps/port-w33.md).
9. **`Machine::save`/`load` carry the upgrade component's child compound, the counts only.** Java's
   `TileComponentUpgrade.serialize` writes the counts and then the two slots
   (`ContainerType.ITEM.saveTo`), and the slot half needs a `&dyn Host`. Sunrise hands a save a
   `LevelHost` (`BlockEntityPart::block_entity_save_additional`), so `MachineUpgrades::{save, load}`
   take the host as an `Option` and the machine passes `None`: a saved machine keeps its installed
   upgrades and loses the upgrade window's two stacks. The slot half runs the day a save hook takes a
   host ([docs/gaps/port-w50.md](../../docs/gaps/port-w50.md)).

## 5. What package E2–E4 builds on

- **A machine is `base::Machine` + `ProgressMachine<R>` + an `impl MachineRecipe`.** E2's Chemical
  Injection Chamber and Purification Chamber are `BasicInjectingRecipe`/`BasicPurifyingRecipe`
  impls of `MachineRecipe` (ten lines each: the lookup and `advanced::cached_item_chemical`) plus an
  `AdvancedKind` variant naming their block id and their type; the tank, the slots, the error list
  and the saved chemical total are `advanced::advanced_slots` and `Machine::with_used_so_far`.
- **Another cached-recipe shape is another `MachineRecipe::cached`.** A chemical-in/chemical-out
  machine (E2's oxidizer, crystallizer, infuser) returns B6's one-input or two-input cache over
  `handlers::ChemicalInputSlot`/`chemical_output`; nothing else changes.
- **A machine with a different container set names it in `MachineSlots`.** E3's rotary
  condensentrator adds a fluid tank and a second tank; a fluid slot is B8's
  `FluidInventorySlot::fill_or_convert` over `conversions::`' equivalent; the tick still calls
  `fill_energy`/`fill_chemical` and adds `fill_fluid`.
- **A factory (E4) is the same loop over several cache indices.** `ProgressMachine` holds
  `RecipeCaches::new(1)`; a factory builds `RecipeCaches::new(processes)` and loops `tick` over the
  indices, with `operations_per_tick` already scaled by the tier's `baseline_max_operations`.
- **The screens are wired.** `readout::machine_readout` is all a screen needs from a machine, so an
  E2/E3 screen module hands it `&machine.machine.machine`; on the client, where there is no machine,
  `readout::screen_elements` builds the same screen from the menu's tracked values and the family
  answers `MachineFamily::elements`/`tracked_slots` with it.

## 6. What the core mod (`crates/mekanism`) supplies

A machine value is not a block. The part that turns one into a block entity, and that this package
deliberately does not write, is:

1. the block entity type and its part (`mekanism_registration::BlockEntityRegister`), a
   `SharedState`-holding `BlockEntityPartState`, and `AttachmentDescriptor` for the tile state;
2. `impl TileTick` over the machine: `facts`, `state`, `attributes` (all on `Machine`), the
   component steps (`tick_upgrades` → `Machine::tick_upgrades`, which ticks the component and asks
   for `Machine::recalculate_upgrades`; `tick_frequency`, `tick_chunk_loader`), and
   `on_update_server` → the machine's own `tick`;
3. the components (C4): side config, ejector, upgrades, security, frequency — with
   `Upgrades::for_block(block_type)` handed to `Machine::new`, which builds the component before the
   energy container clones it, and the ejector ticking after the machine's tick
   (`prefab::configurable`);
4. the mapped menu: `content/e1.rs` declares the handler order. `content/storage.rs` binds
   `MachineSlots::container_slots` to the block entity and the two upgrade places to the component;
5. the dump button's handler → `Infuser::dump`;
6. the block's redstone power (`TileBehaviour::neighbor_changed` → `RedstoneState::update_power`).

## 7. Tests

16 tests in `src/tests.rs`, all passing (`cargo test -p mekanism-machines`), with expected values
from Mekanism's own rules and its config defaults:

- `an_enriching_operation_takes_two_hundred_ticks`: one operation is `BASE_TICKS_REQUIRED` (200)
  ticks; the input is consumed only on the last one and the counter restarts at zero.
- `a_running_machine_spends_its_energy_per_tick`: one tick costs one tick's energy
  (`UsageConfig` 5 J/t for the enrichment chamber), and an idle machine spends nothing.
- `an_unpowered_machine_waits_for_energy`: no energy pauses the cache and lights
  `NOT_ENOUGH_ENERGY`; charging it wakes the cache through the energy container's listener.
- `speed_upgrades_shorten_the_operation`: `UpgradeUtils.getTicks` — 4 speed upgrades make it 63
  ticks, 8 make it 20.
- `the_crusher_refuses_an_enriching_input`: the crusher runs `crushing` only, and its input slot
  refuses an enriching item.
- `the_smelter_prefers_its_own_recipe_type`: a `mekanism:smelting` file beats vanilla's.
- `the_smelter_falls_back_to_vanilla_s_smelting`: an iron ore with no mod recipe smelts through the
  vanilla index in 200 ticks.
- `the_compressor_drains_its_chemical_per_tick`: `baseTotalUsage` 200 spread over 200 ticks (one a
  tick), 15 J/t, `used_so_far` 1 after one tick and 0 once the operation finishes.
- `the_infuser_takes_the_recipe_s_chemical_once`: a `per_tick_usage: false` recipe takes its 10
  units at the end, not 200 over the operation.
- `the_sawmill_produces_its_chance_output_half_the_time`: 40 operations with a 0.5 chance produce
  the secondary output sometimes and the main always.
- `the_combiner_needs_both_inputs`: sand alone makes no progress; sand with dirt makes a diamond.
- `the_infusers_slot_rules_follow_the_recipe_type`: `containsRecipeB`/`containsRecipeBA`/
  `containsRecipeAB` — the tank takes the type's second input, the pair needs the item, and an
  empty other side waves the question through (Java's pairing rule).
- `the_redstone_mode_gates_the_machine`: a `HIGH` machine with no signal keeps its progress.
- `the_saved_fields_are_mekanism_s`: `progress` for every machine, `used_so_far` only for the two
  that keep one.
- `the_energy_slot_converts_an_item`: one redstone is 10 000 J, and a buffer smaller than one
  conversion's output converts nothing (all-or-nothing).
- `the_conversion_tables_read_their_recipe_types`: the energy and chemical conversion tables read
  their own type (redstone → 10 000 J, gravel → 10 hydrogen) and nothing for an item with no
  conversion.

## 8. Verification

`cargo check -p mekanism-machines --all-targets && cargo test -p mekanism-machines -p
mekanism-machine-screens && cargo clippy -p mekanism-machines -p mekanism-machine-screens
--all-targets -- -D warnings -A clippy::needless_bool`, run in a clean Linux sandbox.
No vanilla parity harness covers this crate (it is Mekanism-only behaviour, not vanilla's), so
`tools/parity.py` was not run.
