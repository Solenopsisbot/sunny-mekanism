# Porting ledger: package E22 — commands, advancements, tags, service

Upstream: `mekanism-src/src/main/java/mekanism/common/` — `command` (with
`command/builders`), `advancements` (with `advancements/triggers`), `tags`, `service` (Mekanism
10.8.0, branch `26.3`, commit `ae01d09a`). MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts
with Mekanism's notice.

Package E22 of [../docs/mekanism-map.md](../docs/mekanism-map.md) §4. Java: 21 files, 2,374 lines.
Rust: `crates/mekanism-commands`, 3,702 lines, 21 tests; `./e22-verify8` ran `cargo check`,
`cargo test` and `cargo clippy --all-targets -- -D warnings` green in the sandbox.

Method for the counts:

```sh
cd mekanism-src/src/main/java/mekanism/common
find command advancements tags service -name '*.java' | xargs wc -l | tail -1
cd crates/mekanism-commands && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. Where the port went

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `command/CommandMek.java` | 154 | **Ported** → `command/mek.rs` | The root `mek` has no executor in Java and none here: registering the children is what makes the root appear. `debug` reads and writes `mekanism_api::debug`; `testrules` sets the nine game rules, moves the clock to `minecraft:noon` and clears the weather; `tp`/`tpop` keep Java's per-UUID stack of block positions and teleport with the player's own rotation. |
| `command/ChunkCommand.java` | 212 | **Ported, events as public functions** → `command/chunk.rs` | Java subscribes to `ChunkEvent.Load`/`Unload` and `ChunkTicketLevelUpdatedEvent`; the mod API has the same three hooks, so `chunk_load`, `chunk_unload` and `chunk_ticket_level_updated` are public and the mod's `Hooks` forwards them. `flush` is registered and reports that the API has no `ServerChunkCache.tick` (`docs/gaps/port-e22.md`). |
| `command/ForceRetrogenCommand.java` | 79 | **Partly ported** → `command/retrogen.rs` | The config gate, the column arguments, the world-bounds check and the chunk range are ported and tested; queueing waits for E20 to hand a level's `RegenQueue` out. |
| `command/GiveGearCommand.java` | 126 | **Tree only** → `command/givegear.rs` | The two usages, their permission levels and their feedback keys are registered; `createPrototypes` needs E15's supported-module data maps and the inventory/item-entity writes (`docs/gaps/port-e22.md`). |
| `command/RadiationCommand.java` | 261 | **Ported** → `command/radiation.rs` | `RadiationManager.get()` becomes `CommandServices::radiation`, the manager `RadiationPackage::register` returns; a build without it registers no radiation usage. Magnitudes are checked against `(0, 10_000]` because the API has no bounded `number` kind (gap row). The `CommandResponseTracker` feedback is Java's: one line naming the entity when exactly one was touched, the multiple form otherwise. |
| `command/builders/BuildCommand.java` | 125 | **Ported** → `command/build.rs` | `build remove` is the flood fill over the six faces, stopping at the first block whose state id is not under `mekanism`, writing the fluid's legacy block with `UPDATE_ALL \| UPDATE_SUPPRESS_DROPS \| SKIP_BLOCK_ENTITY_SIDE_EFFECTS` (vanilla's `Clearable.clearContent` is that last flag). The five structures' usages and `empty` variants are registered; their bodies need E9 (gap row). |
| `command/builders/Builders.java` | 140 | **Deferred to E9** | `BoilerBuilder`, `TankBuilder`, `MatrixBuilder`, `EvaporationBuilder` and `SPSBuilder` place `MekanismBlocks` states at the sizes `CuboidStructureValidator`/`EvaporationMultiblockData` give; both are the multiblock package's. `STRUCTURES` keeps the names and `MekanismLang` entries. |
| `command/builders/StructureBuilder.java` | 160 | **Deferred to E9** | The frame/wall/interior geometry belongs to the structure builders above. |
| `advancements/MekanismAdvancement.java` | 43 | **Ported** → `advancements::MekanismAdvancement` | `name`, `parent`, and `title`/`description` as the language keys `Identifier.toLanguageKey("advancements", …)` makes. |
| `advancements/MekanismAdvancements.java` | 138 | **Ported** → `advancements::MekanismAdvancements` | All 98 statics, in declaration order, with their parents as `&'static` references; `ALL` lists them. |
| `advancements/MekanismCriteriaTriggers.java` | 52 | **Mapped** → `advancements::triggers::Trigger` | Java registers a `CriterionTrigger` per id; Sunrise binds criteria by the id an advancement file names, so the twelve ids are values and no registration exists. |
| `advancements/triggers/AlloyUpgradeTrigger.java` | 36 | **Ported** → `triggers::AlwaysTrue` | `ConstantPredicates.alwaysTrue()`. |
| `advancements/triggers/BlockLaserTrigger.java` | 36 | **Ported** → `triggers::AlwaysTrue` | Same. |
| `advancements/triggers/UnboxCardboardBoxTrigger.java` | 36 | **Ported** → `triggers::AlwaysTrue` | Same. |
| `advancements/triggers/ViewVibrationsTrigger.java` | 36 | **Ported** → `triggers::AlwaysTrue` | Same. |
| `advancements/triggers/ConfigurationCardTrigger.java` | 40 | **Ported** → `triggers::ConfigurationCard` | `copy` is the field the trigger passes and the criterion's `copy` the one it tests. |
| `advancements/triggers/ChangeRobitSkinTrigger.java` | 43 | **Ported** → `triggers::ChangeRobitSkin` | An absent `skin` matches any skin. |
| `advancements/triggers/MekanismDamageTrigger.java` | 53 | **Ported** → `triggers::MekanismDamage` | `damage` must match; `killed` additionally needs the player to have died (Java's `isDeadOrDying() \|\| hardcoreTotem`, passed in as `died`). |
| `advancements/triggers/SPSExperimentTrigger.java` | 44 | **Ported** → `triggers::SpsExperiment` | `type` is vanilla's `EntityTypePredicate`: an id, a `#tag` or a list. A criterion test gets no host, so the caller passes the experimented type's tags (`SpsExperiment::tags_of`, a `Tags::registry_tag_names` scan); gap row for a `CriterionContext` entity-type test. |
| `advancements/triggers/UseGaugeDropperTrigger.java` | 52 | **Ported** → `triggers::{UseGaugeDropper, UseDropperAction}` | `any` matches every use. |
| `advancements/triggers/UseTierInstallerTrigger.java` | 60 | **Ported** → `triggers::{UseTierInstaller, TierUsed}` | `any` matches every tier; the others compare `BaseTier`. |
| `tags/MekanismTags.java` | 375 | **Ported** → `tags` | `BlockItems` is one id filed in both registries (`BlockItemTag`, resolved with `.block(tags)` / `.item(tags)`), the built maps (`ORES`, `PROCESSED_RESOURCE_BLOCKS`, `TIERED_FACTORIES`, `FACTORY_SUPPORTED`, `PROCESSED_RESOURCES`) are functions, and every other group is a `TagId` typed to its registry. Data component and upgrade tags use local marker types until those registries have keys (gap row). |
| `service/MekanismAccess.java` | 70 | **Ported as its shape** → `service::MekanismAccess` | No `ServiceLoader`: the object is a value the mod keeps, `set_loaded(Integration::Jei/Emi)` is what a ported integration would call, and the four ingredient creators answer `AccessError::Unported` until B7 lands. |
| `package-info.java` (4 files) | 9 | **Dropped** | `@NullMarked`. |

## 2. Wiring the coordinator owns

- `crates/mekanism/src/lib.rs`'s `register_commands` calls
  `mekanism_commands::register(host, event, &services)` with
  `CommandServices { radiation: Some(radiation manager) }`, and `server_stopped` calls
  `mekanism_commands::server_stopped()` (empties the chunk watches and the `/mek tp` stacks).
- The mod's `Hooks::chunk_load`, `chunk_unload` and `chunk_ticket_level_updated` forward to
  `mekanism_commands::command::chunk::{chunk_load, chunk_unload, chunk_ticket_level_updated}`.

## 3. Findings

1. **The permission nodes are already E22's neighbour**: `crates/mekanism`'s
   `MekanismPermissions` carries all 26 nodes with their fallback levels. Every operator usage
   here is `PermissionLevel::Gamemasters` and only the root is level 0, so `command::mek::OP_LEVEL`
   is the one constant the tree needs; the crate cannot depend on the mod crate to import the
   table.
2. **`number` has no bounds**, so `/mek radiation`'s `DoubleArgumentType.doubleArg(Double.MIN_VALUE,
   10_000)` is enforced in the executor, with vanilla's `argument.double.low`/`big` keys. The
   validation belongs in the API (`docs/gaps/port-e22.md`).
3. **A criterion test cannot read tags**, because it gets no host; the SPS experiment trigger is the
   only one that needs it, and it precomputes the experimented type's tags at the call site. This is
   the one trigger whose port does work at the firing site that Java does inside the trigger.
