# Porting ledger: package F2a — the fission reactor

Upstream: `mekanism-src/src/generators/java/mekanism/generators` — `common/content/fission`,
`common/tile/fission`, and the fission half of `client/`. Mekanism 10.8.0, branch `26.3`, commit `ae01d09a`.
MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts with Mekanism's notice.

Package F2a of [../mekanism-map.md](../mekanism-map.md) §4. Builds on E8 (`crates/mekanism-multiblock`, the
framework), E9 (`crates/mekanism-multiblocks`, the shape: data + rules + cache + kind + tile state machines),
B1 (`mekanism-capabilities::merged::MergedTank`), B2 (`mekanism-containers`), B4 (`mekanism-radiation`) and
D5a (`mekanism-machine-screens::readout`).

Java counts:

```sh
cd mekanism-src/src/generators/java/mekanism/generators
find common/content/fission common/tile/fission -name '*.java' | xargs wc -l | tail -1
wc -l client/gui/GuiFissionReactor*.java client/gui/element/GuiFissionReactorTab.java client/render/RenderFissionReactor.java
```

## 1. What the Java pieces became

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `content/fission/FissionReactorMultiblockData` | 684 | **Ported** → `reactor::{FissionReactorMultiblockData, CachedFissionState, FormedAssembly}`, arithmetic in `math` | Four chemical halves (`MergedTank` for the coolant) plus one heat capacitor. `tick_server` is Java's `tick` split where the host is needed (`tick_contents` + `tick_world`), because two steps draw from the level's stream. |
| `content/fission/FissionReactorValidator` | 177 | **Ported** → `validator::FissionRules`, `reactor::FormedAssembly` | Java casts inner block entities; the port reads block states against `FissionBlocks` and walks sorted positions so a failure names one position every time. |
| `content/fission/FissionReactorCache` | 88 | **Ported** → `cache::{FissionReactorCache, NO_RATE_LIMIT_SET}` | The `-1` sentinel is kept, so a cache that never had a rate falls back to the configured default while a saved `0` stays `0`. |
| `MekanismGeneratorsMultiblocks.FISSION_REACTOR` | 40 | **Ported** → `kind::FissionKind`, `blocks::FISSION_REACTOR` | `mekanismgenerators:fission_reactor`; data, cache and validator factories. |
| `tile/fission/TileEntityFissionReactorCasing` | 130 | **Ported as a state machine** → `tiles::FissionCasingTile` | The sound flag, the burning edge, the two colour bands, the three-decimal boil efficiency and the reduced update tag. |
| `tile/fission/TileEntityFissionReactorPort` | 122 | **Ported as a state machine** → `tiles::FissionPortTile`, `output::port_output` over `mekanism_multiblocks::output::Outputs` | The three modes, which tanks each exposes, the sneak-right-click message, `persists` and the comparator. |
| `tile/fission/TileEntityFissionReactorLogicAdapter` | 292 | **Ported as a state machine** → `tiles::{FissionLogicAdapterTile, FissionReactorLogic, RedstoneStatus}` | The six modes, the three statuses, the per-mode status answer, the signal, the neighbour notification and the activation-on-power-change. |
| `tile/fission/TileEntityFission{Assembly,FuelAssembly,ControlRodAssembly}` | 141 | **Nothing to port** | All three are `TileEntityInternalMultiblock`; the only extra (`GLOWING` model data) is commented out in Java too. |
| `common/base/IReactorLogic{,Mode}` | 30 | **Ported** as the enum's `entry`/`description`/`color`/`render_item` | Two small interfaces; Rust enums carry them. |
| `client/gui/GuiFissionReactor` (137) + `element/GuiFissionReactorTab` (61) | 198 | **Ported** → `screens::{reactor, status_lines, REACTOR_SCREEN, ...}` | Frame, element list with Java's coordinates, and the five status lines. The tab's place and sprite are declared; the press is a callback. |
| `client/gui/GuiFissionReactorLogicAdapter` | 58 | **Ported** → `screens::{logic_adapter, logic_adapter_strings, LOGIC_ADAPTER_SCREEN, LogicPress}` | Frame, holder and the four 128×22 buttons; the two centred strings are returned for the screen to draw. |
| `client/render/RenderFissionReactor` | 136 | **Ported as state** → `render::{FissionRenderState, ContentsLayer}` | Box geometry (`ModelRenderer.getMaxY`), valve tubes, the assembly glow box and the light/colour/emission folds. The drawing is the tile's. |
| `block/attribute/AttributeStateFissionPortMode` | 73 | **Ported** → `blocks::{FissionPortMode, FissionBlock, FissionBlocks}` | The `mode` state property, its three names and its cycle. |
| `package-info.java` ×2 | 6 | **Dropped** | `@NullMarked`. |

## 2. Shape decisions, and why

- **A formed reactor's tick is split at the host, then again at the level.** E8's `MultiblockData::tick`
  takes no host, so (as in E9) the container half is an inherent
  `tick_server(host, level, tx, outputs)`. That in turn is `tick_contents(host, tx, outputs)` — Java's whole
  `try (Transaction)` block, the fuel, the coolant, the two valve emissions, the environment leak and the four
  gauge scales — plus `tick_world(host, level)` — `handleDamage` and `radiateEntities`, the two steps that
  draw from the level's own random stream and so cannot run without a level. The split is where Java's own
  transaction ends, and it is what makes the contents testable without a level.
- **The heat capacitor's ambient and the frame capacity are set on the first tick, not in `on_created`.**
  Java's `onCreated` calls `calculateAverageAmbientTemperature(world)` and
  `updateHeatAndCapacity(casingHeatCapacity * locations.size())`, both of which need a host and a
  transaction; E8's `on_created` has neither. E9's boiler made the same call. `on_created` still does the
  host-free half (`setVolume`'s capacities and the hot zone).
- **Volume-derived capacities are recomputed in `on_created`/`apply_volume`, not in a `setVolume` hook.**
  `MultiblockBase::set_shape` writes the volume field directly, so Java's virtual `setVolume` never runs; the
  data recomputes in `on_created` (server) and in `read_update_tag` (client, through `apply_volume`, which does
  not compare first because the base has already overwritten the field).
- **A cache's scalars travel through the data's `Pending<CachedFissionState>`.** `MultiblockCache::apply`
  takes `&dyn MultiblockData`, so the cache cannot assign the reactor's fields; it downcasts, clamps the rate
  to the reactor's own ceiling, and leaves the values in the data's slot, which
  `MultiblockData::tick` takes — force-disable first, so a forced-off reactor is never started. **Package E9's
  `TankCache::apply` sets a `Pending` on the *cache*, which the data never reads (`tank.rs:379` vs
  `tank.rs:305`); this package does not copy that, and the coordinator should be told.**
- **`redstone_level()` answers from a cached int.** The framework asks it host-free; the fuel tank's fill needs
  a capacity, so the tick that has a host stores it. The comparator formula is
  `ContainerType.CHEMICAL.getRedstoneSignalFromContainer`, spelled with
  `mekanism_components::lerp_discrete` because that method needs a `ResourceContainerType` instance the
  framework path has no reason to build.
- **The meltdown's explosion is package B4's, not this crate's.** `create_meltdown` hands a
  `mekanism_radiation::meltdown::Meltdown` to `RadiationPackage::create_meltdown`; B4's
  `level_tick_post` owns its ticks and calls `LevelRef::explode(host, …, ExplosionInteraction::Block, …)`
  (`crates/mekanism-radiation/src/meltdown.rs:394-410`), which is reachable from a level tick with a
  `&mut dyn ServerHost`. So a tile tick does not need the explode API here: what it cannot do is give the
  blast the multiblock id or a cuboid calculator, which is the gap below.
- **The reactor's own `meltdown_happened` is inherent and the framework's trait hook is left at its empty
  base.** Java's version needs the level and a transaction; the trait's takes neither. Because the meltdown's
  blast cannot carry the multiblock id (see the gaps file), `create_meltdown` also runs the reset in the tick
  the meltdown starts, rather than when the blast destroys the first casing block.
- **The ports are E9's `Outputs`, with `FissionPortMode` as its mode.** `output::port_output` builds one
  port's `Output` (the chemical handler beside it, `MODE_MATCHES` over the live block-state mode);
  `Outputs::emit_resource` does the even split, so this crate has no emit of its own.
- **The ids, the settings and the language keys are F1a's.** `FissionBlock::path` reads
  `mekanism_generators::ids`, the data, the cache and the kind hold an `Arc<GeneratorsConfig>` and read
  its `fission_reactor` and `meltdowns` keys at each use, as Java reads `MekanismGeneratorsConfig.generators.x`
  (so a value changed in-game is the one the next tick sees), and the text is `GeneratorsLang`'s. Only the
  live block keys arrive as a value (`FissionBlocks`), because a `BlockKey` exists once the core mod
  registers the block (`LATER(core)`).

## 3. The numbers, and where they are pinned

Each is asserted in `src/tests.rs` from Mekanism's formula or config default, never from the Rust:

- **Damage**: 1 200 K (`MIN_DAMAGE_TEMPERATURE`) and 1 800 K (`MAX_DAMAGE_TEMPERATURE`); growth
  `min(T, 1 800) / 12 000` per tick, repair `(1 200 - T) / 120 000`; a meltdown needs
  `damage >= 100 && T >= 1 200`, its roll is `nextDouble() < (damage / 100) · chance` and `chance` is 0.001.
- **Environment**: `(T - ambient) / (10 000 + 10 000 + 10) · heatCapacity`, reported as
  `max(transfer, 0)`.
- **Boil efficiency**: `min(1, (surfaceArea / assemblies) / surfaceAreaTarget (4))`; 0 with no assembly.
- **Burn**: ceiling `assemblies · burnPerAssembly (1)`; `toBurn = min(min(rateLimit, storedFuel), ceiling)`;
  heat `toBurn · energyPerFissionFuel (1 000 000)`; the leftover fraction is `storedFuel % 1`.
- **Capacities**: fuel and waste `assemblies · 8 000 mB`; coolant `volume · 100 000`; heated coolant
  `volume · 1 000 000`.
- **Coolant**: `heat = efficiency · (heat - 373.15 · capacity)`, `caseHeat = heat · conductivity` (0.5 for
  water), `rate = clamp(clampToInt(caseHeat / enthalpy), 0, stored)`, water's enthalpy `10 / 0.2 = 50`.
- **Comparator**: the fuel tank's fill through `lerp_discrete(proportion, 0, 15)`.
- **Radiation**: `nextInt() % 20 == 0`, `magnitude = lastBurnRate + waste / 3 600`, gated on
  `magnitude > baseline (1e-7)`; a meltdown releases the tanks' radioactivity times 50, resets damage to 75,
  zeroes both partials and sets the heat to `capacity · ambient`.
- **Renderer**: `max(0.02, height · (stage / (1 000 · height)) - 0.02)` with a gas taking every stage;
  insets 0.01 (coolant) and 0.02 (heated, `length - 0.03`); the assembly glow is a block tall times
  `height + 0.625`, `#76E0EC` at 0.6 alpha.

## 4. The tick cost

Per server tick of a formed reactor: one fuel transaction, one coolant transaction (each only when its tank
is non-empty), one environment `handle_heat`, one pass over the ports only when a tank is non-empty, four
scale reads and one radiation pass over the hot zone at most once a second. No step walks the volume; the
formation walk does, once, on a marked structure.

## 5. Left to later packages (deliberately)

| Not ported here | Why | Where it belongs |
|---|---|---|
| The block entities themselves (capability holders, slots, menus, block/item declarations, the ticker) | They are registration and B9's menus; this crate states the behaviour they hold | The mod crate, with F1a and D4 |
| The generators module's packets (`FISSION_ACTIVE`, `LOGIC_TYPE`, `TAB_MAIN`/`TAB_STATS`) | `GeneratorsGuiInteraction`/`ClickedGeneratorsTileButton` are F1a's | F1a + the tile |
| `GuiHeatTab`, `GuiWarningTab`, `GuiBigLight`, `GuiScrollBar` | D1 has no `TabKind` for the first two and D3b no element for the others | D1/D3b; the places are declared |
| The two scrolling strings on the logic adapter's panel | A screen's own `drawForegroundText` text is D4's | D4 |
| The formation sparkle, sounds and the client's item models | E10/E12 | E10/E12 |
| Computer-integration bindings (`activate`, `scram`, `setBurnRate`, `getStatus`, the tank wrappers) | F8 owns the computer hooks | F8 |
| Data components (`GeneratorsDataComponents.FISSION_LOGIC_TYPE`) on the block item | F1a's items | F1a |
