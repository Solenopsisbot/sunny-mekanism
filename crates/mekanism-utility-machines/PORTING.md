# Porting ledger: package E3d — the utility machines

Upstream: `mekanism-src/src/main/java/mekanism/common/` — `tile/machine`
(the eight files this package owns) and `content/oredictionificator` (Mekanism 10.8.0, branch
`26.3`). MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts with Mekanism's notice.

Package E3d of [../mekanism-map.md](../mekanism-map.md) §4: the second half of map package E3.
E3c ports the other half (pump, plenisher, separator, condensentrator, stabilizer, reaction
chamber, nucleosynthesis, solar activator) in `crates/mekanism-transfer-machines`. Rust lives in
`crates/mekanism-utility-machines`.

Method for the counts:

```sh
cd mekanism-src/src/main/java/mekanism/common
wc -l tile/machine/TileEntity{NutritionalLiquifier,Oredictionificator,PaintingMachine,PigmentMixer,ResistiveHeater,PigmentExtractor,SeismicVibrator,FuelwoodHeater}.java | tail -1
find content/oredictionificator -name '*.java' | xargs wc -l | tail -1
cd crates/mekanism-utility-machines && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. Where the port went

| Mekanism | Lines | Target | Note |
|---|---:|---|---|
| `tile/machine/TileEntityNutritionalLiquifier.java` | 299 | `liquifier::NutritionalLiquifier` | the fluid tank, the container drain slot, and `createDynamicRecipe` (a recipe per food, memoised — §3.2) |
| `tile/machine/TileEntityOredictionificator.java` | 233 | `oredictionificator::Oredictionificator` | the filter manager, the tag questions, the rewrite tick |
| `tile/machine/TileEntityPaintingMachine.java` | 226 | `painting_machine::PaintingMachine` | the pigment tank's pair rule, the per-tick chemical |
| `tile/machine/TileEntityPigmentMixer.java` | 221 | `pigment_mixer::PigmentMixer` | two input tanks + an output tank, either-side lookup, exponential speed |
| `tile/machine/TileEntityResistiveHeater.java` | 210 | `resistive_heater::ResistiveHeater` | the adjustable energy container, the heat capacitor, the sound scale |
| `tile/machine/TileEntityPigmentExtractor.java` | 184 | `pigment_extractor::PigmentExtractor` | one item in, one pigment out |
| `tile/machine/TileEntitySeismicVibrator.java` | 157 | `vibrator::SeismicVibrator` | the energy tick, the two-second game event, `activeVibrators` |
| `tile/machine/TileEntityFuelwoodHeater.java` | 126 | `fuelwood_heater::FuelwoodHeater` | the fuel slot, the burn → heat step |
| `content/oredictionificator/OredictionificatorFilter.java`, `OredictionificatorItemFilter.java` | 348 | **package E21's** `mekanism_content::filter::oredictionificator` | not re-ported: the filter, its save format and its `getResult`/`next`/`previous` are already there, and `filter::FilterManager` is the manager |

Nothing was dropped: all eight tiles are behaviour over E1's base (`Machines` + `ProgressMachine`)
or over a plain tile state.

## 2. What each kind of machine writes

- **Recipe machines** (`liquifier`, `painting_machine`, `pigment_mixer`, `pigment_extractor`) are the
  three pieces E1's `PORTING.md` §"Shared base for E2–E4" describes: a `MachineRecipe` impl (the
  lookup and the cached-recipe shape), a constructor over `Machine::with_recipes`, and a `tick`
  that forwards to `ProgressMachine::tick` (or `tick_with`, see §3.1).
- **The heaters and the vibrator** are `TileEntityMekanism` users with no recipe loop, so they are
  not `Machine`s: each holds its own `TileFacts` + `SharedState` (the active flag and the redstone
  mode), an energy container (`MachineEnergyContainer::input` / `ResistiveHeaterEnergyContainer`
  over `mekanism_machines::base::EnergyTile`), its slots, and — for the heaters — a
  [`heat::HeatTile`] over package B2's `BasicHeatCapacitor`.
- **The oredictionificator** is a plain tile with an `InputInventorySlot`/`OutputInventorySlot` and
  package E21's `FilterManager`; its own code is `filterable_tags`/`is_possible_filter`/
  `is_valid_target` and the extract-insert tick.

## 3. Shape decisions

### 3.1 A machine's own container steps run between the fills and the cache

Java's machines do their own slot work in `onUpdateServer` and then call
`recipeCacheLookupMonitor.updateAndProcess`: the liquor moves a filled container to its output, the
mixer fills two tanks and drains a third, the extractor drains its tank into a container. E2's
`Machine::fill_containers` covers the *standard* steps (energy, chemical in, chemical out, fluid in),
so the machines whose steps it already covers tick with `ProgressMachine::tick`, and
`ProgressMachine::tick_with(host, before_cache)` is the seam for a step it does not (the liquor's
fluid *drain* slot, whose output goes to an inventory slot rather than to the tank's item).

### 3.2 The liquifier's dynamic recipe is a per-item memo, not a per-lookup build

`createDynamicRecipe` builds a `BasicLiquificationRecipe` from the food's `minecraft:food`
nutrition and its `minecraft:use_remainder`, every time `findFirstRecipe` runs. `MachineRecipe::find`
has no host, so it cannot read an item's components; the port keeps a process-wide
`ItemKey → Option<Arc<BasicLiquificationRecipe>>` memo (`liquifier::food_recipes()`), which the
liquifier's tick and its input slot's validator fill from the host once per item. The recipe for an
item is the same either way; the memo also remembers a non-food as `None` so the host is asked once.

### 3.3 The oredictionificator's filter cache is edited through the manager

`OredictionificatorItemFilter::get_result` mutates the filter (it caches the converted item and can
fall back to the tag's first member), which is Java's design; the port's `FilterManager` hands out
`&[FilterKind]`, so `FilterManager::edit_filter(index, f)` (added to `mekanism-content` by this
package) runs `f` on the filter and files it back into the manager's set. The manager's enabled
index list does not depend on a filter's contents, so the order and the enabled set are unchanged.

### 3.4 The config's invalidation listener sets a flag

Java's `ODConfigValueInvalidationListener` rechecks every filter's validity the moment the config
value is invalidated. The port's callback has no host, and `check_validity` needs the tag contents,
so the callback sets an `AtomicBool` (`config_changed`) that the next tick consumes: same answer,
one tick later. `set_removed` drops the callback.

## 4. Deviations from Java

1. **Item inventories and upgrade windows.** `content/e3d.rs` maps each menu to the handler
   returned by `UtilityMachine::container_slots`. The engine persists those slots under `Items`.
   The block entity's save host writes the upgrade component's own slots under
   `component_upgrade.items`. The shared item provider uses the handler's insertion and extraction
   predicates. See `docs/gaps/port-n28.md` for the Java references and remaining predicate work.
2. **The oredictionificator's input slot asks `hasFilterableTags`, not `hasResult`.** Java builds the
   slot with `(itemType, _) -> hasResult(filterManager.getEnabledFilters(), itemType)` as its insert
   predicate and `this::hasFilterableTags` as its validator. The port's slot API
   (`InputInventorySlot::at_validated`) has one host-aware predicate, so it takes the validator — an
   item with a tag the config allows — and leaves the pair answer to the cache rebuild. The
   observable difference is a slot that accepts an item no enabled filter matches and then makes no
   progress.
3. **The oredictionificator's filters are refreshed on a tick, not at the moment Java refreshes
   them.** `writeSustainedData`'s filters come back without tag contents (`deserialize` has no
   `TagContentLookup`), so `load` sets `config_changed` and the first tick after it calls
   `FilterManager::check_oredictionificator_validity` and `refresh_oredictionificator_tags`'s
   equivalent. Java's `worldTickHandler.flushTagAndRecipeCaches` loop is the same refresh, one tick
   later.
4. **The fuelwood heater's fuel slot reads the effective fuel component through the host.**
   `FuelInventorySlot::for_fuel` takes `has_fuel`, which Java answers from
   `ItemResource#has(DataComponents.COOKING_FUEL)`; `has_cooking_fuel_component` reads the same
   component, prototype values and explicit removals included (`FuelInventorySlot.java:22–25`, P14).
5. **The resistive heater's `energy_usage` is saved by B1's container, not by `saveAdditional`.**
   `ResistiveHeaterEnergyContainer` writes `energy_usage` in its own `serialize_tag`
   (`ENERGY_USAGE`), which is where Java's `ContainerType.ENERGY.saveTo` writes it; the tile's
   `writeConfigurationData`/`setConfigurationData` (the item's config data) are
   [`ResistiveHeater::write_energy_usage`]/[`ResistiveHeater::set_energy_usage_from_tag`].
6. **`clientPiston` and the two update-packet fields are the core's.** The vibrator's piston frame
   ([`SeismicVibrator::client_tick`]) and the liquor's `lastPasteScale` are the animation state
   `writeReducedUpdatedTag` carries; the port exposes the numbers and leaves the packet to the core
   (`LATER(core)`).
7. **`getEnergyUsage`/`getEnergyUsed` (the computer peripheral methods) are not ported**, as in E1.
8. **The fuelwood heater's particles are not declared.** `BlockTileBuilder`'s
   `AttributeParticleFX(SMOKE, REDSTONE)` has no counterpart in `mekanism-blocks` yet
   (`AttributeParticleFX` is E10's).
9. **The upgrade component is built once per family, in the driver.** Java's `TileEntityMekanism`
   builds a `TileComponentUpgrade` for every block that declares `AttributeUpgradeSupport`
   (`TileEntityMekanism.java:325-334`). The port's [`UtilityMachine::build`] calls W50's
   `Upgrades::for_block(block_type)` and keeps the resulting component
   (`docs/briefs/wiring-10.md` § W50); the four recipe machines read it through their `Machine`,
   and [`UtilityMachine::tick_upgrades`] calls the kind's own `recalculateUpgrades`
   (`TileEntityProgressMachine.java:55-60`) on the install tick. The three blocks with no support
   (the vibrator, the oredictionificator and the fuelwood heater) carry `None`, as Java builds no
   component for them, and the resistive heater's own `Upgrades` stays `none(&[MUFFLING])` because
   its container is built inside its constructor — muffling changes nothing the port reads
   (`docs/gaps/port-w51.md`).

## 5. The base changes this package made

Every one is in `mekanism-machines` unless it says otherwise, and each is general:

| Change | Why every machine of these kinds needs it |
|---|---|
| `ProgressMachine::tick_with(host, before_cache)` | a machine's own container step between the standard fills and the cache (§3.1) |
| `base::energy_attribute` → `pub` | an energy tile with no recipe loop (the heaters, the vibrator) builds its `EnergyTile` from the block type's own `AttributeEnergy` |
| `mekanism-content`: `FilterManager::edit_filter(index, f)` | a machine runs a filter's cached answer (`getResult`), which mutates the filter (§3.3) |
| `mekanism-blocks`: the `fuelwood_heater` and `oredictionificator` block types | C2's table never declared them, and a machine value needs its `&'static BlockType` |

E2 owns the exponential speed support (`Machine::with_exponential_speed`, `SharedTicks`'
`baseline_operations`) and the container fields these machines use (`MachineSlots`'
`chemical`/`secondary_chemical`/`chemical_output`/`output_tank`/`fluid*`); this package uses them
and adds none of its own.

## 6. Tests

`crates/mekanism-utility-machines/src/tests.rs`, plus the unit tests in `heat.rs`, `vibrator.rs` and
`oredictionificator.rs`. Expected values are Mekanism's own:

- `a_food_becomes_fifty_millibuckets_of_paste_a_nutrition` — `nutrition * 50` mB of
  `mekanism:nutritional_paste`, the ingredient is exactly that item, and a `use_remainder` becomes
  the optional item output.
- `a_food_without_nutrition_makes_no_recipe` — `isValidDynamic`'s `nutrition() > 0`.
- `the_food_memo_reads_a_host_once` — one host read per item, a non-food remembered as `None`.
- `a_resistive_heater_turns_its_energy_into_heat` — 100 J × `resistiveEfficiency` 0.6 = 60 units of
  heat over a 100-unit capacitor, 0.6 K above ambient; the air loss is reported, the neighbour loss
  is zero.
- `a_fuelwood_heater_spends_its_burn_in_heat_per_tick` — coal's 1600 furnace ticks halve to 800, one
  game tick spends `fuelwoodTickMultiplier` of them at `heatPerFuelTick` 400 each.
- `a_vibrator_spends_a_tick_s_energy` — the block type's usage leaves the buffer and the tile reads
  active only when the whole tick was paid for.
- `the_vibration_event_is_one_per_two_seconds` — `ticker % 40 == 0`, and a fresh tile's first tick
  is 1.
- `only_the_configured_namespaces_and_prefixes_can_be_filtered`,
  `only_filterable_tags_survive`, `a_filter_target_needs_both_a_bound_tag_and_a_configured_prefix`,
  `the_first_matching_filter_with_a_result_wins` — `isPossibleFilter`, `getFilterableTags`,
  `isValidTarget` and `getResult`.
- `a_simulated_capacitor_loses_heat_to_the_air`,
  `a_neighbouring_capacitor_takes_heat_through_the_side_it_is_on` — `ITileHeatHandler.simulate`'s
  two halves.

## 7. Verification

```sh
timeout 900 cargo check -p mekanism-utility-machines --all-targets
timeout 900 cargo test -p mekanism-utility-machines
cargo clippy -p mekanism-utility-machines --all-targets -- -D warnings -A clippy::needless_bool
```

run in a clean Linux sandbox. No vanilla parity harness covers this crate (Mekanism-only
behaviour), so `tools/parity.py` was not run.

## 8. The menu's values, and its screen on the client (wiring round 7, W36)

A machine's menu values are the block entity's, not the menu's: the part builds one `TrackedList`
per block entity from [`driver::UtilityMachine::track_container`], sizes the entity's data slots to
it and writes what moves each tick, and the engine broadcasts them to every open menu
(`docs/gaps/port-w32.md`). Each machine states the order once and both halves read it:

| Piece | Where |
|---|---|
| the values Java's base tracks, from the machine's facts, state, tanks, heat and energy | each machine's `menu_values` (`BaseValues`), or package E1's `Machine::menu_values` for the four recipe machines |
| the values the machine's own class adds | `EXTRA_VALUES` in `vibrator.rs` (none), `oredictionificator.rs` (`did_process`), `resistive_heater.rs` (the two losses, `getEnergyUsed`), `fuelwood_heater.rs` (the burn time, its maximum, the two losses) |
| the layout | `menu_shape` (the base shape plus `EXTRA_VALUES`), then `menu_plan` (`MenuPlan::of`) and `track_container` (`track` + `MenuPlan::track_extra`) |
| the client's read | `readout::menu_elements(menu)`: the plan, `MachineReadout::from_values`, `HeatReadout`, the tank views and the machine's own elements |

The heaters' `getHeat`/`getHeatCapacity` need a host-free read, so [`heat::HeatTile`] records the
pair in a [`heat::StoredHeat`] on every host-bearing call and the tracked getters read the
recording; the burn times, the two losses and `didProcess` are shared cells for the same reason
(`Arc<AtomicI32>`, `heat::F64Cell`, `Arc<AtomicBool>`), so a getter reads the tile's value and not a
copy (`docs/gaps/port-w36.md`).

`readout::menu_slots(menu)` is the width the menu file declares (`TrackedList::next_slot`), which
`crates/mekanism/src/content/menus.rs`'s `a_family_that_tracks_values_declares_exactly_them` checks
against the eight committed files.

Tests: `src/tests.rs`'s menu-value tests (each machine's slots against Java's order, the two
heaters' round trip through `take_all` and the client decode, the mixer's three tanks' order, and
`menu_plan` == the shape it tracks) and `src/readout.rs`'s element tests (each of the eight screens
built from the slots `take_all` spelled out, against the coordinates the Java class names).
