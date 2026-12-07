# Porting ledger: package E3b — the digital miner and the formulaic assemblicator

Upstream: `mekanism-src/src/main/java/mekanism/common/` — `tile/machine/TileEntityDigitalMiner.java`,
`tile/machine/TileEntityFormulaicAssemblicator.java`, `content/miner/` and `content/assemblicator/`
(Mekanism 10.8.0, branch `26.3`, commit `ae01d09a`). MIT, © 2017-2025 Aidan C. Brady. Every Rust file
starts with Mekanism's notice.

Package E3b of [../mekanism-map.md](../mekanism-map.md) §4: the digital miner (1,494 Java lines), the
formulaic assemblicator (888), `content/miner` (686) and `content/assemblicator` (178). Java: 9 files,
3,246 lines. Rust: `crates/mekanism-miner`, 5,235 lines in 12 files (tests included).

Method for the counts:

```sh
cd mekanism-src/src/main/java/mekanism/common
wc -l tile/machine/TileEntityDigitalMiner.java tile/machine/TileEntityFormulaicAssemblicator.java \
      content/miner/*.java content/assemblicator/*.java | tail -1
cd crates/mekanism-miner && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. Where the port went

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `tile/machine/TileEntityDigitalMiner.java` | 1,494 | **Ported as pieces** → `miner::{DigitalMiner, MinerTick, MinerEnergyTile, MinerGeography…}` | Rust has no base class, so the tile becomes a value (`DigitalMiner`) plus a tick that names the block entity's parts (`MinerTick`): the saved and config fields with Mekanism's keys, the box's geometry, the mining loop (`tryMineBlock`), the replacement (`setReplace`/`getReplace`), the overflow map and the XP counter. The energy container it builds is B1's `MinerEnergyContainer`, over a `MinerEnergyTile` view of the same geometry. |
| `tile/machine/TileEntityFormulaicAssemblicator.java` | 888 | **Ported** → `assemblicator::{FormulaicAssemblicator, FormulaicTick, AssemblicatorEnergyTile}` | The same split: the saved fields (`auto`, `progress`, `pulse`, `stock_control`), the formula's lifecycle (`checkFormula`, `loadFormula`, `recalculateRecipe`), the grid moves (`moveItemsToGrid`, `moveItemsToInput`), the craft loop (`doSingleCraft`, `craftSingle`, `craftAll`), stock control (`organizeStock`, `buildStockControlMap`) and the mode steps. |
| `content/miner/ThreadMinerSearch.java` | 133 | **Ported as a tick-sliced search** → `search::MinerSearch` | The state machine (`State`), the found-ore index (`OreIndex` of `ChunkOres`) and the acceptance loop. Java runs it on a `Thread`; the port runs one slice per server tick (§2). |
| `content/miner/MinerRegionCache.java` | 152 | **Mapped** → `search::SearchArea` + `search::SearchWorld` | Java's `CollisionGetter` snapshots the box's chunks and force-loads them with the anchor upgrade. The port's `SearchArea` is the box's extent; `SearchWorld::block_state` reads the live level (an unloaded chunk answers `None`, which the search skips as Java's `EmptyLevelChunk` reads air), and `SearchWorld::prepare_chunk` is the anchor's load request. |
| `content/miner/MinerFilter.java` + the three kinds | 100 + 298 | **Already E21's** → `mekanism_content::filter::miner` | The port reuses them and adds the per-kind helpers `miner::{filter_can_filter, filter_replace_target, filter_replace_target_matches, filter_requires_replacement}`, because a `FilterManager` holds the enum and the miner needs the miner-filter half of it. |
| `content/assemblicator/RecipeFormula.java` | 178 | **Ported** → `formula::RecipeFormula` + `formula::CraftingLookup` | Java holds a `CraftingInput.Positioned` and a `RecipeHolder<CraftingRecipe>` and calls `matches`/`assemble`/`getRemainingItems` on it. Sunrise matches a crafting grid through the engine (`LevelRef::recipe_for`), which answers the recipe, its output and its remainders in one call, so the port keeps the nine slots and the matched recipe's id, and asks the engine again where Java used its holder. `CraftingLookup` is that call, which makes the grid arithmetic testable. |
| `package-info.java` (2 files) | 6 | **Dropped** | `@NullMarked`. |

The menus' server half (this package's, per the map) is `menu::{MinerMenu, AssemblicatorMenu}` over B9's
`build_tile_menu`, with B9's declared offsets (`digital_miner_config_offsets`,
`formulaic_assemblicator_offsets`). The screens are D5's.

## 2. The search runs in slices, because Sunrise gives a mod no worker

Java's search is a daemon `Thread` that walks the whole box off-thread, reading block states through a
`MinerRegionCache` (a per-chunk snapshot it force-loads when the anchor upgrade is installed) and handing
the result back to the tile with `tile.updateFromSearch`.

Sunrise has no such facility. A block state is a host read (`LevelRef::block_state`) that must run on the
server thread; the mod API's only deferred work is
`ModStateServerHost::schedule_task` (`crates/sunrise-mod-vocab/src/host/mod_state.rs`), which runs a
closure on the *same* thread after a delay; `ChunkDiskHost::job` (`crates/sunrise-mod-vocab/src/chunk_disk.rs`)
is the chunk-persistence worker's own context, not a pool a mod can hand work to. The modding book's
"Which thread runs a hook" (`docs/modding/src/concepts/hooks-and-the-host.md`) says the same: hooks run on
the thread that owns their side.

So the port runs the search **from the machine's own `block_entity_tick`**, `SEARCH_BLOCKS_PER_TICK` =
4,096 positions per tick: the default box (radius 10, 60 high: 21 × 61 × 21 = 26,901 positions) finishes in
seven ticks, and a maximum-radius one (32: 65 × 384 × 65 ≈ 1.6 M) in four hundred. That keeps a tick's cost
at a few thousand block reads rather than a whole box, keeps every read on the thread that owns the level,
and needs no lock between the search and the miner: the search is the miner's own field.

What is *observably* Java's, and tested:

- the same box walk (`getOffsetForIndex`: `x` fastest, then `z`, then `y`) and the same skip of the miner's
  own position;
- the same acceptance rule per block, with the per-block cache (`acceptedItems`): a replacement target is
  never mined, otherwise `inverse != anyEnabledMatch(state, canFilter)`;
- the same state machine and the same "no enabled filters and not inverse finishes at once" short circuit;
- the same found index: packed chunk → `BitSet` of indices, with the same per-chunk mining order
  (`previousSetBit`, highest index first, which is why gravity blocks are mined before what holds them).

## 3. Shape decisions, and deviations from Java

1. **The tick names its parts.** `MinerTick`/`FormulaicTick` carry the energy container, the slots, the
   filter manager, the chunk loader and the upgrade counts. Java reads them off `this`; the port's machine is
   a value in the block entity's part state, so a tick that needs both the state and a host takes the pieces.
   The part that assembles them is the machine's registration (`docs/gaps/port-e3b.md`, part wiring).
2. **Chunks are visited in packed-chunk order, not fastutil's.** Java's `oresToMine` is a
   `Long2ObjectOpenHashMap`, whose iteration order is fastutil's hash-table order — a function of the
   library's hash and growth policy, not of Mekanism's code. The port iterates the same map by packed chunk
   (chunk `x`, then `z`, sign-preserved), which is deterministic; each chunk's own indices are mined in
   exactly Java's order. So the mined *set* and the per-chunk order are identical; only which chunk goes
   first when several still hold ores differs, and that can only change *when* a block is mined, not what is
   mined. The alternative — reproducing fastutil's table layout — would pin a library's private policy.
3. **The drops are the engine's.** `getDrops` becomes `LevelRef::block_drops` with the harvest tool, which
   rolls the loot table (and the block entity's contribution) without spawning anything, drawing from the
   level random in vanilla's order. `level_destroy_block`'s `collect` form would also run the break effects
   and the game event; the miner sends those itself, after the mine's transaction commits, exactly where
   Java calls `levelEvent(2001, …)`.
4. **The experience is not collected.** Java's `DropsWithXp` carries the block's experience and the miner
   keeps it when the XP containment upgrade is installed. Sunrise's drop reads return items only (the
   experience is spawned at the block by the one drop path), so `storedExperience` stays 0 and the upgrade
   keeps nothing; recorded in `docs/gaps/port-e3b.md`. Without the upgrade, Java discards the experience
   too, so only the containment case differs.
5. **The harvest tool is a plain atomic disassembler.** `ItemAtomicDisassembler.fullyChargedStack` is
   E14's item with its energy component; the port builds the item and adds silk touch's
   `minecraft:enchantments` entry itself (`miner::with_silk_touch`), because no public call applies an
   enchantment to a stack yet (gap row).
6. **`BreakBlockEvent` has no counterpart.** Java's `canMine` posts NeoForge's "may this block be broken"
   event with a fake player and refuses when a listener cancels. Sunrise has no such hook, so the miner
   mines what the level lets it break (gap row).
7. **The formula's grid is the component's own 3×3.** Java's `CraftingInput.Positioned` keeps the offset a
   trimmed grid was found at; the port keeps the nine slots as the `FormulaComponent` stores them and lets
   the engine's shaped match do the trimming, which is what `Recipe.matches` does with a positioned input
   anyway.
8. **`supportsMode` is every mode.** The assembler overrides `ITileRedstone.supportsMode` to `true`, so
   `PULSE` is allowed on it; `assemblicator::supports_mode` says so, and the machine's redstone state uses it.
9. **Stock control's map is an array, not a map.** Java keeps `ItemResource[]` of 18 with `EMPTY` markers;
   the port keeps `[Option<ItemResource>; 18]`, and the "uncontrolled" slot is `None`.
10. **The upgrade component's recalculation is a tick-time flag.** Both tiles build
    `MachineUpgrades` from the block type's `AttributeUpgradeSupport` (round 10's W50 seam) and the tick
    order calls their `tick_upgrades` at step 3, before the machine's own work at step 7. Java's
    `TileEntityMekanism` recalculates inside `setUpgrades`; the component sets the flag and the tile's own
    `recalculate_upgrades` follows in the same tick, which is before step 7 too, so no recipe or search
    sees the new count without the numbers that belong to it. The level save hook writes the window's stacks under
    `component_upgrade.items`. Sunrise writes the declared inventory under `Items`.
    The family and handler mappings are in `crates/mekanism/src/content/e3b.rs`.

## 4. What other packages supply, and what this one takes

- **C4 (components).** The miner owns a `TileComponentChunkLoader` (its chunks are `getChunkSet`: its own
  chunk, plus the chunk it is mining from when that is in the box — `DigitalMiner::chunk_set`) and a
  `TileComponentConfig` for its item and energy sides; both are C4's remaining rows here. The upgrade
  component is built: `MinerTile::new`/`AssemblicatorTile::new` hold `MachineUpgrades::new(block_type)`, the
  tick's step 3 installs into it (`TileTick::tick_upgrades` forwards to the tile's own), and its query is
  what the energy tiles and the miners' `upgrades_of` reads answer
  (`MINER_UPGRADES`: speed, energy, anchor, stone generator, XP containment, from
  `data/mekanism/tags/mekanism/upgrade/upgrade_support/digital_miner.json`; the assembler's
  `ASSEMBLICATOR_UPGRADES`: speed, energy — `SIMPLE_MACHINE_UPGRADES`). The `LoaderLookup` a validator needs
  is still the part-by-position read C4's note records; this package's contribution is that
  `MinerTick::chunk_loader` is optional, so a miner without the anchor works unchanged.
- **E21 (filters).** `mekanism_content::filter::miner` is reused as it is; `lookup::HostMinerFilterLookup`
  answers `MinerFilterLookup` over the host's tag service with one per-lookup cache of the block registry's
  tag names (the `TagCache` itself is the core mod's, which this crate may not depend on without a cycle).
- **C5 (packets).** `payloads::{MinerAction, AssemblerAction}` map a `GuiInteraction` to the action
  these two machines apply, and `MINER_CONFIG_WINDOW` names the tab that opens the miner's
  configuration menu. The payload types are `mekanism-network`'s (`ClickedTileButton::DigitalMinerConfig`,
  and `GuiInteraction`'s `SetRadius`/`SetMinY`/`SetMaxY`/`EncodeFormula`/`StockControlButton`/`CraftSingle`/
  `CraftAll`/`EmptyGrid`/`FillGrid`). The handlers in `crates/mekanism-network/src/to_server/{button,gui}.rs`
  are marked `LATER(C3/C4/E3b/E6/E16/E19)`; the arms this package owns are the ones a machine's part
  dispatches to `MinerMenu`/`FormulaicAssemblicator`'s own methods (`set_radius_from_packet`,
  `set_min_y_from_packet`, `set_max_y_from_packet`, `encode_formula`, `toggle_stock_control`,
  `craft_single`, `craft_all`, `empty_grid`, `fill_grid`, `next_mode`). Wiring the payload's `pos` to the
  part at that position is the part-by-position lookup C4 records, so it is listed here rather than filled
  in: `crates/mekanism-network` is not this package's crate to edit.
- **B9 (menus).** `menu::MinerMenu`/`menu::AssemblicatorMenu` implement `TileMenuOwner` over the slots the
  machine builds; the offsets come from B9's `digital_miner_config_offsets`/`formulaic_assemblicator_offsets`.

## 5. Tests

34 tests, all passing; clippy is clean with `-D warnings`. Expected values are Mekanism's own
arithmetic and vanilla's crafting and shaped-recipe rules, never the code under test:

- `search` (10): `getOffsetForIndex` walks `x`, then `z`, then `y` (and `index / diameter / diameter`
  truncates, so index 26 of a 3-box is `y + 2`); the default box is 21 wide × 61 high = 26,901
  positions and spans four chunks; a `BitSet`'s bit order, `length`, inclusive `previousSetBit`, a
  descending walk and emptiness after clearing; the found index keyed by packed chunk; the search
  records what `records` accepts and never the miner's own position; a slice stops at its budget and
  resumes; an unloaded chunk is skipped while the anchor asks to load each chunk **once**; an empty
  filter list finishes at once and inverse mode still searches; the state's names, ordinals, keys and
  out-of-range fallback; packed chunk keys round-trip.
- `formula` (5): `getInputs` counts slots, not stack sizes; a matched grid keeps its recipe and a
  changed slot re-matches (a torch's coal becoming a diamond leaves no recipe); `isIngredientInPos`
  fits the expected item, refuses a stranger, and fits the empty item only where the recipe holds
  nothing; `isValidIngredient` accepts an ingredient and refuses one that breaks the shape; a
  `FormulaComponent`'s grid becomes the formula.
- `lookup` (1): the lookup reads Mekanism's own names, and a pattern that matches nothing is not
  blacklisted.
- `menu` (2): the assembler's menu has 35 machine slots and the player's 36 at the declared 8/148; the
  miner's configuration window sits at 58/172.
- `payloads` (2): each machine answers only its own GUI arms; a toggle applies without a level and a
  start does not.
- `tests` (14, both machines): the miner's defaults (radius 10, Y 0–60, 21 wide, 26,901 positions, 80
  ticks per mine); its box and the chunks it wants (its own plus the chunk it mines from, when that is
  inside the box, packed for the chunk loader); a replacement target is a filter's or inverse mode's;
  the configuration round-trips under Mekanism's keys and a level clamps the saved box; a search saved
  mid-flight finishes on load; the client tag is the box; the overflow accumulates and drains; the
  experience saturates at `i32::MAX`; the upgrade sets are the block types' tags; four of eight speed
  upgrades take 80 ticks to 25 and eight to 8; the assembler's 40-tick craft becomes 12 at four
  upgrades and 4 at eight (`MathUtils.clampToInt` truncates 12.649…), and it takes every redstone mode;
  stock control maps each ingredient occurrence to two slots; its four saved keys round-trip.

Three things the tests settled against Java, all of them the port's arithmetic being right and the
test's expectation being wrong first:

1. `getOffsetForIndex` truncates: a 3-box's index 26 is two layers up (`26 / 3 / 3 = 2`), not three.
2. `UpgradeUtils.getTicks` is `MathUtils.clampToInt`, a truncating cast, not `Math.round`: a 40-tick
   machine with four of eight speed upgrades takes 12 ticks, not 13.
3. `MinerRegionCache` loads each chunk of the box **once**; the port's slice therefore remembers the
   chunks it asked for, rather than asking again whenever the walk re-enters a chunk.

## 6. Verification

`cargo check -p mekanism-miner && cargo test -p mekanism-miner && cargo clippy -p mekanism-miner
--all-targets -- -D warnings`, run in a clean Linux sandbox: 34 tests pass, clippy clean. No
vanilla parity harness covers this crate (Mekanism-only behaviour, not vanilla's), so
`tools/parity.py` was not run.

## 7. The menus' values (wiring round 7)

Both machines' menus carry tracked values through the block entity's data slots
(`docs/modding/src/how-to/world/machine-menu-data.md`), laid out once in
`mekanism_tile::menu_data` (`docs/gaps/port-w32.md`).

| Mekanism | Here |
|---|---|
| `TileEntityMekanism.addContainerTrackers` (`TileEntityMekanism.java:925-968`) | `MinerTile::base_values` over `mekanism_tile::menu_data::BaseValues`: the redstone set, the energy container (capacity, per-tick rate, amount — the miner supports upgrades so the pair travels) and `getActive`. The security mode, `lastEnergyReceived`, tanks, heat and the recipe half are absent: the miner has none of them |
| `TileEntityDigitalMiner.addConfigContainerTrackers` (`:1269-1276`) | the first five of `MINER_VALUES` (`radius`, `min_y`, `max_y`, `inverse`, `inverse_requires_replacement`); the inverse replacement target is `MINER_PAYLOADS`' first entry, a count-1 `Option<ItemStack>` on W39's channel (an `ItemResource` is not `Wire`), and the filter list stays out: `FilterManager::serialize` needs a host |
| `TileEntityDigitalMiner.addContainerTrackers` (`:1252-1267`) | the last eight of `MINER_VALUES`: eject, pull, running, silk touch, xp containment, the search state (as its ordinal, `State.BY_ID`), `toMine` and the overflow flag. The missing stack is `MINER_PAYLOADS`' second entry, the same payload shape |
| `TileEntityFormulaicAssemblicator.addContainerTrackers` (`:738-745`) | `assemblicator::MENU_VALUES` after the same base list: auto mode, operating ticks, ticks required, has-recipe, stock control and `usedEnergy`. Its eighteen payload values stay out |

`MINER_VALUES` is Java's order as `(name, width)`, the widths from `SyncValue::WIDTH`, and it is
the only place the order is written: `MinerTile::menu_plan` lays the base shape out and appends the
list, `MinerTile::track_container` tracks the base list and then the same names one by one, and a
test asserts the two plans are equal (`the_miners_values_round_trip_through_the_client_decode`).

**The miner's own values read the machine (W41's and W45's seam).** Java's trackers are
`Syncable*.create(this::getX, …)`, a method reference on the tile; the port's machine is a value
behind the block entity's lock, so `MinerTile::track_container` lands each of the thirteen through
`MenuPlan::track_machine` and each of the two payloads through `MenuPlan::track_payload_machine` —
the list's attached reader (`crates/mekanism-tile/src/menu_live.rs`) asks `MinerTile::menu_value`
for a scalar and `MinerTile::menu_payload` for a payload's `Wire` bytes, every broadcast. There is no
snapshot, and a GUI edit is visible to the same tick's broadcast. The two payload values keep their
Java shape: an item stack as a count-1 `Option<ItemStack>`, because an `ItemResource` is not `Wire`
(`docs/gaps/port-w42.md`; the seam's deviation is `docs/gaps/port-w45.md`).

**The configuration window's offset.** `DigitalMinerConfigContainer` tracks its own six properties
from index 0 (`DigitalMinerConfigContainer.java:29-33`), and a block entity has one data vector, so
the window declares `data_slots` = the base list's nine slots + its five (14) and its screen reads
them at `MenuPlan::extra("radius").slot`. See `docs/gaps/port-w37.md`.

**The assembler is a registered machine (wiring round 8).** `AssemblicatorTile`
(`assemblicator.rs`) is Java's tile: `getInitialInventory`'s 35 slots at Java's positions, the
charging slot over a `MachineEnergyContainer`, the `SharedState`, `save`/`load`, the eight GUI arms
and `track_container` — the base list, `TileEntityFormulaicAssemblicator.addContainerTrackers`' six
(`:738-745`) through W41's seam, two flags the port adds, and 27 payloads read from the machine
through W45's seam (`MenuPlan::track_payload_machine`: `AssemblicatorTile::menu_payload` answers
each as the `Wire` bytes of a count-1 `Option<ItemStack>`, `FORMULA_PAYLOADS`,
`STOCK_CONTROL_PAYLOADS`). Its row is `content/e3b.rs`'s 37-slot menu, its id sits in
`content::MACHINE_IDS` at `MekanismBlocks.java:780`'s position, and the tile's own layout is the
menu file's `data_slots` (17). What a **slot rule** reads — the formula, the stock map, the level —
is still one shared cell (`AssemblicatorView`), and `formula_blank` is the tile's memoised component
read answered by `menu_value` (`docs/gaps/port-w43.md`, `docs/gaps/port-w47.md`).

**The assembler's two slot listeners are flags (W47).** Java installs `inputSlotChanged` and
`listenAndRecheckRecipe` before its slots exist (`:151-166`); the port's slots are built before the
tile exists, so each writes a bit of one `Arc<AtomicU8>` (`FLAG_RECHECK`, `FLAG_INPUT_CHANGED`) and
the tick applies it: `FLAG_RECHECK` re-matches the grid through `recalculate_recipe`, and
`FLAG_INPUT_CHANGED` calls `FormulaicAssemblicator::input_slot_changed` (`needsOrganize =
stockControl`, `canTryToMove = true`). The first tick starts at `FLAG_RECHECK`, which is what the
deleted `matched: None` did. Java does both inside the slot write, so the one-tick delay is the
recorded deviation (`docs/gaps/port-w47.md`).

The client halves are in `mekanism-machine-screens/src/{miner,assemblicator}.rs`:
`miner_readout_from_values`, `miner_view_from_values`, `miner_config_view_from_values`,
`assemblicator_state_from_values`, and the `*_elements` builders the core mod's
`MachineFamily::elements` answers with.

Tests wiring round 7 added: `the_miners_menu_values_are_javas_in_order`,
`the_miners_values_round_trip_through_the_client_decode`,
`the_config_windows_values_sit_after_the_base_list` (here), the three builders and two views in
`mekanism-machine-screens`, and the three menus' `data_slots` in the core mod. Round 8 added the
assembler's own: `the_assemblicators_menu_values_follow_its_base_list`,
`the_assemblers_tile_lays_its_slots_out_as_java_does`,
`the_assemblers_values_round_trip_through_the_client_decode`,
`a_changed_formula_stack_dirties_its_own_payload`, `the_formula_slot_takes_only_formula_items`,
`the_assemblers_gui_arms_change_their_values` and `the_assemblers_tile_round_trips_its_saved_keys`
(here), and the assembler's screen tests in `mekanism-machine-screens/src/assemblicator.rs`. The block entity path
(size and per-slot writes) cannot be tested from a port: `FakeBlockEntity` has no data slots
(`docs/gaps/port-w32.md`). Round 9 (W45) added
`the_miners_menu_payload_is_the_wire_encoding_of_its_stack` here, and
`one_reader_answers_a_scalar_and_a_payload` for the seam itself in `mekanism-tile`. Round 9 (W47)
added `the_formula_slot_answers_blank_by_name` (the flag through the seam),
`a_grid_write_rechecks_the_recipe_on_the_next_tick` and
`an_input_slot_write_lets_the_grid_take_an_item_again` (the two listeners), and the round trip now
reads its 27 payloads from the machine.
