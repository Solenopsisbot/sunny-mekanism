# Porting ledger — `mekanism-transmitters` (package E5)

Ported from Mekanism 10.8.0 (`mekanism-src`, branch `26.3`, commit `ae01d09a`),
MIT, © 2017-2025 Aidan C. Brady. Upstream paths below are relative to
`mekanism-src/src/main/java/mekanism/common/`.

The design this follows is `docs/networks.md`; §-references point into it. Where the port departs
from the design, §"Departures" says so and why.

**Status.** Green: `cargo check`, `cargo test` (32 tests) and
`cargo clippy --all-targets -- -D warnings` for `-p mekanism-transmitters`. Nothing outside the crate
is touched; the only files are `crates/mekanism-transmitters/{Cargo.toml,PORTING.md,src/*}` and
`docs/gaps/port-e5.md`.

## Files

| Java | Lines | Rust | State |
|---|---:|---|---|
| `lib/transmitter/DynamicNetwork.java` | 285 | `src/net.rs`, `src/registry.rs` | ported |
| `lib/transmitter/DynamicBufferedNetwork.java` | 234 | `src/net.rs` | ported |
| `lib/transmitter/DynamicBufferedResourceNetwork.java` | 252 | `src/net.rs` | ported |
| `lib/transmitter/TransmitterNetworkRegistry.java` | 414 | `src/registry.rs` | ported |
| `lib/transmitter/CompatibleTransmitterValidator.java` | 102 | `src/registry.rs` (`Compat`) | ported |
| `lib/transmitter/acceptor/AcceptorCache.java` | 144 | `src/acceptor.rs` (`AcceptorCache`) | ported (poll, not listener) |
| `lib/transmitter/acceptor/NetworkAcceptorCache.java` | 116 | `src/acceptor.rs` (`AcceptorIndex`) | ported |
| `lib/transmitter/ConnectionType.java` | 73 | `src/kind.rs` (`Mode`) | ported |
| `lib/transmitter/TransmissionType.java` | 76 | `src/kind.rs` (`Kind`, `TransmissionType`) | ported |
| `lib/transmitter/INetworkDataHandler.java` | 26 | `src/net.rs` (`NetworkInfo`) | ported as data, see departures |
| `lib/distribution/SplitInfo.java` | 81 | `src/distribution.rs` (`SplitInfo`) | ported, exact |
| `lib/distribution/Target.java` | 214 | `src/distribution.rs` (`Target`, `send_to_acceptors`) | ported, exact |
| `content/network/EnergyNetwork.java` | 183 | `src/net.rs` | ported |
| `content/network/FluidNetwork.java` | 67 | `src/net.rs` | ported |
| `content/network/ChemicalNetwork.java` | 78 | `src/net.rs` + `Removed` | ported (leak is the caller's) |
| `content/network/HeatNetwork.java` | 80 | `src/net.rs` (`tick_heat`) | ported |
| `content/network/InventoryNetwork.java` | 164 | `src/net.rs` (no per-tick work) | partial, see below |
| `content/network/distribution/EnergyHandlerTarget.java` | 23 | `src/distribution.rs` (`EnergyHandlers`) | ported |
| `content/network/distribution/ResourceHandlerTarget.java` | 23 | `src/distribution.rs` (`ResourceHandlers`) | ported |
| `content/network/distribution/*SaveTarget.java` | 78 | — | **not ported, by design** (§2.6: no save-share pass) |

Not in this package: `content/network/transmitter/*` (E6), `content/transporter/*` and
`lib/recipetransfer` (E7), `tile/transmitter/*` and `block/transmitter/*` (E6).

## Per-file notes

### `DynamicNetwork` → `Net` + `LevelNetworks`

Java's `DynamicNetwork<ACCEPTOR, NETWORK, TRANSMITTER>` is generic over three types; in Rust one
`Net` serves all five families and the acceptor list is an `AcceptorIndex` enum, because a level
holds networks of every family at once and the graph operations (orphans, merges, splits) are
identical for all of them. The per-kind part of Java's subclasses is `net::tick`'s `match`.

`positionedTransmitters` (a `Long2ObjectMap`) is `LevelNetworks::cells` plus `cell_of` (the
position index); `transmittersToAdd` is gone because adoption is immediate (see departures).

### `TransmitterNetworkRegistry` → `LevelNetworks`

The Java registry is a static, process-wide singleton with a `HashMap` of dimension data;
`LevelNetworks` is one value per level, keyed by `LevelRef`, held by the mod (§2.1). Everything
else keeps its shape: `invalid` (`invalidTransmitters`), `orphans` (`newOrphanTransmitters`),
`changed` (`networksToChange`), and the tick order of `onTick`.

`DimData.trackTransmitter`/`untrackTransmitter` (per-chunk transmitter sets, used only for the
ticket-level hook) are not ported: chunk unload arrives as `on_chunk_unloaded` per transmitter
(§2.5), so the chunk map has no job.

`OrphanPathFinder` is `LevelNetworks::walk_orphan`; its `chunkMap` of `ChunkAccess` is gone (the
walks use `cell_of`, not the world), and its `Transmitter` lookups become cell lookups. The
compatibility validator is `Compat`.

### `AcceptorCache` → `AcceptorCache<T>`

Java's `RefreshListener` marks a side dirty when NeoForge invalidates a neighbour capability. In
Sunrise the cache is polled and compares the level, the block entity, the block state and the
capability generation (§2.8), so the listener has no equivalent and a machine that changes what it
exposes calls `level.invalidate_capabilities`. The six caches are created per side on first use
rather than all at construction.

`getCachedAcceptor`'s "only on a side whose bit is set" guard is kept as [`Cell::has_acceptor`].

### `NetworkAcceptorCache` → `AcceptorIndex`

Java keeps `Long2ObjectMap<Map<Direction, ACCEPTOR>>` and stores the handler object. Sunrise's
`Capability` is not `Clone` and `BlockCapabilityCache::get` lends it, so the index holds the
*caches* instead: one `BlockCapabilityCache` per (transmitter, side), polled in `Target::accept`.
That is the design's "five equality checks" per acceptor per tick and, with a push listener armed,
two atomic loads. The index is rebuilt wholesale at commit (`rebuild_acceptors`) rather than patched
per changed side; commits are structural events only.

Acceptors are enumerated in **cell order then side order** (deterministic). Java's order is the
iteration order of a fastutil open hash map over `BlockPos.asLong`, which is deterministic for a
given set but not reproducible without reimplementing fastutil's hashing. The total moved is
identical; *which* acceptor of a heterogeneous set gets the extra unit of a remainder can differ.

### `SplitInfo`/`Target` → `distribution`

Ported operation by operation: `send`, `shareAmount`, `remainderAmount`, `unsent`, `totalSent`,
then `sendToAcceptors` → `send_to_acceptors` with `sendPossible`, `shiftNeeded` and
`sendRemainingSplit` in Java's order and with Java's transaction discipline (the probe insert of
`sendPossible` is a nested transaction kept only when the answer fits under the share, so a handler
that refuses is rolled back; every later phase inserts into the caller's transaction).

`Target.needed` (a `Reference2LongLinkedOpenHashMap`) is `Needed`, a `Vec<(index, amount)>` with
order-preserving removal, owned by the network and reused every tick so a steady-state emit does
not allocate. `Reference2LongLinkedOpenHashMap`'s key identity (handler reference) becomes the
handler's index in the call, which is stable for one emit.

`EnergyHandlerTarget`/`ResourceHandlerTarget` are `EnergyHandlers`/`ResourceHandlers<R>` over
`&Capability` slices, for the callers that do build a list (`EnergyUtils.emit`,
`ResourceUtils.emit`, `mekanism_util`'s deferred overloads).

`EnergySaveTarget`/`EnergyTransmitterSaveTarget`/`ResourceTransmitterSaveTarget` are **not**
ported: there is no save-share pass (§2.6).

### The five network kinds

`EnergyNetwork`, `FluidNetwork` and `ChemicalNetwork` are one code path in `net::tick` with the
family's storage rules; the scale formulas are per family (`ContainerType.ENERGY.divideToLevel` for
energy, a plain divide for the resource families) and the emit picks the handler type by
`AcceptorIndex`. `HeatNetwork` is `tick_heat`. `InventoryNetwork`'s only network-level work is
`PathfinderCache.onChanged` on commit/deregister, which belongs to E7's path cache; `Net::dirty`
exposes the commit so E7 can hook it. `InventoryNetwork.calculateAcceptors` (the destination
search) is E7's.

The chemical leak (`ChemicalNetwork.disperse` → `IRadiationManager.dumpRadiation`) is *not* called
from here: `remove` returns the contents that found no home ([`Removed`]) and the tile glue calls
`mekanism_api::radiation::RadiationManager::dump_radiation_chemical`. This keeps the package free of
the radiation crate and is the same split Java has (the network asks the manager singleton).

## Tick cost, as built

Per level per tick (`LevelNetworks::tick`):

1. Three emptiness checks (`invalid`, `orphans`, `changed`) — O(1), no walk, when nothing was
   placed, broken or reconnected.
2. One pass over the live networks, and per network:
   - **energy/fluid/chemical**: `update_scale` — O(1) arithmetic and one `scale_changed` compare;
     then `emit` — O(acceptors) `BlockCapabilityCache::get` polls (two atomic loads with a push
     listener armed), the split over them, and O(cells *drained*) to take the sent amount back out
     of the shares. A network holding nothing returns before opening a transaction.
   - **heat**: one root transaction around each conductor's `simulate`, then O(conductors)
     temperature reads for the mean.
   - **item**: nothing.
3. Nothing else. The orphan walk, the component (split) pass, the acceptor rebuild and the chunk
   list only run on a structural change.

**Allocation: none in steady state.** The cell and network arenas, each network's acceptor index,
chunk list and `Needed` split scratch, and the per-level scratch stamps are all owned and reused; the
emit borrows the index instead of building a target list (Mekanism allocates an `ArrayList` per
network per tick, `DynamicBufferedResourceNetwork.java:232-244`); nothing builds a string or
materialises a resource id on the tick path. The only vector a caller supplies is its own
`take_updates` buffer, which is cleared and reused.

Conflict with the design: §3.1 budgets a per-tick O(N) total recompute; there is none (departure 1
below), so a tick is O(networks) + O(acceptors) + O(drained cells).

## Departures from `docs/networks.md`

1. **No per-tick total recompute (§3.1's "total recompute").** The design recomputes
   `amount = sum(cells)` every tick "so the registry's numbers are exact after an aborted
   transaction". Here no cell's share is ever written inside a transaction: an emit drains what it
   sent only after its root transaction committed, and a pull absorbs only after its own transaction
   committed. The network's total is therefore a running sum that is exact by construction, and
   §2.9's `amount()` recompute while a transaction is open is unnecessary. This removes the one O(N)
   per-tick walk the design budgeted for; a tick is now O(networks) + O(acceptors) + O(cells
   drained).
2. **Merge does not move contents (§2.6.3).** Cells already hold their own shares, so a merge is a
   concatenation and an addition; nothing is poured and no overflow is dispersed. The one-resource
   rule still clears the adopted side's contents if two resources ever meet (unreachable through
   the walk, which refuses the join).
3. **Split is a component pass, not a two-way split test (§2.4.3).** Removing a T-junction makes
   three networks, so `repartition` walks the affected network into all its components instead of
   assuming two. Cost is one O(C) pass per break instead of the design's one BFS over half the
   network.
4. **Removal pours the leaving share into the survivors** (as `updateSaveShares` does) and returns
   the overflow, instead of dropping the leaving cell's share. Without this, breaking one pipe in a
   full network would lose that pipe's worth of contents; Mekanism keeps it.
5. **Pull is the tile's, not the level pass's (§2.7 step 5).** `pull_energy`/`pull_resource` are the
   primitives (extract-then-absorb in one transaction); the per-side loop and the pull backoff stay
   in the tile's `block_entity_tick`, as Java has them. The design allowed this explicitly
   ("keep it in the block entity tick instead"); it means a network's pull order follows vanilla's
   block-entity order rather than the network's.
6. **`INetworkDataHandler` is data, not text.** `NetworkInfo` carries the kind, counts, stored,
   capacity, flow, resource and temperature; the words come from package E6, which can depend on
   `mekanism`'s `MekanismLang` (`this` crate cannot: `mekanism` sits above it).
7. **The heat step is the conductor tile's.** `ITileHeatHandler.simulate` is already ported as
   `mekanism_containers::heat::TileHeatHandler` (package B2), and Java's `ThermodynamicConductor`
   forwards to it; the cell keeps a `Box<dyn TileHeatHandler>` instead of a heat value, and the
   network only owns the order, the transaction and the flow figures.
8. **`countsAsAdjacent` needs the network** (`ThermodynamicConductor.java:162-166`): whether a
   neighbour is a conductor *of this network* decides whether its transfer counts in the "moved"
   figure. `TileHeatHandler` has the method but no way to ask a registry, so E6's conductor must
   answer it (it holds the registry) — the default `true` also counts outside handlers.
9. **Ambient temperature is `CachedAmbientTemperature`'s**, not this package's: the port already
   exists in `mekanism-containers`, with Java's seven-slot cache.

## For E6 (cables, pipes, tubes, conductors, transporters)

The registry is the whole interface; a transmitter tile owns its saved state and drives this:

1. `add(pos, CellSpec, generation)` from `block_entity_on_load` / placement, with the tier's resolved
   capacity and pull rate (and `CellSpec::conductor` for a conductor, plus
   `with_cell_mut(.., |cell| cell.set_conductor(Box::new(..)))` for its `TileHeatHandler`).
2. `set_modes` from saved data, then a connection pass that ends in `set_links` + `set_acceptors`
   (the bitsets are the source of truth the graph follows; keep them symmetric, as
   `canConnectMutual` makes them).
3. Its capability providers answer with `insert_energy` / `insert_resource` (bounded by `free_room`)
   and, for a PULL side, `pull_energy` / `pull_resource` in the tile's tick with the tier's pull
   amount — the network does the extract-then-absorb transaction.
4. `tick(host)` once per level from `level_tick_post`, server side only, then `take_updates(&mut
   vec)` to know whose `NetworkContents` payload is due. A network's `id()` is an arena index and
   **is reused**; the client should key on `Net::id()` only within one level's lifetime, or E6 should
   carry `Cell::net()` per tile as Mekanism's update tag does.
5. `remove(pos)` returns `Removed`: a chemical network's `disperse` is
   `RadiationManager::dump_radiation_chemical(host, level, pos, &chemical, amount)`; fluid and
   energy are voided by ignoring it. `invalidate(pos)` is the unload path (contents stay in the
   tile's own saved data).
6. The unit upgrade (`TileEntityTransmitter.onAlloyInteraction:329-393`) swaps the block under a
   live cell: `remove` + `add` at the same position loses the share (the upgrade should read it
   first, or restore it with `set_share`).

Also E6's: the `BlockCapabilityCache`-per-side `AcceptorCache` (`crate::AcceptorCache`) that fills
the acceptor bitsets, the update tags, and `level.invalidate_capabilities` when a diversion
transporter withdraws a face.

## For E7 (logistical transporters, pathfinding)

`InventoryNetwork` has no network-level tick here, and `Net::dirty` is the hook Java's
`InventoryNetwork.commit`/`deregister` use to drop the path cache (`PathfinderCache.onChanged`).
Read `Net::dirty().acceptors` after `tick` for the networks that committed, and treat a `NetId` that
`net()` no longer answers as a deregistration.

## For C4: the ejector must use this split, not its own

Java's `TileComponentEjector` does not split anything itself: `tile/component/TileComponentEjector.java:227,239`
calls `EnergyUtils.emit(caches, container, rate, tx)` / `ResourceUtils.emit(caches, container, rate, tx)`,
and those end at `EmitUtils.sendToAcceptors(new EnergyHandlerTarget(targets), ..)` /
`new ResourceHandlerTarget<>(targets)` (`util/EnergyUtils.java:131`, `util/ResourceUtils.java:152`) —
which is exactly [`crate::distribution`]. So C4's ejector should collect its handlers with
`mekanism_util::emit::get_handlers_from_caches` and call
`send_to_acceptors(host, tx, &mut EnergyHandlers::new(handlers), &mut SplitInfo::new(amount, n),
&mut Needed::new())` (or the `ResourceHandlers::new(handlers, resource)` form). A second even-split
implementation in C4 would be the one place two packages could disagree about remainders; there is
none here yet because C4 has not written its ejector.

## What the unit tests do and do not reach

`FakeHost` panics on `BackendMut::level_register_capability_listener` (it leaves `BackendMut`
empty, `crates/sunrise-mod-vocab/src/testing.rs:1071`), so no `BlockCapabilityCache` can be polled on
it — see `docs/gaps/port-e5.md`. That splits the tests:

- **Covered**: discovery, merge, split (component pass), removal pour and disperse, the acceptor
  index's contents from the cells' bitsets, the split's arithmetic and remainder order over real
  `FakeBattery` handlers reached through `LevelRef::capability`, the drain of a sent amount, the
  steady-state tick, and the heat network's two passes over real `BasicHeatCapacitor`s.
- **Not covered by unit tests until the test host answers**: the hop from the network's
  `AcceptorIndex` (a `Vec<BlockCapabilityCache>`) to a handler, i.e. the block of
  `send_kind`/`Caches::accept`/`ResourceCaches::accept` that calls `cache.get(host)`. Everything it
  passes to is covered; the cache poll itself is the engine's.
