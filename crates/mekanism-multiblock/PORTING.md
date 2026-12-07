# Porting ledger: package E8 — the multiblock framework

Upstream: `mekanism-src/src/main/java/mekanism/common/` — `lib/multiblock`,
`tile/multiblock`, and the multiblock half of `tile/prefab` (`TileEntityMultiblock`,
`TileEntityStructuralMultiblock`, `TileEntityInternalMultiblock`). Mekanism 10.8.0, branch `26.3`,
commit `ae01d09a`. MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts with Mekanism's notice.

Package E8 of [../mekanism-map.md](../mekanism-map.md) §4: `lib/multiblock`, `tile/multiblock`,
3,563 Java lines; package C3 deferred the three multiblock prefab bases here. The concrete
multiblocks (boiler, induction matrix, evaporation, SPS, dynamic tank) are package E9.

Java counts:

```sh
cd mekanism-src/src/main/java/mekanism/common
find lib/multiblock tile/multiblock -name '*.java' | xargs wc -l | tail -1
wc -l tile/prefab/TileEntityMultiblock.java tile/prefab/TileEntityStructuralMultiblock.java \
      tile/prefab/TileEntityInternalMultiblock.java
```

## 1. What the Java pieces became

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `lib/multiblock/Structure.java` | 405 | **Ported & reshaped** → `structure::{Structure, StructureStore, StructureId, StructureNotice, StructureTick}` | Java shares one mutable `Structure` object between every block entity of the multiblock. Rust values are not shared, so the structure is a value and the level's [`StructureStore`] owns the one copy: a block entity names its structure by `StructureId`, and the store maps `(pos, manager)` → id. `add` (merge) takes both structures out of the map, merges the nodes and the six plane maps exactly as Java does, and puts the survivor back. What Java writes by calling methods on the tiles (`resetForFormed`, `setStructure`) comes back as `StructureNotice`s the caller applies. `Structure.INVALID` is `StructureId::NONE`. |
| `lib/multiblock/MultiblockData.java` | 588 | **Ported as a trait + a base** → `data::{MultiblockData, MultiblockBase, BaseMultiblockData, SharedData}` | Java's base class fields (locations, internal locations, valves, volume, inventory id, master flag, render location, bounds, formed, recheck, comparator level, dirty, and the five container lists) are `MultiblockBase`; a concrete multiblock is a struct with a `base: MultiblockBase` and an `impl MultiblockData`. The formed data is `Arc<Mutex<dyn MultiblockData>>`, which is Java's single shared object. `readUpdateTag`/`writeUpdateTag` use Mekanism's keys through `mekanism_api::serialization_constants`. `getNeighborInside`/`isPositionInsideBounds` ask a `CuboidRules` for the position's requirement instead of creating a validator. Ambient-temperature averaging (`calculateAverageAmbientTemperature`, biome reads) is not ported: no port crate has a biome-temperature read; the boiler's heat is E9's (see `docs/gaps/port-e9.md` when it lands). `OutputTarget`/`CapabilityOutputTarget` (ejector targets) are E9's: they hold a `BlockCapabilityCache`, which is B1's holder types. |
| `lib/multiblock/MultiblockCache.java` | 349 | **Ported** → `cache::{MultiblockCache, BaseMultiblockCache, CacheSubstance, CachePrefabs, RejectContents}` | The five substances in Java's order (chemical, item, fluid, energy, heat), apply/sync/prefab/merge with the same list-growth rules. The concrete containers come from `CachePrefabs` (Java's `defaultPrefab`), defaulted to B2's `BasicFluidTank`/`BasicChemicalTank`, B1's `BasicEnergyContainer`, `mekanism_containers::heat::BasicHeatCapacitor` and B8's `BasicInventorySlot::at`. Saved form: the same `<tag>_stored` counts (Java's `containerType.getTag() + "_stored"`) and each container as `{type, amount}` through the resource codecs, energy as a long, heat as `{heat, capacity}`; capacities come back from the prefab, as Java's do. |
| `lib/multiblock/MultiblockManager.java` | 167 | **Ported** → `manager::{MultiblockManager, MultiblockRegistry, LevelMultiblocks}` | Caches by inventory id, the ticked queue, `replaceCaches`, `handleDirtyMultiblock`, `endOfTick`, and the `"cache"` list save/load. `getUniqueInventoryID` is `UUID.randomUUID()` in Java; the port hands out a counter-mixed id (no host random is reachable from a library crate), which is the same contract: unique per multiblock. The per-level attachment is E9's to register — `MultiblockManager::save`/`load` are the codec. |
| `lib/multiblock/MultiblockType.java`, `MekanismMultiblockRegistry.java`, `MekanismMultiblocks.java` | 29 + 59 + 32 | **Mapped** → `world::MultiblockType` (a `Copy` id) + `manager::{MultiblockKind, MultiblockRegistry}` | Java's `MultiblockType` bundles the id with three suppliers; the port keeps the id as a `Copy` pair of static strings (hot-path friendly: no allocation, hashable) and puts the suppliers in `MultiblockKind`, which E9 implements once per type. `MekanismMultiblocks`' five ids are E9's to declare; `attachment_name()` gives `"multiblock/<path>"`. |
| `lib/multiblock/FormationProtocol.java` | 330 | **Ported** → `formation::{FormationProtocol, FormationContext, FormationOutcome, FormationResult, explore, explore_default, text_of_pos}` | The precheck → shape → walk → adopt → postcheck → cache-merge → apply order is Java's. Java's `FormationResult` text is built exactly (`translateColored(GRAY, INDIGO, text(pos))`, the block name in white for an invalid inner block). `idsFound` cache merging, the fresh-cache sync-back and `trackCache` are ported. What could not be ported in a library crate is the two reject sinks (dropping items at the nearest player, venting radioactive chemicals): the outcome carries `RejectContents` and the caller drops/vent; see `docs/gaps/port-e8.md`. |
| `lib/multiblock/CuboidStructureValidator.java` | 194 | **Ported** → `validator::{CuboidStructureValidator, CuboidRules, StructureValidator, CasingType, StructureRequirement, default_validate_frame, default_structure_requirement}` | Java's subclass hooks are a `CuboidRules` trait with Java's defaults: 3x3x3 to 18x18x18, air-only inner blocks, the frame/casing/valve rules, and the cuboid's requirement table. E9's validators are structs implementing `CuboidRules`. The chunk map Java threads through is dropped: `StructureWorld` answers `None` for an unloaded chunk, which is what the map's empty lookup meant. |
| `lib/multiblock/StructureHelper.java` | 174 | **Ported** → `validator::StructureHelper::{fetch_cuboid, fetch_cuboid_sides}` | Both paths, including the framed-minor-plane checks, the tolerance counting and the `greaterOrEqual`/`maxBounds.greaterOrEqual` bound checks. Plane maps are `BTreeMap<i32, VoxelPlane>` (Java's `Int2ObjectRBTreeMap`). |
| `lib/multiblock/IValveHandler.java` | 127 | **Ported** → `valve::{Valves, ValveData, PositionedValve}` | `activeTicks` starts at 30 (`TICKS_PER_SECOND + TICKS_PER_HALF_SECOND`), the flip test is Java's, and the save/load pair (`valve` list, `position`/`side` keys) is the same. `SnapshotJournal` becomes `snapshot`/`revert_to`, which the caller's journal drives. The `ValveFluidTankWrapper` half is B2's (the port wraps with `mekanism_containers`' own wrapper when E9 needs it). |
| `lib/multiblock/IMultiblock*.java`, `IStructuralMultiblock.java`, `IStructureValidator.java`, `IMultiblockContents.java` | 19+21+23+22+23+64+46 | **Mapped** → the traits and values around them | `IMultiblock` → `controller::MultiblockController` plus `manager::MultiblockKind`; `IStructuralMultiblock` → `tiles::StructuralMultiblock`; `IInternalMultiblock` → `tiles::InternalMultiblock`; `IStructureValidator` → `validator::StructureValidator`; `IMultiblockContents` → `MultiblockBase`'s five lists with the formed/client visibility rules (`contents_*`). |
| `tile/prefab/TileEntityMultiblock.java` | 408 | **Ported** → `controller::{MultiblockController, ControllerTick, ControllerTickResult}` | The tick order is Java's `onUpdateServer` (tick ≥ 3, half-second revalidate, the master's recheck, the formed edge, cache id, the master's `MultiblockData.tick` and `manager.markTicked`, the unformed edge, then the concrete tick). Capability invalidation, neighbour notifications and comparator marks come back in `ControllerTickResult` for E9 to apply, because each is a host call E8 does not make. `doMultiblockSparkle`'s client half (the particle animation, the formed chat line) is D-package client work; `read_update_tag` reports the edge (`sparkle`) and E9's client part draws it. `playersUsing` menu closing and the computer-integration method binding are E9/C5's. |
| `tile/prefab/TileEntityStructuralMultiblock.java` | 238 | **Ported** → `tiles::StructuralMultiblock` | `multiblockFormed`/`multiblockUnformed` with Java's formed/gui-access bookkeeping and its "one of my other structures may still be formed" scan; the gui-open checks (`can_open`); the neighbour-change recheck; the update tag (`formed`/`gui`). |
| `tile/prefab/TileEntityInternalMultiblock.java` | 112 | **Ported** → `tiles::InternalMultiblock` | The multiblock reference plus its id, the change notification (the caller sends the packet), the neighbour-change recheck against the bounds, the removal recheck, and the update tag (`inventory_id`). |
| `tile/multiblock/*.java` | 900 | **E9** | The concrete casings, valves, ports, cells, providers and coils, with their block types, capabilities and menus: boiler (casing, valve), dynamic tank (tank, valve), induction (casing, port, cell, provider), evaporation (block, controller, valve), SPS (casing, port), superheating element, supercharged coil, structural glass. E8 gives them the framework; see §4 for what they take. |
| `package-info.java` (2) | 6 | **Dropped** | `@NullMarked`. |

## 2. Shape decisions, and why

- **A structure is a value with an id, not a shared object.** Java relies on reference identity in
  four places: `node.hasStructure(structure)`, `structures.get(manager) == structure`,
  `structure.getMultiblockData()`, and "the same tile is in the same structure". All four are
  `StructureId` comparisons against the store. This is also what makes the walk testable: a test
  builds a grid, resets a few nodes and calls `add`/`validate` with no block entity at all.
- **Notices instead of callbacks into other tiles.** Java calls `resetForFormed`, `setStructure`,
  `setMultiblock` and `multiblockFormed` on block entities it reaches through the level. A Rust
  library cannot call another block entity's Part state (and doing so mid-walk would re-enter the
  attachment store), so every such write is a `StructureNotice` the caller applies. The four kinds
  are the four Java calls plus `ClearCacheId` for `IMultiblock.resetCache`.
- **`StructureWorld` is the level, minus the game.** Four reads (`block_state`, `is_air`,
  `block_entity`, `node`) plus two optional ones (`block_name`, `can_interface`). E9 implements it
  over the host and its Parts; the tests implement it over a grid. Formation costs one read per
  block of the cuboid, once, on a marked structure.
- **A multiblock type's factories are a trait, not a struct of suppliers.** `MultiblockKind` has
  four methods and E9 implements it per type; the alternative (a `MultiblockType` carrying boxed
  factories) would need `dyn` in every id comparison and would not be `Copy`.
- **The cache's containers are prefabs.** Java's `defaultPrefab` creates a `Long.MAX_VALUE`
  container of the concrete class; the port takes `CachePrefabs` so a multiblock whose cache holds
  a variable-capacity tank (E9's dynamic tank) can hand its own factory.
- **A failure line is built, not looked up.** `FormationResult` carries the translated `Text` Java
  builds, so a test can compare it and a player sees the same line; `text_of_pos` is Java's
  `GENERIC_PARENTHESIS(GENERIC_BLOCK_POS(x, y, z))`.

## 3. The tick cost

- A block change calls `StructureStore::mark_for_update` (O(1): a timestamp) or
  `CuboidRules`-driven `neighbor_changed` (the six neighbours' bound checks), and the next tick runs
  the protocol. The protocol is O(volume) block reads **once**, plus the plane-map merge O(nodes).
- No tick scans the volume. The only repeated walk is an *unformed* structure's controller calling
  `validate` every 10 ticks (`ticker % TICKS_PER_HALF_SECOND == 0`), which is a flood fill over the
  *connected nodes*, capped at 18³ positions — Mekanism's own behaviour, kept.
- A formed master's `MultiblockData.tick` is O(valves): one integer and one flip test each.
- Nothing here allocates per tick except the `Arc` clone `mark_ticked` pushes once per master per
  tick (Java allocates nothing there; the port could hold a borrowed list if a later profile cares).

## 4. What package E9 takes from here

- `world::MultiblockType` ids: `dynamic_tank`, `induction_matrix`, `thermoelectric_boiler`,
  `evaporation`, `sps`.
- `manager::MultiblockKind` per type: `create_data` (its own data struct), `create_cache` (its own
  cache struct, wrapping `BaseMultiblockCache` where Java's `TankCache` adds a field), and
  `create_validator` (a `CuboidStructureValidator::new(Rules)`).
- `validator::CuboidRules` per type: `casing_type` from `BlockType.is(...)`, `validate_inner` for
  the boiler's dispersers/elements, matrix's cells/providers and SPS's coils, `precheck` with
  `fetch_cuboid_sides` plus a tolerance for the evaporation plant and SPS, `structure_requirement`
  for the evaporation top and the SPS's allowed grid, `validate_frame` for the evaporation
  controller conflict, and `postcheck` for every "no cells"/"no dispersers"/"disconnected coil"
  failure.
- `controller::MultiblockController` in each casing/valve block entity, its `ControllerTickResult`
  applied (capability invalidation, neighbour notifications, comparator marks), and
  `tiles::{StructuralMultiblock, InternalMultiblock}` in the structural glass and inner blocks.
- `Crop`: `data::clamp_contents`, `data::uuid_tag`/`read_uuid`, `valve::Valves`,
  `manager::LevelMultiblocks` (the store and the managers per level).
- The concrete validators' failure keys E9 uses already exist in `MekanismLang`
  (`MultiblockInvalidControllerConflict`, `MultiblockInvalidNoController`, `MultiblockFormedChat`)
  and E9 declares its own (`BOILER_INVALID_*`, `MATRIX_NO_*`, `SPS_INVALID_*`, …).

## 5. What porting it taught us

Four things the port had to settle that Java does not have to state:

| Finding | Java | The port |
|---|---|---|
| A structure is shared by *identity*, and two Java methods lean on it: `Structure.add` re-points every node of the merged structure at the survivor, and `hasStructure` compares the two structures by `==`. In the port the structure is a value behind an id, so the merged structure must re-link the *other* structure's links by value, and `hasStructure` must compare ids under the **controller's** manager (`Structure.java:299`, called at `:283`) — comparing under the structural block's own `null` key never converges and the walk recurses forever. | one `Structure` object | `StructureStore::{add, same_structure}` |
| An 18³ multiblock is 5,832 nodes: a recursive DFS is legal but fragile on a 2 MB test stack, and the structural → controller recursion depends on a merge having happened. | recursion, bounded by object identity | `StructureStore::validate` runs a worklist of `(pos, manager)` tasks with a visited set; each task is one iterative BFS |
| `ValveData.tick` counts down **then** compares `activeTicks > 0 == prevActive` (Java parses that as `(activeTicks > 0) == prevActive`), so a transfer sets 30 and the flag flips off on the tick that brings the counter to zero — thirty ticks after the transfer, not twenty-nine. | `IValveHandler.java:104` | `ValveData::tick`, with the counting spelled out in its test |
| Java's `MultiblockCache` gets `Default` for free; the port's cache wanted a manual `Default`, and `new` built itself with `..Self::default()`, which made `new` → `default` → `new`. | no constructor/default split | `BaseMultiblockCache::new` writes its six fields, `Default` delegates to it |

## 6. Left to later packages (deliberately)

| Not ported here | Why | Where it belongs |
|---|---|---|
| The multiblock's computer-integration methods (`TileEntityMultiblock.getComputerMethods`, `exposesMultiblockToComputer`) | C5/F8 own the computer hooks | F8 |
| `doMultiblockSparkle`'s particle animation and the formed chat line's client half | Client render (D/E10–E12) | E10/E12 |
| `playersUsing` menu closing when a structure unforms | The menu is B9/D4's | D4 |
| Ambient-temperature averaging over the eight corners (`MultiblockData.calculateAverageAmbientTemperature`) | No biome-temperature read in the port's API yet; the boiler's heat is E9's | E9 (+ a gap if it needs one) |
| `OutputTarget`/`CapabilityOutputTarget` for ejector targets | They hold B1's `BlockCapabilityCache`; the ejector is C4/E9's | E9 |
