# Networks: Mekanism's transmitters on the Sunrise mod API

Scope: the five transmitter families and the networks they form.

| Family | Block | Transmitter class | Network class | Carries |
|---|---|---|---|---|
| Universal cable | `BlockLargeTransmitter` | `UniversalCable` | `EnergyNetwork` | energy (`long` J) |
| Mechanical pipe | `BlockLargeTransmitter` | `MechanicalPipe` | `FluidNetwork` | fluid |
| Pressurized tube | `BlockLargeTransmitter` | `PressurizedTube` | `ChemicalNetwork` | Mekanism chemicals |
| Thermodynamic conductor | `BlockSmallTransmitter` | `ThermodynamicConductor` | `HeatNetwork` | heat (temperature) |
| Logistical transporter | `BlockSmallTransmitter` | `LogisticalTransporter`, `DiversionTransporter`, `RestrictiveTransporter` | `InventoryNetwork` | items, as in-flight stacks |

Upstream: `mekanism-src`, branch `26.3`, 10.8.0. All `path:line` citations are relative
to `mekanism-src/src/main/java/mekanism/` for Mekanism and to `sunrise/` for Sunrise. Sunrise citations
use the book under `docs/modding/src/` and the API under `crates/sunrise-mod-vocab/src/` (`mod_api`
re-exports `mod_vocab`; `crates/sunrise-mod-api/src/lib.rs:60`).

---

# 1. How Mekanism's networks work

## 1.1 The five objects

- `Transmitter<ACCEPTOR, NETWORK, TRANSMITTER>` (`common/content/network/transmitter/Transmitter.java:37`)
  is *not* a block entity. It is a plain object owned one-per-block-entity
  (`common/tile/transmitter/TileEntityTransmitter.java:68,75`) and holds all the network-facing state:
  the six connection *modes* (`connectionTypes`, `Transmitter.java:77`), the bitset of sides that actually
  connect to another transmitter (`currentTransmitterConnections`, `:80`), the transmission types it
  carries (`:84`), its redstone sensitivity (`:85`), its `AcceptorCache` (`:79`), a nullable pointer to its
  network (`theNetwork`, `:89`) and an `orphaned` flag (`:90`, initial value `true`).
- `DynamicNetwork` (`common/lib/transmitter/DynamicNetwork.java:25`) is one connected component: a
  `Long2ObjectMap<TRANSMITTER> positionedTransmitters` (`:28`), a set of transmitters not yet committed
  (`:29`), a per-network acceptor index (`NetworkAcceptorCache`, `:30`), the level (`:32`) and a UUID.
- `DynamicBufferedNetwork` (`common/lib/transmitter/DynamicBufferedNetwork.java:22`) adds the shared store:
  `chunks` (`:25`), `capacity` (`:28`), `currentScale` for the client's fill animation (`:33`), and the
  per-network `container`/`energyContainer` in the subclasses.
- `DynamicBufferedResourceNetwork` (`common/lib/transmitter/DynamicBufferedResourceNetwork.java:34`) is the
  fluid/chemical shape: one `CONTAINER` (`:39`), `lastType` (`:41`) and `prevTransferAmount` (`:42`).
- `TransmitterNetworkRegistry` (`common/lib/transmitter/TransmitterNetworkRegistry.java:41`) is a static,
  per-process registry: `dimensionStore` (`:43`), the global live network set (`:44`), the client's
  network map (`:45`), a set of transmitters to remove (`:46`) and a set of networks to commit (`:47`).

Nothing about a network is a level object, a chunk object or a capability. It is a mod-side graph rebuilt
from block entities.

## 1.2 Forming connections (a pipe's six sides)

A side's *mode* is a `ConnectionType` — `NORMAL`, `PUSH`, `PULL`, `NONE`
(`common/lib/transmitter/ConnectionType.java:20-24`); `canAccept()` is NORMAL|PULL (`:66`) and
`canSendTo()` is NORMAL|PUSH (`:71`). Modes are set by sneak-right-click (`TileEntityTransmitter.java:267`)
and are saved (`Transmitter.java:499`).

`refreshConnections()` (`Transmitter.java:540`) is the whole connection pass, server only:

1. `recheckRedstone()` (`:517`) — if the block is redstone sensitive and the signal changed, mark the
   network dirty (`:528`).
2. `getPossibleTransmitterConnections()` (`:292`) — six `getTileEntity` probes; bit set when the neighbour
   is a transmitter of a shared `TransmissionType` **and** `canConnectMutual` (`:389`) holds, i.e. neither
   side's mode is `NONE` and neither is redstone-disabled (`:408-419`).
3. `getPossibleAcceptorConnections()` (`:336`) — six probes; for each side, `canConnectMutual` then
   `isValidAcceptor` (`:381`: "not a transmitter I can carry to, and my cached acceptor there is non-null").
   A side whose chunk is not loaded gets `setForceUpdate()` and no answer (`:348-351`).
4. Newly set transmitter bits are rechecked on the *neighbour* too, one side only, when this segment has no
   network (`:612-628`) — the fix for pipes reconnecting across a chunk border.

`onNeighborBlockChange()` (`:644`) calls exactly this; it is the only structural trigger besides placement,
removal and mode changes.

## 1.3 Network formation: orphans, one BFS, merge

Mekanism never edits a network in place. Every structural change turns its transmitters into *orphans* and
a single pass re-forms networks from them.

- A new or reloaded block entity registers itself as an orphan: `onWorldJoin` →
  `registerOrphanTransmitter` (`TileEntityTransmitter.java:180-192`).
- `markDirtyTransmitters()` (`Transmitter.java:649`) notifies neighbours and calls
  `TransmitterNetworkRegistry.invalidateTransmitter` (`:653`).
- Invalidation puts the network's transmitters back in the orphan bucket:
  `DynamicNetwork.invalidate` (`DynamicNetwork.java:116-137`) removes dead transmitters (`:142`), takes
  each transmitter's saved share (`takeShare`, `:128`), clears its network pointer and marks it an orphan
  (`:129-130`), then deregisters the network (`:136`).
- The orphan pass (`TransmitterNetworkRegistry.java:394-409`) drains the orphan map and, per orphan, runs
  `OrphanPathFinder` (`:223`): a breadth-first walk over neighbouring transmitter tiles (`:274-304`) that
  collects the orphans reachable with the same transmission type and compatible buffers (a
  `CompatibleTransmitterValidator`, `common/lib/transmitter/CompatibleTransmitterValidator.java:12-62`,
  which refuses to put steam into water, `:64-102`) and records every *existing* network it touches
  (`:296-301`).
- `getNetworkFromOrphan` (`:242-272`): one network found → adopt into it; none → create one; several →
  create a new one and merge them (`startPoint.createNetworkByMerging(networksFound)`, `:268`), then
  `addNewTransmitters` (`:270`).
- `commit()` (`DynamicNetwork.java:50-79`) finishes the job for one network: for each queued transmitter it
  rebuilds the network's acceptor index for all six sides (`:62-64`), points the transmitter at the network
  (`:65`) and adds it to `positionedTransmitters` (`:105-107`); then it commits the acceptor index (`:77`).
  The per-kind overrides add capacity and absorb the transmitter's share
  (`DynamicBufferedNetwork.java:61-70`), clamp the total (`:75`) and mark the packet range stale (`:82`).

Merging two *already formed* networks does not go through the registry: two buffered transmitters of
compatible networks merge opportunistically in `BufferedTransmitter.recheckConnectionPrechecked`
(`common/content/network/transmitter/BufferedTransmitter.java:119-169`) — adopt into the non-empty one
(`:134-139`), adopt transmitters and acceptors (`:147`), deregister the other (`:150`), commit (`:152`),
clamp (`:156`) and push an update to every adopted transmitter (`:163-165`). The same file explains why a
network may not be joined while either side is still an orphan (`:50-53`).

Splitting is not an algorithm: a removal invalidates the network (1.4) and the orphan BFS re-forms whatever
is still connected, so a removal costs a full re-discovery of that network.

## 1.4 Removal, upgrade and the last transmitter

`TileEntityTransmitter.setRemoved` (`:165-171`) → `onWorldSeparate` (`:194-209`) →
`invalidateTransmitter` (`:205`). Invalidation as above. If the removed segment was the network's last, the
share is dispersed first: `DynamicNetwork.invalidate:117-121` → `onLastTransmitterRemoved`, implemented by
`DynamicBufferedResourceNetwork.java:191-195` (chemicals leak radiation through
`ChemicalNetwork.disperse`, `common/content/network/ChemicalNetwork.java:32-38`); energy and fluid are
voided.

The alloy upgrade (`TileEntityTransmitter.onAlloyInteraction`, `:329-393`) distributes save shares, marks up
to eight segments as upgrading, swaps each block, moves the state to the new transmitter and finally
invalidates the whole network (`:386`).

## 1.5 Chunk load and unload

Two independent signals:

- Chunk ticket level: `TransmitterNetworkRegistry.onTicketLevelChange`
  (`TransmitterNetworkRegistry.java:139-157`) watches only the boundary at `ChunkMap.MAX_VIEW_DISTANCE`
  ("loaded" versus "not loaded" — not the ticking boundary) and records it per chunk (`:332-346`). Once per
  tick `handleChangedChunks` (`:159-160`, `:348-375`) calls `chunkAccessibilityChange` on every transmitter
  of that chunk (`TileEntityTransmitter.java:211-221`): unloading takes the save share and detaches the
  segment (`validateAndTakeShare` then `onWorldSeparate`, `:218-219`), loading re-registers it as an orphan
  (`:215`).
- Block entity unload: `onChunkUnloaded` (`:156-162`) takes the share; `setRemoved` (above) drops it.

So a chunk that stops being loaded removes its segments from all networks and the networks re-form; a chunk
that comes back adds orphans and the next tick merges them. There is no persisted graph: the graph is always
rediscovered from block entities.

## 1.6 What is saved

Per transmitter tile, in its own block entity NBT:

- connection modes, the two connection bitsets, redstone sensitivity (`Transmitter.java:495-500`);
- the transmitter's share of the network buffer (`UniversalCable.java:126-132`,
  `BufferedResourceTransmitter.java:72-78`, `ThermodynamicConductor.java:94-104`);
- item transits and the colour (`LogisticalTransporterBase.java:413-423`,
  `common/content/network/transmitter/LogisticalTransporter.java:104-108`);
- diversion modes (`DiversionTransporter.java:108-112`).

The network itself saves nothing. Instead, on save the *network's* buffer is pushed back out into the
per-tile shares: `BufferedResourceTransmitter.write` calls
`network.validateSaveShares(this, null)` (`BufferedResourceTransmitter.java:74-77`) →
`DynamicBufferedNetwork.validateSaveShares` (`:159-172`, at most once per game tick per network, guarded by
`lastSaveShareWriteTime`) → `DynamicBufferedResourceNetwork.updateSaveShares` (`:198-213`) which walks the
network's transmitters, gives each a `SaveShareJournal`, and pours the buffer into them with
`EmitUtils.sendToAcceptors` (`:208`); whatever does not fit is dispersed (`:209-211`). Each transmitter then
writes that share (`UniversalCable.java:131`). Energy does the same
(`EnergyNetwork.java:90-100`). The network also marks every chunk it spans dirty at most once per tick
(`DynamicBufferedNetwork.markDirty`, `:174-182`) so the shares reach disk.

Read the other way: the per-tile shares are an approximation of the network buffer, refreshed at most once
per tick and exactly at save time.

## 1.7 The tick

One static subscriber, `ServerTickEvent.Post` (`TransmitterNetworkRegistry.java:125-136`), in this order and
after every level has ticked:

1. `handleChangedChunks` (`:127`)
2. `removeInvalidTransmitters` (`:128`, `:163-177`)
3. `assignOrphans` (`:129`, `:195-197`)
4. `commitChanges` (`:130`, `:199-207`)
5. only if `event.getServer().tickRateManager().runsNormally()` (`:131`): `net.onUpdate()` for every network
   (`:132-134`).

The block entity tick does the per-tile work *before* that, inside the level tick
(`TileEntityTransmitter.tickServer`, `:110-112`): `onUpdateServer` (`:99-108`) drains the `markJoined` flag
and, if `forceUpdate` is set, runs a full `refreshConnections()` (so a placed segment connects on its first
tick); `TileEntityResourceTransmitter.onUpdateServer` (`:73-76`) additionally runs
`pullFromAcceptors(level)` for PULL sides. So: machines tick, then pipes pull, then (server tick end) networks
emit and merge.

`HeatNetwork.onUpdate` (`common/content/network/HeatNetwork.java:48-70`) is the exception to the
emit model: it runs a simulation pass over every conductor in one transaction (`:52-59`), then a second pass
to sum temperatures (`:63-69`), because heat flows *between* segments rather than through one shared buffer.

## 1.8 Acceptors: where the network meets the world

Three layers:

1. Per transmitter, `AcceptorCache` (`common/lib/transmitter/acceptor/AcceptorCache.java:20`) holds six
   NeoForge `BlockCapabilityCache`s (`:35-49`, created with `BlockCapabilityCache.create`,
   `:47`) — one per side — and a byte of "which sides currently have an acceptor"
   (`currentAcceptorConnections`, `:28`). A cache is asked through
   `getCachedAcceptor(side)` (`:53`) or `getConnectedAcceptor(side)` (`:76`).
2. Invalidation is push-based: each cache carries a `RefreshListener`
   (`:100-144`) that NeoForge calls when the neighbour's capability may have changed; it marks that side
   dirty on the network (`transmitter.markDirtyAcceptor(side)`, `:140`) rather than re-querying during the
   invalidation, so blocks have a tick to work out their own capabilities.
3. Per network, `NetworkAcceptorCache` (`common/lib/transmitter/acceptor/NetworkAcceptorCache.java:22`)
   is the flat index the emit loop uses: `Long2ObjectMap<Map<Direction, ACCEPTOR>>` keyed by acceptor
   position (`:24`), rebuilt on `commit()` from the per-side dirty set (`:69-82`) by
   `updateTransmitterOnSide` (`:27-42`). Note it stores the *handler object*, not a position to look up
   later.

Emit then iterates `getAcceptorValues()` and builds a target list each tick
(`DynamicBufferedResourceNetwork.java:231-245`, `EnergyNetwork.java:115-129`), splitting the buffer evenly
across the targets (`EmitUtils.sendToAcceptors` on a `SplitInfo(amount, handlerCount)`,
`common/util/EmitUtils.java:44-57`), each split in a nested transaction
(`common/util/ResourceUtils.java:141-155`).

Which side is an "acceptor" is per kind and is *cached at connection time*, so a machine that gains or loses
a capability must tell the world: `invalidateCapabilities` / `invalidateCapability(side)` on the tile
(`TileEntityResourceTransmitter.java:79-104`, `DiversionTransporter.java:63-76`).

## 1.9 Buffers, capacity and per-tier throughput

- Energy: `CableTier` capacities 8 000 / 128 000 / 1 024 000 / 8 192 000 J
  (`common/tier/CableTier.java:28-31`); a network's capacity is the sum over its cables
  (`DynamicBufferedNetwork.updateCapacity`, `:130-145`). There is no per-tick rate limit: `tickEmit`
  (`EnergyNetwork.java:102-129`) offers the whole buffer, and a PULL side is limited by the cable's free
  space (`getAvailablePull`, `UniversalCable.java:88-90`). Mekanism's *containers* are `long`, but the
  capability is NeoForge's `int` one call at a time: `EnergyHandler.insert/extract` take and answer `int`
  (`AutomatedEnergyHandler.java:57,68`) and the network widens with `Ints.saturatedCast`. Sunrise's `u32`
  is the same shape and wider than `int`, so the port keeps `u64` totals mod-side and speaks `u32` at the
  boundary — no gap.
- Fluid: `PipeTier` storage 2 / 8 / 32 / 128 buckets (`common/tier/PipeTier.java:26-29`) **and** a
  transfer rate of 1 / 4 / 8 / 32 buckets per tick (`:74-76`). The rate limits how much a PULL side may
  take from its neighbour (`BufferedResourceTransmitter.getAvailablePull`, `:183-186`) and nothing else:
  emit offers the buffer and machines may drain a pipe's exposed handler without a rate limit.
- Chemical: `TubeTier` 4 / 16 / 256 / 1 024 buckets (`common/tier/TubeTier.java:30-33`).
- Heat: no capacity sum; each conductor has its own `VariableHeatCapacitor`
  (`ThermodynamicConductor.java:39,44`) and the network only averages temperatures
  (`HeatNetwork.java:63-69`).
- Items: no buffer at all. `TransporterTier` pull amount 1 / 16 / 32 / 64 items
  (`common/tier/TransporterTier.java:26-29`) and speed 5 / 10 / 20 / 50 percent of a block per tick
  (`:75-77`); `getCost()` turns speed into path cost (`LogisticalTransporterBase.java:429-431`, and
  `RestrictiveTransporter.getCost()` = 1000, `RestrictiveTransporter.java:12-14`, makes it a wall for
  routing).

## 1.10 Per kind

**Energy** (`common/content/network/EnergyNetwork.java:27`): one `energyContainer`, adopt merges the fill
scales and the stored amount (`:56-69`), `tickEmit` empties the container into acceptors (`:102-113`), and a
PULL cable pulls from its six sides (`UniversalCable.java:60-86`) with "simulate by inserting first, then
commit" so a lying neighbour cannot dupe (`:73-81`).

**Fluid** (`common/content/network/FluidNetwork.java:17`): the same via `DynamicBufferedResourceNetwork`,
which refuses to merge networks holding different fluids (`:127-132`), keeps `lastType` with the amount for
the client (`:41`, `:146-159`), and advances `currentScale` by at most 0.02 per tick for the fill animation
(`:162-171`).

**Chemical** (`common/content/network/ChemicalNetwork.java:20`): the same plus radiation leakage when the
last tube goes (`:32-38`).

**Heat**: described above; a conductor counts another conductor in the network as an acceptor
(`ThermodynamicConductor.isValidAcceptor`, `:71-75`) and asks the acceptor cache for neighbours
(`getAdjacent`, `:151-160`); its client temperature is synced only when it drifts by more than 5 %
(`onContentsChanged`, `:132-144`).

**Items** (`common/content/network/transmitter/LogisticalTransporterBase.java:67`): no buffer; a
`Int2ObjectMap<TransporterStack> transit` (`:69`) of stack ids, plus `needsSync` (`:70`).

- `onUpdateServer` (`:154-192`): if a pull backoff `delay` (`:74`, `:158-166`) has expired, `tryPull`
  (`:194-224`) offers an `anyItem` request from each PULL neighbour to `insert`, then sets a 10-tick delay
  on success or an exponential backoff capped at 40 ticks (`:211-219`).
- `insert` (`:480-492`) resolves the side, asks the tier's `pullAmount`, and rejects when
  `canInsertToTransporter` fails (`:484`).
- Path selection: `insertUnchecked` (`:516-534`) calls a path calculator (A\* or round-robin) *inside the
  caller's transaction* to decide how many items are actually routable, queues the stack's emission with a
  `RootCommitJournal` (`:529-531`) so it only exists if the caller commits, and `emitStack` (`:536-541`)
  adds it and syncs it.

**Pathfinding** (`common/content/transporter/TransporterPathfinder.java:40`): destination candidates come
from the network's acceptor index (`InventoryNetwork.calculateAcceptors`,
`common/content/network/InventoryNetwork.java:50-115`), each filtered by a predicted insert against
in-flight items (`:90`), then A\* over the network's transmitters
(`TransporterPathfinder.Pathfinder`, `:365-547`): g-score is the sum of `getCost()` (`:459`), the heuristic
is Euclidean distance (`:405,467`), the search is bounded by `max(2·distance, 4)` blocks (`:428,446`), and a
neighbour that is not a transmitter is tested as the destination with a full insert simulation
(`:482-510`). Paths are cached per network (`common/content/transporter/PathfinderCache.java:21`) and the
whole cache is dropped whenever a network commits or deregisters (`InventoryNetwork.java:117-129`).
Idle stacks get a synthetic path along free connections (`IdlePath`, `:189-296`) so items visibly drift.

**Colour** (`LogisticalTransporter`, `:29-48`): a nullable `EnumColor`; two transporters only connect when at
least one is uncoloured or the colours match (`LogisticalTransporterBase.isValidTransmitterBasic`,
`:133-141`); a stack only enters a transporter whose colour is null or equal to the stack's
(`TransporterStack.canInsertToTransporter`, `common/content/transporter/TransporterStack.java:294-312`).

**Diversion** (`common/content/network/transmitter/DiversionTransporter.java:31`): a per-side tri-state
(`modes`, `:33`) gated on redstone (`modeReqsMet`, `:174-186`) that can suppress a side entirely
(`canConnect`, `:170-172`) and withdraw the tile's insert capability (`:165-167`, `:133-147`).

**Restrictive**: a basic-speed transporter with cost 1000, used to fence a network off.

## 1.11 Client synchronisation and rendering

Three channels, deliberately different in cadence:

1. **Per transmitter, on change**: the reduced update tag carries connection bits, the mode array and the
   network UUID (`Transmitter.writeReducedUpdatedTag`, `:426-434`), and the client either creates a stub
   network for an unknown UUID, joins the known one, or clears its network (`handleUpdateTag`, `:437-478`).
   Ramps and the per-tile contents (fluid type, `currentScale`) ride the *initial* tag only
   (`TileEntityResourceTransmitter.writeUpdatedTag`, `:107-117`). Sent by `sendUpdatePacket()` when a
   connection, a colour or a mode changes.
2. **Per network, at most once per tick, when the picture changes**: `PacketNetworkScale`
   (`common/network/to_client/transmitter/PacketNetworkScale.java:14`) plus
   `PacketFluidNetworkContents` / `PacketChemicalNetworkContents`, posted from the transfer events
   (`common/Mekanism.java:395-410`) and addressed to the network's players by a bounding-box radius test
   (`PacketUtils.sendToAllTracking(DynamicBufferedNetwork…)`, `common/network/PacketUtils.java:160-186`;
   `Range3D` cached per network, `DynamicBufferedNetwork.getPacketRange`, `:185-225`).
3. **Per transporter, per tick, only if something moved**: `PacketTransporterBatch` (one packet with the
   deletions and the updated stacks, `common/network/to_client/transmitter/PacketTransporterBatch.java:18-37`)
   and `PacketTransporterSync` on emission (`LogisticalTransporterBase.java:539`); sent to the chunk's
   watchers. The client advances each stack by the tier speed per client tick
   (`onUpdateClient`, `:148-152`) so no packet is needed for movement.

Rendering:

- Pipes and tubes draw the network's fluid/chemical inside the pipe: stage = fill level
  (`RenderMechanicalPipe.java:56`, 100 stages, height 0.45, `:32-34`), the fluid's still texture and tint
  (`:51-53`), the resizeable cuboid per side plus a core cube (`:104-182`), and nothing at all when the
  network is empty (`shouldRenderTransmitter`, `:185-194`). Tubes are the same with a chemical tint.
- Cables draw an energy overlay from `currentScale`.
- Transporters draw each in-flight stack as an item model with an optional coloured box
  (`RenderLogisticalTransporter.java:46-104`), positioned by progress along the side the stack is crossing:
  `side.step() * (progress/100 - 0.5) + (0.5, 0.25, 0.5)`
  (`common/util/TransporterUtils.java:70-75`).
- The pipe's *shape* is blockstate-driven: `ConnectionType` per side feeds the baked model and the
  collision boxes (`TileEntityTransmitter.getCollisionBoxes`, `:289-305`), so a connection change is a block
  update, not a per-frame draw.

---

# 2. A Rust design on the Sunrise mod API

Everything below is `mod_api` only: no `sunrise-client`, no `Game`. Names in `code font` are the real API.

## 2.1 Where the state lives

Three homes, chosen by what the engine guarantees for each:

| State | Home | Why |
|---|---|---|
| Graph (cells, networks, connections), acceptor index, path cache, `currentScale`, `prevTransferAmount` | a module-level registry in the mod crate, keyed by `LevelRef` | runtime cache, rebuilt from block entities; never saved |
| Per-transmitter persisted state: buffer share, connection modes, colour, diversion modes, transit stacks, heat, pull backoff | the transmitter's own block entity (saved compound / attachments) | journaled, saved with the chunk, gone with the tile — `docs/modding/src/concepts/transactions.md:36-45` |
| What the client draws | the block entity's update tag plus one typed payload per network | `block_entity_update_tag` / `ToClient<T>` |

Why not a level attachment for the graph: `AttachmentType::get` returns a **clone** of the value
(`crates/sunrise-mod-runtime/src/attachments.rs:466-475`), and only a borrowed read exists
(`with_decoded`, `:489-499`) — there is no `&mut T` access, so a mutable graph in an attachment would need
interior mutability, which the transaction journal does not see (`docs/modding/src/concepts/transactions.md:26`).
A `HashMap<LevelRef, LevelNetworks>` in the mod is a cache by definition: it can be thrown away and rebuilt
from block entities, which is exactly what Mekanism's registry is.

Why the share is *per tile* rather than one network buffer: the network's shared store must be a storage the
journal covers, or an aborted transfer silently leaks. Block-entity slots, the saved compound and
attachments are covered (`docs/modding/src/concepts/transactions.md:36-45`;
engine side: `crates/sunrise-client/src/game/runtime/transactions.rs:766-820` journals any holder, `:1317-1328`
restores it). Entity, player, chunk and level attachment maps are journaled by the same code
(`transactions.rs:150-153`), so the
alternative was possible; per-tile shares are chosen because they make the *save* free and the *split*
exact. See 2.6.

`LevelRef` is `Copy + Eq + Hash` (`crates/sunrise-mod-vocab/src/world/types.rs:290-299`), so the registry key
is a plain hash map. The registry's lifetime is driven by two hooks: `level_load` and `level_unload`
(`crates/sunrise-mod-vocab/src/hooks/level_unload.rs:13-19`: "drop what the mod kept for it").

## 2.2 Data structures

```rust
// One entry per transmitter block entity that is loaded on the server.
struct Cell {
    pos: [i32; 3],
    kind: Kind,               // Cable, Pipe, Tube, Conductor, Transporter — 3 bits
    tier: u8,                 // CableTier/PipeTier/... ordinal from the block
    net: NetId,               // dense index into LevelNetworks::nets, NONE while orphaned
    mode: [Mode; 6],          // 2 bits each: Normal, Push, Pull, None
    links: u8,                // bit s: side s connects to another transmitter
    acceptors: u8,            // bit s: side s has an acceptor
    flags: CellFlags,         // inaccessible, force_update, pull_blocked, has_pull
    share: Share,             // the transmitter's part of the network buffer (see 2.6)
    pull_delay: u8, pull_backoff: u8,
    gen: u64,                 // block entity generation this cell was built from
}

struct Net {
    id: NetId,
    kind: Kind,
    cells: Vec<CellId>,       // dense, insertion-ordered: deterministic tick order
    acceptors: Vec<Acceptor>, // (pos, side, Capability<..>) flattened per kind
    capacity: u64,            // sum of the cells' tier capacities; exposed as u32 (2.9)
    amount: u64,              // cached sum of `share`; exact after 2.9's rules
    last_type: Option<Res>,   // fluid/chemical identity
    scale: f32, prev_transfer: u64,
    chunks: Vec<[i32; 2]>,    // for the network payload's recipients
    dirty: Dirty,             // structural | contents | scale
    pending_sync: bool,
}

struct LevelNetworks {
    nets: Vec<Option<Net>>,   // arena; NetId is an index, reused
    free: Vec<NetId>,
    cell_of: HashMap<[i32; 3], CellId>,   // the graph's vertex index
    cells: Vec<Option<Cell>>,
    orphans: Vec<CellId>,     // drained each tick
    changed: Vec<NetId>,      // set for commit
    invalid: Vec<CellId>,
    paths: PathCache,         // 2.11
    scratch: Scratch,         // reused BFS/A* buffers, see 3.2
}
```

`Mode` and `Kind` are `repr(u8)` enums, `Mode` mirroring `ConnectionType`
(`common/lib/transmitter/ConnectionType.java:20`); `Share` is `{ amount: u64, res: Option<Res> }` for
fluid/chemical, `u64` for energy, `f64` for heat, nothing for items.

Connections live in the blockstate as six `ConnectionType` properties, so the pipe's shape is the baked
model's job (`register_block_state_models`) and a connection change is one block update. The block entity
keeps the same six modes as saved data because a `ConnectionType` can be PUSH/PULL, which the model does not
show; the blockstate carries the *shape* (`None` / `Connection` per side, as a fence does).

The colour of a transporter is a blockstate property too, not block entity data, because block tint sources
receive only the state and the level: "Block entities are not part of it"
(`crates/sunrise-mod-vocab/src/hooks/register_block_tint_sources.rs:51-56`). This is a small divergence from
Mekanism, which tints from model data; it costs one extra property and saves a per-frame lookup.

## 2.3 Registration surface

One block entity type per family-tier, one `BlockEntityPart` per type, and these declarations:

```rust
// Capabilities this mod publishes and consumes.
pub const CHEMICALS: CapabilityKey<dyn ResourceHandler<ChemicalResource>> =
    CapabilityKey::new("mymod:chemicals");            // crates/sunrise-mod-vocab/src/item/capability.rs:17,73
pub const HEAT: CapabilityKey<dyn HeatHandler> = CapabilityKey::new("mymod:heat");
// ITEMS / FLUIDS / ENERGY are the game's: item/capability.rs:17-33, block/fluid_capability.rs:237,
// item/energy_capability.rs:27.
```

`r.block_entity_capability(&ENERGY, &cable, …)` and friends expose each transmitter's view of its network
(Mekanism exposes the *network* container from every segment, `UniversalCable.getContainer`,
`UniversalCable.java:92-94`); the handler is a thin adapter over the registry, described in 2.9. The way the
handler is reached — `level.capability(host, &ENERGY, pos, side)`
(`crates/sunrise-mod-vocab/src/item/capability.rs:184-216`) — is what a neighbour does, and what our own
acceptor caches do.

Per-tick and per-change hooks are attached as `BlockEntityPart` methods:

| Moment | Hook | Sunrise |
|---|---|---|
| a transmitter's server tick | `block_entity_tick` | `hooks/block_entity_tick.rs:24-31` |
| its client tick | `block_entity_client_tick` (opt in with `block_entity_client_ticks`) | `hooks/block_entity_client_tick.rs:33-40`, `hooks/block_entity_client_ticks.rs:17` |
| it was added or reloaded | `block_entity_on_load` | `hooks/block_entity_on_load.rs:10-17` |
| its chunk unloads | `on_chunk_unloaded` | `hooks/on_chunk_unloaded.rs:35-42` |
| it is being removed | `pre_remove_side_effects` | `hooks/pre_remove_side_effects.rs:29-47` |
| a neighbour changed | `neighbor_changed` | `hooks/neighbor_changed.rs:10-19` |
| it holds an item stack being pushed in | a capability provider | `concepts/capabilities.md:20-45` |
| the level finished a tick | `level_tick_post` | `hooks/level_tick_post.rs:8-9` |
| level open/close | `level_load`, `level_unload` | `hooks/level_unload.rs:13-19` |
| drawing contents/items | `block_entity_submit` | `hooks/block_entity_submit.rs:18-25` |

## 2.4 Graph maintenance

### 2.4.1 Connection pass (per transmitter, on change)

`refresh_connections(cell)` mirrors `Transmitter.refreshConnections` (`Transmitter.java:540`) with the
engine's capability lookups instead of NeoForge's:

1. redstone: `level.has_neighbor_signal(host, pos)` (`neighbor_changed` supplies a `LevelTicksHost`,
   `crates/sunrise-mod-vocab/src/hooks/notes.rs:17`).
2. for each of the six sides: `let Some(other) = host.block_entity(level, n) else { … }`, then
   `other.kind(host)` (`host/block_entities.rs:45`). A neighbour of the same `Kind` whose opposite mode is
   not `NONE` is a link. A neighbour of a *different* kind's family (e.g. tube vs pipe) is not a link and is
   not an acceptor either (Mekanism's rule, `Transmitter.isValidAcceptor`, `:381-387`).
3. an acceptor side is `level.capability(host, KEY, n, Some(opposite))` returning `Some`, guarded by
   `level.is_loaded(host, n)` (`host/level_chunks.rs:26-33`: "a block read or write there finds the world");
   when the neighbour is not loaded, set `flags.force_update` and leave the side unset, as
   `Transmitter.java:348-351` does.
4. diff the link/accept set; new links set `dirty = Structural` on `net`; a changed link on a transmitter
   with a network also invalidates that network (2.4.3).

The acceptor capability itself is *not* cached here; it is looked up through `BlockCapabilityCache` per side
(2.8), which is the engine's equivalent of `AcceptorCache`.

### 2.4.2 Discovery (one BFS)

`assign_orphans(level, host)` runs each tick and mirrors `OrphanPathFinder`
(`TransmitterNetworkRegistry.java:242-304`):

```
for seed in drain(orphans):
    if seed is still the block entity it was built from and seed.net == NONE:
        found.clear(); members.clear(); queue.clear()
        queue.push(seed); seed.net = RESERVED
        while let Some(id) = queue.pop_front():
            for side in six where links bit s:
                let Some(n) = cell_of.get(neighbour) else { continue };   // nothing there
                if kind(n) != kind(seed) { continue };                     // other family: not a link
                if n.net == NONE and compatible(n)  { members.push(n); n.net = RESERVED; queue.push(n) }
                else if n.net != RESERVED          { found.push(n.net) }
        found.dedup()
        target = match found.as_slice() { [one] => one, [] => new_net(kind(seed)), _ => merge(found) }
        adopt(target, members)      // rebuild acceptors, capacity, shares, net back-pointer
        changed.push(target)
```

`merge(found)` folds the existing networks into one and returns it (2.4.3), which is what
`createNetworkByMerging` does (`TransmitterNetworkRegistry.java:268`).

`compatible(a, b)` is `CompatibleTransmitterValidator` (`CompatibleTransmitterValidator.java:24-102`): for
pipes and tubes it refuses a merge/join when both sides already hold different resources
(`isCompatibleWith`, `DynamicBufferedResourceNetwork.java:127-132`). Colour compatibility is checked at link
time instead (`LogisticalTransporterBase.isValidTransmitterBasic`, `:133-141`), which is where Mekanism
checks it too.

### 2.4.3 Invalidate, merge, split

**Invalidate** (removal, mode change, unload): `invalidate(net, trigger)` walks `net.cells`, sets each
`cell.net = NONE`, pushes it to `orphans`, and drops the network (returning its `NetId` to `free`). Cost
O(|net|), same as `DynamicNetwork.invalidate` (`:116-137`).

**Merge** (two formed networks): adopt the smaller into the larger:

```
fn merge(into, from):
    for id in from.cells: cells[id].net = into; into.cells.push(id)
    into.capacity += from.capacity
    into.amount   += from.amount
    move_shares_into(into, from)      // 2.6: the two buffers must become one
    into.acceptors.extend(from.acceptors); dedup by (pos, side)
    into.last_type = coalesce(into.last_type, from.last_type)   // refuses on mismatch
    into.chunks.extend(from.chunks)   // dedup
    from.cells.clear(); free(from)
    mark every adopted transmitter for a client resync   // Mekanism: BufferedTransmitter.java:163-165
```

O(|from|) — pick the smaller side by `cells.len()`, as `BufferedTransmitter.recheckConnectionPrechecked`
does implicitly (`:134-139`).

**Split** (a link or a cell removed): do *not* invalidate the whole network. Remove the cell (or the link),
then verify with one BFS from a neighbour of the cut, bounded by the old network's cell count:

```
// a cell was removed:
fn split_test_after_remove(net, former_cell):
    reach from one surviving neighbour, staying inside net.cells, until ids.len() == net.cells.len()
    if ids.len() == net.cells.len() { /* still one network, done */ }
    else { move ids into a fresh network; the rest stays in net }   // two components only

// a link between a and b was removed (both cells survive):
fn split_test_after_unlink(net, a, b):
    ra = reach(from a, inside net.cells, stop when |ra| > |net.cells| / 2)
    if |ra| == net.cells.len() { return }            // still connected through elsewhere
    rb = net.cells - ra                              // the other side
    move the smaller of (ra, rb) into a fresh network
```

One BFS over the old network's size, once per break — the same order as Mekanism's full re-discovery but
without rebuilding the acceptor index for the surviving part. A break that leaves one side empty is a no-op
beyond the removal itself.

This is the one place the port deliberately differs from Mekanism (which invalidates and rediscovers
everything, `:116-137` + `:394-409`). Observable behaviour is identical; the cost on a large network is
lower.

### 2.4.4 Ordering within a tick

`assign_orphans` → `commit_changed` → network ticks, exactly the order of
`TransmitterNetworkRegistry.onTick` (`:126-136`), so a merge caused by a placement is visible to the emit of
the same tick.

## 2.5 Chunk unload, reload, removal, recovery

- **Unload**: `on_chunk_unloaded` (`hooks/on_chunk_unloaded.rs:35-42`) fires per transmitter, before its copy
  is dropped, *after* the chunk was saved. Take nothing here: the tile's share is already in its saved data
  (2.6). Remove the cell, invalidate its network, run one split test, drop the cell. The per-network
  `chunks` list loses that chunk.
- **Reload**: `block_entity_on_load` (`hooks/block_entity_on_load.rs:10-17`) gives a fresh identity with
  saved data applied; build the cell (share read from the saved compound), push to `orphans`. The next tick
  merges it, and `refresh_connections` runs immediately because `flags.force_update` starts set — Mekanism's
  `onAdded` (`TileEntityTransmitter.java:174-178`).
- **Removal**: `pre_remove_side_effects` (`:29-47`) runs inside the level write with the block entity still
  readable: drop the cell, invalidate, split-test. It is *not* called under update flag 256 and not when a
  block entity removes its own block, so the authoritative path is the neighbour: a removed transmitter's
  neighbours get `neighbor_changed` (`hooks/neighbor_changed.rs:10-19`) and their `refresh_connections` finds
  no block entity there, which drops the cell (Mekanism's `isValid()` guard, `Transmitter.java:241-243`).
  Serve both; use whichever arrives first.
- **Recovery**: after a `/reload`-like event or a suspected miss, `host.query(&TRANSMITTER_SEEN)`
  (`docs/modding/src/concepts/attachments.md:74-97`) enumerates every block entity carrying an attachment of
  a given type, which is the only public way to enumerate block entities of a type in a level. Query is a
  snapshot and allocates, so it is a diagnostic, not a per-tick tool.

A transmitter can be loaded while its chunk does not tick (`chunk_ticket_level_updated`,
`hooks/chunk_ticket_level_updated.rs:23-28` gives `ChunkTicketLevel::Loaded`/`Unloaded`). Mekanism only acts
on the loaded/unloaded boundary (`ChunkMap.MAX_VIEW_DISTANCE`, `:143-152`), which is what
`on_chunk_unloaded` gives, so the ticket hook is not needed for parity; it is the right hook if a port wants
to stop networks at the entity-ticking boundary instead.

## 2.6 What is saved, and how a split divides the contents

Per transmitter, in its own block entity:

```text
{modid}:transmitter: { conn: [6 x 0..3], pull_delay: u8, pull_backoff: u8,
                       share: {res: string, amount: i64} | i64 | f64 | (absent for items),
                       colour/disperse: [6 x 0..2],
                       transit: [ {id: u32, item: ItemStack, path: [i64], progress: u8,
                                   path_type: u8, home: i64, home_side: u8, colour: u8} ] }
```

Written from `block_entity_tick`'s saved compound (`event.nbt`) when it changed, which is what makes it
survive a chunk save; there is no "before save" hook and none is needed (§4, gap 4). Attachments are an
alternative home with the same journal coverage and a cheaper scalar read (2.1); the saved compound is
preferred only because everything else of a tile lives there anyway.

The network's contents are the sum of its cells' shares. That has three consequences:

1. **Save** is per tile, so a chunk save can never lose contents, and no save-share distribution pass exists
   (Mekanism's `validateSaveShares` / `updateSaveShares`, `DynamicBufferedNetwork.java:156-172`,
   `DynamicBufferedResourceNetwork.java:198-213`, is not ported). There is also no per-tick chunk-dirty
   marking pass (`markDirty`, `:174-182`); the tile marks itself by changing its saved compound, which is
   what `BlockEntityTickReply::Changed` does (`crates/sunrise-mod-vocab/src/hooks/block_entity_tick.rs:19-23`).
2. **Split is exact**: each cell keeps its own share, so the two halves hold exactly what their cells held,
   with no dependence on the last save-share distribution. Because every cell's share is capped by its own
   tier capacity, no part can exceed its new capacity — `clampBuffer` (`DynamicBufferedResourceNetwork.java:122-124`)
   is only needed for the merge case.
3. **Merge** must move one side's contents into the other tiles, since two networks become one view:
   pour the smaller network's shares into the larger's cells in cell order, each capped by its tier capacity,
   and if anything does not fit, disperse it: chemicals leak radiation
   (`ChemicalNetwork.disperse`, `:32-38`) and fluid/energy are voided, matching
   `updateSaveShares`'s overflow path (`DynamicBufferedResourceNetwork.java:209-211`).

The divergence worth stating in the PR: Mekanism's network is the buffer and tiles hold an approximation;
here tiles hold the truth and the network sums them. The player-visible numbers (total stored, capacity,
rate) are identical, and the port is strictly safer across unloads.

## 2.7 The tick pipeline

Driven from `level_tick_post` (`hooks/level_tick_post.rs:8-9`), per level, rather than from `server_tick`:

- `level_tick_post` runs after the level's whole tick pass, which is Mekanism's `ServerTickEvent.Post`
  ordering relative to that level's machines, and its host is a level host, so
  `host.block_entity_sync(pos)` (`host/block_entities.rs:17-35`) and `level.block_entity(pos)` cannot pick
  the wrong dimension (the `server_tick` host's level is explicitly undefined,
  `hooks/server_tick.rs:8-9`). Networks never span dimensions, so nothing is lost.
- Guard on the host side: the hook fires on both sides (`hooks/level_tick_post.rs:8`), so skip unless
  `HostSide::Server`.
- Then, in Mekanism's order:

```
1. drain invalid  (cells whose block entity is gone)        the transmitter removals
2. assign_orphans                                          TransmitterNetworkRegistry.java:195-197
3. commit_changed  (rebuild acceptors, capacity, shares)    :199-207 + DynamicNetwork.commit :50-79
4. for each live net:  net_tick(host, level, net)
5. for each cell ticked this tick that has a PULL side: pull(host, cell)
```

Step 5 is the `TileEntityResourceTransmitter.onUpdateServer` pull (`:73-76`), moved from the block entity
tick into the level pass so that a network's pull order does not depend on vanilla's block entity tick order.
Keep it in the block entity tick instead if exact per-tile tick order matters for a parity harness; the cost
is identical.

`net_tick`:

- energy/fluid/chemical: `amount = sum(cells)` (one add per cell, 3.2), advance `scale` toward
  `amount / capacity` by at most 0.02 in the transfer's direction (`DynamicBufferedResourceNetwork.computeContentScale`,
  `:162-171`), then `emit(net)`; queue the network payload if `scale` or `last_type` changed.
- heat: the two passes of `HeatNetwork.onUpdate` (`:48-70`), one transaction, `mean = sum / n`.
- items: nothing at network level; transporters tick themselves (2.11).

A network whose level is not in place is skipped entirely (`LevelRef::in_place`).

## 2.8 Acceptor lookup and caching

Per cell, six `BlockCapabilityCache`s created lazily on first use for the key of that family
(`BlockCapabilityCache::new`, `crates/sunrise-mod-vocab/src/item/capability_cache.rs:39-51`):

```rust
let mut cache = BlockCapabilityCache::new(&ITEMS, level, n, Some(opposite));
// per tick, only for a side whose mode is PULL, and only while the buffer has room:
if let Some(handler) = cache.get(host) { … }     // item/capability_cache.rs:52-79
```

What that costs and what it saves: a hit is five equality checks — level in place, block entity generation,
block state, the position's capability generation, the mods-switched counter — and no provider call, no
allocation (`concepts/capabilities/keeping-a-block-capability.md:27-47`). The generation is moved by
`level.invalidate_capabilities(host, pos)` (`host/level_block_updates.rs:29-35`,
`keeping-a-block-capability.md:49-71`), which is NeoForge's `invalidateCapabilities`: a machine that changes
what it exposes calls it; every cache there re-looks-up at its next `get`. This *replaces* Mekanism's
push-based `RefreshListener` (`AcceptorCache.java:100-144`) — the engine polls, we do not get told
(`keeping-a-block-capability.md:3-6`: "the cache is polled, never told").

Rules that keep it cheap and correct:

- A cache is only created for a side that is `Pull` or is currently an acceptor with a link.
- A side whose neighbour has no block entity cannot have an acceptor: skip the cache.
- A tile that also owns a capability and whose answer changes (a diversion transporter withdrawing its
  insert face, `DiversionTransporter.java:63-76`) must call `level.invalidate_capabilities(host, pos)` in
  the same call, or neighbours keep a stale handler.
- The network's acceptor index (`Net::acceptors`) is filled at commit from the per-cell acceptor sets, and
  each entry holds the `Capability` **cloned out of the cell's cache at commit time** — Mekanism stores the
  handler too (`NetworkAcceptorCache.java:24`). A handler that went stale is caught at use: the emit checks
  `capability.owner()`/`insert` returning 0 for a removed block entity, and the next commit rebuilds the
  index. Rebuild-on-change, not lookup-per-tick, is what keeps emit at O(A) without A capability lookups.

## 2.9 Transfers inside transactions

One root transaction per network per tick, one nested transaction per acceptor:

```rust
host.transaction(|host, tx| -> Result<(), Infallible> {
    for a in &net.acceptors {
        let share = remaining / left;                 // SplitInfo(amount, handlerCount)
        let moved = host.transaction(|host, tx| {
            let moved = a.handler.insert_any(host, tx, &res, share);
            if moved == 0 { Err(()) } else { Ok(moved) }
        }).unwrap_or(0);
        remaining -= u64::from(moved);
        left -= 1;
        if remaining == 0 { break }
    }
    Ok(())
})?;
```

- `insert_any` walks the acceptor's indices (`crates/sunrise-mod-vocab/src/content/resource.rs:537-560`),
  so a chest accepts as a hopper's push would.
- The nested transaction is what makes a refusal free: an acceptor that takes nothing rolls back, and the
  outer commit sees only real moves (`docs/modding/src/concepts/transactions.md:18-32`).
- For energy: `handler.insert(host, tx, amount)` (`EnergyHandler`, `item/energy_capability.rs:12-22`).
- `move_resources` / `move_energy` (`content/resource.rs:590-620`, `item/energy_capability.rs:72-104`) are
  *not* usable with the network as an end, because a mod cannot build a `Capability` for its own handler
  (`Capability`'s fields are private, `item/capability.rs:42-54`, and there is no constructor; gap 1). The
  network does its own extract/insert pair, which is what those helpers do internally anyway.
- Pull (`PULL` side): extract from the neighbour then insert into the cell's own share, in one nested
  transaction, insert-first simulation as `UniversalCable.pullFromAcceptors` does (`:66-86`) so a neighbour
  that over-reports cannot dupe; on refusal the transaction aborts and nothing moved.
- The network's cached `amount` is exact at the start of each network tick; during a transaction it is
  updated incrementally. If a transaction aborts after our handler wrote, the tiles are restored but the
  cache is not, so `amount()` recomputes from the cells whenever it is read while
  `host.transaction_current().is_some()` (one cheap check, `item/transaction.rs:107-123`). This is the only
  place where the registry is not the truth, and it is bounded to one tick.

Energy, fluid and chemical handlers we expose on a transmitter therefore follow Mekanism's shape: insert
into the network (bounded by free capacity, and by the side's mode via the provider's `side` argument,
`Transmitter.canInsert/canExtract`, `TileEntityTransmitter.java:421-440`), extract only where the mode
allows (`canSendTo`).

## 2.10 Per-kind notes

- Cables, pipes, tubes are one code path with a `Kind` parameter; the differences are the per-tick limit
  (pipes: `min(tier rate, free)` on pull, `PipeTier.java:74-76`), the "one resource at a time" rule for
  fluid/chemical (`isCompatibleWith`), and the chemical leak on last removal.
- `last_type` semantics: keep the kind even when empty for one tick after a transfer
  (`DynamicBufferedResourceNetwork.onContentsChanged`, `:134-144`, and `getBufferOrFallback`, `:172-181`)
  because the client's fill animation and the tooltip read it.
- Conductors: the cell's `share` is a `f64` heat, `countsAsAdjacent` (`ThermodynamicConductor.java:162-166`)
  decides whether a neighbour counts as an adjacent transfer, and the client is only resynced when the
  temperature moves by more than 5 % (`:132-144`).

## 2.11 Items: pathfinding, transit, colour, diversion

Server side, per transporter cell:

- `block_entity_tick`: if `pull_delay > 0` decrement, else attempt a pull from each `Pull` side (item
  request of up to the tier's pull amount), then advance every transit stack by the tier speed and resolve
  crossings (Mekanism's `tickTransit`, `:226-335`, ported line for line: move to the next transporter, or
  insert into the destination, or hand back to `recalculate`).
- The `ITEMS` capability provider on a transporter exposes one phantom index whose `capacity` is the tier's
  pull amount and whose `insert` (`TransporterItemHandler.insert`, `capabilities/item/TransporterItemHandler.java:55-72`)
  runs the pathfinder **inside the caller's transaction** and, if a path exists, records the stack in the
  cell's transit list. It returns the routable amount, so a machine pushing into a pipe keeps what cannot be
  routed — the same response Mekanism computes.
  Deferral: Mekanism emits the stack at the caller's root commit (`RootCommitJournal`,
  `LogisticalTransporterBase.java:529-531`). There is no root-commit callback in the API (gap 2), so the
  stack is written into the tile's *journaled* transit state instead: an aborted transaction takes it back
  with the extraction, a committed one leaves it for the next tick's advance. Effects differ only in the
  first client frame (one tick later).
- Dropping: `host.level_spawn_item` inside the transaction
  (`crates/sunrise-mod-vocab/src/host/level_entities.rs:121-131`: "Inside a transaction its join waits for
  the root commit"), which reproduces `DroppedItems.onRootCommit` (`LogisticalTransporterBase.java:594-606`)
  without a callback.
- Pathfinding: an A\* over cells with the same cost and bound as `TransporterPathfinder.Pathfinder`
  (`:365-547`), on a reused `Scratch` (open set as a binary heap over `(f32, CellId)`, `gScore`/`navMap`
  as dense `Vec`s indexed by `CellId` and reset by a generation stamp, no `HashMap` per search). The path
  cache is keyed by `(NetId, from, to, side)` and cleared on any network commit or deregistration
  (`PathfinderCache.onChanged`, `PathfinderCache.java:23-27`; `InventoryNetwork.commit`, `:117-122`).
- Colour: a blockstate property, checked at link time and at stack entry (2.2).
- Diversion: per-side mode, gating `canConnect` and the tile's insert face; redstone read through the level
  host; the insert capability's withdrawal is published with `level.invalidate_capabilities(host, pos)`
  (`DiversionTransporter.java:133-147`).
- Restrictive: `get_cost() = 1000` (`RestrictiveTransporter.java:12-14`).

## 2.12 Client synchronisation

1. **Per transmitter, on change** — `block_entity_update_tag` (`hooks/block_entity_update_tag.rs:13-21`)
   writes the six modes, the two acceptor bitsets and the `NetId` (two var-longs), and, on the *initial*
   tag, `last_type` and `scale` (Mekanism's split between the reduced and initial tags,
   `Transmitter.java:426-434`, `TileEntityResourceTransmitter.java:107-117`). `host.block_entity_sync(pos)`
   (`host/block_entities.rs:17-35`) is `sendUpdatePacket()`: call it when a connection, a colour or a mode
   changed, and once per adopted transmitter after a merge.
2. **Per network, at most once per tick** — one typed payload `NetworkContents { net: u64, kind: u8,
   res: Option<Res>, scale: f32, amount: u64 }` registered with `play_to_client_typed`
   (`docs/modding/src/how-to/client/networking.md:52-136`) and sent only when `scale` moved past the
   epsilon or `last_type` changed. Recipients are the union of the network's chunks' watchers:
   `level.chunk_ref(host, [cx, cz])` (`host/level_chunks.rs:9-16`) then `chunk.watchers(host)`
   (`:31-38`), deduplicated, then `ToClient::send` per player (`payload/typed.rs:191-200`). The engine's
   `send_tracking_chunk` (`payload/typed.rs:265-283`) is the one-chunk version and duplicates a player who
   watches two of the network's chunks; either is acceptable because the payload is idempotent, but the
   deduplicated union is cheaper for a long network and avoids re-encoding per chunk.
3. **Per transporter, per tick, only when something moved** — the transit batch, as a payload carrying
   `(pos, deletes, stacks)` (Mekanism's `PacketTransporterBatch`), sent to that chunk's watchers. The client
   keeps a client-side map `(level, pos) -> [ClientStack]`, filled from `block_entity_data_received`
   (`hooks/block_entity_data_received.rs:13-20`) or from the batch, and advanced by the tier speed in
   `block_entity_client_tick` (`:33-40`) — because the client's copy of the block entity is read only
   ("`entity` its data, read only", `:8-11`), unlike Mekanism's client-side BE
   (`LogisticalTransporterBase.onUpdateClient`, `:148-152`). The renderer then reads that map. This is gap 5.

`currentScale`, `prev_transfer` and `mean` temperature are never saved: they are display state, as in
Mekanism.

## 2.13 Rendering

- Shape: baked models keyed on the six blockstate shape properties — nothing per frame.
- Contents: `block_entity_submit` (`hooks/block_entity_submit.rs:18-25`) draws, for a pipe/tube,
  `native_draw_cube` with each face a `CubeFace::new("<sprite>")` for the fluid/chemical still texture,
  tinted by the fluid colour, sized by `stage = round(scale * HEIGHT)` as `RenderMechanicalPipe` does
  (`:32-34`, `:51-58`, `:104-182`); for a cable, an overlay from `scale`; for a transporter, `native_draw_item`
  per client stack at `side.step() * (progress/100 - 0.5) + (0.5, 0.25, 0.5)`
  (`TransporterUtils.java:70-75`) with the partial tick. Keep it cheap: `block_entity_render_bounding_box`
  (`hooks/block_entity_render_bounding_box.rs`) defaults to the block plus margin, which is right.
- Missing piece: mapping a fluid or chemical id to its still sprite, tint and light level. The mod owns its
  chemicals and can ship the map; for *vanilla and other mods'* fluids in a pipe there is no API (gap 3), so
  the port's first cut renders vanilla water/lava from a built-in table and other fluids as untinted.

---

# 3. Tick cost

## 3.1 The work per tick

Let, for one level: N transmitters, C cells per network (Σ C = N), A acceptors of a network, P sides in
`Pull` mode with a non-full buffer, D distinct block entities that actually transfer this tick, T item
stacks in flight.

| Work | Cost | When |
|---|---|---|
| tick driver | 1 hook call per level, O(1) when `changed`, `orphans` and `invalid` are empty | every tick |
| orphan BFS | O(N) worst case | only on placements/removals |
| commit | O(cells of the committed network) + O(its acceptors) | only when changed |
| total recompute | C adds, plus one `Vec` walk | every network every tick |
| emit | A × (`insert_any` + one nested transaction); each acceptor's first write journals that block entity (one `Kept::capture`: item slots + saved compound + attachment map, `crates/sunrise-client/src/game/runtime/transactions.rs:205-235`) | every network every tick while it holds anything |
| pull | P × (`BlockCapabilityCache::get` = 5 equality checks, no alloc) + on hit 2 handler calls + 1 journal snapshot of the pulling tile | every tick |
| item transit | T × O(1) plus a pathfind per recalculated stack, bounded by `max(2·d, 4)` cells | while items are in flight |
| client sync | 1 payload per network per tick while its picture changes, + 1 per transporter with movement | as needed |

Concretely for a mid-game layout — N = 400 (one 200-pipe fluid line, 100 cables, 40 tubes, 60 transporters),
A = 60, P = 200, T = 8 — the steady state is:

- 400 adds (recompute), ~60 nested transactions, ~60 journal snapshots of acceptors (~20 KB of allocation),
  200 cache polls, ~200 journal snapshots of pulling tiles (~60 KB), 8 short A\* runs.
- Nothing per network is allocated: the acceptor list, the target list and the A\* buffers are network-owned
  `Vec`s reused across ticks (contrast Mekanism, which builds an `ArrayList` of targets per network per tick,
  `DynamicBufferedResourceNetwork.java:232-244`, and 5 fastutil maps per A\* search,
  `TransporterPathfinder.java:367-371`).

The dominant cost is the journal snapshots, and it is the *same* cost a hopper pays for the same move
(`concepts/capabilities.md:123-149`), so a pipe network costs about what the equivalent hopper chain costs.

## 3.2 Keeping it off hot paths

The Sunrise rule — no allocation, no string building, no scan over every mod, on a tick path
(`AGENTS.md`, "Fast", and the mod API's own budget notes) — is met like this:

- **No mod scan.** Every capability lookup goes through `level.capability`, which asks registered providers
  only for that one key: "a lookup with none registered costs one table check"
  (`concepts/capabilities/own-capability.md:16-19`). Nothing iterates mods per tick.
- **No string building.** `NetId` is a `u64`; resource identity is a small `Copy` enum/index, not the
  registry id string, which is only materialised when a payload or a tooltip needs it. Path cache keys are
  integers.
- **No allocation.** Orphan BFS, split BFS and A\* use `Scratch` (three `Vec` + two dense arrays, reset by a
  generation stamp). The emit loop borrows `Net::acceptors`. Payloads are built only when the picture
  changes.
- **O(P), not O(6N).** A capability is polled only for a side in `Pull` mode and only while the buffer has
  room — Mekanism's own two guards (`BufferedResourceTransmitter.java:190-192`:
  `if (!hasPullSide || getAvailablePull() <= 0) return;`). With the common 1-in/1-out pipe, P ≈ N.
- **O(A), not O(A) lookups.** Emit uses the committed acceptor index; it does not re-ask the world.
- **Structural work only on structure.** A tick where nothing was placed, removed or reconnected does no BFS
  and no commit.
- **One commit per boundary.** Connection changes are published once per transmitter per tick, not once per
  side: `host.block_entity_sync` "once however often it is called before then"
  (`host/block_entities.rs:25-34`).

## 3.3 Budgets and the known costs

- Memory: a cell ~64 B, an acceptor ~32 B, a network ~128 B + 4 B/cell. 10 000 transmitters and 3 000
  acceptors ≈ 700 KB, plus six `BlockCapabilityCache`s (~72 B each) for the transmitters that have them.
- Worst case that must be bounded by design: a single network with thousands of cells and hundreds of
  acceptors emits to all of them every tick. Cap per-tick work the way the tiers already do (a pipe moves at
  most its rate, so `remaining` falls to zero and the loop can stop when `remaining == 0`; Mekanism's
  `SplitInfo` distributes the whole buffer, so the port keeps that and only the pull side is rate-limited).
- The one O(N) per network per tick is the total recompute. It is 1 add per cell and it is what makes the
  registry's numbers exact after an aborted transaction; if a profile ever shows it, replace it with a
  running total plus a dirty bit set on transaction depth (2.9).

---

# 4. Gaps

Rows are in `gaps.md` under `## networks`. Summary of what blocks the port and what merely hurts:

Blocking:

1. **No `Capability` for a mod's own handler.** `Capability`'s fields are private and there is no
   constructor (`item/capability.rs:42-54`), so `move_resources`/`move_energy`
   (`content/resource.rs:590`, `item/energy_capability.rs:72`) cannot take the network as an end. The
   network does its own extract/insert pairs instead (2.9), so this costs code, not behaviour.
2. **No root-commit callback.** Three Mekanism mechanisms need one: save shares
   (`UniversalCable.java:236-241`), transporter emission (`LogisticalTransporterBase.java:529-531`) and
   item drops (`:594-606`). The design replaces all three with journaled per-tile state plus
   `level_spawn_item`, at the cost of one tick of latency for the first client frame of a pushed stack.

Not blocking (checked and dismissed): 64-bit energy — the capability is `int` on both sides, see 1.9;
fluid and chemical amounts are `int` in NeoForge too and fit `u32` at the top tier (128 000 mB pipes,
1 024 000 mB tubes); chunk load/unload, ticket levels, neighbour changes, capability invalidation and
per-tick level passes all have direct Sunrise counterparts (2.3); a mod's own chemical and heat capabilities
are the documented own-capability case (`concepts/capabilities/own-capability.md:1-21`).

Painful, with a workaround in the design:

3. No fluid/chemical → still sprite, tint and light lookup for rendering contents in a pipe.
4. No block-entity "before save" hook; avoided by keeping shares per tile (2.6), but a port that wants a
   single network buffer has nowhere to write it at save time.
5. The client's block entity copy is read only, so an item in flight needs a client-side map instead of
   Mekanism's mutable client tile.
6. Block tint sources cannot read a block entity, so the transporter colour is a blockstate property.
7. `host.block_entity_sync(pos)` takes no level, so `server_tick` cannot use it safely; the design ticks
   networks from `level_tick_post` instead.
8. No public enumeration of block entities of a type in a level; the registry is fed by
   load/unload/removal hooks, and `host.query` on an attachment type is the only recovery path.
