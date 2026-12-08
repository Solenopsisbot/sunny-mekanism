# Upstream Boundaries and Live Verification Status

This document records the current upstream Sunrise mod-API status, live headless game verification results, and the held boundary register (`B1–B14`) for Sunny Mekanism (`10.8.0` / Minecraft `26.3`).

Every boundary where Sunrise does not yet expose an exact vanilla/NeoForge equivalent is **explicitly refused or withheld** rather than approximated silently.

---

## 1. Upstream Sunrise `mod-api/*` Integration Status

Sunny Mekanism targets Sunrise's native Rust mod API for Minecraft 26.3 (`sunrise-org/sunrise`).

- **Upstream PRs in review/rollup**: A stack of 27 `mod-api/*` pull requests on `sunrise-org/sunrise` supplies the host, capability, menu, worldgen, rendering, and attachment surfaces used by this port (all 27 are cleanly rebased and mergeable against Sunrise `main`).
- **Two-PR glue note (`#7712` + `#7771`)**: Live menu-holder attachment lookups require both Sunrise PR `#7712` (menu holder attachment API) and `#7771` (`attachment_map_lent` menu branch). Once those PRs land on Sunrise `main`, the `[native] sunrise` commit pin in all four `crates/*/sunrise-mod.toml` manifests will be updated to that Sunrise release commit and published builds will compile against the signed prebuilt Sunrise SDK directly.
- **Multi-module `.smod` compilation note**: `tools/package_smod.py` builds deterministic `.smod` packages for all four modules (`mekanism`, `mekanismgenerators`, `mekanismtools`, `mekanismadditions`) that pass `cargo sunrise-mod check`. `mekanism.smod` is self-contained as a standalone multi-crate native `.smod`. Before compiling the addon `.smod`s alongside `mekanism.smod` through `sunrise-native-build` against the published SDK, shared internal crates (such as `mekanism-api`) will be consolidated behind re-exports from `mekanism` (or a shared library `.smod`) so Cargo links a single copy of each crate across modules.

---

## 2. Live Headless Verification (`PA` Suite)

The repository includes an end-to-end headless Player Acceptance (`PA`) harness under [`crates/mekanism/tests/pa/`](../crates/mekanism/tests/pa/) with real single-player and two-client LAN orchestration (`sunrise-ctl`).

- **Representative coverage**: **31 / 31** live headless Sunrise 26.3 PA cases across all **24** non-held PA families pass end-to-end, including:
  - All 4 modules (`mekanism`, `mekanismgenerators`, `mekanismtools`, `mekanismadditions`)
  - All 5/5 core multiblocks (Dynamic Tank, Induction Matrix, Thermoelectric Boiler, Thermal Evaporation Plant, SPS)
  - All 3/3 generator multiblocks (Industrial Turbine, Fission Reactor, Fusion Reactor)
  - All 3/3 real two-client LAN multiplayer cases (`multiplayer-*`)
  - All 120/120 shipped menu screen factories (`104` core + `16` generators)
- **Verification baseline disclosure**: The 31/31 live headless run executed against Sunrise's `port-integration` commit (`8d3bb1e17ab`) plus an ephemeral in-container 10-line `Holder::Menu` glue patch matching `#7712`/`#7771` (which was not committed to either repository). Once `#7712` and `#7771` merge to Sunrise `main`, the full suite and remaining sibling variants will be re-run against unpatched Sunrise `main`.
- **Held PA family**: `fluid_contact` remains explicitly held pending `HitLevel::fluid_state` in Sunrise's mod API.

---

## 3. Held Boundary Register (`B1–B14`)

| ID | Boundary | Disposition | Current Behaviour |
|---|---|---|---|
| **B1** | Salt feature config & retrogen index | **Wait** (salt worldgen) / **Refuse** (unsafe replay) | Salt worldgen (`salt.json` + 2 biome modifiers) stays withheld in `needs_code/` because `BlockStateProvider`/`BlockPredicate` are not yet exposed in Sunrise feature configs. `ReplayRefusal::UnknownFeatureIndex` refuses unsafe retrogen replay without touching queued chunks. All 5 ore families (Osmium, Tin, Lead, Uranium, Fluorite) ship cleanly. |
| **B2** | Precise sunlight & world fluid properties | **Refuse** (missing positional sky) / **Wait** (fluid motion, fog, milk) | Positioned sky-light reads remain unavailable vs scalar approximation (Sunrise `#4749`); fluid motion, fog, and milk properties (`#1189`/`#1190`/`#1198`) remain held. |
| **B3** | Random stream ownership | **Wait** (exact legacy unique seed) / **Refuse** (host-reentrant random transfer) | `QIOFrequency` / `RadiationManager` fixed-seed stand-in is explicitly documented; host-reentrant exporter/ejector random stream transfer refuses rather than substituting a fabricated stream. |
| **B4** | Entity, spawn & placement contracts | **Wait** (missing callbacks/declarations) / **Refuse** (unsupported sub-actions) | Robit `noSummon`/`WATER` malus/`minecraft:summoned_entity` trigger held; Additions 6 bare `PathfinderMob` babies lack parent AI overrides (`baby_skeleton` uses content template) and 7 structure modifiers stay withheld (`#1207`); `EntityBalloon` keeps `pick_item = None`; Tools `MobEquipmentHelper` spawn RNG (`#5933`) held. |
| **B5** | Entity workstations, portable binding & recipe introspection | **Refuse** | `mekanism:crafting_robit` and `mekanism:repair_robit` remain absent and unregistered, and tab presses keep the active Robit menu; portable QIO Back/grid writes refuse safely while hand swap retires the viewer cleanly; special-recipe introspection (`#5946`) stays separate from ordinary `recipe_for`. |
| **B6** | Equipped damage & transform hooks | **Wait** (damage stage & modded shield listeners) / **Refuse** (unavailable gear actions) | MekaSuit armor-modifier debit stage, third-party shield preview listeners, general tool-ability query (`#982`), gliding veto (`#5757`), and powder-snow (`#1121`) remain held; unpaid transforms mutate nothing. |
| **B7** | Datapack dispatch & holder sets | **Refuse** | Addon root-level fields on `mekanism:chemical` / `mekanism:robit_skin` fail schema validation with `UnknownField`; unresolvable partial removals on `supported_modules` refuse before replacing prior values; upgrade `TextComponent` loading waits on engine decoder outside mod tests. |
| **B8** | Multiblock notifications, initial network tag & client retirement | **Refuse** / **Wait** | Single selected-neighbour updates, initial chunk-send `block_entity_update_tag` level lookup, and client chunk-eviction retirement remain explicitly bounded without claiming exact parity. |
| **B9** | Immutable named-level reads, private sync & lazy capability acquisition | **Refuse** | Immutable remote-level attachment reads, restricted private sync (`#1212`), world-global holder (`#4793`), and lazy-decline `BlockCapabilityOffer::offer` remain refused where exact state is unavailable. |
| **B10** | Cross-cutting platform contracts | **Wait** / **Refuse** | Startup/synced config screens (`#1215`/`#1216`), setup phase (`#1229`), creative tab declarations (`#1087`), named permissions (`#992`), custom game events (`#5144`), arbitrary attribute/effect tag enumeration (`#4743`), transient contextual components (`#1243`), custom component predicates (`#5952`, 5 advancements withheld), and detached item capabilities (`#1249`) remain held. |
| **B11** | Book wells, shared displays & exact render primitives | **Wait** / **Refuse** | Native `RecipeView` (`#7657`), stack tab icons (`#7773`), and all 5 special item model renderers (`mekanism:{fluid_tank,energy_cube,robit}`, `mekanismgenerators:wind_generator_model`, `mekanismtools:shield`) work; vanilla recipe book chemical/energy/fluid slots (`#7566`), 6-face fluid masks (`#7785`), particle group geometry (`#7791`), transparent coverage (`#1106`/`#935`), translucent chemical alpha (`#5110`), custom fluid fog (`#5433`), MekaSuit `.obj` sub-parts, 30 dynamic blockstates, and 24 trimmed armor models stay bounded/withheld. |
| **B12** | Third-party providers, voice service & optional integrations | **Wait** / **Refuse** | Optional mod integrations (JEI, EMI, CraftTweaker, ProjectE, FramedBlocks, Jade, TOP, WTHIT, CC, OC, Curios, Recipe Stages, NERB) and Additions Walkie-Talkie TCP voice server / client audio threads remain held; missing optional mods leave all four native modules cleanly loadable. |
| **B13** | Offline fixture host surface | **TestHost** / **Wait** (upstream test platform) | Shared dev-only `mekanism-test-host` covers scripted offline unit/integration proofs; full resident world tick/save, real container clicks, recipe assembly, and Anvil `.mca` persistence are verified through live-game PA runs. |
| **B14** | Crafting callback authority | **Refuse** | `mekanism:bin_insert` (post-take `onCrafting` write unavailable) and `mekanism:clear_configuration` (data-component-type tags unpublished) stay withheld in `needs_code/` (2 recipes); unsupported detached or third-party containers refuse before consumption. |
