# Porting ledger: package W5 — the Mekanism Generators mod

Upstream: `mekanism-src/src/generators/java/mekanism/generators/`
(`common/MekanismGenerators.java`, `client/GeneratorsClient.java`). Mekanism 10.8.0, branch `26.3`,
MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts with Mekanism's notice.

Package W5 of `docs/briefs/wiring-2.md`: the native mod the game loads for the generators module,
which declares what F1a–F1c, F2a and F2b own and hands them to each other. The content crates are
`mekanism-generators` (F1a), `-turbine` (F1b), `-fission` (F2a), `-fusion` (F2b) and `-client`
(F1c); this crate is the only place that knows all five.

## 1. The crate

| File | What it is |
|---|---|
| `sunrise-mod.toml` | mod id `mekanismgenerators` (Mekanism's resource namespace, so `namespaces` is empty), version 10.8.0, `side = "both"`, `[dependencies] mekanism = "^10.8"`, the port's `[native]` pin |
| `Cargo.toml` | `sunrise-mod-api`, `log`, the four content crates, and `mekanism` as the dependency row's Cargo edge |
| `src/lib.rs` | `MekanismGenerators`: one `#[mod_api::sunrise_mod] impl Hooks`, `LOG_TAG`, and `GeneratorsModule` (`IModModule`) |
| `src/config.rs` | the three config files, live, and the turbine's/fission's/fusion's sections as their crates' plain configs |
| `src/registration.rs` | blocks, items, components, block entity types, payloads, menus, the module record |
| `src/server.rs` | the three multiblock kinds, built once per server over the block keys and the config |
| `src/client.rs` | the screen catalogue, the turbine blade layer, the wind blades' standalone model, the model cache |

## 2. What each Mekanism declaration became

| `MekanismGenerators` | Here | Note |
|---|---|---|
| `Mekanism.addModule(instance = this)` | `registration::add_module` → `mekanism::add_module` | the cross-mod call the `[dependencies] mekanism` row exists for |
| `MekanismGeneratorsConfig.registerConfigs` | `config::register` | `Mekanism/generators.toml`, `generators-gear.toml`, `generator-storage.toml` |
| `GeneratorsBlocks.BLOCKS.register` | `registration::register_blocks` | read from F1a's `blocks::all()`; 24 blocks |
| `GeneratorsItems.ITEMS.register` | `registration::register_items` | 3 items; the Hohlraum's `stacksTo(1)` and `reaction_starter` marker |
| `GeneratorsDataComponents.register` | `registration::register_component_types` | the four component ids |
| `GeneratorsTileEntityTypes.TILE_ENTITY_TYPES.register` | `registration::register_block_entity_types` | 24 types, each valid on its own block |
| `GeneratorsPacketHandler` | `registration::register_payloads` | F1a's two server-bound payloads |
| `GeneratorsContainerTypes.CONTAINER_TYPES.register` | `registration::MENUS` | layouts only: Sunrise declares a menu as `data/<id>/sunrise/menu/*.json` (gap 3) |
| `MekanismGeneratorsMultiblocks.register` | `server::build_registry` | turbine, fission and fusion kinds, built at `server_started` |
| `GeneratorsClientRegistration.registerScreens` | `client::register_screens` | 15 menus: F1c's eight, F2a's two, F2b's five |
| `RegisterLayerDefinitions` | `client::register_layer_definitions` | `ModelTurbine.TURBINE_LAYER` |
| `ModelEvent.RegisterStandalone` | `client::register_standalone_models` | `GeneratorsModelCache.WIND_GENERATOR_BLADES` |
| `ModelEvent.BakingCompleted` | `client::client_setup`, `client::client_resources_reloaded` | the model cache, resolved per load |
| `GeneratorsClient` (mod list, config screen) | nothing | a mod's display info and config screen are the launcher's, not a hook |
| `commonSetup`: `registerBucketDispenserBehavior` | **gap 1** | no fluid table |
| `commonSetup`: `BuildCommand.register(…)` ×4 | **gap 2** | `/mek build` has no extension point |
| `GeneratorsCreativeTabs` | **gap 4** | no code-declared creative tab |
| `GeneratorsSounds` | nothing | Sunrise reads `assets/mekanismgenerators/sounds.json` |
| `GeneratorsFluids`, `GeneratorsDatapackRegistries` | **gap 1** | no fluid table; the three chemicals are data into the core's `mekanism:chemical` |

## 3. The `LATER(...)` notes this crate resolves

| Note | Resolved by |
|---|---|
| F1a `blocks.rs`: "the mod fills the table from its own registration" (fission, fusion, turbine) | `server::GeneratorBlocks::resolve`, asked in `Hooks::register` |
| F1a `config.rs`: "the mod builds one from `MekanismGeneratorsConfig`" (fission, fusion, turbine) | `config::LiveConfig::{fission,fusion,turbine}` |
| F1a `multiblocks.rs`: the three type ids, each crate's kind | `server::build_registry` |
| F1a `menus.rs`/`ids.rs`: the 16 menu ids | `registration::MENUS`, `client::screens` |
| F1a `network.rs`: "`register` from `Hooks::register`" | `registration::register_payloads` |
| F1a `items.rs`/`components.rs`/`modules.rs` "the core mod declares the item/component/module" | this crate declares the items and components; the module record is `GeneratorsModule` |
| F1c `lang.rs`: "fold these into `GeneratorsLang` when it lands" | `mekanism-generators-client/src/lang.rs`, whose constants are now `GeneratorsLang::…key()` |
| F1c `registration.rs`: "the fluid ids are the registry's" | `mekanism_generators_client::registration::fluid_models()` |
| F1c `model.rs`: "the model file itself is carried data" | carried in `mods/mekanism_generators/assets`; this crate registers it standalone |

Left as `LATER(core)`, not this crate's: every generator's block entity (tick, saved state,
capability exposure), which is F1a's own ledger and packages C3/C4's.

## 4. Shape decisions

1. **The config is one live set, not two.** `MekanismGeneratorsConfig::new()` builds the three files
   and this crate takes it apart, so the handles it registers are the handles it reads. The three
   reactor configs are *derived* on demand from `generators.toml`, never copied at startup: a value
   changed in-game is the one the next kind reads.
2. **The multiblock registry is per server, not a static.** Java's `MekanismMultiblockRegistry` is
   static; Sunrise's is a value (`MultiblockRegistry`), so `server_started` builds it once and
   `server_stopped` drops it.
3. **A block entity type is declared even though nothing ticks it.** Java registers the 24 types at
   startup; the port does the same, and the behaviour (F1a's `LATER(core)`) is a gap row rather than
   a reason to leave the type out — a block's entity exists, an empty one, so a world saved with
   generators keeps its blocks' identity.
4. **The screens are frames.** Package D4's catalogue builds the panel and mounts an element tree,
   but has no seam for a package's own elements yet (F1c's gap), so a generator's screen opens with
   its panel, title and slots.

## 5. Gaps

`docs/gaps/port-w5.md`.

## 6. Verified

`cargo test -p mekanism-generators-mod -p mekanism-generators-client`, `cargo clippy` on both, and
`cargo check --workspace --all-targets` in the package's sandbox, on the branch head.
