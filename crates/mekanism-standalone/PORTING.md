# Porting ledger: package E17 — standalone tiles and lasers

Upstream: `mekanism-src/src/main/java/mekanism/common/` — `tile` (root) and
`tile/laser` (Mekanism 10.8.0, branch `26.3`, commit `ae01d09a`). MIT, © 2017-2025 Aidan C. Brady.
Every Rust file starts with Mekanism's notice.

Package E17 of [../mekanism-map.md](../mekanism-map.md) §4, row "Standalone tiles + lasers":
`tile` root (1,784 Java lines) and `tile/laser` (1,101). The root also holds
`TileEntityTeleporter.java` (823) and `TileEntityQuantumEntangloporter.java` (339), whose travel is
package E18's ([../mekanism-map.md](../mekanism-map.md) §3.2, E18) and live in
`crates/mekanism-teleport`.
`TileEntityLogisticalSorter.java` (451) belongs to the transmitter/distribution packages (E6/E7)
and is not ported here.

**The teleporter and the quantum entangloporter are package E18's** (`crates/mekanism-teleport`),
merged on main after this crate's first commit. E17's early copies of their logic were deleted when
main was merged in; E18's `PORTING.md` §5 says what a shell keeps, and the shell is the core mod's
block/part/energy-slot/chunk-loader wiring, not a tile value in this crate.

Rust: `crates/mekanism-standalone`.

```sh
cd mekanism-src/src/main/java/mekanism/common
find tile -maxdepth 1 -name '*.java' | xargs wc -l | tail -1
find tile/laser -name '*.java' | xargs wc -l | tail -1
cd crates/mekanism-standalone && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. Where each class went

| Mekanism | Lines | Port | Note |
|---|---:|---|---|
| `tile/TileEntityBin.java` | 237 | `bin::BinTile`, `BinCounters`, `BinTick` | The tick's counters (`addTicks`/`removeTicks`/`delayTicks`), the "one stack per half second" push, the lock toggle and the client sync. The slot is B8's `BinInventorySlot`; the push is `BinTick::eject` (resource + amount) that the part ejects. The computer methods are the integration's (C3 §4.6) and are not ported. |
| `tile/TileEntityEnergyCube.java` | 205 | `energy_cube::{CubeSideState, side_state, side_states, energy_scale, redstone_level, EnergyCubeTileState}` | The container is B1's `EnergyCubeEnergyContainer` over `EnergyCubeTile`; the tile keeps the scale it sends and the model's per-face state from the side config. |
| `tile/TileEntityChemicalTank.java` | 273 | `chemical_tank::{GasMode, GAS_MODES, by_name, by_id, ordinal, next, previous, translation_key, dumping_amount, should_dump, read_dump_mode, write_dump_mode, ChemicalTankTileState}` | The dump modes are A6's `DumpMode` plus the enum facts Java carries; the tank is B2's `ChemicalTankChemicalTank`. |
| `tile/TileEntityFluidTank.java` | 432 | `fluid_tank::{ValveJournal, FluidTankState, to_emit, FluidTankTileState, fluid_scale}` | The valve journal, the light delay, the edit mode and the downward push cap. The tank is B2's `FluidTankFluidTank`. |
| `tile/TileEntityRadioactiveWasteBarrel.java` | 164 | `waste_barrel::{WasteBarrelState, WasteBarrelTick, chemical_scale, to_emit, WasteBarrelTileState}` | The decay counter (once per game tick, blacklist, `processTicks`), the stack's "above" seam and the downward push. The tank is B2's `StackedWasteBarrel`. |
| `tile/TileEntityChargepad.java` | 130 | `chargepad::{PadEntity, can_charge, charge_box, ChargeBudget, activation_sound}` | The entity predicate, the 0.4-tall box, the per-target energy budget and the two click pitches. The item charging itself is `EnergyUtils.charge` (A6) over B1's container; a robit is charged through its energy handler. |
| `tile/TileEntityIndustrialAlarm.java` | 29 | `industrial_alarm::{AlarmState, active_for, DEACTIVATION_DELAY}` | `delaySupplier = () -> 3`, active = powered, and the `setLevel` re-check folded into the same `on_power_change`. |
| `tile/TileEntityBoundingBlock.java` | 299 | `bounding_block::{BoundingBlockState, ProxiedShapeType, ShapeCache, proxy_shape, moved, intersection}` | The offset, the forwarded power, the comparator/upgrade proxy rules, the shape translation-and-clip and the five proxied shape types. Capability proxying is the machine's (`IBoundingBlock` seam, C3). |
| `tile/TileEntitySecurityDesk.java` | 145 | `security_desk::{DeskChange, toggle_override, set_security_mode, remove_trusted, add_trusted, should_close_menu}` | Every edit answers "dirty + broadcast" and, for a stricter mode or a removal, "re-check open menus". The security frequency is B3's `SecurityFrequency`; the two slots are B8's `SecurityInventorySlot`s and work through their own owner lookup. |
| `tile/TileEntityPersonalStorage.java` | 139 | `personal_storage::{can_interact, PersonalStorageKind, ChestLid, barrel_sound, blocked_from_above, persists_item_slots, SLOT_COUNT}` | The 54-slot menu's access rule, the opener counter's event, the barrel/chest sounds and stat, the chest lid and the chest's ceiling rule. Contents stay on the item (B8's `PersonalStorageManager`). |
| `tile/TileEntityPersonalBarrel.java` + `TileEntityPersonalChest.java` | 44 + 68 | `personal_storage` (the `PersonalStorageKind` facts) | The two subclasses only choose sounds, a stat, an open block state and a lid; each is a row of the enum. |
| `tile/TileEntityCardboardBox.java` | 41 | `cardboard_box::{remap_entries, writes_components, BLOCK_DATA}` | The two widened walks: the block data component in the remap list and the component map in the reduced tag. |
| `tile/TileEntityModificationStation.java` | 186 | `modification_station::{ModificationStationState, StationTick, ModuleTarget, BASE_TICKS_REQUIRED, removal_count}` | The ten-tick operation, the "install the whole slot" rule, the interruption reset, the saved counter and the all-or-one removal count. The module container is the gear package's; the station talks to it through `ModuleTarget`. |
| `tile/TileEntityPressureDisperser.java` | 12 | **Dropped** | An empty `TileEntityInternalMultiblock` subclass (E8's multiblocks); it adds nothing to port. |
| `tile/TileEntityTeleporter.java` | 823 | **E18's** (`crates/mekanism-teleport/src/teleporter`) | This crate briefly held a shell of the same rules; it was deleted when E18 merged (E18 `PORTING.md` §5). An earlier commit of this branch (`bc4ee66`) is the copy, not the port. |
| `tile/TileEntityQuantumEntangloporter.java` | 339 | **E18's** (`crates/mekanism-teleport/src/entangloporter`) | The same: the tile, its `InventoryFrequency`, the buffers and the proxies are E18's. |
| `tile/laser/TileEntityLaser.java` | 32 | `laser::{beam_ray, energy_scale, beam_box, EntityHit, entity_hit, damage_for, energy_for_damage, Digging, DigResult, LaserSettings}` + `laser/amplifier` | The laser's own body is "fire `energyPerTick`" (the part asks B1's `MachineEnergyContainer`) and its starting volume of 0.3; the beam arithmetic is shared. |
| `tile/laser/TileEntityLaserReceptor.java` | 25 | `laser::amplifier::receive_laser_energy` | A receptor inserts the beam's energy and never lets lasers dig. |
| `tile/laser/TileEntityBasicLaser.java` | 502 | `laser::{beam_ray, energy_scale, beam_box, entity_hit, Digging, LaserSettings}` | The ray, the scale, the entity box, the per-entity damage/shield/dissipation/refraction order, the digging progress, the block-break call and the saved `last_fired`. The clip, the hurt, the fire ticks and the break are host calls (see §3). |
| `tile/laser/TileEntityLaserAmplifier.java` | 330 | `laser::amplifier::{AmplifierState, RedstoneOutput, default_max_threshold, receive_laser_energy}` | The counter, the clamp to the thresholds, the threshold cross-clamping, the three redstone modes, the saved settings. |
| `tile/laser/TileEntityLaserTractorBeam.java` | 209 | `laser::tractor_beam::{TractorBeamState, ItemPickup, pickup, overflow_drop_pos}` | The 27-slot collection, the item pickup rules, the experience containment store and its saturation, the overflow drop position. |
| `package-info.java` (3 files) | 9 | **Dropped** | `@NullMarked`. |

## 2. Shape decisions

1. **A tile is a value plus the seams B1/B2/B8 left open.** B1's `EnergyCubeTile`, B2's
   `ChemicalTankTile`, `FluidTankTile` and `WasteBarrelTile` were written for exactly these tiles, so
   the crate implements them over a `tier::StorageTier` read from the live `TierConfig` and a
   `game_time` clock the part advances. No container is re-implemented.
2. **Ticks are functions of their inputs.** A tick that reads the world takes what it read as a
   parameter (`max_stack`, `below_needed`, `blacklisted`, `hardness`, `range`), so the rule is
   testable and the part owns the host. The `*State` values hold exactly the fields Java saves.
3. **The item-facing half is the part's.** `collectImplicitComponents`/`applyImplicitComponents`
   (the bin's lock, the tank's dump mode, the fluid tank's edit mode, the amplifier's four settings)
   need the item walk C4 could not port (`docs/gaps/port-c4.md`); the values' own `write`/`read` are
   here, so the part calls them from the block item when that walk lands.
4. **The computer integration is not ported.** `@ComputerMethod`/`@WrappingComputerMethod` are the
   computer mod's (C3 §4.6, R14 in `docs/gaps/triage-port-3.md`); the read-only facts they expose
   (`getCapacity`, `isLocked`, the tank accessors, the statuses) are the values' getters.
5. **The laser's damage is arithmetic, the world calls are the host's.** `entity_hit` is the whole
   per-entity body of `fireLaser` in Java's order (shield → dissipation → refraction → damage →
   energy spent), with `damage_dealt` a callback for what the entity actually lost. The beam's
   clip, the entity list, `entity_hurt`, the fire ticks and the block break are
   `LevelRef::clip`, `LevelRef` entity reads, `entity_hurt`, `entity_set_remaining_fire_ticks` and
   `level_destroy_block` (§3).

## 3. The world calls the parts make (all exist on main)

| Java | Port |
|---|---|
| `level.clip(ClipContext(from, to, Block.OUTLINE, Fluid.NONE, CollisionContext.empty()))` | `LevelRef::clip(level, from, to, ClipBlock::Outline, ClipFluid::None, CollisionContext::Empty)` |
| `entity.hurtServer(level, LASER.source(level), damage)` | `entity_hurt(entity, "mekanism:laser", damage, None, None)` |
| `entity.igniteForTicks(ticks)` | `entity_set_remaining_fire_ticks(entity, ticks)` |
| `WorldUtils.getDrops` + `level.addFreshEntity` | `level_drop_resources(level, pos, tool, breaker, collect)` / `level_destroy_block(...)` |
| `MekFakePlayer.setupFakePlayer`/`cleanupFakePlayer` | `fake_player(level, uuid, name)` |
| `level.playSound(null, x, y, z, sound, source, volume, pitch)` | `LevelRef::play_sound(level, ...)` with `entity_sound_source` where Java asks the entity |

## 4. Deviations from Java (each in `docs/gaps/port-e17.md`)

1. **The laser's shield pre-resolution has no API.** Java resolves what a raised `blocks_attacks`
   item stops (and its durability) before it damages, because the laser spends energy in proportion
   to the damage. `entity_hurt` only answers "accepted". The arithmetic is ported and takes
   `shield_blocked` as an input; the part computes it when the read exists (gap row 1).
3. **The barrel's "above" lookup is a seam the part fills.**
   There is no block-entity-by-position read that reaches a part (C4's chunk-loader row); the seams
   (`WasteBarrelTile::tank_above`, the destination lookup) take what the part resolves.
4. **`CustomName` and the item components are A9/C4's walks.** See §2.3.

## 5. Tests

82 tests (after E18 took the teleporter, entangloporter and frequency tests). Expected values are
Mekanism's own (its constants, its config defaults, the Java arithmetic), not
the Rust under test.

- `tier` (2): the five energy-cube/chemical-tank/fluid-tank tiers read `TierConfig`'s defaults
  (5,000/500, 64 buckets/1 bucket, 32 buckets/1 bucket, creative `i64::MAX`/`i32::MAX`); the five
  bin capacities (4,096 … 262,144, creative `i64::MAX`).
- `bin` (5): an empty bin pushes nothing; an inactive bin pushes nothing; a 4,096-item bin pushes
  64 and then waits ten ticks; 5 ender pearls push 5; locking reports only a change and a creative
  bin never locks.
- `energy_cube` (3): output faces are lit, input faces unlit, input/output lit; a face with no slot
  info is inactive and a state change is detected; the tier values.
- `chemical_tank` (5): the mode names and ordinals, `ByIdMap`'s ZERO fallback, the wrapping walk,
  the translation keys, the 160 mB/tick dump of the basic tank, the excess dump capped at the
  transfer rate and stopping at 85% of capacity, and the saved mode with `IDLE` defaults.
- `fluid_tank` (6): the valve shows a fluid for 20 ticks and asks for a packet when it clears; the
  edit mode saves and defaults to `BOTH`; filling arms a 1-tick light check, emptying 60; the light
  re-check; the client scale; the push cap.
- `waste_barrel` (6): the config defaults (1 mB every 100 ticks); 99 ticks of counting; the empty
  and blacklisted barrels; the scale; the saved counter.
- `chargepad` (5): the target predicate; the 0.4 box; three full budgets then a partial one then
  none; a refused target spends nothing; the 0.8/0.7 clicks.
- `industrial_alarm` (4): three-tick delay; the first switch-off writes at once and arms it; a
  quick re-power waits for the delay; an off lamp needs no write.
- `bounding_block` (5): the offset's main position; one power forward per change; the comparator
  only from a supporting main; the three-int offset save; the shape move-and-clip (an integer
  offset never overlaps, a shape that reaches past its cell keeps the inside part) and the cache.
- `security_desk` (5): the override toggles; public→private re-checks menus and private→public does
  not; removing a trusted player names them; a resolved name is needed to add; a menu without access
  closes.
- `personal_storage` (6): 54 slots; manual access always, automation only in public; sounds and
  stats; the barrel's facing sound; the lid's 0.1/tick; the ceiling rule and the stricter-mode check.
- `cardboard_box` (2): the block data is added once; only a box with block data syncs components.
- `modification_station` (5): install on the tenth tick; interruption resets; the container's room
  caps the install; the saved counter; all-or-one removal.
- `laser` (9): the ray's start and end; the scale and its 0.01 split threshold; the entity box's
  inflation axis; damage from energy; a hit's energy spent and ignition; shields and dissipation
  (including Java's negative remainder when a shield blocks more than the beam carried); refraction
  lowering the damage while the entity still spends what it lost; digging progress against
  hardness; the settings defaults.
- `laser::amplifier` (6): the mode facts; the counter's restart; the clamped firing and threshold
  cross-clamping; the three redstone modes; entity detection keeping the flag; the saved settings; a
  receptor's capacity.
- `laser::tractor_beam` (6): the experience store and saturation; the synced containment flag; the
  pop; the item pickup rules; the overflow position; the saved experience.

## 6. Verification

`cargo check -p mekanism-standalone && cargo test -p mekanism-standalone && cargo clippy -p
mekanism-standalone --all-targets -- -D warnings`, run in a clean Linux sandbox as one
job (`e17-verify7` on the tree merged with E18): 82 tests, clippy clean with `-D warnings`. No vanilla parity harness covers this crate: the behaviour is Mekanism's, not
vanilla's, so `tools/parity.py` was not run.

## 7. The part (package W19)

`src/part.rs` is the block entity part these tiles were written for: Java's ticks are "functions a
part calls" (§2.2), and this is the part. One `StandaloneTile` per block entity lives in the
entity's attachment map (`BlockEntityPartState`); `block_entity_on_load` builds it from
`TileEntity*`'s constructor inputs (kind, tier, level, position, the saved compound),
`block_entity_tick` runs it through package C3's `mekanism_tile::tick::run`, and
`block_entity_save_additional` writes the kind's own scalars. The tier's live config values come
from `tier::StorageTier`/`tier::BinTier`, and the containers are B1's and B2's over the seams in
§2.1 — created once per block entity and shared with the capability handler the core mod offers
(`EnergyCubeHandler`, `TankHandler`).

The core mod declares the blocks, the block entity types and those providers
(`crates/mekanism/src/standalone.rs`). What neither can reach is in `docs/gaps/port-w19.md`.
