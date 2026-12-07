# Porting ledger — `mekanism-transmitter-blocks` (package E6)

Ported from Mekanism 10.8.0 (`mekanism-src`, branch `26.3`, commit `ae01d09a`),
MIT, © 2017-2025 Aidan C. Brady. Upstream paths below are relative to
`mekanism-src/src/main/java/mekanism/common/`.

Package E6 of [mekanism-map.md](../mekanism-map.md) §4: `content/network/transmitter` (the
`Transmitter` classes), `tile/transmitter` (the tiles), `block/transmitter` (the blocks). 4,246 Java
lines in 24 files, of which three are `package-info.java`.

**Status.** Green: `cargo check`, `cargo test` and `cargo clippy --all-targets -- -D warnings` for
`-p mekanism-transmitter-blocks`, and the same for `-p mekanism-transporter` after the join
(`src/logistical.rs`, [the section below](#the-join-with-e7-logisticalrs)). Nothing outside the
crate is touched: the files are
`crates/mekanism-transmitter-blocks/{Cargo.toml,PORTING.md,src/*}`, `docs/gaps/port-e6.md` and
`docs/gaps/port-ae67.md`.

## Files

| Java | Lines | Rust | State |
|---|---:|---|---|
| `content/network/transmitter/Transmitter.java` | 710 | `src/cell.rs`, `src/connections.rs` | ported (connection rules, redstone, saved state, the click rules) |
| `content/network/transmitter/BufferedTransmitter.java` | 198 | `src/networks.rs` (the pull loop), `src/cell.rs` | ported; the merge path is E5's |
| `content/network/transmitter/BufferedResourceTransmitter.java` | 267 | `src/wire.rs` (`stored`), `src/networks.rs` (`pull`) | ported; the save-share journal is E5's cell share |
| `content/network/transmitter/UniversalCable.java` | 242 | `src/tier.rs`, `src/networks.rs` | ported |
| `content/network/transmitter/MechanicalPipe.java` | 73 | `src/connections.rs` (`buffer_compatible`), `src/tier.rs` | ported |
| `content/network/transmitter/PressurizedTube.java` | 83 | same as the pipe, plus `getRadiationScale` | ported except the radiation scale (B4's, needs the tank) |
| `content/network/transmitter/ThermodynamicConductor.java` | 166 | `src/tier.rs` (`ConductorStats`), `src/cell.rs` | ported (the heat step itself is B2's `TileHeatHandler`, driven by E5) |
| `content/network/transmitter/LogisticalTransporterBase.java` | 610 | `src/transporter.rs` (the shell), `src/logistical.rs` (the join) | ported: the pull with its backoff, the transit tick, the drop, the batch-packet seam and the client's copies |
| `content/network/transmitter/LogisticalTransporter.java` | 126 | `src/cell.rs` (colour), `src/tile.rs` (click) | ported |
| `content/network/transmitter/DiversionTransporter.java` | 223 | `src/connections.rs` (`DiversionControl`), `src/tile.rs` | ported |
| `content/network/transmitter/RestrictiveTransporter.java` | 15 | `src/transporter.rs` (`RESTRICTIVE_COST`) | ported |
| `content/network/transmitter/IUpgradeableTransmitter.java` | 22 | `src/tile.rs` (`can_upgrade`) | ported |
| `tile/transmitter/TileEntityTransmitter.java` | 440 | `src/tile.rs` (the Part), `src/networks.rs` (join/leave/tick) | ported except the configurator part ray trace (C26) |
| `tile/transmitter/TileEntityResourceTransmitter.java` | 140 | `src/networks.rs`, `src/tile.rs` | ported; the capability handler is the next piece |
| `tile/transmitter/TileEntityUniversalCable.java` | 153 | `src/networks.rs`, `src/tile.rs` | ported except the computer methods and the capability handler |
| `tile/transmitter/TileEntityMechanicalPipe.java` | 55 | `src/tile.rs` | ported |
| `tile/transmitter/TileEntityPressurizedTube.java` | 84 | `src/tile.rs` | ported except the radiation scale |
| `tile/transmitter/TileEntityThermodynamicConductor.java` | 86 | `src/tile.rs`, `src/networks.rs` | ported |
| `tile/transmitter/TileEntityLogisticalTransporterBase.java` | 76 | `src/logistical.rs`, `src/tile.rs` | ported: `onUpdateServer`, `preRemoveSideEffects` and `markForSave` gated on what the tick wrote |
| `tile/transmitter/TileEntityLogisticalTransporter.java` | 51 | `src/tile.rs` | ported |
| `tile/transmitter/TileEntityDiversionTransporter.java` | 68 | `src/tile.rs` | ported except the computer methods |
| `tile/transmitter/TileEntityRestrictiveTransporter.java` | 29 | `src/tile.rs` | ported |
| `tile/transmitter/LogisticalTransporterBlockTintSource.java` | 31 | `src/transporter.rs` (`tint`) | ported as a function; the tint-source registration is E10's |
| `block/transmitter/BlockTransmitter.java` | 181 | `src/block.rs`, `src/shape.rs` | ported (declaration, the shape cache, the click guard) |
| `block/transmitter/BlockSmallTransmitter.java` | 54 | `src/shape.rs` (`SMALL_*`) | ported, exact boxes |
| `block/transmitter/BlockLargeTransmitter.java` | 54 | `src/shape.rs` (`LARGE_*`) | ported, exact boxes |

## The shape cache

`BlockTransmitter.getRealShape` packs the six connection types into a short and keeps one
`VoxelShape` per key. `crate::shape` does the same with the same packing (`size << 12 | Σ type << 2·side`)
and one `OnceLock<Box<[[f64; 6]]>>` per key — 8,192 slots of eight bytes, so only the keys a world
actually shows pay for a shape. `shape_for` is a slot load and a slice afterwards: no allocation and
no rebuild per query. The stub tables are Mekanism's own `box(...)` values, rotated once per
(size, type, direction) and reused; `Down` is the source list unrotated, as vanilla's identity
rotation leaves it.

## Departures from Java

1. **The tile state lives in the level registry, not in the tile.** `TransmitterState` sits beside
   package E5's `LevelNetworks` and is saved through the Part's `block_entity_save_additional`.
   A tick therefore reads no NBT, and the two bitsets have exactly one owner (E5's cell).
2. **The registry is a thread-local.** E5's `LevelNetworks` keeps an acceptor index of capability
   handlers, which are not `Send`, so no `Mutex` can hold it. The server thread owns the level, so
   the registry lives there (`docs/gaps/port-e6.md` records what would replace this).
3. **The networks tick from a tile tick.** `level_tick_post` gets no `ServerHost`; it stamps the
   level's counter and the first transmitter tile tick of that level runs `LevelNetworks::tick`, so
   the networks tick once per level per tick, after that tile's own pull.
4. **A fluid's name is kept, not looked up.** `FluidKey::id` needs a `Host`, and a save hook has a
   `&dyn LevelHost`; `TransmitterState::resource_name` records the id when a host is at hand (load,
   pull) and the save writes it. A chemical names itself from its resource.
5. **`onRightClick` vs `onSneakRightClick` is decided by the held item.** The mod API does not say
   whether the player is sneaking; the configurator takes the sneak path, an empty hand the plain
   one. `crate::tile::click` keeps Mekanism's state machine, so a caller with the real answer can
   pass it.
6. **The per-part shape under a configurator is the whole shape.** C26 / sunrise#7570 covers the
   held-item shape; the port identifies the clicked part from the hit point instead
   (`crate::connections::part_at`), which is what the sneak-click needs.

## The join with E7 (`src/logistical.rs`)

`LogisticalTransporterBase` is one class in Java; here its second half is package E7
(`crates/mekanism-transporter`) and this module joins the two. It implements E7's four traits over
this crate's types:

| E7's trait | Here |
|---|---|
| `view::Transporter` | `impl Transporter for Tile` (its `state`'s colour and modes, its position, `transporter::cost_of`) |
| `view::TransporterNetwork` | `NetView`: `transmitter(pos)` over the level's cells gated by the network's `NetId`, `visit_acceptors` over the net's cells and their acceptor bitsets, `acceptor(pos, side)` over the network's index |
| `view::DestChecker` | `Destinations` = `can_insert_into_handler` (the two tile-shaped branches Java adds have no tile to ask yet) |
| `transit::TransitSink` | `Sink`: `enter` pushes into the next tile's `Transit`, `drop_stack` queues a `Dropped`, `sync` queues the batch packet, `ejector` is none |

Everything Java holds in statics or in the transmitter's fields is one `Transporters` per level in a
thread-local beside the tile registry: the `TransporterPathfinder` (path cache, in-flight ledger, the
A\*'s reused maps), the two acceptor caches, the per-tile `Transit` lists with their `needsSync` and
`deletes`, the dropped-item queue and the client's copies.

The tile drives it from `LevelNets::tick_tile`, after the transmitter's own pull, exactly as
`TileEntityLogisticalTransporterBase.onUpdateServer` runs `super` then the transporter; the bool it
answers is `markForSave`'s condition, and the Part marks the chunk unsaved
(`BlockEntityRef::set_changed`) when it is true.

### Departures, each with its reason

1. **The pull probes the source instead of building a `TransitRequest` over it.** Java's
   `TransitRequest.anyItem(inventory, …)` keeps the handler and extracts from it at commit; the port's
   `ItemHandler` needs an owned `Arc` of the handler, while a block capability is lent as a
   package-owned box (`docs/gaps/port-ae67.md`, first row). `pull_from` probes the loaned handler in
   an aborted transaction, routes one item at a time in Java's slot order, and takes out exactly what
   the response sends — all inside the pull's transaction.
2. **The acceptor walk is in cell-adoption order, not fastutil's long-hash order.** Both orders only
   decide which of several *equally* cheap, equally long destinations comes first (`get_paths` sorts
   by score then length, stably), as E7's own transit-list departure does.
3. **The in-flight ledger is not released when a tile is removed.** `TransporterManager::remove`
   wants a host and the teardown point has none; `forget_tile` drops the stacks, the caches and the
   network's paths, and the ledger's reservations go with the level's reset
   (`docs/gaps/port-ae67.md`, second row).
4. **A blocked host can be given its own acceptor lookups.** `AcceptorHandlers` is the trait the two
   caches live behind; `set_handlers` installs a harness's map, for a host whose capability cache
   cannot be built (Sunrise's `FakeHost`, #7746 / #7764).
5. **The client's copies are a seam, not a packet.** `client_enter`/`client_delete`/`advance_client`/
   `client_stacks` are what package C5's `TransporterStackWire` batch packet and package E10's
   renderer call; the packet itself is not this crate's.

## Two real bugs the tests caught

- The id parser returned from the whole function on the first kind that did not match
  (`path.strip_suffix(..)?` inside a `for` loop), so only `universal_cable` ever parsed. Now it
  continues, and every kind/tier round-trips.
- A transmitter of another family was counted as an acceptor without asking the capability
  (`isValidAcceptor` polls the cache). `TransmitterNeighbour::accepts` now carries that poll, filled
  in `LevelNets::neighbour`.

## For E10 (models and rendering)

- **Shape**: `crate::shape::shape_for(size, &types)` gives the boxes to publish; the six types come
  from `ConnectionRules::visible_types(links, acceptors)` (a side shows `NONE` when nothing connects,
  `NORMAL` when it reaches another transmitter, else its own mode). `center(size)` is the core.
  `Size{Small,Large}::center_size()` is 6 and 8 pixels.
- **Colour**: a logistical transporter's colour is `TransmitterState.colour`; `transporter::tint`
  packs it (`0xFFFFFFFF` when uncoloured) — that is `LogisticalTransporterBlockTintSource`.
- **Conductor tint**: `FamilyStats::conductor.color` is `ConductorTier.getBaseColor()`.
- **Diversion faces**: `DiversionControl` per side on the state.
- **Heat**: a conductor's temperature is the cell's heat step (B2's capacitor), and the network's
  payload carries the fill scale (`TransmitterSave::scale`).
- **Pipe contents**: the network's held resource and fill are `Net::last_type`/`Net::scale`; naming
  the resource needs the tile's `resource_name` (see departure 4).
- **Not in this crate**: the block-entity renderer, the part models and the item models.

## What the tests cover

The unit tests, all against Mekanism's own numbers: the tier tables (capacities 8 000/128 000/1 024 000/
8 192 000, rates 250/1 000/8 000/32 000 and 750/2 000/64 000/256 000, speeds 5/10/20/50, conductor
constants), the shape boxes and their rotation, the packed key, the connection rules (redstone,
colour, buffer compatibility, diversion gates, mode→bit derivation), the click state machine
(mode cycle, colour cycle, redstone toggle, diversion), the save keys and their defaults, the
registry's join/leave/save and the level tick counter, the network and overlay text keys, and the
transporter cost and tint.

Three tests run the join end to end on a fake level's real item capabilities (`src/logistical/tests.rs`),
with Mekanism's own constants as the expected values — an ultimate transporter's 64-item pull and
50-progress-a-tick travel:

- a stack pulled from a chest arrives at the destination chest, and the source is empty the moment
  the pull commits;
- a red transmitter refuses an uncoloured stack (an uncoloured one links to it, as
  `isValidTransmitterBasic` allows, so the refusal is the stack colour's), and the same line carries a
  red stack once the puller is recoloured — after the refused pull's backoff, `(int) Math.exp(1) = 2`
  ticks, then the pull and three blocks of travel;
- a stack whose destination fills up before it lands is rejected whole, finds no other destination,
  and is carried home by the idle search's `Path.HOME` and taken back in through the fallback
  capability (a PULL side is not an acceptor, so the network's index has no handler there).
