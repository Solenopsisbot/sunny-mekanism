# Mekanism Menus Package B9 — Porting Ledger

Upstream: `mekanism-src/src/main/java/mekanism/common/inventory/` — the B9 slice
(`container/` 5 571 Java lines plus `access/` 169; Mekanism 10.8.0, branch `26.3`, commit
`ae01d09a`), and `recipe/lookup/monitor/RecipeCacheLookupMonitor`'s `recipesUsed` half.
Sunrise reference: `sunrise` — `docs/modding/src/how-to/world/machine-menu-data.md`
(menu data slots), `docs/modding/src/concepts/capabilities/menu-slots.md`, the `menu_*` hooks
(`crates/sunrise-mod-vocab/src/hooks/`), `crates/sunrise-mod-vocab/src/item/menu_slot.rs`
(`MenuRef`, `MenuSlotBacking`, `MenuSlotKind`).
Crate: `crates/mekanism-menus` (`mekanism_menus`). Depends on `sunrise-mod-api` and
`mekanism-inventory` (B8: `BasicInventorySlot`, `ContainerSlotType`, `SlotOverlay`,
`LastTransferDirection`) and `mekanism-api` (A1/A2: `AutomationType`, `ResourceContainer`,
`TransferError`, `serialization_constants`).

Method for the counts:

```sh
cd mekanism-src/src/main/java/mekanism/common/inventory && find container -name '*.java' | wc -l
find container -name '*.java' -exec cat {} + | wc -l
find access -name '*.java' -exec cat {} + | wc -l
cd crates/mekanism-menus && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. Where the port went

| Mekanism | Port |
|---|---|
| `MekanismContainer` (slot lists, quick move, windows, validity, recipe glue) | `container::MenuLayout`, `container::{add_player_inventory, add_armor_slots, InventoryOffsets}`, `quick_move::MenuSlots` |
| `sync/ISyncableData`, the 17 `Syncable*` classes, `trackedData`, `broadcastChanges` | `sync::{DirtyType, SyncValue, SyncableData, Syncable, SyncableEnum, SyncableRegistryId, PayloadSyncable, TrackedList, SyncUpdate, DataSlotUpdate}` |
| `sync/dynamic/SyncMapper` (the annotation scanner) | not ported: a Rust menu lists its values (`TrackedList::track`), so there is nothing to reflect over |
| `slot/InventoryContainerSlot`, `TransactionalSlot`, `ArmorSlot`, `MainInventorySlot`, `HotBarSlot`, `OffhandSlot`, `InventoryContainerResultSlot`, `IHasExtraData`, `ITransactionalSlot`, `ContainerSlotType`, `SlotOverlay` | `slot::{ContainerSlot, MenuSlot, PlayerSlot, PlayerSlotKind, ArmorSlot, PlayerInventory, OnTakeCheck}` |
| `slot/VirtualInventoryContainerSlot`, `VirtualCraftingOutputSlot`, `IVirtualSlot` | `virtual_slot::{VirtualSlot, CraftingWindow}` |
| `sync/../SelectedWindowData`, `IGUIWindow` | `selected_window::{WindowType, SelectedWindowData, SelectedWindows, WindowPosition}` |
| `type/MekanismContainerType`, `type/MekanismItemContainerType`, `type/BaseMekanismContainerType`, `ContainerProvider`, `TileContainerProvider`, `EntityContainerProvider`, `ItemContainerProvider` | `container_type::{ContainerTarget, ContainerTargetKind, ContainerType, OpeningError, ids}` |
| `tile/MekanismTileContainer`, `EmptyTileContainer`, `FactoryContainer`, `DigitalMinerConfigContainer`, `FormulaicAssemblicatorContainer` | `tile::{TileMenuOwner, TileMenu, TileMenuOptions, ArmorSideBar, build_tile_menu, factory_offsets, digital_miner_config_offsets, formulaic_assemblicator_offsets}` |
| `item/MekanismItemContainer`, `DictionaryContainer`, `PersonalStorageItemContainer`, `SeismicReaderContainer` | `item::{ItemMenuOwner, ItemMenu, build_item_menu, personal_storage_allows_swap, hand_tracking, has_tweakable_item}` |
| `entity/MekanismEntityContainer`, `entity/robit/*` | `entity::{EntityMenuOwner, EntityMenu, RobitMainMenu, build_entity_menu}` |
| `ModuleTweakerContainer` | `item::{module_tweaker_slots, MODULE_TWEAKER_DISPLAY_ONLY, TweakableItem}` |
| `RecipeCacheLookupMonitor`'s `recipesUsed`/`setRecipeUsed`/`awardUsedRecipesAndPopExperience`/`RECIPES_USED_CODEC`/`xpContainmentChanged` | `recipes_used::RecipesUsed` |
| `access/SideEffectFreeItemAccess` | `access::SideEffectFreeItemAccess` |
| `access/InOutSlotResourceItemAccess` | `access::{in_out_insert_target, InOutTarget, ResourceHandlerProbe}` |
| `MekanismContainer`'s live server half (the per-player selected window, `getTileEntity`) | `live::{OpenMenu, opened, closed, get, selected}` |

Not ported here, with where they belong:

| Java | Why | Owner |
|---|---|---|
| `tile/QIODashboardContainer`, `QIOItemViewerContainer` (897), `item/PortableQIODashboardContainer`, `item/QIOFrequencySelectItemContainer` | every one needs the QIO network, its bulk data packet and its search/sort state | E16 (and D5 for the screens) |
| `sync/SyncableFrequencyList`, `sync/SyncableStreamCodec.frequency` call sites | the frequency objects and their stream codecs are B3's, and their payloads need C5 | C5 with B3 |
| `item/FrequencyItemContainer`, `item/PortableTeleporterContainer` | they synchronise frequencies and a teleporter status; the frequency half is B3's and the status needs the teleporter tile (E18) | E18 |
| `SlotClickHandler`/`ISlotClickHandler`, `GuiComponents` | client widgets (dropdown and toggle enums) | D1/D3 |
| `IGUIWindow` | a client-side marker with no data | D4 |
| `package-info.java` (9 files) | `@NullMarked` | — |

## 2. Shape decisions, and why

- **A menu is data plus answers, not a class.** Sunrise has no menu class for a mod to override: a
  menu type is declared in `data/<mod>/sunrise/menu/<name>.json` (slots, player inventory, data
  slots) and each moment Java overrides is a hook (`menu_clicked`, `menu_quick_move`,
  `menu_slot_rules`, `menu_slot_changed`, `menu_slot_take`, `menu_button`, `menu_removed`,
  `menu_still_valid`, `menu_pick_all`, `menu_transfer`, `menu_links`). So `MekanismContainer`'s
  inheritance tree becomes
  - `container::MenuLayout` (the slot list, the selected windows, the pickup-all answer, the
    recipe containers),
  - `quick_move::MenuSlots` (vanilla menu order plus the five role lists `quickMoveStack` walks),
  - `tile`/`item`/`entity` builders that fill both, and
  - `tile::TileMenuOptions` for what `ContainerTypeDeferredRegister.ContainerBuilder` declares
    (`offset`, `armorSideBar`, `multiblock`).
- **Sync is an encoding, not a property type.** Java's `PacketUpdateContainer` carries a tagged
  union of property types. Sunrise's menu data is one `i32` per declared slot, so every value is
  encoded into slots: `int`/`short`/`byte`/`bool`/enum ordinal/registry id one slot, `float` its
  bits, `long` and `double` two, `BlockPos` four (presence flag, x, y, z), a stack's count one and a
  resource stack's amount two. A value that does not fit (an item stack, a resource stack's *type*,
  a byte array, a codec payload, a frequency list) is a `PayloadSyncable`: the tracker reports it
  and hands out its bytes, and the transport is C5's (gap row 2). The dirty scan is Java's: ask
  each entry, send the ones that moved, with `SIZE` for a stack whose count alone changed.
- **`TrackedList` numbers data slots by width.** Java's property index is the entry's position in
  the list. The port keeps that index (a payload is keyed by it) and adds the entry's first data
  slot, which advances by its width, because two entries cannot share an `i32` slot. The
  consequence for a menu: its declared `data_slots` must be at least `TrackedList::next_slot()`.
- **One reader answers both shapes.** `TrackedList::attach` gives the list the machine behind its own
  values, and the reader answers a `MenuValue`: the `MenuScalar` a data slot carries, or the value's
  `Wire` bytes when it is a payload (<code>mekanism-tile</code>'s `MenuPlan::track_machine` and
  `MenuPlan::track_payload_machine`, W41 and W45). A payload's getter therefore reads the machine
  like a scalar's does, and no family keeps a second cell for a wide value.
- **`SyncMapper` is gone.** Java scans its own classes for `@ContainerSync` fields and builds
  getters and setters reflectively. A Rust menu lists its values (`TrackedList::track`), which is
  what the scanner computes, with no reflection, no annotation and no per-holder cache.
- **Slots are one enum.** `ContainerSlot`, `VirtualSlot` and `PlayerSlot` are the three storage
  kinds a menu slot can be; `MenuSlot` answers the questions `quickMoveStack` and the hooks ask
  (position, type, overlay, existence, merge, place/pickup, limit, insert/extract/remove) over
  whichever it holds.
- **The player's inventory is a seam.** Sunrise's player inventory is reached through the host
  (`ItemPlace::PlayerSlot`), not an object a menu holds, so `slot::PlayerInventory` is what a menu's
  player slots read and write; the game-backed implementation is D4's wiring, and the tests use a
  plain one. Its `may_place`/`max_stack_size`/`may_pickup` take the slot, because vanilla's armour
  slot rules are per slot.
- **The opening context is a byte payload.** Sunrise opens a mod menu with `ModMenuOpen`, whose
  `extra` bytes the client reads in its screen factory (`menu_extra_data`). Java's three providers
  write a block position, an entity id or a hand first; `container_type::ContainerTarget` is that
  identity with a tag byte, so a menu type resolves what it opened on and refuses anything else.

## 3. Deviations from Java (all in `docs/gaps/port-b9.md` unless noted)

1. **Quick-move asks `mayPickup` itself.** Vanilla asks the clicked slot's pickup rule before
   `quickMoveStack`, and Java's `transferSuccess` then removes the moved amount. The port inserts
   first and removes after, exactly as Java does, but it re-checks the pickup rule *before*
   inserting: a slot that would refuse the removal afterwards would duplicate its stack. The
   behaviour is the same as vanilla's, the check is just in one more place.
2. **A wide value is reassembled on the client.** Java's `set(long)` receives the whole value in
   one property; a menu data slot carries half of it, so `TrackedList::apply_data_slot` re-encodes
   what it holds, replaces the arriving slot and applies the result. Two packets, any order, same
   value.
3. **`stop_tracking` never renumbers a data slot.** Java removes the entries from its list, which
   moves every later property index down while the client still has the old ones. The port removes
   the entries too but leaves the freed data slots unused, so a slot the client has seen keeps its
   meaning. (Property indices still shift, as in Java; only payloads are keyed by them.)
4. **Amounts and slots are `i64`/`i32` inside** (Mekanism's `long`/`int`) and clamp to `u32` only at
   the `mod_api` capability boundary, as B8 does.
5. **The armour-change enchantment is not read.** `ArmorSlot.mayPickup` refuses an item with
   `PREVENT_ARMOR_CHANGE` for a non-creative player; the mod API has no read for that enchantment
   effect, so the rule is `may_pickup` without it and a gap row asks for the read.
6. **`ItemStack.onCraftedBy` and recipe awarding are the caller's.** A result slot counts what left
   (`ContainerSlot::note_removed`/`check_take_achievements`) and a machine counts the recipes it ran
   (`recipes_used::RecipesUsed`); handing either to the player needs a server Host call that does
   not exist yet (gap rows 3 and 4).
7. **The opening payload is the port's own byte layout.** Java writes `BlockPos.STREAM_CODEC`
   (a packed long), a `VarInt` entity id or `InteractionHand.STREAM_CODEC`; Sunrise's opening bytes
   are the mod's own, so the port writes three `i32`s, a `VarInt` and a hand byte, behind a tag.

## 4. What the next packages receive

**For C3 (machine base).**

- `container::RecipeMenuHandler` is the menu-facing half of `IRecipeLookupHandler`: a machine
  answers `recipe_containers(0)` with its input and output slots, which marks them as recipe slots,
  and `recipe_book_type()`. `MenuLayout::recipe_containers` is what a recipe viewer's transfer asks.
- `tile::TileMenuOwner` is the part of `TileEntityMekanism` a menu reads: `has_gui`, `is_removed`,
  `is_block_loaded`, `has_inventory`, `supports_upgrades`, `upgrade_slots`, `inventory_slots` and
  the menu options. `tile::build_tile_menu` builds the slot list in Java's order (upgrade slots,
  the machine's, then the player's).
- `recipes_used::RecipesUsed` is the machine's whole `recipesUsed` half: `set_recipe_used`,
  `output_decreased`, `take_last_recipe`, `xp_containment_changed`, `recipes_to_award`, and
  `save`/`load` for the three NBT fields. Give the machine one and call it from the cached
  recipe's `on_finish`.
- `sync::TrackedList` is the menu's side of a machine's values: one entry per value the machine
  shows, registered once, `take_dirty()` per broadcast and `take_all()` when the menu opens.

**For C5 (packets).**

- `sync::PayloadSyncable` is the transport seam for values wider than an `i32`: an item stack, a
  resource stack's type plus amount, a byte array, a `StreamCodec` payload, a frequency list. The
  tracker already reports when one moved (`take_dirty().payloads`), keyed by the property index the
  Java packet named, and `apply_payload` takes the bytes back. **The transport is wired**
  (`mekanism:update_container`, package W39): `mekanism-network`'s `send_container_values` sends
  each payload as `PropertyData::ByteArray`, and the client handler writes it into
  [`client::MenuPayloads`](src/client.rs), keyed by the opening. `TrackedList::apply_payload` and
  `property::PropertyData::apply` are therefore no longer a production path (only their own tests
  call them): the client decodes the bytes as the type its call site names, not into a client-side
  tracked list.
- `sync::SyncUpdate::data` is `ClientboundContainerSetDataPacket`'s `(slot, value)` list: send it to
  the menu's owner with `MenuRef::set_data_slot` (`PlayerRef::container_menu` gives the menu).
- `container_type::ContainerTarget` is what the tile/entity/item opener writes into
  `ModMenuOpen::extra`, and `ContainerTarget::read` is what a screen factory decodes first.

**For D4 (screen base).**

- `MenuLayout::slots()` is the client's slot layout: `MenuSlot::position` for each slot, plus
  `slot_type`, `slot_overlay` and `is_container_slot` to pick the overlay and the empty-slot icon.
  A `MenuSlot::Virtual` slot starts hidden unless its window is the selected one (`exists`), which
  is `MenuScreenLayout`'s `None` entry.
- `selected_window::{SelectedWindowData, WindowType}` gives the window's id, its configuration key
  (`save_key`, e.g. `crafting0`) and whether it can be pinned; `SelectedWindows` keeps the client's
  own window and the server's per-player ones.
- `virtual_slot::VirtualSlot::position` moves with its window, which is what a dragged window needs.
- `slot::ArmorSlot::empty_texture` is the vanilla empty armour icon a menu's armour slot draws.

**For E16/E17/E19 (QIO, standalone tiles, Robit).**

- `virtual_slot::CraftingWindow` is the QIO crafting window's menu face: `can_view_recipe`,
  `perform_craft`, `perform_craft_into_inventory`. The slot's take/craft/shift-click policy is
  ported; the window is not.
- `entity::RobitMainMenu` keeps the skin list (`set_skins` puts the base skin first) and
  `skins_to_send` filters and sorts what the server sends.

## 5. Tests

Tests live next to the code they cover, with expected values from Mekanism's own rules and tables.

- `sync` (12): a `long` split high-then-low with the sign kept, `double`/`float`/`BlockPos` round
  trips (and a presence flag that is neither 0 nor 1 refused), `i8`/`i16` sign extension and the
  values a slot cannot carry, `SIZE` for a changed stack count, a tracked value dirtying once, an
  enum's ordinal and an unknown ordinal leaving the value alone, a registry id, the slot numbering
  by width (int 0, long 1, bool 3, `BlockPos` 4, next 8), a broadcast sending only what moved while
  the initial send sends everything, a wide value arriving one slot at a time, a payload taking a
  property index but no data slot (with Java's `Arrays.hashCode`), and a specific tracker's initial
  offsets and `stopTracking`.
- `quick_move` (9): Mekanism's order — a machine slot to the first empty hotbar slot, topping up a
  matching stack before an empty one, filling a partial machine slot first; a player slot into the
  machine; a refused machine stack to the armour slots then the hotbar (main slot) and to the
  armour slots then the main inventory (hotbar slot); an armour slot to the hotbar; a closed
  window's slot not being a target; and a locked slot moving nothing.
- `container`/`tile` (8): the slot order (two upgrade slots, the machine's, then 27 main and 9
  hotbar), the base offsets and the hotbar 58 below, the armour sidebar from the helmet down, an
  `IEmptyContainer` menu having no slots, the whole `stillValid` truth table, the factory offsets
  (95/105/85, 26 at ultimate), the digital miner's (58/172) and formulaic assemblicator's (8/148)
  offsets and a declared `offset(30, 64)`, and open/close telling the machine which player.
- `container_type` (6): each target round trip, a varint entity id in one and three bytes, both
  hands, a provider's own data after the target, a truncated or unknown opening refused rather than
  guessed, and a type only accepting the kind it opens on.
- `recipes_used` (7): counts per recipe and per operation batch, the generated-recipe id filter,
  the last recipe accumulating until the output decreases and its take, the NBT round trip of the
  three fields, a machine without an item output ignoring them, installing and losing XP containment
  (including the in-progress recipe carried into the map), and the award list in id order.
- `selected_window` (5): the save names and pinning flags, a crafting window's key carrying its
  index while a single window's does not, an out-of-range extra value becoming the first window,
  ordinals in declaration order, and the client window beside each player's.
- `live` (3): two openings of one window id are two entries (a window selected in one is not in the
  other, and closing one leaves the other), an entry carries the block the menu is of and goes on
  `closed`, and a menu with no block is still tracked.
- `entity` (2): the base skin first even though it is never sent, and the server's list filtered and
  sorted.
- `access` (5): the insert-target decision in both directions with an empty and a non-empty
  container, the side-effect-free access holding/giving back/refusing a different item, and an
  aborted transaction putting it back.

8. **The recipes-used map is sorted.** Java keeps `recipesUsed` in an
   `Object2IntOpenHashMap`, whose iteration order is unspecified; the port keeps a `BTreeMap` so
   the saved compound and a test are both deterministic. Every reader treats it as a set of
   `(id, count)` pairs, so nothing depends on the order beyond that.
