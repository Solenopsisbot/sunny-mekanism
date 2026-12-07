# Porting ledger: package D5b — the rest of Mekanism's screens

Upstream: `mekanism-src/src/main/java/mekanism/client/gui` (Mekanism 10.8.0,
branch `26.3`, commit `ae01d09a`). MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts with
Mekanism's notice.

Package D5b of [../mekanism-map.md](../mekanism-map.md) §4: the part of D5 that is not
`client/gui/machine` (agent D5a's). Rust lives in `crates/mekanism-feature-screens`.

```sh
cd mekanism-src/src/main/java/mekanism/client/gui
find qio recipe_book robit item tooltip -name '*.java' | wc -l       # 36
find qio recipe_book robit item tooltip -name '*.java' -exec cat {} + | wc -l   # 2,910
cd crates/mekanism-feature-screens && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. The shape, and why it is not Java's

Java's screens are `AbstractContainerScreen` subclasses that own an element tree; this port keeps
package D4's split — a `MenuScreen` (a layout plus callbacks) with a `ScreenWidget` mounted on it —
so a screen here is **data**: a frame ([`frames`]) plus the elements it adds ([`qio`], [`robit`],
[`item`]). Three consequences:

- **A screen is a `ScreenKind`.** `frames::feature_screens` returns the 17 frames this package
  declares, in the same shape D4's `screens::root_screens` does, so the catalog registers them the
  same way. The QIO item viewer's frame is computed from the client config (its slot grid), which
  is why it is not a `const`.
- **Data comes from the package that owns it.** A QIO frequency is E16's, a menu's synced sort
  state is B9's, the Robit's fields are E19's, the anvil's cost is the menu's. Each screen takes a
  small trait of the values it reads ([`qio::viewer::QioViewerMenu`], [`qio::frequency::FrequencyView`],
  [`robit::main::RobitMainView`], [`item::seismic_reader::ColumnSource`], …), the way D4's security
  tab takes its owner lines. A caller supplies the real one; the tests supply Mekanism's numbers.
- **What Java computes in a loop over the world is a function here.** The seismic reader's column
  walk ([`item::seismic_reader::SeismicColumn::of`]) and the recipe book's craftable/display
  decisions (`recipe_book::scaled_requirements`, `can_display`, `select_matching`) are the behaviours, so
  they are separate, testable functions over a caller's data rather than drawing code.

## 2. Where each Java file went

### `qio/` — 12 files, 793 lines

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `GuiQIOItemViewer` | 251 | **Ported** → `qio::viewer` | `ViewerGeometry` (every element's rectangle from the panel size and the configured slot grid), the search field's accepted characters, the resize bounds and the layout's shrink rule, `QioViewerMenu` for the menu's values, `SortChoice`/`DirectionChoice` as the drop-down's and toggle's options. `recreateViewer` is the game's job (`PORTING.md` §4). |
| `GuiQIODashboard` | 40 | **Ported** → `qio::dashboard` | The viewer plus the frequency tab and the security tab; `DashboardKind::Tile`. |
| `GuiPortableQIODashboard` | 39 | **Ported** → `qio::dashboard` | The viewer plus the item's frequency tab; `DashboardKind::Portable`. |
| `GuiQIODriveArray` | 31 | **Ported** → `qio::drive_array` | The frequency tab and `QioFrequencyDataScreen` at `(15, 19)`, `imageWidth - 32` by 46. |
| `GuiQIOFilterHandler` | 129 | **Ported** → `qio::filter_handler` | `FilterHandlerGeometry` (frequency line, both holders, the new-filter button, the scroll bar, the three rows), the bar's selection rule, `FilterHandler` for the filter manager's data. |
| `GuiQIOImporter` | 24 | **Ported** → `qio::filter_handler` | `add_importer_switch` at `(9, 122)`, `imageWidth - 18` wide. |
| `GuiQIOExporter` | 32 | **Ported** → `qio::filter_handler` | `add_exporter_switches`: two `(imageWidth - 18) / 2 - 1`-wide switches two pixels apart. |
| `GuiQIOFilerSelect` | 29 | **Ported** → `qio::filter_handler` (data) | Its three filter creators are the QIO filter windows, which are D3b's `FilterKind` entries (`filter::FilterKind`'s qio rows); the size comes from `filter_select_spec`. |
| `GuiQIORedstoneAdapter` | 105 | **Ported** → `qio::redstone_adapter` | Geometry, the watched item's slot click (shift clears), both toggles' packets, and the status screen's four lines (`status_lines`). |
| `GuiQIOItemFrequencySelect` | 52 | **Ported** → `qio::frequency_select` | `FrequencySelectKind::Item`: the selector with a colour picker, the back button, the 17-pixel title inset. |
| `GuiQIOTileFrequencySelect` | 58 | **Ported** → `qio::frequency_select` | `FrequencySelectKind::Tile`: the same frame without a colour picker, and no generic tabs. |
| `package-info.java` | 3 | — | — |

### `recipe_book/` — 10 files, 1,150 lines

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `BookComponentType` | 10 | **Ported** → `recipe_book::BookComponentType` | `Input`/`Extra`/`Output`, `is_result`. |
| `IGhostRecipeComponent` | 46 | **Ported** → `recipe_book::{GhostComponent, GhostSlot, Entity}` | The slot's stacks, the result flag, the tank capacity (`with_max_tank`), the modulo selection (`get`/`current`). Java's `SlotDisplay`/`ContextMap` are the engine's, so a ghost is handed the resolved stacks. |
| `VirtualRecipeBookComponent` | 220 | **Ported** → `recipe_book::BookOrigin` + component rules | The origin and its `move`, the tab column (`x - 30`, `y + 3`, 27 apart), the background slice (7 in, sampled from 8), the crafting-slot test, when ghosts are cleared (a crafting slot's click, a placed recipe, a new recipe). The widget itself is vanilla's (`LATER(E12)`). |
| `MekanismRecipeBookComponent` | 214 | **Ported** → `recipe_book::{GhostComponents, select_matching, scaled_requirements, tab_entries, filter_name_text}` | The category tabs behind a compass, the "machines with only fluids are craftable" rule, the scaled requirements, the input/output ghost lists. |
| `FactoryRecipeBookComponent` | 66 | **Ported** → `recipe_book::FactoryGhostGroups` | The per-process grouping: a result closes a group, an input after it opens the next, an extra joins every group. |
| `VirtualCraftingRecipeBookComponent` | 87 | **Ported** → `recipe_book::{can_display, place_recipe}` | The grid fit and the grid placement (vanilla's `PlaceRecipeHelper`, reproduced from its bytecode so a crafting window can be filled). |
| `MekanismRecipeButton` | 225 | **Ported** → `recipe_book::buttons::{RecipeButtonState, ResolvedEntry, display_offset, MULTIPLE_DOT_AT}` | The collection's entries, the entry/offset index arithmetic, `current % count`, the "all results agree" and "more recipes" rules, the 4/3-pixel display offset. |
| `MekanismRecipeBookTabButton` | 65 | **Ported** → `recipe_book::buttons::{TabIcon, move_left}` | The 35 by 27 tab, `(x + 14 + moveLeft, y + 5)` for a second icon and `(x + moveLeft + 3 or 9, y + 5)` for the first, `selected ? -2 : 0`. |
| `MekanismOverlayRecipeButton` | 214 | **Ported** → `recipe_book::buttons::{overlay_cells, overlay_grid_position, overlay_sprite, overlay_count_at}` | The 1/2/3-input diamond, the 3-wide fallback, 7-pixel cells 3 in from the corner, the smelting/crafting overlay sprites, the count at `(17 - width, 9)`, `ITEM_RENDER_SCALE` 0.375. |
| `package-info.java` | 3 | — | — |

### `robit/` — 7 files, 458 lines

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `GuiRobit` | 65 | **Ported** → `robit::base` | The five window buttons at `(imageWidth + 3, 10 + 20i)`, the side holder at `(imageWidth, 6)` 106 tall, the security tab at y 120, and the "the screen's own button does nothing" rule. |
| `GuiRobitMain` | 130 | **Ported** → `robit::main` | The greeting's six lines, the power bar at `(27, 74)`, the five left/right buttons, `RobitMainView`. |
| `GuiRobitInventory` | 26 | **Ported** → `robit::screens` (frame) | Its own elements are the base's. |
| `GuiRobitCrafting` | 38 | **Ported** → `robit::screens::add_crafting_arrow` | The arrow at `(90, 35)`; its recipe book is `recipe_book`'s. |
| `GuiRobitSmelting` | 46 | **Ported** → `robit::screens::add_smelting_progress` | The progress bar at `(78, 38)` and the experience tab at y 34. |
| `GuiRobitRepair` | 150 | **Ported** → `robit::screens::{RobitRepairGeometry, cost_line_left, cost_colour, repair_cost_text}` | The name field, the cost line's box and colours (40 and `!hasInfiniteMaterials`), the anvil art's places. |
| `package-info.java` | 3 | — | — |

### `item/` — 5 files, 438 lines

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `GuiDictionary` | 113 | **Ported** → `item::dictionary` | The frame, the target's slot, list and target, the type drop-down, the ten `DictionaryTagType`s, the title's move right of the target, the tag-type reconciliation rule. |
| `GuiPersonalStorageItem` | 28 | **Ported** → `item::personal_storage` | The frame and the security tab for the held item. |
| `GuiPortableTeleporter` | 109 | **Ported** → `item::portable_teleporter` | The status light, the 4 by 52 power bar at `(158, 26)`, the teleport button at `(42, 147)` gated on ready **and** a frequency, the frequency selector at y 14. |
| `GuiSeismicReader` | 185 | **Ported** → `item::seismic_reader` | The five elements, the nine layer icons at `(95, 146 - 16i)` with their 0.8 scale and shifts, the column walk and its block/fluid counts, the read-out's lines. |
| `package-info.java` | 3 | — | — |

### `tooltip/` — 2 files, 71 lines

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `TooltipUtils` | 68 | **Ported** → `tooltip` | `create` for one, none or several messages (several being the lines `formatList` joins with a newline), `BACK`. |
| `package-info.java` | 3 | — | — |

### `element/` — the five pieces D3b left to D5

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `custom/GuiFrequencySelector` | 348 | **Ported** → `parts::frequency_selector` | The 132 by 121 element, its list, the three security buttons, set/delete (50 or 60 wide), the colour slot and button, the name field, the status lines, the button-state rules, the private list's name-only rows. `FrequencyHost` stands in for the three `IGuiFrequencySelector` variants. |
| `custom/GuiDictionaryTarget` | 254 | **Ported** → `parts::dictionary_target` | The 16-square target at `(6, 6)`, its three kinds of content, its tooltip, and the tag-type reconciliation the dictionary applies. The tag lists themselves are `TagCache`'s (E21). |
| `tab/GuiTargetDirectionTab` (38), `tab/GuiToggleClientConfigTab` (44) | 82 | **Ported** → `parts::toggle_tab` | The inset frame, the icon swap on a condition, the "next state" tooltip, the caller's press. |
| `tab/window/GuiCraftingWindowTab` | 110 | **Ported** → `parts::crafting_window_tab` | The three windows' bookkeeping (open slots, the count, disable at three, re-enable on a close) and the tab at `(-26, 34)`. |

## 3. The rules the port keeps exactly

- **The QIO viewer's frame is the config's.** `width = 16 + slotsX * 18 + 18`,
  `height = 43 + slotsY * 18 + 96` (`GuiQIOItemViewer.calcWidth/calcHeight`), and its grid is
  clamped to 8..=16 wide and 2..=48 tall, with the tall end further bounded by
  `clamp(ceil(guiHeight * 0.05 - 8) + 1, 2, 48)` (`QIOItemViewerContainer.getSlotsYMax`). A viewer
  whose configured rows no longer fit shrinks to `fitted_rows`.
- **The search field's characters** are Mekanism's eleven specials, the four query prefixes, and
  letters and digits — nothing else, so a query that cannot parse cannot be typed.
- **Every element's rectangle is Java's**, taken from the constructor that places it; the
  `*Geometry` structs are those numbers and the tests pin them.
- **The filter list's selection** is `(count + 0.5) * scroll` truncated, and zero while the list
  fits (`GuiScrollableElement.getCurrentSelection`).
- **The exporter's two switches** are `(imageWidth - 18) / 2 - GAP` wide with `2 * GAP` between
  them, so an odd width still leaves them equal.
- **A crafting window tab** disables itself at three open windows and re-enables when one closes;
  the next press takes the first window that is not open.
- **The frequency selector's buttons**: the mode's own is inactive; set needs a selection that
  differs from the current frequency; delete needs the player to own it; a private list shows names
  only.
- **The recipe book's craftability**: a recipe with no item requirements is craftable, an
  ingredient's requirement is repeated by the amount its display resolves to, and a requirement
  count past the declared ingredients refuses rather than guessing.
- **The recipe button's arithmetic**: `offsetIndex = current / count`,
  `entryIndex = current - count * offsetIndex`, and a press places `current % count`.
- **The overlay's ingredient grid**: one input at the centre, two either side, three in a diamond,
  more in a 3-wide grid; 7-pixel cells starting 3 pixels in.
- **The seismic column** counts blocks and fluids separately, treats every kind of air as air, and
  shows `readout`'s lines only for what the layer actually is (a liquid shows its fluid, not a
  block name).
- **The repair cost** is red and reads "too expensive" at 40 levels without infinite materials;
  the line is right-aligned inside `[max(60, imageWidth - width - 10), imageWidth - 8]`.

## 4. LATER notes

| Where | LATER | What is missing |
|---|---|---|
| `qio::viewer` | — | `recreateViewer` replaces the screen and the menu when the grid changes, keeping the search text and the open windows. A menu type's screen here is built from data, so a resize is the caller's rebuild (`frames::configured_viewer_frame` re-reads the config). |
| `qio::viewer` | #7741, D4 | the search field's initial focus (`setInitialFocus`) — the screen has no focus entry point (see `docs/gaps/port-d5b.md`) |
| `qio::viewer` | E16 | the drag-and-drop ghost from a recipe viewer onto the grid, and `GuiSlotScroll`'s stack tooltip (D3b's gap) |
| `qio::filter_handler` | E16 | the filters behind the rows: `FilterHandler::row` supplies each row's icon, enabled state and stacks, and E16's QIO manager is its implementor |
| `qio::filter_handler` | D3b, E16 | the QIO filter windows the chooser opens (`GuiQIOItemStackFilter`/`GuiQIOTagFilter`/`GuiQIOModIDFilter` edit windows); the chooser's frames are D3b's `FilterKind` rows |
| `qio::dashboard` | E16 | the frequency's item store behind `QioViewerMenu`/`FrequencyView` |
| `qio::redstone_adapter` | E16, C5 | the count field's packet, the watched item's stack packet (`QIO_REDSTONE_ADAPTER_STACK`) and the fuzzy mode's name |
| `qio::frequency_select` | B3, E16 | the frequency lists (public/trusted/private) and the two "set frequency" payloads, which `FrequencyHost` asks the caller for |
| `parts::frequency_selector` | D1 | the delete button's confirmation dialog (`GuiConfirmationDialog.show(..., DANGER)`) is the caller's; the button sends directly |
| `parts::dictionary_target` | E21 | the tag lists themselves (`TagCache`) and the ghost handler a recipe viewer drops an ingredient through |
| `recipe_book` | E12 | vanilla's book widget: the page, the search box, the filter button and the overlay's own buttons. Its slot cycle is `SlotSelectTime`, which `SlotSelectClock` drives from the screen's frame clock; only vanilla's Ctrl-freeze waits on a modifier read (`docs/gaps/port-w11.md`) |
| `recipe_book` | E12 | the recipe book's window tab (`GuiRecipeBookWindowTab`) and its pinned state, which D1's `tab::window` already frames |
| `recipe_book` | B7 | the collections themselves (`RecipeCollection`, `StackedItemContents`) and which of a collection's recipes match |
| `robit::main` | E19 | the two windows' fields: the rename window's text field and confirm button and the skin list itself. The screen opens both (`RobitRename::spec(27, 16)`, `RobitSkinSelect::with_inputs(4, -12, …)`) |
| `robit::screens` | E19, B9 | the repair menu's `setItemName`/cost and its slot listener; the name field's responder is wired to the caller |
| `item::dictionary` | E21, B9 | the drop-down's list refill (the list element is the caller's to own) and the tag lists |
| `item::portable_teleporter` | E12 | `ClientTickHandler.portableTeleport`'s delay, which `mekanism_client::tick::teleport_plan` decides. The screen's own close is on the press (`player.closeContainer()` in Java), not on the tick |
| `item::seismic_reader` | C1 | the world walk itself: block states, clone stacks and fluid states |
| `item::personal_storage` | B9 | the held item's security capability |
| every screen | E12 | the recipe-viewer glue (`recipeViewerCrafting`, `recipeViewerCategory`) on the elements that carry it |

## 5. Shape decisions, and why

- **A tick drives a button's active state.** Java's `buttonsUpdated` runs when a synced value
  changes; the port has no such callback, so `item::portable_teleporter`'s `ActiveButton` re-reads
  its condition in `Element::tick`, which is the same 20 Hz the screen ticks at.
- **`GuiInsetToggleElement` is restated.** D1's `Tab` draws exactly this frame, but its icon comes
  from a `TabKind` and its stripe from that kind; a tab with a caller's icon and colour has no
  constructor there. `parts::toggle_tab` is that frame, and `parts::crafting_window_tab` reuses it.
- **The frequency selector asks a trait, not a tile.** Java has three `IGuiFrequencySelector`
  variants that differ only in where the lists and the two packets come from; one `FrequencyHost`
  covers all three, and a caller implements the two sends it has.
- **`RecipeButtonState` is the button's state, not a widget.** Vanilla's `RecipeButton` draws 25
  pixels and cycles on the book's clock; what Mekanism changes is what it cycles through and how a
  press resolves, which is the arithmetic here.
- **`place_recipe` reproduces vanilla's placement.** `PlaceRecipeHelper` is the engine's, and a
  crafting window's ghost needs it; it is ported from 26.3's bytecode and tested against the 3x3
  cases (a full grid, a 2x2 in a 3x3, a single centred ingredient).

## 6. What the tests pin

Unit tests only, with Mekanism's and vanilla's numbers, never the Rust's own answers: the viewer's
size and every rectangle, its search characters, the row bounds and the shrink rule; the filter
handler's two holders and three rows, the exporter's half-width switches and an odd width; the
redstone adapter's five rectangles and its four status lines; the frequency selector's 132 by 121
grid, its button rules and its list rows; the dictionary's ten tag types and its title's move; the
book's 147 by 166, its tab column, its background slice, the factory grouping, craftability, the
placements, the tab list; the button's cycling, its multiple-result rule and its offsets; the overlay
grid, sprites and count position; the Robit's five buttons, the greeting's six lines and the repair
cost's colours and box; the seismic reader's nine layers, the column's counts and its read-out; the
tooltip's 0/1/n messages; the frames' sizes and label offsets; the number formatting.
