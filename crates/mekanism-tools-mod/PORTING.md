# W6 — Mekanism: Tools as a native mod: porting ledger

Upstream: `mekanism-src/src/tools/java/mekanism/tools/common/MekanismTools.java` (65 lines), plus
`client/ToolsClient.java` and `client/ToolsClientRegistration.java`. Content is package F3
(`crates/mekanism-tools`, its ledger `crates/mekanism-tools/PORTING.md`); this crate is the mod and
nothing else.

Sunrise reference: `sunrise` (`crates/sunrise-mod-api`,
`crates/sunrise-mod-vocab/src/hooks`, `docs/modding/src`).

## File by file

| Upstream | Here |
|---|---|
| `MekanismTools.MODID`, `MekanismTools`, `versionNumber`, `IModModule`'s `getVersion`/`getName` | `src/lib.rs`: `MODID`, `MekanismTools`, `version_number()`, `impl ModModule` |
| the constructor's `Mekanism.addModule(instance = this)` | `src/registration.rs::register` (`mekanism::add_module`) |
| `MekanismToolsConfig.registerConfigs(modContainer)` | `src/registration.rs::register` (`ToolsConfigs::global().register`) |
| `ToolsDataComponents.registerTooltipAppenders` | `src/registration.rs::register` (`Registrar::register_tooltip_appender`) |
| `ToolsDataComponents.register(modEventBus)` | `src/registration.rs::register_component_types` (`Hooks::component_types`) |
| `ToolsItems.ITEMS.register(modEventBus)` | `src/registration.rs::register_items` (`Hooks::items`) |
| `ToolsCreativeTabs.CREATIVE_TABS.register` + `addToExistingTabs` | the two vanilla tabs are `src/registration.rs::build_creative_mode_tab_contents`; the module's own tab is a gap (below) |
| `NeoForge.EVENT_BUS.addListener(FinalizeSpawnEvent.class, MobEquipmentHelper::onLivingSpecialSpawn)` | **not wired**: the hook lends no random (`docs/gaps/port-w6.md`) |
| `ToolsRecipeSerializers.RECIPE_SERIALIZERS.register` | **not wired**: no grid view for a serializer (`docs/gaps/port-w6.md`) |
| `commonSetup`'s `"Loaded 'Mekanism: Tools' module."` | `src/registration.rs::register`'s last log line |
| `client/**` (245 lines) | **not ported**: no client item-model extension surface (`docs/gaps/port-f3.md` row 5) |

## Why the Cargo dependency on the core mod

`Mekanism.addModule` needs the core mod's own list, so the crate links `mekanism`. The mod API's
build adds that dependency itself, aliased by the mod id in `sunrise-mod.toml`; the port's
plain-cargo workspace has to spell the path out, which is the one line in `Cargo.toml` that is not
the SDK form (`docs/devloop.md`).

## The creative tabs' item keys

A `build_creative_mode_tab_contents` listener gets the tab's name and the output, no `Host`, so the
keys its stacks are built from are requested in `Hooks::register` (`Registrar::item_key`) and kept
in `registration::TABS`. `mekanism_tools::creative` owns the order.
