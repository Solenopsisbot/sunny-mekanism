# PORTING.md — Mekanism → Sunrise

A per-package ledger. Each package owns its own section; commits name the package (`e7: …`).

## E7 — logistical transporters and recipe transfer (`crates/mekanism-transporter`)

Ported from `main/java/mekanism/common/content/transporter/` and
`main/java/mekanism/common/lib/recipetransfer/`, MIT, © 2017-2025 Aidan C. Brady.

### What is where

| Mekanism | Here |
|---|---|
| `TransporterStack` (data, geometry, wire, save) | `src/stack.rs` |
| `TransporterPathfinder` (destination search, A\*, idle path, round robin) | `src/pathfinder.rs` |
| `TransporterPathfinder.Pathfinder` (A\* worker) | `src/pathfinder.rs` (`Pathfinder`) |
| `PathfinderCache` | `src/cache.rs` |
| `TransporterManager` (in-flight forecast) | `src/manager.rs` |
| `LogisticalTransporterBase.onUpdateServer`/`tickTransit`/`recalculate`/`drop` | `src/transit.rs` (`Transit::update`) |
| `RecipePlacementHelper`, `RecipeIngredientResolver`, `PlaceMekanismRecipe` | `src/recipe_transfer.rs` |
| fastutil `LongOpenHashSet` iteration order | `src/fastutil.rs` |

The sorter filters (`SorterFilter`, `SorterItemStackFilter`, `SorterModIDFilter`,
`SorterTagFilter`) live in `content/transporter` but are package E21's
(`mekanism_content::filter::sorter`); they are reused, not ported again. The tile, the block and
`LogisticalTransporterBase` are package E6's; this crate is the logic they call through
`view::{Transporter, TransporterNetwork, DestChecker}` and `transit::TransitSink`.

### Deviations, each with its reason

1. **The transit list iterates in insertion order, not fastutil's int-hash order.**
   `LogisticalTransporterBase.transit` is an `Int2ObjectOpenHashMap`. The order only decides which
   of two stacks entering the same acceptor in the same tick is inserted first; both are already
   routed to that acceptor, and an acceptor that accepts only one of them would reject the other
   either way. The A\* open set, whose order *does* choose between equally cheap paths, is
   reproduced exactly (`src/fastutil.rs`).
2. **The in-flight ledger keeps a monotonic id per stack instead of the stack object's identity.**
   Java's `HashSet<TransporterStack>` uses object identity; a Rust value has none. The id is
   assigned when a stack is created, copied when the stack moves to the next transporter (Java
   passes the object), and fresh when a stack is read from disk or the wire. Without it, a partial
   delivery — which changes the amount and then recalculates the path — would leave the old ledger
   entry behind (`tickTransit`, `stack.setStack(rejected)` then `recalculate`).
3. **Acceptor responses are grouped by `(item, amount)` rather than by the response value.**
   Java's `HashMap<TransitResponse, AcceptorData>` compares the record's fields, one of which is
   `ItemData` — a handle with identity equality. Two responses of one request for one item always
   share that handle, so item and amount decide the same grouping.
4. **`RecipeIngredientResolver.solveFor` omits one inert loop.** The Java loop at
   `RecipeIngredientResolver.java:130-137` iterates `remainingIndices` and removes an index only
   when `!remainingIndices.contains(index)` — false for every element it just yielded — so it never
   removes anything and its only effect is the iteration itself. The port keeps the behaviour
   (`valid_for.len()` stays the static count) without the loop.
5. **The recipe-kind dispatch is not here.** `PlaceMekanismRecipe.placeRecipe`'s
   `switch (recipe)` needs vanilla's `RecipeBookMenu.PostPlaceAction`, `PlayerInventoryWrapper`
   and a run-time recipe-kind test, all of which belong to the menu packages B6/B9 (see
   `docs/gaps/port-e7.md`). `PlaceRecipe::place_recipe` is the part that does the work: it takes the
   ingredients and slots the caller resolved.
6. **`TransporterNetwork::visit_acceptors` is a callback, not a list.**
   `BlockCapabilityCache::get` lends from `&mut self`, so a network cannot hand out several
   handlers at once. The callback polls one cache at a time, and only the round's predicted insert
   survives (`docs/gaps/port-e7.md`, first row).
7. **The strict-input colour check is the network's, and is not answered yet.**
   `InventoryNetwork.calculateAcceptors` reads `ISideConfiguration.getEjector().getInputColor(..)`
   on the acceptor's block entity; the port's `visit_acceptors` receives the stack's `color` for that
   filter but no attachment lends a third party block's side configuration, so E6's walk ignores the
   argument (`docs/gaps/port-ae67.md`). The transmitter's *own* colour needs no filter here: package
   E6's link rule keeps two colours in separate networks.
8. **`DestChecker` replaces `TransporterUtils.canInsert`.** The tile-free half (a simulated insert
   into the neighbour's `ITEMS` capability) is `can_insert_into_handler`, and it is the whole answer
   for now: the branches Java adds first — a sorter's `canSendHome` and the acceptor's strict input
   colour — need tile parts the port does not have (`docs/gaps/port-ae67.md`).

### Tick cost

Per transporter per server tick (`Transit::update`): one pass over its stacks, no allocation in
steady state — the visit order is a `Vec<i32>` that is cleared and refilled (capacity kept), and a
stack that only advances its progress touches no map. A stack crossing to the next transporter is
moved, not cloned. Path searches run only when a stack needs a path and the cache misses; a search
reuses `SearchScratch` (two fastutil-ordered sets and three maps, cleared per search, capacity
kept), and the cached path makes the steady state a hash lookup. `TransporterManager` holds one
lock per operation and one cloned entry list per predicted insert — the ledger is per destination,
so a network with no stacks in flight never reaches it.

### The join: `crates/mekanism-transmitter-blocks/src/logistical.rs`

This crate holds the search and no tiles; the adapter that runs it lives in E6's crate (it owns the
tiles, the level registry and the capability caches), so the dependency runs E6 → E7 → E5 and never
back. `logistical.rs` implements this crate's four traits over E6's tile and network and keeps what
Java holds in statics and in the transmitter's fields:

| Java | The join |
|---|---|
| `Transmitter.getWorldPositionLong`, `getColor`, `getConnectionTypeRaw`, `getCost` | `view::Transporter` on E6's `Tile` |
| `InventoryNetwork.getTransmitter`/`getWorld`/`getUUID` | `view::TransporterNetwork::transmitter`/`level`/`id` (the cell's `NetId`) |
| `InventoryNetwork.calculateAcceptors`' walk | `visit_acceptors`, over the net's cells and each transmitter's own `AcceptorCache` |
| `NetworkAcceptorCache.getCachedAcceptor` | `acceptor(pos, side)` (the acceptor's own side, as Java's map key) |
| `TransporterUtils.canInsert` | `view::DestChecker` = `can_insert_into_handler` |
| `LogisticalTransporterBase.onUpdateServer`/`tryPull` | `logistical::server_tick`/`try_pull`, with `delay`/`delayCount` in E6's `TransmitterState` |
| `tickTransit` | `Transit::update(&mut UpdateCtx { .. })`, in one transaction |
| `preRemoveSideEffects`/`drop` | `Transit::drop_all` → the sink's `drop_stack`, flushed at the commit through `LevelRef::pop_resource` |
| `remove`/`onWorldSeparate` | `forget_tile` (the path cache and the transit list; see the ledger gap) |
| `onUpdateClient` | `Transit::advance_client` over the client's copies |
| `PathfinderCache`/`TransporterManager` | one `TransporterPathfinder` per level in `logistical::Transporters` |
| `needsSync`/`deletes`/`nextId` | `logistical::TileTransit`, read out by `take_sync` for the batch packet |
| `DroppedItems` | `logistical::Dropped`, flushed on commit |
| `getCapForSide`'s cache | the tile's own six-side cache (`LevelNets::with_item_cache`), not the network index |

`PathfinderCache.onChanged` is called from E6's connection pass: a transporter whose links or acceptor
bits changed drops its network's cached paths (`LevelNets::note_connections`), which is Java's
`acceptorChanged` → `commit` → `onChanged` one step earlier (a dropped path only costs a search).

Three things the port cannot mirror yet, each with a row in `docs/gaps/port-ae67.md`: the source of a
pull is probed through the borrowed capability handler instead of `TransitRequest::any_item` (which
needs an owned `Arc` of the handler to extract from), the sorter's `canSendHome`/strict input colour
have no tile part to ask, and the batch packet is E10/C5's while `take_sync` is the seam it reads.

### The fastutil order the search reproduces

`Pathfinder.find` picks the open node with the lowest `fScore` by walking the set and keeping the
first minimum, so ties between two equally cheap nodes are broken by fastutil's iteration order and
decide which of two equal-cost routes is taken. `src/fastutil.rs` reproduces `LongOpenHashSet`:

- a key's slot is `HashCommon.mix(key) & (n - 1)` with linear probing and backward-shift deletion;
- `0` is the null key, held outside the table, and iterated first;
- the table is `arraySize(expected, 0.75)` — `new LongOpenHashSet()` asks for 16 expected entries, so
  a fresh set has 32 slots — doubling when `size` reaches `ceil(n * 0.75)` and halving when a removal
  leaves it under a quarter full (never below the smallest size it has had);
- `iterator()` walks the slots from the last down to the first (`SetIterator`), which is what the
  selection loop sees.

`Destination` ordering then reproduces `compareTo`: lower score first, shorter path on a tie, and a
stable sort, so equal (score, length) destinations keep the acceptor order.

## F4 — Mekanism Additions (`crates/mekanism-additions`)

Ported from `additions/java/mekanism/additions/` (94 files, 5,058 lines), MIT, © 2017-2025 Aidan C. Brady.

### What is where

| Mekanism | Here |
|---|---|
| `block/plastic/*`, `registries/AdditionsBlocks` (the 15 families × 18 colours) | `src/plastic.rs` |
| `block/BlockGlowPanel`, `content/blocktype/BlockShapes`, `AdditionsBlockTypes.GLOW_PANEL` | `src/glow_panel.rs` |
| `block/BlockObsidianTNT`, `entity/EntityObsidianTNT`, its dispenser behaviour | `src/obsidian_tnt.rs` |
| `entity/EntityBalloon`, `item/ItemBalloon` (use, use-on, interact, dispenser) | `src/balloon.rs` |
| `item/ItemWalkieTalkie`, `voice/VoiceServerManager`'s channel routing | `src/walkie_talkie.rs` |
| `entity/baby/*` (7 types, their dimensions, nerfs and conversions) | `src/baby.rs` |
| `config/AdditionsConfig`, `config/AdditionsClientConfig`, `AdditionsConfigTranslations` | `src/config.rs` |
| `world/ScaledIntProvider`, the two baby-spawn modifiers' arithmetic | `src/spawning.rs` |
| `AdditionsTags` | `src/tags.rs` |
| `AdditionsLang` | `src/lang.rs` |
| registry ids (`AdditionsBlocks/Items/EntityTypes/Sounds/DataComponents/Advancements`) | `src/ids.rs` |
| `MekanismAdditions` (module wiring) | `src/lib.rs` (`AdditionsPackage::register`) |

### The shape of the port

Java's blocks are classes; here each family is a `PlasticBlockKind` and one `PlasticBlock` per colour, and
`plastic_declaration`/`glow_panel_declaration`/`obsidian_tnt_declaration` write the block declaration a content
file mirrors (hardness and resistance, the colour's map colour, light, friction, occlusion, mob spawn rule, the
`facing`/`waterlogged`/`fluid_logged_extension` properties, shapes and per-state light). Two block moments are
code: `plastic::road_step` (`BlockPlasticRoad.stepOn`) and `GlowPanelPart` (`canSurvive` plus the placement face).

Balloons and obsidian TNT are **general entities** (`Registrar::declare_general_entity`, `Misc` category, as
`EntityBalloon`/`EntityObsidianTNT` are `MobCategory.MISC`), each keeping its fields in a saved attachment
(`BalloonState`, `ObsidianTntState`) and running its class's tick in an `EntityPart`. The baby mobs cannot be
declared at all yet (living mobs are Sunrise #5450, `docs/gaps/port-e19.md`), so their data and every decision
live in `baby`/`spawning` and the declaration site is marked `LATER(#5450)`.

### Deviations, each with its reason

1. **The balloon's pop dust and obsidian TNT's blast and lava particle are not sent.** `Level.explode`,
   `LevelRef::send_particles` and `level_event` are reachable only from a `LevelWriteHost`, the host a block
   part's write hooks get; a general entity's tick gets `&mut dyn ServerHost`
   (`docs/gaps/port-f4.md`, first row). The port computes all three (positions, radius, fuse) and leaves the
   effect call to the gap. The sound and the damage game event do go through (`entity_play_sound`,
   `entity_game_event`).
2. **A general entity's eye height is not declarable**, so the balloon's 0.725 and the primed TNT's 0.15 are
   data only (`ids`/`balloon` constants). Gap row.
3. **The voice server's sockets and threads are not ported.** A mod cannot open a listener; the routing rule is
   `walkie_talkie::ChannelRoute` and `can_listen`, the transport is the gap.
4. **The baby spawn modifiers are arithmetic, not declarations.** Mekanism's two modifier types derive spawns
   from the biome's own adult entries; the API's biome-modifier operations are the closed add/remove list
   (`docs/gaps/port-f4.md`). `spawning` holds the weight/size/cost maths and the phase and blacklist decisions.
5. **The glow panel breaks only where `can_survive` is asked.** `BlockGlowPanel.updateShape` returns air when the
   block it hangs from disappears; the API has no shape-update hook, so the panel refuses bad placements and
   support-checked updates, and a panel whose support is removed is not broken by the port until that hook
   exists (gap row).
6. **The see-through family's face culling is a decision, not a declaration.** `plastic::is_side_invisible` is
   `BlockPlasticTransparent.isSideInvisible` exactly (face shapes compared with `shape_covers`), but the data a
   block declaration can carry (`FaceRule`) has no shape test, so the rule is not attached (gap row).
7. **Obsidian TNT keeps `BlockBehaviour.Properties`' own strength**: destroy time 1.0 and explosion resistance 0,
   because the Java block only sets `mapColor` and `ignitedByLava`. Vanilla TNT's `instabreak()` is not copied.
8. **A free balloon's tick requeries its motion from the move**, as `EntityBalloon.tick` does after
   `move(MoverType.SELF, ...)`; `entity_move_by` answers the motion the move applied, so the drag and the ground
   bounce use that value.
9. **`ItemWalkieTalkie` channel cycling keeps Mekanism's off-by-one**: `floorMod(channel + shift - 1, 8) + 1`
   reaches channels 1 to 8, never 9, exactly as the item does.
10. **The baby creeper's explosion is the half-radius decision only** (`creeper_explosion_radius`), for deviation
    1's reason; a baby creeper cannot be declared yet either.

### Tests

Every module's tests carry Mekanism's own numbers: the 15 × 18 block ids, the reinforced 50/1200 strength, slick
0.98 friction, glow 10 and panel 15, the lava-logged light 15, `ceil`-scaled group sizes (weight 5 from 100 at 5 %,
a skeleton's 4 ≥ 2), the spawn-cost shares, the three baby nerfs (−0.5 base-relative speed, −0.5 and −0.75 total
health and attack), the baby dimensions (0.817 wide, 0.5 tall, 0.815 eye), the creeper's 1.5 blast, the fuse and
blast defaults (100 ticks, 12 blocks), the balloon's movement constants, and the durable config paths, defaults
and comment text.
