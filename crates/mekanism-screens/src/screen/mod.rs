// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! `GuiMekanism` (883 lines) and `IGuiWrapper` (105): the container screen Mekanism draws its
//! element tree, popup windows and slots in.
//!
//! Java's screen is an `AbstractContainerScreen` subclass; Sunrise has no screen class to
//! override. What the screen does there is split in three here:
//!
//! - the panel frame, the element tree, the popup windows and the event order are package D1's
//!   [`ElementScreen`](mekanism_gui::screen::ElementScreen), which [`MekanismScreen`] holds;
//! - what makes a Mekanism screen a Mekanism screen — the background slice, the title and
//!   inventory lines, the slot art each menu slot gets, the hovered-slot rules, the warning
//!   tracker, the screen tick — is [`MekanismScreen`];
//! - the mounted widget the game drives, and the `MenuScreen` whose layout and background it
//!   draws, are [`widget`] and [`layout`].
//!
//! `IGuiWrapper` has no port of its own: Java's elements reach through it to the screen they live
//! in, and here an element is handed what it needs (an [`InputCtx`](mekanism_gui::element::InputCtx)
//! carries the host and the screen) or closes over it, so the wrapper's six defaults are
//! [`MekanismScreen`] methods: [`MekanismScreen::carried_stack`],
//! [`MekanismScreen::energy_display`], [`MekanismScreen::track_warning`],
//! [`MekanismScreen::currently_quick_crafting`], [`MekanismScreen::window_hovering`] and
//! [`MekanismScreen::render_item`].

pub mod layout;
pub mod registry;
pub mod slot;
pub mod text;
pub mod widget;

use std::sync::Arc;

use mekanism_gui::element::{Element, ElementState};
use mekanism_gui::geometry::Rect;
use mekanism_gui::screen::{ElementScreen, ScreenFrame};
use mekanism_inventory::warning::{
    WarningSupplier, WarningTracker, WarningTrackerApi, WarningType,
};
use mekanism_menus::selected_window::SelectedWindowData;
use mekanism_util::text::energy_display::EnergyDisplay;
use mod_api::{ClientHost, DrawContext, MenuRef, Text};

pub use slot::{SLOT_SIZE, SlotArt, SlotSpec, slot_art};

/// The GUI sprite every Mekanism screen's panel is drawn with (`GuiMekanism.BASE_BACKGROUND_SLICE`).
pub const BASE_BACKGROUND: &str = "mekanism:base";
/// The sprite drawn over a window that is not the top one (`GuiMekanism.BLUR`).
pub const BLUR: &str = "mekanism:blur";
/// The sprite a window's shadow is drawn with (`GuiMekanism.SHADOW`).
pub const SHADOW: &str = "mekanism:shadow";
/// The smallest panel a background is drawn for (`GuiMekanism.java:798`).
pub const MINIMUM_PANEL: i32 = 8;
/// What one menu type's screen looks like: its size, its own slots and the labels it draws
/// (`GuiMekanism`'s constructor arguments, `addSlots` and its label positions).
///
/// This is the client-side half of a menu type's declaration: the server declares the backing
/// slots and the rules, the screen declares where they go. Both are the same file's constants in
/// Mekanism, because its menu type constructs the same slots on both sides.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Blueprint {
    /// The panel's width (`imageWidth`).
    pub width: i32,
    /// The panel's height (`imageHeight`).
    pub height: i32,
    /// The menu's own slots in menu order, before the player inventory
    /// (`GuiMekanism.addSlots`).
    pub slots: Vec<SlotSpec>,
    /// Whether the screen draws a slot element per menu slot (`dynamicSlots`); a screen that
    /// lays its slots out itself leaves this off.
    pub dynamic_slots: bool,
    /// Whether output slots are left to the screen (`skipOutputSlotRender`).
    pub skip_output_slots: bool,
    /// The player inventory's first row, `[x, y]`; `None` for a menu with no player inventory
    /// (`IEmptyContainer`).
    pub inventory: Option<[i32; 2]>,
    /// The armour column's top left, when the menu type declares `player_equipment`.
    pub armor: Option<[i32; 2]>,
    /// The off-hand slot's top left, with `armor`.
    pub offhand: Option<[i32; 2]>,
    /// Where the title starts (`titleLabelX`/`titleLabelY`).
    pub title_label: [i32; 2],
    /// Where the inventory label starts (`inventoryLabelX`/`inventoryLabelY`).
    pub inventory_label: [i32; 2],
    /// Whether the title is drawn at all (`drawForegroundText`'s `renderTitleText`).
    pub draw_title: bool,
    /// Whether the inventory label is drawn (`renderInventoryText`).
    pub draw_inventory: bool,
}

impl Blueprint {
    /// A 176 by 166 screen with no slots of its own and no labels drawn yet.
    pub fn new(width: i32, height: i32) -> Self {
        Self {
            width,
            height,
            slots: Vec::new(),
            dynamic_slots: false,
            skip_output_slots: false,
            inventory: None,
            armor: None,
            offhand: None,
            title_label: [text::TITLE_LABEL_X, text::TITLE_LABEL_Y],
            inventory_label: [
                text::INVENTORY_LABEL_X,
                height - text::INVENTORY_LABEL_FROM_BOTTOM,
            ],
            draw_title: true,
            draw_inventory: true,
        }
    }

    /// Vanilla's 176 by 166 container panel, with the player inventory at `[8, 84]`
    /// (`AbstractContainerScreen.DEFAULT_IMAGE_WIDTH`/`HEIGHT`, `MekanismContainer.BASE_Y_OFFSET`).
    pub fn standard() -> Self {
        let mut blueprint = Self::new(176, 166);
        blueprint.inventory = Some([8, 84]);
        blueprint
    }

    /// With the menu's own slots, in menu order.
    pub fn with_slots(mut self, slots: Vec<SlotSpec>) -> Self {
        self.slots = slots;
        self
    }

    /// With the player inventory's first row at `[x, y]` (`MekanismContainer.BASE_Y_OFFSET`'s
    /// answer for every machine menu).
    pub fn with_inventory(mut self, inventory: [i32; 2]) -> Self {
        self.inventory = Some(inventory);
        self
    }

    /// The slot at `index`, if the screen declares one.
    pub fn slot(&self, index: usize) -> Option<&SlotSpec> {
        self.slots.get(index)
    }
}

/// The root of a screen's element tree: one element the screen's own children hang from, drawing
/// the title and inventory lines between the children's backgrounds and their foregrounds.
pub struct RootElement {
    state: ElementState,
    text: text::ScreenText,
    image_width: i32,
}

impl RootElement {
    /// A root element covering the panel, drawing `text`.
    pub fn new(blueprint: &Blueprint, text: text::ScreenText) -> Self {
        Self {
            state: ElementState::new(Rect::new(0, 0, blueprint.width, blueprint.height)),
            text,
            image_width: blueprint.width,
        }
    }

    /// The lines this root draws.
    pub fn text(&self) -> &text::ScreenText {
        &self.text
    }

    /// The lines this root draws, for a screen that adjusts them (its label positions move when
    /// the panel is resized).
    pub fn text_mut(&mut self) -> &mut text::ScreenText {
        &mut self.text
    }

    /// The panel width the labels are measured against.
    pub fn set_image_width(&mut self, width: i32) {
        self.image_width = width;
    }
}

impl Element for RootElement {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "mekanism_screen"
    }

    /// `drawForegroundText`, in the walker's seam: after every child's background, before any
    /// child's foreground (`GuiMekanism.extractLabels`, `GuiMekanism.java:461-475`).
    fn render_foreground(&mut self, ctx: &mut mekanism_gui::element::DrawCtx<'_>) {
        let time = ctx.frame.time_opened_ms;
        self.text.render(ctx.draw, self.image_width, time);
    }
}

type MenuFrameHandler = Box<dyn FnMut(&mut MekanismScreen, &[i32]) + Send>;

/// A Mekanism screen: the panel frame, the element tree, the popup windows, the slot list and the
/// screen tick.
pub struct MekanismScreen {
    /// D1's element screen: the frame, the window stack and the event order.
    elements: ElementScreen,
    /// The tree root the screen's own elements hang from.
    root: RootElement,
    /// What the screen looks like.
    blueprint: Blueprint,
    /// The menu this screen shows, when the client knows it.
    menu: Option<MenuRef>,
    /// The menu type's id, which moving or hiding a slot is keyed by (`set_screen_slot`).
    menu_id: Option<String>,
    /// How many element ticks have run (`containerTick`'s count).
    ticks: u64,
    /// The slot the last draw highlighted (`hoveredSlot`).
    hovered_slot: Option<usize>,
    /// The warning conditions the screen's elements registered (`warningTracker`), shared because
    /// the warning tab reads the same tracker its elements register with (`Tab::warnings`).
    warnings: Arc<WarningTracker>,
    /// Whether the open menu has slots at all (`IEmptyContainer` is not it).
    container_has_slots: bool,
    /// The window openings a press asked for, performed once the event's dispatch is over.
    window_queue: WindowQueue,
    menu_frame: Option<MenuFrameHandler>,
}

impl MekanismScreen {
    /// A screen over `frame` showing `blueprint`'s layout, with the two labels.
    pub fn new(frame: ScreenFrame, blueprint: Blueprint, title: Text, inventory: Text) -> Self {
        let mut text = text::ScreenText::titled(title, inventory, blueprint.height);
        text.title_label = blueprint.title_label;
        text.inventory_label = blueprint.inventory_label;
        text.draw_title = blueprint.draw_title;
        text.draw_inventory = blueprint.draw_inventory;
        let has_slots = blueprint.inventory.is_some();
        let mut elements = ElementScreen::new(frame);
        elements.set_container_has_slots(has_slots);
        Self {
            elements,
            root: RootElement::new(&blueprint, text),
            blueprint,
            menu: None,
            menu_id: None,
            ticks: 0,
            hovered_slot: None,
            warnings: Arc::new(WarningTracker::new()),
            container_has_slots: has_slots,
            window_queue: WindowQueue::default(),
            menu_frame: None,
        }
    }

    /// The panel frame.
    pub fn frame(&self) -> ScreenFrame {
        self.elements.frame()
    }

    /// Tells the screen where the game placed its panel and how big the GUI is
    /// (`MenuScreenFrame.origin` and the draw context's size, or `ScreenView.rect`).
    ///
    /// The panel's own size is the blueprint's and does not change; only where it sits, and how
    /// far a window may be dragged, depend on the window.
    pub fn fit(&mut self, origin: [f32; 2], gui: [f32; 2]) {
        let frame = self.frame();
        let fitted = ScreenFrame::new(
            origin[0].floor() as i32,
            origin[1].floor() as i32,
            frame.image_width,
            frame.image_height,
            gui[0].floor() as i32,
            gui[1].floor() as i32,
            frame.time_opened_ms,
        );
        if fitted != frame {
            self.set_frame(fitted);
        }
    }

    /// Moves the panel (`resize`): the windows follow and the elements are told
    /// (`repositionElements`).
    pub fn set_frame(&mut self, frame: ScreenFrame) {
        let previous = self.frame();
        self.elements.set_frame(frame);
        self.root
            .resize(previous.left, previous.top, frame.left, frame.top);
    }

    /// What the screen looks like.
    pub fn blueprint(&self) -> &Blueprint {
        &self.blueprint
    }

    /// D1's element screen, for its window stack.
    pub fn elements(&self) -> &ElementScreen {
        &self.elements
    }

    /// D1's element screen, mutably.
    pub fn elements_mut(&mut self) -> &mut ElementScreen {
        &mut self.elements
    }

    /// The tree root.
    pub fn root(&self) -> &RootElement {
        &self.root
    }

    /// The tree root, mutably.
    pub fn root_mut(&mut self) -> &mut RootElement {
        &mut self.root
    }

    /// Adds an element to the screen's tree, above the ones already there (`addElement`).
    pub fn add_element(&mut self, element: Box<dyn Element>) -> usize {
        self.root.adopt_child(element);
        self.root.state().children().len() - 1
    }

    /// Observes this opening's frame before drawing its elements. A builder can wait for the
    /// first complete snapshot before installing widgets that require concrete values.
    pub fn on_menu_frame(&mut self, handler: impl FnMut(&mut Self, &[i32]) + Send + 'static) {
        self.menu_frame = Some(Box::new(handler));
    }

    /// Supplies the data for this frame to the opening's registered handler.
    pub fn update_menu_frame(&mut self, slots: &[i32]) {
        if let Some(mut handler) = self.menu_frame.take() {
            handler(self, slots);
            self.menu_frame = Some(handler);
        }
    }

    /// The menu whose screen this is.
    pub fn menu(&self) -> Option<MenuRef> {
        self.menu
    }

    /// Points the screen at the menu it shows.
    pub fn set_menu(&mut self, menu: Option<MenuRef>) {
        self.menu = menu;
    }

    /// Sets the menu type's id, which the slots that belong to a window are shown and hidden by.
    pub fn set_menu_id(&mut self, menu_id: impl Into<String>) {
        self.menu_id = Some(menu_id.into());
    }

    /// Shows the slots of the window that is now open and hides the rest
    /// (`IVirtualSlot`'s linked window, `GuiMekanism.java:696-699`).
    ///
    /// The game's own slot list is fixed at the opening, so a window's slots are moved into place
    /// when its window opens and hidden again when it closes. Cheap enough to call after every
    /// event that can change the selected window.
    pub fn sync_slot_visibility(&self, host: &dyn ClientHost) {
        let (Some(menu_id), Some(_)) = (self.menu_id.as_deref(), self.menu) else {
            return;
        };
        let selected = self.selected_window();
        for (index, exists) in layout::slot_visibility(&self.blueprint, selected.as_ref()) {
            let position = self
                .blueprint
                .slots
                .get(index)
                .map(|slot| [slot.position[0] as f32, slot.position[1] as f32]);
            if let Err(error) =
                host.set_screen_slot(menu_id, index, exists.then_some(()).and(position))
            {
                log::error!("mekanism: could not position {menu_id} slot {index}: {error:?}");
            }
        }
    }

    /// Whether the open menu has slots.
    pub fn container_has_slots(&self) -> bool {
        self.container_has_slots
    }

    /// Sets whether the open menu has slots.
    pub fn set_container_has_slots(&mut self, has_slots: bool) {
        self.container_has_slots = has_slots;
        self.elements.set_container_has_slots(has_slots);
    }

    /// How many element ticks have run.
    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    // ---- drawing ---------------------------------------------------------------------------

    /// Draws the panel's background slice (`extractBackground`, `GuiMekanism.java:795-803`).
    ///
    /// It is drawn before the game draws the menu's items, which is why it is not part of
    /// [`MekanismScreen::render`]: a panel painted over the items would hide them.
    pub fn render_background(&self, draw: &mut dyn DrawContext) {
        let frame = self.frame();
        if frame.image_width < MINIMUM_PANEL || frame.image_height < MINIMUM_PANEL {
            log::warn!(
                "Gui: a {} by {} screen is too small to draw a background for; the panel needs 8 by 8",
                frame.image_width,
                frame.image_height
            );
            return;
        }
        let rect = frame.rect();
        draw.sprite_whole(BASE_BACKGROUND, rect, None);
    }

    /// Draws the element tree and the popup windows (`extractContents`).
    pub fn render(&mut self, draw: &mut dyn DrawContext, mouse: [i32; 2], partial: f32) {
        self.render_with_host(None, draw, mouse, partial);
    }

    fn render_with_host(
        &mut self,
        host: Option<&dyn ClientHost>,
        draw: &mut dyn DrawContext,
        mouse: [i32; 2],
        partial: f32,
    ) {
        let frame = self.frame();
        draw.translated([frame.left as f32, frame.top as f32], &mut |panel| {
            self.elements
                .render_with_host(host, &mut self.root, panel, mouse, partial);
        });
    }

    /// Draws the hovered elements' and windows' tooltips (`extractTooltip`).
    pub fn render_tooltips(&mut self, draw: &mut dyn DrawContext, mouse: [i32; 2]) {
        let frame = self.frame();
        draw.translated([frame.left as f32, frame.top as f32], &mut |panel| {
            self.elements.render_tooltips(&mut self.root, panel, mouse);
        });
    }

    // ---- tick ------------------------------------------------------------------------------

    /// Ticks the elements and then the windows (`containerTick`, `GuiMekanism.java:255-264`).
    pub fn tick(&mut self) {
        self.elements.tick(&mut self.root);
        self.ticks += 1;
    }

    // ---- windows ---------------------------------------------------------------------------

    /// The window the server knows is open.
    pub fn selected_window(&self) -> Option<SelectedWindowData> {
        self.elements.selected_window()
    }

    /// Tells the server the open window changed (`setSelectedWindow`).
    pub fn set_selected_window(
        &mut self,
        host: &mut dyn ClientHost,
        window: Option<SelectedWindowData>,
    ) {
        self.elements.set_selected_window(host, window);
    }

    /// Whether the last window closed since the caller last asked (`lastWindowRemoved`), which a
    /// screen uses to stop tracking the closed window's values.
    pub fn take_last_window_removed(&mut self) -> bool {
        self.elements.take_last_window_removed()
    }

    /// The topmost window whose rectangle holds `mouse` (`getWindowHovering`), in window pixels.
    pub fn window_hovering(&self, mouse: [i32; 2]) -> Option<mekanism_gui::element::ElementId> {
        self.elements.window_hovering(mouse)
    }

    /// Closes every window, which a closing screen does (`removed`, `GuiMekanism.java:92-103`).
    pub fn close_all(&mut self, host: &mut dyn ClientHost) {
        self.elements.close_all(host);
    }

    /// The queue a press pushes a window opening onto.
    ///
    /// An element's press is handed the client and the event, not the screen (`Tab::on_click`),
    /// so a tab that opens a window asks for one here and the screen opens it at the end of the
    /// event, in the order the presses came (`addWindow`'s effect, applied after the dispatch as
    /// D1 applies its own window requests).
    pub fn window_queue(&self) -> WindowQueue {
        Arc::clone(&self.window_queue)
    }

    /// Whether a window of `data`'s type is open (`windows` contains its `SelectedWindowData`).
    pub fn is_window_open(&self, data: SelectedWindowData) -> bool {
        self.elements
            .windows()
            .iter()
            .any(|window| window.window_data() == data)
    }

    /// Opens the windows a press asked for, skipping one whose window is already open, which is
    /// what a tab's own disabling did in Java (`GuiWindowCreatorTab.disableTab`).
    pub fn open_queued_windows(&mut self, host: &mut dyn ClientHost) {
        let queued = {
            let mut queue = self.window_queue.lock().expect("window queue poisoned");
            std::mem::take(&mut *queue)
        };
        for spec in queued {
            if self.is_window_open(spec.data) {
                continue;
            }
            self.elements.open_window(spec, host);
        }
    }

    // ---- input -----------------------------------------------------------------------------

    /// A pointer press (`GuiMekanism.mouseClicked`).
    pub fn mouse_clicked(
        &mut self,
        host: &mut dyn ClientHost,
        absolute: [i32; 2],
        button: i32,
        modifiers: u32,
        double_click: bool,
    ) -> bool {
        self.elements.mouse_clicked(
            &mut self.root,
            host,
            absolute,
            button,
            modifiers,
            double_click,
        )
    }

    /// A pointer release (`GuiMekanism.mouseReleased`).
    pub fn mouse_released(
        &mut self,
        host: &mut dyn ClientHost,
        absolute: [i32; 2],
        button: i32,
        modifiers: u32,
    ) -> bool {
        self.elements
            .mouse_released(&mut self.root, host, absolute, button, modifiers)
    }

    /// Pointer motion with a button held (`GuiMekanism.mouseDragged`).
    pub fn mouse_dragged(
        &mut self,
        host: &mut dyn ClientHost,
        absolute: [i32; 2],
        button: i32,
        delta: [f64; 2],
        modifiers: u32,
    ) -> bool {
        self.elements
            .mouse_dragged(&mut self.root, host, absolute, button, delta, modifiers)
    }

    /// A wheel scroll: the top window, then the elements (`GuiMekanism.mouseScrolled`).
    pub fn mouse_scrolled(
        &mut self,
        host: &mut dyn ClientHost,
        absolute: [i32; 2],
        scroll: [f64; 2],
        modifiers: u32,
    ) -> bool {
        self.elements
            .mouse_scrolled(&mut self.root, host, absolute, scroll, modifiers)
    }

    /// A key press: every window from the top down, then the elements
    /// (`GuiMekanism.keyPressed`).
    pub fn key_pressed(
        &mut self,
        host: &mut dyn ClientHost,
        key: &str,
        repeat: bool,
        modifiers: u32,
    ) -> bool {
        self.elements
            .key_pressed(&mut self.root, host, key, repeat, modifiers)
    }

    /// A typed character (`GuiMekanism.charTyped`).
    pub fn char_typed(&mut self, host: &mut dyn ClientHost, c: char, modifiers: u32) -> bool {
        self.elements.char_typed(&mut self.root, host, c, modifiers)
    }

    // ---- IGuiWrapper's answers -------------------------------------------------------------

    /// The stack the player is carrying (`getCarriedItem`).
    pub fn carried_stack(&self, host: &dyn ClientHost) -> Option<mod_api::ItemStack> {
        let menu = self.menu?;
        menu.carried(host).flatten()
    }

    /// Whether a quick-craft drag has slots in it (`currentlyQuickCrafting`).
    pub fn currently_quick_crafting(&self, host: &dyn ClientHost) -> bool {
        self.menu
            .and_then(|menu| menu.quick_craft_slot_count(host))
            .is_some_and(|count| count > 0)
    }

    /// `energyDisplayOf(energy, max)`: the machine's energy, or its rate, formatted for the
    /// player, in full when they hold Shift (`IGuiWrapper.java:73-79`).
    ///
    /// The shift answer is the caller's (`host.modifiers().shift()`): reading the keyboard is the
    /// host's job, and a screen's own tests need no keyboard.
    pub fn energy_display(&self, energy: i64, max: i64, shift: bool) -> EnergyDisplay {
        energy_display(energy, max, shift)
    }

    /// `energyDisplayOf(energy)`: an amount with no capacity.
    pub fn energy_amount(&self, energy: i64, shift: bool) -> EnergyDisplay {
        energy_display(energy, 0, shift)
    }

    /// Registers a warning condition with the screen's tracker (`trackWarning`), which the
    /// warning tab lists.
    pub fn track_warning(
        &self,
        warning_type: WarningType,
        supplier: WarningSupplier,
    ) -> WarningSupplier {
        self.warnings.track_warning(warning_type, supplier)
    }

    /// The screen's warning tracker (`warningTracker`), created on the first condition.
    pub fn warnings(&self) -> &WarningTracker {
        &self.warnings
    }

    /// The screen's warning tracker as the handle a warning tab reads
    /// (`addWarningTab(warningTracker)`, which Java hands the `IWarningTracker` itself).
    pub fn warnings_shared(&self) -> Arc<dyn WarningTrackerApi + Send + Sync> {
        Arc::clone(&self.warnings) as Arc<dyn WarningTrackerApi + Send + Sync>
    }

    /// `renderItem`: `stack` drawn at `(x, y)` scaled by `scale`.
    pub fn render_item(
        &self,
        draw: &mut dyn DrawContext,
        stack: &mod_api::ItemStack,
        x: f32,
        y: f32,
        scale: f32,
    ) {
        let frame = self.frame();
        let at = [frame.left as f32 + x, frame.top as f32 + y];
        draw.item_stack(stack, at, 16.0 * scale);
    }

    // ---- slots -----------------------------------------------------------------------------

    /// The slot the last draw highlighted (`hoveredSlot`).
    pub fn hovered_slot(&self) -> Option<usize> {
        self.hovered_slot
    }

    /// Records the slot under the pointer, which the game's own slot highlight then skips
    /// (`VirtualSlotContainerScreen.isHovering`, `VirtualSlotContainerScreen.java:44-58`).
    pub fn set_hovered_slot(&mut self, slot: Option<usize>) {
        self.hovered_slot = slot;
    }

    /// The slot at `mouse` that the screen would click, in menu order (`getHoveredSlot`,
    /// `GuiMekanism.java:604-651`).
    ///
    /// A slot is only hovered while no window covers the pointer and no element is under it, so
    /// an element drawn over a slot takes the click. A virtual slot is hovered only while the
    /// window it belongs to is the open one.
    pub fn slot_at(&self, selected: Option<&SelectedWindowData>, mouse: [i32; 2]) -> Option<usize> {
        let window = self.window_hovering(mouse);
        let over_no_buttons = self.over_no_buttons(window, mouse);
        if !over_no_buttons {
            return None;
        }
        // `AbstractContainerScreen.isHovering(x, y, 16, 16, mouseX, mouseY)` tests the 18-pixel
        // slot art's box around the menu slot, in window pixels, half-open on both axes.
        let panel = self.frame().to_panel(mouse);
        self.blueprint
            .slots
            .iter()
            .position(|slot| slot.exists(selected) && over(panel, slot.art_position(), SLOT_SIZE))
    }

    /// Whether the pointer is over the container itself: inside `rect` in panel coordinates, with
    /// no window and no element under it (`GuiMekanism.isHovering`,
    /// `GuiMekanism.java:701-706`).
    pub fn is_hovering(&self, rect: Rect, mouse: [i32; 2]) -> bool {
        let frame = self.frame();
        let panel = frame.to_panel(mouse);
        rect.contains(panel[0], panel[1])
            && self.window_hovering(mouse).is_none()
            && self.over_no_buttons(None, mouse)
    }

    /// Whether no element is under the pointer, in the container that owns the pointer: the
    /// window covering it, else the screen's own tree (`overNoButtons`,
    /// `GuiMekanism.java:680-694`).
    pub fn over_no_buttons(
        &self,
        window: Option<mekanism_gui::element::ElementId>,
        mouse: [i32; 2],
    ) -> bool {
        let frame = self.frame();
        let panel = frame.to_panel(mouse);
        let children: &[Box<dyn Element>] = match window.and_then(|id| {
            self.elements
                .windows()
                .iter()
                .find(|window| window.id() == id)
        }) {
            Some(found) => found.state().children(),
            None => self.root.state().children(),
        };
        !children.iter().any(|child| child.hit_test_panel(panel))
    }
}

/// `EnergyDisplay.of(energy, max, hasShiftDown())`, the screen's `energyDisplayOf`
/// (`IGuiWrapper.java:73-79`).
pub fn energy_display(energy: i64, max: i64, shift: bool) -> EnergyDisplay {
    EnergyDisplay::of_with_max(energy, max, shift)
}

/// Whether `mouse` is inside a `size`-square box at `at`.
fn over(mouse: [i32; 2], at: [i32; 2], size: i32) -> bool {
    mouse[0] >= at[0] && mouse[1] >= at[1] && mouse[0] < at[0] + size && mouse[1] < at[1] + size
}

/// One screen's state, shared by the widget, the menu screen's draw callback and the hooks (see
/// [`registry`]).
pub type SharedScreen = Arc<std::sync::Mutex<MekanismScreen>>;

/// The window openings a press asked for (`GuiWindowCreatorTab.onClick` → `addWindow`).
pub type WindowQueue = Arc<std::sync::Mutex<Vec<mekanism_gui::window::WindowSpec>>>;

#[cfg(test)]
mod tests;
