# Porting ledger: package D4 — the screen base

Upstream: `mekanism-src/src/main/java/mekanism/client/gui` (Mekanism 10.8.0,
branch `26.3`, commit `ae01d09a`). MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts with
Mekanism's notice.

Package D4 of [../mekanism-map.md](../mekanism-map.md) §4: the `client/gui` root, 29 files, 3,781
Java lines. Rust lives in `crates/mekanism-screens`.

Method for the counts:

```sh
cd mekanism-src/src/main/java/mekanism/client/gui
find . -maxdepth 1 -name '*.java' | xargs wc -l | tail -1        # 3,781
cd crates/mekanism-screens && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. The shape, and why it is not Java's

Mekanism's screen is one object: an `AbstractContainerScreen` subclass that also owns the element
tree, the popup window stack, the selected window, the warning tracker and a recipe book. Sunrise
has no screen class: a mod's menu screen is a `MenuScreen` (a layout plus three callbacks) and
anything richer is a `ScreenWidget` mounted on it. This package is the join:

| Mekanism | Port |
|---|---|
| the panel frame, the element tree, the popup windows, the event order | package D1's `ElementScreen`, held by `screen::MekanismScreen` |
| `GuiMekanism`'s own half: the background slice, the title and inventory lines, the slot art per menu slot, the hovered-slot rules, the warning tracker, the screen tick | `screen::MekanismScreen` |
| the `AbstractContainerScreen` half: slot geometry, slot clicks, drags, quick crafting, the carried stack | the game's menu screen, driven by the layout `screen::layout` builds |
| the mounted widget the game drives | `screen::widget::ScreenWidgetAdapter` |
| `IGuiWrapper` | `MekanismScreen`'s own methods (see §5) |

Three consequences worth stating up front, because they explain the whole design:

- **The panel origin is applied once, by a drawing surface.** Java translates the pose by
  `(leftPos, topPos)` and draws the tree in panel coordinates (`GuiElement.java:579-588`);
  D1's elements expect a `DrawContext` already translated. `screen::widget::PanelDraw` is that
  translation: a `DrawContext` that adds the origin and forwards the rest.
- **One state, three owners.** The layout and the background belong to the `MenuScreen`, the
  element tree's drawing and input to the widget, and closing to `screen_closing`, so the state
  is an `Arc<Mutex<MekanismScreen>>` (`SharedScreen`) that all three reach. It is keyed by the
  menu type, so a resize that rebuilds the widget reuses the tree instead of losing it, which is
  what Java's `rebuildWidgets` does with its persistent element data (`GuiMekanism.java:416-458`).
- **Two draw passes, in the game's order.** The panel is drawn by the `MenuScreen`'s draw callback
  (before the items), the element tree and the windows by the widget (after the items, which is
  where vanilla 26.3 draws element backgrounds too: `extractLabels` runs after the slots), and the
  tooltips by `screen_render_post` (after the carried stack, as Mekanism draws them above windows
  and the carried item).

## 2. Where each Java file went

### The base

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `GuiMekanism` | 883 | **Ported** → `screen::MekanismScreen` | The panel slice and its 8×8 rule, the frame and `fit`, the title/inventory lines, `addElement`, the tick, the window stack (D1's), `trackWarning`, the energy display, the hovered-slot rules, `renderItem`, `lastWindowRemoved`. `extractBackground`'s slice and the slot art remain this package's decisions. Not ported: the narration hooks (`updateWidgetNarration` is a Java TODO), `handleTabNavigation`/`handleArrowNavigation` and `getChildAt` (the game owns focus and hit-testing for mounted widgets), `rebuildWidgets`'s persistent-data pass (a rebuild reuses the same tree here), `addRecipeBookComponent*` (LATER(E12)). |
| `VirtualSlotContainerScreen` | 185 | **Ported** → `virtual_slot` | The two rules that are still a screen's: a virtual slot is never highlighted at the menu's coordinates, and it exists only while its window is open. Its `slotClicked` copy is the engine's own container click, and its `extractSlot` quick-craft copy is the engine's preview. |
| `IGuiWrapper` | 105 | **Ported** → `MekanismScreen` methods | No trait: an element is handed an `InputCtx` or closes over the screen, so the wrapper's defaults became methods (`carried_stack`, `currently_quick_crafting`, `energy_display`/`energy_amount`, `track_warning`, `window_hovering`, `render_item`). |
| `GuiUtils` | 196 | **Ported** → `utils`, over `mekanism_gui::util` | `drawBackdrop` (via the player's backdrop colour and `multiplyAlpha`) here; `fill`, `TilingDirection`, `drawTiledSprite` and its bottom-aligned form re-exported from `mekanism_gui::util`, where D2's gauges and bars call them, so the two crates share one implementation. Java's `findChild`/`checkChildren` have no port: `Element`'s dispatch is exactly that reverse-order rule, and a second copy could only disagree. |

### The tile screens

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `GuiMekanismTile` | 103 | **Ported** → `tile` | `addGenericTabs`: the upgrade window tab (right edge, y 6), the redstone tab (right edge, y 137, its three warnings), the security tab (right edge, y 34 or the screen's) and the xp containment tab (left edge, y 90 or 62). The security tab is `TileSecurityTab` over the tile's own component, with the owner line from `OwnerDisplay` and the override from `final_data`; a press drains `SecurityTabState::take_steps` and sends it. LATER(E12): the recipe book. |
| `GuiConfigurableTile` | 33 | **Ported** → `tile` | The side configuration and transporter configuration tabs (left edge, y 6 and y 34), from package D3b's `tab::window`, with the transmission type, the eject button and the strict input from the machine's components (`ConfigTabs::of`). |

### The concrete screens (20 files, 1,946 lines)

Each is its frame plus elements from later packages. The frame — size, label offsets, whether it
lays its own slots out, whether it shows a player inventory — is `screens::ROOT_SCREENS`, with the
Java constructor each entry comes from. The elements are LATER notes:

| Mekanism | Lines | Frame here | LATER |
|---|---:|---|---|
| `GuiPersonalStorageTile` | 21 | `personal_chest` (166+56) | the scroll list and its two buttons (D3b, E17) |
| `GuiLaserTractorBeam` | 21 | `laser_tractor_beam` | its own elements are the base's |
| `GuiEnergyCube` | 45 | `energy_cube` | energy gauge (D2), energy tab (D1), armour holder (D3) |
| `GuiFluidTank` | 34 | `fluid_tank` | fluid gauge (D2), edit-mode tab (D1), armour holder (D3) |
| `GuiChemicalTank` | 68 | `chemical_tank` | chemical bar (D2), inner screen (D3b), gas mode button (D3) |
| `GuiDynamicTank` | 69 | `dynamic_tank` | merged tank gauge (D2), two inner-holder slots (D3), element holder (D3b) |
| `GuiTeleporter` | 52 | `teleporter` (166+74) | status element, frequency selector (D3b), vertical power bar (D2) |
| `GuiQuantumEntangloporter` | 66 | `quantum_entangloporter` (166+74) | frequency selector, energy and heat tabs (D3b, D1) |
| `GuiSPS` | 65 | `sps_casing` (166+16) | two chemical gauges (D2), inner screen, rate bar (D3b) |
| `GuiModificationStation` | 65 | `modification_station` (166+64) | power bar, progress (D2), module scroll list (D3b), remove button (D3) |
| `GuiInductionMatrix` | 72 | `induction_casing` | energy gauge, element holder, two slots, matrix tab (E9) |
| `GuiMatrixStats` | 94 | `induction_port`, empty container | energy gauge, two rate bars, matrix tab (E9) |
| `GuiThermoelectricBoiler` | 101 | `boiler_casing` (176+42) | four gauges, two rate bars, boiler tab (E9) |
| `GuiBoilerStats` | 59 | `boiler_valve`, empty container | two long graphs, boiler tab (D2, E9) |
| `GuiThermalEvaporationController` | 104 | `thermal_evaporation_controller` (176+20) | gauges, progress bars, inner screen (D2, D3b) |
| `GuiDimensionalStabilizer` | 142 | `dimensional_stabilizer` | its grid of buttons and gauges (D3, D2) |
| `GuiFilterHolder` | 89 | `filter_holder` (276×254) | the filter's own window (D3b) |
| `GuiLogisticalSorter` | 91 | `logistical_sorter` | its scroll list, text field and buttons (D3b, D3) |
| `GuiLaserAmplifier` | 78 | `laser_amplifier` | its energy and input fields, amplifier tab (D1) |
| `GuiSecurityDesk` | 203 | `security_desk` (166+64) | the security list and its buttons (D3b, B3) |
| `GuiModuleTweaker` | 343 | `module_tweaker` (266×186) | the module screen and the MekaSuit helmet window (D3b, D1) |
| `GuiRadialSelector` | 391 | **not ported** | a plain `Screen`, not a container screen: a radial menu (D3b/E12's `lib/radial`) |
| `package-info.java` | 3 | — | — |

## 3. The rules the port keeps exactly

- **Panel background** is `mekanism:base` stretched over the panel, and a panel smaller than 8×8
  draws none and logs (`GuiMekanism.java:796-803`).
- **Title and inventory lines** are drawn between the elements' backgrounds and their foregrounds,
  because the root element draws them from `render_foreground` and the walker puts that seam
  exactly there (`GuiMekanism.java:461-475`). The title is centred with a 4-pixel pad
  (`IFancyFontRenderer.java:55-57`), the inventory label ends 6 pixels before the panel's edge
  (`GuiMekanism.java:287-293`), and `renderInventoryTextAndOther`'s right-aligned line sits 50
  pixels right of the label (`GuiMekanism.java:299-303`).
- **Hovered slots**: a slot is hovered only while no window covers the pointer and no element is
  under it (`overNoButtons`, `GuiMekanism.java:680-694`), and a window's slot only while that
  window is the open one (`isVirtualSlotAvailable`, `:696-699`). The rect is the slot's own 16×16
  at the menu's position, half-open on both axes.
- **Slot art**: from the machine's side configuration when it has one, else the slot's own type;
  an output slot is skipped by a screen that draws its own output, and an ignored slot gets
  nothing (`GuiMekanism.java:717-739`). The art starts one pixel left and up of the menu slot,
  because it includes the border (`:740`).
- **Tabs**: redstone control 26×18 at the panel's right edge, y 137, stepping on a left or right
  click; security 26×18 at the right edge; xp containment 26×18 at the left edge, y 90, or 62 when
  it takes the recipe book tab's place (`GuiXpContainmentTab.java:44-47`).
- **The tick** runs the elements and then the windows (`GuiMekanism.java:255-264`), and the
  draw-driven clock below keeps it at 20 Hz whatever the frame rate (§5).
- **A tab that opens a window** pushes the window's spec onto the screen's queue, and the screen
  opens it once the press is dispatched (`addWindow` after the click, as Java does it), skipping a
  window whose type is already open (`GuiWindowCreatorTab.disableTab`).
- **Closing** saves every open window's position, then forgets the screen
  (`GuiMekanism.java:92-103`).
- **The energy display** shows the full number while Shift is held (`IGuiWrapper.java:73-79`);
  the shift answer is the caller's, since reading the keyboard is the host's.

## 4. LATER notes

| Where | LATER | What is missing |
|---|---|---|
| `tile::add_standard_tabs` | E12 | the recipe book component and its window tab |
| `tile::calculate_needed_rows` | — | the upgrade registry's size and the label's measured width are the caller's: no upgrade registry exists yet (`docs/gaps/port-w11.md`) |
| `tile`'s window tabs | — | a window tab's icon does not dim while its window is open (Java's `disableTab`), because an element's `active` cannot follow a per-frame condition; a second press is declined instead |
| `tile`'s security tab | — | nothing: the component's reads, `OwnerDisplay` and `final_data` are all here; only the owner's own settings come from the caller |
| `screens` | E3, E9, D2, D3, D3b, D5 | every machine screen's own elements: `open_root_screen` builds the frame, the standard tabs and the root screen's own tabs (`root_tabs`), and hands the screen to the package that owns its elements |
| `screen::slot` | D3 | the `GuiSlot` element that draws the art this declares, its overlays, warnings and validity check |
| `screen::virtual_slot` | D3 | the `GuiVirtualSlot` element a window's slot is drawn by |
| `screen::MekanismScreen` | D2/D3 | nothing: the gauges, bars and buttons are elements the caller adds |

## 5. Shape decisions, and why

- **`IGuiWrapper` is not a trait.** Java's elements call `gui().getImageWidth()` and the rest
  through the wrapper; in this port an element gets an `InputCtx` (which carries the host and the
  screen) or closes over what it needs, so a wrapper trait would have had exactly one implementor
  and no caller. The screen's methods keep Java's names' meanings.
- **The element tree is reused across a rebuild.** The window id of the opening is the ticket
  (`OpenScreen`), so `screen_init_post` firing again for a resize mounts a widget over the same
  tree. This is Java's `rebuildWidgets` without its persistent-data pass, which exists only because
  Java recreates the elements.
- **The tick is driven from the draw, on the client clock.** Sunrise has no screen tick hook and
  `ScreenWidget` has no `tick` (`docs/gaps/port-d4.md`), so `tick_elapsed` counts 50 ms of client
  time per tick and catches up by at most one, which keeps 20 Hz at any frame rate without
  stalling.
- **Slots are the game's, not elements.** Java adds a `GuiSlot` per menu slot; here the engine's
  slot handling (hover, highlight, click, drag, quick craft, number swap) is driven by the layout
  the screen declares, so a Mekanism slot only needs its art (`screen::slot`) and its window
  (`screen::virtual_slot`). What is left of `GuiMekanism.addSlots` is the *choice* of art.
- **The panel is drawn by the `MenuScreen` callback.** The layout says `own_background`, so the
  engine draws no placeholder panel; the callback draws `mekanism:base` before the engine draws
  the items.
- **`ScreenCatalog` declares the frames.** A menu type's screen needs its slot geometry on the
  client, which the API does not hand the factory (`docs/gaps/port-d4.md`), so this package
  declares it per menu type and registers one factory per declared screen.

## 6. What the tests pin

Unit tests only, with Mekanism's numbers, never the Rust's own answers:

- `utils`: `ARGB.multiplyAlpha` (0x7F × 0.5 → 0x3F); the backdrop box two pixels outside its text.
  The tiling shifts are `mekanism-gui`'s and its own tests pin them.
- `screen::text`: a title centred with the 4-pixel pad across 176 pixels; the inventory label at
  8 and ending 6 before the edge; the right-aligned line at 50 past the label; the screen's own
  lines drawn after its labels.
- `screen::slot`: `SlotType.get`'s nine art names; the art one pixel left and up of the menu slot;
  the skipped-output and ignored-slot rules; a window slot existing only while its window is open.
- `screen::layout`: a Mekanism screen owns its background and labels; a window slot hidden until
  its window opens, at the menu's own positions; a menu with more backing slots than declarations.
- `screen`: `fit` moving the panel without resizing it; a slot hovered only with no window and no
  element over it; an element over a slot taking the pointer from it; the tick at 20 Hz and its
  one-tick catch-up; the 8×8 background rule; the label positions; `container_has_slots`; the
  widget's window-wide hit box (a tab outside the panel must be clickable); a window a tab asked
  for opening once while its type is open; the energy display's Shift answer; the warning
  tracker.
- `screen::widget`: `PanelDraw` shifting every position, size, clip and item while leaving
  measurements alone, and refusing a posed group rather than drawing it unshifted.
- `virtual_slot`: a virtual slot never highlighted at the menu's coordinates; availability by
  window.
- `tile`: the xp tab's 90 and 62; security from the capability; the redstone icons; the security
  tab's owner line and override line; a step queued and drained; the upgrade strip's rows for a
  registry (9 in the first row with a 46-pixel label, then 13 a row); the configuration windows'
  transmission type, eject button and strict input from the components.
- `screens`: no root screen declares slots (its content package places them), the label offsets of
  the boiler and teleporter, lookup by menu name, the tabs each root screen declares, the energy
  cube's security tab at y 6, a root screen opening with its standard tabs, its own tabs and then
  its caller's elements, and the filter list's geometry, row count and move presses.

## 7. What D5 gets from here

- `screen::Blueprint` + `ScreenKind` + `ScreenCatalog::register`: declare a machine's frame and its
  own slots, and register its screen factory.
- `MekanismScreen::new(frame, blueprint, title, inventory)`, `add_element`, `root_mut().text_mut()`
  for a screen's own lines, `elements_mut()` for its windows.
- `tile::add_standard_tabs(screen, pos, &tabs, redstone, security, config)` for the tabs every
  machine has, `TileTabs` to say which, `TileSecurityTab` for the security answer and
  `ConfigTabs::of(config, ejector, upgrade_rows)` for the two configuration windows;
- `screens::open_root_screen(menu, frame, title, inventory, &FrameTabs, body)` to build one of the
  root screens: its frame, the standard tabs, its own tabs and then the body the package owns;
- `screen::slot::{SlotSpec, SlotArt, slot_art}` for the slot art the machine's side configuration
  and slot types earn.
- `screen`'s `energy_display`/`energy_amount`, `track_warning`, `carried_stack`,
  `currently_quick_crafting` for the elements D2 and D3 will bring.
