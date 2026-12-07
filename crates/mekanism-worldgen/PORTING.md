# Porting ledger: package E20 — worldgen and resources

Mekanism's `common/world` (1,450 Java lines) and `common/resource` (301 lines), plus the generated
worldgen data this package's types read. Java sources are under
`mekanism-src/src/main/java/mekanism/common/`; the API read is
`sunrise` (Sunrise `main` at `fba938df580`).

## File map

| Mekanism | Rust here | State |
|---|---|---|
| `resource/IResource.java` | `src/resource/mod.rs` (`IResource`, `ResourceItemProperties`) | ported as data |
| `resource/ResourceType.java` | `src/resource/mod.rs` (`ResourceType`) | ported |
| `resource/PrimaryResource.java` | `src/resource/mod.rs` (`PrimaryResource`) | ported |
| `resource/MiscResource.java` | `src/resource/mod.rs` (`MiscResource`) | ported |
| `resource/BlockResourceInfo.java` | `src/resource/mod.rs` (`BlockResourceInfo`) | ported, applies to `mod_api::BlockProperties` |
| `resource/ore/OreType.java` | `src/resource/ore.rs` (`OreType`, `OreResource`) | ported; the vein table itself is `mekanism_config::OreKind::base_configs` |
| `resource/ore/OreAnchor.java` | `mekanism_config::OreAnchor` (package A4 already ported it) | reused, not duplicated |
| `resource/ore/BaseOreConfig.java` | `mekanism_config::BaseOreConfig` (package A4) | reused |
| `resource/ore/OreBlockType.java` | — | not ported: two registration handles, which the registration package owns |
| `world/ConfigurableConstantInt.java` | `src/world/count.rs` (`ConfigurableConstantInt`) | ported; not registerable (#7569) |
| `world/ConfigurableUniformInt.java` | `src/world/count.rs` (`ConfigurableUniformInt`) | ported; not registerable (#7569) |
| `world/DisableableFeaturePlacement.java` | `src/world/placement.rs` | **registered** as `mekanism:disableable` |
| `world/height/ConfigurableHeightProvider.java` | `src/world/height.rs` | ported; not registerable (#7569) |
| `world/height/ConfigurableHeightRange.java`, `ConfigurableVerticalAnchor.java`, `HeightShape.java`, `AnchorType.java` | `mekanism_config::world` (package A4) | reused |
| `world/ResizableOreFeature.java` | `src/world/ore_feature.rs` | ported; not registerable (nested feature config) |
| `world/ResizableDiskFeature.java` | `src/world/disk_feature.rs` | ported; not registerable (nested feature config) |
| `world/QueuedRegenLevelData.java` | `src/world/retrogen.rs` (`RegenQueue`) | queue ported; no load/tick/placement hook to drive it |
| `world/GenHandler.java`, `world/RetrogenFeaturePlacer.java` | — | not ported: replays decoded placed features, which a mod cannot reach (gap) |

Mekanism's ore/salt configured features and placed features
(`src/datagen/generated/mekanism/data/mekanism/worldgen/`: 21 configured, 22 placed) are read by
the decoders above and are carried unchanged; see `docs/carry-over.md` in the port repository.

## RNG

Every draw is in Mekanism's order, on the stream the game lends:

- `mekanism:disableable` draws nothing (`PlacementFilter`).
- `ConfigurableConstantInt::sample` draws nothing; `ConfigurableUniformInt::sample` draws one
  `nextIntBetweenInclusive(min, max)`.
- `ConfigurableHeightProvider::sample` draws nothing for an empty range, one `nextIntBetweenInclusive`
  for a uniform shape, and two for a trapezoid — the wide side
  `(0, span - middle)` first, then `(0, middle)`, as `sampleTrapezoid` does.
- `ResizableOreFeature::place` draws `nextFloat` (direction), two `nextInt(3)` (the end points),
  one `nextDouble` per segment, then one `nextFloat` per candidate block whose target matched when
  the discard chance is strictly between 0 and 1 (`AbstractOreFeature.shouldSkipAirCheck`).
  `Mth.sin`/`Mth.cos` come from `mod_api::mth` (vanilla's quantized float sine table) and `Math.sin`/
  `Math.cos` from `mod_api::java_math` (HotSpot-exact), not from `std`, because the last bit decides
  which blocks a vein takes. The crate depends on `mod_api` only; `sunrise-core` is not a mod crate.
- `ResizableDiskFeature::place` draws the radius once, then one draw per block a non-constant state
  provider asks for.

## Tests

Unit tests in each module use values from Mekanism's code and data:

- `resource::tests` — the tints, the `has` matrix, the block table (hardness, resistance, map
  colour, light, instrument, push reaction) and the `MapColor` ids, cross-checked against the game's
  own export (cyan wool `5013401` is id 23, deepslate `6579300` is 59).
- `resource::ore::tests` — `OreType.java:22-45` row by row, the vein names the generated files use
  (`ore_osmium_upper`, `ore_osmium_upper_retrogen`), and the `ore_type` objects exactly as the JSON
  writes them.
- `world::count::tests`, `world::height::tests` — Java's `Random` sequences for seeds 12345, 999 and
  424242, computed by an independent implementation of `java.util.Random` and of Mekanism's
  `sampleTrapezoid`, and the placed-feature JSON snippets that select them.
- `world::placement::tests` — the shipped entry with and without `ore_type`, the ore/vein/regeneration
  switch matrix, that the origin passes through unchanged and that no draw happens, and that
  registration yields `mekanism:disableable`.
- `world::ore_feature::tests` — `shouldSkipAirCheck` against `java.util.Random(42).nextFloat()` =
  0.72756368, the heightmap choice per `retrogen`, and the draw count of both the gated and the
  full placement path against an explicitly written draw sequence.
- `world::disk_feature::tests` — the column and Y walk (`Cursor3D` order: x fastest, then z; top down
  to `bottom + 1`), the radius draw, and the salt JSON's decode.
- `world::retrogen::tests` — queue order and dedupe, the 16 ms budget, the `hasTime` gate.

## Gaps

Recorded in `docs/gaps/port-e20.md`: nested feature configs, worldgen int/height provider types
(Sunrise #7569), decoding a `BlockState`/`BlockPredicate` inside a feature config, and the three
retrogen moments.
