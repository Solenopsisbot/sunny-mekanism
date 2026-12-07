# Porting ledger: package E18 — teleporters and the quantum entangloporter

Upstream: `mekanism-src/src/main/java/mekanism/common/` —
`content/teleporter`, `content/entangloporter`, `tile/TileEntityTeleporter.java`,
`tile/TileEntityQuantumEntangloporter.java` (Mekanism 10.8.0, branch `26.3`, commit `ae01d09a`).
MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts with Mekanism's notice.

Package E18 of [../../docs/mekanism-map.md](../../docs/mekanism-map.md) §4. Java: 6 files
(4 plus two `package-info`), 1,610 lines that count. Rust: `crates/mekanism-teleport`, the modules
below, and the tests beside them.

Method for the counts:

```sh
cd mekanism-src/src/main/java/mekanism/common
find content/teleporter content/entangloporter -name '*.java' | xargs wc -l
wc -l tile/TileEntityTeleporter.java tile/TileEntityQuantumEntangloporter.java
cd crates/mekanism-teleport && find src -name '*.rs' | xargs wc -l
```

## 1. Where the port went

| Mekanism | Lines | Port | Note |
|---|---:|---|---|
| `content/teleporter/TeleporterFrequency.java` | 133 | `teleporter::frequency::TeleporterFrequency` | The `Frequency` half is B3's; this type adds the active coordinate set and the colour, and keeps Java's `getClosestCoords` exactly (§3). |
| `tile/TileEntityTeleporter.java` | 823 | `teleporter::tile` (frame, bounds, target, yaw, cost, status, cache), `teleporter::travel` (the tick, `canTeleport`, `teleport`), `teleporter::registry` (where a loaded teleporter's state is) | The machine base (`TileEntityMekanism`, energy container, energy slot, chunk loader, menu sync, computer methods) is C3/C4/B1's and the part's; the exchange is `TeleporterPort` (position, frame block, energy buffer, costs) + `TeleporterState`. |
| `content/entangloporter/InventoryFrequency.java` | 309 | `entangloporter::frequency::InventoryFrequency`, `entangloporter::eject`, `entangloporter::save` | The shared containers (`Buffers`) and the once-per-tick push; the three resources are saved through `Frequency::encode(host)` (P20). |
| `tile/TileEntityQuantumEntangloporter.java` | 339 | `entangloporter::node::Node`, `entangloporter::access::Face`, `crates/mekanism/src/entangloporter.rs` (P20) | One block's selection, security, side config (C4's `TileComponentConfig`) and item ejector (C4's); the side capabilities bound to the block's resident and frequency; the two losses and the heat exchange run in the core Part's tick. |
| `content/{teleporter,entangloporter}/package-info.java` (2) | 6 | dropped | `@NullMarked`. |
| `tile/TileEntityTeleporter.java` (§ `PacketPortableTeleporterTeleport`) | — | `teleporter::portable` | The item's trip (W27): `held_teleporter` is Java's item gate, `destination` the frequency lookup, `teleport` the whole handler. It pays from the stack's `ITEM_ENERGY` instead of a block's buffer and reuses `travel`'s move, sound and portal burst. |
| — | — | `mekanism_tile::component::frequency::ManagerBinding<F>` (re-exported by `binding`) | C4's `FrequencyBinding` over `FrequencyManager`, for `TeleporterFrequency` and `InventoryFrequency`; `register_frequencies` registers both types. W59 moved the value next to the trait it implements, because E16's QIO network is its second user, and gave it a deferred place (`new(owner)` then `set_place(level, tile)`); this module re-exports it, so the part names it as before. |

## 2. What the part supplies

The crate is logic: the part (E17's teleporter block/block entity, and whatever owns the
entangloporter) supplies everything the game hands a tile in Java.

- **Teleporter:** `TeleporterPort { level, pos, frame_block, energy, costs }` where `frame_block`
  is `host.block_key("mekanism:teleporter_frame")` resolved once and `costs` is
  `MekanismConfig::usage().teleporter_*`; `TeleporterState` in the block entity's own data,
  registered in `teleporter::registry` under its `GlobalPos`; `TileComponentFrequency` tracking
  `FrequencyType::Teleporter` with `Track::new(true, true, true)` and `TileComponentSecurity` beside
  it, as C4's PORTING.md §C4.6 asks; `ManagerBinding::<TeleporterFrequency>::new(owner)` then `set_place(level, tile)` at the
  first tick as the binding (W59: the load hook has neither a level nor a block entity handle). The energy slot's fill is the part's (`EnergyInventorySlot`).
- **Entangloporter:** `Node::new` builds C4's `TileComponentConfig` carrying ITEM, FLUID,
  CHEMICAL, ENERGY and HEAT, C4's item ejector, the placed security component and the frequency
  component tracking `FrequencyType::Inventory` with `Track::new(true, true, true)`. The core
  Part (`mekanism::entangloporter`) keeps one `Node` per loaded block, offers each side's
  `Face` as the block's capability, and ticks the node (facing and redstone power from the block
  each tick, then `eject::begin`, `eject::push` and the heat exchange).

## 3. Shape decisions

- **The tick is a function over a state value.** `teleporter::travel::tick` runs Java's
  `onUpdateServer` order (frame → destination → entities → cost → energy → teleport → cache →
  render flag → cooldown) and answers "send an update packet"; the exchange with the part is
  `TeleporterPort` and `&mut TeleporterState`. Nothing in `teleporter::tile` reads a world, so the
  frame shape, the opening, the yaw and the cost arithmetic are tested without one.
- **Travel is the game's own path.** A same-dimension move is `EntityRef::teleport_to`
  (`Entity.teleportTo`, and for a player the connection's teleport) and a cross-dimension one is
  `EntityRef::teleport_to_level` (`Entity.teleport` with a `TeleportTransition`), with the yaw
  `align_player_yaw` gives a player. Passengers come along because that call takes a vehicle's
  riders; the port does not re-create the transition.
- **`getClosestCoords` is kept verbatim, including its asymmetry.** Java's loop only replaces the
  current choice with another-dimension candidate when the *current* one is in another dimension
  and the candidate is in the caller's; so a network whose first-seen block is in the caller's
  dimension always answers that one, whatever the distances. The port's `Vec` keeps insertion
  order where Java's `ObjectOpenHashSet` iterates in hash order, so the answer is deterministic
  where Java's is not (the same set gives the same answer for a same-dimension first choice, and
  the difference only shows with two other-dimension candidates).
- **The destination's cooldown and "already teleported" set live in a registry.** Java writes
  `teleporter.teleDelay = 5` and `teleporter.didTeleport.add(uuid)` on the destination's tile
  object. A mod cannot reach another block entity's part state, so each teleporter registers its
  state (`Arc<Mutex<TeleporterState>>`) in `teleporter::registry` and the tick upgrades the
  destination's entry — the one place one teleporter writes another's state.
- **The entangloporter's push is once per game tick for the whole network.** `lastEject` is on
  the frequency, so every entangloporter's tick calls `eject::begin` and the first one in a game
  tick does the work: one accept-and-split target per type over *every* entangloporter's output
  faces, sent with E5's `send_to_acceptors`, then the same amount extracted from the shared
  buffer in the same transaction. That is `handleEject`'s shape, not a per-tile push.
- **The network's blocks are the frequency manager's `activeQEs`.** `InventoryFrequency` records
  each block's `GlobalPos` when the block selects the frequency (`update`) and forgets it when
  the block unloads (`on_deactivate`). The tick drops the manager borrow before it contacts
  another block, because that block's capability may read a different network.
- **A side capability is bound to one resident and one frequency.** `access::Face` keeps the
  block entity, the selection and the shared `Buffers` it was offered for, and answers a transfer
  only while the block entity is still there, still selected on that frequency and that frequency
  still owns those buffers; the side's data type decides input and output.
- **Heat is the shared capacitor's, exchanged through the neighbour's heat capability.** The
  core Part's `HeatView` runs `TileHeatHandler::simulate` over the frequency's capacitor
  (`1.0` capacity, `1.0` inverse conduction, `1_000` inverse insulation): a side whose config
  inputs heat takes the neighbour's handler, except beside an entangloporter on the same
  frequency (`rejectIfSameFreq`).

## 4. Deviations from Java (each in `docs/gaps/port-e18.md`)

1. **(Retired by P20.)** The entangloporter's fluid, chemical and item buffers are saved:
   `Frequency::encode(&self, host)` writes them as `LargeResourceStack`s through the live host.
2. **No `Entity.canTeleport(from, to)` pre-check.** `canTeleportEntity` asks the dimension pair
   whether the entity may travel; the port's `entity_teleport_to_level` refuses on its own and
   answers false, so a passenger that cannot cross is left behind rather than skipped early. The
   dimension type's entity-teleport permission has no read in the API.
3. **Part entities are refused by type.** `entity instanceof PartEntity` has no read; the only
   parts vanilla has are the ender dragon's, which share its type, so `minecraft:ender_dragon` is
   refused instead.
4. **The heat capability is not read for the adjacent half.** `TileHeatHandler::adjacent_heat_handler`
   wants an owned `Box<dyn HeatHandler>` and `Capability<dyn HeatHandler>` does not implement
   `HeatHandler`, so the entangloporter's adjacency is 0 (see E5's note on the same trait).
5. **`shouldTickBlocksAt` is not asked.** Java skips an entangloporter whose chunk should not tick;
   the port has no such read, and a tile only ticks when its chunk does.
6. **`TileComponentFrequency`'s list cache and syncables are not ported** (C4's deviation 5); the
   port keeps the flags. `Track::new(true, true, notify)` is what the parts pass.
7. **The old frequency is deactivated by the binding, not the component.** C4's `select` takes no
   old identity, so `ManagerBinding` remembers the identity it last selected and releases it before
   selecting a new one (the value now lives in `mekanism-tile/src/component/frequency.rs`; see
   `binding.rs`).

## 5. How E17's teleporter shell connects

E17's branch (`crates/mekanism-standalone/src/teleporter.rs`, commit `bc4ee66`) landed a teleporter
shell before this package, and it duplicates the part of `TileEntityTeleporter` this crate owns:
`TeleporterStatus`, `find_frame`/`has_frame`, `teleport_bounds`, `target_pos`, `align_player_yaw`,
`DimensionScales`, `TeleportCosts`, `total_cost`, `clean_teleport_cache` and the update-tag pair.
Its own module docs say the travel and the frequency are `LATER(E18)`.

When the two branches meet, the shell keeps only what is a block entity: the part
(`BlockEntityPart`), the block and its state, the energy container and slot, the chunk loader, the
comparator and the menu sync. Everything else comes from here, and the shell's copies are deleted:

- `TeleporterState` (frame direction and rotation, bounds, cooldown, render flag, status, the
  `didTeleport` set) lives in the part's data and is registered with
  `teleporter::registry::register(TeleporterKey::new(dimension, pos), &state)` on load and
  `unregister` on removal — the travel tick writes the destination's cooldown and cache through
  the registry, which is the one thing Java does with the destination's tile object.
- Each tick the part builds
  `TeleporterPort { level, pos, frame_block, energy: energy_container, costs: TeleportCosts::from_config(false) }`
  and calls `teleporter::travel::tick(host, &port, &mut state, frequency)`; the answer is whether
  to send an update packet. `frequency` is
  `binding::ManagerBinding::<TeleporterFrequency>::current()` resolved through the manager, the
  same identity the `TileComponentFrequency` carries.
- `TileComponentFrequency` (C4) tracks `FrequencyType::Teleporter` with
  `Track::new(true, true, true)`, its binding is
  `ManagerBinding::<TeleporterFrequency>::new(owner)` with its place set at the first tick, `TileComponentSecurity` sits
  beside it, and the part calls `frequency.tick_server(host, game_time)` from
  `TileTick::tick_frequency`.
- The status → comparator rule is `TeleporterState::redstone_level` (15 while ready), the saved and
  reduced update tags are `teleporter::tile::{write_update_tag, read_update_tag,
  reduced_update_tag}`, and the teleport particles go out through C5's
  `mekanism_network::to_client::misc::portal_fx_channel()` to the chunks tracking each teleporter
  on the network — the travel tick already does that fan-out.

## 6. Tests

One test per behaviour, expected values from Java's code and `MekanismConfig`'s defaults:

- `tests/teleporter.rs`: the five statuses' names, ordinals and clamped ids; the frame's 4×3 ring
  in one direction and a broken ring; no frame → no bounds and the target above; the yaw table; the
  same-dimension cost (`3-4-0` → 110), the cross-dimension penalty and both coordinate-scale
  branches, the passenger multiplier and its saturation; the overflow check; the cooldown and the
  comparator; the cache; the bounds' re-measure; the update tag; and `getClosestCoords`' preference
  order, its same-dimension asymmetry, the nearest-inside-a-dimension rule and the self-skip.
- `tests/entangloporter.rs`: the three buffers' sizes (75,000 / 256,000 / 8,192,000) and the single
  item slot; the once-per-game-tick push guard and the active set; the side config's output faces
  on two facings and an absent transmission type; the environmental heat loss's arithmetic
  (`(400 − 300) / 11,001` per face, six faces) and the heat that left the capacitor; and the saved
  form (identity, energy, heat, capacity; no coordinates).
