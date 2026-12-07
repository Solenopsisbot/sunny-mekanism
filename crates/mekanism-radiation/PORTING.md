# Porting ledger: package B4 (`mekanism-radiation`)

Mekanism's radiation system: `common/lib/radiation` (12 files, ~1,100 Java lines) and
`common/capabilities/radiation` (2 files), into `crates/mekanism-radiation`.

- Source: `mekanism-src`, branch `26.3`, mod version 10.8.0.
- Depends on committed port crates only: `mekanism-api` (A3 owns the `radiation` contracts),
  `mekanism-helpers` (A5: `IndexedCuboidMap`), `mekanism-config` (A4: the `radiation` section).
- Every file starts with Mekanism's MIT notice.

## File map

| Mekanism | Ported to | Notes |
|---|---|---|
| `lib/radiation/RadiationManager.java` | `src/manager.rs` (`RadiationManagerImpl`), `src/lib.rs` (`RadiationPackage`) | Java's static `@SubscribeEvent` methods become hook entry points the root mod forwards. |
| `lib/radiation/RadiationLevelData.java` | `src/level.rs` (`LevelRadiationData`) | `IndexedCuboidMap<RadiationSource>` from `mekanism-helpers`. |
| `lib/radiation/RadiationSource.java` | `src/level.rs` (`RadiationSourceData`) | Same `{pos, radiation}` save shape. |
| `lib/radiation/LevelAndMaxMagnitude.java` | `src/level.rs` (`LevelAndMaxMagnitude`) | |
| `lib/radiation/RadiationUtil.java` | `src/util.rs` | `computeExposure`, `getDecayTime`, `getRadiationResistance`. |
| `lib/radiation/RadiationScale.java` | `src/scale.rs` (`RadiationScale`) | Thresholds, colours, severity, Geiger sound IDs. |
| `lib/radiation/PlayerExposure.java` | `src/manager.rs` (`tick_living`), `src/exposure.rs` (`PreviousRadiationData`) | |
| `lib/radiation/capability/RadiationEntity.java` | `src/exposure.rs` (`RadiationEntityHandler`) | Implements A3's `radiation::capability::RadiationEntity`. |
| `lib/radiation/ClientRadiation.java` | `src/client.rs` (`ClientRadiation`) | State plus the particle draws; the packet belongs to the client package. |
| `lib/radiation/Meltdown.java` | `src/meltdown.rs` (`Meltdown`, `VoxelCuboid`) | Data model, timing and draws; see the gap on the blast calculator. |
| `lib/radiation/MeltdownLevelData.java` | `src/meltdown.rs` (`MeltdownLevelData`) | |
| `capabilities/radiation/item/RadiationShieldingHandler.java` | `src/util.rs` (`radiation_shielding_of`) | Mekanism's handler is a value holder; the API queries the capability and calls `radiation_shielding`. |
| `lib/radiation/package-info.java`, `capabilities/radiation/item/package-info.java` | — | Package docs only. |

## Constants and keys kept exactly

| Thing | Value | Where |
|---|---|---|
| Baseline level | `1e-7` Sv/h (100 nSv/h) | `mekanism_api::radiation::BASELINE_RADIATION` |
| Minimum magnitude | `1e-5` Sv/h (10 uSv/h) | `mekanism_api::radiation::MIN_RADIATION_MAGNITUDE` |
| Source decay rate | `0.9995` / step (`general.radiation.decay_rate.source`) | `mekanism-config::general` |
| Target decay rate | `0.9995` / step (`general.radiation.decay_rate.target`) | `mekanism-config::general` |
| Chunk check radius | `5` chunks, so `80` blocks of coverage | `level::configured_block_range` |
| Negative-effects minimum severity | `0.1` | `mekanism-config::general` |
| Decay chance | `nextInt(20) == 0`, from the manager's own generator | `RadiationManagerImpl::tick_pre` |
| Exposure chance | `nextInt(20) == 0`, from the level's generator | `RadiationManagerImpl::tick_living` |
| Dose from ambient | `level / 3600` Sv per second | `RadiationManagerImpl::tick_living` |
| Damage strength | `max(1, (float) log1p(dose))` | `RadiationManagerImpl::update_dose_effects` |
| Meltdown duration | `5 * 20` ticks, one roll per `10` ticks | `meltdown::MELTDOWN_DURATION`, `TICKS_PER_HALF_SECOND` |
| Attachments | `mekanism:radiation` (entity), `mekanism:radiation_data`, `mekanism:meltdown_data` (level) | `lib.rs`, `MELTDOWN_DATA_ATTACHMENT_ID` |
| Damage type | `mekanism:radiation` | `mekanism_api::radiation::RADIATION_DAMAGE_TYPE_ID` |
| Save keys | `radiation` (source list, dose, radioactivity), `pos`, `magnitude`, `value`, `min`, `max`, `chance`, `radius`, `inventory_id`, `age`, `exploded` | `mekanism_api::serialization_constants` |
| Geiger sounds | `mekanism:item.geiger_{slow,medium,elevated,fast}` | `scale.rs` |
| Scale names | `none`, `low`, `medium`, `elevated`, `high`, `extreme` | `scale.rs` |

## Untested against the game

Source tables live in the level attachments. Server mutations and named reads resolve the supplied
`LevelRef` directly. Borrowed reads of the level in place and of living dose use
`AttachmentKey::read`. See `docs/gaps/port-n52.md` for borrowed reads of a parked level.
The environmental reading used to suppress repeat packets is a transient player attachment.
The root mod connects its packet sender with `RadiationManagerImpl::set_reading_sender`.

- **A multi-source level is only exact to the last bit for one source.** `LevelRadiationData`
  iterates its `IndexedCuboidMap`, which is a hash map — as Mekanism's is — so two sources'
  contributions can be added in either order, and `f64` addition is not associative. Mekanism has
  the same property, so a reading with several sources is not bit-comparable with it; the tests pin
  single-source sums exactly and treat multi-source sums as a range.

## Tests

Run `cargo test -p mekanism-radiation`.

- `manager`: sources at the same coordinates in two dimensions, living dose attachments and re-sending a reading after logout.
- `level`: decay step counts (23,021 multiplications of 0.9995 take 1 Sv/h under 10 uSv/h),
  inverse-square exposure (including a neighbour source's contribution when reading one source's
  own block), joining sources at one position, chunk-scoped removal, save round trip and key names.
- `util`: exposure floor, `getDecayTime` against both rates, shielding sums and the 1.0 cap.
- `scale`: every threshold and colour boundary, the seven-decade severity scale, the sound per
  grade, the saved names.
- `exposure`: the readout's visible-digit change detector (all four branches of `compareTo`).
- `client`: the `nextInt(2)` gate, and a golden vector for a live tick — seed 4178 draws 2
  particles at fixed positions, computed from Java's `Random` rather than from this crate's code —
  plus that a safe reading leaves the level's stream untouched.
- `meltdown`: cube geometry and the guaranteed wall corner, the whole save shape, the meltdown
  list under `value`, UUID round trip.
- `nbt`: number conversions, block-position streams, missing lists.
- `lib`: the attachment IDs, the dose codec (clean entity saves nothing, dirty entity saves
  `{radiation: <double>}`), the sync codec.
