# Porting ledger: package E3c — the transfer machines

Upstream: `mekanism-src/src/main/java/mekanism/common/tile/machine/`
(Mekanism 10.8.0, branch `26.3`). MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts with
Mekanism's notice.

Package E3c of [../docs/mekanism-map.md](../docs/mekanism-map.md) §4 (the first half of map package
E3): eight files, about 2,600 Java lines — the electric pump, the fluidic plenisher, the electrolytic
separator, the dimensional stabilizer, the rotary condensentrator, the pressurized reaction chamber,
the antiprotonic nucleosynthesizer and the solar neutron activator. Rust lives in
`crates/mekanism-transfer-machines`.

Method for the counts:

```sh
cd mekanism-src/src/main/java/mekanism/common/tile/machine
wc -l TileEntity{ElectricPump,ElectrolyticSeparator,FluidicPlenisher,DimensionalStabilizer,RotaryCondensentrator,PressurizedReactionChamber,AntiprotonicNucleosynthesizer,SolarNeutronActivator}.java | tail -1
cd "crates/mekanism-transfer-machines" && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. Where the port went

| Mekanism | Lines | Target | Note |
|---|---:|---|---|
| `TileEntityElectricPump` | 442 | [`pump::ElectricPump`] | the world walk, the filter upgrade, the output to the handler above |
| `TileEntityFluidicPlenisher` | 348 | [`plenisher::FluidicPlenisher`] | the flood fill, `finishedCalc`, the node sets |
| `TileEntityElectrolyticSeparator` | 438 | [`separator::ElectrolyticSeparator`] | two output tanks, the dump modes, hydrogen's energy rule, `getEnergyUsed` |
| `TileEntityDimensionalStabilizer` | 340 | [`stabilizer::DimensionalStabilizer`] | the 5×5 chunk grid and its tickets |
| `TileEntityRotaryCondensentrator` | 320 | [`rotary::RotaryCondensentrator`] | the mode, two tanks, the exponential speed upgrade |
| `TileEntityPressurizedReactionChamber` | 261 | [`reaction::PressurizedReactionChamber`] | recipe duration and energy |
| `TileEntityAntiprotonicNucleosynthesizer` | 254 | [`nucleosynthesizer::Nucleosynthesizer`] | the recipe's duration as the operation's ticks, the energy-as-speed monitor |
| `TileEntitySolarNeutronActivator` | 213 | [`solar::SolarNeutronActivator`] | the production rate as ticks and operations, no energy buffer |

## 2. What the base gives these machines

Package E1's base is the whole frame; E3c adds only what a machine that touches the world or a
second container needs:

| Piece | Where it comes from | What E3c adds |
|---|---|---|
| `base::Machine` (state, errors, progress, energy, slots, upgrades, save keys) | `mekanism-machines` | nothing |
| `recipe::ProgressMachine<R>` (the cache loop) | `mekanism-machines` | [`recipe::upcoming_recipe`], which reads the recipe *before* the cache rebuilds so a recipe's own numbers apply on the tick that changes it |
| `MachineSlots` (input, output, chemical slot and tank, second chemical slot and tank, chemical output slot and tank, fluid slot, fluid output, fluid tank) | `mekanism-machines` (E2's commit) | nothing: every E3c container is one of those fields |
| exponential machines (`Machine::with_exponential_speed`, `SharedTicks::baseline_max_operations`) | `mekanism-machines` (E2's commit) | nothing: the rotary is `.with_exponential_speed()` |
| `handlers::{Item,Chemical}{Input,Output}Slot` | `mekanism-machines` (E1) | [`handlers`]: the fluid input and output and the chemical output over an owned tank, plus the separator's two-tank and the reaction chamber's item-and-tank outputs |
| the recipe shapes | `mekanism-recipes` (B6) | nothing: `OneInputCachedRecipe`, `RotaryCachedRecipe`, `PressurizedReactionCachedRecipe`, `ItemStackConstantChemicalToObjectCachedRecipe` |
| the recipe types | `mekanism-recipe-lookup` (B7) | nothing: `separating`, `rotary`, `reaction`, `nucleosynthesizing`, `activating` |
| chunk tickets | `mekanism-tile::component::chunk_loader` (C4) | nothing: the stabilizer registers `mekanism:chunk_loader`'s controller and holds its chunks with `set_mod_forced` |

## 3. Shape decisions

1. **A machine that walks the world takes its place, not a level.** `getLevel()`/`getBlockPos()` are
   tile state the base has never carried, so the tick takes a [`place::MachinePlace`] (level plus
   position) that the block entity fills in. Every walk is bounded per tick exactly as Java's is:
   the pump visits the block below plus at most `1 + 6n` for `n` recurring nodes, and the plenisher
   one node plus its five neighbours.
2. **The world read is split from the decision.** `pump::source_at`/`plenisher::block_facts` read
   the level; `pump::pumpable` and `plenisher::replaceable_by` decide from plain values. That is
   what the brief asks (host reads at the edge) and it is what makes the rules testable, because
   `FakeHost` answers no block-state facts yet.
3. **A recipe's own numbers are applied from `upcoming_recipe`.** Java's `onCachedRecipeChanged`
   runs inside `updateAndProcess`, between building the cache and processing it; package B7's hook
   (`RecipeMachine::on_cached_recipe_changed`) cannot reach the machine's fields from inside the
   loop. A machine therefore asks [`recipe::upcoming_recipe`] at the top of its tick: the cache's
   own recipe while its input still matches, and a fresh lookup when the cache is empty or its input
   stopped matching — which is exactly the recipe the rebuild this tick will find. So the separator's
   energy multiplier and the reaction chamber's duration and energy apply on the tick the recipe
   changes, not the tick after.
4. **The rotary's direction is `MachineRecipe::Kind`.** `find` and `cached` see only the base
   machine, and `Kind` is the per-tick parameter they get; the cached recipe's own mode supplier is a
   second handle on the same `Arc<AtomicBool>`, so both are updated by one `set_mode`.
5. **The pump's node order is its own stream.** Java shuffles with `Collections.shuffle` over a
   static random; the port keeps a `LegacyRandomSource` per pump, as package B7's cache slots do, so
   the world's draw order is never touched and a test is reproducible.
6. **The plenisher's used set is a `HashSet` and its active set a `Vec`.** Java's are
   `ObjectOpenHashSet` and `ObjectLinkedOpenHashSet`; the active set's insertion order is the only
   iteration order that matters (the fill takes the first node it can reach), and `contains` on the
   used set must stay O(1) because `general.maxPlenisherNodes` defaults to 4,000.

## 4. Deviations from Java

1. **Three machines' energy containers are B1's own classes.** `Machine::with_energy_spec`
   (`mekanism_machines::base::EnergySpec`) builds the container Java builds:
   `ElectroSeparatorEnergyContainer` for the separator, `MachineEnergyContainer.input` with the
   reaction chamber's `base + recipeEnergyRequired` calculator, and `StabilizerEnergyContainer` for
   the stabilizer. The policy questions those containers ask their tile (`isMakingHydrogen`,
   `getChunksLoaded`, the recipe's multiplier or its added energy) are
   `mekanism_machines::base::EnergyReadings`, which each machine writes before it asks the container
   to recalculate (`Machine::refresh_energy`). Every other machine keeps the base container, so no
   number changed for them; the stabilizer's buffer now follows
   `StabilizerEnergyContainer.calculateMaxEnergy` whether or not an energy upgrade is installed
   (`StabilizerEnergyContainer.java:36-42`), where the port had special-cased the empty case.
2. **`canFunction`'s half beyond redstone is not wired yet.** The shared frame's gate is redstone
   alone, so the separator's "both sides are at their dumping-excess target" rule is computed
   (`ElectrolyticSeparator::function_allowed`) but the cache cannot read it, and the solar
   activator's sun check needs the same gate. Base gap, with its shape, in
   [docs/gaps/port-e3c.md](../../docs/gaps/port-e3c.md).
3. **Three base pieces were added for these two machines, and the archetypes use them.**
   `ProgressMachine::process(host) -> bool` is the recipe loop without the container fills, answering
   whether a recipe ran: the nucleosynthesizer reads its buffer between the fills and the loop, runs
   the extra operations its stored energy pays for, and reports what the tick spent.
   `Machine::set_ticks(ticks, operations)` and `Machine::set_function_gate(allowed)` are the
   activator's, whose operation length is its production rate rather than its recipe's and whose
   `canFunction` is `canSeeSun`; and a block type that declares no `AttributeEnergy` now gets a zero
   `EnergyAttribute`, so a machine that runs on sunlight has an inert buffer nothing can charge.
4. **The plenisher's `canReplace` asks the block-level tests, not the block's answer.**
   `BlockState.canBeReplaced(Fluid)` and `LiquidBlockContainer.canPlaceLiquid` are block behaviour;
   Sunrise's mod API exposes `replaceable` and `is_liquid_block_container` (mod API, `block_states`)
   and leaves the fluid-specific answers to a hook. The consequence is a waterlogged block that a
   `canPlaceLiquid` would have refused and the fluid's own `canBeReplaced` exceptions
   ([docs/gaps/port-e3c.md](../../docs/gaps/port-e3c.md)).
5. **The radioactive input tanks lose the radiation half of their extraction rule.** Java's
   predicate is `!external || (outputTank.isEmpty() && radiationEnabled && type.isRadioactive())`;
   the tank's extraction predicate is handed no host, so the port keeps the empty-output half
   ([docs/gaps/port-e3c.md](../../docs/gaps/port-e3c.md)).
6. **`LightLevelUtils.getSunBrightness` is recomputed from the day time and the weather.**
   `EnvironmentAttributes.SKY_LIGHT_FACTOR` is not exposed (package A6's gap); the port runs the
   attribute's own formula over `level.day_time` and `level.weather`, so a fixed-time dimension and
   the rain and thunder penalties behave as they do in game.
7. **The computer peripheral methods are not ported** (`reset`, `setLeftOutputDumpingMode`, …). They
   are the core mod's integration surface, as in E1.
8. **The redstone level's `ContainerType` scale is computed where it is read.** Java asks
   `ContainerType.FLUID.getRedstoneSignalFromContainer`; the port computes the same
   `amount * 15 / capacity` in the machine, because `ContainerType` is the core mod's (C4/B9).
9. **The upgrade component is the core mod's, and the family ticks it.** Java's
   `TileEntityMekanism` builds a `TileComponentUpgrade` from the block's
   `AttributeUpgradeSupport` (`TileEntityMekanism.java:325-334`) and `setUpgrades` calls the class's
   own `recalculateUpgrades`. The port's machines take W50's `Upgrades::for_block(block_type)`
   (`docs/briefs/wiring-10.md` § W50), and `crates/mekanism/src/content/e3c.rs`'s
   `TransferMachine::recalculate_upgrades` dispatches to the four classes that override it — the
   pump, the separator, the plenisher and the stabilizer — or to the base machine's method, which is
   `TileEntityProgressMachine.recalculateUpgrades`'s own numbers. The separator's override is its
   dump rate alone: the machine is exponential, so a speed upgrade doubles `baselineMaxOperations`
   and does not shorten a tick (`TileEntityExponentialMachine.java:64-69`). The support tags are
   the compiled-in table (`mekanism_api::upgrade::tag_members`), not a copy in the family file.

## 5. Tests

The tests in `src/tests.rs` use Mekanism's own numbers and keep the world reads at the edge (a test
hands the pump a `SourceBlock` and the plenisher a `BlockFacts`), because `FakeHost` answers no
block-state facts:

- the pump's output rule: water with a filter is heavy water at `general.pumpHeavyWaterAmount` (10 by
  default), everything else is one bucket of itself
- only water and lava have an infinite-source game rule
- `getTicks(19, 4, 8)` is six ticks, and the output rate is `256 × (4 + 1)`
- the pump takes the source below, remembers the node and the fluid, refuses a flowing block and a
  second fluid until it resets, and takes nothing when the tank has no room for a whole block
- the tank asks for heavy water's configured amount, not a bucket, once it holds heavy water
- a `HIGH` redstone mode with no signal spends nothing
- the pump saves and loads `progress`, `fluid` and `recurring_nodes`
- `canReplace`: air always, a source only while mapping, a flowing block always, a used node never
- the plenisher's operation ticks and its `finishedCalc` when nothing below accepts the fluid
- four speed upgrades take the plenisher's operation to six ticks
- the plenisher saves `progress`, `finished` and `used_nodes`
- the fill's five neighbours are all but `up`
- the separator's `GasMode` cycle and its saved names; a water recipe makes hydrogen and pays the
  block type's usage; speed upgrades double the exponential baseline and the buffer; the tick's
  spent energy is `getEnergyUsed` (`energy_used`), which is the energy tab's `USING` line
- the stabilizer's centre cell, a radius's ring, the two-chunk limit, its chunk set, its per-chunk
  energy and its twenty-five-byte grid
- the reaction chamber takes its recipe's duration as base ticks and its energy on top of the block
  type's usage
- the nucleosynthesizer takes its recipe's `duration` as the operation's ticks, trades energy for
  speed (`energy_used` reports what the tick spent, `process_rate` is above one with a full buffer)
  and saves `used_so_far`
- the solar activator's rate settings (`ceil(1/rate)` ticks below one operation a tick, `(int)rate`
  operations above, none at zero), the sun's brightness curve (full at noon, dark at midnight, rain
  and thunder each cost 5/16), and its zero-energy buffer

## 6. Verification

`cargo check -p mekanism-transfer-machines --all-targets && cargo test -p
mekanism-transfer-machines && cargo clippy -p mekanism-transfer-machines --all-targets -- -D
warnings -A clippy::needless_bool`, run in a clean Linux sandbox. No vanilla parity
harness covers this crate (Mekanism-only behaviour, not vanilla's), so `tools/parity.py` was not
run.

## 7. The menu's values (round 7's W35)

Every machine states its tracked list once and both halves read it: `track_container` tracks the
base tile's values (`Machine::menu_values`) and then the class's own, in Java's order, and returns
the `MenuPlan`; `menu_plan` tracks the same list into a throwaway list for the client's decode; and
`add_elements` builds the Java screen's elements over `MenuValues` — no tile, no host.

| Machine | Own values | Where |
|---|---|---|
| electric pump | `usedEnergy` | [`pump::ElectricPump::track_container`], [`USED_ENERGY`] |
| fluidic plenisher | `finishedCalc`, `usedEnergy` | [`plenisher::FluidicPlenisher::track_container`] |
| electrolytic separator | `getEnergyUsed`, `dumpLeft`/`dumpRight` as `GasMode.BY_ID` ids | [`separator::ElectrolyticSeparator::track_container`], [`separator::ENERGY_USED`], [`separator::dump_mode_from_id`] |
| rotary condensentrator | `getMode` | [`rotary::RotaryCondensentrator::track_container`] |
| antiprotonic nucleosynthesizer | `getEnergyUsed` | [`nucleosynthesizer::Nucleosynthesizer::track_container`] |
| dimensional stabilizer | the 5×5 `loadingChunks` grid | [`stabilizer::DimensionalStabilizer::track_container`], [`stabilizer::CHUNK_LOAD_NAMES`] |
| pressurized reaction chamber, solar neutron activator | none: the base list alone | their `menu_plan` |

A machine's own scalar that the menu reads is read by name at the broadcast, through the list's
attached reader (W41's seam, `MenuPlan::track_machine`): the separator's `clientEnergyUsed` is a
plain field `menu_value` answers. The values the screens' own closures read are the cells those
closures share: the pump's and the plenisher's flags are `Arc<AtomicBool>`, the nucleosynthesizer's
`clientEnergyUsed` an `Arc<AtomicI32>`, the separator's modes a `DumpModes` cell each mode setter
publishes, and the stabilizer's grid a `Mutex<LoadingGrid>` that `set_chunk_loading_at` publishes.

The fluid tanks of the pump, plenisher, separator and rotary, and the reaction chamber's two
chemical tanks, are declared to the tracked list with `with_fluid_tank_order`/`with_chemical_tank_order`:
those machines have no `with_fluid` call (they generate or slot-fill their tanks), and the list is
the only thing a menu reads.

The menu files' `data_slots` are the port's widths (15, 16, 27, 24, 25, 19, 20, 37), and
`crates/mekanism/src/content/menus.rs` checks each against `MachineFamily::tracked_slots`.
`docs/gaps/port-w35.md` records what is not tracked (a tank's type and capacity, the pump's
`activeType`) and the shared-cell deviation with its proposed API.

The element builders take `mekanism-screens` (the seam's types) and `mekanism-gui` (a
`TankReadout` for a gauge over tracked amounts); `crates/mekanism/src/content/e3c.rs` mounts the
upgrade and side-configuration tabs from the block type's facts before the machine's own elements.
The stabilizer answers no elements: `GuiDimensionalStabilizer` is another package's screen.

