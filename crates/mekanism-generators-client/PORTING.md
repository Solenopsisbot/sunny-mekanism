# Porting ledger: package F1c — the generators' client half

Upstream: `mekanism-src/src/generators/java/mekanism/generators/client`
(Mekanism 10.8.0, branch `26.3`). MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts with
Mekanism's notice.

Package F1c of [../docs/mekanism-map.md](../docs/mekanism-map.md) §4, row F1, the client half:
`client/gui` (minus fission and fusion), `client/gui/element`, `client/render`, `client/model`,
`client/` root and `client/recipe_viewer/alias`. Rust lives in `crates/mekanism-generators-client`.

Method for the counts:

```sh
cd mekanism-src/src/generators/java/mekanism/generators/client
wc -l GeneratorsClient.java GeneratorsClientRegistration.java GeneratorsSpecialColors.java \
      gui/Gui{Bio,Heat,Gas,Solar,Wind}Generator.java gui/GuiIndustrialTurbine.java gui/GuiTurbineStats.java \
      gui/element/{GuiStateTexture,GuiTurbineTab}.java render/Render{BioGenerator,WindGenerator}.java \
      render/Render{IndustrialTurbine,TurbineRotor}.java render/item/RenderWindGeneratorItem.java \
      model/{ModelTurbine,FuelAssemblyBakedModel,GeneratorsModelCache}.java \
      recipe_viewer/alias/*.java | tail -1        # 1_488 Java lines
cd crates/mekanism-generators-client && find src -name '*.rs' | xargs wc -l | tail -1
```

The rest of `client/` is packages F2a's and F2b's: `GuiFissionReactor`, `GuiFissionReactorStats`,
`GuiFissionReactorLogicAdapter`, `GuiFusionReactorController`, `GuiFusionReactorFuel`,
`GuiFusionReactorHeat`, `GuiFusionReactorLogicAdapter`, `GuiFusionReactorStats`,
`element/GuiFissionReactorTab`, `element/GuiFusionReactorTab`, `element/button/ReactorLogicButton`,
`render/RenderFissionReactor`, `render/RenderFusionReactor` and `recipe_viewer/GeneratorsRVRecipeType`.

## 1. The shape, and why it is not Java's

Every generator screen is a `GuiMekanismTile` subclass that adds a handful of fixed-position
elements and calls its own tile for four or five numbers. Two things are missing that Java takes for
granted, and both are seams rather than problems:

- **The tiles.** The simple generators' tiles are package F1a's and the turbine's multiblock is
  F1b's, and neither is ported. A screen therefore reads its generator through a small trait
  ([`readout`]), the way package D5a's machine screens read a `MachineReadout`.
- **The client's own elements.** `GuiSideHolder` (the armour column on the left of all five
  single-block generators) is not in package D1's element kit, and neither are `GuiHeatTab` and
  `GuiWarningTab`. The first two are restated in [`element`] with their Java geometry; the side
  holder and the warning tab are places only, `LATER(D1)`/`LATER(B9)`.

| Mekanism | Here |
|---|---|
| `GuiBioGenerator`, `GuiGasGenerator`, `GuiHeatGenerator`, `GuiSolarGenerator`, `GuiWindGenerator` | [`simple`] |
| `GuiIndustrialTurbine`, `GuiTurbineStats` | [`turbine`] |
| `GuiStateTexture`, `GuiTurbineTab`, `GuiHeatTab` | [`element`] |
| each screen's `super(...)` and `dynamicSlots` | [`frames`] (`GENERATOR_SCREENS`, one `ScreenFrameSpec` a menu) |
| `RenderBioGenerator`, `RenderWindGenerator`, `RenderIndustrialTurbine`, `RenderTurbineRotor`, `RenderWindGeneratorItem` | [`render`] (`bio`, `wind`, `turbine`) |
| `GeneratorsModelCache`, `ModelTurbine` | [`model`] |
| `GeneratorsClientRegistration` | [`registration`]: the plan, one table per NeoForge event |
| `GeneratorsClient`, `GeneratorsSpecialColors` | [`client`] |
| `GeneratorsAliases`, `GeneratorsAliasMapping` | [`alias`]: the vocabulary and the mapping as rows |

Three consequences worth stating up front:

- **A screen is a frame plus an element list.** `frames::GENERATOR_SCREENS` declares the eight panels
  (the seven Java classes serve eight menus, because `GuiSolarGenerator` serves both solar
  generators), so a generator can be registered before its elements exist; `simple::*` and
  `turbine::*` add the elements to a `MekanismScreen` a caller has built. Package D4's
  `ScreenCatalog` has no seam for a package's elements yet (`docs/gaps/port-d5a.md`), so the join
  happens in the core crate, exactly as it does for the machine screens.
- **The readout is a trait per generator, not one machine struct.** Each generator answers different
  questions (a bio fuel tank and a generation rate, a cached fuel's energy density, three heat
  losses, a whole multiblock), and Java reaches them as fields rather than through one interface.
- **Config is a parameter.** `bioGeneration`, the turbine's three limits and
  `TurbineValidator.MAX_BLADES` are packages F1a's and F1b's, so the screen that needs one takes it
  as an argument ([`turbine::TurbineLimits`], the heat tab's unit) instead of reading it.

## 2. Where each Java file went

### The screens

| Mekanism | Lines | Target | Note |
|---|---:|---|---|
| `GuiBioGenerator` | 47 | `simple::bio_generator` | inner screen (48, 23, 80, 40), energy tab (`PRODUCING` of `bioGeneration`), power bar (164, 15, 52), fluid bar (7, 15, 4, 52) |
| `GuiGasGenerator` | 47 | `simple::gas_generator` | energy tab of `clampToLong(fuelDensity * used)`, chemical gauge WIDE (55, 18), power bar, the burn rate as the inventory label's right-hand line |
| `GuiHeatGenerator` | 61 | `simple::heat_generator` | energy tab of the production rate, fluid gauge WIDE (55, 18), power bar, heat tab (-26, 109, 26, 26), warning tab moved right |
| `GuiSolarGenerator` | 47 | `simple::solar_generator` | inner screen (40, 23, 96, 40), energy tab, power bar, state icon (18, 35) |
| `GuiWindGenerator` | 58 | `simple::wind_generator` | inner screen (48, 21, 80, 44) with the dark-red reason line, energy tab, power bar, state icon (18, 35) |
| `GuiIndustrialTurbine` | 116 | `turbine::industrial_turbine` | inner screen (50, 13, 126, 60), STAT tab (-26, 6), power bar (178, 13, 58), rate bar (40, 13), chemical gauge MEDIUM (6, 13), energy tab, inventory label ending at 99 |
| `GuiTurbineStats` | 74 | `turbine::turbine_stats` | MAIN tab, energy tab, nine lines at y 26, 40, 49, 58, 72, 81, 90, 104, 113 |
| `element/GuiStateTexture` | 31 | `element::StateTexture` | 16 by 16 holder, the icon inset two pixels each way |
| `element/GuiTurbineTab` | 62 | `element::TurbineTabButton` | inset tab, 26 by 18 at (-26, 6), white stripe, one button press |
| `gui/element/GuiHeatTab` (main mod's) | 61 | `element::HeatTab` | 26 by 26 at (-26, 109), icon per temperature unit, both buttons step it |

### The renderers and the models

| Mekanism | Lines | Target | Note |
|---|---:|---|---|
| `render/RenderBioGenerator` | 111 | `render::bio` | the fuel box per facing, 40 stages, `FACE_UP \| opposite(facing)` |
| `render/RenderWindGenerator` | 117 | `render::wind` | the pose (4.5 up, facing, angle), the rotor's light, the culling box |
| `render/RenderTurbineRotor` | 104 | `render::turbine` | the two blades and their indices, base speed 512, the blade-radius box |
| `render/RenderIndustrialTurbine` | 106 | `render::turbine` | the rotation advance, the steam's height, colour and light |
| `render/item/RenderWindGeneratorItem` | 121 | `render::wind::ItemState`/`submit_item` | 16 degrees a tick, the block's own model then the blades |
| `model/ModelTurbine` | 119 | `model` | the layer definition's four arms and the animation's offsets |
| `model/GeneratorsModelCache` | 14 | `model::GeneratorsModelCache` | one standalone model, resolved per resource load |
| `model/FuelAssemblyBakedModel` | 84 | not ported | the whole class is inside `/* TODO update this */`: upstream has no glow model to port |

### The root and the aliases

| Mekanism | Lines | Target | Note |
|---|---:|---|---|
| `client/GeneratorsClientRegistration` | 144 | `registration` | the plan (screens, renderers, layer, standalone model, special renderer, fluid models, atlas, client extensions) |
| `client/GeneratorsClient` | 19 | `client` | the name and pack-description keys; the config screen is the mod's settings Part |
| `client/GeneratorsSpecialColors` | 14 | `client::SpecialColour` | the atlas name and its two entries |
| `client/recipe_viewer/alias/GeneratorsAliases` | 32 | `alias::ALIASES` | six keys, `alias.mekanismgenerators.<path>` |
| `client/recipe_viewer/alias/GeneratorsAliasMapping` | 39 | `alias::ALIAS_MAPPING` | eight rows over content ids and tags |

## 3. The rules the port keeps exactly

- **Every element is at its Java coordinates and its Java size.** An inner screen is its
  `GuiInnerScreen(gui, x, y, width, height, supplier)` box with `defaultFormat`'s padding 5, spacing
  2, scale 0.8 and centred lines; a gauge is its `GaugeType`'s overlay plus the one-pixel border each
  side (WIDE 66 by 50, MEDIUM 34 by 60); a bar is its contents plus the same border (the power bar 6
  by 54 for the 52-tall default, 6 by 60 for the turbine's 58, the rate bar 8 by 60); an energy tab
  is 26 by 26 at (-26, 137).
- **Element order is `addGuiElements` order**, so a later element draws over an earlier one. One
  deviation, stated in the code: the standard tabs are added before the screen's own elements,
  because package D4's `ScreenTabs::add` is the caller's first step; Java's `addGuiElements` calls
  `super.addGuiElements()` (the tabs) before adding its own, so the order is the same.
- **`dynamicSlots = true` on all five single-block generators and on the industrial turbine.** Their
  own slots are the menu's, laid out from the machine's side configuration, so their blueprints keep
  no slots.
- **The gas generator's burn rate is the inventory label's right-hand line**
  (`renderInventoryTextAndOther`), not a line of its own: `inventory_right = Some((line, 0))`.
- **The turbine's statistics are its own numbers**, not recomputed here: `getProductionRate`,
  `getSteamCapacity`, `getMaxFlowRate`, `getMaxProduction`, `getMaxWaterOutput`, `blades()` and
  `getDispersers()` all come from the multiblock (package F1b) because they read package F1a's
  config. The two numbers a *screen* computes are the rate bar's ceiling and the three "limiting"
  flags, which is why they take `TurbineLimits`.
- **`MathUtils.clampToLong(fuelDensity * used)` is a double product truncated**, so the gas
  generator's line goes through `mekanism_api::math::clamp_to_long` rather than an integer multiply.
- **The wind generator's light is the block four above's** (`blockPos.above(4)`), where the rotor is,
  which is why the state carries it rather than reusing the block's.
- **The bio generator's stage is `(scale * 39) as int` of 40**, and a gas always shows stage 39.

## 4. What the mod API cannot express yet

Full rows in `docs/gaps/port-f1c.md`; the three that shape this crate:

- **A chemical's contents box.** The turbine's steam is drawn from a chemical's icon sprite;
  `BlockEntityDrawContext::fluid_box` takes a `FluidStack`, and `quad`'s tint has no alpha, so
  `render::turbine::TurbineSteamState` carries the box, the tint and the light and the geometry waits.
- **A face mask on a fluid box.** `RenderResizableCuboid.SideRender` picks which faces of the bio
  generator's fuel to draw (`FACE_UP | SideRender.of(direction.getOpposite())`);
  `FluidBoxOptions` has no face switch, so `render::bio::BioGeneratorRenderState::faces` keeps the
  mask and every face draws.
- **No per-block or per-fluid client extensions**, which is where Mekanism sets a block's or a
  fluid's colours and fog (`registerBlockExtensions`, `registerFluidExtensions`).

## 5. LATER notes, by owner

| Package | What |
|---|---|
| F1a | the simple generators' tiles (`BioGeneratorReadout`, `GasGeneratorReadout`, `HeatGeneratorReadout`, `SolarGeneratorReadout`, `WindGeneratorReadout`), `GeneratorsLang`'s full table (this crate keeps the keys it draws as strings, as D5b does), the block and item ids of the plan's rows, the config values (bio generation, the turbine's three limits), the fluids, and the network that carries the turbine tabs' button presses |
| F1b | `TurbineMultiblockData` (`TurbineReadout`), `TurbineValidator.MAX_BLADES` (28), `TileEntityTurbineRotor`'s angles |
| D1 | `GuiSideHolder` (the armour column at (-26, 6, 26, 98)), `GuiHeatTab`/`GuiWarningTab` as kit elements (`element::HeatTab` and `simple::WARNING_TAB_RIGHT_Y` are this crate's restatement and place) |
| B9 | the warning tab's tracker lines |
| A4 | the local config's `tempUnit`, which the heat tab's press writes (`HeatTab::new`'s callback) |
| E12a | the alias sink: `alias::ALIAS_MAPPING` is rows over content ids until `RecipesClientHost::panel_aliases` exists |
| E15 | the MekaSuit module models `GeneratorsClientRegistration.init` adds (`solar_helmet`'s module spec) |

