# PORTING — packages E10 and E11 (client render)

## E10 — BERs, transmitter models, block and item models

Upstream: `mekanism-src`, branch `26.3` (10.8.0). Crate: `crates/mekanism-render`.
Scope: `docs/mekanism-map.md` §4, row E10 — `client/render/{tileentity,transmitter}` and
`client/model`.

## What is ported, file by file

| Mekanism | Here | State |
|---|---|---|
| `client/render/ModelRenderer.java` (fill stages, heights, valve skip) | `src/stage.rs` | done, tested |
| `client/render/MekanismRenderer.java` (colour rules, `ARGB` packers, light emission) | `src/colour.rs` | done, tested |
| `assets/mekanism/models/transmitter_contents.obj` + `TransmitterContentsManager` | `src/contents/obj.rs` (all 270 quads, verbatim) + `src/contents.rs` (group selection, cache) | done, tested |
| `client/render/transmitter/RenderMechanicalPipe.java` | `src/transmitter.rs` (`PipeRenderState`) | done, tested |
| `client/render/transmitter/RenderUniversalCable.java` | `src/transmitter.rs` (`Tinted::cable`) | done, tested |
| `client/render/transmitter/RenderPressurizedTube.java` | `src/transmitter.rs` (`Tinted::tube`) | done, tested |
| `client/render/transmitter/RenderThermodynamicConductor.java` | `src/transmitter.rs` (`Tinted::conductor`) | done, tested |
| `client/render/transmitter/RenderLogisticalTransporter.java` | `src/transmitter.rs` (stack travel, box and item pose) | done, tested |
| `client/render/transmitter/TransmitterRenderState.java` | `src/transmitter.rs` state structs | done |
| `client/render/transmitter/RenderTransmitterBase.java` | `src/transmitter.rs` + `contents::submit` | done |
| `client/render/tileentity/RenderEnergyCube.java` | `src/ber/energy_cube.rs` | done, tested |
| `client/render/tileentity/RenderIndustrialAlarm.java` | `src/ber/alarm.rs` | done, tested |
| `client/render/tileentity/RenderSeismicVibrator.java` | `src/ber/vibrator.rs` | done, tested |
| `client/render/tileentity/RenderPigmentMixer.java` | `src/ber/pigment_mixer.rs` | done, tested |
| `client/render/tileentity/RenderFluidTank.java` | `src/ber/tank.rs` (`FluidTankRenderState`) | done, tested |
| `client/render/tileentity/RenderDynamicTank.java` | `src/ber/tank.rs` (`DynamicTankRenderState`) | done, tested |
| `client/render/tileentity/RenderBin.java` | `src/ber/bin.rs` | done, tested |
| `client/render/tileentity/MekanismTileEntityRenderer.java` (clock, view distance) | `src/ber/pose.rs` | done, tested |
| `client/model/BaseModelCache.java`, `MekanismModelCache.java` (the block entity half) | `src/models.rs` | done, tested |

### Decisions worth knowing

- **The transmitter contents are Mekanism's own model, not a derivation.** The OBJ has 24 groups
  (a side and a connection type each) and the port transcribes all 270 quads into
  `src/contents/obj.rs` with the loader's conversion (`+0.5` per coordinate, `v → 1 - v` for the
  model's `flip_v`; the OBJ's axes already match Minecraft's). The groups are *not* rotations of one
  another (`southNORMAL`, `upPULL` and `eastPULL` match no octahedral rotation of their `down`
  counterpart), so nothing is generated. Two facts that a derivation from the block's shapes gets
  wrong: an unconnected side still draws one `NONE` quad (the core's face), and a `NORMAL` group has
  no caps. `contents.rs` selects groups by the six connection types, caches per shape in a `OnceLock`
  table (two bits a side) and never allocates per frame.
- **The contents do not depend on the transmitter's size**: `TransmitterContentsManager.getBaked`
  takes none, so a basic and an elite cable draw the same contents inside their own shells. That is
  why `Tinted` and `PipeRenderState` carry no `Size`.
- **A pipe's fill is drawn with `fluid_box`**, not with a manually sampled sprite: the engine then
  supplies the fluid's animated still sprite, tint and light level with no atlas entry for the fluid.
  The cost is that `fluid_box` always draws six faces (gap: no face mask), where Mekanism masks the
  two a stub buries in its neighbour.
- **Quad UVs are rectangles.** The OBJ's step-ring quads have trapezoid UVs; `quad` takes a
  rectangle, so those become their bounding band (gap, `docs/gaps/port-e10.md`).
- **Full bright is `0xF0F0`**, the mod API's own light packing (`16 × sky` in bits 0..8, `16 × block`
  in bits 8..16), not vanilla's `0xF000F0`. Light emission follows
  `LightCoordsUtil.lightCoordsWithEmission`.
- **Float arithmetic is Java's.** Fill heights, the bin's count scale and the stack travel are `f32`
  formulas evaluated in `f32` (Java `float`), with the expected values asserted bit for bit
  (`crates/mekanism-render/src/stage.rs` compares against raw bit patterns).

### Not ported in this package (with where the work goes)

| Mekanism | Why, and where |
|---|---|
| `client/model/blockstate/TransmitterBlockStateModel.java`, `EnergyCubeModel.java`, `QIODriveArrayBlockStateModel.java`, `HolidayBasedModelSelector.java`, `client/model/energycube/*`, `client/model/data/*`, `client/model/props/*`, `client/model/itemtint/*` | Runtime **block/item** models selected by block entity data (gap: no hook supplies a block's base model; `set_block_extra_models` only appends). Their ids are carried data files; the selection maths belongs with block-model registration (E12) once the API can express it |
| `client/render/tileentity/RenderDigitalMiner.java`, `RenderTeleporter.java`, `RenderSPS.java`, `RenderThermalEvaporationPlant.java`, `RenderThermoelectricBoiler.java`, `RenderNutritionalLiquifier.java`, `RenderDimensionalStabilizer.java`, `RenderPersonalChest.java`, `MultiblockTileEntityRenderer.java` | Each is a pose or a multiblock box on top of what is here (`ber::pose`, `stage::max_y`, `ber::tank`); they land with the multiblocks they read (E17's tiles) |
| `client/render/MekanismRenderer.java`'s sprite picking (`getFluidTexture`, `getChemicalTexture`, valve textures), `RenderResizableCuboid.java` | Engine work under `fluid_box`/`quad`; only the tint maths is a mod's business, and that is `colour.rs` |
| Armour, item, HUD and entity renderers | E11 |

## Checks

`cargo test -p mekanism-render` (65 tests) covers the geometry and colour maths:

- `colour.rs`: `ARGB` packers and Mekanism's alpha branches, gas fading, light emission, the
  blackbody conductor tint.
- `stage.rs`: fill stages and heights, compared against raw `f32` bit patterns computed from Java's
  own formulas.
- `contents.rs`: Mekanism's `CacheKey` packing, the group face counts (4 / 20 / 20 / 1 a side), the
  core cube's bounds, a normal tube's span and inset UV band, a pull stub's three tiers and mouth,
  and the per-shape cache.
- `transmitter.rs`: pipe base and core masks, every tinted family's tint and light, the transporter's
  stack travel and item pose.
- `ber/*`: pose numbers for the energy cube, alarm, vibrator and pigment mixer, the tanks' fill
  heights and valve, and the bin's layout (Mekanism's own aqua, Java's float text width).
- `models.rs`: slot ids and the empty cache.

Expected values come from Mekanism's Java (the constants and formulas beside them) and, for floats,
from Java's `float`/`double` arithmetic re-evaluated independently rather than from the Rust under
test.

## Notes for E11

- `BlockEntityDrawContext::model(model, tint)` takes **one** tint for the whole model, and
  `terrain_model` one `TerrainModelOptions::tint`; Mekanism passes an `int[]` of per-tint-index layers
  (`submitBlockModel`). All of E10's renderers pass one, so nothing here needs the array — check
  before relying on it.
- A stale `ModelRef` draws nothing and reports `ModelError`; resolve in `client_setup` and again in
  `client_resources_reloaded` (`ModelCache::resolve`), never per frame.
- `ber::pose::draw_model` is the one place that sets light and draws a cache slot; reuse it so a
  renderer cannot forget `set_light` (a model drawn without it takes the block's own light, which is
  wrong for the full-bright parts: energy cube core, alarm bulb, cable and conductor contents).
- `contents::submit` draws one `quad` per face; if a renderer needs a different sprite per side, call
  it per group rather than per shape.
- Keep the item scale and the text layout of `ber::bin` in `f32`: `f32` vs `f64` changes the count's
  pixel width (74 against 75) and therefore where its glyphs land.

## E11 — armour, items, render lib, outlines, HUD, entities, the root renderers

Scope: `docs/mekanism-map.md` §4, row E11 — `client/render` root and its
`{armor,item,lib,outline,hud,entity,data,layer}` subpackages (5,498 lines).

### What is ported, file by file

| Mekanism | Here | State |
|---|---|---|
| `armor/MekaSuitArmor.java` — `ModelPos`, `translateModel`, `scaleBaby`, `translateWings`, the `shared_`/`excl_`/override rules, `createQuads`, `parseTransparency`, `processOverrideName`, the module spec score and `key` | `src/armor/{mod.rs,pose.rs}` (`ModelPos`, `ArmourSlot`, `ModuleSpec`, `SuitKey`, `SuitPlan`, `plan`, `plan_models`) | done, tested (selection, transforms); drawing is a gap, below |
| `armor/ChestArmor.java` (jetpack / scuba tank pose) | `src/armor/pose.rs` (`chest_item_pose`, `JETPACK_POSE`, `SCUBA_TANK_POSE`), `src/armor/mod.rs` (`draw_chest_item`) | done, tested |
| `armor/FreeRunnerArmor.java` (left/right boot pose) | `src/armor/pose.rs` (`free_runner_pose`, `FreeRunnerLeg`), `src/armor/mod.rs` (`draw_free_runner`) | done, tested |
| `armor/ICustomArmor.java`, `armor/ISpecialGear.java` | the item-draw signatures above plus `ARMOUR_LAYER_ORDER` | done |
| `layer/MekanismArmorLayer.java` (the four-slot draw order) | `src/armor/mod.rs` (`ARMOUR_LAYER_ORDER`) | done, tested through the plans |
| `item/GenericBarDecorator.java` (bar width, stacking, tank cycling) | `src/item/mod.rs` (`bar_width`, `bar_rects`, `next_bar_offset`, `display_tank`, `opaque`) | done, tested |
| `item/MekaSuitBarDecorator.java` (tanks that accept the item) | `src/item/mod.rs` (`suit_display_tank`) | done, tested |
| `item/TransmitterTypeDecorator.java` (the type icon) | `src/item/mod.rs` (`transmitter_icon`) | done, tested |
| `item/block/RenderEnergyCubeItem.java` (core tint, bob, spin, tilt) | `src/item/mod.rs` (`CubeState`, `CorePose`, `submit_core`) | done, tested |
| `item/block/RenderFluidTankItem.java` (contents box) | E10's `ber::tank`/`stage::tank_contents_max_y` draw it; E11 adds nothing | done in E10 |
| `item/RenderRobitItem.java` | `src/entity/mod.rs` (`draw_robit`, the skin's block model) | done |
| `lib/QuickHash.java` | not ported: replaced by typed keys (`armor::SuitKey`), see below | replaced |
| `lib/ScrollIncrementer.java` | `src/lib_render/mod.rs` (`ScrollIncrementer`) | done, tested |
| `lib/ColorAtlas.java` | `src/lib_render/mod.rs` (`ColorAtlas`, `entry_pixel`, `parse`) | done, tested |
| `lib/effect/BoltRenderer.java` (`Timestamp`, refresh gate, spawn gate, expiry, fade bounds) | `src/lib_render/effect.rs` | done, tested; the bolt geometry and its pipeline are a gap |
| `lib/effect/BoltFeatureRenderer.java`, `lib/effect/BillboardingEffectFeatureRenderer.java`, `lib/effect/LaserFeatureRenderer.java` | not ported: each is a custom feature-renderer submission behind a Mekanism pipeline (G1 below) | |
| `outline/Outlines.java` (`Line`, `from`, `calculateHash`, `equals`, `addQuad`, `extract`, the model/TER/bounding dispatch) | `src/outline/mod.rs` | done, tested; the block model's own lines are a gap (G1) |
| `outline/MekanismOutlineRenderer.java`, `outline/ProxyOutlineRenderer.java` (colour, width, pass) | `src/outline/style.rs` (`outline_style`, `high_contrast_style`, `LinePass`), `src/outline/mod.rs` (`submit`) | done, tested |
| `outline/LineDrawer.java`, `outline/MekanismOutlineFeatureRender.java`, `outline/IWireFrameRenderer*.java` | folded into `outline::Line`/`submit`; the TER half of a wire frame needs the model-part draw (G1) | partial |
| `hud/MekanismHUD.java` (text stack, scale, reversal, equipment order) | `src/hud/mod.rs` (`text_hud_layout`, `text_hud_x`, `draw_text_hud`, `EQUIPMENT_ICON_ORDER`) | done, tested |
| `hud/MekanismStatusOverlay.java` (timer, fade, placement) | `src/hud/mod.rs` (`status_overlay_shift`, `status_overlay_colour`, `draw_status_overlay`) | done, tested |
| `hud/RadiationOverlay.java` (severity, fade, wash) | `src/hud/mod.rs` (`radiation_severity`, `step_radiation`, `radiation_wash_colour`, `draw_radiation_wash`) | done, tested |
| `hud/MekaSuitEnergyLevel.java` (bar layout, status-row push) | `src/hud/mod.rs` (`energy_bar`, `draw_energy_bar`) | done, tested |
| `HUDRenderer.java` (energy icons, module icons, jitter, compass, subtitle width) | `src/hud/mod.rs` (`energy_icon_positions`, `module_element_placement`, `JitterTracker`, `compass_origin`, `draw_energy_icons`, `draw_hud_element`); the compass's PiP is E12's | done, tested (the PiP is E12's) |
| `entity/RenderFlame.java` (fade, tint, rotations, cull) | `src/entity/mod.rs` (`FlameState`, `FlameRenderer`) | done, tested |
| `entity/FlameModel.java` (the crossed quads) | `src/entity/mod.rs` (`flame_layer_definition`, `flame_quad`, `FLAME_CROSSES`) | done, tested |
| `entity/RenderRobit.java` (the flipped block model) | `src/entity/mod.rs` (`draw_robit`, `ROBIT_POSE`) | done |
| `data/ValveRenderData.java` + `RenderResizableCuboid.SideRender` flags | `src/data/mod.rs` (`ValveRenderData`, `valve_render_data`, `SideMask` and its constants) | done, tested |
| `MekanismRenderer.java`'s `rotate`, `getColorARGB(argb, alpha)`, `renderColorOverlay`, valve texture picker, colour atlases | `src/lib_render/mod.rs` (`rotate_for`, `valve_texture_is_still`); the colour rules are E10's `colour.rs` | done, tested |
| `MultiblockContentsRenderState.java` (the light a multiblock's contents draw with) | `src/multiblock.rs` (`contents_light`, `interior_bounds`) | done, tested |
| `RenderPropertiesProvider.java` (hit spark, break-effect particles, no vanilla minimum) | `src/properties.rs` (`hit_spark`, `break_particles`) | done, tested |
| `IFancyFontRenderer.java` (alignment, float centring, scrolling, scaled text origin) | `src/fancy_font.rs` | done, tested |

### Decisions worth knowing

- **`QuickHash` became a typed key.** Mekanism keys the MekaSuit's plan cache with
  `QuickHash(Object...)` (`Arrays.deepHashCode`), which allocates an array per frame. The port packs
  the same facts into one `u64` (`armor::SuitKey`: two bits per module spec, one per worn armour
  piece, one per Meka-Tool hand), so a frame builds the key with no allocation and the cache is a
  lookup on it. The plans are the same, in the same order.
- **The part names are transcribed, not the geometry.** Sunrise's mod API draws a resolved model but
  does not lend it part names, so `armor/parts.rs` holds the `o` lines of `entity/mekasuit.obj`,
  `entity/mekasuit_modules.obj` and the two Meka-Tool models — names only, in file order. The plan
  tests run against those real names (`helmet_head_led1` is emissive, `shared_chest_leggings_…`
  belongs to the chest when both are worn, `override_jetpack_…` replaces the suit's pack brace).
- **The plan's `shared_`/`excl_` rules are order-sensitive.** `MekaSuitArmor`'s four pieces pair the
  slots as (head, chest), (chest, head), (legs, feet), (feet, legs), and a shared piece belongs to the
  lower-ordinal slot *unless* the neighbour is missing. The port keeps Mekanism's ordinal comparison
  rather than an adjacency table, so `PANTS`'s neighbour is the feet, not the chest.
- **Java's float arithmetic, and the pose stack's own composition.** The suit's offsets are Java
  `float`s. A baby's chest item and free-runner boot are translated *after* their scale in the pose
  stack, so their shifts are scaled too (`-0.05` becomes `-0.025` at half size); the port computes
  that composition explicitly and asserts it.
- **The bob is a double.** `RenderEnergyCubeItem`'s core bob is `Math.sin(Math.toRadians(3 * ticks))
  / 7` in double before the cast to `float`, so the port does the same rather than `f32` trig.
- **The outline hash keeps Mekanism's typo.** `Outlines.calculateHash` hashes the maximum of `x`
  three times instead of `x`, `y`, `z`. The hash only picks a bucket (`equals` compares the points), so
  the port keeps it byte for byte and says so beside it.
- **Outlines draw from a `WorldDrawContext`.** Vanilla hands a mod a `CustomBlockOutlineRenderer`; the
  mod API has `block_highlight` (a veto) and `submit_custom_geometry` (world lines with depth testing),
  so `outline::submit` batches `WorldLine`s from the block's corner and `outline_style` supplies the
  colour and width. The three passes vanilla uses are kept as `LinePass` even though the batch draws
  them the same way.
- **The HUD layout is floats.** Vanilla's HUD is ints everywhere; Mekanism's HUD divides for its
  scaled pose and its float centring. The port keeps the formulas (`text_hud_layout`,
  `status_overlay_shift`, `energy_bar`) and asserts the numbers.
- **`hudScale`, `hudOpacity`, `hudJitter` and the three HUD colours are `ClientConfig`'s**, with its
  own defaults (`0.6`, `0.4`, `6`, `0x40F5F0`, `0xFFDD4F`, `0xFF383C`) in `hud/mod.rs`. They are
  settings, not API.

### Not ported in this package (with where the work goes)

| Mekanism | Why, and where |
|---|---|
| Drawing a **named subset of a resolved model** (the MekaSuit's pieces), with per-pass render types (cut-out, emissive, translucent) | `MekaSuitArmor` is drawn from one OBJ's parts. The mod API draws a `ModelRef` whole; E10 filed the bake-time half (`docs/gaps/port-e10.md`), E11 files the draw-time half (G1). `armor::SuitPlan` is the selection, ready for the call |
| The suit's, the flame's and the robit's **textures**: `textures/entity/armor/mekasuit_*.png`, `textures/render/flame.png`, the robit skins | They are not atlas sprites (`quad` cannot reach them) and not dynamic textures (`textured_quad` only accepts a mod-made one). G2 |
| `RenderResizableCuboid.java` (673 lines: the tinted, per-face-textured box a tank and a valve draw) | It is the engine's box: `BlockEntityDrawContext::fluid_box`/`quad`/`cube` draw the same geometry with the fluid's own sprite and light. What is Mekanism's is `ValveRenderData` (ported) and the side mask (ported). Its `FaceDisplay.BACK`/`LEFT`/`RIGHT` winding and its per-face `TexturePicker` need per-corner UVs and an atlas the API does not expose (E10's last row) |
| `MekanismRenderType.java`, `MekanismRenderPipelines.java` (`MEKASUIT`, `MEKASUIT_GLINT`, `ARMOR_TRANSLUCENT_GLINT`, `SPS`, `GUI_DST_COLOR`, `GUI_TRIANGLE_STRIP`) | Mod pipelines are expressible (`register_render_pipelines`, GLSL `.vsh`/`.fsh` from the mod's assets, `pipeline_quads`), but nothing in this package can be drawn through them until G1/G2 land: the suit's shader is a function while its geometry is not drawable, and SPS/bolts are E10's multiblocks' |
| `lib/effect/BoltFeatureRenderer`, `BillboardingEffectFeatureRenderer`, `LaserFeatureRenderer` | Each submits quads through a Mekanism pipeline at a render phase. `BoltRenderer`'s timing is ported; the geometry generation (`BoltEffect.generate`, ~110 lines with its own RNG) and the pipeline belong with whoever can draw through a mod pipeline (`docs/gaps/port-e11.md` G3) |
| `ConfiguratorOverlayHandler.java` (the configurator's coloured face on the target block) | Needs per-corner UVs of an atlas sprite on a face (E10's last gap row) and the transmission overlay sprites (E10's atlas row); its rotation maths (`V_ROT` by camera facing, the 0.01 offset, the diversion's 0.5 scale) is in `docs/gaps/port-e11.md` G4 so it can be written in one place |
| `HUDRenderer`'s compass (`CompassPiP.State`, `submitPictureInPictureRenderState`) | Picture-in-picture is E12's `client/pip`; `hud::compass_origin` is the placement it needs |
| `item/block/FoilableBlockModelRenderState.java` (vanilla's glint on a block model's submit) | The mod API draws an item stack with its own glint (`draw.item`), which is the counterpart; a renderer that submits a block model itself gets `terrain_model`'s materials and no glint |
| `hud/MekanismHUD`'s curios rows, `HUDRenderer`'s backdrop (`GuiUtils.drawBackdrop`), `MekanismStatusOverlay`'s action-bar interplay | The curios inventory is an integration Mekanism loads on its own (`Mekanism.hooks.getCuriosInventory`); the backdrop and the action-bar slot are the GUI/HUD packages' (D5/E12), read here through `gui_status_heights` and the overlay-message slot |

### Checks

`cargo test -p mekanism-render` (E10's 65 tests plus E11's) covers the geometry, selection, colour and
layout maths:

- `armor`: the eight `ModelPos` keywords and `get`'s first-match order over the real 126 suit pieces,
  the arm/leg/wing offsets, the baby transforms, the wing spread's mirroring, the chest item and
  free-runner poses (including the scaled shift), and the plan: chest/arms/legs/head partitions, the
  `_led`/`glass` classification, `shared_`/`excl_` with one and both pieces worn, a module's active and
  inactive pieces, an override replacing the piece it names (drawn once), a Meka-Tool's fingers, and
  the `SuitKey` round trip.
- `outline`: a face's four edges, a cube's twelve (not twenty-four), an edge equal either way round,
  `Mth.equal`'s tolerance, the normal through `invsqrt`, Java's bucket hash, and the world line's
  offset. `outline::style`: the default colour and alpha, the three passes, high contrast's width.
- `hud`: the text stack's height and start at two scales, the two-pixel margin, the 48-pixel energy
  icon advance, the module rows up the right edge (and the reversed left edge), the mode line's
  three shifts, its fade, the radiation wash's steps and colour, the energy bar's rectangle and row
  height, the compass's clamp, the jitter and its tracker, and the percentage colours.
- `item`: `getBarWidth`'s rounding and clamp, horizontal and vertical bar rectangles, the first bar's
  taller backing, once-a-second tank cycling, the suit's eligible-tank cycling, the cube's core tint
  (alpha 127 at half full), its 4°/tick spin, 36° tilt and 1/14 bob, and the transmitter icon.
- `lib_render`: discrete and continuous scrolling with a one-second reset and Java's truncation, the
  colour atlas's pixel mapping and transparent-pixel fallback, `rotate`'s per-facing angles, the
  valve's still/flowing rule. `lib_render::effect`: timestamp subtraction, `isPassed`, the 3/tick
  refresh, the spawn gate for a delayed and a consecutive bolt, expiry, the 0.5 fade window, the life
  scale.
- `data`: the side-mask bits and iterators, and the valve tube's box on all six walls, an empty
  tank's missing bottom, and a valve higher up the wall.
- `entity`: the flame's fade to channel 6 at 19.5 ticks, its cull at the end of its life, its
  rotations, the crossed quads' box and turns; the robit's flip and hang.
- `multiblock`: full bright for lava, the inside-to-wall light bump, the sky channel, the emission
  floor, the shrunk sampling bounds.
- `properties`: the hit spark's one-in-ten margin and its face snap, 64 break particles on a full
  block with their velocities, one particle an axis on a slab, and an empty box.
- `fancy_font`: the four alignments, float centring, the scrolling wave (and that it never
  overshoots), the three-second floor, and a scaled line's baseline.

## Notes for E12

- **`hud/` is where the HUD's numbers live, not the hooks.** `register_gui_layers` +
  `GuiLayerPlacement` place Mekanism's own layers; `hud::draw_*` take their inputs (text groups, HUD
  elements, energy ratios, the left status height) so the hook reads the player and calls them. The
  suit's energy bar is the one that must run before the status rows it pushes down
  (`host.set_gui_status_heights`), and `hud::energy_bar().left_height` is the height to set.
- **`item_decorations` is the bar hook.** `GenericBarDecorator`/`MekaSuitBarDecorator` map to it with
  `GuiCanvas`; `item::bar_rects` is the geometry and `item::MAX_BAR_WIDTH` vanilla's 13. The hook's
  `(x, y)` is the icon's corner, so a decoration starts at `y + 12` as `GenericBarDecorator.render`
  does.
- **The compass is yours.** `hud::compass_origin` gives the corner; `CompassPiP` is `client/pip`,
  and the PiP registration is a client-renderer hook E12 owns.
- **Sound subtitles are read, not registered.** `HUDRenderer.getAudibleSubtitlesWidth` measures
  vanilla's subtitle overlay (`<` space `>` space plus the widest line); the mod API's nearest read is
  `hud_layer_bounds("minecraft:subtitles")`, which is a rectangle rather than the text. If E12 finds a
  text read, `hud::module_element_placement` already takes the width.
- **The outline's sprite overlay is yours to file again if it stays impossible**: see
  `docs/gaps/port-e11.md` G4 for the configurator's face overlay.
