# Porting ledger: package E9 — the concrete multiblocks

Upstream: `mekanism-src/src/main/java/mekanism/common/` — `content/boiler`,
`content/matrix`, `content/evaporation`, `content/sps`, `content/tank`, and `tile/multiblock`.
Mekanism 10.8.0, branch `26.3`, commit `ae01d09a`. MIT, © 2017-2025 Aidan C. Brady. Every Rust file
starts with Mekanism's notice.

Package E9 of [../mekanism-map.md](../mekanism-map.md) §4. Needs E8 (the framework) and B2 (the
containers); reuses E21's [`TankContents`](../crates/mekanism-content/src/tank.rs) for the dynamic
tank's contents instead of porting them again.

Java counts:

```sh
cd mekanism-src/src/main/java/mekanism/common
find content/{boiler,matrix,evaporation,sps,tank} tile/multiblock -name '*.java' | xargs wc -l | tail -1
```

## 1. What the Java pieces became

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `content/tank/{TankMultiblockData,TankCache,TankValidator}` | 284 | **Ported** → `tank::{TankMultiblockData, TankCache, TankRules, TankKind}` | The merged tank is B1's `MergedTank`; the input slot is B8's `HybridInventorySlot`; capacity, edit mode, gauge scale and save format are E21's `TankContents`. The tank adds what is the multiblock's: the capacity cell its two tanks read, `setVolume` on formation, the comparator level and the update tag's tank half. |
| `content/matrix/{MatrixMultiblockData,MatrixEnergyContainer,MatrixValidator}` | 513 | **Ported** → `matrix::{MatrixMultiblockData, MatrixEnergyContainer, MatrixRules, MatrixKind}` | The energy container is the storage, not a wrapper: `add_cell`/`add_provider` sum capacities once, the queue journals an in/out delta per tick and settles it into the cells in cell order, exactly as `tick`'s four steps. `should_cache(ENERGY)` is false because the cells save themselves. |
| `content/boiler/{BoilerMultiblockData,BoilerValidator}` | 480 | **Ported** → `boiler::{BoilerMultiblockData, BoilerRules, BoilerKind}` plus the pure maths (`boiler_heat_available`, `boil_rate`, `heat_used_by_boiling`, `boil_capacity`, `environment_loss`, `coolant_to_cool`, `water_volume`, `steam_volume`) | Four tanks, one heat capacitor, `CASING_HEAT_CAPACITY` 50 per frame block. The validator's disperser plane, connected-element walk, water volume and air-pocket check are the ported postcheck; the volumes feed `set_water_volume`/`set_steam_volume`. Coolant data maps are a `CoolantLookup` closure the tile installs (`docs/gaps/port-e9.md`). |
| `content/evaporation/{EvaporationMultiblockData,EvaporationValidator,EvaporationCache}` | 530 | **Ported** → `evaporation::{EvaporationMultiblockData, EvaporationRules, EvaporationCache, EvaporationKind}` plus `simulate_environment`, `temperature_multiplier`, `required_ticks`, `baseline_max_operations`, `last_gain`, `input_capacity`, `solar_corners` | The plant's cuboid is 4×3×4 to 4×18×4 with the top open (five sides, tolerance 8), its top layer's corners ignored and its walls casing; one controller only, enforced with an atomic because `CuboidRules` takes `&self`. `allowsStructuralGuiAccess` is false. The four solar corners are tile-fed capability caches. |
| `content/sps/{SPSMultiblockData,SPSValidator,SPSCache}` | 544 | **Ported** → `sps::{SpsMultiblockData, SpsRules, SpsCache, SpsKind, CoilData, SyncableCoilData, SpsScalars}` | The 7×7 grid (`ALLOWED_GRID`), the exact 7³ bounds with tolerance 72, coils that must touch a port, the energy→polonium→antimatter loop with its carried remainder, and the coil laser levels with Java's hash. `kill` (the death zone, lightning and the advancement) is left to the tile: it needs entity and player services no library crate reaches (`docs/gaps/port-e9.md`). |
| `tile/multiblock/*` (17 classes) | 900 | **Ported as state machines** → `tiles` (`BoilerValveTile`, `PortMode`, `SuperheatingElementTile`, `SpsCasingTile`, `InductionCellTile`, `InductionProviderTile`, `refuses_reactor`, `EvaporationControllerTile`), `output::{BoilerValveMode, Output, Outputs, OutputPredicate}`, `blocks::{MultiblockBlock, MultiblockBlocks}` | The block entities themselves (capability holders, slots, menus) are the mod crate's; this package states their behaviour: the valve's three modes and which tanks each exposes, a port's input/output flag, an element's glow from the boiler's hot flag, the SPS casing's two sound positions, the cell and provider tiers, structural glass refusing reactor types. |
| `lib/multiblock/MultiblockData`'s `OutputTarget`, `CapabilityOutputTarget`, `AdvancedCapabilityOutputTarget`, `getActiveOutputs` | 60 (in E8's file) | **Ported** → `output::{Output, Outputs, OutputPredicate}` | E8 left these here because they hold `BlockCapabilityCache`s. Rust's cache lends its handler mutably, so the split emit is a `Target` that polls one cache per handler (`EmitResource`, `EmitEnergy`), keeping Mekanism's even split and per-handler probe. |
| `package-info.java` ×6 | 18 | **Dropped** | `@NullMarked`. |

## 2. Shape decisions, and why

- **A formed multiblock's tick is split in two, at the host.** E8's `MultiblockData::tick(&mut self)`
  takes no host, because a lock is never held across a host call; but every one of these five
  multiblocks ticks its containers (heat, tanks, cells, coils). The reading taken: the framework's
  `tick` is the *valve* half (Java's `super.tick(world)`), and each data type has an inherent
  `tick_server(host, tx)` that runs the container half in Java's order. The tile calls it where
  Java's `TileEntityMultiblock.onUpdateServer` calls `multiblock.tick(level)`. `docs/gaps/port-e9.md`
  records the API that would put this in one place.
- **A cache's scalars reach their multiblock one tick later.** `MultiblockCache::apply` takes
  `&dyn MultiblockData`, so a concrete cache cannot write the tank's edit mode or the SPS's progress
  (Java assigns the fields). Each carries a `Pending<T>` (`contents::Pending`) the data takes at the
  start of its next tick. Nothing can read those values in between: the structure has just formed,
  its block entities are being invalidated and no menu is open. Same gap row.
- **The formed flag the tanks are gated on is a shared atomic.** Java's
  `VariableCapacityFluidTank.create(MultiblockData, …)` closes over the multiblock object, which the
  data cannot do (it owns the tanks). Each data creates a `FormState` first, hands it to its tanks
  and keeps a copy; `tick` syncs it from `base().is_formed()`, so a tank accepts contents on the
  formation tick.
- **Volume-derived capacities are recomputed in `on_created`, not in `setVolume`.** Java's
  `MultiblockData.setShape` calls the *virtual* `setVolume`, so the tank's `setVolume` override runs
  at formation. E8's `MultiblockBase::set_shape` writes the volume field directly, so E9's data does
  the same work in `on_created` (and in `read_update_tag` for the client), which formation and the
  client both reach.
- **`redstone_level()` answers from a cached int.** The framework asks it host-free; the real level
  needs a tank's capacity or a heat capacitor's temperature, both of which take a host. The tick
  that has a host computes and stores it.
- **The matrix's cells come through a trait, not a block-entity read.** `MatrixValidator` casts the
  tile; a library crate cannot. `matrix::MatrixCells` is the seam the tile layer implements, the
  same shape package E7 used for its acceptor check.
- **Output targets poll one cache at a time.** `BlockCapabilityCache::get` borrows mutably, so a
  `Vec<&Capability>` cannot be built from several caches; the split emit's `Target` polls the index
  it is asked about. The active set and the `Needed` scratch are reused, so a steady-state tick
  allocates nothing.
- **The plant prechecks read five sides, the SPS six.** Both use package E8's
  `StructureHelper::fetch_cuboid_sides` with a `BTreeSet<CuboidSide>` (E8's `djb` fix on `main`,
  `d7101f6`, made `CuboidSide` `Ord` in ordinal order as Java's `EnumSet` is), so there is one
  implementation of the tolerance walk.
- **The evaporation plant's one-controller rule is an atomic in the rules.** `CuboidRules` methods
  take `&self` and E9's rules are created fresh per formation
  (`MultiblockKind::create_validator`), so one atomic is one flag per walk.

## 3. The numbers, and where they are pinned

Mekanism's own values, each asserted in `src/tests.rs` from Mekanism's formula or config default —
never from the Rust under test:

- **Tank**: capacity `volume · general.dynamic_tank.mBPerTank` (16 000 000 mB per block); comparator
  level `floor(fill · 15)`.
- **Matrix**: cell storage 8 GJ / 64 GJ / 512 GJ / 4 TJ, provider rate 256 kJ/t / 2.048 MJ/t /
  16.384 MJ/t / 131.072 MJ/t; a tick's input is `min(amount, min(transferCap − queuedInput,
  needed))`, its output `min(amount, min(transferCap − queuedOutput, stored))`.
- **Boiler**: casing heat capacity 50 per frame block, insulation 100 000, conduction 1, ambient
  inverse coefficient 10 000; `BASE_BOIL_TEMP` 373.15 K; steam efficiency 0.2; water thermal
  enthalpy `general.maxEnergyPerSteam` (10); heat available
  `(T − 373.15) · capacity · 0.7`, capped at `16 000 000 · elements`; boil rate
  `floor(0.2 · available / 10)`; a boiled millibucket takes 50 J; capacities 16 000 / 160 000 /
  256 000 / 256 000 mB per block of water or steam volume.
- **Evaporation**: `MAX_HEIGHT` 18, `MAX_MULTIPLIER_TEMP` 3000 K; solar `0.2 · heatCapacity` per
  panel; dissipation `0.02 · sqrt(ΔT) · heatCapacity`; multiplier
  `(min(T, 3000) − 300) · 0.4 · height/18`; `requiredTicks = ceil(1/multiplier)` under 1 and
  `1` above; `baselineMaxOperations = (int) multiplier`; input tank `(volume/4) · 64 000` mB,
  output 10 000 mB.
- **SPS**: input 1 000 mB of polonium per antimatter ×2 for the tank, output 1 000 mB; 1 000 000 J
  per input; the 7×7 allowed grid; a coil's laser level `1 + max(0, (int)((log10(E) − 3) · 1.8))`.

## 4. The tick cost

A formed multiblock never walks its volume on a tick. Per server tick:

- **Framework** (E8): the valves — an integer and a flip test each.
- **Tank**: one slot interaction (a no-op when the slot is empty) and one gauge-scale computation;
  no allocation.
- **Matrix**: a pass over the cells *only when the queue is non-zero or a valve exists*; otherwise
  the tick lowers to two journal reads and a comparison. A settling pass is one `set_energy` per
  cell it fills, in cell order.
- **Boiler**: one heat-capacity read, one `handle_heat` for the environment, one coolant and one
  water transaction (each opens only when its tank is non-empty), and two scale computations over
  the valves' outputs.
- **Evaporation**: one heat transfer, four solar cache polls, one scale.
- **SPS**: one process transaction (only when the output tank has room), one emit over the active
  outputs, one pass over the coils.

The two places a *tick* can walk more than the valves are the evaporation plant's four solar corners
and the SPS's coil map (one entry per port). Formation walks once, on a marked structure.

## 5. Left to later packages (deliberately)

| Not ported here | Why | Where it belongs |
|---|---|---|
| The block entities themselves (capability holders, slots, menus, block/item declarations, tile types) | They are registration and B9's menus; this crate states the behaviour they hold | The mod crate, with B9/D4 for the menus |
| The evaporation plant's recipe lookup (`containsRecipe`, the cached recipe, `getRecipesUsed`, `popExperience`) | The recipe table and the cached-recipe monitor are B6/B7's; the *rate* is here (`required_ticks`, `baseline_max_operations`, `last_gain`) | B7 + the tile |
| The SPS's death zone, lightning and its advancement trigger | Needs entity and player services a library crate does not reach | The tile, with E13's advancement triggers (`docs/gaps/port-e9.md`) |
| Dropping a merged cache's rejected items at the nearest player and venting its chemicals | E8's outcome carries them; the nearest-player read does not exist (E8's gap row) | E9's tile, once the API has the read |
| The matrix's item-to-energy output conversion | `EnergyInventorySlot::fillOrConvert` needs the item content's `EnergyConversions`, which no package exposes here | E13 + the tile |
| The boiler's coolant data maps (`HeatedCoolant`/`CooledCoolant`) | A2's data maps are not on this path; the boiler takes a `CoolantLookup` closure | A2 + the tile |
| Computer-integration method bindings for every tile here | F8 owns the computer hooks | F8 |
| The sparkle, particles, sounds and the formed chat line | Client render (E10/E12) | E10/E12 |
| `playersUsing` menu closing when a structure unforms | B9/D4's menus | D4 |

## 6. For packages F1/F2 (turbine, fission, fusion)

What these generators reuse from here, so they do not port it again:

- **`output::Outputs` + `Output`/`OutputPredicate`** is the valve emit every multiblock needs: the
  boiler's valve, the turbine's steam exhaust and the fission/fusion ports are the same three shapes
  (`Always`, `Active`-flag, `Mode`-predicate). A multiblock with a mode enum of its own implements
  `output::OutputMode` (which says whether the mode exposes anything) and names the enum as `Outputs`'
  second type parameter; the boiler's is `BoilerValveMode`. A valve with no mode uses the default
  unit mode and passes `None` to `emit_resource`.
- **`contents::{FormState, SaveListener, Pending}`** are what a multiblock's tanks are gated on, what
  marks it dirty, and how a cache's scalars reach the data. Reuse them rather than re-deriving.
- **`contents::average_ambient_temperature`** is Java's `calculateAverageAmbientTemperature`; the
  turbine's heat model needs the same number.
- **A heat multiblock's shape** is the boiler's: a `VariableHeatCapacitor` with the structure's
  average ambient, a heat capacity recomputed per frame block in `on_created`/the first tick, the
  environment loss in `boiler::environment_loss`, and `tick_server(host, tx)` running Java's order.
- **A cuboid validator with a shape rule** is `SpsRules` (grid by `(horizontal, vertical)`) and
  `EvaporationRules` (a top layer that is not a wall); the fusion reactor's toroid and the turbine's
  blades are the same two kinds of rule.
- **`matrix::MatrixCells`** is the shape to copy for any block entity a postcheck must read
  (`FissionReactor`'s fuel assemblies, the turbine's rotors): a trait the tile layer implements,
  because a library crate cannot read a Part.
