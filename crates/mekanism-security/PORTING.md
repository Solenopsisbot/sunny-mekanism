# Porting ledger: package B3 — security and frequencies

Upstream: `mekanism-src`, branch `26.3`, mod version 10.8.0. MIT,
© 2017-2025 Aidan C. Brady. Every Rust file starts with Mekanism's notice.

Package B3 is `main/java/mekanism/common/lib/frequency/` (9 classes, 1,330 lines) and
`main/java/mekanism/common/lib/security/` (8 classes, 901 lines), plus the security half of the
network and client state it needs (`PacketSyncSecurity`, `MekanismClient`'s two security maps).
Lines are `wc -l`, licence header and imports included.

Crate: `crates/mekanism-security` (`mekanism_security`).

## Dependencies

| Crate | Why |
|---|---|
| `sunrise-mod-api` | every API type: `Host`/`ServerHost`, handles, capabilities, `Text`, payloads, `Wire` |
| `mekanism-api` | `security::{SecurityMode, OwnerObject, SecurityObject, SecurityUtils, Block/Entity/ItemSecurityUtils, more_restrictive}`, `Frequency` |
| `mekanism-components` | `data::{FrequencyIdentityData, SecurityModeName, FrequencyAware, FrequencyAwareComponent}` and its UUID codecs — Mekanism's `Frequency.FrequencyIdentity` and `IdentitySerializer` encodings already live there (package A9) |
| `mekanism-config` | `MekanismConfig::general()`'s `allow_protection` and `ops_bypass_restrictions` |
| `mekanism-helpers` | `collection::HashList` for `SecurityFrequency`'s trusted list |
| `mekanism-util` | `get_last_known_username`, `log_format`, `text::OwnerDisplay`, `item_access::player_hand_access` — Mekanism's own helpers from `common/util` (package A6), not re-implemented here |

The task named `mekanism-api`, `mekanism-helpers` and `mekanism-config`;
`mekanism-components` and `mekanism-util` were added because the frequency identity type and
those four helpers already exist there and copying them would be a second implementation of the
same behaviour.

## `lib/frequency` → `src/frequency/`

| Mekanism | Lines | Port |
|---|---:|---|
| `Frequency.java` | 181 | `frequency/mod.rs`: `FrequencyBase` (the shared fields, `hashCode`/`equals`/`getSyncHash`, the dirty flag, `getIdentity`) and the `Frequency` trait (the type's own data, `create`, `update`/`onDeactivate`/`tick`/`onRemove`, the per-type codec). `hashes.rs` holds `String#hashCode`, `UUID#hashCode` and `List#hashCode`, which the dirty check depends on |
| `FrequencyType.java` | 159 | `frequency/mod.rs`: `FrequencyType` (the non-generic registered kind: name, controller type, identity serializer, `needsTick`) and the generics on `FrequencyLookup`/`FrequencyController`/`FrequencyManager` |
| `FrequencyTypes.java` | 77 | `FrequencyType::{ALL, name, by_name, controller_type, identity_serializer, needs_tick}` — teleporter, inventory, security, qio with their exact names and metadata |
| `FrequencyController.java` | 148 | `frequency/controller.rs`: the public lookup plus per-owner private and trusted ones, `Type::supports`, `clear()` |
| `FrequencyControllerManager.java` | 68 | `frequency/manager.rs`: one controller per type in type-erased storage (Java's `IdentityHashMap<FrequencyType<?>, FrequencyController<?>>`), the tickable list, `serverLoad`/`reset`/`tick`, and the save pass |
| `FrequencyLookup.java` | 175 | `frequency/lookup.rs`: ordered key→frequency map, `remove`, `deactivate`, `validateAndUpdate`, `getOrCreateFrequency`, `addFrequency`, `tickSelf`, `MAX_FREQ_LENGTH`, `getId`; `store.rs` reads and writes the file |
| `IdentitySerializer.java` | 67 | `frequency/identity.rs`: `IdentitySerializer::{Name, Uuid}`, `FrequencyKey`, and `rewoned`; the two tag shapes themselves come from `mekanism-components` |
| `IColorableFrequency.java` | 9 | not re-declared: E18's `TeleporterFrequency` and E16's `QIOFrequency` implement colour themselves (`tile_entity`/`content` packages), as they do upstream |
| `IFrequencyHandler.java` | 37 | folded into `FrequencyManager`'s `frequency`/`lookup_for_identity`/`set_frequency_from_data`; the default methods' receiver is the tile component, which is C4's (see gaps) |
| `IFrequencyItem.java` | 25 | `frequency/item.rs`: `FrequencyItem` and `prune_invalid_trusted`, plus `frequency_component` (the kind → `mekanism:{teleporter,inventory,qio}_frequency` component) |
| `TileComponentFrequency.java` | 495 | **not ported** — it is a `tile/component` class (package C4) whose per-tile state (which types a tile tracks, its sync flags, its neighbour notify) has no home until C3/C4 exist. Its behaviour is available as `FrequencyManager::{lookup_for_identity, frequency, frequencies, set_frequency_from_data, deactivate}`. See gaps |

## `lib/security` → `src/security/`

| Mekanism | Lines | Port |
|---|---:|---|
| `SecurityUtils.java` | 230 | `security/mod.rs`: `SecurityUtils` implementing `mekanism_api::security::SecurityUtils` (`canAccess*`, `getSecurityMode`, `getEffectiveSecurityMode`, `displayNoAccess`), `SecurityData`, `getFinalData`, `isTrusted`, `getData`, and the mode steppers. Settings come from a `SecuritySource` (the world's frequencies, or a test's closure) |
| `SecurityFrequency.java` | 132 | `security/frequency.rs`: default mode, security desk override, `HashList`-ordered trusted players, the trusted username cache, `getSyncHash`, the `owner`/`security_mode`/`override`/`trusted` file shape |
| `SecurityData.java` | 19 | `security/mod.rs`: `SecurityData { mode, overridden }` and `DUMMY` |
| `ISecurityTile.java` | 62 | **not ported** — the default methods forward to `TileComponentSecurity`, which is C4's. See gaps |
| `BlockSecurityUtils.java` | 144 | `security/block.rs`: `BlockSecurityUtils` (block capabilities) and `securityChanged` (closes a menu that the new mode locks out) |
| `EntitySecurityUtils.java` | 78 | `security/entity.rs`: `EntitySecurityUtils` and `securityChanged` |
| `ItemSecurityUtils.java` | 119 | `security/item.rs`: `ItemSecurityUtils`, `addOwnerTooltip`/`addSecurityTooltip` (from the synced `mekanism:owner`/`mekanism:security` components), `tryClaimItem`, `claimOrOpenGui` with Mekanism's `GuiItemOpener` as a closure |
| `common/network/to_client/security/PacketSyncSecurity.java` | 51 | `security/sync.rs`: `SyncSecurity` (`mekanism:sync_security`, `Wire`), `register` (called from `Hooks::register`), `send_to_all`, `apply` |
| `client/MekanismClient`'s `clientSecurityMap`/`clientUUIDMap` | — | `security/sync.rs`: `client_security_data`, `client_username`, `clear` |
| `MekanismLang` entries used here | — | `security/lang.rs`: `NO_ACCESS`, `SECURITY`, `SECURITY_OVERRIDDEN`, `NOW_OWN` (package A7 owns the full table) |
| `MekanismPermissions.BYPASS_SECURITY` | — | `security::BYPASS_SECURITY_LEVEL` = 2, matching the permission's default level (Sunrise has numeric op levels only) |

## Storage and sync, as Sunrise shapes them

- **Lookup storage.** Java saves each lookup as `SavedData` under
  `data/mekanism/frequency/<type>/[<owner-uuid>/]<mode>`. Sunrise has no mod-facing
  `SavedData` yet (Sunrise #4793), so `store.rs` writes the same id as a JSON file under
  `world_dir/sunrise-mod-data/mekanism/`, the folder `docs/modding/src/how-to/mod-settings.md`
  gives a mod for world-scoped data; the save's copy, backup and deletion carry it. The body is
  Mekanism's `baseCodec` shape (`owner`, `freq_list`) and each entry keeps Mekanism's keys
  (`name`, `owner`, `security_mode`, `override`, `trusted`). JSON rather than NBT because the API
  hands a mod a folder but no NBT writer; NBT *values* are available, files are not.
- **Saving.** `FrequencyControllerManager` hands `SavedDataStorage` a dirty set; here
  `manager::save_dirty()` writes the dirty lookups and is meant for the mod's `world_save_start`
  listener (that hook exists on main and runs before the save writes anything).
- **Ticking.** `manager::tick(host, ticking_normally)` from `server_tick`, reaching only the
  types whose `FrequencyType::needs_tick` is true (QIO).
- **Security sync.** `PacketSyncSecurity` is `security/sync.rs`'s `mekanism:sync_security` typed
  payload, registered by `sync::register(registrar)`. C5 must not register it again.

## Tests

Unit tests sit with the code they cover, with expected values from Mekanism's own code:
`hashes.rs` pins Java's `String`/`UUID`/`List` hash values for Mekanism's own strings and UUIDs;
`mod.rs` pins `Frequency.hashCode`/`equals`/`getSyncHash` arithmetic and `FrequencyTypes`'
metadata; `lookup.rs` pins `getId`'s paths and `MAX_FREQ_LENGTH`; `store.rs` round-trips a
lookup through the world folder and keeps the siblings of a damaged entry;
`manager.rs` covers registration, selection, the trusted merge and the save/tick passes;
`security/frequency.rs` covers the trusted list and the file shape; `security/mod.rs` covers the
override, the access matrix and owner-only objects; `security/sync.rs` covers the payload and the
client caches.

`COUNT` is deliberately absent: counts go stale, the tests are the record.
