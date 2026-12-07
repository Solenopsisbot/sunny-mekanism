# Porting ledger: package F1b — the industrial turbine

Upstream: `mekanism-src/src/generators/java/mekanism/generators/` —
`common/content/turbine` (542 lines), `common/tile/turbine` (425) and `common/block/turbine` (74),
1 033 lines of the module's 1 630. Mekanism Generators 10.8.0, branch `26.3`, commit `ae01d09a`.
MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts with Mekanism's notice.

Package F1b of [../mekanism-map.md](../mekanism-map.md) §4. Needs E8 (the framework) and follows
E9's shape ([`mekanism_multiblocks`](../crates/mekanism-multiblocks/PORTING.md)); the boiler there
is the turbine's steam source.

```sh
cd mekanism-src/src/generators/java/mekanism/generators
find common/{content,tile,block}/turbine -name '*.java' | xargs wc -l | tail -1
```

## 1. What the Java pieces became

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `content/turbine/TurbineMultiblockData` | 306 | **Ported** → `turbine::TurbineMultiblockData` plus the pure maths (`min_flow_rate_for_spin`, `dispersers`, `max_flow_rate`, `usable_coils`, `max_production`, `production_rate`, `max_water_output`, `steam_capacity`, `energy_capacity`, `flow_for`, `spins`, `client_rotation`) | The two tanks, the energy container, the steam journal, the vent data, the lower volume and the two gauge/rotation values. Java's `tick` is split at the host (see §2). |
| `content/turbine/TurbineChemicalTank` | 30 | **Ported** → `turbine::TurbineChemicalTank` | A wrapper around `VariableCapacityChemicalTank`, because Java subclasses it to journal insertions; the journal is an `Arc<SimpleLongJournal>` the tick empties (`take_steam_input`). |
| `content/turbine/TurbineValidator` | 203 | **Ported** → `validator::{TurbineRules, MIN_BOUNDS, MAX_BOUNDS}`; the blades come through `turbine::RotorBlades` | Every failure line is `GeneratorsLang`'s (`turbine.mekanismgenerators.invalid_*`), from package F1a's lang table. |
| `common/tile/turbine/TileEntityTurbineCasing` | 31 | **Ported as state** → `tiles::TurbineCasingTile` | Creates the data and names the type; the block entity is the mod crate's. |
| `common/tile/turbine/TileEntityTurbineValve` | 62 | **Ported as state** → `tiles::TurbineValveTile` | Which of the structure's containers it exposes (`chemical_tanks`, `energy_container`) and which it refuses to save itself (`persists`). |
| `common/tile/turbine/TileEntityTurbineVent` | 51 | **Ported as state** → `tiles::TurbineVentTile` | The water tank out; `persists(Fluid) == false`. |
| `common/tile/turbine/TileEntityTurbineRotor` | 219 | **Ported** → `tiles::{TurbineRotorTile, RotorColumn, add_blade, remove_blade, update_rotors, radius_for}` | The column rules, made iterative (§2). |
| `common/block/turbine/BlockTurbineRotor` | 71 | **Ported as decisions** → `tiles::{TurbineRotorTile::use_with_item, TurbineRotorTile::use_without_item, HeldStack, RotorInteraction}` | The blade in/out rules; the item, the stat and the drop are the mod crate's. |
| `common/tile/turbine/{TileEntitySaturatingCondenser, TileEntityElectromagneticCoil}` | 24 | **Dropped** | They are `TileEntityInternalMultiblock` with a constructor and nothing else; the mod's block entities are `mekanism_multiblock::tiles::InternalMultiblock`. |
| `common/tile/turbine/TileEntityRotationalComplex` | 27 | **Ported as state** → `tiles::RotationalComplexTile` | Its one behaviour: `multiblockChanged` tells the rotor below to re-scan. |
| `package-info.java` ×3 | 9 | **Dropped** | `@NullMarked`. |
| `MekanismGeneratorsMultiblocks.TURBINE` | (in `common/content`) | **Ported** → `TURBINE`, `MekanismGeneratorsTurbine::{kind, register}`, `turbine::TurbineKind` | Type id `mekanismgenerators:industrial_turbine`; `register` uses `MultiblockCache::new`, so `BaseMultiblockCache::with_default_prefabs()`. |

## 2. Shape decisions, and why

- **A formed turbine's tick is split in two, at the host.** E8's `MultiblockData::tick` takes no
  host, but the turbine ticks its two tanks and its energy container. As in E9, the framework's
  `tick` is the valve half (`MultiblockData.tick`'s `super.tick(world)`) and
  `TurbineMultiblockData::tick_server(host, tx, energy, fluid)` is the container half, called by
  the casing's tick where Java calls `multiblock.tick(level)`. `docs/gaps/port-f1b.md` records the
  API that would put this in one place.
- **Java's root transaction is a nested one here.** `tick` opens `Transaction.openRoot()` and
  commits only when the condensed water found room in the vent tank
  (`TurbineMultiblockData.java:170-175`). The port's tile already ticks inside a transaction, so
  the steam step is a nested `host.transaction` that returns `Ok` only on that condition: a
  turbine whose vents are full takes no steam and makes no energy, while the flow and the rotation
  locals keep the values Java's locals keep (they are not part of the transaction). `src/tests.rs`
  pins both halves.
- **A cache lives in the output list, not in each valve.** Java keeps one `BlockCapabilityCache`
  per valve side in the tile's `EnumMap` and adds the same object to the multiblock's list
  (`TileEntityTurbineValve.addEnergyTargetCapability`). A ported cache is not `Clone` and a
  multiblock's data is `Send + Sync`, so the casing tile owns the two
  `mekanism_multiblocks::output::Outputs` lists (the boiler's, the fission and fusion reactors'
  type) and `TurbineMultiblockData::update_ejectors` rebuilds them from the structure's valves and
  vents, each cache an `Output` that always takes (`OutputPredicate::Always`, Java's plain cache
  list). The reuse Java gets from its map is lost; formation is the only caller.
- **The rotor column is a trait, not a block-entity read.** `TileEntityTurbineRotor` looks its
  neighbours up with `WorldUtils.getTileEntity`, which a library crate cannot do. `tiles::RotorColumn`
  is the seam (`blades`, `set_blades`, `position`, `set_position`), implemented by the mod's block
  entities and by a map in `src/tests.rs`. The recursion (`getRotor(above).removeBlade`,
  `next.addBlade(level, false)`) is written as two walks, because Rust has no `super` and an
  endless mutual recursion is harder to read than the stack it builds: `add_blade` descends to the
  lowest rotor with room, then climbs; `remove_blade` climbs to the highest rotor holding a blade,
  then falls back one rotor. `src/tests.rs` pins the resulting sequences (bottom-up fill,
  top-down drain, and the gap case where a click on an empty bottom rotor does nothing).
- **The blades a rotor houses come through `turbine::RotorBlades`.** The postcheck needs
  `getHousedBlades`, which is the block entity's; the seam is the same shape E9 used for the
  matrix's cells (`MatrixCells`). The generators mod reads the rotor Part at the position in the
  validating world. A missing rotor breaks contiguity and an empty column fails the blade count.
- **The blocks are a table, like E9's.** `blocks::TurbineBlocks` compares a `BlockState`'s block
  key, so the validator names a casing without a registry lookup. The core mod's pressure disperser
  is one row of it (`mekanism:pressure_disperser`), the same block the boiler's plane is made of:
  the mod declares the same key in both tables.
- **`getCasingType` is read off the block, as Java reads it.** The vent is `CasingType::Other`:
  legal on a wall, not on an edge, and it registers no valve side (the vent's positions are found
  by walking the frame blocks and asking which are vents, as `TurbineValidator` does at its
  `structure.locations` loop).
- **Volume-derived capacities are recomputed in `on_created`, not in `setVolume`.** Java's
  `setShape` calls the *virtual* `setVolume`, so the turbine's override runs at formation; E8's
  `MultiblockBase::set_shape` writes the volume field directly, so `on_created` and
  `read_update_tag` do the same work (formation and the client both reach them).
- **The capacities the two tanks read are atomics.** `getSteamCapacity` reads `lowerVolume` and
  `getEnergyCapacity` reads `energyCapacity`, both of which Java's closures reach through the
  multiblock object. The port's tanks own their capacity closures, so those two fields are
  `Arc<AtomicI64>` (the same reading E9 took for the boiler's four capacities), and so is
  `condensers`, which the vent tank's capacity follows.
- **The comparator level is computed on the tick that has a host.** `redstone_level()` is asked
  host-free by the framework; `MekanismUtils`' `ContainerType.CHEMICAL.getRedstoneSignalFromContainer`
  needs the tank's capacity, so `tick_server` stores it in `redstone` and `redstone_level()`
  answers from there.
- **The steam gauge and the update tag are split like E9's tank.** The tank contents need a host to
  name a resource, so `write_update_tag`/`read_update_tag` carry the host-free half (scale, volume,
  lower volume, complex, flow ratio) and `write_tanks_update_tag`/`read_tanks_update_tag` the two
  tanks. `read_update_tag` is what the framework's client-side controller calls, and it must
  restore the volume the energy capacity follows.

## 3. The numbers, and where they are pinned

Mekanism's own values, each asserted in `src/tests.rs` from Mekanism's formula or config default —
never from the Rust under test:

- **Coils**: `MAX_BLADES` 28, `bladesPerCoil` 4 → 7 usable coils; `energyPerCoil` 143
  (`ceil(1000 · 4 / 28)`), so a full turbine makes 1 001 J/t, 429 with three coils.
- **Spin**: `minFlowRateForSpin = 0.1 + blades · 0.015` (0.1 at no blades, 0.52 at 28); the test
  is strict (`flowRatio > minFlowRateForSpin`).
- **Flow**: `dispersers = (length − 2)(width − 2) − 1` (8 for a 5 × 5 base, 224 at 17 × 17);
  `maxFlowRate = min(lowerVolume · dispersers · 1 280, vents · 32 000)`; a tick moves
  `min(stored, maxFlowRate) · stored/capacity`, and that over the maximum is the flow ratio.
- **Capacities**: steam `lowerVolume · 64 000`; energy `volume · 100`; water
  `condensers · 64 000`; the vent tank is 1 000 mB before formation.
- **Rotor**: two blades a rotor, `radius = 1 + position/4` (1 for the first four, 5 at 16),
  `MAX_BASE` 17 and `MAX_SIZE` 18.
- **The boiler↔turbine chain**: one superheating element boils `floor(0.2 · 16 000 000 / 10)` =
  320 000 mB/t (`mekanism_util::heat`'s steam efficiency and thermal enthalpy), which is ten vents
  and five condensers; a 17 × 17 inside needs two blocks of rotor-column volume for its 224
  dispersers to pass that much.

## 4. The tick cost

A formed turbine never walks its volume on a tick, and the rotor column is only walked when a
player clicks a rotor or a structure changes:

- **Framework** (E8): the valves — an integer and a flip test each.
- **Tick**: one capacity read, one `flow_for`, one transaction holding the steam extraction, the
  energy insertion and the water insertion, one gauge scale, one comparator level, and an emit
  over the active outputs (none polls a cache when there is no valve or vent).
- **Rotor click**: `add_blade`/`remove_blade` walk the column, one look-up per rotor — at most
  seventeen, the tallest a turbine can be. A scan that numbers the column does the same once.
- **Formation** walks the cuboid once and the complex's disperser plane once (at most 224
  positions), plus one connected-coil flood fill.

## 5. Left to later packages (deliberately)

| Not ported here | Why | Where it belongs |
|---|---|---|
| The `server.turbine` config section (`GeneratorsConfig`) | package F1a owns ids, registration data and the config | Nothing: the data, the rules and the kind hold an `Arc<GeneratorsConfig>` and read its `turbine_*` keys at each use, as Java's `MekanismGeneratorsConfig.generators.turbineX.get()` does. |
| `GeneratorsLang`'s other turbine keys (`industrial_turbine`, `stats.*`, the screens' labels) | the screens and their keys are F1c's | `LATER(f1c)`. The sixteen formation reasons this crate raises are F1a's `GeneratorsLang::TurbineInvalid*`. |
| The valve's and vent's block entities, their capability holders and menus | they are the mod crate's, and they need `mod_api` capability registration | the mod crate, on `tiles::{TurbineValveTile, TurbineVentTile}` and `mekanism_multiblocks::output::Outputs`. |
| `turbine_rotor`'s item (`ItemTurbineBlade`) and its tag (`#mekanismgenerators:structures/turbine`) | items and tags are F1a's | `tiles::HeldStack` carries the two facts the block asks. `LATER(f1a)`. |
| The computer/OC integration (`@ComputerMethod`, `@SyntheticComputerMethod`) | no computer integration is ported yet | later. |
| The screens (`GuiIndustrialTurbine`, the rotor/condenser/coil BERs) | package F1c | `LATER(f1c)`. |
| The fission and fusion types of `MekanismGeneratorsMultiblocks` | packages F2a and F2b | `LATER(f2a)`, `LATER(f2b)`. |

## 6. Verified

`timeout 900 cargo check -p mekanism-generators-turbine --all-targets`, `timeout 900 cargo test -p
mekanism-generators-turbine` and `cargo clippy -p mekanism-generators-turbine --all-targets -- -D
warnings -A clippy::needless_bool` in the package's sandbox. Test count and the branch head are in
the hand-off message.
