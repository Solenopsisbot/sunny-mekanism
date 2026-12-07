# Porting ledger: package E2 — the chemical machines

Upstream: `mekanism-src/src/main/java/mekanism/common/tile/machine/`
(Mekanism 10.8.0, branch `26.3`). MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts with
Mekanism's notice.

Package E2 of [../mekanism-map.md](../mekanism-map.md) §4: eight files, 1 328 Java lines — the two
item-and-chemical chambers, the oxidizer, the crystallizer, the infuser, the washer, the dissolution
chamber and the isotopic centrifuge. Rust lives in `crates/mekanism-chemical-machines`, on package
E1's `crates/mekanism-machines`.

Method for the counts:

```sh
cd mekanism-src/src/main/java/mekanism/common/tile/machine
wc -l TileEntity{ChemicalInjectionChamber,PurificationChamber,ChemicalOxidizer,ChemicalCrystallizer,ChemicalInfuser,ChemicalWasher,ChemicalDissolutionChamber,IsotopicCentrifuge}.java | tail -1
cd crates/mekanism-chemical-machines && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. Where the port went

| Mekanism | Lines | Target | Note |
|---|---:|---|---|
| `TileEntityChemicalInjectionChamber` | 38 | `chambers::Chamber::injection_chamber` | `mekanism:injecting`; the advanced electric frame is E1's |
| `TileEntityPurificationChamber` | 38 | `chambers::Chamber::purification_chamber` | `mekanism:purifying`; same frame |
| `TileEntityChemicalOxidizer` | 179 | `oxidizer::Oxidizer` | one item in, a tank out, 100 ticks |
| `TileEntityChemicalCrystallizer` | 180 | `crystallizer::Crystallizer` | a tank in, one item out, 200 ticks |
| `TileEntityChemicalInfuser` | 216 | `infuser::Infuser` | three tanks, orderless pair, exponential |
| `TileEntityChemicalWasher` | 219 | `washer::Washer` | fluid + chemical in, chemical out, exponential |
| `TileEntityChemicalDissolutionChamber` | 261 | `dissolution::DissolutionChamber` | item + chemical in, chemical out, per-tick acid, `used_so_far` |
| `TileEntityIsotopicCentrifuge` | 197 | `centrifuge::Centrifuge` | chemical in, chemical out, exponential |

Nothing was dropped: all eight are behaviour over E1's `ProgressMachine` loop, and each Java class's
own half is the recipe type, the tanks, the slot rules and the saved fields.

## 2. What each machine writes over E1's base

The four pieces E1's `PORTING.md` §"Shared base for E2–E4" names, as they came out:

1. **A `MachineRecipe` implementation over a `Held<R>` wrapper.** E1 implements `MachineRecipe` for
   the B5b recipe structs (`BasicCompressingRecipe`, `BasicCombinerRecipe`, …) inside
   `mekanism-machines`, which owns the trait. E2's crate cannot: Rust's orphan rule forbids
   implementing a foreign trait for a foreign type. [`recipe::Held`] is the one-field wrapper that
   forwards every recipe trait (`MekanismRecipe`, `SingleInputRecipe`, `TwoInputMekRecipe`,
   `ItemStackChemicalToObjectRecipe`, `OrderlessTwoInputRecipe`, the family markers) to the recipe
   inside it, by blanket impls. A machine's `MachineRecipe` impl is then only its lookup and its
   cached-recipe shape — the same two things E1's machines write.
2. **A constructor** over `Machine::with_recipes`: the block id, the tracked errors (Java's own
   lists, or E1's `Machines::ELECTRIC_ERRORS`/`ADVANCED_ELECTRIC_ERRORS` where the layer declares
   them), the base ticks, the `MachineSlots` at Java's coordinates and the `Upgrades`. The chambers
   reuse `advanced::advanced_slots` and `Machine::with_used_so_far`; the three exponential machines
   chain `Machine::with_exponential_speed`.
3. **A `tick`** that forwards to `ProgressMachine::tick` — one line for every machine of the eight,
   because the extra container fills are the base's now.
4. **A readout** for package D5a's screens: `readout::{chemical_view, fluid_view}` build the
   `TankView` each chemical gauge and the washer's fluid gauge ask for, and
   `ProgressMachine::readout` (E1's) is the `MachineReadout`.
5. **The client half of the menu values** (wiring round 7, `docs/gaps/port-w34.md`):
   `readout::{menu_chemical_view, menu_fluid_view}` are the same two views over the menu's tracked
   values, and `readout::{elements, tracked_slots, menu_plan}` are the three answers a family gives
   the core mod (`MachineFamily::elements`/`tracked_slots`). Both halves come from one layout: they
   build the machine the menu belongs to and read `Machine::menu_plan()` and the capacities of the
   tanks it built, so no slot is written down twice.

## 3. Shape decisions

1. **One kind per recipe type, not one enum across the chambers.** E1's `AdvancedKind` tells its
   three `BasicItemToItem` machines apart because they share one recipe struct. The chambers run two
   *different* recipe structs, so their `MachineRecipe::Kind` is `()`, and the machine value's type
   (`Chamber<Held<BasicInjectingRecipe>>` vs `Chamber<Held<BasicPurifyingRecipe>>`) is the
   difference — the compiler refuses to run one chamber's cache for the other. `AdvancedKind` in
   `mekanism-machines` therefore still has exactly one variant; adding `Injecting`/`Purifying` to it
   would let `AdvancedMachine::new(AdvancedKind::Injecting, …)` build a machine over
   `BasicCompressingRecipe` that silently runs the compressing cache.
2. **The output tank is a field and a `MachineSlots` entry.** A chemical out-machine has no item
   output, so `MachineSlots::output` is `None` and the drain slot is `chemical_output` with its
   `output_tank`; the same for the washer's second chemical input (`secondary_chemical` +
   `secondary_tank`) and its fluid slot (`fluid`, `fluid_output`, `fluid_tank`). Those six fields are
   the base change this package made (commit `e2: base: the containers a chemical machine adds`).
3. **The tanks validate each other through a `OnceLock`, as E1's combiner does.** Java reads the
   tile's fields from the validator closures; the port hands each closure the other tank's cell, so
   an insert predicate asks what the other tank really holds. The infuser's two input tanks do this
   in both directions; the washer's chemical tank and fluid tank do it with one cell each.
4. **The exponential machines are a base flag, not a subclass.** `SharedTicks` carries
   `exponential` and `baseline_operations`; `Machine::with_exponential_speed` sets the flag and
   recalculates, `EnergyTile::upgrade_info_is_exponential` answers `SPEED`, and
   `ProgressMachine`'s cached recipe reads `baseline_max_operations` instead of
   `operations_per_tick` — which is Java's `setCommonSettings` override in
   `TileEntityExponentialMachine`. `operations_per_tick` stays the progress machine's own number,
   because the energy container's buffer multiplier reads it
   (`MachineEnergyContainer.calculateBufferMultiplier`).
5. **The saved chemical total is E1's `used_so_far`.** The chambers and the dissolution chamber call
   `Machine::with_used_so_far`; the per-tick shape reads and writes it through `constant_use` exactly
   as E1's compressor does.
6. **The washer's lookup uses the second index.** Java's `findFirstRecipe(level, fluid, chemical,
   false)` chooses the chemical's bucket, which is `DoubleInputCache::find_first_recipe_using(…,
   false)`; the default `find_first_recipe` would scan the fluid's bucket instead, which returns a
   recipe that a different bucket order can change after a reload.

## 4. Deviations from Java

1. **The core mod owns the block parts.** Its E2 family binds the recipe slots to the block
   container and provides the upgrade window. The side configuration and ejector are constructed
   by the common machine part. See [N26](../../docs/gaps/port-n26.md) for the handler and save paths.
2. **`useStatisticalMechanics()` is not ported.** The injection chamber, the purification chamber and
   the dissolution chamber read `MekanismConfig.usage.randomizedConsumption` and, when it is on,
   replace the constant chemical usage with `StatUtils.inversePoisson(mean)`. The port's `Upgrades`
   frame does not carry that config value, so every machine drains its chemical with
   `constantUse` — Mekanism's default (`randomizedConsumption` is false). Row in
   [docs/gaps/port-e2.md](../../docs/gaps/port-e2.md).
3. **The centrifuge's radioactive escape hatch is missing its radioactivity test.** Java's input tank
   extracts externally when the output tank is empty *and* the chemical is radioactive
   (`MekContainerHelper.radioactiveInputTankPredicate`); the port's `canExtract` predicate has no
   host, so it cannot read the chemical data map. The port allows the external extraction whenever
   the output tank is empty. Row in [docs/gaps/port-e2.md](../../docs/gaps/port-e2.md).
4. **`dump()` returns the amount it emptied.** Java's `ContainerType.CHEMICAL.dumpOrClearContents` is
   void and tells the client through a container packet; `handlers::dump_tank` returns the units so a
   caller can build the same interaction result without B9's container types — E1's
   `Infuser::dump` records the same deviation.
5. **The chemical gauge's icon and tint are absent.** `readout::chemical_view` reports the resource
   name, amount and capacity but no sprite or tint: Java asks the chemical's own `Chemical.getIcon`
   and `getTint`, a datapack registry entry this crate cannot reach. The washer's fluid gauge has the
   same hole for its name (`Fluid#getDescriptionId`). Rows in
   [docs/gaps/port-e2.md](../../docs/gaps/port-e2.md).
6. **`getEnergyUsage`/`dumpChemical` (the computer peripheral methods) are not ported**, as in E1:
   computer integration is its own package.
7. **`hasItemOutput()` only decides experience bookkeeping in Java** (`RecipeCacheLookupMonitor`'s
   `recipesUsed` save/load, which B7's port leaves out), so the port does not carry the flag; the
   machine's slots say the same thing.
8. **A client gauge reads an amount and not what is in the tank** (wiring round 7): Java's
   `SyncableLargeResourceStack` sends the stack's *type* as a payload (`ResourceStackPropertyData`)
   and Sunrise's menu data has no channel for one (B9's row 2), so a client screen's gauge has the
   level and the amount and no name, sprite or tint. `docs/gaps/port-w34.md` carries the
   consequence and what it waits on.
9. **The crystallizer's ore preview draws no lines on a client.** `GuiCrystallizerScreen.IOreInfo`
   reads the tile's tank (`inputTank.resource()`) and its cached recipe; the tank's type is the same
   payload and a client has no recipe cache for a chemical it cannot name, so `readout::ore_info`
   answers nothing. Java draws the same empty box while the tank is empty
   (`GuiCrystallizerScreen.getRenderStrings`).
10. **The exponential machines' progress pair is the port's.** Java's
    `TileEntityExponentialMachine` extends `TileEntityRecipeMachine` and tracks `getEnergyUsed`
    instead of the progress pair; the port builds every E2 machine on `ProgressMachine`, so the pair
    travels and `getEnergyUsed` does not (W32's `docs/gaps/port-w32.md` row for it). Two slots wider
    than Java's count, one narrower.
11. **A screen's builder builds the machine it belongs to.** `readout::elements` constructs the
    machine (no upgrades, `recheck_offset` 0) at registration to read its plan and its tanks: a
    client has no tile, and this is the only way to have one layout. It allocates once per menu, in
    `Hooks::register`, and never on a frame.

## 5. Tests

`src/tests.rs`, all passing (`cargo test -p mekanism-chemical-machines`), with expected values from
Mekanism's own rules and its config defaults:

- `an_injecting_operation_drains_its_chemical_per_tick`: 200 units over 200 ticks, one a tick,
  `used_so_far` 1 after one tick and 0 when the operation finishes.
- `each_chamber_runs_only_its_own_recipe_type`: the purification chamber refuses the injection
  chamber's item and turns gravel + oxygen into sand in 200 ticks.
- `the_oxidizer_fills_its_tank_from_one_item`: nothing before tick 100, 10 units of hydrogen on it,
  and the item consumed.
- `the_crystallizer_takes_its_chemical_once`: 100 of the tank's 250 units at the end, stone out.
- `the_infuser_accepts_its_two_chemicals_in_either_order`: hydrogen + oxygen makes water vapour with
  the tanks either way round, 2 units for one operation.
- `the_washer_needs_both_its_fluid_and_its_slurry`: 5 mB of water and one hydrogen for one oxygen;
  water alone makes nothing.
- `the_dissolution_chamber_drains_its_acid_per_tick`: one of 100 a tick over 100 ticks, the saved
  `used_so_far`, 5 units of the recipe's output.
- `the_centrifuge_is_exponential`: one operation a tick at base speed; two speed upgrades keep the
  operation at one tick and run four operations, `baseline_max_operations` 4.
- `the_tanks_and_slots_follow_the_recipe_type`: `containsRecipeB` on the chamber's tank,
  `containsRecipe` on its input slot, and the dissolution chamber's `containsRecipeBA`/`A` pair.
- `an_unpowered_machine_waits_for_energy`: no energy pauses the cache and lights
  `NOT_ENOUGH_ENERGY`; charging it runs.
- `the_energy_rates_are_the_config_s_defaults`: the seven `MekanismConfig.usage` values (15, 15, 10,
  5, 16, 15, 8 J/t), and an idle machine spends nothing.
- `an_exponential_machine_charges_per_operation`: four operations cost four times the rate
  (`setConsumeEnergyPerOperation`, which is `true` for these machines).
- `the_eight_menus_track_the_slots_their_files_declare`: Java's own count per menu beside the port's
  (`8 + tanks + lamps + progress 2 or getEnergyUsed 1` against
  `12 + 2 × tanks + lamps`), and `readout::tracked_slots`, which is the menu file's `data_slots`.
- `each_machines_tracked_values_come_back_on_the_client`: per machine, `track_container` →
  `take_all()` → `MenuValues`, with Java's reads (the energy container's three values, the redstone
  mode, one lamp per tracked error, the progress pair and `getActive`), and
  `getScaledProgress` = `operatingTicks / ticksRequired`.
- `the_tanks_travel_in_the_tiles_own_order`: the infuser's left/right/centre decode back into the
  same three amounts, and its screen's three gauges read the indices Java places them at.
- `each_chemical_screens_elements_are_the_ones_java_adds`: `readout::elements` per menu mounts the
  power bar, the energy tab, the arrow and one gauge or bar per tank
  (`crates/mekanism-machine-screens/src/chemical.rs`'s table).

## 6. Verification

`cargo check -p mekanism-chemical-machines --all-targets && cargo test -p
mekanism-chemical-machines` plus clippy, run in a clean Linux sandbox, with
`-p mekanism-machines` added while the base changes were still on this branch. Wiring round 7 added
`-p mekanism` (the family's `elements`/`tracked_slots` and the eight menu files), and
`crates/mekanism-screens` to the manifest for `ScreenElements`/`ElementSources`
(`docs/briefs/wiring-7.md`'s edge; `mekanism-screens`' 23-crate closure holds no machine crate, so
the edge cannot close a cycle). No vanilla parity harness covers this crate (Mekanism-only
behaviour, not vanilla's), so `tools/parity.py` was not run.
