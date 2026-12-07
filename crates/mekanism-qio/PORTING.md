# Porting ledger: package E16 — QIO

Upstream: `mekanism-src/src/main/java/mekanism/common` (Mekanism 10.8.0,
branch `26.3`). MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts with Mekanism's notice.

Package E16 of [../mekanism-map.md](../mekanism-map.md) §4: `content/qio`, `tile/qio`,
`api/inventory/qio`, the QIO menus' server half and the Portable QIO Dashboard item. The QIO
*screens* are package D5 and are not here.

Rust lives in `crates/mekanism-qio`.

## 1. Where each Java file went

| Mekanism | Rust | Note |
|---|---|---|
| `content/qio/QIOFrequency` (820) | `frequency.rs` (`QioFrequency`, `QioStore`, `QioItemData`) | The store is a value (Java keeps it in the frequency); the frequency is B3's `Frequency` with B3's identity and security. |
| `content/qio/QIODriveData` (222) | `drive.rs` (`QioDriveData`, `QioDriveKey`, `StoredAmount`) | Journaled per drive and per entry, as Java's two `SnapshotJournal`s. |
| `content/qio/QIOGlobalItemLookup` (131) | `global_lookup.rs` (`QioGlobalItemLookup`, `instance`) | One map per server, as `SavedData` was. Conflict → alias. |
| `content/qio/SearchQueryParser` (387) | `search.rs` | Parser and structure exactly; matching asks a `SearchTarget` for name/mod id/tooltips/tags. |
| `content/qio/QIOCraftingWindow` (943) | `crafting.rs` (`QioCraftingWindow`) | The whole state machine; recipes are a `CraftingRecipes` seam (§3). |
| `content/qio/QIOCraftingTransferHelper` (372) | `transfer.rs` (`CraftingTransferHelper`, `ItemTypeSource`, `SingularItemTypeSource`, `SimulatedInventory`) | Java's "cheap copy of the player inventory" kept as a plain simulation. |
| `content/qio/QIOServerCraftingTransferHandler` (237) | `transfer.rs` (`server_fill`) | Java's fallback order: inventory, grid, network, then abort. |
| `content/qio/{IQIODriveHolder,IQIOFrequencyHolder,IQIOCraftingWindowHolder,TickableFrequency}` | the `QioDrive`/window accessors | Interfaces become data the caller passes. |
| `content/qio/PortableQIODashboardInventory` (89) | `item.rs` (`PortableDashboard`) | The item's grids and their component round trip. |
| `content/qio/filter/*` (4 files, 319) | **Reused** | E21's `mekanism_content::filter::qio`, not re-ported. |
| `tile/qio/TileEntityQIOComponent` (152) | `tile.rs` (`QioComponent`) | Colour, sustained data, active refresh. |
| `tile/qio/TileEntityQIODriveArray` (250) | `tile.rs` (`QioDriveArray`, `DriveStatus`, status packing) | Twelve slots, the packed 4-bit status, the save-all hook. |
| `tile/qio/TileEntityQIOFilterHandler` (118) | `tile.rs` (`QioFilterHandler`, `upgrade_effect`) | E21's sortable filter manager; the speed-upgrade transit limits. |
| `tile/qio/TileEntityQIOImporter` (173) | `tile.rs` (`QioImporter`) | Delay, filterless mode, the last-to-first slot walk, one type at a time. |
| `tile/qio/TileEntityQIOExporter` (366) | `tile.rs` (`QioExporter`) | Filter and filterless eject maps, the bounded random sampling, the round-robin flag. |
| `tile/qio/TileEntityQIORedstoneAdapter` (274) | `tile.rs` (`QioRedstoneAdapter`) | Trigger item/count, fuzzy, inverted, the emitting flag. |
| `tile/qio/TileEntityQIODashboard` (153) | `tile.rs` (`QioDashboard`) | Three windows, recipe invalidation, shift-click direction. |
| `tile/qio/QIOBlockTintSource` (31) | **D5** | Client rendering. |
| `item/ItemPortableQIODashboard` (91) | `item.rs` | Defaults, colour sync interval, the bulk view it opens with. |
| `inventory/container/QIOItemViewerContainer` (897) | `menu.rs` (`QioItemViewer`, `take_amount`) | The server half only (§2); the container's lists, sorting and search cache are D5. |
| `inventory/container/tile/QIODashboardContainer` (88), `item/PortableQIODashboardContainer` (153), `item/QIOFrequencySelectItemContainer` (29) | `menu.rs` | Their behaviour is the viewer's; the slot layout is B9's `MenuLayout`. |
| `block/BlockQIOComponent` (42), `item/block/ItemBlockQIOComponent` | not ported | Block registration; a content crate declares the blocks from `mekanism-blocks`' prefab parts. |
| `component/qio/{DriveContents,DriveMetadata,PortableDashboardContents}` | **Reused** | A9's `mekanism-components::qio`. |
| `network/to_server/qio/*`, `network/to_client/qio/*` | **C5** | Payloads; E16 provides the operations their handlers call (§5). |

## 2. The shape, and why it is not Java's

- **The store is a value, not the frequency's own field soup.** `QioStore` owns the drive map, the
  item map, the lookup caches, the viewers and the save scheduler; `QioFrequency` is B3's
  `FrequencyBase` plus the colour plus the store. Java's inner classes are `Arc`-shared journals
  here (`QioItemData`, `QioDriveData`, `StoredAmount`), which keeps the per-entry transaction
  semantics and makes a nested transaction roll back exactly what Java's does.
- **Order is insertion order everywhere Java uses a `LinkedHashMap`** (drives, item types, drive
  contents). Java's `HashSet<QIODriveKey>` for an item's containing drives is ported as a `Vec` in
  the order drives were added: the set has no order Java promises, and extraction follows the
  same order as insertion, which is the behaviour that matters.
- **Drive changes are applied on the array's tick.** Java's `QIODriveSlot#onContentsChanged`
  mutates the frequency immediately; a slot's change hook in the API has no host to open a
  transaction with, so `QioDriveSlot` records the change and `QioDriveArray::reconcile_drives`
  applies it at the start of the server tick. The visible behaviour is the same within a tick.
- **Frequencies do not drive the network themselves.** `Frequency::update` and `on_deactivate` get
  no holder access, so the array's tick adds drives (`reconcile_drives`) and its owner calls
  `QioStore::remove_drives_of` when it leaves the frequency.
- **Viewer packets are sent through a sink.** The store builds the update (`take_item_updates`,
  the exact `(uuid, count)` list C5's payload carries); `ViewerUpdateSink` sends it. The content
  crate that owns both the network channel and the store supplies the sink, so this crate does not
  depend on `mekanism-network` (which C5 must not depend on either).

## 3. Seams and deviations, listed

1. **Recipes** (`crafting.rs`): `CraftingRecipes` supplies lookup, match, assembly, remaining
   items, speciality, slot candidates and the player gate. Sunrise's API has no read access to
   vanilla crafting recipes, so a real implementation waits on the gap in
   `docs/gaps/port-e16.md`. Everything else in the window is Java's: the craft loop, the
   remainder/replacement helpers, the insert-target order, `emptyTo`.
2. **Output recalculation is deferred to the tick** (`QioCraftingWindow::tick`), because a slot's
   change hook has no host. Java recalculates inside `onContentsChanged`.
3. **Mod ids are read lazily.** `createTypeDataForAbsent` reads an item's namespace on every
   insert in Java (`MekanismUtils.getModId`). The port records namespaces only when a mod-id
   search or the exporter's mod-id filter asks (`QioStore::ensure_mod_ids`), because nothing else
   needs them and the API read behind it (the creator-mod-id hook) must not run on the insert
   path. The namespace is the item id's (`ItemKey::id`), which is Java's own fallback; see
   `docs/gaps/port-e16.md` for the creator-mod read.
4. **The exporter's filterless pass snapshots the item map into a reused buffer.** Java iterates
   the live map and relies on removals happening only at root commit; the snapshot is the same
   iteration with the removals also deferred, and the buffer is kept so a pass does not allocate
   after the first.
5. **Craft statistics and drops**: Java calls `player.awardStat(Stats.ITEM_CRAFTED)` and
   `PlayerInventoryWrapper#drop` for a remainder with nowhere to go. The API has neither
   (`docs/gaps/port-e16.md`), so the stat is not awarded and the remainder is left uncrafted
   (the fill that produced it aborts instead of dropping).
6. **A UUID generator**: `getOrTrackUUID` needs `UUID.randomUUID`; `global_lookup::random_uuid`
   draws from the process clock and a counter and sets the v4 bits. Recorded as a gap because a
   `Host`-side generator is the right answer.
7. **The entity/holder interfaces become data**: `IQIODriveHolder` is a `[Arc<QioDriveSlot>; 12]`,
   `IQIOCraftingWindowHolder` a `Vec<Arc<QioCraftingWindow>>`. Java's `holder.getLevel()` checks
   for the client become the caller's decision (only the server ticks the store).
8. **A tile's slots are its block entity's container** (`driver.rs`): a block-backed mod menu's
   slots *are* the block entity's declared container, and the engine saves that container as
   `Items`, which is Java's own store (`TileEntityMekanism.java:782-786`). The drive array (12)
   and the dashboard (30) fit exactly, so `QioTile` copies the container into its own slots at the
   start of the tick and writes the slots it changed back at the end; the container, not the tile,
   is what a save keeps. The importer's and the exporter's menus are not their handlers (see
   `docs/gaps/port-w57.md`), so those two serve no container slots.
9. **The dashboard's windows read the network through a handle** (`crafting::StoreHandle`): Java's
   holder answers `getFrequency` on every read, and the port's windows are built at load, before
   the frequency exists, so the tile fills the handle at its first tick with a network.

## 3b. The tile value's own deviations

`driver.rs` carries the five tiles' values; `docs/gaps/port-w57.md` is the full list, with the Java
that decides each. The three that change what a player sees:

- the ten-tick phases count the tile's own ticks, not `level.getGameTime()`;
- the drive array's drives are saved by the store's scheduler and the world save, not by the
  tile's `saveAdditional` (`TileEntityQIODriveArray.java:122-126`), which has no host;
- the redstone adapter's save writes `amount`/`fuzzy`/`inverse` and not `single_item`, because the
  item's codec needs a host a save hook does not have.

## 4. The tick's cost

`QioStore::tick` is called once per server tick per QIO frequency (B3's
`FrequencyType::Qio.needs_tick`). Its branches, in order:

- **Viewer re-check**: returns after loading the security mode when it is not `TRUSTED`, and after
  one atomic load of the viewer list when it is empty (the steady state: no viewers).
- **Pending update**: two flags read; with no viewers `mark_for_update` never fills the set, so
  the branch is two loads.
- **Save scheduler**: only while a change is pending, one `next_int(100)` draw per tick, exactly
  Java's static `RandomSource`; on a roll of 0 the drives are written. No allocation, no scan.
- **Tag flush**: one atomic swap; when set (only after a data reload) it walks the item map once.

No branch walks the item map or the drive map in steady state, and nothing allocates. Insert and
extract allocate only in the transaction machinery (`QioDriveData::add` creates an entry for a new
type) — never per tick.

## 5. What C5's handlers and the content crate get from here

- `qio_take` → `QioItemViewer::take(host, carried, uuid, count)` (Java's clamp and stackability).
- `qio_place` → `QioItemViewer::place(host, carried, count)`.
- `qio_shift_take` → `QioItemViewer::shift_take(host, inventory, player_slots, window, uuid)`.
- `fill_qio` → `QioItemViewer::fill(...)`, whose answer is the `successful` of
  `recipe_transfer_result`; the reply itself is C5's.
- `clear_qio` → `QioItemViewer::clear_crafting_window(...)`.
- `update_qio` → `QioStore::take_item_updates()` (and `ViewerUpdateSink` for the tick itself).
- `kill_qio` → `QioStore` drops its viewers on `on_remove`; the content crate sends the payload for
  each `QioStore::viewers()` before dropping them.
- `gui_interact`/`tile_gui_interact_item` QIO cases → `QioRedstoneAdapter::{set_item_type,
  set_count, toggle_fuzzy, invert, clear}`, `QioExporter::{toggle_export_without_filter,
  toggle_round_robin}`, `QioDashboard::toggle_shift_click_direction`, `QioImporter::
  toggle_import_without_filter`.

## 6. What the tests pin

`src/tests.rs`, with Mekanism's own values: the insert/extract order across drives, the per-drive
and per-network caps, an aborted transaction restoring every count and dropping a frame's new
type, the drive write-back on remove, the parser's cases (`SearchQueryParser`), query matching, the
4-bit drive status packing, the speed-upgrade formula (64→320, 1→5), the take policy, the
importer's last-to-first single-type walk and filterless default, the exporter's
`DEFAULT_EXPORT_WITHOUT_FILTER`, the UUID map's aliases, and the window's craft amount.

## 7. As built, and what the checks ran

- `cargo check -p mekanism-qio --all-targets`, `cargo test -p mekanism-qio` and
  `cargo clippy -p mekanism-qio --all-targets -- -D warnings` pass in the port's sandbox; the
  counts are the run's, not written down here.
- The drive slot owns its change notice (`QioDriveSlot::new` installs the hook on an internal,
  drive-only slot) and the network's write-back suppresses it, as `QIODriveSlot.isSaving` does;
  the array's tick then reconciles the frequency (`QioDriveArray::reconcile_drives`).
- The search parser's outer loop consumes the last index Java's loop does and steps past it, so a
  closing quote or parenthesis ends a clause while a bare key's terminator is read by the next
  iteration (`search.rs::parse_inner`).
- The `qio_*` handlers in package C5 are still wire-only: the operations they need are listed in
  §5 and live here, but C5 must not depend on this crate, so the content crate that owns both
  wires them.

## 8. W59: the frequency component, the network and the menu values

`driver.rs` now owns the tile's two components and the network's life:

- `QioTile` keeps the tile's **one** `TileComponentFrequency` behind an `Arc` (as
  `TileEntityQIOComponent`'s constructor tracks `FrequencyTypes.QIO` with `(true, true, true)`,
  minus the list cache the port cannot sync), a `TileComponentSecurity` over that same component,
  and a `ManagerBinding<QioFrequency>` it hands the level and the block entity at the first tick
  (`tick_frequency`, from `TileTick::tick_frequency`). Its `QioComponentHost` answers
  `ComponentHost` from the tile's own dirty flag, the facing the tick read and the security
  component's owner. The two components save under `component_frequency` and `component_security`,
  and load from the same keys.
- `QioTile::tick` resolves the selected identity through `FrequencyManager::frequency` into a
  memoised `SelectedNetwork { store, color }`; a changed identity (or a selection that stops
  resolving) clears it. The drive array's slots are marked on the identity change so
  `reconcile_drives` adds every drive with its resource — Java's `QIOFrequency#update` one tick
  later; the dashboard's window handle follows the store; the adapter's signal flip now sends
  Java's neighbour notice (`level.update_neighbors` on both sides except the back,
  `TileEntityQIORedstoneAdapter.java:117-127`).
- The five tiles' `addContainerTrackers` land as `QioTile::track_container`/`menu_value`/
  `menu_payload`, with the security mode first (the components' values lead the base list), then
  the redstone set for the importer and the exporter, the port-only `active`, and the variant's own
  values; the adapter's target item is a payload. `QioTile::menu_width` is the family's
  `tracked_slots`, which is each menu file's `data_slots`.
- `frequency::register_frequencies(host)` registers `FrequencyType::Qio`; the core mod calls it in
  `server_started`, ticks the manager at `ServerTickEvent.Post` and saves its dirty lookups at
  `world_save_start`.
