# Porting ledger: package C5 — the packets

Upstream: `mekanism-src/src/main/java/mekanism/common/network` (Mekanism 10.8.0,
branch `26.3`, commit `ae01d09a`). MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts with
Mekanism's notice.

Package C5 of [../mekanism-map.md](../mekanism-map.md) §4: `common/network`, 4,773 Java lines — the
two packet registrars, 38 client-to-server payloads, 18 server-to-client payloads, one configuration
payload, the container property values, `PacketUtils` and `BulkQIOData`. Rust lives in
`crates/mekanism-network`: 6,184 lines across 29 files, 25 tests.

Method for the counts:

```sh
cd mekanism-src/src/main/java/mekanism/common/network
find . -name '*.java' | xargs wc -l | tail -1
cd crates/mekanism-network && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. The shape, and why it is not Java's

Mekanism registers a NeoForge `CustomPacketPayload` per message, each with a `StreamCodec` over its
fields, and the handler is a method on the payload record. Sunrise registers **typed payloads** on
the same channel identifiers, where the body is the value's `Wire` encoding, and the handler is a
closure handed to the registrar (`docs/modding/src/how-to/client/networking.md`).

So this package is:

- one `#[derive(mod_api::Wire)]` value per payload, with Mekanism's fields in Mekanism's order
  (`src/to_server/*.rs`, `src/to_client/*.rs`);
- one `register` per Java sub-package, called from `to_server::register`/`to_client::register`,
  called from [`channel::register`](../crates/mekanism-network/src/channel.rs);
- one sending token per payload, kept in the module, so the package that sends it (a GUI, a
  transmitter's tick, a menu) reaches it through the generated `<payload>_channel()`.

`src/mapping.rs` is the width table: `VAR_INT`→`i32`, `STRING_UTF8`→`String`, `UUIDUtil`→`u128`,
`BlockPos`→`mod_api::BlockPos`, `idMapper`→a `u32` tag, a dispatch→a Wire enum. The body is Wire,
not `FriendlyByteBuf`, so a field's *bytes* differ from vanilla's while its value, order and width
class do not.

## 2. Where each Java file went

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `IMekanismPacket` | 8 | **Dropped** | It exists so every payload is a `CustomPacketPayload` with a `handle`; a typed payload's handler is the registrar's closure (`docs/modding/src/how-to/client/networking.md:305-322`). |
| `BasePacketHandler` | 62 | **Mapped** → [`channel`] | `PacketRegistrar.play/configuration` are `play_to_*_typed`/`configuration_to_*_typed`; `playInstanced` is a typed payload of `()` (`channel.rs`, `to_client::misc::show_mode_change`, `to_client::qio::kill_qio`). The version string is `channel::PAYLOAD_VERSION`. |
| `PacketHandler` | 185 | **Ported** → [`channel::PAYLOADS`] + each module's `register` | The registration table, in its order, with the two `instanced` payloads as unit payloads. |
| `PacketUtils` | 198 | **Ported** → [`utils`] | `LAST_USERNAME_LENGTH` is 38; `OPTIONAL_DOUBLE_STREAM_CODEC` is `Option<f64>`; `blockEntity(context, pos)` is [`utils::accessible_block_entity`] (the security check included) and its unchecked overload [`utils::block_entity`]; `hasPlayersTracking` and `sendToAllTracking` are [`utils::has_players_tracking`]/[`utils::send_to_all_tracking`]; the network broadcast is [`utils::send_to_network_range`] with `in_network_range` as its comparison. `read(...)`/`ejector(...)`/`config(...)`/`filterManager(...)` are not ported: they are Java-side helpers over the same host reads. |
| `MekClickType` | 19 | **Ported** → [`codec::MekClickType`] | Ordinal ids, `ByIdMap.WRAP`, and `left(holdingShift)`. |
| `to_client/container/property/PropertyType` | 104 | **Ported** → [`property::PropertyType`] + [`property::PropertyData`] | The 14 types are one Wire enum: the case index is the dispatch's type id, then the property index and the value. `create`'s annotation-based syncing is B9's `TrackedList`. |
| `to_client/container/property/*PropertyData` (13 files) + `resource/*` (4) | 26 each | **Ported** → the [`property::PropertyData`] variants | `ItemResource`/`FluidResource`/`ChemicalResource` travel as registry ids (`mapping.rs`); a `LargeResourceStack` as [`qio::LargeResourceStackWire`]. |
| `to_client/ToClient` payloads (18 files + 2 instanced) | — | **Ported** → `to_client::*` | See §4. |
| `to_server/ToServer` payloads (38 files) | — | **Ported** → `to_server::*` | See §4. |
| `to_client/qio/BulkQIOData` | 63 | **Ported** → [`qio::BulkQioData`] | Not a payload: a value the QIO viewer's opening packet carries, with `new`/`empty`/`to_wire`. |
| `to_client/configuration/SyncAllSecurityData` | 25 | **Not ported** | It is a NeoForge *configuration task* (`ICustomConfigurationTask`), not a payload: `docs/modding/src/how-to/client/networking.md:200-280`'s `ConfigurationTask` is the shape, and it belongs with the security package (B3) that owns the sync. It sends `PacketBatchSecurityUpdate` and finishes its task, both of which are `to_client::security`'s and the task API's. |
| `PacketTransporterStack`, `TransporterStack.STREAM_CODEC` | — | **Ported as a value** → [`transporter::TransporterStackWire`] | The class is E6's; the codec's seven fields are this package's, with `Path` and the item-and-count. |
| `package-info.java` (18 files) | 3 each | **Dropped** | `@NullMarked`. |

## 3. LATER notes

Every handler that needs an unported package says so in its doc comment, logs it through
[`utils::later`] and returns `Ok(())` after resolving what it can (the player, the level, the block
entity behind the same security check Java does). §4 lists them per payload.

The tile, menu and item half of this package is reached through [`to_server::misc::ServerActions`]:
`mekanism-network` sits below every machine, menu, gear and screen package, and several of them
depend on it, so a handler that needs a live tile, menu or item asks the package that owns it
(`mekanism::registration` installs the one implementation). Every gate Java applies before that call
is still here, and each `ServerActions` method's doc names the Java method it stands for.

A client-bound handler never waits on a crate that sits above this one: it calls the client sink
([`to_client::misc::ClientSink`]) that the mod's client half installs, so the network crate decides
and the client applies. `docs/gaps/port-w14.md` lists what each sink method still needs.

## 4. One row per payload

`Handler` says what the handler does today: **full** when it runs Java's body, **wire** when it
resolves the target and stops at a `LATER(<package>)` note.

### Client to server

| Payload | Java | Handler |
|---|---|---|
| `add_trusted` | `PacketAddTrusted` | **Gate here, owner acts**: `valid_username` (empty, `InputValidator.USERNAME`, 38) and the access check, then `ServerActions::add_trusted` (the desk, E17) |
| `use_dropper` | `PacketDropperUse` | **Gate here, most here**: `tankId >= 0`, then `ServerActions::dropper_tanks` and `handle_tank`'s `transfer_between` (Java's simulate-then-insert); a dump is the owner's world action |
| `edit_filter`, `new_filter` | `PacketEditFilter`, `PacketNewFilter` | **Full** once the tile's manager arrives: `filter_of`/`add_filter`/`edit_filter` over E21's `FilterManager`, reached through `ServerActions::filters` |
| `update_gear` | `PacketGearStateUpdate` | wire; LATER(the core mod's player state, E13) |
| `gui_interact` | `PacketGuiInteract` (56 interactions) | wire; LATER(C3, C4, E3b, E21, E16, E19) |
| `entity_gui_interact` | `PacketEntityGuiInteract` | wire; LATER(E19, E16) |
| `item_gui_interact` | `PacketItemGuiInteract` | wire; LATER(C1, E13) |
| `tile_gui_interact_item` | `PacketTileGuiInteractItem` | wire; LATER(E3b, E16) |
| `key` | `PacketKey` | wire; LATER(the core mod's key map) |
| `mode`, `mode_curios` | `PacketModeChange`, `PacketModeChangeCurios` | wire; LATER(C1, E13) and LATER(C1, the Curios integration) |
| `open_gui` | `PacketOpenGui` | wire; the owner's `ServerActions::open_gui` (the module tweaker's `hasTweakableItem` rule and its menu, B9/A9) |
| `portable_teleport` | `PacketPortableTeleporterTeleport` | wire; LATER(B3, E18, E19) — the sink `mekanism-teleport` registers (it depends on this crate) |
| `radial_mode` | `PacketRadialModeChange` | **Full** once the item's data arrives: `walk_radial_path` refuses an identifier that names no nested data (Java's warning and return), then `ServerActions::set_radial_mode` |
| `remove_module` | `PacketRemoveModule` | wire; the owner's `ServerActions::remove_module` (the modification station, C4/E19) |
| `remove_upgrade` | `PacketRemoveUpgrade` | **Full** once the component arrives: `ServerActions::upgrades` returns C4's `TileComponentUpgrade` and the handler runs `remove_upgrade` (the stack goes to the upgrade window's output slot, `TileComponentUpgrade.java:167-190`) |
| `transfer_recipe` | `PacketTransferMekanismRecipe` | **Replies always**, as Java's `finally` does; the placement is the owner's (B6's `PlaceMekanismRecipe` over B9's `RecipeContainers`) |
| `update_module` | `PacketUpdateModuleSettings` | `module_config_known` refuses a config the module does not declare (`ModuleConfigTarget`'s decode); the write is the owner's (A9/C1) |
| `window_select` | `PacketWindowSelect` | **Full** once the menu arrives: `select_window` writes B9's `SelectedWindows` and refuses a window the menu does not declare |
| `entity_button`, `item_button`, `tile_button` | `PacketEntityButtonPress`, `PacketItemButtonPress`, `PacketTileButtonPress` | `tile_button`'s `BACK_BUTTON` **opens the tile's own menu**, the rest through the owner; `item_button` **checks the one-item rule**, then the owner; `entity_button` wire; LATER(B9, C1, D1/D4) and LATER(E19) |
| `set_item_frequency`, `set_tile_frequency`, `set_frequency_color` | `PacketSetItemFrequency`, `PacketSetTileFrequency`, `PacketSetFrequencyColor` | wire; LATER(C1, A9, B3) and LATER(B3) |
| `robit_name`, `robit_skin` | `PacketRobitName`, `PacketRobitSkin` | the name is trimmed and content-checked here, then wire; LATER(E19) |
| `clear_qio`, `fill_qio`, `qio_place`, `qio_take`, `qio_shift_take` | the five QIO packets | wire; `fill_qio` **replies** with `recipe_transfer_result` when asked; LATER(E16, B9, B7) |
| `batch_configuration`, `eject_color`, `eject_configuration`, `input_color`, `side_data` | the five configuration-update packets | wire; LATER(C4) |

### Server to client

| Payload | Java | Handler |
|---|---|---|
| `batch_security` (configuration) | `PacketBatchSecurityUpdate` | **full**: `security::sync::replace` clears both client caches and inserts the payload's rows |
| `hit_block` | `PacketHitBlockEffect` | **full**: the client sink's `hit_block` runs vanilla's hit effect (the crumb; the mining sound is `docs/gaps/port-w14.md`) |
| `render_bolt` | `PacketLightningRender` | server half full; the client sink's `lightning_bolt` hands the bolt to the renderer's list, which is not ported yet (`docs/gaps/port-w14.md`) |
| `player_data` | `PacketPlayerData` | wire; LATER(the core mod's player state) |
| `portal_fx` | `PacketPortalFX` | **full**: the client sink's `portal_particles` draws the two bursts of 50 (`minecraft:portal` needs a key at the client's own registration) |
| `environmental_radiation` | `PacketEnvironmentalRadiationData` | **full**: `mekanism_radiation::client::set_environmental_radiation` writes the session store |
| `reset_client` | `PacketResetPlayerClient` | wire; LATER(the core mod's player state) |
| `sync_security` | `PacketSyncSecurity` | **full**, ported by B3 (`mekanism_security::security::sync`); this table names its channel |
| `show_mode_change`, `kill_qio` | the two instanced payloads | unit bodies; `kill_qio` closes the viewer through the client sink, `show_mode_change` still waits on the status overlay's notice |
| `update_container` | `PacketUpdateContainer` | **full**: the sender is `to_client::tile::send_container_values` (one `ByteArray` property per tracked payload, at the tracker's property index) and the handler writes each into `mekanism_menus::client`'s store for the opening, after the `MenuOpening` checks (`docs/gaps/port-w14.md`'s data-slot row is unrelated). Java's `windowId` (`short`) is the port's `MenuOpening` (window + generation); a window id comes round again and the token does not |
| `update_tile` | `PacketUpdateTile` | **a documented no-op**: the engine already sends and applies a mod block entity's update tag, so applying this one again would write the same data twice |
| `set_delta_movement` | `PacketSetDeltaMovement` | **full**: `EntityRef::set_delta_movement`'s client arm replaces the player's velocity, as `lerpMotion` does |
| `recipe_transfer_result` | `PacketRecipeTransferResult` | the client sink's `recipe_transfer_complete` finishes the viewer's transfer (`docs/gaps/port-w14.md` has the missing entry point) |
| `update_qio` | `PacketUpdateItemViewer` | **full for the model**: `BulkQioData::new` builds E16's viewer value (Java's `fromPacket`) and the client sink gives it to the open viewer |
| `network_scale`, `chemical_network`, `fluid_network`, `transporter_batch`, `transporter_sync` | the five transmitter packets | server half full; the client sink's five methods store them on the client's copy of the network and the transporter (`docs/gaps/port-w14.md`: `mekanism-transmitters` has no client registry yet) |

## 5. Shape decisions, and why

- **One crate, one table.** The channels live in `channel::PAYLOADS` rather than in each module's
  registration, because the table is what a reader (and the test) compares against
  `PacketHandler.java:102-184`. Registration still happens per module, in Java's order.
- **A token per payload.** `payload_token!` gives each module a `OnceLock` of its token plus a
  `<payload>_channel()` accessor, so the package that sends a payload (a GUI in D, a menu in B9, a
  transmitter in E10) reaches it without knowing where it was registered.
- **Handlers resolve, then stop.** Every handler makes Java's two opening moves — the player, the
  host, the level and the block entity behind `IBlockSecurityUtils.canAccess` — and then a
  `LATER(<package>)` note, because the machinery it would touch does not exist yet. Resolving first
  keeps the security-relevant half ported, and the note names exactly what to add. A handler whose
  logic *is* here (the username gate, the dropper transfer, the radial path walk, the filter
  conversion, the selected window) runs it; the rest asks `ServerActions`, whose methods are the
  Java calls they stand for.
- **A filter's wire form is the dispatch with the type's fields inline.** Java's per-type
  `StreamCodec`s write `enabled` and then their own fields with no framing
  (`BaseFilter.java:38-44`, `miner/MinerItemStackFilter.java:24-31`), so `filter::FilterValue` is one
  Wire enum whose case index is the `FilterType` id: the same fields in the same order.
- **Unit payloads for `playInstanced`.** `StreamCodec.unit(payload)` has an empty body, which a
  typed payload of `()` is exactly.
- **The deviations are named.** `mapping.rs` lists what became a name instead of a numeric registry
  id (holders, recipe keys, item and fluid resources, filter items) and why; nothing else changes a
  field's order or width.

## 6. What the tests pin

- Every channel in `PAYLOADS`, once, in its direction, inside Mekanism's id space.
- Every payload type round-trips (`src/tests.rs`), plus every `PropertyType` case and every
  `ByIdMap` enum.
- The byte layout, written out by hand from the Java, for: a property (`property.rs`), a transporter
  stack and its item (`transporter.rs`), a resource stack (`qio.rs`), a lightning bolt
  (`to_client::misc`), a window selection (`to_server::misc`), and three filters of different
  families (`filter.rs`).

## 7. What D1/D4 (the screens) get from here

A screen never builds a payload; it sends a token. Every client-to-server payload this package
registers has a `<payload>_channel()` accessor next to its type, so a screen's button handler is:

```rust,ignore
if let Some(channel) = mekanism_network::to_server::configuration::side_data_channel() {
    let _ = channel.send(host, &SideData { pos, click_type, input_side, transmission });
}
```

What D1/D4 need to know, payload by payload:

- **Side configuration** (`batch_configuration`, `eject_color`, `eject_configuration`,
  `input_color`, `side_data`): `MekClickType::left(holding_shift)` is the click type a left click
  sends; `RelativeSide` and `TransmissionType`/`DataType` are `mekanism-api`'s and
  `mekanism-components`' own types, and `DataType`'s case order is the side tab's cycle order.
- **Machine buttons** (`gui_interact`): one payload covers all 56 interactions, so a screen passes
  [`to_server::gui::GuiInteraction`] and the `extra` argument its Java screen passed: a filter
  index (move/delete/toggle), a mode id, a radius, a threshold, or a packed chunk-load index
  (`extra / MAX_LOAD_DIAMETER`, `extra % MAX_LOAD_DIAMETER` for the stabilizer).
- **Windows** (`window_select`): a screen sends the window it opened, `None` for "no window"; the
  server keeps it in B9's `MenuLayout`. The `extra_data` byte is the window's own index (which QIO
  crafting window), so `SelectedWindowData::new` is the constructor a screen uses.
- **Tracked values arrive as `update_container`**: the screen reads `PropertyData` per property
  index, and `PropertyData::apply` is the write into B9's `TrackedList` where a sink exists. Do not
  build a second cache: a value the menu tracks as a payload entry belongs to the tracked list.
- **Screens behind no payload**: `open_gui` exists for the one menu with no block or item
  (`MODULE_TWEAKER`), and the back/tab buttons (`tile_button`, `item_button`, `entity_button`) ask
  the server to open another window rather than switching screens locally.
- **Client-only payloads** (`hit_block`, `render_bolt`, `portal_fx`, `set_delta_movement`,
  `show_mode_change`): these are the server telling a client to show something. A screen never sends
  them; a renderer or an effect does what its handler will do once the client sinks exist
  (`docs/gaps/port-c5.md`).

## 8. What E16 (QIO) gets from here

- **The viewer's contents**: `update_qio` carries `Vec<(UUIDItemResourceWire, i64)>` — the UUID a
  frequency keys an item by and its count — plus `count_capacity` and `type_capacity`. The two
  capacities are `VAR_LONG`/`VAR_INT` because they are a `long` count and an `int` type count.
- **The opening packet's bulk data**: `qio::BulkQioData` is `BulkQIOData.encodeToPacket`/
  `fromPacket` as a value (`inventory`, `count_capacity`, `type_capacity`, `total_items`), and it is
  not itself a payload: the container's open data carries it. `BulkQioData::new` sums the counts the
  way `fromPacket` does.
- **Item types on the wire**: a QIO item is an `Identifier` (`UUIDItemResourceWire.item`), because
  the port's `ItemResource` is process-local; convert with `ItemsHost::item_key` /
  `KeysHost::item_key_id` inside the handler, where the host exists.
- **The five client-to-server payloads**: `qio_take`/`qio_shift_take` name the QIO entry by its UUID
  and a count; `qio_place` a count; `fill_qio` a recipe id and the per-target-slot sources, whose
  counts are only on the wire when `transfer_multiple` is set (Java's own compaction, kept
  exactly); `clear_qio` a window index and where the contents go.
- **The two notices**: `kill_qio` (an empty-body payload) closes a viewer whose frequency vanished,
  and `recipe_transfer_result` is the answer `fill_qio` asks for when `transfer_id != -1`; the
  handler sends it, so E16 only has to decide `successful`.
- **Crafting-window state is not here**: which window a player has open is `window_select` (B9's
  selected window), and the crafting fill itself is `QIOServerCraftingTransferHandler`, E16's.
