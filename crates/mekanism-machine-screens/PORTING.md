# Porting ledger: package D5a — the machine screens

Upstream: `mekanism-src/src/main/java/mekanism/client/gui/machine` (Mekanism
10.8.0, branch `26.3`, commit `ae01d09a`). MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts
with Mekanism's notice.

Package D5a of [../mekanism-map.md](../mekanism-map.md) §4: the 31 files of `client/gui/machine`
(2,294 Java lines, `package-info.java` aside 30 screens). Rust lives in
`crates/mekanism-machine-screens`.

Method for the counts:

```sh
cd mekanism-src/src/main/java/mekanism/client/gui/machine
find . -name '*.java' | xargs wc -l | tail -1        # 2,294
cd crates/mekanism-machine-screens && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. The shape, and why it is not Java's

Every screen in this package is the same object: a subclass of package D4's tile screen that adds a
handful of fixed-position elements and nothing else. Java gets the positions from page coordinates in
the constructor; there is no layout engine to port. So the port splits each screen into two
declarations that a machine package joins:

| Mekanism | Here |
|---|---|
| the screen's `super(container, inv, title[, width, height])` and its `titleLabelY`/`inventoryLabelY` adjustments | [`frames::MACHINE_SCREENS`](../crates/mekanism-machine-screens/src/frames.rs), one `ScreenFrameSpec` per menu type |
| `addGuiElements` after `super` | one function per Java class (`electric::electric_machine`, `chemical::chemical_washer`, …) |
| the tabs `GuiMekanismTile`/`GuiConfigurableTile` add before them | package D4's `tile::add_standard_tabs`, reached through [`readout::ScreenTabs`](../crates/mekanism-machine-screens/src/readout.rs) |
| `drawForegroundText`'s `renderTitleTextWithOffset`/`renderInventoryText(end)` | `ScreenText`'s own fields, set by `readout::title_from`/`title_in`/`inventory_ends_at` |
| `tile` (the `TileEntity*`) | [`readout::MachineReadout`](../crates/mekanism-machine-screens/src/readout.rs) plus each family's own parameters |

Three consequences:

- **A screen takes no tile type.** The E-series machine packages own the tiles and are not ported,
  so a screen reads its machine through `MachineReadout`'s closures (energy buffer, error lamps,
  activity, progress, energy per tick) and takes the rest — tanks, modes, burn time, the search
  state — as its own parameters. This is the same seam `mekanism_tile::TileFacts` uses, and every
  family says what it is waiting for as a `LATER(E2)`/`LATER(E3)`/`LATER(E3b)` note (E1's seven
  machines are wired: `crates/mekanism-machines/src/readout.rs`).
- **Thirty Java screens open thirty-four menus.** `GuiElectricMachine` is registered for the
  Enrichment Chamber, the Energized Smelter and the Crusher (`ClientRegistration.java:443,452,457`)
  and `GuiAdvancedElectricMachine` for the Chemical Injection Chamber, the Osmium Compressor and the
  Purification Chamber (`:446,460,463`), so [`frames`] names the menu type and the builder is shared.
- **The factory's panel is not a constant.** `GuiFactory` reads its tier: 34 wider at ULTIMATE, 11
  taller with a secondary resource bar, 21 taller when sawing
  (`GuiFactory.java:31-52`). [`frames::FactoryLayout`] carries those three answers and derives the
  panel, the progress columns and the bar's place; package E4 (`crates/mekanism-factories`) fills it
  from the factory's own tier and kind, and fills [`frames::FactoryProcesses`] with one progress
  fraction and one warning per process (`getScaledProgress(1, i)` and
  `getWarningCheck(INPUT_DOESNT_PRODUCE_OUTPUT, i)`), so each arrow reads its own cache.

The panel is drawn, the elements are ticked and the input is dispatched by package D4's screen; this
package never draws anything itself.

## 2. Where each Java file went

### The processing machines (17 screens, 1,005 lines)

| Mekanism | Lines | Target | Note |
|---|---:|---|---|
| `GuiElectricMachine` | 40 | `electric::electric_machine` | up arrow (68, 38), power bar (164, 16, 52), energy tab, progress BAR (86, 38). Three menu types. |
| `GuiAdvancedElectricMachine` | 44 | `electric::advanced_electric_machine` | the same plus a chemical bar at (68, 36) 6 by 12. Three menu types. |
| `GuiCombiner` | 40 | `electric::combiner` | the power bar is 15 tall, not 52. |
| `GuiPrecisionSawmill` | 51 | `electric::precision_sawmill` | a 42 by 26 output slot at (111, 30) and `skipOutputSlotRender()`. |
| `GuiChemicalOxidizer` | 46 | `chemical::chemical_oxidizer` | horizontal bar (115, 75, 52), gauge (131, 13). |
| `GuiChemicalInfuser` | 54 | `chemical::chemical_infuser` | three gauges, two arrows, labels stopping at the centre gauge (79). |
| `GuiChemicalWasher` | 55 | `chemical::chemical_washer` | the side holder at (-26, 66) and the down arrow at (-17, 90). |
| `GuiChemicalDissolutionChamber` | 55 | `chemical::chemical_dissolution_chamber` | the title starts at 25, past the injection gauge. |
| `GuiChemicalCrystallizer` | 97 | `chemical::chemical_crystallizer` | its own inner screen (`GuiCrystallizerScreen`) at (31, 13, 115, 42) with the ore preview's slot at 128. |
| `GuiIsotopicCentrifuge` | 51 | `chemical::isotopic_centrifuge` | |
| `GuiPRC` | 48 | `chemical::pressurized_reaction_chamber` | five pixels taller; three of the machine's own recipe errors. |
| `GuiElectrolyticSeparator` | 60 | `chemical::electrolytic_separator` | two `GuiGasMode` buttons at (7, 72) and (159, 72); two machine errors. |
| `GuiMetallurgicInfuser` | 45 | `processing::metallurgic_infuser` | chemical bar (7, 15) 4 by 52 and the dump button (16, 59). |
| `GuiPaintingMachine` | 64 | `processing::painting_machine` | a tinted progress arrow. |
| `GuiPigmentExtractor` | 104 | `processing::pigment_extractor` | a tinted arrow; its colour comes from the recipe while the tank is empty. |
| `GuiPigmentMixer` | 131 | `processing::pigment_mixer` | two tinted arrows, one per input. |
| `GuiNutritionalLiquifier` | 49 | `processing::nutritional_liquifier` | the output gauge is added before the tab set, as Java does before `super`. |
| `GuiSolarNeutronActivator` | 42 | `processing::solar_neutron_activator` | no power bar. |
| `GuiSeismicVibrator` | 45 | `simple::seismic_vibrator` | an inner screen of state and chunk. |
| `GuiFuelwoodHeater` | 65 | `simple::fuelwood_heater` | a FLAME progress driven by burn time. |
| `GuiResistiveHeater` | 86 | `simple::resistive_heater` | an energy usage text field at (50, 51). |
| `GuiElectricPump` | 67 | `simple::electric_pump` | an inner screen and a fluid gauge. |
| `GuiFluidicPlenisher` | 61 | `simple::fluidic_plenisher` | the same five elements as the pump. |

### The machines that are not one recipe machine's frame (4 screens, 520 lines)

| Mekanism | Lines | Target | Note |
|---|---:|---|---|
| `GuiRotaryCondensentrator` | 171 | `advanced::rotary_condensentrator` | two opposing arrows whose visibility follows the mode, the toggle at (4, 4) and a mode line at (4, 74). The recipe book's directional ghost is `LATER(E12)`. |
| `GuiAntiprotonicNucleosynthesizer` | 140 | `advanced::antiprotonic_nucleosynthesizer` | the rate bar at (5, 88) and the two small medium gauges; the bolt renderer is `LATER(E11)`. |
| `GuiFactory` | 95 | `advanced::factory` | the sorting tab, the tier's arrows (one fill and one warning per process, [`frames::FactoryProcesses`]), the optional chemical bar and dump button. |
| `GuiFormulaicAssemblicator` | 114 | `advanced::formulaic_assemblicator` | the combined output slot, the status slot and six buttons; the grid's ghost stacks (`checkValidity`) are `LATER(D3)`. |

### The miner and the Oredictionificator (3 screens, 371 lines)

| Mekanism | Lines | Target | Note |
|---|---:|---|---|
| `GuiDigitalMiner` | 122 | `miner::digital_miner` | an inner screen, three switches, the visuals tab, the missing-block slot, a three-line energy tab and four buttons; it is the one machine here with experience containment. |
| `GuiDigitalMinerConfig` | 164 | `miner::digital_miner_config` | the new-filter and back buttons, the inverse switch and slot, the requires-replacement toggle, three fields and four lines at 0.8 scale. Its base elements are `GuiFilterHolder`'s (`LATER(D4)`). |
| `GuiOredictionificator` | 85 | `oredictionificator::oredictionificator` | two holders, the scroll bar, the arrow, the new-filter button and three rows. |
| `package-info.java` | 3 | — | `@NullMarked`. |

## 3. The rules the port keeps exactly

- **Every element is at its Java coordinates and its Java size.** A gauge's box is its overlay plus
  the one-pixel border each side (18 by 60 for `STANDARD`, 18 by 30 for `SMALL`, 18 by 48 for
  `SMALL_MED`), a power bar is its contents plus the border (6 by 54 for the 52-tall default, 6 by 17
  for the 15-tall machines, 54 by 6 for the horizontal 52), and a progress arrow is exactly its
  `ProgressType`'s size.
- **Element order is `addGuiElements` order**, so the later elements draw over the earlier ones. One
  deviation, stated in the code: the tabs are added before the screen's own elements, because package
  D4's `add_standard_tabs` is the caller's first step; Java adds the sawmill's wide output slot before
  `super`. The two never overlap.
- **Which arrow fills, and when.** Java's `new GuiProgress(tile::getScaledProgress, …)` fills to the
  machine's fraction; `new GuiProgress(tile::getActive, …)` is an `IBooleanProgressInfoHandler` that
  fills to one whenever the machine is active. The port keeps the difference
  (`MachineReadout::progress` versus `MachineReadout::active_progress`), and the two arrows that are
  drawn only in one mode take `.with_active(...)` plus `.skip_background_if_inactive(true)`.
- **Which warning each element carries.** The power bars warn `NOT_ENOUGH_ENERGY`; progress arrows
  warn `INPUT_DOESNT_PRODUCE_OUTPUT`; a gauge on an input warns `NO_MATCHING_RECIPE` and one on an
  output `NO_SPACE_IN_OUTPUT`; the separator's, the reaction chamber's, the rotary condensentrator's
  and the sawmill's second output use the machine's own `RecipeError`s, which the caller passes in.
  The machines that use "more energy per tick than stored" instead (the pump, the plenisher, the
  vibrator, the heater, the assemblicator) keep that condition verbatim.
- **The labels.** `titleLabelY -= 2` and friends are the frame's `title_at`; the width a long line
  scrolls in (`renderInventoryText(end)`, and the infuser's `renderTitleTextWithOffset(1, 79, 4,
  LEFT)`) is `ScreenText`'s `inventory_end`/`title_end`, set by the builder.
- **The tabs.** `GuiMekanismTile`'s four (upgrade, redstone, security, experience) and
  `GuiConfigurableTile`'s two (side configuration, transporter configuration) are package D4's and
  are added through `ScreenTabs`. The machine's own screen adds only the tabs Java adds there — the
  energy tab on every processing machine, the sorting tab on a factory, the visuals tab on the miner,
  and the heat tab on the two heaters (`simple::HeatReadout::tab`).
- **The one behaviour that is a screen field, not an element.** `GuiChemicalDissolutionChamber` and
  `GuiElectrolyticSeparator` keep their input gauge to start the title after it
  (`inputGauge.getRelativeRight()`); the port uses the gauge's own constant x + 18, which is the same
  number, and says so at both call sites.

## 4. LATER notes

| Where | LATER | What is missing |
|---|---|---|
| every family | E2, E3, E3b, E4 | the `TileEntity*` classes the screens read; a screen takes `MachineReadout` and its own parameters instead. **E1's machines are wired**: `crates/mekanism-machines/src/readout.rs` builds the `MachineReadout` from a `mekanism_machines::base::Machine`, and the sawmill's own error is `mekanism_machines::sawmill::NOT_ENOUGH_SPACE_SECONDARY_OUTPUT`. **E2's chemical machines are wired too**: `crates/mekanism-chemical-machines/src/readout.rs` builds each `TankView` (`chemical_view`, `fluid_view`) the oxidizer, infuser, washer, dissolution chamber, crystallizer and centrifuge gauges read, and their `MachineReadout` is `ProgressMachine::readout`. **E3d's machines are wired too**: `crates/mekanism-utility-machines` gives `NutritionalLiquifier`, `PaintingMachine`, `PigmentMixer`, `PigmentExtractor`, `Oredictionificator`, `ResistiveHeater`, `FuelwoodHeater` and `SeismicVibrator` each a `readout()` (E1's `MachineReadout` over `ProgressMachine`, or `readout::MachineReadout` built from the tile state for the ones with no recipe), and the tank contents their gauges need (`pigment()`, `left()`/`right()`/`output()`, `paste()`); the pigment machines' `ColorDetails` still come from the caller (§4, D2). **E3b's miner is wired here**: this crate's `miner::miner_readout`, `miner_view` and `miner_config_view` build the three shapes over `mekanism_miner::DigitalMiner`, and its energy container is the caller's (`DigitalMiner::create_energy_container`), because this crate has no `mekanism-capabilities` edge |
| `simple::fuelwood_heater`, `simple::resistive_heater` | D1, B9 | the heat tab is built (`HeatReadout::tab`, 26 by 26 at (-26, 109)); only the warning tab moved to the right edge (`WARNING_TAB_RIGHT`) is left, because `GuiWarningTab` needs the screen's tracker as the shared handle `MekanismScreen` does not hand out (`docs/gaps/port-w9.md`) |
| `chemical::chemical_washer` | E12 | the side holder's tab colour (`SpecialColors.TAB_CHEMICAL_WASHER`), which is the colour atlas's; the holder strip is drawn untinted |
| `processing`'s three pigment machines | D2 | `ColorDetails` is a pair of colours, not a pair of per-frame sources, so a pigment arrow takes the colour its caller read; `processing::pigment_output_color` is the output end's rule, and the per-frame source waits on `Progress` (`docs/gaps/port-w9.md`). The heaters' temperature display is Java's `true` in both the inner screen and the heat tab |
| `advanced::antiprotonic_nucleosynthesizer` | E11 | the `BoltRenderer` over the inner screen — the clock is `mekanism_render::lib_render::effect`, the geometry waits on a render pipeline (`docs/gaps/port-e11.md`) |
| `advanced::antiprotonic_nucleosynthesizer` | — | the dynamic rate bar's tooltip is built (`advanced::rate_bar`); the clock's `PROGRESS(percent)` line comes from the same handler |
| `advanced::rotary_condensentrator` | E12 | the recipe book component and its directional ghost |
| `advanced::factory` | C3 | per-process error lamps: package C3's `Errors` tracks one lamp per error kind, so every arrow reads the same one |
| `advanced::factory` | E4 | the sorting tab's ON/OFF line is `advanced::factory_with_sorting`'s; `mekanism_factories`' `FactoryScreen` has no sorting flag to pass yet (`docs/gaps/port-w9.md`) |
| `advanced::formulaic_assemblicator` | E3b | `AssemblicatorState::formula_blank` is the caller's (`GuiFormulaicAssemblicator`'s encode `setCheckActive`); the empty/fill toggle's `setCheckActive` is built |
| `miner::digital_miner` | D3b | `InnerScreen` has one width inset for the whole screen, where Java insets the miner's first two lines only — the third is drawn narrower than Java's |
| `miner::digital_miner_config` | D4 | `GuiFilterHolder`'s own elements (the left screen, two holders, the scroll bar and four movable rows), which package D4 declared as a frame only; **W11** of wiring round 3 builds the holder |
| `miner::digital_miner_config` | C5, E3b | the inverse slot's ghost handler and the item payload that sets the replace target |
| `oredictionificator` | D3b | the rows and both presses are the caller's (E33's `FilterManager`, the filter window); the per-row warning waits on `FilterButton::warning` (`docs/gaps/port-w9.md`) |
| `screen catalog` | D4 | `ScreenCatalog`'s factory has no seam for a package's elements: a registered screen opens its panel and its tabs and no more (see `docs/gaps/port-d5a.md`) |

## 5. What the tests pin

The numbers are Mekanism's, from the constructor named at each test. One test per screen family, and
each asserts the whole element list of the built tree — class, position and size, in order — plus the
labels and the panel where the screen moves them.

- `frames`: every screen's panel size, its two label positions, one menu name per screen, the
  factory's five panel shapes and its per-tier columns, and the catalog's contents.
- `electric`: the four shapes of a processing screen (the default 52-tall bar, the 15-tall one, the
  advanced machine's chemical bar, the sawmill's wide slot).
- `chemical`: the oxidizer, the infuser, the washer, the dissolution chamber, the crystallizer (with
  the ore preview at Java's coordinates and the two lines it shows), the centrifuge, the reaction
  chamber and the separator.
- `processing`: the infuser's dump button, the painting machine against the extractor, the pigment
  mixer's two arrows, the liquifier's first-before-`super` gauge, the activator's missing bar, and the
  output end's colour while the tank is empty (the recipe's pigment, never the stack's).
- `simple`: the vibrator, the heater's flame, the resistive heater's field, the heat tab's three
  lines read per frame, the pump's "the tank cannot take the next tick" warning, and the pump and
  plenisher sharing one element list.
- `advanced`: the condensentrator's two arrows and toggle, the nucleosynthesizer's panel and its rate
  bar's `PROGRESS` tooltip, the four tiers' panel widths and arrow columns, a factory with a secondary
  bar, the assemblicator's six buttons and their four machine-driven active states, and the sorting
  tab's ON/OFF line.
- `miner`: the miner's twelve elements and its panel, the config screen's eight additions and its
  title offset, the three checked buttons per search state, and the readout and views
  `miner::miner_readout`/`miner_view`/`miner_config_view` build over E3b's miner.
- `oredictionificator`: the holders, the bar, the arrow, the new-filter button, three rows, and the
  rows' presses naming the manager's first three filters in order.

## 6. What the next package gets

- `frames::{MACHINE_SCREENS, frame_of, screen_kind, register, factory_frame, factory_kind}` for the
  panel of every machine screen, by menu type.
- `readout::MachineReadout` for what a machine screen reads, with the element helpers it repeats
  (power bars, progress arrows, energy gauge and tab, tank gauges and bars).
- `readout::ScreenTabs` to add package D4's standard tabs with the machine's redstone, security and
  configuration state.
- One builder per Java class, taking the screen and its readouts, so an E-series machine package
  writes only the wiring from its tile to those values.
