# Mekanism → Sunrise: subsystem map, port order and work packages

Upstream: `mekanism-src`, branch `26.3`, commit `ae01d09a` (2026-11-28), mod version
10.8.0 (`gradle.properties:13`), Minecraft 26.3 (`gradle.properties:7`). MIT, © 2017-2025 Aidan C. Brady.

Method, so the numbers can be re-checked:

```sh
cd mekanism-src/src
find <dir> -name '*.java' | wc -l
find <dir> -name '*.java' -exec cat {} + | wc -l
```

Line counts are physical lines (`wc -l`), which includes licence headers, imports and blanks. Those are the
lines an agent actually reads, so the work packages below are sized in them.

**Path convention.** `main/…` means `src/main/java/mekanism/…`, `api/…` means `src/api/java/mekanism/…`,
`gen/…`, `tools/…`, `add/…` are the `generators`, `tools`, `additions` source sets. Every path in this
document resolves under `mekanism-src/src/` unless it starts with `sunrise/`.

## 1. Size by module

| Module | Dir | Files | Lines | In the port? |
|---|---|---:|---:|---|
| `api` — interfaces and data types other mods compile against | `api/java/mekanism/api` | 374 | 27,478 | partly: runtime types yes, `api/datagen` (1,429 lines) is addon-facing only |
| `main` — the core mod | `main/java/mekanism` | 1,752 | 162,911 | yes |
| `generators` | `generators/java` | 147 | 10,940 | yes, late |
| `tools` | `tools/java` | 46 | 3,344 | yes, late |
| `additions` | `additions/java` | 94 | 5,058 | yes, last |
| `integration` — 13 optional mod bridges | `integration/` | 266 | 15,103 | only what Sunrise hosts (JEI/EMI first) |
| `datagen` — Java generators **and** 50 MB of generated JSON | `datagen/` | 196 | 25,802 | **not ported**; `datagen/generated/` is carried as data |
| `gameTest` — MC gametests | `gameTest/` | 30 | 2,956 | not ported; read as behaviour spec |
| `test` — JUnit | `test/` | 36 | 1,464 | not ported |

Totals: **2,941 files / 255,056 lines**; portable runtime (`main`+`api`+`generators`+`tools`+`additions`)
**209,731 lines**, and **224,834** with `integration`. `datagen/generated/` alone is 50 MB
(31 MB `mekanism`, 15 MB `mekanismadditions`, 2.7 MB `mekanismtools`, 1.3 MB `mekanismgenerators`) —
that is the carry-over task's problem, not a port.

What the three non-ported trees hold, so nobody ports them by accident:

- `datagen/` (196 files) generates `datagen/generated/`: 10,311 JSON files, of which 3,522 are recipes,
  17 are the ore `feature`/`placed_feature` pairs, plus blockstates, models, loot tables, tags, damage
  types, trim materials and data maps. `datagen/main/java/mekanism/datagen/mixin/PersistingMekanismDatagenCache.java`
  is the only mixin in the repo.
- `gameTest/` (30 files, 2,956 lines) is Minecraft gametests with helpers for transmitters, QIO, containers,
  recipes, flamethrowers and "missing object" assertions
  (`gameTest/java/mekanism/common/tests/helpers/*.java`). Read them as behaviour specs for §5's features.
- `test/` (36 files, 1,464 lines) is JUnit over pure logic (codecs, tiers, config, math), which is the
  cheapest place to check a Rust port's constants against.

## 2. Subsystems

`Files`/`Lines` are the whole group including its `api` interfaces where noted. `Depends on` lists only
import edges that actually exist in the source (counted from `import mekanism.…` across the tree, not
guessed). `NeoForge/MC` names the platform surface the subsystem is built on.

### 2.1 Platform, registration, configuration

| # | Subsystem | Files | Lines | Where | Key classes | Depends on | NeoForge/MC |
|---|---|---:|---:|---|---|---|---|
| 1 | **API surface** | 374 | 27,478 | `api/java/mekanism/api` | `api/energy/IEnergyContainer.java:19`, `api/chemical/IChemicalTank.java:8`, `api/resource/IResourceContainer.java:24`, `api/recipes/MekanismRecipe.java:14` | nothing (0 outward imports) | `EnergyHandler`, `ResourceHandler`, `ValueInput/ValueOutput`, `Codec`, `Recipe` |
| 2 | **Registration & bootstrap** | 74 | 8,613 | `main/…/common/registries`, `main/…/common/registration`, `main/…/common/Mekanism.java:138` | `registries/MekanismBlocks.java:948`, `MekanismBlockTypes.java:165`, `MekanismTileEntityTypes.java:575`, `MekanismContainerTypes.java:120`, `MekanismDataComponents.java` (85 `DataComponentType<…>` declarations) | api, **every** content package (see §3.1), blocks, items, menus | `DeferredRegister`, `DeferredHolder`, `IEventBus`, `RegisterCapabilitiesEvent`, `RegisterMenuScreensEvent` |
| 3 | **Config** | 36 | 3,490 | `main/…/common/config` | `config/MekanismConfig.java:12`, `BaseMekanismConfig`, `config/value/Cached*Value`, `config/listener/*` | helpers | `ModConfigSpec` (NeoForge), no MC |
| 4 | **Data components** | 73 | 5,425 | `main/…/common/component` | `component/component/AttachedSideConfig.java:22`, `component/containers/type/ResourceContainerType.java` (470), `component/containers/item/ItemSlotsBuilder.java` | api, helpers | `DataComponentType`, `DataComponentMap`, `Codec` |
| 5 | **Core helpers** | 168 | 13,829 | `main/…/common/lib` (minus network), `util`, `base`, `tier`, `upgrade`, `command`, `tags`, `advancements`, `service`, `particle` | `util/MekanismUtils.java` (671), `util/WorldUtils.java` (739), `tier/CableTier.java:28`, `base/TagCache.java` (232), `command/*` (1,259) | api | `TagKey`, `VoxelShape`, `AABB`, `Brigadier`, `AdvancementTrigger` |

The `lib` sub-tree is not one thing: `lib/multiblock`, `lib/transmitter`, `lib/security`, `lib/frequency`,
`lib/radiation`, `lib/distribution`, `lib/inventory`, `lib/recipetransfer` are all separate systems below.
What stays here is `lib/collection` (LRU etc.), `lib/codec`, `lib/math/voxel`, `lib/effect`,
`lib/radial`, `lib/chunkloading`, `lib/transaction` — 3,641 lines.

### 2.2 The four resource kinds

Mekanism 10.8 does **not** have the old gas/infuse/pigment/slurry class split. There is one `Chemical`
type (`api/chemical/Chemical.java:10`) registered as a **datapack registry**
(`registries/MekanismChemicals.java:27`), with per-chemical behaviour attached through **data maps**:
`ChemicalFuel`, `ChemicalRadioactivity`, `CooledCoolant`, `HeatedCoolant`
(`api/datamaps/chemical/attribute/`). Pigments survive only as an enum-backed colour
(`common/chemical/EnumColorPigment.java`, 1 file, 42 lines). This is the single biggest structural
difference from older Mekanism knowledge and it is *good news*: one chemical kind to port, not five.
Ores come from two enums instead of one: `PrimaryResource` has 7 entries of which 4 (`OSMIUM`, `TIN`,
`LEAD`, `URANIUM`) carry Mekanism ores, and `MiscResource` has 17 (`FLUORITE` among them)
(`main/…/common/resource/MiscResource.java:10-27`); `OreType` is the 5-entry ore table
(`common/resource/ore/OreType.java:15-35`).

Energy likewise has no Joules→FE conversion layer any more. `IEnergyContainer extends
EnergyHandler` (`api/energy/IEnergyContainer.java:19`) and stores **long** amounts
(`capabilities/energy/BasicEnergyContainer.java:21` `extends SnapshotJournal<Long>`; `CableTier` capacities
are `long`, `tier/CableTier.java:28-32`). "FE" and Mekanism's unit are 1:1; only prose still says "Joules"
(`config/MekanismConfigTranslations.java:164`).

| # | Subsystem | Files | Lines | Where | Key classes | Depends on | NeoForge/MC |
|---|---|---:|---:|---|---|---|---|
| 6 | **Energy** | 10 | 778 | `main/…/common/capabilities/energy` + `tile/TileEntityEnergyCube.java` | `BasicEnergyContainer.java:21` (153), `MachineEnergyContainer.java`, `EnergyCubeEnergyContainer.java`, `tier/EnergyCubeTier.java:27` | api | `EnergyHandler`, `SnapshotJournal`, `Transaction` |
| 7 | **Chemicals** | 8 | 708 | `main/…/common/chemical`, `capabilities/chemical`, `tile/TileEntityChemicalTank.java` | `EnumColorPigment.java`, `ChemicalTankChemicalTank.java`, `StackedWasteBarrel.java` | api, datamaps | `DataMapType`, `Holder<Chemical>`, `ResourceHandler` |
| 8 | **Fluids** | 9 | 789 | `main/…/common/fluid`, `capabilities/fluid`, `tile/TileEntityFluidTank.java` | `MekanismFluid.java`, `BasicFluidTank.java`, `FluidTankWrapper.java`, `ValveFluidTankWrapper.java` | api | `FluidStack`, `FluidType`, `ResourceHandler` |
| 9 | **Heat** | 5 | 363 | `main/…/common/capabilities/heat` | `BasicHeatCapacitor.java`, `CachedAmbientTemperature.java`, `ITileHeatHandler.java` | api | custom capability on block entities |
| 10 | **Capability plumbing** | 60 | 2,410 | `main/…/common/capabilities` (root, `proxy`, `holder`, `resolver`, `merged`) | `Capabilities.java:39`, `resolver/manager/EnergyHandlerManager.java`, `proxy/ProxyResourceHandler.java`, `holder/container/MekContainerHelper.java` | api, **and the tiles** (`capabilities/energy/MachineEnergyContainer.java:14` imports `TileEntityMekanism`) | `BlockCapability`, `BlockCapabilityCache`, `Capability` registration |

### 2.3 Recipes, items, menus

| # | Subsystem | Files | Lines | Where | Key classes | Depends on | NeoForge/MC |
|---|---|---:|---:|---|---|---|---|
| 11 | **Recipes** | 65 + api | 5,183 (+14,022 api) | `main/…/common/recipe`, `api/…/recipes` | `recipe/MekanismRecipeType.java:132` (27 registered types), `lookup/cache/SingleInputRecipeCache.java`, `api/recipes/cache/CachedRecipe.java:21` (627) | api, data components, registration | `Recipe`, `RecipeType`, `RecipeSerializer`, `RecipeHolder`, `RecipeInput`, `StreamCodec` |
| 12 | **Item handling, slots** | 39 | 3,153 | `main/…/common/inventory/slot`, `lib/inventory`, `capabilities/item`, `inventory/warning` | `slot/ResourceHandlerSlot.java` (495), `EnergyInventorySlot.java`, `lib/inventory/personalstorage/*` | api, menus | `ItemResource`, `Access`, `ItemAccess` |
| 13 | **Menus & container sync** | 83 | 5,806 | `main/…/common/inventory/container` (+`sync`, `type`, `tile`, `item`, `entity`) | `container/MekanismContainer.java:78` (700), `sync/dynamic/SyncMapper.java` (416), `sync/SyncableInt.java` | api, packets, registration, helpers | `AbstractContainerMenu`, `MenuType`, `Slot`, `DataSlot`, `ContainerSynchronizer` |

Recipes are **data-heavy**: `datagen/generated/**/recipe/` holds 3,522 JSON files. The Rust side must read
that many files through a generic recipe loader before a single machine works.

One structural fact worth internalising before C1–C2: a Mekanism block's behaviour markers are **not**
subclasses but a `BlockType` instance held by the block (`content/blocktype/BlockType.java:26`), consulted
through `Attribute` static helpers (`block/attribute/Attribute.java:18`), and blocks are generic over it
(`block/prefab/BlockTile.java:34` `BlockBase<TYPE extends BlockType>`). Tier, side-config support, GUI,
sound, energy and security are all attributes on that object. In Rust this is one data table per block, not
a class hierarchy — which is what makes the "one block type, four tiers" families (cables, cubes, tanks,
bins) cheap.

### 2.4 Machine stack

| # | Subsystem | Files | Lines | Where | Key classes | Depends on | NeoForge/MC |
|---|---|---:|---:|---|---|---|---|
| 14 | **Block base** | 22 | 3,556 | `main/…/common/block` (minus `transmitter`), incl. `attribute/` (1,103) and `states/` (358) | `BlockMekanism.java:58` (305), `prefab/BlockTile.java:34` (167), `attribute/Attribute.java:18` (132), `AttributeSideConfig.java` | helpers | `Block`, `BlockBehaviour.Properties`, `BlockState`, `EntityBlock`, `BlockItem` |
| 15 | **Block types / machine kinds** | 7 | 1,244 | `main/…/common/content/blocktype` | `BlockType.java` (171), `BlockTypeTile.java`, `Machine.java`, `Factory.java`, `FactoryType.java`, `BlockShapes.java` (776) | attribute system | none (pure composition metadata) |
| 16 | **Machine base hierarchy** | 55 | 6,598 | `main/…/common/tile/base`, `tile/prefab`, `tile/interfaces`, `tile/component` | `TileEntityUpdateable.java:31`, `CapabilityTileEntity.java:26`, `TileEntityMekanism.java:152` (1,552), `TileEntityRecipeMachine.java:43`, `TileEntityMultiblock.java:53` | api, recipes, menus, capability plumbing, data components, integration glue | `BlockEntity`, `ValueInput/Output`, `ClientboundBlockEntityDataPacket` |
| 17 | **Machine components** (side config, ejector, upgrades, security, chunk loader) | 20 | 2,450 | `main/…/common/tile/component` (+`config/`) | `TileComponentConfig.java:51` (455), `TileComponentEjector.java:68` (543), `TileComponentUpgrade.java:50` (302), `TileComponentSecurity.java:26` | security/frequency, capability plumbing, data components | none directly; drives capability exposure per side |
| 18 | **Concrete machines** | 34 | 8,736 | `main/…/common/tile/machine` | `TileEntityEnrichmentChamber.java:20` (32), `TileEntityDigitalMiner.java:134`, `TileEntityChemicalWasher.java`, … | machine base, recipes, factories | as #16 |
| 19 | **Factories** | 7 | 1,713 | `main/…/common/tile/factory` | `TileEntityFactory.java` (855), `TileEntityItemStackToItemStackFactory.java` | machine base, recipes, block types | as #16 |
| 20 | **Items, tools, armour** | 81 | 8,254 | `main/…/common/item`, `content/gear` (modules & MekaSuit are #24) | `item/gear/ItemMekaSuitArmor.java:91` (483), `ItemMekaTool.java` (456), `ItemAtomicDisassembler.java:88` (349), `ItemConfigurator.java` (324) | api, data components, helpers, registration, security | `Item`, `DataComponents`/`Equippable` + `AttributeModifier`s (no `ArmorItem` in 26.3: `item/gear/ItemSpecialArmor.java:9` is a plain `Item`), `ItemAttributeModifierEvent` |

### 2.5 Networks, multiblocks, world

| # | Subsystem | Files | Lines | Where | Key classes | Depends on | NeoForge/MC |
|---|---|---:|---:|---|---|---|---|
| 21 | **Transmitters & networks** | 65 | 8,540 | `main/…/lib/transmitter`, `lib/distribution`, `content/network` (+`transmitter`), `tile/transmitter`, `block/transmitter`, `content/transporter` | `lib/transmitter/DynamicNetwork.java:25` (285), `TransmitterNetworkRegistry.java:41` (414), `content/network/transmitter/Transmitter.java` (710), `UniversalCable.java:35`, `tile/transmitter/TileEntityTransmitter.java` (440), `content/network/EnergyNetwork.java` | api, blocks, capability plumbing, helpers, menus, machine base | `BlockCapabilityCache`, `ResourceHandler`, `EnergyHandler`, `ClientboundBlockEntityDataPacket` |
| 22 | **Multiblocks** | 50 | 5,642 | `main/…/lib/multiblock`, `tile/multiblock`, `content/{boiler,matrix,evaporation,sps}` | `MultiblockData.java:56` (588), `Structure.java:32` (405), `FormationProtocol.java` (330), `CuboidStructureValidator.java` (194), `BoilerMultiblockData.java` | machine base, data components, integration glue | block state/`BlockPos`/chunk reads; no capability of its own |
| 23 | **Worldgen & resources** | 26 | 1,450 | `main/…/common/world`, `common/resource` (+`ore`) | `ResizableOreFeature.java:32` (215), `GenHandler.java:37` (144), `OreType.java` (115), `PrimaryResource.java` (98) | config, registration | `Feature`, `PlacedFeature`, `HeightProvider`, `IntProvider`, biome modifiers |
| 24 | **MekaSuit & module system** | 18 (+api gear 2,384) | 1,338 | `main/…/common/content/gear` | `content/gear/Module.java:45` (391), `ModuleContainer.java` (360), `mekasuit/ModuleJetpackUnit.java`, `mekatool/ModuleVeinMiningUnit.java` | api, helpers, data components, items | `Item`, `EquipmentSlot`, attribute modifiers, keybinds |

### 2.6 The other machines-and-systems

| # | Subsystem | Files | Lines | Where | Key classes | Depends on | NeoForge/MC |
|---|---|---:|---:|---|---|---|---|
| 25 | **QIO** | 27 | 5,103 | `main/…/common/content/qio`, `tile/qio`, `api/inventory/qio`, `client/gui/qio` | `content/qio/QIOFrequency.java:69` (extends `Frequency`), `QIODriveData.java`, `QIOGlobalItemLookup.java`, `TileEntityQIODriveArray.java` | frequency, menus, packets, data components | `AbstractContainerMenu`, payloads, `SavedData` |
| 26 | **Digital miner** | 7 | 686 | `main/…/common/content/miner` + `tile/machine/TileEntityDigitalMiner.java:134` | `MinerFilter.java`, `MinerRegionCache.java`, `ThreadMinerSearch.java` | filters, chunk loading | `ChunkMap`/chunk tickets, `Level` block reads |
| 27 | **Teleporters / Entangloporter** | 6 | 1,610 | `content/teleporter`, `content/entangloporter`, `tile/TileEntityTeleporter.java:102`, `tile/TileEntityQuantumEntangloporter.java` | `TeleporterFrequency.java`, `InventoryFrequency.java` (309) | frequency, security, menus | `player.connection.teleport(...)` and `Entity.teleportTo` (`tile/TileEntityTeleporter.java:431,433`), chunk tickets |
| 28 | **Lasers** | 6 | 1,101 | `main/…/common/tile/laser` | `TileEntityLaser.java:12`, `TileEntityLaserAmplifier.java`, `TileEntityLaserTractorBeam.java` | api (`api/lasers`), energy | laser "capability" (`api/lasers`), entity raycast |
| 29 | **Radiation** | 13 | 1,156 | `main/…/common/lib/radiation`, `api/radiation`, `capabilities/radiation` | `RadiationManager.java:40` (249), `Meltdown.java` (218), `PlayerExposure.java` | api, attachments | `AttachmentType` (per-chunk level data), `SavedData`, damage sources |
| 30 | **Security & frequency** | 23 | 2,324 | `main/…/common/lib/security`, `lib/frequency`, `capabilities/security` | `SecurityUtils.java:25` (230), `Frequency.java:23`, `TileComponentFrequency.java` (495), `FrequencyLookup.java` | api, helpers | `GameProfile`, `SavedData`, payloads for sync |
| 31 | **Robit & entities** | 9 | 1,410 | `main/…/common/entity` | `EntityRobit.java:138` (extends `PathfinderMob`), `EntityFlame.java`, `ai/*` | api, recipes (smelting), items | `PathfinderMob`, `Goal`, `EntityType` |
| 32 | **Standalone tiles** | 13 | 1,784 | `main/…/common/tile` (root) | `TileEntityBin.java`, `TileEntityPersonalStorage.java`, `TileEntityChargepad.java`, `TileEntityCardboardBox.java`, `TileEntityBoundingBlock.java`, `TileEntitySecurityDesk.java` | machine base, menus, security | `BlockEntity` |
| 33 | **Filters, tanks, assemblicator, oredictionificator** | 18 | 1,345 | `content/{filter,tank,assemblicator,oredictionificator}` | `FilterManager.java` (181), `TankMultiblockData.java` (218), `RecipeFormula.java` (178), `OredictionificatorFilter.java` (254) | menus, data components, recipes | `ItemStack` matching, tags |
| 34 | **Packets** | 99 | 4,773 | `main/…/common/network` (+`to_client`, `to_server`) | `PacketHandler.java:72` (185), `PacketGuiInteract.java` (383), `to_client/container/property/*` (13 files) | menus, machine base, security, qio | `CustomPacketPayload`, `IPayloadContext`, `PacketDistributor` |
| 35 | **GUIs** | 264 | 22,686 | `main/…/client/gui` | `GuiMekanism.java:60` (883), `element/GuiElement.java:48` (714), `element/window/*` (1,542), `element/gauge/*` (1,104), `machine/*` (2,294) | menus, packets, machine base, client render, security | `AbstractContainerScreen`, `Renderable`, `GuiGraphicsExtractor`, `ScreenRectangle` |
| 36 | **Client rendering** | 84+28+33 | 8,121 + 2,395 + 2,644 | `client/render`, `client/model`, `client/recipe_viewer`, `client/sound`, `client/particle` | `render/RenderResizableCuboid.java` (673), `render/armor/MekaSuitArmor.java` (621), `render/tileentity/*` (1,996), `model/blockstate/TransmitterBlockStateModel.java` (357) | api, registration, helpers | `BlockEntityRenderer`, `EntityRenderer`, `ModelData`, `RenderPipelines`, `ParticleEngine`, `SoundInstance` |
| 37 | **Client root** | 20 | 2,205 | `main/…/client` | `ClientRegistration.java` (600+), `key/MekKeyHandler.java`, `pip/CompassPiP.java` | gui, client render, registration | `RegisterMenuScreensEvent`, `RegisterKeyMappingsEvent`, `RegisterClientReloadListenersEvent` |
| 38 | **Integration glue in main** | 46 | 3,019 | `main/…/common/integration` | `computer/ComputerCapabilityHelper.java`, `computer/annotation/ComputerMethod.java`, `lookingat/*` | api, machine base, menus | the computer-mod annotations consumed by `integration/*` |

Not mapped into a row: `main/…/common/content/blocktype` is #15; `content/{gear,tank,filter,…}` are folded
into #20/#33/#24; the nine root files (`Mekanism.java:138` 434, `MekanismLang.java` 911,
`CommonWorldTickHandler.java` 91, `IncompleteRecipeScanner.java` 50, `ReloadListener.java` 13, …) total
2,070 and belong to #2/#5.

### 2.7 Optional modules

| # | Subsystem | Files | Lines | Where | Content | Depends on |
|---|---|---:|---:|---|---|---|
| 39 | **Generators** | 147 | 10,940 | `generators/java/mekanism/generators` | heat/gas/bio/solar/advanced-solar/wind generators (6), turbine, fission reactor, fusion reactor (`content/{fission,fusion,turbine}`), its own registries/config/GUIs | main (#16–#22, #24) |
| 40 | **Tools** | 46 | 3,344 | `tools/java/mekanism/tools` | osmium/bronze/steel/refined-glowstone/refined-obsidian tool+armour sets, paxels, config | main (#20, #24) |
| 41 | **Additions** | 94 | 5,058 | `additions/java/mekanism/additions` | plastic blocks, glow panels, balloons, obsidian TNT, 7 baby mobs (`entity/baby/EntityBaby*.java` + `BabyType`), voice/server chatter | main |
| 42 | **Integrations** | 266 | 15,103 | `integration/*` | `crafttweaker` 5,318 / 89, `jei` 3,626 / 54, `emi` 2,698 / 46, `projecte` 1,241 / 22, `framedblocks` 570, `computer_craft` 419, `jade` 277, `the_one_probe` 269, `wthit` 261, `open_computers` 245, `curios` 132, `recipe_stages` 30, `nerb` 17 | main + the target mod |

## 3. Dependency-ordered port sequence

### 3.1 The one real cycle

`registries/*` imports `tile/machine` and friends (132 edges registration→machines), and machines import
`registries/MekanismBlocks` (43 edges). Java gets away with it because static init order is fixed by class
loading. In Rust this must be broken deliberately: **declare every registry key early, fill each entry from
the package that owns the content.** Concretely, `MekanismBlocks.ENRICHMENT_CHAMBER`
(`registries/MekanismBlocks.java:281-294`) needs `BlockFactoryMachine`, `MekanismBlockTypes.ENRICHMENT_CHAMBER`
(`:165-169`), `MekanismTileEntityTypes.ENRICHMENT_CHAMBER` (`:253`) and
`MekanismContainerTypes.ENRICHMENT_CHAMBER` (`:120`) — four tables in two packages, and every one of them
also refers back. A second cycle: capability containers import the tiles that use them
(`capabilities/energy/MachineEnergyContainer.java:14` → `tile/base/TileEntityMekanism`). In Rust those become
Part implementations on the machine, not separate classes.

### 3.2 Order

Each step lists what it must be preceded by. "∥" means it can run beside its neighbours.

0. **Nothing.** `api/*` has zero outward `mekanism.*` imports — it is a clean bottom layer.
1. `api` primitives (#1), container API (#1's resource/energy/chemical/heat/inventory), gear/module config API
   (#24's `api/gear`), security/radiation/robit API (#29, #30, #31's interfaces).
2. ∥ **config** (#3), **helpers** (#5), **tiers** (`tier/*`, 1,106), **registration framework**
   (`registration/*`, 2,342 — the deferred-register analogues, not the content tables).
3. **Energy** (#6), **chemicals** (#7), **fluids** (#8), **heat** (#9), **capability plumbing** (#10).
   Containers before machines: `TileEntityMekanism` constructs its handler managers in its constructor
   (`TileEntityMekanism.java:271-330`).
4. **Data components** (#4) — needs container types (`component/containers/*`) and energy/resource stacks.
5. **Recipes** (#11) — needs api, data components, registration. Its lookup caches
   (`common/recipe/lookup/cache/*`) are used by `TileEntityRecipeMachine`, so this must land before #16.
6. **Slots** (#12) then **menus** (#13) — menus need slots and packets; packets need menus (a genuine
   two-way edge, 45↔52 edges). Do it as one package pair with an agreed payload enum.
7. **Security & frequency** (#30) — `TileComponentSecurity` and `TileComponentFrequency` are constructed by
   `TileEntityMekanism` (`:329`, `:324`; frequency field `:219`).
8. **Block base** (#14), **block types** (#15), **machine base** (#16), **machine components** (#17).
9. **Packets** (#34) — the transport for menus, tiles and networks.
10. **GUIs** (#35) — needs menus, packets, machine base. Element framework strictly before screens.
11. **Concrete machines** (#18), **factories** (#19) — all of them can go in parallel once 8–10 land.
12. **Transmitters & networks** (#21) — needs blocks, capability plumbing, machine base; independent of
    recipes.
13. **Multiblocks** (#22) — needs machine base and block types; the four multiblock *implementations* need
    fluids/chemicals/energy.
14. **Items/tools** (#20), **module system + MekaSuit** (#24) — items need data components; modules need
    items and keybinds.
15. **Client rendering** (#36), **client root** (#37).
16. **Radiation** (#29), **QIO** (#25), **digital miner** (#26), **teleporters** (#27), **lasers** (#28),
    **standalone tiles** (#32), **filters/tanks** (#33), **robit** (#31) — parallel, each needs 8+12+13.
17. **Worldgen** (#23) — only needs blocks + registration; could even ship with the spike.
18. **Generators** (#39), then **Tools** (#40), then **Additions** (#41).
19. **Integrations** (#42) — JEI/EMI first (they are the recipe viewer the GUIs expect), the rest optional.

Rationale for putting recipes before machines, even though it is 19k lines: `TileEntityRecipeMachine`
(`tile/prefab/TileEntityRecipeMachine.java:43-44`) extends `TileEntityConfigurableMachine` and implements
`IRecipeLookupHandler`; 25 of the 34 machine classes import a recipe type. Porting machines against a stub
recipe system would mean rewriting all 34 twice.

## 4. Work packages

Each package is meant to be 2k–6k Java lines: one agent, one PR, with an interface the next layer can
compile against. `Needs` are the package IDs that must be merged first. `∥` marks packages that can run at
the same time as their neighbours in the same phase.

**62 packages**, median 3,473 lines, largest 5,874 (E12), none over 6k. They add up to about 212k lines
against 224,834 portable lines; the shortfall is the content tables in `common/registries/*` (5,945 lines),
which every package fills its own slice of, plus `api/datagen` (1,429) which is not ported. Packages under 2k are the machine batches (E1, E2, E4) and the
single-feature ones (E18, E19, E21, B2, B4, F7b, F8): their weight sits in the base packages, not in their
own files, and merging them would only hide that.

### Phase A — foundations

| ID | Package | Java | Lines | Files | Needs |
|---|---|---|---:|---:|---|
| A1 | API primitives: text, math, codec, functions, transaction, tier, upgrade, event, radial, lasers, root classes | `api/{text,math,codec,functions,transaction,tier,upgrade,event,radial,lasers}`, `api/*.java` | 4,243 | | — |
| A2 | Container API: resource, energy, heat, fluid, inventory + datamaps + chemical | `api/{resource,energy,heat,fluid,inventory,datamaps,chemical}` | 3,798 | | A1 |
| A3 | Gear/module config API + security/radiation/robit API | `api/{gear,security,radiation,robit}` | 3,927 | | A1 |
| A4 | Config system | `main/…/common/config` | 3,490 | 36 | A1 ∥ |
| A5 | Helpers I: `lib` (collection, codec, math, effect, radial, chunkloading, transaction) | `main/…/common/lib` minus the systems below | 3,641 | | A1 ∥ |
| A6 | Helpers II: `util/*` (MekanismUtils 671, WorldUtils 739, 25 more) | `main/…/common/util` | 3,759 | 27 | A1 ∥ |
| A7 | Tiers, upgrades, base interfaces, `MekanismLang`, `Mekanism.java` | `common/tier`, `common/upgrade`, `common/base`, `MekanismLang.java`, `Mekanism.java` | 3,747 | | A4, A5 |
| A8 | Registration framework (deferred register + registry-object analogues; no content) | `common/registration` | 2,342 | 28 | A1 |
| A9 | Data components (73 files) | `common/component` | 5,425 | 73 | A2, A5 |

### Phase B — capability model and recipes

| ID | Package | Java | Lines | Needs | ∥ |
|---|---|---|---:|---|---|
| B1 | Capability plumbing + energy containers | `capabilities` root/`proxy`/`holder`/`resolver`/`merged` + `capabilities/energy` | 2,819 | A2, A5 | ∥ |
| B2 | Chemical, fluid, heat, item containers | `capabilities/{chemical,fluid,heat,item}`, `common/chemical`, `common/fluid` | 1,663 | A2 | ∥ |
| B3 | Security + frequency | `lib/security`, `lib/frequency` | 2,324 | A2, A5 | ∥ |
| B4 | Radiation | `lib/radiation`, `capabilities/radiation` | 1,156 | A2 | ∥ |
| B5 | Recipes I: `MekanismRecipe` and the 25 root types (2,320), `vanilla_input` (465), `inputs` (322), `outputs` (349) | `api/recipes/*.java`, `api/recipes/{vanilla_input,inputs,outputs}` | 3,456 | A2, A9 | ∥ |
| B5b | Recipes II: the 42 concrete recipe classes (`basic/`, 3,461) and the ingredient types (`ingredients/`, 2,037) | `api/recipes/{basic,ingredients}` | 5,498 | B5 | after B5 |
| B6 | Recipes III: caches (1,483), displays (1,211), book categories (2,374) | `api/recipes/{cache,display,book}` | 5,068 | B5, B5b | after B5 |
| B7 | Recipe lookup caches + type registry | `common/recipe` | 5,183 | B5b, B6, A8 | after B6 |
| B8 | Slots & item handlers | `inventory/slot`, `lib/inventory`, `capabilities/item`, `inventory/warning` | 3,153 | A2, A9 | ∥ |
| B9 | Menus, sync, container types | `inventory/container` (+`access`) | 5,806 | B7, B8 | after B8 |

### Phase C — blocks, machine core, transport

| ID | Package | Java | Lines | Needs | ∥ |
|---|---|---|---:|---|---|
| C1 | Block base, states, attributes, prefab blocks | `common/block` minus `transmitter`, `block/attribute`, `block/states` | 3,556 | A5, B3 | ∥ |
| C2 | Block types / machine kinds | `common/content/blocktype` + `item/block` (782) | 2,026 | C1 | after C1 |
| C3 | Machine base hierarchy | `tile/base`, `tile/prefab`, `tile/interfaces` | 4,148 | B1–B7, B9, C1, C2 | after C2 |
| C4 | Machine components | `tile/component` (+`config/`) | 2,450 | B3, C3 | after C3 |
| C5 | Packets | `common/network` | 4,773 | B9, C3, B3 | after C3 |

### Phase D — UI

| ID | Package | Java | Lines | Needs | ∥ |
|---|---|---|---:|---|---|
| D1 | GUI element core + windows + tabs | `client/gui/element/GuiElement.java` (714), `element/window` (1,542), `element/tab` (1,096) | 3,352 | C5 | ∥ |
| D2 | Gauges, bars, progress, graphs | `client/gui/element/{gauge,bar,progress,graph}` | 2,341 | D1 | ∥ |
| D3 | Buttons, item slots, text | `client/gui/element/{button,slot,text}` | 2,147 | D1 | ∥ |
| D3b | The rest of the element library: scroll panes, dropdowns and the 9 other root widgets, custom controls and module-config UIs, filter windows and their nested panels — everything in `client/gui/element` not in D1–D3 | `client/gui/element/{scroll,custom,state}` + root element files + nested `window/filter`, `custom/module`, `tab/window` | 5,861 | D1 | ∥ |
| D4 | Screen base (`GuiMekanism` 883, `GuiMekanismTile`, `VirtualSlotContainerScreen`, `IGuiWrapper`, `GuiUtils`) | `client/gui` root (29 files) | 3,781 | D1, C5, B9 | after D1 |
| D5 | Machine/QIO/robit/recipe-book/item screens | `client/gui/{machine,recipe_book,qio,robit,item,tooltip}` | 5,204 | D2–D4, B7 | after D4 |

### Phase E — features (all parallel after C/D as noted)

| ID | Package | Java | Lines | Needs |
|---|---|---|---:|---|
| E1 | Simple processing machines: `TileEntityEnergizedSmelter` (32), `EnrichmentChamber` (32), `Crusher` (32), `OsmiumCompressor` (32), `PrecisionSawmill` (182), `Combiner` (185), `MetallurgicInfuser` (256) | `tile/machine` (7 files) | 751 | C4, B7, D5 |
| E2 | Chemical machines: `ChemicalInjectionChamber` (38), `PurificationChamber` (38), `ChemicalOxidizer` (179), `ChemicalCrystallizer` (180), `ChemicalInfuser` (216), `ChemicalWasher` (219), `ChemicalDissolutionChamber` (261), `IsotopicCentrifuge` (197) | `tile/machine` (8 files) | 1,328 | E1 |
| E3 | The rest of the machines: pump (442), electrolytic separator (438), fluidic plenisher (348), dimensional stabilizer (340), rotary condensentrator (320), nutritional liquifier (299), pressurized reaction chamber (261), nucleosynthesis (254), oredictionificator (233) + `content/oredictionificator`, painting machine (226), pigment mixer (221), solar neutron activator (213), resistive heater (210), pigment extractor (184), seismic vibrator (157), fuelwood heater (126) | `tile/machine` (16 files), `content/oredictionificator` | 4,272 | E1 |
| E3b | Digital miner (1,494) + formulaic assemblicator (888) with `content/miner` (686) and `content/assemblicator` (178) | `tile/machine` (2 files), `content/{miner,assemblicator}` | 3,246 | C4, B9, E21 |
| E4 | Factories | `tile/factory`, `content/blocktype/{Factory,FactoryType}.java` | 1,874 | C4, E1 |
| E5 | Network core: `lib/transmitter` (1,728), `lib/distribution` (298), `content/network` 5 network kinds (572) | `lib/transmitter`, `lib/distribution`, `content/network` | 2,598 | C3, B1 |
| E6 | Cables, pipes, tubes + transmitter blocks/tiles | `content/network/transmitter`, `tile/transmitter`, `block/transmitter` | 4,274 | E5 |
| E7 | Logistical transporters + recipe transfer | `content/transporter`, `lib/recipetransfer` | 2,213 | E5, B7 |
| E8 | Multiblock framework | `lib/multiblock`, `tile/multiblock` | 3,563 | C4, A9 |
| E9 | Multiblock implementations: boiler, induction matrix, evaporation, SPS, dynamic tank | `content/{boiler,matrix,evaporation,sps,tank}` | 2,374 | E8, B2 |
| E10 | Client render: BERs, transmitter models, block/item models | `client/render/{tileentity,transmitter}`, `client/model` | 5,018 | E6, C4 |
| E11 | Client render: armour (775), items (695), render lib (570), outlines (454), HUD (330), entities (232), the 12 root renderers (2,286) | `client/render` root + `{armor,item,lib,outline,hud,entity,data,layer}` | 5,498 | E10 |
| E12 | Client misc: recipe-viewer glue (2,644), sound (669), particles (356), and the 20 `client` root files — `ClientRegistration`, `ClientRegistrationUtil`, keybinds, PiP (2,205) | `client/recipe_viewer`, `client/sound`, `client/particle`, `client/*.java`, `client/{key,pip}` | 5,874 | E10, D5 |
| E13 | Items core (block items are in C2) | `common/item` root (1,645), `interfaces` (626), `predicate` (80), `loot` (96) | 2,447 | A9, C1 |
| E14 | Tools/armour items (`ItemScubaTank`, `ItemJetpack`, `ItemAtomicDisassembler`, `ItemConfigurator`, …) | `common/item/gear` minus the MekaSuit/MekaTool classes + `content/gear/mekatool` | 2,615 | E13, E15 |
| E15 | Module system, MekaSuit, MekaTool | `content/gear` root (1,471) + `mekasuit` (1,338) + `ItemMekaSuitArmor` (483) + `ItemMekaTool` (456) | 3,748 | E13, A3 |
| E16 | QIO (logic; its 793 lines of screens are in D5) | `content/qio`, `tile/qio`, `api/inventory/qio` | 4,310 | B9, C5, B3 |
| E17 | Standalone tiles + lasers | `tile` root (1,784), `tile/laser` (1,101) | 2,885 | C4, B9 |
| E18 | Teleporters / Entangloporter | `content/{teleporter,entangloporter}`, 2 tiles | 1,610 | B3, E16 |
| E19 | Robit | `common/entity` (1,410), `api/robit` (261) | 1,671 | E13, C4 |
| E20 | Worldgen: ore features, retrogen, ore blocks | `common/world`, `common/resource` | 1,751 | C1, A8 |
| E21 | Filters & tanks | `content/{filter,tank}` | 1,345 | B9 |
| E22 | Commands (1,259), advancements (664), tags (378), service (42) | `common/command`, `common/advancements`, `common/tags`, `common/service` | 2,343 | C3 |

### Phase F — optional modules

| ID | Package | Java | Lines | Needs |
|---|---|---|---:|---|
| F1 | Generators I: registries, config, blocks, items, the 6 simple generators, turbine (959) and their client models/screens | `gen/…/generators/{common,client}` minus fission/fusion | ~5,600 | E1–E9 |
| F2 | Generators II: fission (952 data + 688 tile) + fusion (749 + 527) + their client half | `gen/…/generators/common/content/{fission,fusion}`, `tile/{fission,fusion}` | ~5,340 | F1, E9 |
| F3 | Tools module | `tools/java` | 3,344 | E14 |
| F4 | Additions | `additions/java` | 5,058 | E13, E19 |
| F5 | JEI integration | `integration/jei` | 3,626 | E12 |
| F6 | EMI integration | `integration/emi` | 2,698 | E12 |
| F7 | CraftTweaker integration (89 files) | `integration/crafttweaker` | 5,318 | E1 |
| F7b | ProjectE + framedblocks | `integration/{projecte,framedblocks}` | 1,811 | E1 |
| F8 | NN probes: Jade, TOP, WTHIT, CC, OC, Curios | `integration/{jade,the_one_probe,wthit,computer_craft,open_computers,curios}` | 1,600 | E12 |

Screen files for QIO, the miner and the Robit live in D5, so E16/E17/E19 count their logic only.
E1 and E2 are below the 2k target on purpose: the four 32-line machine classes are one-liners because the
work sits in C3, and E1 is where the spike's Enrichment Chamber lands, so it doubles as integration proof.

Parallel groups: A4/A5/A6; B1–B8; C1 then C2–C5; D1 then D2/D3/D3b, then D4/D5; all of E after their `Needs`;
F1→F2 and F3/F4 in parallel.

## 5. The spike's exact classes

`osmium ore (worldgen) → Enrichment Chamber → Universal Cable → Basic Energy Cube`.
Counts are `wc -l`. The full transitive set that cannot be stubbed is **123 files / 19,564 lines**: 12,441
the four feature groups, 3,461 the recipe machinery the chamber needs, 3,662 menus and the GUI element base.
Only the last two are pure infrastructure that later packages reuse rather than rewrite.

### 5.1 Osmium ore + worldgen — 24 files, 1,863 lines

| File | Lines | Role |
|---|---:|---|
| `main/…/common/block/BlockOre.java` | 40 | the block; only adds a description key and `getExpDrop` |
| `main/…/common/block/BlockMekanism.java` | 305 | block base: `EntityBlock`, block entity creation, wrench/rotate |
| `main/…/common/block/prefab/BlockBase.java` | 136 | extends `BlockMekanism`, implements `ITypeBlock`: gives the block its `BlockType` (`:40`) |
| `main/…/common/resource/ore/OreType.java` | 115 | the ore table: `OSMIUM(...)` with 3 vein configs, `:20-24` |
| `main/…/common/resource/ore/BaseOreConfig.java` | 16 | one vein: count, discard-chance, size, height shape/range |
| `main/…/common/resource/ore/OreAnchor.java` | 17 | absolute/above-bottom/below-top anchors |
| `main/…/common/resource/ore/OreBlockType.java` | 7 | stone + deepslate pair |
| `main/…/common/resource/PrimaryResource.java` | 98 | the 7 primary resources (`IRON`, `GOLD`, `OSMIUM`, `COPPER`, `TIN`, `LEAD`, `URANIUM`), registry suffix, block info |
| `main/…/common/resource/BlockResourceInfo.java` | 86 | per-metal block properties/colour |
| `main/…/common/resource/ResourceType.java` | 48 | raw/ingot/dust/… variants |
| `main/…/common/resource/IResource.java` | 10 | interface |
| `main/…/common/world/ResizableOreFeature.java` | 215 | the actual `Feature`; replaces blocks per `targets` |
| `main/…/common/world/ResizableDiskFeature.java` | 90 | sibling feature used by other ores |
| `main/…/common/world/GenHandler.java` | 144 | retrogen: replays placed features into existing chunks |
| `main/…/common/world/RetrogenFeaturePlacer.java` | 68 | placement context for the replay |
| `main/…/common/world/QueuedRegenLevelData.java` | 84 | `SavedData` queue of chunks to regenerate |
| `main/…/common/world/DisableableFeaturePlacement.java` | 54 | config switch |
| `main/…/common/world/ConfigurableConstantInt.java` | 65 | `IntProvider` |
| `main/…/common/world/ConfigurableUniformInt.java` | 39 | `IntProvider` |
| `main/…/common/world/height/ConfigurableHeightProvider.java` | 88 | `HeightProvider` |
| `main/…/common/world/height/ConfigurableHeightRange.java` | 32 | range |
| `main/…/common/world/height/ConfigurableVerticalAnchor.java` | 52 | anchor |
| `main/…/common/world/height/AnchorType.java` | 34 | registry key |
| `main/…/common/world/height/HeightShape.java` | 20 | trapezoid/uniform |

**Generated, not ported:** `datagen/generated/mekanism/data/mekanism/worldgen/feature/ore_osmium_{upper,middle,small}.json`
and `.../placed_feature/` — the `mekanism:ore` feature with `ore_type: {type: osmium, index: N}` and the two
target states. The registration happens in `registries/MekanismFeatureTypes.java`,
`MekanismPlacementModifiers.java`, `MekanismHeightProviderTypes.java`, `MekanismIntProviderTypes.java`, and
the block entries are generated in a loop at `registries/MekanismBlocks.java:226-228` /
`registerOre` at `:1212-1223` (stone + `deepslate_` variant). Ore tags: `common/tags/MekanismTags.java:41-48`.
`BlockOre` adds no drop logic — the drops are loot tables
(`datagen/generated/mekanism/data/mekanism/loot_table/blocks/osmium_ore.json`).

### 5.2 Enrichment Chamber — 19 files, 4,588 lines (+ 23 recipe files, 3,461 lines)

| File | Lines | Role |
|---|---:|---|
| `main/…/common/tile/machine/TileEntityEnrichmentChamber.java` | 32 | the whole machine: two overrides (`:20`, `:26-31`) |
| `main/…/common/tile/prefab/TileEntityElectricMachine.java` | 157 | input/output handlers, energy, ticks-required |
| `main/…/common/tile/prefab/TileEntityProgressMachine.java` | 84 | progress + `ProgressRecipeCacheLookupMonitor` |
| `main/…/common/tile/prefab/TileEntityRecipeMachine.java` | 281 | recipe errors, xp containment, recheck timer |
| `main/…/common/tile/prefab/TileEntityConfigurableMachine.java` | 63 | adds side config + ejector |
| `main/…/common/tile/base/TileEntityMekanism.java` | 1,552 | the machine base: capability managers, components, redstone, sound, security, frequency, bounding, save/load |
| `main/…/common/tile/base/CapabilityTileEntity.java` | 128 | capability resolver plumbing |
| `main/…/common/tile/base/TileEntityUpdateable.java` | 31 | `BlockEntity` + update packet + save throttling |
| `main/…/common/block/prefab/BlockFactoryMachine.java` | 30 | block |
| `main/…/common/block/prefab/BlockTile.java` | 167 | tile block base |
| `main/…/common/content/blocktype/BlockType.java` | 171 | block-type descriptor |
| `main/…/common/content/blocktype/BlockTypeTile.java` | 80 | tile variant |
| `main/…/common/content/blocktype/Machine.java` | 53 | machine builder |
| `main/…/common/content/blocktype/FactoryType.java` | 85 | `ENRICHING(...)`, `:32` |
| `main/…/common/item/block/MekanismBlockItem.java` | 42 | block item |
| `main/…/common/tile/component/TileComponentConfig.java` | 455 | side config |
| `main/…/common/tile/component/TileComponentEjector.java` | 543 | auto-eject |
| `main/…/common/tile/component/TileComponentUpgrade.java` | 302 | upgrades |
| `main/…/common/tile/component/TileComponentSecurity.java` | 167 | owner/trusted |

Registry entries: `registries/MekanismBlocks.java:281-294` (block + attached energy capability),
`MekanismBlockTypes.java:165-169` (builder: factory type, GUI, sound, tier),
`MekanismTileEntityTypes.java:253`, `MekanismContainerTypes.java:120`, sound
`MekanismSounds.java:26`, config `UsageConfig.java:51`, text `MekanismLang.java:775`.

Recipe machinery it cannot stub (23 files, 3,461 lines):
`api/recipes/{MekanismRecipe 78, SingleInputRecipe 176, ItemStackToItemStackRecipe 64,
basic/BasicEnrichingRecipe 42, book/EnrichingBookCategory 96, cache/CachedRecipe 627,
cache/OneInputCachedRecipe 64, cache/ICachedRecipeHolder 117, inputs/IInputHandler 80,
inputs/InputHelper 140, outputs/IOutputHandler 29, outputs/OutputHelper 317}` and
`common/recipe/{MekanismRecipeType 414, IMekanismRecipeTypeProvider 70}`,
`common/recipe/lookup/{IRecipeLookupHandler 157, ISingleRecipeLookupHandler 64}`,
`common/recipe/lookup/cache/{AbstractInputRecipeCache 95, InputRecipeCache 93, SingleInputRecipeCache 186}`,
`common/recipe/lookup/cache/type/{BaseInputCache 85, ItemInputCache 69}`,
`common/recipe/lookup/monitor/{RecipeCacheLookupMonitor 339, ProgressRecipeCacheLookupMonitor 59}`.

Screen: `ClientRegistration.java:453` registers `GuiElectricMachine` (40 lines) for the container; that
screen is 100 % element framework, so D1–D4 (§4) are already needed here.

### 5.3 Universal Cable — 25 files, 4,345 lines

| File | Lines | Role |
|---|---:|---|
| `main/…/content/network/transmitter/UniversalCable.java` | 242 | the transmitter: buffer, pull/push, upgrade data |
| `main/…/content/network/transmitter/Transmitter.java` | 710 | base: connections, redstone, save/load, client sync |
| `main/…/content/network/transmitter/BufferedTransmitter.java` | 198 | buffer + network share |
| `main/…/content/network/transmitter/BufferedResourceTransmitter.java` | 267 | resource variant |
| `main/…/content/network/EnergyNetwork.java` | 183 | the network: pooled energy container, tick |
| `main/…/lib/transmitter/DynamicNetwork.java` | 285 | network topology, merge/split, capacity |
| `main/…/lib/transmitter/DynamicBufferedNetwork.java` | 234 | buffered network |
| `main/…/lib/transmitter/TransmitterNetworkRegistry.java` | 414 | global registry, tick loop, client sync |
| `main/…/lib/transmitter/ConnectionType.java` | 73 | NONE/PUSH/PULL/NORMAL |
| `main/…/lib/transmitter/TransmissionType.java` | 76 | ENERGY/FLUID/CHEMICAL/ITEM/HEAT |
| `main/…/lib/transmitter/CompatibleTransmitterValidator.java` | 102 | can two transmitters join? |
| `main/…/lib/transmitter/INetworkDataHandler.java` | 26 | client data |
| `main/…/lib/transmitter/acceptor/AcceptorCache.java` | 144 | per-side capability cache |
| `main/…/lib/transmitter/acceptor/NetworkAcceptorCache.java` | 116 | dedup by network |
| `main/…/tile/transmitter/TileEntityTransmitter.java` | 440 | the block entity: shape, connections, placement |
| `main/…/tile/transmitter/TileEntityResourceTransmitter.java` | 140 | resource tile base |
| `main/…/tile/transmitter/TileEntityUniversalCable.java` | 153 | cable tile (tier → block) |
| `main/…/block/transmitter/BlockTransmitter.java` | 181 | block: connection shape, `useShapeForLightOcclusion` |
| `main/…/block/transmitter/BlockSmallTransmitter.java` | 54 | small (cable/pipe/tube) |
| `main/…/block/states/TransmitterType.java` | 31 | `UNIVERSAL_CABLE(Size.SMALL)` |
| `main/…/tier/CableTier.java` | 82 | 8k/128k/1M/8M long capacity |
| `main/…/capabilities/energy/BasicEnergyContainer.java` | 153 | the cable's buffer |
| `main/…/upgrade/transmitter/{TransmitterUpgradeData,ResourceTransmitterUpgradeData,UniversalCableUpgradeData}.java` | 41 | wrench upgrade |

Registry: `MekanismBlocks.java:954` (`registerUniversalCable`), `MekanismBlockTypes.java:873`,
`MekanismTileEntityTypes.java:510-513`, block tint `tile/transmitter/LogisticalTransporterBlockTintSource.java`,
BER `ClientRegistration.java:316-317` → `client/render/transmitter/RenderUniversalCable.java`.

### 5.4 Basic Energy Cube — 15 files, 1,645 lines

| File | Lines | Role |
|---|---:|---|
| `main/…/common/tile/TileEntityEnergyCube.java` | 205 | tier, charge slot, side state model data, upgrade |
| `main/…/common/block/BlockEnergyCube.java` | 173 | block: tier, comparator, `CubeSideState` |
| `main/…/common/item/block/ItemBlockEnergyCube.java` | 78 | item: charge/ discharge on right-click |
| `main/…/common/tier/EnergyCubeTier.java` | 98 | 5k/10k/25k/75k/creative, `:27-32` |
| `main/…/common/capabilities/energy/EnergyCubeEnergyContainer.java` | 61 | the container |
| `main/…/common/component/containers/energy/ComponentBackedEnergyCubeContainer.java` | 50 | component-backed variant |
| `main/…/common/component/containers/energy/EnergyContainerBuilder.java` | 294 | builder used by machine tiers |
| `main/…/common/upgrade/EnergyCubeUpgradeData.java` | 29 | wrench data |
| `main/…/client/gui/GuiEnergyCube.java` | 45 | screen |
| `main/…/client/render/tileentity/RenderEnergyCube.java` | 63 | BER + side state |
| `main/…/client/model/blockstate/EnergyCubeModel.java` | 164 | blockstate model |
| `main/…/client/model/energycube/EnergyCubeBaseGeometry.java` | 177 | geometry |
| `main/…/client/model/energycube/EnergyCubeBaseLoader.java` | 36 | loader |
| `main/…/client/model/energycube/EnergyCubeBaseUnbakedModel.java` | 23 | unbaked model |
| `main/…/client/render/item/block/RenderEnergyCubeItem.java` | 149 | item renderer |

Registry: `MekanismBlocks.java:948` (`registerEnergyCube`),
`MekanismBlockTypes.java:852` (`createEnergyCube`), `MekanismTileEntityTypes.java:575`,
`MekanismContainerTypes.java` (ENERGY_CUBE), `MekanismDataComponents.java` (energy storage on the item).

### 5.5 Shared base the spike also drags in — 17 files, 3,662 lines

`main/…/common/inventory/container/MekanismContainer.java` (700),
`container/tile/MekanismTileContainer.java` (109), `container/TileContainerProvider.java` (30),
`container/sync/dynamic/ContainerSync.java` (17), `container/sync/ISyncableData.java` (21),
`container/sync/SyncableInt.java` (57); `main/…/client/gui/GuiMekanism.java` (883),
`GuiMekanismTile.java` (103), `VirtualSlotContainerScreen.java` (185), `IGuiWrapper.java` (105),
`machine/GuiElectricMachine.java` (40), `element/GuiElement.java` (714), `element/slot/GuiSlot.java` (387),
`element/bar/GuiVerticalPowerBar.java` (49), `element/progress/GuiProgress.java` (139),
`element/progress/IProgressInfoHandler.java` (23); `common/capabilities/Capabilities.java` (100).

Outside that count, because they are whole-mod files that work package A5/A6/A7/#2 pays for anyway, the
spike also links: `common/Mekanism.java` (434), `common/MekanismLang.java` (911),
`common/util/MekanismUtils.java` (671), `common/util/WorldUtils.java` (739),
`common/block/attribute/Attribute.java` (132), `Attributes.java` (182), `common/tags/MekanismTags.java` (375),
`common/base/TagCache.java` (232), the config classes, and the registry tables (§3.1) — about 3,700 more
lines of dependencies, none of them spike-specific.

The measurable spike surface: **19,564 lines of Java that must exist**, being 1,863 (osmium ore + worldgen)
+ 4,588 (chamber + machine base) + 3,461 (recipe machinery the chamber needs) + 4,345 (cable + network)
+ 1,645 (energy cube) + 3,662 (menus/GUI element base). The four feature groups alone are 12,441; the rest
is infrastructure that later packages reuse rather than rewrite. That is agent-months, not one agent-week —
which is exactly what a spike is for.

## 6. Where the port will hurt

1. **Registration cycle** (§3.1). Java's static ordering hides it; Rust will not. Decide the ownership rule
   before Phase C, or every package will fight the content tables.
2. **Long amounts.** `BasicEnergyContainer` stores `long` (`capabilities/energy/BasicEnergyContainer.java:21`
   `SnapshotJournal<Long>`), energy cube tiers go to `Long.MAX_VALUE`, and every Mekanism resource container
   is long (`api/resource/IResourceContainer.java:24`, `LargeResourceStack.java:31`,
   `BasicResourceContainer.java:128 capacityAsLong`). Sunrise's parts are `u32`:
   `EnergyHandler::amount` returns `u32` (`sunrise/crates/sunrise-mod-api/src/parts/energy.rs:35`),
   `ResourceHandler::amount`/`capacity` return `u32`
   (`sunrise/crates/sunrise-mod-vocab/src/content/resource.rs:506,510`). Recorded in `gaps.md`.
3. **99 network files, 60 payload-bearing in `main`** (`grep -l CustomPacketPayload|IPayloadContext`), with
   `common/network/to_client/container/property/*` alone 13 files of per-type property sync. Sunrise's
   payload part is one hook surface; Mekanism's `TileEntityUpdateable` batches tile updates itself
   (`PacketUpdateTile`, `MekanismTileContainer`'s sync). Expect to design one tile-sync codec rather than
   port 99 payloads.
4. **22,686 lines of GUI.** The element framework (13,701) is a mini immediate-mode widget library on
   `AbstractWidget`; it is the single most mechanical package in the port and the least parallelisable after
   D1, because every screen composes elements.
5. **3,522 recipe JSONs** and 10,311 generated JSON files total. The loader must be generic and data-driven
   before any machine is testable.
6. **`TileEntityMekanism` is 1,552 lines** and is the junction of recipes, menus, capabilities, components,
   security, frequency, sound, radiation and computers. It is the highest-risk single file; port it as
   several Rust impl blocks/parts, not one struct with 40 fields.

Good news, measured: the mod contains **one** `@Mixin` in the whole tree
(`datagen/main/java/mekanism/datagen/mixin/PersistingMekanismDatagenCache.java`, a datagen cache), so there
is no coremod/bytecode-patching surface to reimplement — everything is capabilities, components, events and
its own block entities.

## 7. Gaps found while mapping

See `docs/gaps.md` under `## map`. The two that shape the whole port are the `u32` vs `long` container
amounts above; everything else this task saw has a plausible Sunrise surface already
(`parts/{energy,capabilities,menus,payloads,block_entities,features}.rs`), with one open question: whether
chemical **data map** attributes (`api/datamaps/chemical/attribute/*`) have a Sunrise equivalent, or have to
become part of the chemical registry's own value type. That is worth answering before B2.
