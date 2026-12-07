# W6 — Mekanism: Additions as a native mod: porting ledger

Upstream: `mekanism-src/src/additions/java/mekanism/additions/common/MekanismAdditions.java` (152
lines) and `client/AdditionsClient.java`. Content is package F4 (`crates/mekanism-additions`); this
crate is the mod and nothing else.

Sunrise reference: `sunrise` (`crates/sunrise-mod-api`,
`crates/sunrise-mod-vocab/src/hooks`, `docs/modding/src`).

## File by file

| Upstream | Here |
|---|---|
| `MekanismAdditions.MODID`, `MekanismAdditions`, `versionNumber`, `IModModule`'s `getVersion`/`getName` | `src/lib.rs`: `MODID`, `Additions`, `version_number()`, `impl ModModule` |
| the constructor's `Mekanism.addModule(instance = this)` | `src/registration.rs::register` (`mekanism::add_module`) |
| `MekanismAdditionsConfig.registerConfigs(modContainer)` and `ModConfigEvent::onConfigLoad` | `AdditionsPackage::register` (`crates/mekanism-additions/src/lib.rs:153`), called from `src/registration.rs::register` |
| `AdditionsBlocks.BLOCKS.register(modEventBus)` | `src/registration.rs::register_blocks` |
| `AdditionsDataComponents.register(modEventBus)` | `src/registration.rs::register_component_types` |
| `AdditionsEntityTypes`, `AdditionsItems`, `AdditionsCreativeTabs`, the dispensers and the parts | `AdditionsPackage::register` declares the two general entities, its attachments and the blocks' parts; items and the tab are gaps (below) |
| `commonSetup`'s `"Loaded 'Mekanism: Additions' module."` | `src/registration.rs::register`'s last log line |
| `serverStarting`/`serverStopping` (the walkie-talkie voice server) | **not wired**: no socket, thread or server start/stop hook (`docs/gaps/port-f4.md` row 19) |
| `resetClient`/`launchClient` (`AdditionsClient`) | `impl ModModule` in `src/lib.rs`; both bodies are `GAP` notes because no client crate is ported |
| `AdditionsIntProviderTypes`, the biome and structure modifier serializers | **not wired**: no code-side type registration (`docs/gaps/port-f4.md` rows 4 and 14) |
| the seven baby mobs (`entity/baby`) | **not wired**: no living entity declaration (#5450); `LATER(#5450)` stays at `crates/mekanism-additions/src/lib.rs:172` |

## Why the Cargo dependency on the core mod

`Mekanism.addModule` needs the core mod's own list, so the crate links `mekanism`. The mod API's
build adds that dependency itself, aliased by the mod id in `sunrise-mod.toml`; the port's
plain-cargo workspace has to spell the path out, which is the one line in `Cargo.toml` that is not
the SDK form (`docs/devloop.md`).
