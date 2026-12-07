# Porting ledger: package D1 — the GUI element core, windows and tabs

Upstream: `mekanism-src/src/main/java/mekanism/client/gui/element` (Mekanism
10.8.0, branch `26.3`, commit `ae01d09a`). MIT, © 2017-2025 Aidan C. Brady. Every Rust file starts
with Mekanism's notice.

Package D1 of [../mekanism-map.md](../mekanism-map.md) §4: `GuiElement.java` (714 lines),
`element/window` (1,542) and `element/tab` (1,096). Rust lives in `crates/mekanism-gui`: 5,297
lines across 14 files, 23 unit tests. Verified with
`cargo check -p mekanism-gui && cargo test -p mekanism-gui && cargo clippy -p mekanism-gui --all-targets -- -D warnings`.

Method for the counts:

```sh
cd mekanism-src/src/main/java/mekanism/client/gui/element
wc -l GuiElement.java
find window -maxdepth 1 -name '*.java' | xargs wc -l | tail -1     # the filter windows are D3b's
find tab -maxdepth 1 -name '*.java' | xargs wc -l | tail -1        # tab/window is D3b's
cd crates/mekanism-gui && find src -name '*.rs' | xargs wc -l | tail -1
```

## 1. The shape, and why it is not Java's

Mekanism's elements are `GuiElement extends AbstractWidget` objects in a tree, dispatched by
`ContainerEventHandler` and by `GuiUtils.findChild`'s reverse loops, and drawn once translated by
the container panel's origin. The port keeps every one of those rules but changes the encoding:

- **One trait, one state struct.** [`Element`](../crates/mekanism-gui/src/element/mod.rs) is the
  trait; [`ElementState`](../crates/mekanism-gui/src/element/mod.rs) holds what every element has
  (rectangle, visible, active, overlay, button background, tooltip, click sound, dragging, the
  focused child, children, position-only children). An element is a struct with an `ElementState`
  that returns it from `state`/`state_mut`; every behaviour Java inherits from `AbstractWidget`
  and `GuiElement` is one provided method. No Java class hierarchy, no `super` chains.
- **Identity instead of object equality.** `GuiElement.childrenContainsElement(e -> e == this)` and
  `ComponentPath` focus paths compare objects; a tree of `Box<dyn Element>` cannot. Every element
  gets an `ElementId` at construction, the parent records the focused child's id, and
  `checkWindows` compares the walker's window scope rather than searching the window stack (see
  §3), so no element needs a back-reference to its parent.
- **Coordinates are panel-relative on every level.** Mekanism constructs a child with
  `relativeX + offset` and draws the whole tree under one `translate(leftPos, topPos)`
  (`GuiElement.java:579-588`), so a child's rectangle is never offset again. The port states that
  in [`Rect`](../crates/mekanism-gui/src/geometry.rs) and converts the absolute pointer once, in
  [`ScreenFrame::to_panel`](../crates/mekanism-gui/src/screen.rs).
- **The screen half of `GuiMekanism`.** D4 owns the screen; D1 owns the part elements use:
  [`ElementScreen`](../crates/mekanism-gui/src/screen.rs) keeps the panel frame, the window stack,
  the selected window and the event order. Its methods take `&mut dyn ClientHost` and the root
  element, and are the five entry points a screen widget calls (click, release, drag, scroll, key,
  char) plus `render`, `render_tooltips` and `tick`.
- **Windows take themselves out of the stack while they run.** Java aliases `this` freely; Rust
  cannot borrow `ElementScreen` mutably while dispatching into a window it owns. The screen moves
  the window vector out, walks it, puts it back and then applies the [`WindowRequest`]s the
  windows queued (add, close, raise, toggle pin) — the same effects Java's `addWindow`,
  `removeWindow` and `windows.moveUp` have, in the same order. A window body therefore closes its
  window by asking, not by removing itself.
- **A window's contents are a body.** `GuiWindow` subclasses override `renderForeground` and
  `close`; here a [`WindowBody`](../crates/mekanism-gui/src/window/mod.rs) does that for a
  concrete [`Window`], and a [`WindowSpec`] carries the size, position, window type, children and
  body. The ten sub-windows of this package are `spec()` constructors, so a screen opens one with
  `ElementScreen::open_window(spec, host)`.
- **Text is its own module.** `IFancyFontRenderer` is package E11's file (render root), but every
  element draws through it and no package before D1 owns it. [`text`](../crates/mekanism-gui/src/text.rs)
  ports the parts the elements use — the four text colours, `drawScrollingString` (including
  `getOverflowedBy`'s wave and the left-to-right sign flip), the scaled form through a `GuiCanvas`
  scope, and `WrappedTextRenderer`. E11 should keep this module or replace it wholesale; nothing
  else in the port should grow a second copy.

## 2. Where each Java file went

### `GuiElement.java` and the root elements it needs

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `GuiElement` | 714 | **Ported** → `element::Element` + `ElementState` | Children, focus, tooltips, `checkWindows`, the two draw passes, the input order, `ButtonBackground`, drag/click model. `updateWidgetNarration` is dropped (vanilla narration is the engine's, and Java's is a TODO). |
| `GuiElement.ButtonBackground` | 33 | **Ported** → `element::ButtonBackground` | `mekanism:button` and `mekanism:button_digital`, with the `_focus`/`_inactive` suffix rule. |
| `GuiInsetElement` | 96 | **Ported** → `tab::InsetGeometry` (geometry) + `tab::Tab` (art) | The border arithmetic is separate so D2's gauges and D3's buttons use the same numbers; the warning overlay (`ISupportsWarning`) is package C3/B9's and is a `LATER(B9)` on the draw path. |
| `GuiSideHolder` | 62 | **Ported** → `tab::Tab`'s holder strip | `holder_left`/`holder_right` tinted by the tab colour; the armour slot holder is D3's. |
| `GuiTexturedElement` | 61 | **Not ported here** | Package D3b (root widgets); the tab frame draws its own sprites. |

### `element/window` (1,542 lines)

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `GuiWindow` | 255 | **Ported** → `window::Window` | `calculateTarget` snapping, the top-18-pixel drag and its clamp, pinning, Escape, `InteractionStrategy`, the shadow/panel/blur art, `getTitlePadStart`/`getTitlePadEnd`. `renderBlur` is drawn for every window but the top, as Java does. |
| `GuiCloseButton` | 15 | **Ported** → `window::WindowButton::close` | 8x8 at (+6, +6), `mekanism:button/close`, `gui.mekanism.close` tooltip. D3's `GuiCloseButton` should be this element with its tooltip. |
| `GuiPinButton` | 20 | **Ported** → `window::WindowButton::pin` | 16x8 at (+16, +6), `button/unpinned` or `button/pinned`, `gui.mekanism.pin`/`unpin`. `WIDTH = 16`. |
| `GuiConfirmationDialog` | 69 | **Ported frame** → `window::ConfirmationDialog` | 140 wide, `33 + 9 * lines` high, centred, focus overlay, `PADDING = 5`, two 50x18 buttons 24 above the bottom. The wrapped title is measured with `ClientHost::text_split` (the Java constructor measures with the font). `DialogType.NORMAL`/`DANGER` keeps the colour flag. |
| `GuiCraftingWindow` | 69 | **Ported frame** → `window::CraftingWindow` | 124x80, `InteractionStrategy.ALL`, numbered title at y 6. `LATER(D3, E16)`: the nine virtual slots, the arrow and the clear button. |
| `GuiRobitRename` | 54 | **Ported frame** → `window::RobitRename` | 172x58, focus overlay, every click. `LATER(D3, E19)`: the name field and the confirm button. |
| `GuiMekaSuitHelmetOptions` | 71 | **Ported frame** → `window::MekaSuitHelmetOptions` | 140x140, `InteractionStrategy.NONE`, title and the three column labels, opacity and jitter labels at their Java positions and 0.8 scale. `LATER(D2/D3, E15)`: the pickers, sliders and compass switch. |
| `GuiColorWindow` | 424 | **Ported frame** → `window::ColorWindow` | The size rule (`158 + 26 alpha + 83 preview` by `140 + 12 alpha`) and the title. `LATER(D3b, E12)`: the colour, shade, hue and alpha pickers, the hex field and the entity preview. |
| `GuiRecipeBookWindow` | 154 | **Ported frame** → `window::RecipeBookWindow` | 147x176, `InteractionStrategy.ALL`, pinnable. `LATER(E12)`: the vanilla recipe book widget. |
| `GuiRobitSkinSelect` | 62 | **Ported frame** → `window::RobitSkinSelect` | 168x190, title at y 7. `LATER(D3, D3b, E19)`: the skin scroll list and the two buttons. |
| `GuiSideConfiguration` | 184 | **Ported frame** → `window::SideConfigurationWindow` | 156x135, `ALL`, title pad end 18, `CONFIG_TYPE` title, the eject line at (38, 25) in an 80x12 box, the `SLOTS` label at y 120. `LATER(D3, C4)`: the six side buttons, the eject and clear buttons, the transmission tabs the window hosts. |
| `GuiTransporterConfig` | 86 | **Ported frame** → `window::TransporterConfigWindow` | 156x119, `ALL`, pad end 18, strict-input line at (38, 15), the `INPUT` label at (18, 105) and `OUTPUT` at (86, 68). `LATER(D2/D3, C4)`: the slot, the colour and side buttons. |
| `GuiUpgradeWindow` | 111 | **Ported frame** → `window::UpgradeWindow` | 198 wide, `76 + max(18, 12 * rows)` high, `ALL`, title at y 5, the `UPGRADE_NO_SELECTION` text. `LATER(D2, D3, D3b)`: the scroll list, progress bars, uninstall button and two virtual slots. |
| `window/filter/**` (18 files) | 1,138 | **Not ported here** | Package D3b (§4 of the map). |

### `element/tab` (1,096 lines)

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `TabType` | 20 | **Ported** → `tab::TabKind` | The icon, the stripe colour, the description key and `getYPos`'s default 6 per tab kind. |
| `GuiTabElementType` | 27 | **Ported** → `tab::Tab` + `tab::InsetGeometry` | 26x18 at `x = -26`, `y = type.getYPos()`, icon 18x18 one border in and one pixel towards the panel. |
| `GuiInsetToggleElement` | 29 | **Ported** → `tab::Tab::overlay` | A toggled tab swaps its icon (`getOverlay`); the predicate is the caller's closure. |
| `GuiConfigTypeTab` | 52 | **Ported** → `TabKind::ConfigType` | The five transmission icons and colours; the click switches the window's current type (the caller's closure). |
| `GuiRedstoneControlTab` | 63 | **Ported** → `TabKind::RedstoneControl` | 26x18 at `x = imageWidth`, y 137, right side; left click `NEXT_REDSTONE_CONTROL`, right click `PREVIOUS_REDSTONE_CONTROL`; the four mode icons and their tooltips. |
| `GuiSecurityTab` | 177 | **Ported frame** → `TabKind::Security` | 26x18 at `x = imageWidth`, y 34 (or a caller's y), public/private/protected icons; left/right clicks step the mode. The tooltip's owner lines need B3's `SecurityUtils.getFinalData` and A7's owner display, which is why the tab takes a tooltip closure. |
| `GuiEnergyTab` | 66 | **Ported frame** → `TabKind::Energy` | 26x26 at `x = -26`, y 137; the tooltip is the caller's `USING`/`NEEDED` lines, as Java's three constructors build them from the machine. |
| `GuiSortingTab` | 37 | **Ported** → `TabKind::Sorting` | 35x18 at `(-26, 62)`, the on/off line at y 24 drawn by the caller's label closure. |
| `GuiVisualsTab` | 52 | **Ported** → `TabKind::Visuals` | 26x18 at `(-26, 6)`; the tooltip names the state and the "too big" warning. |
| `GuiQIOFrequencyTab` | 59 | **Ported** → `TabKind::QioFrequency` | 26x18 at `(-26, 6)`; the click asks the server to open the frequency selector (`tile_button`/`item_button`, D4/E16). |
| `GuiContainerEditModeTab` | 62 | **Ported** → `TabKind::ContainerEditMode` | 26x18 at `(imageWidth, 138)`, both/fill/empty icons, left/right step the mode. |
| `GuiAmplifierTab` | 61 | **Ported** → `TabKind::Amplifier` | 26x18 at `(imageWidth, 109)`, off/entity/contents icons, left/right step the output mode. |
| `GuiXpContainmentTab` | 54 | **Ported frame** → `TabKind::XpContainment` | 26x18 on either side at a caller's y; the recipe-book offset (`y -= 28`) is the caller's, since it depends on whether the screen has a recipe book (D4/E12). |
| `GuiHeatTab`, `GuiWarningTab` | 136 | **Ported** → `tab::TabKind::Heat`/`Warning` with `Tab::heat`/`Tab::warnings` | 26 by 26 `GuiTexturedElement`s at y 109, not inset tabs: the whole box is the sprite and the hit test. The heat tab reads its icon from the client's temperature unit, names it under the caller's lines, and steps it on a press; the warning tab is shown only while its tracker has a warning and lists `ISSUES` above them. |
| `GuiBoilerTab`, `GuiMatrixTab`, `GuiTargetDirectionTab`, `GuiToggleClientConfigTab` | 199 | **Not ported here** | Their contents are E9's multiblock stats, E7's target direction and A4's client settings; the frame they would use is `Tab` and `InsetGeometry`. |
| `tab/window/**` | 279 | **Not ported here** | Package D3b (the tab that opens a window). |

## 3. The rules the port keeps exactly

### Elements

- **Reverse order** for hit tests, clicks, key presses, characters and pointer hits; **forward
  order** for drawing and for `mouseDragged`/`mouseReleased` fan-out (`GuiUtils.java:56-121`,
  `GuiElement.java:434-475`).
- A press goes to every child from the top down until one takes it; each child's `mouseClicked`
  runs even when a lower one would have taken it, because Java's focus clearing depends on it.
  After a child takes it, that child is focused; if none does and there are children, the focus is
  cleared (`GuiElement.java:434-446`).
- A hit test is the element's own rectangle **or any child's**, half-open on both axes
  (`AbstractWidget.isMouseOver`).
- While a window covers the pointer, an element outside it is neither hovered nor clicked
  (`checkWindows`, `GuiElement.java:534-550`). The walker sets `window_hovering` (the topmost
  window under the pointer) and `window_scope` (the window being walked); `windows_allow()` is
  their comparison, which is Java's `window.childrenContainsElement(e -> e == this)` without the
  search.
- Two draw passes (`onRenderForegroundBoth`): an element whose `renderForegroundAboveItems()` is
  true is drawn in the above-items pass; that flag is true when any child asks for either pass.
- `move` changes the relative position and recurses; `resize` only recurses, because the tree is
  panel-relative (`GuiElement.java:205-240`).
- Button art: `inactive` while inactive, `focus` while hovered **or focused**, else `base`; the
  label is `getButtonTextColor` centred in `height + 1` with a 2-pixel pad and a shadow
  (`GuiElement.java:609-640`).
- Tooltip: the element's own first, then each hovered child's over it
  (`GuiElement.java:315-329`).

### Windows

- A window opens where it was last closed, pulled inside the scaled screen
  (`calculateTarget`), inheriting the saved pin.
- A press in the window's top 18 pixels starts a drag; each drag event moves by
  `round(mouse - pressStart) - previousDelta`, clamped to `[-absoluteX, scaledWidth - right]` and
  `[-absoluteY, scaledHeight - bottom]`.
- A click the window does not take is swallowed unless the strategy is `ALL`; with `CONTAINER`,
  a click over the panel's last 90 pixels (the player's inventory) passes through when the menu
  has slots.
- Escape closes an unpinned window; a pinned one keeps it open.
- Closing saves `(relativeX, relativeY, pinned)` and focuses the next window down, or clears the
  selected window and reports `lastWindowRemoved`.
- The stack is drawn bottom first; every window but the top is covered by the blur sprite; each
  window is its own stratum above the elements (`GuiMekanism.java:195-250`).
- Input order: windows top-down, then the elements. The window that took a press is raised after
  the press ran, and loses/gains focus as it does (`GuiMekanism.java:520-562`, `:819-857`).

## 4. LATER notes

Every place where the machinery behind a window or a tab is a later package's says so in code and
here:

| Where | LATER | What is missing |
|---|---|---|
| `window::SideConfigurationWindow` | D3, C4 | the six side buttons, the eject/clear buttons, the hosted transmission tabs |
| `window::TransporterConfigWindow` | D2/D3, C4 | the slot, the colour button, the side buttons, the strict-input button |
| `window::UpgradeWindow` | D2, D3, D3b | the scroll list, progress bars, uninstall button, two virtual slots |
| `window::CraftingWindow` | D3, E16 | nine virtual slots, the crafting arrow, the clear button |
| `window::RobitRename` | D3, E19 | the name field and confirm button |
| `window::RobitSkinSelect` | D3, D3b, E19 | the skin list and two buttons |
| `window::MekaSuitHelmetOptions` | D2/D3, E15 | three colour pickers, two sliders, the compass switch |
| `window::ColorWindow` | D3b, E12 | the pickers, the hex field, the entity preview |
| `window::RecipeBookWindow` | E12 | the vanilla recipe book |
| `tab::TabKind::Security` | B3, A7 | the owner and override lines of its tooltip |
| `ElementScreen` | #7741 | the selected window belongs to the open menu once menu attachment holders land |
| every element's warning overlay | B9, C3 | `ISupportsWarning` and the warning tracker |

## 5. Shape decisions, and why

- **A defaulted dispatch method needs a named helper.** Rust has no `super`, so an override that
  calls `Element::mouse_clicked(self, …)` calls *itself*: `Window` did, and the drag test
  overflowed its stack. Every defaulted method whose body an element wants to keep is split in
  two: the trait method (the one the tree calls) and a named body (`dispatch_click_children`,
  `dispatch_drag_children`, `dispatch_key_children`, `dispatch_char_children`, `hit_test_own`)
  that an override calls. The same applies to `hit_test_panel`, whose default is `hit_test_own`.
  Any later element that overrides one of these calls the helper, never the trait method.
- **Elements are `Send` and `Any`.** A screen mounts its root as a mod API `ScreenWidget`, which is
  `Send`, so the tree must be: `Element: Send`, and every stored callback (`HostCallback`,
  `ClickCallback`, `SpriteSource`, `TooltipSource`) and `WindowBody` require `Send`. The tree still
  never leaves the client thread. The window stack is a plain `Vec<Window>` — a `Window` is sized,
  so boxing it bought nothing. `Any` is the second half: every element is `'static` (the screen
  owns its tree), and Java's `syncFrom` copies its argument by casting it to the subclass it
  rebuilds (`(GuiLongGraph) element`). A trait method cannot cast `&Self`, so
  [`element::as_any`](../crates/mekanism-gui/src/element/mod.rs) upcasts the trait object and one
  implementation covers every element; `Element::sync_children_from` is the same default body
  named, for an element whose `sync_from` copies its own state and then calls the base's child
  loop (see the helper rule above). Both are D1's, where the tree is.
- **`ElementScreen` is D1's, not D4's.** The element trait's `checkWindows` and the window stack
  are one mechanism; splitting them across packages would have made D4 reach into D1's internals.
  D4's screen owns the root element, the screen widget and the menu, and calls `ElementScreen`'s
  entry points.
- **Window requests instead of `&mut` aliasing.** A window body asks the screen for what Java does
  to `gui` directly; the screen applies the requests after the dispatch, which also makes the
  ordering testable (`addWindow`'s focus transfer, then the close's next-window focus).
- **`WindowPositions` is a trait.** The real store is the client config's `[window]` table
  (`mekanism_config::MekanismConfig::client().last_window_positions`, keys from B9's
  `WindowType::save_key`), and tests use `MemoryWindowPositions` behind an `Arc`.
- **The inset geometry is its own type.** D2's gauges and bars and D3's buttons are all inset
  elements; the border arithmetic and the icon rectangle live in one place.
- **Tab clicks are closures.** A tab's action is "send this interaction to this tile", and the
  tile is the screen's. `Tab::sends(pos, interaction, right_interaction)` is the common case; the
  closure form covers the tabs that open a window or toggle a client setting.
- **Colours are constants in `tab::colors`.** `SpecialColors` is E12's and its colour atlas can
  override every entry; until then these are the defaults E12 will read (or move).

## 6. What the tests pin

Unit tests only; they use Mekanism's numbers, never the Rust's own answers:

- `geometry`: the half-open hit box (`AbstractWidget.isMouseOver`) and `TextAlignment.getTarget`'s
  three alignments, including `RELATIVE` in both directions.
- `element::dispatch`: a press is stored relative to the panel, Shift is read from the modifier
  bits, and `key.keyboard.escape` is what Escape is called.
- `text`: `getOverflowedBy` starts at the beginning at time zero, reaches the whole overflow in
  half a period, and a one-pixel overflow still takes the three-second minimum period; the six
  `SpecialColors` GUI text defaults.
- `window::positions`: an unmoved window reports `Integer.MAX_VALUE`, a closed one remembers its
  place and pin, writing the same values saves nothing, and a crafting window is keyed by its
  index.
- `window::tests`: `calculateTarget`'s four branches with a 176-wide panel in a 427-wide screen;
  snapping and pin inheritance through the store; the drag starting on the title bar and clamping
  to the scaled screen's right and bottom edges; the newest window hovering over an older one and
  a click raising the older one; Escape closing an unpinned window and sparing a pinned one;
  closing the top window focusing the next one and the last close reporting `lastWindowRemoved`;
  `CONTAINER` swallowing a click outside the window and `ALL` passing it through; a confirmation
  centred with `33 + 9 * lines` and its two 50x18 buttons; the title starting at 30 for a pinnable
  window and 12 otherwise.
- `tab`: the inset icon rectangle on both sides (border 4, one pixel towards the panel), the tab
  kinds' colours, icons and sizes from `SpecialColors` and the `Gui*Tab` constructors, and which
  buttons a tab takes.

## 7. What D2, D3, D3b and D4 get from here

### D2 — gauges, bars, progress, graphs

- `Element` + `ElementState`: a gauge is an element with a `rect`; override `render_widget` for
  the fill and `render_background_overlay` for the frame.
- `tab::InsetGeometry`: the border and icon arithmetic the bars and gauges share with the tabs.
- `text`: the screen text colour and the scaled line drawing the gauges' labels use.
- `ElementScreen` for any gauge that opens a window (the energy tab's tooltip is a caller's
  closure, not a window).

### D3 — buttons, item slots, text

- `Element::click_self`, `on_click`, `is_valid_click_button`, `play_click_sound`,
  `button_blit_color`, `label_text_color`, `button_text_color`, `display_button_text_shadow`,
  `message`: `MekanismButton`, `MekanismImageButton` and `TranslationButton` are a `message` and
  an `on_click`.
- `ButtonBackground::{Default,Digital}` and `Element::draw_button` for the default and digital
  art; `window::WindowButton` is already `GuiCloseButton` and `GuiPinButton` — reuse it rather than
  writing a second close button.
- `window::sub::TextButton` is a throwaway labelled button for the sub-windows; when D3's
  `TranslationButton` lands, those specs should use it and `TextButton` should go.
- `geometry::Rect` and the `DrawCtx`'s `mouse` are in panel coordinates, as the slots' are.

### D3b — scroll panes, dropdowns, filters, module screens

- `Element::hit_test_panel` is what a scroll pane must clip: a row scrolled out of view is not
  hovered. Until `DrawContext::contains_point` exists (`docs/gaps/port-d1.md`), the pane must test
  the viewport itself in `hit_test_panel`.
- `ElementState::{children_mut, position_only_children}` for filter windows' nested panels.
- `Element::sync_from` + `has_persistent_data`/`element_type` for a scroll pane's persistent data
  across a screen rebuild.
- `WindowSpec`/`WindowBody` for `window/filter/**`: a filter window is a spec with its text field
  as a child and a body that draws the filter's own labels.

### D4 — the screen base

- `ElementScreen::new(frame)`/`with_positions`, then:
  - `add_window`/`open_window(spec, host)` to open one, `windows()`/`top_window()` to read the
    stack, `set_frame` on a resize, `set_container_has_slots` from the menu it opened;
  - `render(root, draw, mouse, partial)` and `render_tooltips(root, draw, mouse)` from the screen
    widget's `render` (after translating to the panel origin);
  - `mouse_clicked`/`mouse_released`/`mouse_dragged`/`mouse_scrolled`/`key_pressed`/`char_typed`
    from the screen widget's callbacks (absolute mouse), `tick`, `close_all` on close;
  - `take_last_window_removed()` to stop tracking the closed window's values, and
    `selected_window()` to read what the server was told.
- The root element: one struct holding an `ElementState`, with the screen's own children added by
  `adopt_child`. Mount it as one `ScreenWidget` (`bounds` = the panel rect; `render` forwards to
  `ElementScreen::render`).

## 8. Gaps

`docs/gaps/port-d1.md`: `DrawContext::contains_point` (scissor-aware hovering), the font's
direction for scrolling text, and `LATER(#7741)` for the selected window's menu home. Everything
else this package needs exists in the mod API.

## 9. Package D2 — gauges, bars, progress, graphs

Upstream: `mekanism-src/src/main/java/mekanism/client/gui/element/{gauge,bar,progress,graph}`
(Mekanism 10.8.0, branch `26.3`, commit `ae01d09a`). MIT, © 2017-2025 Aidan C. Brady. Package D2
of [../mekanism-map.md](../mekanism-map.md) §4. Rust lives in `crates/mekanism-gui/src/`:
`gauge/mod.rs`, `gauge/tiling.rs`, `bar/mod.rs`, `progress/mod.rs`, `graph/mod.rs` — 3,664 lines,
30 unit tests.

Method for the counts:

```sh
cd mekanism-src/src/main/java/mekanism/client/gui/element
find gauge bar progress graph -maxdepth 1 -name '*.java' | xargs wc -l | tail -1
cd crates/mekanism-gui && wc -l src/gauge/mod.rs src/gauge/tiling.rs \
    src/bar/mod.rs src/progress/mod.rs src/graph/mod.rs | tail -1
grep -c '#\[test\]' src/gauge/mod.rs src/gauge/tiling.rs src/bar/mod.rs src/progress/mod.rs src/graph/mod.rs
```

### The shape, and why it is Java's but not Java's classes

Mekanism has one abstract `GuiGauge` with five subclasses, one `GuiBar` with six, and two
`GuiGraph` subclasses. The port keeps every drawing rule and replaces the hierarchy with data:

- **A gauge is one struct.** [`Gauge`](../crates/mekanism-gui/src/gauge/mod.rs) holds an
  `ElementState`, a `GaugeType` (frame colour plus box size) and a `GaugeContents` enum of the
  three ways to be fed — an energy container, a tank readout closure, a number readout — so the
  fill maths, the warning art and the tooltip are written once instead of in five subclasses.
  `GuiMergedTankGauge` is [`MergedGauge`], which owns a fluid gauge and a chemical gauge and draws
  whichever the merged tank currently holds.
- **A bar is one struct with a `BarContents` trait.** The six bar subclasses differ only in what
  they draw inside the frame, so `Bar` draws the frame, the warning backdrop and the half-stripe,
  and `DigitalContents`/`PowerContents`/`RateContents`/`DynamicRateContents`/`TankContents` draw
  the fill. `EmptyContents` is `GuiEmptyBar`.
- **Progress and graphs are ordinary elements.** `Progress` is `GuiProgress` with its two sprites
  and its fill geometry; `Graph` is `GuiLongGraph` and `GuiDoubleGraph` in one element, with the
  sample kind in `GraphValues` so each keeps its own arithmetic.
- **Levels are closures, not live objects.** Java's handlers (`IBarInfoHandler`,
  `IProgressInfoHandler`, `IEnergyInfoHandler`) are read while drawing; a `DrawCtx` here carries no
  host, so each element takes the same values as a closure the screen owns. The exception is the
  energy gauge and the container form of `PowerContents`, which keep an
  `Arc<dyn EnergyContainer>` because the mod API's energy container reads amount and capacity
  without a host.

### Where each Java file went

#### `element/gauge` (1,065 lines)

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `GuiGauge` | 172 | **Ported** → `gauge::Gauge` | The frame sprite, the contents fill, the warning backdrop and its half-stripe, the bar overlay, the label above the contents lines, `dummy` gauges, and the tooltip rebuilt only when its lines change. |
| `GaugeType`, `GaugeInfo`, `GaugeOverlay` | 85 | **Ported** → `gauge::{GaugeType, GaugeInfo, GaugeOverlay}` | The five box sizes, the six frame sprites, `GaugeInfo::get(DataType)`, and `GaugeType::with_data_type`. |
| `GuiEnergyGauge` | 121 | **Ported** → `gauge::GaugeContents::Energy` | Holds its `EnergyContainer` and reads it while drawing: `energy_scaled_level` truncates where a tank rounds. The tooltip line is an `EnergyText` closure (see below). |
| `GuiTankGauge` | 197 | **Ported (drawing and tooltip)** → `gauge::TankReadout` + `GaugeContents::Tank` | Level rounding, the empty/full/infinite cases, `GENERIC_STORED(_MB)`'s stored line, the recipe ghost, and the gauge dropper's press through `Gauge::with_dropper` + `dropper_action`. `LATER(D4, C4)`: the configurator tooltip. |
| `GuiFluidGauge`, `GuiChemicalGauge` | 250 | **Ported** → `GaugeContents::Tank` with `TankKind::Fluid`/`Chemical` | The sprite and tint come from the readout; the ghost's own fraction and tints are `Gauge::set_ghost`. |
| `GuiMergedTankGauge` | 172 | **Ported frame** → `gauge::MergedGauge` | Two gauges, the current side from the caller, the fluid fallback while empty, the ghost taking precedence, and the dropper press going to both gauges while the tank is empty. |
| `GuiNumberGauge` | 56 | **Ported** → `GaugeContents::Number` | `(int) ((height - 2) * scaledLevel)`, its own icon and line. |

#### `element/bar` (666 lines)

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `GuiBar` | 118 | **Ported** → `bar::Bar` | The base sprite, `calculateSize`, the warning backdrop and the bar-shaped half-stripe, the tooltip from the contents. |
| `GuiEmptyBar` | 13 | **Ported** → `bar::Bar::empty` + `EmptyContents` | Level always 0; horizontal when at least as wide as tall. |
| `GuiDigitalBar` | 23 | **Ported** → `bar::DigitalContents` | The internal sprite, `calculateSize` wide. |
| `GuiHorizontalPowerBar`, `GuiVerticalPowerBar` | 95 | **Ported** → `bar::PowerContents` | Both the container and the handler forms; the vertical one fills from the bottom. |
| `GuiHorizontalRateBar`, `GuiVerticalRateBar` | 49 | **Ported** → `bar::RateContents` | A sprite region cut to the fill, from the top left or the bottom. |
| `GuiDynamicHorizontalRateBar` | 43 | **Ported** → `bar::DynamicRateContents` | Per-column colour from a `ColorFunction`; `heat_color` is `ColorFunction.HEAT` until package B's `common/lib/Color` lands. The `GUI_DST_COLOR` multiply is approximated with a per-column tint (`docs/gaps/port-d2.md`). |
| `GuiTankBar` | 178 | **Ported (drawing and tooltip)** → `bar::TankContents` | Tiled fill, `divideToLevel` level, the stored line, the ghost with its red/white tints, and the dropper press (`Bar::with_dropper`). |
| `GuiFluidBar`, `GuiChemicalBar` | 231 | **Ported** → `bar::TankContents` | The ghost's sprite and tint, the ingredient hooks are E12's. |

#### `element/progress` (231 lines) and `element/graph` (247 lines)

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `ProgressType` | 69 | **Ported** → `progress::ProgressType` | Twelve sizes, `empty`/`full`/`warning` sprite ids, `isVertical`, `isReverse`, and the flame's missing warning sprite. |
| `GuiProgress` | 139 | **Ported** → `progress::Progress` | The empty sprite, the clamped progress, the fill geometry with the `BAR` gutter and the reversed left arrows, the warning sprite at full width, and the colour gradient (one column at a time; see the gap). |
| `IProgressInfoHandler`, `IBooleanProgressInfoHandler` | 23 | **Ported** → `Progress::new`, `Progress::boolean`, `Progress::with_active` | `getProgress = fill ? 1 : 0` is the `boolean` constructor. |
| `GuiGraph` | 90 | **Ported** → `graph::Graph` | One column per sample, the fading integral column, the hovered column and pixel, the tooltip on a one-pixel rect. |
| `GuiLongGraph`, `GuiDoubleGraph` | 168 | **Ported** → `graph::Graph::long`/`double` + `GraphValues` | Each keeps its own height expression, including the long form's `long` multiply. `LATER(D1)`: `syncFrom`'s copy of the history. |

### The rules the port keeps exactly

- A gauge fills `max(1, round(fraction * (height - 2)))`; an energy gauge fills
  `max(1, (int) ((height - 2) * divideToLevel(energy, capacity)))` — truncated, not rounded — and
  is full at `Long.MAX_VALUE`; a tank with no capacity for what it stores draws nothing.
- A gauge's contents are tiled `UP_RIGHT` from the bottom, a bar's `DOWN_RIGHT` from the near edge,
  both inside a scissor of exactly the fill's box, with the tiling shift `sprite - desired % sprite`.
- A bar and a progress fill `Mth.ceil(progress * (size - 1)) + 1`, so a started arrow is never
  empty; `ProgressType::Bar`'s one-pixel gutter makes its progress `width - 2` wide.
- The warning backdrop is the inner rectangle; the warning stripe is the bottom half of a
  horizontal bar, the right half of a vertical one, and the right half of a gauge, drawn only past
  0.98 of the fill (`0.98` of the scale for a gauge, `>= 0.98` of the level for a bar).
- A gauge's tooltip is its label and then its contents line; a bar's is its contents'; a graph's
  is the hovered sample, on a one-pixel column, rebuilt only when the sample changes.
- A recipe ghost fills between a quarter and three quarters, over a pale red layer, under a pale
  white one, and reports itself as persistent data (`hasPersistentData`).

### LATER notes

| Where | LATER | What is missing |
|---|---|---|
| `gauge::Gauge`, `bar::Bar` | D4, C4 | the configurator tooltip (`GuiGauge.updateTooltip`'s side-configuration branch): it needs the machine's side configuration through the screen |
| `gauge::TankPress` | D4, C4 | the screen side of the dropper press: `Gauge::with_dropper`/`Bar::with_dropper` take the held-stack test and the tank index, which the screen builds from `MekanismScreen::carried_stack` and its menu's tanks |
| `gauge::Gauge`, `graph::Graph` | D1 | `Element::sync_from` cannot name the concrete element, so a rebuilt screen loses a gauge's recipe preview and a graph's history |
| `util::{fill, draw_tiled_sprite, TilingDirection}` | D4 | `GuiUtils`'s home is `util` here (the crate every screen sits on); `mekanism-screens::utils` still has its own copy and should re-export these instead (`docs/gaps/port-w8.md`) |
| `gauge::ENERGY_ICON` | E11 | `MekanismRenderer.energyIcon` and the fluid/chemical sprite lookups (`MekanismRenderer.java:69-114`) |
| `gauge::colors`, `graph::colors` | E12 | `SpecialColors` and its colour atlas; these are the defaults |
| `bar::heat_color` | B | `common/lib/Color`'s `ColorFunction.HEAT` |
| both | E12 | the recipe-viewer ingredient hooks and `recipeViewerCategories` |

### What the tests pin

Unit tests only, with Mekanism's numbers, never the Rust's own answers:

- `gauge`: the five overlay sizes and their sprites, the six frame sprites and `GaugeInfo::get`'s
  side mapping, tank and energy fill heights (the tank rounding where the energy gauge truncates),
  the ghost's quarter/half/three-quarter fills, a dummy gauge, the stored/infinite/empty tooltip
  lines, and the warning stripe's 0.98 threshold.
- `gauge::tiling`: `getShift`'s `sprite - remainder` and which axes each direction shifts.
- `bar`: `calculateSize`, `ColorFunction.HEAT`'s three colours and two intermediate steps, every
  bar's frame size, both warning stripes, the handler and container levels, and the tank bar's
  `divideToLevel` (one for an empty capacity) and ghost lines.
- `progress`: the twelve sizes and flags, the sprite ids, `calculateProgressSize`, the fill
  geometry for a right arrow, a left arrow, the `BAR` gutter, a downward arrow and the reversed
  flame, `ARGB.srgbLerp`, the clamp at one, and the boolean handler.
- `graph`: eight samples in a ten-wide box with the oldest dropped, the growing and fixed scales,
  the long and double height expressions, the integral column's alpha (`0.2`, `0.6`, `1.0`), the
  hovered column, and the tick supplier.

### Gaps

`docs/gaps/port-d2.md`: block-atlas sprites (a fluid's still texture, a chemical's icon) cannot be
drawn on a GUI; no `GUI_DST_COLOR` blend mode; no per-vertex-tinted sprite blit; no sprite-size
query. Two non-API consequences are recorded there too: a draw pass carries no host (hence the
readout closures) and `Element::sync_from` cannot reach a concrete element.

---

# Package D3b — the rest of the element library

Upstream: `mekanism-src/src/main/java/mekanism/client/gui/element`
(`{scroll,custom,state}`, the root widget files, `window/filter`, `custom/module` and
`tab/window`), Mekanism 10.8.0, branch `26.3`. Package D3b of
[../mekanism-map.md](../mekanism-map.md) §4. Same MIT notice on every file.

This package runs beside D2 (gauges, bars, progress) and D3 (buttons, slots, text fields) in the
same crate. It therefore touches none of their files: where a control needs a D3 button, a text
field or a slot it takes a closure or leaves a `LATER(D3)`; where it needs a D2 bar or gauge it
exposes the layout the bar goes in.

## 10. Package D3: buttons, item slots and text fields

D3 adds `client/gui/element/{button,slot,text}` (2,147 Java lines) to the same crate, in three
modules declared in `lib.rs`: [`button`], [`slot`] and [`text_field`]. The text module is
`text_field`, because D1 already owns `text` (`IFancyFontRenderer` and the drawing it does).

`cargo check -p mekanism-gui && cargo test -p mekanism-gui && cargo clippy -p mekanism-gui
--all-targets -- -D warnings` is the gate; the new dependencies are `mekanism-inventory`
(`SlotOverlay`, `WarningType`), `mekanism-content` (`FilterKind`, `Filter`) and `mekanism-util`
(`DumpMode`, whose doc already says it stands in for `TileEntityChemicalTank.GasMode`).

### 10.1 Where each Java file went

| Mekanism | Lines | Decision & target |
|---|---:|---|
| `button/MekanismButton` | 85 | **Ported** → `button::MekanismButton`: label, left and right press, `setCheckActive`, Enter/Space activation, the default art and click sound |
| `button/MekanismImageButton` | 35 | **Ported** → `button::MekanismImageButton`: the same with a sprite read each frame |
| `button/TranslationButton` | 32 | **Ported** → `button::TranslationButton` (a `Text` label plus a colour supplier); **this replaces D1's `window::sub::TextButton`**, which is now a type alias for it |
| `button/DigitalButton` | 28 | **Ported** → `button::DigitalButton` |
| `button/ToggleButton` | 51 | **Ported** → `button::ToggleButton`, with `ToggleButton::pin` for `GuiPinButton` |
| `button/GuiPinButton` | 18 | **Ported** → `ToggleButton::pin` (D1's `window::WindowButton` keeps the window's own pin) |
| `button/GuiCloseButton` | 14 | **Ported by D1** → `window::WindowButton::close`, reused, not re-written |
| `button/RadioButton` | 53 | **Ported** → `button::RadioButton`, including the two beeps |
| `button/BasicColorButton` | 42 | **Ported** → `button::BasicColorButton` (`toggle` and `with_toggle_tooltip`) |
| `button/TooltipColorButton` | 32 | **Folded** into `BasicColorButton::toggle` + `with_toggle_tooltip` |
| `button/ColorButton` | 44 | **Ported** → `button::ColorButton` |
| `button/TooltipToggleButton` | 37 | **Folded** into `MekanismImageButton::with_toggle_tooltip` |
| `button/FilterSelectButton` | 72 | **Ported** → `button::FilterSelectButton`, triangle hit box included |
| `button/GuiDumpButton` | 16 | **Ported** → `button::dump_button` |
| `button/GuiGasMode` | 68 | **Ported** → `button::GuiGasMode` |
| `button/FilterButton` | 166 | **Ported frame** → `button::FilterButton`; the descriptor and the display's stacks are the screen's (`FilterRow`), because naming an item needs a host |
| `button/MovableFilterButton` | 92 | **Ported** → `button::MovableFilterButton`, with the tint and the two arrows |
| `button/SideDataButton` | 121 | **Ported frame** → `button::SideDataButton`; the facing block and the payload come from the screen (`FacingBlock`, and the `MekClickType` gap) |
| `slot/SlotType` | 40 | **Ported** → `slot::SlotType`, with `from_data_type` |
| `slot/GuiSlot` | 387 | **Ported** → `slot::GuiSlot`: art, overlay, warning, validity or stored stack, hover fill, ghost stack, press box |
| `slot/GuiVirtualSlot` | 92 | **Ported** → `slot::GuiVirtualSlot` (module `slot::window_slot`: `virtual` is a keyword) |
| `slot/GuiSequencedSlotDisplay` | 70 | **Ported** → `slot::GuiSequencedSlotDisplay` |
| `text/GuiTextField` | 452 | **Ported** → `text_field::GuiTextField` over `text_field::edit::EditModel` (the `EditBox` model: cursor, selection, scrolling, word moves, filters, maximum length) |
| `text/BackgroundType`, `ButtonType`, `IconType` | 86 | **Ported** → `text_field::{BackgroundType, ButtonType, IconType}` |

### 10.2 What is genuinely this package's, and what it takes from the screen

The elements here are all "one rectangle, one or two presses, some art and text", so they port
directly. Three need data the framework cannot reach at draw or input time, because
`DrawCtx`/`InputCtx` carry no `Host`:

- **`FilterButton`/`MovableFilterButton`**: the descriptor line, the second line and the stacks a
  filter matches come as a [`FilterRow`](../crates/mekanism-gui/src/button/filters.rs) the screen
  builds (naming an item, a tag or a mod needs `Host::hover_name`). The tint, the enabled radio,
  the geometry, the visibility rules and the scrolling lines are the element's.
- **`SideDataButton`**: the block that faces the side arrives as a `FacingBlock` (stack and name),
  because reading the world is the screen's, and its payload closure instead of a
  `MekClickType`-typed creator, because `MekClickType` is `pub(crate)` in `mekanism-network`
  (`docs/gaps/port-d3.md`).
- **`GuiTextField`**: the editing model measures characters with the advances the last frame
  recorded, so a key press that moves the cursor can scroll the display without a font; a
  character that has never been drawn is zero pixels wide until the next frame (an invisible
  difference for the character being typed).

### 10.3 Shape decisions

- **Buttons are one struct plus art**. Java's five-level button hierarchy becomes
  `MekanismButton` (state, label, actions, active check, tooltip source) and subclasses that hold
  one and forward the element trait to it. Rust's missing `super` is why every subtype forwards
  through named methods (`press`, `accept_click`, `activation_click`, `key_activation`,
  `refresh_active`) instead of `Element::on_click`, which would dispatch back into the subtype
  (D1's §5).
- **An element's own art is drawn in `render_foreground`** when it sits over the button art: the
  framework's pass draws a child's `render_widget` *before* its `draw_background`, which is the
  opposite of Java's `drawBackground` → `renderWidget` order, so an image button's sprite goes in
  the foreground (over the art) and a slot's art, which has no background, stays in
  `render_widget`.
- **Two decorative children are fields.** `FilterButton`'s slot and stack display are drawn and
  ticked by the row rather than adopted as children, because a `Box<dyn Element>` child cannot be
  method-called (there is no `as_any`) and they never take input; the enable radio *is* a child.
- **Ghost data takes resolved stacks.** `GuiSlot::set_ghost_data` takes the stacks and an index
  supplier (`GhostData`), where Java takes a `SlotDisplay` and resolves it with the recipe book's
  context (E12's).
- **Tooltips that follow state use a source.** `updateTooltip` in Java is a per-frame override; here
  it is `MekanismButton::set_tooltip_source` (`Option<Tooltip>`), which is what `ToggleButton`,
  `RadioButton` and the two tooltip variants need.

### 10.4 What D3b's windows now get

D3's widgets are wired into the two places D3b left as seams:

- **Filter windows** (`window::filter::children`): every editor's spec now carries the back button a
  new filter has instead of a close button, the cancel/delete and save buttons, the slot with its
  cycling stack display, and — for the eight text editors — the 112 by 12 field under the screen,
  at 0.8 scale, with the kind's own validator (`RESOURCE_LOCATION`/`RL_NAMESPACE` plus the
  wildcards) and the lower-casing transformer. A filter's data and its payloads are E21's and
  C5's, so they arrive as `FilterChildren`; the sorter's min/max fields, colour slot and
  colour/default/silk-touch toggles, the miner's replacement slot and exclamation and the QIO
  fuzzy toggles still need their filter's fields (`LATER(E21)`).
- **Module rows** (`custom::module::BooleanToggle`): the two-radio row of a module's boolean
  config, drawn with `button::RadioButton`'s four sprites over `scroll`'s row placement.

### 10.5 LATER notes

| Where | LATER | What is missing |
|---|---|---|
| `slot::GuiSlot` | D4, C4 | the screen side of `GuiSlot::side`: the tile's `ConfigInfo` lookup for the hovered slot, which the screen supplies as a `SideSource` |
| `slot::GuiSlot` | E12 | the ghost stack's own tooltip (`setComponentTooltipForNextFrame`) |
| `slot::GuiVirtualSlot` | D4 | the screen's `slotClicked` and the virtual menu slot's `updateRenderInfo`, which the screen drives through `VirtualSlotView` |
| `button::SideDataButton` | C5 | the packet creator, once `MekClickType` is public |
| `text_field::GuiTextField` | D4 | IME preedit, narration and the text-input area; the port draws the cursor and takes keys, and leaves those to the screen |
| `window::filter::children` | E21 | the family extras behind their widgets: the sorter's colour/default/silk-touch toggles and its min/max fields, the miner's replacement slot and exclamation, the QIO fuzzy toggle |
| `window::filter::children` | D1 | a spec cannot name the child to focus, so a filter's field starts unfocused instead of Java's `setFocused(text)`; a press focuses it |
| `custom::module::BooleanToggle` | D3b | the beep on a change: `ModuleRow::click` is not given a host |

## 1. Where each Java file went

### `element/scroll` → `scroll`

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `GuiScrollableElement` | 147 | **Ported** → `scroll::ScrollState` + `Scrollable` | The bar's geometry, `getScroll`, `getCurrentSelection`, `adjustScroll` (including Java's `(float)` cast), the press/drag/release model and `drawScrollBar`. |
| `GuiScrollBar` | 41 | **Ported** → `scroll::ScrollBar` | 14 wide, thumb 12x15 at (+1, +1), `height - 2` of travel, `scroll/bar` and `scroll/bar_inactive`. |
| `GuiScrollList` | 70 | **Ported** → `scroll::ScrollList` (trait) | Focused rows `(height - 2) / elementHeight`, row selection and clearing, the wheel. |
| `GuiTextScrollList` | 93 | **Ported** → `scroll::lists::TextScrollList` | Ten-pixel rows, the `scroll/list_selection` highlight, `setText`'s selection clamp. |
| `GuiSlotScroll` | 216 | **Ported** → `scroll::lists::SlotScroll` + `slot_index_at` | The 18-pixel grid, its 16-pixel inner slot, the hover fill, the count text (0 in yellow, `getDisplay` past 10,000) and the left/right/middle release handler. `updateTooltip` is LATER (gap: no stack tooltip). |
| `GuiInstallableScrollList` | 124 | **Ported** → `scroll::lists::InstallableScrollList<T>` | Twelve-pixel rows, the base/hovered/selected row and slot tints, the name/scaling and the tooltip geometry, with the values as closures. |
| `GuiModuleScrollList` (171), `GuiUpgradeScrollList` (106), `GuiRobitSkinSelectScroll` (188) | 465 | **Not ported** | They are `InstallableScrollList` with a module container (E19, `mekanism-gear`), a tile's upgrade component (C4, `mekanism-tile`) and the robit skin models (E19) as their data. Those callers are thin once their crates are wired to the GUI. |

### Root widgets → `widgets`

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `GuiTexturedElement` | 64 | **Ported** → `widgets::TexturedElement` | `textureOnly`, the up/down/right arrow constructors. |
| `GuiElementHolder` | 47 | **Ported** → `widgets::ElementHolder` | `element_holder`; the atlas-sampled background colour is E12's (the port keeps the 0xFF787878 default constant out; nothing here reads it). |
| `GuiInnerScreen` | 165 | **Ported** → `widgets::InnerScreen` + `VerticalPositioning` | The three vertical placements with Java's `floor`/`ceil` split, padding, spacing, scale, alignment and the tooltip cache. |
| `GuiDropdown` | 169 | **Ported** → `widgets::controls::Dropdown<T>` | `DropdownOption` is the port's `IDropdownEnum`; open height `12 + 10 * n + 1`, hover border, icons, `BEEP_ON` at volume 1, two draw passes while open. |
| `GuiBigLight`, `GuiSecurityLight`, `GuiArrowSelection` | 99 | **Ported** → `controls::{BigLight, SecurityLightElement, ArrowSelection}` | Their sprites, the 14/8/33 sizes and the arrow's text-only hit box. |
| `GuiDigitalSwitch`, `GuiDigitalIconToggle`, `GuiScreenSwitch` | 156 | **Ported** → `controls::{DigitalSwitch, DigitalIconToggle, ScreenSwitch}` | `SwitchType`'s two arrangements, the dynamic on/off click sound, `IconToggleOption` for the cycling icon, the switch-inset text width. |
| `GuiSlider` | 92 | **Ported** → `controls::Slider` | The `slider/smooth` thumb, drag, the arrow-key 0.01 step and `Mth.equal`'s 1e-5 guard on the callback. |
| `GuiColorPickerSlot` | 58 | **Ported** → `controls::ColorPickerSlot` | The 18-pixel swatch, its hex tooltip and opening D1's `ColorWindow`. `LATER(E12)`: the window's pickers report the colour back (`docs/gaps/port-d3b.md`). |
| `GuiInsetElement`, `GuiSideHolder` | 157 | D1's | `tab::InsetGeometry` and `tab::Tab` hold the border arithmetic and the holder strip. |

### `element/state` → `state`

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `ColoredBlitRenderState` | 52 | **Not a type here** → `state::colored_blit` | Vanilla 26.3 batches draws behind such states; `DrawContext` *is* the batch. The record's two-colour quad is `fill_gradient` (vertical) or `horizontal_gradient` (one-pixel columns, since `fill_gradient` runs top to bottom). Only D2's `GuiProgress` uses it. A gradient over a sprite is a gap. |

### `element/custom` → `custom`

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `GuiTeleporterStatus` | 59 | **Ported** → `custom::{TeleporterStatus, TeleporterStatusLight}` | The five states in Java's order, `getResource`'s fallback arm, the tooltip and the base-only button art. |
| `GuiQIOFrequencyDataScreen` | 66 | **Ported** → `custom::QioFrequencyDataScreen` | The name line and the two captions; `frequency_bar_rects` hands D2's `GuiDigitalBar`s their places. |
| `GuiEntityPreview` | 74 | **Ported** → `custom::EntityPreview` | Drag/scroll turning, `scale = min(w, h) / 2`, and the view through `DrawContext::entity`. |
| `GuiResizeControls` | 109 | **Ported** → `custom::ResizeControls` | The 26-wide holder strip at x -26, the plus/minus rectangles, the row-count limits and the compensation tooltip's five seconds. |
| `GuiFrequencySelector` (348), `GuiDictionaryTarget` (254), `GuiSupportedUpgrades` (171), `GuiCrystallizerScreen` (115) | 888 | **Not ported** | They are D5's screens' contents and need QIO frequencies (E16), the oredictionificator's targets (C2) and D5's tile data. |
| `custom/module`: `MiniElement`, `GuiModuleScreen` | 329 | **Ported** → `custom::module` (`ModuleRow`, `ModuleScreen`, `ModuleHeaders`) | The 108x134 frame, the scroll bar, the exclusive/installed headers, four-pixel row spacing, ten pixels a notch, the scroll-shifted click and the clipped drawing. |
| `custom/module`: `BooleanToggle` (73), `EnumToggle` (128), `ColorSelection` (117) | 318 | **Not ported** | They draw D3's radio buttons, D2's slider and E12's colour picker and read `mekanism_api::gear::config` values; they are the caller's `ModuleRow`s once those land. |

### `window/filter` → `window::filter`

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `GuiFilterHelper` | 24 | **Ported** → the layout accessors on `FilterKind` | Java's interface returns the filter window's relative position and size; here they are `FilterKind::geometry(image_width)`. |
| `GuiFilter` | 252 | **Ported frame** → `FilterWindow` | The status line and its `5 * 20` tick reset, `STATUS`/`STATUS_OK`, the title, the inner screen at (+29, +18), the slot at (+7, +18) and the two 60x20 buttons under it. `LATER(D3)`: the buttons, slot and text field; `LATER(E21, C5)`: the filter data and its save packets. |
| `GuiFilterSelect` | 71 | **Ported frame** → `filter_select_spec` + the entry tables | 152 wide, `30 + 20 * n` high, the holder and each 128x20 entry's rectangle, and the three choosers' kinds. `LATER(D3)`: the entry buttons. |
| `GuiTextFilter` | 60 | **Ported logic** → `FilterSaveError`, `valid_mod_id` | The text field is D3's; the validation and its messages are here. |
| `GuiTagFilter`, `GuiItemStackFilter`, `GuiModIDFilter` | 241 | **Ported logic** → `FilterSaveError`, `valid_mod_id` | Tag/item/mod-id messages and the namespace character set. The boolean "does anything match" lookups are the world's (`TagCache`, E21). |
| `GuiOredictionificatorFilter` | 137 | **Ported logic** → `parse_oredictionificator_target` | Java's lowercasing, the `c` default namespace, the `/` and second-`:` checks (and its `split` keeping only the first two parts). |
| `miner/*` (203), `qio/*` (116), `transporter/*` (326) | 645 | **Ported frames** → `FilterKind`'s ten entries | Each window's size, origin, screen height, button inset (sorter 24, QIO item 29, centred otherwise), the sorter's min/max rule and the three choosers' entries. `LATER(D3)`: the miner's replacement slot and exclamation toggle, the QIO fuzzy toggle, the sorter's colour button, fields, silk-touch toggle and size mode. |

### `element/tab/window` → `tab::window`

| Mekanism | Lines | Decision & target | Note |
|---|---:|---|---|
| `GuiWindowCreatorTab` | 79 | **Ported** → `WindowTabKind` + `Tab` | A window-creator tab is D1's `Tab` with the window's icon as its overlay and the caller's press; each tab's white stripe is `SpecialColors`' default (none of the five registers a colour). |
| `GuiCraftingWindowTab` (110), `GuiSideConfigurationTab` (37), `GuiTransporterConfigTab` (37), `GuiUpgradeWindowTab` (36), `GuiRecipeBookWindowTab` (51) | 271 | **Ported frames** → `WindowTabKind` and the `*_spec` functions | Each tab's icon, place and tooltip, and the window it opens through D1's specs. `LATER(E16)`: the crafting tab's three-window bookkeeping; `LATER(E12)`: the recipe book's pinned state. |

## 2. Shape decisions, and why

- **A scroll position is a shared handle, not a cast.** Java copies `scroll` and a list's selection
  in `syncFrom` with `(GuiScrollableElement) element`. `&dyn Element` cannot downcast (gap), so a
  scroll element writes its position into a `scroll::ScrollPersistence` (an
  `Arc<Mutex<{scroll, selected}>>`) that the screen hands to the rebuilt element. It is the same
  substitution D1 made for object identity: the handle is the persistent value.
- **The bar's coordinates are derived from the element's rectangle.** Java stores `barX`/`barY`
  and overrides `move` to shift them, because `move` changes the relative position. Here
  `ScrollState::bar_x(element)`/`bar_y(element)` add the shifts to the element's rect, so D1's
  default `move_by` (which also moves position-only children, a field only D1 can reach) is
  correct without an override.
- **Java's arithmetic, including its lossy steps.** The thumb offset truncates like
  `(int) (scroll * max)`, and `adjustScroll` keeps the `(float)` clamp before widening to double,
  so the stored position is the single-precision value.
- **Clipping is drawing-only.** A pane draws through `DrawContext::with_scissor` (falling back to
  unclipped drawing when the context refuses) and hit-tests its own rectangle in
  `hit_test_panel`, because there is no scissor-aware `contains_point` yet.
- **A pane's own bar is a field, not a child.** A `Box<dyn Element>` child cannot be reached again
  after `adopt_child`, so `ScrollBar` /`SlotScroll`/`ModuleScreen` keep the bar's state in a field
  and share the bar art through `scroll::{draw_bar, draw_list_bar}`. Java adds the bar as a child.
- **Enums with behaviour become traits plus a value list.** `IDropdownEnum` is `DropdownOption`
  (short name, tooltip, icon), `IToggleEnum` is `IconToggleOption` (icon, tooltip) with the options
  as a `Vec<T>` and the next option found by equality; `SwitchType` and `SecurityLight` stay enums
  because their data is constant.
- **Filter windows are a layout table plus validation functions.** `FilterKind` owns each editor's
  size, origin, screen height, button inset and title key; `FilterWindow` owns the status line and
  its five-second reset; the text rules (`validate_sorter_range`,
  `parse_oredictionificator_target`, `valid_mod_id`) are free functions with Mekanism's messages.
  The window is a `WindowSpec` whose body draws the title and whose child is the inner screen.
- **A module screen has rows, not config types.** `ModuleScreen` owns the frame, the scroll bar,
  the headers and the row placement; a config option is a `ModuleRow` (height, two passes, click,
  release, drag) supplied by the caller, because the three row kinds draw D2's slider, D3's radio
  buttons and E12's colour picker and read `ModuleConfig` values.
- **A window-creator tab is D1's `Tab`.** Its window icon is the tab's overlay sprite; its press is
  the caller's closure (opening a window is the screen's action). None of the five tabs'
  `SpecialColors` entries registers a colour, so they keep the default white stripe.

## 3. What the tests pin

Unit tests only, with Mekanism's numbers:

- `scroll::tests`: a bar's travel `height - 15` and its 27-pixel span at height 44; the truncated
  thumb (`0.5 * 27` is 13); one notch of 17 scrollable rows moving 1/17 and a positive notch
  stopping at the top; a list's `(height - 2) / 10` rows and its `width - 6, 2, 4, 4, height - 4`
  bar; a click selecting the row it lands in and clearing past the last row; the wheel moving only
  over the list; a rebuilt list starting where the old one was; the slot grid's 18-pixel cells with
  a one-pixel border, its rows `ceil(slots / xSlots)`, and the bar following `move_by`.
- `widgets::tests`: `InnerScreen`'s centred, top and bottom line boxes for three lines in 42
  pixels; the switch inset; a closed drop-down having no hovered row and an open one growing by
  `10n + 1` with rows from y+11; the two `SwitchType` sizes and icon points; the slider's
  `(x - 2) / (width - 6)` value, its silence on a repeat and its 0.01 arrow steps.
- `window::filter::tests`: the miner's 173 by 90 window with its 116 by 42 screen at (+29, +18),
  the slot at (+7, +18) and the buttons two below the screen; the QIO item filter's 29-inset
  buttons; the sorter's 200-pixel width and 24-inset buttons; the oredictionificator's 52-pixel
  screen; the chooser's `30 + 20n` height and entry rectangles; the five-second status reset; the
  sorter's 1..=64 range and its three errors; the oredictionificator's `c` default and its
  namespace/path checks; the mod-id character set including `*`, `#` and `?`.
- `custom::tests`: the teleporter light's five icons and the no-frequency override; the QIO
  screen's bars at +11 and +83; `wrap_degrees`; the portrait's tenth-of-the-pointer turn; the
  resize controls' rectangles and row-count limits.
- `custom::module::tests`: the headers' 5/18/31 start, four-pixel row spacing and content height,
  and the ten-pixel scroll notch.
- `state::tests`: the two-colour order for a vertical and a horizontal blit and the per-channel
  interpolation.
- `tab::window::tests`: each tab's place, the 26 by 18 tab with an 18-pixel icon, and each window's
  position and size from `createWindow`.

## 4. LATER notes

| Where | LATER | What is missing |
|---|---|---|
| `scroll::lists::SlotScroll` | E12 | the stack's own tooltip (gap: no stack tooltip draw) |
| `scroll::lists::InstallableScrollList` | E19, C4 | its three subclasses: module, upgrade and robit-skin lists |
| `widgets::ColorPickerSlot` | E12 | the colour window's pickers reporting the edited colour |
| every filter window | D3 | text field, slot, save/delete/cancel buttons, the miner's replacement slot and exclamation, the QIO fuzzy toggle, the sorter's colour, min/max fields and silk-touch toggle |
| every filter window | E21, C5 | the filter data and `PacketNewFilter`/`PacketEditFilter` |
| `custom::QioFrequencyDataScreen` | D2, E16 | the two `GuiDigitalBar`s and the QIO frequency |
| `custom::module` rows | D2, D3, E12, E19 | the radio buttons, slider, colour picker and `ModuleConfig` values |
| `tab::window` | E16, E12 | the crafting tab's three-window bookkeeping and the recipe book's pinned state |
| not ported at all | E16, C2, D5 | `GuiFrequencySelector`, `GuiDictionaryTarget`, `GuiSupportedUpgrades`, `GuiCrystallizerScreen` |

## 5. What D4, D5 and the other packages get

- **Scroll panes**: `scroll::{ScrollState, Scrollable, ScrollBar, ScrollList}` plus
  `lists::{TextScrollList, SlotScroll, InstallableScrollList}`; pass a `ScrollPersistence` from the
  screen so a rebuild keeps the position.
- **Root widgets**: `widgets::{TexturedElement, ElementHolder, InnerScreen, VerticalPositioning}`
  and `controls::{Dropdown, DigitalSwitch, DigitalIconToggle, ScreenSwitch, Slider, BigLight,
  SecurityLightElement, ArrowSelection, ColorPickerSlot}` with `DropdownOption`/`IconToggleOption`.
- **Filter windows**: `window::filter::{FilterKind, FilterWindow, FilterGeometry,
  filter_select_spec, FilterSaveError, validate_sorter_range,
  parse_oredictionificator_target, valid_mod_id}`; D4/D5 add the D3 children to the spec.
- **Module screens**: `custom::module::{ModuleScreen, ModuleHeaders, ModuleRow}`.
- **Window tabs**: `tab::window::{WindowTabKind, crafting_spec, recipe_book_spec,
  side_configuration_spec, transporter_configuration_spec, upgrade_spec}`.
- **Colour gradients**: `state::colored_blit` (D2's progress bar).
