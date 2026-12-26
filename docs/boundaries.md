# Upstream Boundaries and Live Verification Status

This document records the current upstream Sunrise mod-API status, live headless game verification results, and the held boundary register (`B1–B14`) for Sunny Mekanism (`10.8.0` / Minecraft `26.3`).

Every boundary where Sunrise does not yet expose an exact vanilla/NeoForge equivalent is **explicitly refused or withheld** rather than approximated silently.

---

## 1. Upstream Sunrise `mod-api/*` Integration Status

Sunny Mekanism targets Sunrise's native Rust mod API for Minecraft 26.3 (`sunrise-org/sunrise`).

The four manifests pin [`dba4067fc1b`](https://github.com/Solenopsisbot/sunrise/commit/dba4067fc1b5eb747883897433668b8b28e8e5dc), based on [Sunrise main `ada3964a123`](https://github.com/sunrise-org/sunrise/commit/ada3964a12395b1e0c7072c469caabe96dab4e95). The [integration commit](https://github.com/Solenopsisbot/sunrise/commit/52ebf852c9d) records the source PRs, including unmerged work. Live menu attachments use #7712 and #7771 together. Multiblock update tags depend on #7641.

Use the source workspace to run all four modules. `tools/package_smod.py` includes Cargo registry pins in each unsigned development archive. Archive inspection checks the content and manifest. Pass `--sdk-modules` to package each mod as a single Cargo root. Core exports the helper modules shared with the addons, which depend on that exact core version. This preserves Rust type identity and places API calls inside roots that receive the SDK bindings. Release verification separately requires the signed SDK, usage metadata and attestations.

---

### Client models and registry boundaries

- Carrying resources converts the Digital Miner holiday selector to a registered local-calendar property. Energy cubes, transmitters, QIO drive arrays and QIO redstone adapters still need per-position model data and transformed baked parts. Their custom definitions remain in `needs_code`.
- Trimmed armor item models use the trim materials and palettes visible at carry time. Regenerate them when those inputs change. Check the carry report for unresolved models.
- The engine needs a registration path for Mekanism game events and consistent access to native entities and data component types when resolving tags. Required tag members stay in the carried data so a missing binding remains visible on load.

## 2. Live Headless Verification (`PA` Suite)

Follow the [player acceptance instructions](../README.md#6-run-the-player-acceptance-suite) to build a runner and run the cases in fresh worlds. List cases with `python3 crates/mekanism/tests/pa/run.py --list`. The observer runs inside the game. Server and client markers, saved region data and a new process reopening the world establish different parts of the result. Multiplayer cases also check guest evidence.

The batch report records individual outcomes. Keep the input digest and logs together. The machine matrix covers one case per machine variant, so a passing variant does not imply every other scenario for the machine passed. Changing the runner, resources or game build requires a new evidence directory. Keep runs on a modified engine separate from the pinned build.

### Reproducing integration failures

On the pinned integration, the following cases exercise two engine contracts that affect saved worlds and automation.

| Cases | What to inspect |
|---|---|
| `additions-balloon-and-babies`, `additions-all-modules`, `robit` | The server can summon a code-declared mob without a template. The entity store must also select its mob codec when saving and reloading that type. Inspect the saved entity region before reopening. |
| `e16-qio_importer`, `e16-qio_exporter`, `e3c-pump` | After a custom item provider declines a query, a menu with no storage or a closed face must not publish a fallback item handler. Verify the declared faces and the provider's refusal separately. |

The [power](../crates/mekanism/tests/pa/cases/power/) and [transport](../crates/mekanism/tests/pa/cases/transport/) scenarios exercise the server level hook that advances transmitter networks. The [travel](../crates/mekanism/tests/pa/cases/travel/) pair scenario reopens both charged machines, sends a player through, checks the arrival position past the cooldown and measures both energy stores. Sunrise visits player bodies separately from the level entity store. Entry and cooldown checks must include both collections. The engine does not expose a combined traversal order. The teleporter visits stored entities before players. The chargepad visits players before Robits, which can affect who receives the last available energy when both stand on the same pad.

The [portable QIO LAN scenario](../crates/mekanism/tests/pa/cases/multiplayer/) uses a guest to check an unlinked dashboard and a linked drive inventory. The server rechecks the held stack, access and frequency identity. Replacing the stack or removing the frequency retires the session. The complete opening snapshot must fit Sunrise’s 32 KiB menu payload including the target prefix. An oversized inventory refuses to open without discarding items.

---

## 3. Held Boundary Register (`B1–B14`)

| ID | Boundary | Disposition | Current Behaviour |
|---|---|---|---|
| **B1** | Salt feature config & retrogen index | **Wait** (salt worldgen) / **Refuse** (unsafe replay) | Salt worldgen (`salt.json` + 2 biome modifiers) stays withheld in `needs_code/` because `BlockStateProvider`/`BlockPredicate` are not yet exposed in Sunrise feature configs. `ReplayRefusal::UnknownFeatureIndex` refuses unsafe retrogen replay without touching queued chunks. All 5 ore families (Osmium, Tin, Lead, Uranium, Fluorite) ship cleanly. |
| **B2** | Precise sunlight & world fluid properties | **Refuse** (missing positional sky) / **Wait** (fluid motion, fog, milk) | Positioned sky-light reads remain unavailable vs scalar approximation (Sunrise `#4749`); fluid motion, fog, and milk properties (`#1189`/`#1190`/`#1198`) remain held. |
| **B3** | Random stream ownership | **Wait** (exact legacy unique seed) / **Refuse** (host-reentrant random transfer) | `QIOFrequency` / `RadiationManager` fixed-seed stand-in is explicitly documented; the QIO exporter samples large candidate sets with the live level RNG. Multi-slot ejection still lacks an independently seeded stream. |
| **B4** | Entity, spawn & placement contracts | **Wait** (missing callbacks/declarations) / **Refuse** (unsupported sub-actions) | Robit `noSummon`/`WATER` malus/`minecraft:summoned_entity` trigger held; Additions 6 bare `PathfinderMob` babies lack parent AI overrides (`baby_skeleton` uses content template) and 7 structure modifiers stay withheld (`#1207`); `EntityBalloon` keeps `pick_item = None`; Tools `MobEquipmentHelper` spawn RNG (`#5933`) held. |
| **B5** | Entity workstations, portable binding & recipe introspection | **Refuse** | `mekanism:crafting_robit` and `mekanism:repair_robit` remain absent and unregistered, and tab presses keep the active Robit menu; portable QIO supports linked viewing and refuses Back and crafting-grid writes until the server can update a bound stack safely. Special-recipe introspection (`#5946`) stays separate from ordinary `recipe_for`. |
| **B6** | Equipped damage & transform hooks | **Wait** (damage stage & modded shield listeners) / **Refuse** (unavailable gear actions) | MekaSuit armor-modifier debit stage, third-party shield preview listeners, general tool-ability query (`#982`), gliding veto (`#5757`), and powder-snow (`#1121`) remain held; unpaid transforms mutate nothing. |
| **B7** | Datapack dispatch & holder sets | **Refuse** | Addon root-level fields on `mekanism:chemical` / `mekanism:robit_skin` fail schema validation with `UnknownField`; unresolvable partial removals on `supported_modules` refuse before replacing prior values; upgrade `TextComponent` loading waits on engine decoder outside mod tests. |
| **B8** | Multiblock notifications, initial network tag & client retirement | **Refuse** / **Wait** | Casing tags use the sending level and client render state retires on chunk eviction. The single selected-neighbour notification remains unavailable. |
| **B9** | Immutable named-level reads, private sync & lazy capability acquisition | **Refuse** | Immutable remote-level attachment reads, restricted private sync (`#1212`), world-global holder (`#4793`), and lazy-decline `BlockCapabilityOffer::offer` remain refused where exact state is unavailable. |
| **B10** | Cross-cutting platform contracts | **Wait** / **Refuse** | Startup/synced config screens (`#1215`/`#1216`), setup phase (`#1229`), creative tab declarations (`#1087`), named permissions (`#992`), custom game events (`#5144`), arbitrary attribute/effect tag enumeration (`#4743`), transient contextual components (`#1243`), custom component predicates (`#5952`, 5 advancements withheld), and detached item capabilities (`#1249`) remain held. |
| **B11** | Book wells, shared displays & exact render primitives | **Wait** / **Refuse** | Native `RecipeView` (`#7657`), stack tab icons (`#7773`), and all 5 special item model renderers (`mekanism:{fluid_tank,energy_cube,robit}`, `mekanismgenerators:wind_generator_model`, `mekanismtools:shield`) work; vanilla recipe book chemical/energy/fluid slots (`#7566`), 6-face fluid masks (`#7785`), particle group geometry (`#7791`), transparent coverage (`#1106`/`#935`), translucent chemical alpha (`#5110`), custom fluid fog (`#5433`), MekaSuit `.obj` sub-parts, 30 dynamic blockstates, and 24 trimmed armor models stay bounded/withheld. |
| **B12** | Third-party providers, voice service & optional integrations | **Wait** / **Refuse** | Optional mod integrations (JEI, EMI, CraftTweaker, ProjectE, FramedBlocks, Jade, TOP, WTHIT, CC, OC, Curios, Recipe Stages, NERB) and Additions Walkie-Talkie TCP voice server / client audio threads remain held; missing optional mods leave all four native modules cleanly loadable. |
| **B13** | Offline fixture host surface | **TestHost** / **Wait** (upstream test platform) | Shared dev-only `mekanism-test-host` covers scripted offline unit/integration proofs; full resident world tick/save, real container clicks, recipe assembly, and Anvil `.mca` persistence are verified through live-game PA runs. |
| **B14** | Crafting callback authority | **Refuse** | `mekanism:bin_insert` (post-take `onCrafting` write unavailable) and `mekanism:clear_configuration` (data-component-type tags unpublished) stay withheld in `needs_code/` (2 recipes); unsupported detached or third-party containers refuse before consumption. |
