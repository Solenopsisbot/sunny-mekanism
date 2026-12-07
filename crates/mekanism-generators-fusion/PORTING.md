# Porting ledger: package F2b — the fusion reactor

Upstream: `mekanism-src/src/generators/java/mekanism/generators/` —
`common/content/fusion`, `common/tile/fusion`, `common/block/fusion`, and the fusion screens and
renderer under `client/`. Mekanism 10.8.0, branch `26.3`, commit `ae01d09a`. MIT, © 2017-2025
Aidan C. Brady. Every Rust file starts with Mekanism's notice.

Package F2b of [../docs/mekanism-map.md](../docs/mekanism-map.md) §4. Needs E8 (the framework),
E9 (the multiblock shape) and B2 (the containers). Depends on no generator crate: the ids, the
config, the payloads and the data components are package F1a's, taken here as parameters.

Java counts:

```sh
cd mekanism-src/src/generators/java/mekanism/generators
find . -path '*fusion*' -name '*.java' | xargs wc -l | tail -1   # 1 336
wc -l client/gui/GuiFusionReactor*.java client/gui/element/GuiFusionReactorTab.java \
      client/render/RenderFusionReactor.java                     # 561
```

## 1. What the Java pieces became

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `content/fusion/FusionReactorMultiblockData` | 595 | **Ported** → `data::FusionReactorMultiblockData`, its maths in `math` | Six containers (three fuel tanks, water, steam, energy), one heat capacitor, one Hohlraum slot. `tick_server` is Java's `tick` in Java's order; every formula lives in `math` as a free function so it can be checked against Mekanism's own. |
| `content/fusion/FusionReactorValidator` | 82 | **Ported** → `blocks::FusionRules` | The 5×5×5 toroid (`ALLOWED_GRID`), the 72-block precheck tolerance, the top-face-centre controller rule and the two failures it raises. |
| `content/fusion/FusionReactorCache` | 69 | **Ported** → `cache::{FusionCache, FusionScalars, FusionPending}` | Max/max/`|=` merge, the `-1` sentinels, and the three keys it saves. |
| `tile/fusion/TileEntityFusionReactorBlock` | 63 | **Ported as behaviour** → `tile::injection_rate_from_packet` | The packet path (`Math.clamp(rate - rate % 2, 0, 98)`) and the container-sync tag table. The block entity is the mod crate's. |
| `tile/fusion/TileEntityFusionReactorController` | 42 | **Ported as behaviour** → `tile::FusionController` | `is_active` (formed), `can_play_sound` (formed and burning), `can_be_master`, `persists`. |
| `tile/fusion/TileEntityFusionReactorPort` | 126 | **Ported as behaviour** → `tile::{PortMode, FusionPort}` | Input/output mode, the sneak-click overlay line, which containers the port exposes per mode, the comparator level, the heat capacitor. |
| `tile/fusion/TileEntityFusionReactorLogicAdapter` | 244 | **Ported as behaviour** → `tile::{FusionReactorLogic, LogicAdapter}` | The four modes and their checks, the cooling flag, the ordinals/names/colours, `redstone_level(side)`. |
| `tile/fusion/TileEntityLaserFocusMatrix` | 49 | **Ported** → `tile::LaserFocusMatrix` | `receive_laser_energy`, the creative ignition at 10× ignition, `can_lasers_dig`. |
| `block/fusion/BlockLaserFocusMatrix` | 57 | **Ported as facts** → `blocks::LaserFocusMatrix` | Glass sound, 3.5/4.8, no occlusion, full-brightness shade, skylight down, empty visual shape, face hiding against reactor glass. The declaration is package F1a's. |
| `client/gui/GuiFusionReactor{Controller,Info,Fuel,Heat,Stats,LogicAdapter}` | 410 | **Ported** → `screen::{controller_screen, fuel_screen, heat_screen, stats_screen, logic_adapter_screen}` | Every element at Java's coordinates, the two text lines of the fuel tab and the twelve of the stats tab, the injection-rate field and the four logic rows. |
| `client/gui/element/GuiFusionReactorTab` | 71 | **Ported** → `screen::{FusionTabKind, FusionTab}` | The three tabs at `(-26, 6/34/62)`, their sprites and tooltip keys, and the action each sends. |
| `client/render/RenderFusionReactor` | 80 | **Ported** → `render::{FusionRenderState, Core, rotations, sin_degrees}` | The scaled temperature, the three cores' colours, scales, spin multipliers and starts. Nothing submits geometry: package E10 draws it. |
| `package-info.java` ×3 | 9 | **Dropped** | `@NullMarked`. |
| `common/block/BlockReactorGlass` | 57 | **Not this package** | `AttributeMultiblock.STRUCTURAL`; package F1a owns the block and both reactors use it. |
| `common/GeneratorsLang`'s fusion keys | 38 | **Reused** → `mekanism_generators::lang::GeneratorsLang` | F1a's enum carries Mekanism's exact `{type}.mekanismgenerators.{path}` keys, so the carried lang files load unchanged. |
| `MekanismGeneratorsConfig.generators`' `fusion_reactor` section | 18 | **Live** → `mekanism_generators::GeneratorsConfig` | The data and the maths hold the live `Arc<GeneratorsConfig>` and read each `fusion_*` key at the use Java reads it, as `MekanismGeneratorsConfig.generators.fusionX.get()` does. F1a owns the keys, the defaults and their test. |

## 2. Shape decisions, and why

- **The maths is free functions, not methods.** `math::*` takes the module's live
  `GeneratorsConfig` and the values the reactor holds, so each formula is checked against Mekanism's own arithmetic without a
  structure, a host or a transaction, and `data` only decides the order. This is the same split
  E9 made for the boiler (`boiler_heat_available`, `boil_rate`, …).
- **The tick is split at the host, as in E9.** `MultiblockData::tick` is the valve half (Java's
  `super.tick(world)`, which the framework's controller already runs for the master);
  `tick_server` is the container half. What it reaches that is the tile's comes through
  [`FusionIo`](../crates/mekanism-generators-fusion/src/data.rs): the two valve output sets (E9's
  `output::Outputs`), the neighbours' heat ([`AdjacentHeat`]) and the Hohlraum's item handler
  ([`Hohlraum`]).
- **The injection rate and the two capacities it derives are atomics.** `FusionReactorCache.apply`
  takes `&dyn MultiblockData`, but the framework clamps the tanks immediately afterwards, so the
  capacities must be right before the next tick. `store_injection_rate(&self)` writes the three
  through the atomics; the plasma temperature and the burning flag, which nothing reads in
  between, arrive through `contents::Pending` on the next tick (E9's reading, `contents::Pending`).
- **The ambient temperature starts at the fallback and is set at formation by the tile.** Java's
  constructor reads the level's biome and `onCreated` averages the frame blocks; the framework's
  `on_created` takes no host, so `set_ambient` is the tile's call and `ambient_measured` says
  whether it has happened. The heat capacitor reads the same value through
  [`AmbientTemperature`], which is E9's `FormState` pattern applied to a number.
- **A tank's attribute read is a parameter.** Java's four chemical tanks take the default
  attribute validator, whose `process` reads every attribute the chemical carries from the host's
  data maps; Sunrise's test `FakeHost` does not answer data-map reads yet
  (sunrise-org/sunrise#7729), so `data::AttributeLookup` is the seam — package F1b's
  `turbine::AttributeLookup` is the same shape — filled with `default_attributes()` on a live host
  and `no_attributes()` in tests. The four chemicals the tanks accept carry no attributes in the
  carried data, so the two answers agree for them.
- **The reactor slot's Hohlraum test is a parameter.** `itemType.has(REACTION_STARTER)` is a data
  component, which package F1a owns; `FusionKind::with_reaction_starter` takes it. A kind built
  without one accepts nothing.
- **Steam emission uses E9's `Outputs`.** The steam tank is an `Output` tank and the port's output
  predicate is `OutputPredicate::Active` on the port's mode flag, exactly Java's
  `CapabilityOutputTarget(cache, this::getActive)`.
- **The heat tab and the three reactor tabs are this crate's own elements.** `mekanism_gui`'s
  `Tab` takes one of twelve fixed `TabKind`s, and these four are not among them; `HeatTab` and
  `FusionTab` are the same inset geometry, drawing, hit test and click sound, with their own
  sprites. `docs/gaps/port-f2b.md` records the `TabKind::Custom` that would replace them.

## 3. The numbers, and where they are pinned

Mekanism's values, each asserted in `math`'s and `data`'s tests from Mekanism's formula or config
default — never from the Rust under test:

- **Reaction**: `BURN_TEMPERATURE` 100 000 000 K, `BURN_RATIO` 1, `PLASMA_HEAT_CAPACITY` 100 J/K,
  `CASE_HEAT_CAPACITY` 1 J/K, `INVERSE_INSULATION` 100 000, `PLASMA_CASE_CONDUCTIVITY` 0.2 W/K.
- **Ignition**: a laser adds `energy / 100` K, tenfold while burning; one unit of burned fuel adds
  `multiplyClamped(fuelEnergy, units) / 100` K (10 000 000 J by default, so 100 000 K a unit).
- **Burning**: `clamp(plasma − 1e8, 0, tank)` units a tick; below ignition the reaction goes out.
- **Injection**: `min(tankNeed, 2·min(deuterium, tritium), rate)`, rounded down to even, split in
  half. Default rate 2, capped at 98, always even.
- **Heat paths**: plasma → casing `0.2·ΔT`; casing → water `0.3·(casing − ambient)`, one
  millibucket per 50 J; casing → air `0.1·(casing − ambient)`, `(int)(loss · 0.05)` J/t of power.
- **Tank capacities**: `fuelCapacity` 1 000 mB each; water `rate · 1 000 000` mB; steam
  `rate · 100 000 000` mB; energy `1 000 000 000` J. A fresh reactor's water and steam are **0**
  until its rate first changes (Java only recomputes them on a change).
- **Screens**: `plasma`/`casing` gauges fill to 500 000 000 K.
- **Renderer**: the pulse's scale is `lastPlasmaTemp / 100 000 000`, rounded.

### The update tag carries no resources

Unlike the fission reactor (F2a), Java's fusion `writeUpdateTag` writes only the plasma
temperature and the burning flag (`FusionReactorMultiblockData.java:210-215`): the six containers
reach the client through the menu's container trackers (`HEAT_TAB`/`FUEL_TAB`/`STATS_TAB`), not
through the block entity's update packet. So the tag needs no host and F2a's
`write_contents_tag`/`read_contents_tag` seam does not apply here; the fusion screens read the
tanks out of the multiblock the menu syncs, which is what Java's screens do.

### The ports use E9's `Outputs`, not a copy of it

A fusion port has one flag — input or output — so
[`OutputPredicate::Active`](mekanism_multiblocks::output::OutputPredicate) is exactly Java's
`CapabilityOutputTarget(cache, this::getActive)`, and this crate reuses E9's `Outputs` unchanged for
both the energy and the steam emit. E9's mode type parameter stays at its default (the unit mode),
so the steam emit passes `None`.

## 4. The tick cost

A formed reactor never walks its volume on a tick. Per server tick: two ignition checks, at most
three sub-transactions (Hohlraum, injection, water), one `handle_heat` per heat path, one emit over
the active ports each for energy and steam, and one fuel-tank scale for the comparator. A reactor
that is not burning and at the ambient temperature lowers to three comparisons and two container
emptiness tests. Formation walks the 125-block cuboid once, on the structure's mark.

## 5. Left to later packages (deliberately)

| Not ported here | Why | Where it belongs |
|---|---|---|
| The block entities themselves (capability holders, slots, menus, block and item declarations, tile types) | They are registration and menus | The mod crate with F1a and B9 |
| The fusion `ContainerType`s and the tab container trackers | Menus and their sync | B9 + the mod crate |
| `GeneratorsGuiInteraction` / `ClickedGeneratorsTileButton` (the packets) | F1a owns the generators' payloads; the screens name a `FusionAction` instead | F1a + the mod crate |
| `GeneratorsDataComponents.REACTION_STARTER`, `FUSION_LOGIC_TYPE`, `ACTIVE_COOLED` | Data components | F1a (A9 for the component machinery) |
| The death zone's damage (`GeneratorsDamageTypes.FUSION`, 50 000) | Needs entity and damage-source services | The mod crate, from `death_zone`/`kill_strike` |
| Computer-integration bindings for the four tiles | F8 owns the computer hooks | F8 |
| Drawing the three cores, the sounds, the active block state's model | Client render | E10/E12 |
| `MekanismGeneratorsConfig` | The generators' config file | F1a |
