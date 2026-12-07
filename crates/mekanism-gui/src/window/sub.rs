// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The ten sub-windows of `element/window`: their Mekanism size, position, window type, title and
//! the contents their Java classes build.
//!
//! A window's contents are the widgets this crate already has — [`crate::progress`],
//! [`crate::gauge`], [`crate::bar`], [`crate::scroll`], [`crate::slot`], [`crate::button`],
//! [`crate::widgets`] and [`crate::text_field`] — placed at Java's coordinates in Java's order.
//! What a window cannot know is its screen's data: the menu's slots, the machine's suppliers and
//! the packets a press sends. Those arrive as the per-window input structs below
//! ([`CraftingInputs`], [`SideConfigInputs`], [`UpgradeInputs`] and the rest), exactly as
//! [`crate::window::filter`]'s [`FilterChildren`](crate::window::filter::FilterChildren) does, and
//! an input a caller leaves empty only drops that widget's data, never its geometry.
//!
//! The crafting window's slots are menu slots (`GuiVirtualSlot`), so a caller supplies each one's
//! menu index, the view the screen refreshes and the press the container screen handles.

use super::{InteractionStrategy, WindowBody, WindowInfo, WindowSpec};
use crate::element::{ClickEvent, DrawCtx, Element, ElementState, HostCallback, InputCtx};
use crate::geometry::{Rect, TextAlignment};
use crate::lang;
use crate::slot::{GuiVirtualSlot, SlotType, VirtualSlotView};
use crate::tab::window::{GatedTab, TabGate};
use crate::text;
use mekanism_api::text::LangEntry;
use mekanism_menus::selected_window::WindowType;
use mod_api::{ClientHost, DrawContext, Text};

/// A window button's press, told the click (`MekanismButton`'s `onPress`).
pub type PressAction = crate::element::ClickCallback;
/// A press that only needs the client (`IClickable`'s simple form).
pub type SimplePress = Box<dyn FnMut(&mut dyn ClientHost) -> bool + Send>;
/// A press told whether Shift was held (`MekanismButton`'s `event.hasShiftDown()` form).
pub type ShiftPress = Box<dyn FnMut(&mut dyn ClientHost, bool) -> bool + Send>;
/// A state a widget reads each frame (`BooleanSupplier`).
pub type StateSource = Box<dyn Fn() -> bool + Send>;
/// A state flip (`filter.requiresReplacement = !filter.requiresReplacement`).
pub type FlipAction = Box<dyn FnMut(&mut dyn ClientHost) + Send>;
/// A slider's `DoubleConsumer`.
pub type ValueSetter = Box<dyn FnMut(f64) + Send>;
/// A colour swatch's `IntConsumer`.
pub type ColorSetter = Box<dyn FnMut(i32) + Send>;
/// The output colour swatch's press, told how it was clicked (`PacketEjectColor`).
pub type ColorPress = Box<dyn FnMut(&mut dyn ClientHost, SideClick) -> bool + Send>;
/// A transmission tab's press (`GuiConfigTypeTab.onClick`).
pub type TransmissionPress =
    Box<dyn FnMut(&mut dyn ClientHost, mekanism_components::TransmissionType) + Send>;
/// The upgrade window's uninstall press: the selected row and whether Shift was held.
pub type RowPress = Box<dyn FnMut(&mut dyn ClientHost, usize, bool) -> bool + Send>;
/// The skin window's confirm press: the chosen row.
pub type IndexPress = Box<dyn FnMut(&mut dyn ClientHost, usize) + Send>;
/// Tells a colour window's consumer the colour it now holds (`callback.accept(colorAsInt())`).
fn report(consumer: &std::sync::Mutex<ColorConsumer>, packed: i32) {
    if let Ok(mut consumer) = consumer.lock() {
        consumer(packed);
    }
}

/// The colour window's `IntConsumer` (`GuiColorWindow`'s `callback`): the packed colour, ARGB with
/// alpha and RGB without.
pub type ColorConsumer = Box<dyn FnMut(i32) + Send>;

/// What a window slot shows this frame (`GuiVirtualSlot.updateVirtualSlot`).
pub type SlotViewSource = Box<dyn Fn() -> VirtualSlotView + Send>;
/// What a window slot's press does, which the screen's slot logic answers
/// (`VirtualSlotContainerScreen.slotClicked`).
pub type SlotPress = Box<dyn FnMut(&mut dyn ClientHost, &ClickEvent, bool) -> bool + Send>;

/// One virtual slot of a window: the menu slot it draws, the view the screen keeps and the press
/// it forwards (`GuiVirtualSlot`'s constructor arguments).
pub struct WindowSlot {
    /// The menu slot's index (`slot.index`).
    pub menu_slot: usize,
    /// What the slot shows, read every frame.
    pub view: SlotViewSource,
    /// What a press does; `None` swallows it.
    pub press: Option<SlotPress>,
}

impl WindowSlot {
    /// A slot standing for menu slot `menu_slot` that shows nothing and takes no press.
    pub fn empty(menu_slot: usize) -> Self {
        Self {
            menu_slot,
            view: Box::new(VirtualSlotView::new),
            press: None,
        }
    }

    /// The slot's element at `(x, y)`: an 18-pixel [`GuiVirtualSlot`] at
    /// `SlotType.NORMAL` (`new GuiVirtualSlot(window, SlotType.NORMAL, gui, x, y, slot)`).
    pub fn element(self, x: i32, y: i32) -> Box<dyn Element> {
        let mut slot = GuiVirtualSlot::new(SlotType::Normal, x, y, None).for_slot(self.menu_slot);
        if let Some(press) = self.press {
            slot = slot.press(press);
        }
        Box::new(LiveVirtualSlot {
            slot,
            view: self.view,
        })
    }
}

/// A [`GuiVirtualSlot`] whose contents come from the caller each frame
/// (`GuiVirtualSlot.updateVirtualSlot`).
struct LiveVirtualSlot {
    slot: GuiVirtualSlot,
    view: SlotViewSource,
}

impl LiveVirtualSlot {
    fn refresh(&mut self) {
        self.slot.set_view((self.view)());
    }
}

impl Element for LiveVirtualSlot {
    fn state(&self) -> &ElementState {
        Element::state(&self.slot)
    }

    fn state_mut(&mut self) -> &mut ElementState {
        Element::state_mut(&mut self.slot)
    }

    fn element_type(&self) -> &'static str {
        "virtual_slot"
    }

    fn tick(&mut self) {
        self.refresh();
        Element::tick(&mut self.slot);
    }

    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        self.refresh();
        Element::render_widget(&mut self.slot, ctx);
    }

    fn mouse_clicked(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) -> bool {
        self.refresh();
        Element::mouse_clicked(&mut self.slot, ctx, click)
    }
}

/// Draws one of a window's own labels: `drawScrollingString` from the window's top-left corner.
#[allow(clippy::too_many_arguments)]
fn label(
    draw: &mut dyn DrawContext,
    window: WindowInfo,
    text: &Text,
    x: i32,
    y: i32,
    alignment: TextAlignment,
    color: u32,
    width: i32,
    max_length_pad: i32,
) {
    text::draw_scrolling_string(
        draw,
        text,
        window.rect.x + x,
        window.rect.y + y,
        alignment,
        color,
        width,
        max_length_pad,
        false,
        window.time_opened_ms,
    );
}

/// A confirmation prompt (`GuiConfirmationDialog`, 140 pixels wide, centred).
///
/// Its height is `33 + the title's wrapped height` at 130 pixels, and it is a focus overlay: it
/// dims the screen and takes every click (`GuiConfirmationDialog.java:17-70`).
pub struct ConfirmationDialog {
    title: Text,
    lines: usize,
    danger: bool,
    on_confirm: HostCallback,
}

/// Whether a confirmation is a normal one or a dangerous one, which colours its confirm button
/// (`GuiConfirmationDialog.DialogType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DialogType {
    /// A normal confirmation (`NORMAL`).
    #[default]
    Normal,
    /// A confirmation for something destructive, red (`DANGER`).
    Danger,
}

/// The padding a confirmation draws its title with (`GuiConfirmationDialog.PADDING`).
const CONFIRMATION_PADDING: i32 = 5;

impl ConfirmationDialog {
    /// A confirmation of `title` that runs `on_confirm` and closes.
    pub fn new(
        title: Text,
        dialog_type: DialogType,
        on_confirm: impl FnMut(&mut dyn ClientHost) + Send + 'static,
    ) -> Self {
        Self {
            title,
            lines: 0,
            danger: dialog_type == DialogType::Danger,
            on_confirm: Box::new(on_confirm),
        }
    }

    /// Lays the title out at the confirmation's text width, which decides its height
    /// (`ReplaceableWrappedTextRenderer.getRequiredHeight`).
    pub fn measure(mut self, host: &dyn ClientHost) -> Self {
        self.lines = host
            .text_split(&self.title, 140 - 2 * CONFIRMATION_PADDING)
            .len();
        self
    }

    /// The confirmation as a window spec, centred in the panel (`show`,
    /// `GuiConfirmationDialog.java:44-48`).
    pub fn spec(self, frame: crate::screen::ScreenFrame) -> WindowSpec {
        let width = 140;
        let height = 33 + 9 * self.lines.max(1) as i32;
        let x = (frame.image_width - width) / 2;
        let y = (frame.image_height - height) / 2;
        let mut on_confirm = self.on_confirm;
        // Two 50-wide buttons, 18 high, 24 pixels above the bottom edge and 2 apart.
        let cancel = crate::button::TranslationButton::new(
            Rect::new(x + width / 2 - 51, y + height - 24, 50, 18),
            Text::translate(lang::BUTTON_CANCEL, Vec::new()),
            |_host, _click| true,
        );
        let confirm = crate::button::TranslationButton::with_color(
            Rect::new(x + width / 2 + 1, y + height - 24, 50, 18),
            Text::translate(lang::BUTTON_CONFIRM, Vec::new()),
            move |host, _click| {
                on_confirm(host);
                true
            },
            self.danger
                .then(|| crate::element::shared(|| Some(mekanism_api::text::EnumColor::Red))),
        );
        WindowSpec::new(WindowType::Confirmation, x, y, width, height)
            .focus_overlay()
            .child(Box::new(cancel))
            .child(Box::new(confirm))
            .body(ConfirmationBody { title: self.title })
    }
}

struct ConfirmationBody {
    title: Text,
}

impl WindowBody for ConfirmationBody {
    fn render_foreground(
        &mut self,
        draw: &mut dyn DrawContext,
        window: WindowInfo,
        _mouse: [i32; 2],
    ) {
        // `wrappedTextRenderer.render(graphics, relativeX + PADDING, relativeY + 6, width -
        // 2 * PADDING, CENTER, titleTextColor())`.
        let width = window.width() - 2 * CONFIRMATION_PADDING;
        let lines = match draw.wrap_text(&self.title, width as f32) {
            Ok(lines) => lines,
            Err(error) => {
                log::warn!("cannot wrap the confirmation title: {error:?}");
                return;
            }
        };
        let max_x = window.rect.x + CONFIRMATION_PADDING + width;
        for (index, line) in lines.iter().enumerate() {
            let line_width = draw.text_width_styled(line);
            let x = TextAlignment::Center.target(
                window.rect.x + CONFIRMATION_PADDING,
                max_x,
                line_width,
                draw.is_right_to_left(),
            ) as i32;
            text::draw_string(
                draw,
                line,
                x,
                window.rect.y + 6 + 9 * index as i32,
                text::TEXT_TITLE,
                false,
            );
        }
    }
}

/// What a crafting window's caller supplies: its ten menu slots and the packet its clear button
/// sends (`QIOItemViewerContainer.getCraftingWindowSlot`, `PacketQIOClearCraftingWindow`).
pub struct CraftingInputs {
    /// The nine grid slots in row-major order, then the output slot
    /// (`getCraftingWindowSlot(index, 0..8)` and `…, 9`).
    pub slots: [WindowSlot; 10],
    /// The clear button's press, told whether Shift was held (Java sends the flag with the
    /// packet, which clears the window's input slots when it is).
    pub on_clear: ShiftPress,
}

impl Default for CraftingInputs {
    fn default() -> Self {
        Self::empty()
    }
}

impl CraftingInputs {
    /// Ten slots that show nothing and a clear button that does nothing.
    pub fn empty() -> Self {
        Self {
            slots: std::array::from_fn(WindowSlot::empty),
            on_clear: Box::new(|_host, _shift| true),
        }
    }
}

/// One of the QIO crafting windows (`GuiCraftingWindow`, 124 by 80).
///
/// The nine grid slots sit 18 pixels apart from `(8, 18)`, a right arrow separates them from the
/// output slot at `(100, 36)`, and the clear button is a 14-pixel square in the bottom right
/// corner (`GuiCraftingWindow.java:32-54`).
#[derive(Default)]
pub struct CraftingWindow {
    /// Which of the three windows this is (`extraData`, 0 to 2).
    pub index: i8,
}

impl CraftingWindow {
    /// The spec for crafting window `index` at `(x, y)`, with no data in its slots.
    pub fn spec(index: i8, x: i32, y: i32) -> WindowSpec {
        Self::with_inputs(index, x, y, CraftingInputs::empty())
    }

    /// The spec for crafting window `index` at `(x, y)` over the menu's slots.
    pub fn with_inputs(index: i8, x: i32, y: i32, inputs: CraftingInputs) -> WindowSpec {
        let CraftingInputs {
            slots,
            mut on_clear,
        } = inputs;
        let mut spec = WindowSpec::new(WindowType::Crafting, x, y, 124, 80)
            .with_data(mekanism_menus::selected_window::SelectedWindowData::new(
                WindowType::Crafting,
                index,
            ))
            .interaction(InteractionStrategy::All)
            .body(CraftingBody { index });
        // `addChild(new GuiVirtualSlot(this, SlotType.NORMAL, gui, relativeX + 8 + column * 18,
        // relativeY + 18 + row * 18, ...))` (`GuiCraftingWindow.java:39`), then the output slot at
        // (100, 36) (`:44`). Every coordinate below is the window's own, with no border or title
        // offset: Java's `relativeX`/`relativeY` are this window's rectangle's corner.
        let [eleven @ .., output] = slots;
        for (position, slot) in eleven.into_iter().enumerate() {
            let row = (position / 3) as i32;
            let column = (position % 3) as i32;
            spec = spec.child(slot.element(x + 8 + column * 18, y + 18 + row * 18));
        }
        // `GuiTexturedElement.rightArrow(gui, relativeX + 70, relativeY + 38)`
        // (`GuiCraftingWindow.java:43`), the crafting arrow a recipe viewer reads the window's
        // slots from; its sprite is 22 by 15 (`GuiTexturedElement.java:33`).
        spec = spec.child(Box::new(crate::widgets::TexturedElement::right_arrow(
            x + 70,
            y + 38,
        )));
        // `new MekanismImageButton(gui, relativeX + width - 20, relativeY + height - 20, 14,
        // rl("button/clear_sides"), …)` (`GuiCraftingWindow.java:46`: 124 - 20 = 104, 80 - 20 = 60),
        // with `MekanismLang.CRAFTING_WINDOW_CLEAR`.
        let press: PressAction =
            Box::new(move |host, click| on_clear(host, click.has_shift_down()));
        spec.child(output.element(x + 100, y + 36)).child(Box::new(
            crate::button::MekanismImageButton::square(x + 104, y + 60, 14, CLEAR_SIDES, press)
                .map_base(|base| {
                    base.set_tooltip_source(Box::new(|| {
                        Some(crate::geometry::Tooltip::line(
                            mekanism_api::lang::MekanismLang::CraftingWindowClear.translate(),
                        ))
                    }))
                }),
        ))
    }
}

/// The clear button's sprite (`Mekanism.rl("button/clear_sides")`).
pub const CLEAR_SIDES: &str = "mekanism:button/clear_sides";

struct CraftingBody {
    index: i8,
}

impl WindowBody for CraftingBody {
    fn render_foreground(
        &mut self,
        draw: &mut dyn DrawContext,
        window: WindowInfo,
        _mouse: [i32; 2],
    ) {
        // `CRAFTING_WINDOW.translate(index + 1)`, so the player sees 1, 2 and 3.
        let title = Text::translate(
            lang::CRAFTING_WINDOW,
            vec![Text::literal((self.index as i32 + 1).to_string())],
        );
        window.draw_title_text(draw, &title, 6);
    }
}

/// The robit rename window (`GuiRobitRename`, 172 by 58).
///
/// Focus overlay with the rename title (`GuiRobitRename.java:16-36`), the initially-focused name
/// field (`setFocused(nameChangeField)`), and the Confirm button.
pub struct RobitRename;

impl RobitRename {
    /// The bare frame spec at `(x, y)`.
    pub fn spec(x: i32, y: i32) -> WindowSpec {
        WindowSpec::new(WindowType::Rename, x, y, 172, 58)
            .focus_overlay()
            .body(RobitRenameBody)
    }

    /// The live robit rename window at `(x, y)` (`GuiRobitRename.java:17-37`): an initially
    /// focused `GuiTextField` at `(x + 21, y + 17, 130, 12)` (`MAX_NAME_LENGTH = 50`,
    /// `canLoseFocus = false`, colored text allowed) and a Confirm `TranslationButton` at
    /// `(x + 56, y + 32, 60, 20)`.
    ///
    /// Pressing Enter or clicking Confirm trims the text, checks that it is non-empty
    /// (`PacketRobitName.hasContent`), calls `on_confirm(host, trimmed)`, and closes the window
    /// when `on_confirm` returns `true`.
    pub fn spec_with(
        x: i32,
        y: i32,
        on_confirm: impl FnMut(&mut dyn ClientHost, &str) -> bool + Send + 'static,
    ) -> WindowSpec {
        use std::sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        };

        type RenameConfirm = Box<dyn FnMut(&mut dyn ClientHost, &str) -> bool + Send>;
        let text = Arc::new(Mutex::new(String::new()));
        let confirm: Arc<Mutex<RenameConfirm>> = Arc::new(Mutex::new(Box::new(on_confirm)));
        let closed = Arc::new(AtomicBool::new(false));

        let mut field =
            crate::text_field::GuiTextField::new(Rect::new(x + 21, y + 17, 172 - 42, 12));
        field.set_max_length(mekanism_network::to_server::robit::MAX_NAME_LENGTH);
        field.set_can_lose_focus(false);
        field.allow_colored_text();
        {
            let text = Arc::clone(&text);
            field.set_responder(move |value| {
                if let Ok(mut guard) = text.lock() {
                    guard.clear();
                    guard.push_str(value);
                }
            });
        }
        {
            let confirm = Arc::clone(&confirm);
            let closed = Arc::clone(&closed);
            field.set_enter_handler(move |host, value| {
                let trimmed = value.trim();
                if !trimmed.is_empty()
                    && let Ok(mut cb) = confirm.lock()
                    && cb(host, trimmed)
                {
                    closed.store(true, Ordering::Relaxed);
                }
            });
        }

        let button_text = Arc::clone(&text);
        let button_confirm = Arc::clone(&confirm);
        let button_closed = Arc::clone(&closed);
        let confirm_button = crate::button::TranslationButton::translated(
            Rect::new(x + 56, y + 32, 60, 20),
            "button.mekanism.confirm",
            move |host, _click| {
                let current = button_text
                    .lock()
                    .expect("robit rename text mutex poisoned")
                    .trim()
                    .to_owned();
                if current.is_empty() {
                    return false;
                }
                let accepted = (button_confirm
                    .lock()
                    .expect("robit rename confirm mutex poisoned"))(
                    host, &current
                );
                if accepted {
                    button_closed.store(true, Ordering::Relaxed);
                }
                accepted
            },
        );

        let spec = WindowSpec::new(WindowType::Rename, x, y, 172, 58)
            .focus_overlay()
            .body(RobitRenameBody)
            .child(Box::new(field))
            .child(Box::new(confirm_button))
            .initial_focus(0);
        crate::window::filter::close_on_action(spec, closed)
    }
}

struct RobitRenameBody;

impl WindowBody for RobitRenameBody {
    fn render_foreground(
        &mut self,
        draw: &mut dyn DrawContext,
        window: WindowInfo,
        _mouse: [i32; 2],
    ) {
        window.draw_title_text(draw, &Text::translate(lang::ROBIT_RENAME, Vec::new()), 7);
    }
}

/// What the helmet options window writes: its three HUD colours, the two slider values and the
/// compass switch (`MekanismConfig.client.hudColor` and friends).
///
/// Java writes `MekanismConfig.client` directly; a mod's settings are the core mod's, so the
/// window is given a setter per value instead.
pub struct HelmetOptionsInputs {
    /// The HUD colour supplier and its setter (`HUDColor.REGULAR`).
    pub regular_color: (ColorSource, ColorSetter),
    /// The warning colour (`HUDColor.WARNING`).
    pub warning_color: (ColorSource, ColorSetter),
    /// The danger colour (`HUDColor.DANGER`).
    pub danger_color: (ColorSource, ColorSetter),
    /// The overlay opacity, `hudOpacity` in `0.0..=1.0`.
    pub opacity: (ValueSource, ValueSetter),
    /// The jitter, `hudJitter` in `1..=100`: the slider runs `[1, 100]` off `[0, 1]`.
    pub jitter: (ValueSource, ValueSetter),
    /// Whether the compass overlay is on (`hudCompassEnabled`), and its flip.
    pub compass: (StateSource, FlipAction),
}

/// A value supplier (`DoubleSupplier`).
pub type ValueSource = Box<dyn Fn() -> f64 + Send>;
/// A colour supplier (`IntSupplier`).
pub type ColorSource = Box<dyn Fn() -> mekanism_helpers::color::Color + Send>;

impl Default for HelmetOptionsInputs {
    fn default() -> Self {
        Self::empty()
    }
}

impl HelmetOptionsInputs {
    /// White swatches, sliders at zero and a compass that does nothing.
    pub fn empty() -> Self {
        Self {
            regular_color: (
                Box::new(|| mekanism_helpers::color::Color::rgbai(255, 255, 255, 255)),
                Box::new(|_| {}),
            ),
            warning_color: (
                Box::new(|| mekanism_helpers::color::Color::rgbai(255, 255, 255, 255)),
                Box::new(|_| {}),
            ),
            danger_color: (
                Box::new(|| mekanism_helpers::color::Color::rgbai(255, 255, 255, 255)),
                Box::new(|_| {}),
            ),
            opacity: (Box::new(|| 0.0), Box::new(|_| {})),
            jitter: (Box::new(|| 1.0), Box::new(|_| {})),
            compass: (Box::new(|| false), Box::new(|_host| {})),
        }
    }
}

/// The MekaSuit helmet options window (`GuiMekaSuitHelmetOptions`, 140 by 140).
///
/// Three 18-pixel colour swatches at y 32, an opacity slider at (10, 62) and a jitter slider at
/// (10, 87) 120 wide, and a compass switch at (7, 112) 126 wide (`GuiMekaSuitHelmetOptions.java:
/// 17-45`), under the three colour column labels the foreground draws.
pub struct MekaSuitHelmetOptions {
    /// The configured HUD opacity, in `0.0..=1.0`.
    pub opacity: f32,
    /// The configured HUD jitter, in `1..=100`.
    pub jitter: i32,
}

impl MekaSuitHelmetOptions {
    /// The spec at `(x, y)`, drawing `opacity` and `jitter` and nothing else.
    pub fn spec(x: i32, y: i32, opacity: f32, jitter: i32) -> WindowSpec {
        Self::with_inputs(x, y, opacity, jitter, HelmetOptionsInputs::empty())
    }

    /// The spec at `(x, y)` over the configuration's values.
    pub fn with_inputs(
        x: i32,
        y: i32,
        opacity: f32,
        jitter: i32,
        inputs: HelmetOptionsInputs,
    ) -> WindowSpec {
        let HelmetOptionsInputs {
            regular_color,
            warning_color,
            danger_color,
            opacity: (opacity_source, set_opacity),
            jitter: (jitter_source, mut set_jitter),
            compass: (compass_on, mut set_compass),
        } = inputs;
        let swatch = |x: i32, (source, set): (ColorSource, ColorSetter)| {
            crate::widgets::ColorPickerSlot::new(x, y + 32, false, source, set)
        };
        let mut spec = WindowSpec::new(WindowType::MekaSuitHelmet, x, y, 140, 140)
            .interaction(InteractionStrategy::None)
            .body(Self { opacity, jitter });
        // `GuiColorPickerSlot(gui, relativeX + 12/61/110, relativeY + 32, false, …)`.
        spec = spec
            .child(Box::new(swatch(x + 12, regular_color)))
            .child(Box::new(swatch(x + 61, warning_color)))
            .child(Box::new(swatch(x + 110, danger_color)));
        // `GuiSlider(gui, relativeX + 10, relativeY + 62, 120, …)`, set to `hudOpacity`.
        let mut opacity_slider = crate::widgets::Slider::new(x + 10, y + 62, 120, set_opacity);
        opacity_slider.set_value(opacity_source());
        // `GuiSlider(gui, relativeX + 10, relativeY + 87, 120, …)`, which reads and writes
        // `hudJitter` as `99 * value + 1` and `setValue((hudJitter - 1) / 99)`.
        let mut jitter_slider = crate::widgets::Slider::new(x + 10, y + 87, 120, move |value| {
            set_jitter(99.0 * value + 1.0);
        });
        jitter_slider.set_value((jitter_source() - 1.0) / 99.0);
        // `GuiScreenSwitch(gui, relativeX + 7, relativeY + 112, 126, COMPASS.translate(),
        // hudCompassEnabled, …)`, whose press flips the setting.
        let switch = crate::widgets::ScreenSwitch::new(
            x + 7,
            y + 112,
            126,
            Text::translate(lang::COMPASS, Vec::new()),
            compass_on,
            Box::new(move |ctx, _click| {
                set_compass(ctx.host);
                true
            }),
        );
        spec.child(Box::new(opacity_slider))
            .child(Box::new(jitter_slider))
            .child(Box::new(switch))
    }
}

impl WindowBody for MekaSuitHelmetOptions {
    fn render_foreground(
        &mut self,
        draw: &mut dyn DrawContext,
        window: WindowInfo,
        _mouse: [i32; 2],
    ) {
        window.draw_title_text(draw, &Text::translate(lang::HELMET_OPTIONS, Vec::new()), 6);
        label(
            draw,
            window,
            &Text::translate(lang::HUD_OVERLAY, Vec::new()),
            0,
            20,
            TextAlignment::Left,
            text::TEXT_HEADING,
            7,
            0,
        );
        let columns = [(lang::DEFAULT, 6), (lang::WARNING, 55), (lang::DANGER, 104)];
        for (key, x) in columns {
            text::draw_scaled_scrolling_string(
                draw,
                &Text::translate(key, Vec::new()),
                window.rect.x + x,
                window.rect.y + 52,
                TextAlignment::Center,
                text::TEXT_SUBHEADING,
                32,
                9,
                0,
                false,
                0.8,
                window.time_opened_ms,
            );
        }
        text::draw_scaled_scrolling_string(
            draw,
            &Text::translate(
                lang::OPACITY,
                vec![Text::literal(
                    ((self.opacity * 100.0).round() as i32).to_string(),
                )],
            ),
            window.rect.x,
            window.rect.y + 75,
            TextAlignment::Center,
            text::TEXT_SUBHEADING,
            4,
            9,
            0,
            false,
            0.8,
            window.time_opened_ms,
        );
        text::draw_scaled_scrolling_string(
            draw,
            &Text::translate(lang::JITTER, vec![Text::literal(self.jitter.to_string())]),
            window.rect.x,
            window.rect.y + 100,
            TextAlignment::Center,
            text::TEXT_SUBHEADING,
            4,
            9,
            0,
            false,
            0.8,
            window.time_opened_ms,
        );
    }
}

/// One of a side configuration window's six side buttons: the data Java's `SideDataButton` reads
/// and the packet its press sends (`addSideDataButton`).
pub struct SideButton {
    /// The side it configures (`RelativeSide`).
    pub side: mekanism_api::RelativeSide,
    /// The side's data type (`tile.getConfig().getDataType(currentType, side)`).
    pub data_type: crate::element::SharedSource<Option<mekanism_components::side_config::DataType>>,
    /// The colour that data type draws with (`dataType.getColor`).
    pub color: crate::element::SharedSource<Option<mekanism_api::text::EnumColor>>,
    /// The block that faces the side, read once when the window opened.
    pub other_block: Option<crate::button::FacingBlock>,
    /// What a press sends.
    pub press: SidePress,
}

/// How a side button was pressed (`MekClickType`): `left(hasShiftDown)`, `left(false)` or `right`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideClick {
    /// The left button.
    Left,
    /// The left button with Shift held.
    LeftShift,
    /// The right button.
    Right,
}

/// A side button's press, told which side and how it was clicked.
pub type SidePress =
    Box<dyn FnMut(&mut dyn ClientHost, mekanism_api::RelativeSide, SideClick) -> bool + Send>;

/// The six side buttons' places inside a side configuration window, in Java's order
/// (`GuiSideConfiguration.addSideDataButton`).
pub const SIDE_BUTTON_PLACES: [(mekanism_api::RelativeSide, i32, i32); 6] = [
    (mekanism_api::RelativeSide::Bottom, 67, 92),
    (mekanism_api::RelativeSide::Top, 67, 46),
    (mekanism_api::RelativeSide::Front, 67, 69),
    (mekanism_api::RelativeSide::Back, 44, 92),
    (mekanism_api::RelativeSide::Left, 44, 69),
    (mekanism_api::RelativeSide::Right, 90, 69),
];

/// What a side configuration window's caller supplies: the eject line, the transmission tabs, the
/// eject and clear buttons and the six side buttons (`GuiSideConfiguration`'s constructor).
pub struct SideConfigInputs {
    /// The transmissions the tile's config carries, in Java's order (`getTransmissions`); the
    /// first is shown. Empty means just the current one.
    pub transmissions: Vec<mekanism_components::TransmissionType>,
    /// Whether the shown transmission can eject, for the inner screen's line; `None` is
    /// "no eject" (`config == null || !config.canEject()`).
    pub ejection: Option<bool>,
    /// The eject button's press (`PacketEjectConfiguration`).
    pub on_eject: SimplePress,
    /// A transmission tab's press; the window has already switched to it
    /// (`GuiConfigTypeTab.onClick`).
    pub on_transmission: TransmissionPress,
    /// The clear-sides button's press, told Shift (`PacketBatchConfiguration`, which clears every
    /// side when Shift is held).
    pub on_clear_sides: ShiftPress,
    /// The increment-sides button's press (`PacketBatchConfiguration`, the previous type).
    pub on_increment_sides: SimplePress,
    /// The six side buttons, in [`SIDE_BUTTON_PLACES`]' order.
    pub sides: Vec<SideButton>,
}

impl Default for SideConfigInputs {
    fn default() -> Self {
        Self::empty(mekanism_components::TransmissionType::Item)
    }
}

impl SideConfigInputs {
    /// Buttons that send nothing, with only `current` as a transmission.
    pub fn empty(current: mekanism_components::TransmissionType) -> Self {
        Self {
            transmissions: vec![current],
            ejection: None,
            on_eject: Box::new(|_host| true),
            on_transmission: Box::new(|_host, _t| {}),
            on_clear_sides: Box::new(|_host, _shift| true),
            on_increment_sides: Box::new(|_host| true),
            sides: Vec::new(),
        }
    }
}

/// The side configuration window (`GuiSideConfiguration`, 156 by 135).
///
/// A transmission tab per transmission hangs off the left edge (the fifth onwards off the right),
/// one every 28 pixels from y 2; the inner screen at (38, 25) draws the eject line; the eject
/// button is at (136, 6) and the clear/increment pair at (136, 95); and the six side buttons sit
/// in a ring around the middle (`GuiSideConfiguration.java:63-113`).
pub struct SideConfigurationWindow {
    /// The transmission the window is showing, which its title names.
    pub current_type: mekanism_components::TransmissionType,
    /// Whether the machine can eject for that transmission, and with which state, for the
    /// eject line.
    pub ejection: Option<bool>,
}

impl SideConfigurationWindow {
    /// The spec at `(x, y)` with `data` naming the window (a side configuration window must be
    /// of type [`WindowType::SideConfig`], as the Java constructor requires).
    pub fn spec(
        x: i32,
        y: i32,
        current_type: mekanism_components::TransmissionType,
        ejection: Option<bool>,
    ) -> WindowSpec {
        Self::with_inputs(
            x,
            y,
            current_type,
            ejection,
            SideConfigInputs::empty(current_type),
        )
    }

    /// The spec at `(x, y)` over the tile's configuration.
    pub fn with_inputs(
        x: i32,
        y: i32,
        current_type: mekanism_components::TransmissionType,
        ejection: Option<bool>,
        inputs: SideConfigInputs,
    ) -> WindowSpec {
        let SideConfigInputs {
            mut transmissions,
            on_eject: mut eject,
            on_transmission: switch,
            on_clear_sides: mut clear_sides,
            on_increment_sides: mut increment_sides,
            sides,
            ..
        } = inputs;
        if transmissions.is_empty() {
            transmissions.push(current_type);
        }
        // One handler for every transmission tab, as Java's tabs all call `setCurrentType`.
        let switch: std::sync::Arc<std::sync::Mutex<_>> =
            std::sync::Arc::new(std::sync::Mutex::new(switch));
        let mut spec = WindowSpec::new(WindowType::SideConfig, x, y, 156, 135)
            .interaction(InteractionStrategy::All)
            .title_pad_end(18)
            .body(Self {
                current_type,
                ejection,
            });
        // `new GuiInnerScreen(gui, relativeX + 38, relativeY + 25, 80, 12, …)`: the eject line, and
        // its tooltip while the transmission cannot eject.
        let mut eject_screen =
            crate::widgets::InnerScreen::with_text(x + 38, y + 25, 80, 12, move || {
                vec![eject_text(ejection)]
            });
        eject_screen = eject_screen.tooltip(move || {
            if ejection.is_none() {
                vec![mekanism_api::lang::MekanismLang::CantEjectTooltip.translate()]
            } else {
                Vec::new()
            }
        });
        spec = spec.child(Box::new(eject_screen));
        // `for (int i = 0; i < transmissions.size(); i++) { new GuiConfigTypeTab(gui, type, i < 4 ?
        // -26 : width, 2 + 28 * (i % 4), this, i < 4) }`: hidden while it is the current type.
        for (index, transmission) in transmissions.iter().copied().enumerate() {
            let switch = std::sync::Arc::clone(&switch);
            let left = index < 4;
            let tab_x = if left { x - 26 } else { x + 156 };
            let tab_y = y + 2 + 28 * (index as i32 % 4);
            let mut tab = crate::tab::Tab::at(
                crate::tab::TabKind::ConfigType(transmission),
                tab_x,
                tab_y,
                26,
                18,
                left,
            )
            .on_click(move |host, _click| {
                if let Ok(mut switch) = switch.lock() {
                    switch(host, transmission);
                }
                true
            });
            tab = tab.tooltip(move || {
                crate::geometry::Tooltip::line(Text::translate(
                    transmission_key(transmission),
                    Vec::new(),
                ))
            });
            let gate: crate::tab::window::TabGateSource = Box::new(move || {
                if transmission == current_type {
                    TabGate::HIDDEN
                } else {
                    TabGate::SHOWN
                }
            });
            spec = spec.child(Box::new(GatedTab::new(tab, gate)));
        }
        // `new MekanismImageButton(gui, relativeX + 136, relativeY + 6, 14, rl("button/auto_eject"),
        // …)`, with `MekanismLang.AUTO_EJECT`, disabled when `!config.canEject()`
        // (`GuiSideConfiguration.java:167`).
        let eject_press: PressAction = Box::new(move |host, _click| eject(host));
        let can_eject = ejection.is_some();
        spec = spec.child(Box::new(
            crate::button::MekanismImageButton::square(x + 136, y + 6, 14, AUTO_EJECT, eject_press)
                .map_base(move |mut base| {
                    base.state_mut().active = can_eject;
                    base.set_tooltip_source(Box::new(|| {
                        Some(crate::geometry::Tooltip::line(
                            mekanism_api::lang::MekanismLang::AutoEject.translate(),
                        ))
                    }))
                }),
        ));
        // `new TooltipToggleButton(gui, relativeX + 136, relativeY + 95, 14, rl("button/clear_sides"),
        // …, …)`: its left press clears the sides (Shift for all of them) and its right press steps
        // the common type on.
        let left: PressAction =
            Box::new(move |host, click| clear_sides(host, click.has_shift_down()));
        let right: PressAction = Box::new(move |host, _click| increment_sides(host));
        spec = spec.child(Box::new(
            crate::button::MekanismImageButton::new(
                Rect::new(x + 136, y + 95, 14, 14),
                Box::new(|| CLEAR_SIDES),
                left,
                Some(right),
            )
            .map_base(|base| {
                base.set_tooltip_source(Box::new(|| {
                    Some(crate::geometry::Tooltip::new(vec![
                        mekanism_api::lang::MekanismLang::SideConfigClear.translate(),
                        mekanism_api::lang::MekanismLang::SideConfigClearAll.translate(),
                    ]))
                }))
            }),
        ));
        // The six side buttons, at their Java places.
        for button in sides {
            let Some(&(_, button_x, button_y)) = SIDE_BUTTON_PLACES
                .iter()
                .find(|(side, _, _)| *side == button.side)
            else {
                continue;
            };
            let SideButton {
                side,
                data_type,
                color,
                other_block,
                press,
            } = button;
            // A left and a right press share one handler, as Java's two closures share `tile`.
            let press: std::sync::Arc<std::sync::Mutex<SidePress>> =
                std::sync::Arc::new(std::sync::Mutex::new(press));
            let left_press = std::sync::Arc::clone(&press);
            let right_press = std::sync::Arc::clone(&press);
            spec = spec.child(Box::new(crate::button::SideDataButton::new(
                x + button_x,
                y + button_y,
                side,
                data_type,
                color,
                other_block,
                move |host, shift| match left_press.lock() {
                    Ok(mut press) => press(
                        host,
                        side,
                        if shift {
                            SideClick::LeftShift
                        } else {
                            SideClick::Left
                        },
                    ),
                    Err(_) => false,
                },
                move |host| match right_press.lock() {
                    Ok(mut press) => press(host, side, SideClick::Right),
                    Err(_) => false,
                },
            )));
        }
        spec
    }
}

/// The auto-eject button's sprite (`Mekanism.rl("button/auto_eject")`).
pub const AUTO_EJECT: &str = "mekanism:button/auto_eject";

impl WindowBody for SideConfigurationWindow {
    fn render_foreground(
        &mut self,
        draw: &mut dyn DrawContext,
        window: WindowInfo,
        _mouse: [i32; 2],
    ) {
        let title = Text::translate(
            lang::CONFIG_TYPE,
            vec![Text::translate(
                transmission_key(self.current_type),
                Vec::new(),
            )],
        );
        window.draw_title_text(draw, &title, 5);
        label(
            draw,
            window,
            &Text::translate(lang::SLOTS, Vec::new()),
            0,
            120,
            TextAlignment::Center,
            text::TEXT_SUBHEADING,
            4,
            0,
        );
    }
}

/// The six side buttons' places inside a transporter configuration window, in Java's order
/// (`GuiTransporterConfig.addSideDataButton`).
pub const TRANSPORTER_SIDE_PLACES: [(mekanism_api::RelativeSide, i32, i32); 6] = [
    (mekanism_api::RelativeSide::Bottom, 41, 80),
    (mekanism_api::RelativeSide::Top, 41, 34),
    (mekanism_api::RelativeSide::Front, 41, 57),
    (mekanism_api::RelativeSide::Back, 18, 80),
    (mekanism_api::RelativeSide::Left, 18, 57),
    (mekanism_api::RelativeSide::Right, 64, 57),
];

/// What a transporter configuration window's caller supplies (`GuiTransporterConfig`'s
/// constructor): the slot beside the output, the exclamation button, the colour swatch and the six
/// input-side buttons.
pub struct TransporterConfigInputs {
    /// The stack in the slot at (111, 48) (`GuiSlot(SlotType.NORMAL, …)`).
    pub slot: crate::slot::StackSource,
    /// The output colour the swatch shows (`getEjector().getOutputColor()`).
    pub color: crate::element::SharedSource<Option<mekanism_api::text::EnumColor>>,
    /// The exclamation button's press (`GuiInteraction.STRICT_INPUT`).
    pub on_strict_input: SimplePress,
    /// The colour swatch's press, told Shift (`PacketEjectColor`).
    pub on_color: ColorPress,
    /// The six side buttons, in [`TRANSPORTER_SIDE_PLACES`]' order.
    pub sides: Vec<SideButton>,
}

impl Default for TransporterConfigInputs {
    fn default() -> Self {
        Self::empty(false)
    }
}

impl TransporterConfigInputs {
    /// An empty slot, no colour and buttons that send nothing, for the frame only.
    pub fn empty(strict_input: bool) -> Self {
        let _ = strict_input;
        Self {
            slot: Box::new(|| None),
            color: crate::element::shared(|| None),
            on_strict_input: Box::new(|_host| true),
            on_color: Box::new(|_host, _click| true),
            sides: Vec::new(),
        }
    }
}

/// The transporter configuration window (`GuiTransporterConfig`, 156 by 119).
///
/// The strict-input line is an inner screen at (38, 15); the input slot sits at (111, 48) with the
/// output colour swatch over it at (112, 49); the exclamation button is at (136, 6); and the six
/// side buttons ring the middle (`GuiTransporterConfig.java:33-55`).
pub struct TransporterConfigWindow {
    /// Whether strict input is on, for the inner screen's line.
    pub strict_input: bool,
}

impl TransporterConfigWindow {
    /// The spec at `(x, y)`, drawing `strict_input` and nothing else.
    pub fn spec(x: i32, y: i32, strict_input: bool) -> WindowSpec {
        Self::with_inputs(
            x,
            y,
            strict_input,
            TransporterConfigInputs::empty(strict_input),
        )
    }

    /// The spec at `(x, y)` over the tile's ejector.
    pub fn with_inputs(
        x: i32,
        y: i32,
        strict_input: bool,
        inputs: TransporterConfigInputs,
    ) -> WindowSpec {
        let TransporterConfigInputs {
            slot,
            color,
            on_strict_input: mut strict_press,
            on_color: color_press,
            sides,
        } = inputs;
        let mut spec = WindowSpec::new(WindowType::TransporterConfig, x, y, 156, 119)
            .interaction(InteractionStrategy::All)
            .title_pad_end(18)
            .body(Self { strict_input });
        // `new GuiInnerScreen(gui, relativeX + 38, relativeY + 15, 80, 12, …)`: the strict-input
        // line.
        spec = spec.child(Box::new(crate::widgets::InnerScreen::with_text(
            x + 38,
            y + 15,
            80,
            12,
            move || {
                vec![Text::translate(
                    lang::STRICT_INPUT_ENABLED,
                    vec![on_off(strict_input)],
                )]
            },
        )));
        // `new GuiSlot(SlotType.NORMAL, gui, relativeX + 111, relativeY + 48)`.
        spec = spec.child(Box::new(
            crate::slot::GuiSlot::new(SlotType::Normal, x + 111, y + 48).stored(slot),
        ));
        // `new MekanismImageButton(gui, relativeX + 136, relativeY + 6, 14, rl("button/exclamation"),
        // …)`, with `MekanismLang.STRICT_INPUT`.
        let strict_button: PressAction = Box::new(move |host, _click| strict_press(host));
        spec = spec.child(Box::new(
            crate::button::MekanismImageButton::square(
                x + 136,
                y + 6,
                14,
                EXCLAMATION,
                strict_button,
            )
            .map_base(|base| {
                base.set_tooltip_source(Box::new(|| {
                    Some(crate::geometry::Tooltip::line(
                        mekanism_api::lang::MekanismLang::StrictInput.translate(),
                    ))
                }))
            }),
        ));
        // `new ColorButton(gui, relativeX + 112, relativeY + 49, 16, 16, …getOutputColor(), …)`.
        let color_press: std::sync::Arc<std::sync::Mutex<_>> =
            std::sync::Arc::new(std::sync::Mutex::new(color_press));
        let left_press = std::sync::Arc::clone(&color_press);
        let right_press = std::sync::Arc::clone(&color_press);
        spec = spec.child(Box::new(crate::button::ColorButton::new(
            Rect::new(x + 112, y + 49, 16, 16),
            color,
            move |host, click| {
                let click = if click.has_shift_down() {
                    SideClick::LeftShift
                } else {
                    SideClick::Left
                };
                match left_press.lock() {
                    Ok(mut press) => press(host, click),
                    Err(_) => false,
                }
            },
            Some(Box::new(move |host, _click| match right_press.lock() {
                Ok(mut press) => press(host, SideClick::Right),
                Err(_) => false,
            })),
        )));
        // The six input-side buttons.
        for button in sides {
            let Some(&(_, button_x, button_y)) = TRANSPORTER_SIDE_PLACES
                .iter()
                .find(|(side, _, _)| *side == button.side)
            else {
                continue;
            };
            let SideButton {
                side,
                data_type,
                color,
                other_block,
                press,
            } = button;
            let press: std::sync::Arc<std::sync::Mutex<SidePress>> =
                std::sync::Arc::new(std::sync::Mutex::new(press));
            let left_press = std::sync::Arc::clone(&press);
            let right_press = std::sync::Arc::clone(&press);
            spec = spec.child(Box::new(crate::button::SideDataButton::new(
                x + button_x,
                y + button_y,
                side,
                data_type,
                color,
                other_block,
                move |host, shift| match left_press.lock() {
                    Ok(mut press) => press(
                        host,
                        side,
                        if shift {
                            SideClick::LeftShift
                        } else {
                            SideClick::Left
                        },
                    ),
                    Err(_) => false,
                },
                move |host| match right_press.lock() {
                    Ok(mut press) => press(host, side, SideClick::Right),
                    Err(_) => false,
                },
            )));
        }
        spec
    }
}

/// The exclamation button's sprite (`Mekanism.rl("button/exclamation")`).
pub const EXCLAMATION: &str = "mekanism:button/exclamation";

impl WindowBody for TransporterConfigWindow {
    fn render_foreground(
        &mut self,
        draw: &mut dyn DrawContext,
        window: WindowInfo,
        _mouse: [i32; 2],
    ) {
        window.draw_title_text(
            draw,
            &Text::translate(lang::TRANSPORTER_CONFIG, Vec::new()),
            5,
        );
        label(
            draw,
            window,
            &Text::translate(lang::INPUT, Vec::new()),
            18,
            105,
            TextAlignment::Center,
            text::TEXT_SUBHEADING,
            68,
            0,
        );
        label(
            draw,
            window,
            &Text::translate(lang::OUTPUT, Vec::new()),
            86,
            68,
            TextAlignment::Center,
            text::TEXT_SUBHEADING,
            window.width() - 86,
            4,
        );
    }
}

/// What an upgrade window's caller supplies (`GuiUpgradeWindow`'s constructor): the supported
/// upgrades, the two progress bars, the uninstall packet and the menu's two slots.
pub struct UpgradeInputs {
    /// The supported upgrades' names, as the scroll list shows them
    /// (`GuiUpgradeScrollList.getSupportedTypes`).
    pub upgrades: Vec<String>,
    /// The supported upgrades' icons for the strip at (6, 68), in the same order
    /// (`GuiSupportedUpgrades`).
    pub supported: Vec<mod_api::ItemStack>,
    /// The install progress (`upgradeComponent::getScaledUpgradeProgress`).
    pub installing: crate::progress::LevelSource,
    /// The uninstall progress, 0 in Java's screen (`() -> 0`).
    pub uninstalling: crate::progress::LevelSource,
    /// The uninstall press, told the selected row and whether Shift was held
    /// (`PacketRemoveUpgrade`).
    pub on_uninstall: RowPress,
    /// The upgrade input slot and the output slot (`getUpgradeSlot`, `getUpgradeOutputSlot`).
    pub slots: [WindowSlot; 2],
}

impl Default for UpgradeInputs {
    fn default() -> Self {
        Self::empty()
    }
}

impl UpgradeInputs {
    /// No upgrades and buttons that send nothing.
    pub fn empty() -> Self {
        Self {
            upgrades: Vec::new(),
            supported: Vec::new(),
            installing: Box::new(|| 0.0),
            uninstalling: Box::new(|| 0.0),
            on_uninstall: Box::new(|_host, _row, _shift| true),
            slots: std::array::from_fn(WindowSlot::empty),
        }
    }
}

/// The upgrade window (`GuiUpgradeWindow`, 198 wide and `76 + max(18, 12 * rows)` high).
///
/// The scroll list is 50 by 50 at (6, 18); the supported-upgrade strip is at (6, 68); the inner
/// screen at (56, 18) is 59 by 50 with the installing arrow 3 pixels to its right at y 37 and the
/// uninstalling one at y 58; the uninstall button is 56 by 12 at (57, 54); and the upgrade slot
/// and the output slot are at (58, 18) and (58, 72) (`GuiUpgradeWindow.java:46-70`).
pub struct UpgradeWindow {
    /// How many upgrade rows the machine supports, which sets the height
    /// (`GuiSupportedUpgrades.calculateNeededRows`).
    pub rows: i32,
}

impl UpgradeWindow {
    /// The height of an upgrade window with `rows` rows (`76 + Math.max(18, 12 * rows)`).
    pub fn height(rows: i32) -> i32 {
        76 + (12 * rows).max(18)
    }

    /// The spec at `(x, y)`, with an empty list and empty slots.
    pub fn spec(x: i32, y: i32, rows: i32) -> WindowSpec {
        Self::with_inputs(x, y, rows, UpgradeInputs::empty())
    }

    /// The spec at `(x, y)` over the machine's upgrade component.
    pub fn with_inputs(x: i32, y: i32, rows: i32, inputs: UpgradeInputs) -> WindowSpec {
        let UpgradeInputs {
            upgrades,
            supported,
            installing,
            uninstalling,
            on_uninstall: mut uninstall,
            slots,
        } = inputs;
        // The list's selection is read back through the store it saves to, so the window's own
        // drawing (`renderForeground`) and the uninstall button can see it.
        let selected = crate::scroll::ScrollPersistence::new();
        let mut list = crate::scroll::lists::TextScrollList::with_persistence(
            x + 6,
            y + 18,
            50,
            50,
            selected.clone(),
        );
        list.set_text(Some(upgrades.clone()));
        let mut spec = WindowSpec::new(WindowType::Upgrade, x, y, 198, Self::height(rows))
            .interaction(InteractionStrategy::All);
        spec = spec.child(Box::new(list));
        // `new GuiInnerScreen(gui, scrollList.getRelativeRight(), relativeY + 18, 59, 50)`.
        spec = spec.child(Box::new(crate::widgets::InnerScreen::new(
            x + 56,
            y + 18,
            59,
            50,
        )));
        // `new GuiProgress(…, ProgressType.INSTALLING, gui, rightScreen.getRelativeRight() + 3,
        // relativeY + 37)` and the uninstalling one at y 58.
        spec = spec
            .child(Box::new(crate::progress::Progress::new(
                installing,
                crate::progress::ProgressType::Installing,
                x + 118,
                y + 37,
            )))
            .child(Box::new(crate::progress::Progress::new(
                uninstalling,
                crate::progress::ProgressType::Uninstalling,
                x + 118,
                y + 58,
            )));
        // `new DigitalButton(gui, scrollList.getRelativeRight() + 1, relativeY + 54, 56, 12,
        // UPGRADE_UNINSTALL, …)`, active only while a row is selected (`updateEnabledButtons`).
        let active_check = selected.clone();
        let list_selection = selected.clone();
        let mut uninstall_button = crate::button::MekanismButton::new(
            Rect::new(x + 57, y + 54, 56, 12),
            Text::translate("gui.mekanism.upgrades.uninstall", Vec::new()),
            move |host, click| {
                let row = list_selection.selected();
                row >= 0 && uninstall(host, row as usize, click.has_shift_down())
            },
        )
        .set_check_active(move || active_check.selected() >= 0)
        .set_tooltip_source(Box::new(|| {
            Some(crate::geometry::Tooltip::line(
                mekanism_api::lang::MekanismLang::UpgradeUninstallTooltip.translate(),
            ))
        }));
        uninstall_button.state_mut().button_background = crate::element::ButtonBackground::Digital;
        spec = spec.child(Box::new(uninstall_button));
        // The upgrade slot and the output slot (`GuiVirtualSlot` at (58, 18) and (58, 72)).
        let [input_slot, output_slot] = slots;
        spec.child(input_slot.element(x + 58, y + 18))
            .child(output_slot.element(x + 58, y + 72))
            .body(UpgradeBody {
                selection: selected,
                supported,
                upgrades,
            })
    }
}

/// What an upgrade window draws over its children: the selected upgrade's name and count, or
/// "no selection", and the supported upgrades' icons (`GuiUpgradeWindow.renderForeground`).
struct UpgradeBody {
    selection: crate::scroll::ScrollPersistence,
    supported: Vec<mod_api::ItemStack>,
    upgrades: Vec<String>,
}

impl WindowBody for UpgradeBody {
    fn render_foreground(
        &mut self,
        draw: &mut dyn DrawContext,
        window: WindowInfo,
        _mouse: [i32; 2],
    ) {
        window.draw_title_text(draw, &Text::translate(lang::UPGRADES, Vec::new()), 5);
        // `GuiSupportedUpgrades`: one 12-pixel icon per supported upgrade from (6, 68), four
        // pixels apart, drawn left to right.
        for (index, stack) in self.supported.iter().enumerate() {
            let x = window.rect.x + 6 + index as i32 * 12;
            let y = window.rect.y + 68;
            draw.item_stack(stack, [x as f32, y as f32], 12.0);
        }
        let selected = self.selection.selected();
        if selected >= 0
            && let Some(name) = self.upgrades.get(selected as usize)
        {
            // `rightScreen.drawScaledScrollingString(guiGraphics, UPGRADE_TYPE.translate(selected),
            // rightScreen.getRelativeX() + 2, rightScreen.getRelativeY() + 2, …)` at 0.6 scale.
            text::draw_scaled_scrolling_string(
                draw,
                &Text::literal(name.clone()),
                window.rect.x + 58,
                window.rect.y + 20,
                TextAlignment::Left,
                text::TEXT_SCREEN,
                55,
                9,
                2,
                false,
                0.6,
                window.time_opened_ms,
            );
        } else {
            // `noSelection.renderWithScale(…, 56, 0.8F)` at `rightScreen.getRelativeX() + 2`.
            text::draw_scaled_scrolling_string(
                draw,
                &Text::translate(lang::UPGRADE_NO_SELECTION, Vec::new()),
                window.rect.x + 58,
                window.rect.y + 20,
                TextAlignment::Left,
                text::TEXT_SCREEN,
                56,
                9,
                0,
                false,
                0.8,
                window.time_opened_ms,
            );
        }
    }
}

/// What a robit skin window's caller supplies (`GuiRobitSkinSelectScroll`'s supplier and
/// `PacketRobitSkin`).
pub struct SkinInputs {
    /// The skins the player has unlocked, by their translation-free ids (`getUnlockedSkins`),
    /// in the order the list shows them.
    pub skins: Vec<String>,
    /// The skin the robit wears, selected when the window opens (`robit.getSkinId()`).
    pub selected: usize,
    /// The confirm button's press, told the selected skin's index; Java sends the packet only
    /// when it differs from the worn one.
    pub on_confirm: IndexPress,
}

impl Default for SkinInputs {
    fn default() -> Self {
        Self::empty()
    }
}

impl SkinInputs {
    /// One skin and no packet.
    pub fn empty() -> Self {
        Self {
            skins: Vec::new(),
            selected: 0,
            on_confirm: Box::new(|_host, _index| {}),
        }
    }
}

/// The robit skin window (`GuiRobitSkinSelect`, 168 by 190).
///
/// The list fills the window from (6, 18) to (162, 162), and the cancel and confirm buttons are
/// 60 by 20 at (23, 165) and (85, 165) (`GuiRobitSkinSelect.java:24-36`).
///
/// Java's list draws three 48-pixel skin previews per row through the picture-in-picture pass; the
/// port lists the skins' names, since a robit preview needs the engine's PiP host
/// (`docs/gaps/port-w7.md`).
pub struct RobitSkinSelect;

impl RobitSkinSelect {
    /// The spec at `(x, y)` with an empty list.
    pub fn spec(x: i32, y: i32) -> WindowSpec {
        Self::with_inputs(x, y, SkinInputs::empty())
    }

    /// The spec at `(x, y)` over the unlocked skins.
    pub fn with_inputs(x: i32, y: i32, inputs: SkinInputs) -> WindowSpec {
        let SkinInputs {
            skins,
            selected,
            mut on_confirm,
        } = inputs;
        let chosen = crate::scroll::ScrollPersistence::new();
        chosen.set_selected(selected as i32);
        let mut list = crate::scroll::lists::TextScrollList::with_persistence(
            x + 6,
            y + 18,
            156,
            144,
            chosen.clone(),
        );
        list.set_text(Some(skins));
        // `new TranslationButton(gui, relativeX + width / 2 - 61, relativeY + 165, 60, 20,
        // BUTTON_CANCEL, this::close)`.
        let cancel = crate::button::TranslationButton::translated(
            Rect::new(x + 23, y + 165, 60, 20),
            lang::BUTTON_CANCEL,
            |_host, _click| false,
        );
        // `new TranslationButton(gui, relativeX + width / 2 + 1, relativeY + 165, 60, 20,
        // BUTTON_CONFIRM, …)`, which sends `PacketRobitSkin` and closes.
        let confirm_selection = chosen.clone();
        let confirm = crate::button::TranslationButton::translated(
            Rect::new(x + 85, y + 165, 60, 20),
            lang::BUTTON_CONFIRM,
            move |host, _click| {
                let index = confirm_selection.selected();
                if index >= 0 {
                    on_confirm(host, index as usize);
                }
                true
            },
        );
        WindowSpec::new(WindowType::SkinSelect, x, y, 168, 190)
            .focus_overlay()
            .body(RobitSkinSelectBody)
            .child(Box::new(list))
            .child(Box::new(cancel))
            .child(Box::new(confirm))
    }
}

struct RobitSkinSelectBody;

impl WindowBody for RobitSkinSelectBody {
    fn render_foreground(
        &mut self,
        draw: &mut dyn DrawContext,
        window: WindowInfo,
        _mouse: [i32; 2],
    ) {
        window.draw_title_text(
            draw,
            &Text::translate(lang::ROBIT_SKIN_SELECT, Vec::new()),
            7,
        );
    }
}

/// The colour a colour window starts from and edits (Java's `hue`, `saturation`, `value` and
/// `alpha` fields).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorState {
    /// The hue, `0..360`.
    pub hue: f64,
    /// The saturation, `0..1`.
    pub saturation: f64,
    /// The brightness, `0..1`.
    pub value: f64,
    /// The alpha, `0..1`; 1 when the window does not handle it.
    pub alpha: f64,
    /// Whether the window shows and edits alpha (`handlesAlpha`).
    pub handles_alpha: bool,
}

impl ColorState {
    /// The state `color` reads as (`setFromColor`).
    pub fn from_color(color: mekanism_helpers::color::Color, handles_alpha: bool) -> Self {
        let hsv = color.hsv_array();
        Self {
            hue: hsv[0],
            saturation: hsv[1],
            value: hsv[2],
            alpha: if handles_alpha {
                color.af() as f64
            } else {
                1.0
            },
            handles_alpha,
        }
    }

    /// The colour the state names (`getColor`).
    pub fn color(self) -> mekanism_helpers::color::Color {
        let color = mekanism_helpers::color::Color::hsv(self.hue, self.saturation, self.value);
        if self.handles_alpha {
            color.alpha(self.alpha)
        } else {
            color
        }
    }

    /// The colour as the callback carries it: ARGB with alpha, RGB without (`colorAsInt`).
    pub fn packed(self) -> i32 {
        if self.handles_alpha {
            self.color().argb()
        } else {
            self.color().rgb()
        }
    }

    /// The field's text: `r,g,b[,a]` (`updateTextFromColor`).
    pub fn text(self) -> String {
        let color = self.color();
        let mut text = format!("{},{},{}", color.r(), color.g(), color.b());
        if self.handles_alpha {
            text.push(',');
            text.push_str(&color.a().to_string());
        }
        text
    }

    /// Reads `r,g,b[,a]` back (`updateColorFromText`); a malformed or out-of-range text leaves the
    /// state alone, as Java's does.
    pub fn set_from_text(&mut self, text: &str) {
        let parts: Vec<&str> = text.split(',').collect();
        let expected = if self.handles_alpha { 4 } else { 3 };
        if parts.len() != expected {
            return;
        }
        let Ok(values) = parts
            .iter()
            .map(|part| part.parse::<i32>())
            .collect::<Result<Vec<_>, _>>()
        else {
            return;
        };
        if values.iter().any(|value| !(0..=0xFF).contains(value)) {
            return;
        }
        let alpha = if self.handles_alpha { values[3] } else { 0xFF };
        let color = mekanism_helpers::color::Color::rgbai(values[0], values[1], values[2], alpha);
        *self = Self::from_color(color, self.handles_alpha);
    }
}

/// A shared colour state: the window's four pickers and its body all read and write it.
pub type ColorCell = std::sync::Arc<std::sync::Mutex<ColorState>>;

/// One of the colour window's pickers: a rectangle that reads colours from and writes them to the
/// shared state (`GuiColorWindow.GuiPicker`).
struct Picker {
    state: ElementState,
    shared: ColorCell,
    consumer: std::sync::Arc<std::sync::Mutex<ColorConsumer>>,
    kind: PickerKind,
    drawing: PickerDraw,
}

/// Which value a picker edits (`GuiShadePicker`, `GuiHuePicker`, `GuiAlphaPicker`, `GuiColorView`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PickerKind {
    /// The colour itself, drawn flat and reading only (`GuiColorView`).
    View,
    /// Saturation across and value down (`GuiShadePicker`).
    Shade,
    /// The hue across (`GuiHuePicker`).
    Hue,
    /// The alpha across (`GuiAlphaPicker`).
    Alpha,
}

/// Whether a picker's selector is drawn (`shade`, `hue` and `alpha` draw one; the view does not).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PickerDraw {
    Selector,
    Plain,
}

impl Picker {
    fn new(
        shared: ColorCell,
        consumer: std::sync::Arc<std::sync::Mutex<ColorConsumer>>,
        kind: PickerKind,
        drawing: PickerDraw,
        rect: Rect,
    ) -> Self {
        Self {
            state: ElementState::new(rect),
            shared,
            consumer,
            kind,
            drawing,
        }
    }

    fn state_of(&self) -> ColorState {
        match self.shared.lock() {
            Ok(state) => *state,
            Err(poisoned) => *poisoned.into_inner(),
        }
    }

    /// `set(mouseX, mouseY)`: the value the picked point names.
    fn set(&self, mouse: [i32; 2]) {
        let rect = self.rect();
        let mut state = match self.shared.lock() {
            Ok(state) => state,
            Err(poisoned) => poisoned.into_inner(),
        };
        match self.kind {
            PickerKind::Shade => {
                let saturation = ((mouse[0] - rect.x) as f64 / rect.width as f64).clamp(0.0, 1.0);
                let value = 1.0 - ((mouse[1] - rect.y) as f64 / rect.height as f64).clamp(0.0, 1.0);
                state.saturation = saturation;
                state.value = value;
            }
            PickerKind::Hue => {
                let hue = ((mouse[0] - rect.x) as f64 / rect.width as f64).clamp(0.0, 1.0);
                state.hue = hue * 360.0;
            }
            PickerKind::Alpha => {
                let alpha = ((mouse[0] - rect.x) as f64 / rect.width as f64).clamp(0.0, 1.0);
                state.alpha = alpha;
            }
            PickerKind::View => {}
        }
        let packed = state.packed();
        drop(state);
        report(&self.consumer, packed);
    }
}

/// The hue and alpha pickers' selector sprite (`GuiColorWindow.HUE_PICKER`, `slider/color_picker`).
pub const HUE_PICKER: &str = "mekanism:slider/color_picker";
/// The alpha shades' transparency grid (`GuiColorWindow.TRANSPARENCY_GRID`).
pub const TRANSPARENCY_GRID: &str = "mekanism:transparency_grid";
/// How many tiles a shade picker divides into each way (`GuiColorWindow.S_TILES`, `V_TILES`).
const SHADE_TILES: i32 = 10;

impl Element for Picker {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "color_picker"
    }

    /// The gradient, the selected point's mark and the hovered colour's hex
    /// (`GuiShadePicker.renderBackgroundOverlay`, `GuiColorView.drawBackground`).
    fn render_background_overlay(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.rect();
        let state = self.state_of();
        let (x, y, width, height) = (
            rect.x as f32,
            rect.y as f32,
            rect.width as f32,
            rect.height as f32,
        );
        match self.kind {
            PickerKind::View => {
                if state.handles_alpha {
                    ctx.draw
                        .sprite_whole(TRANSPARENCY_GRID, [x, y, width, height], None);
                }
                ctx.draw
                    .fill([x, y, width, height], state.color().argb() as u32);
            }
            PickerKind::Shade => {
                // `drawTiledGradient`: `S_TILES` by `V_TILES` tiles of bilinear corner colours. A
                // one-pixel-wide column is the same ramp inside Java's tiles, with the corner
                // colours exactly where Java puts them.
                let columns = rect.width.max(1);
                for column in 0..columns {
                    let saturation = column as f64 / columns as f64;
                    let top = mekanism_helpers::color::Color::hsv(state.hue, saturation, 1.0);
                    let bottom = mekanism_helpers::color::Color::hsv(state.hue, saturation, 0.0);
                    ctx.draw.fill_gradient(
                        [x + column as f32, y, 1.0, height],
                        top.argb() as u32,
                        bottom.argb() as u32,
                    );
                }
                let _ = SHADE_TILES;
                // The selection: a 5 by 5 outline with the opaque colour filled in.
                let pos_x = rect.x + (state.saturation * width as f64).round() as i32 - 2;
                let pos_y = rect.y + ((1.0 - state.value) * height as f64).round() as i32 - 2;
                ctx.draw
                    .fill([pos_x as f32, pos_y as f32, 5.0, 5.0], 0xFFFF_FFFF);
                ctx.draw.fill(
                    [pos_x as f32 + 1.0, pos_y as f32 + 1.0, 3.0, 3.0],
                    (state.packed() | 0xFF00_0000u32 as i32) as u32,
                );
            }
            PickerKind::Hue => {
                // `drawColorBar`: one column per pixel, `Color.hsv(360 * i / width, 1, 1)`.
                for column in 0..rect.width.max(1) {
                    let hue = 360.0 * (column as f64 / rect.width.max(1) as f64);
                    let color = mekanism_helpers::color::Color::hsv(hue, 1.0, 1.0);
                    ctx.draw
                        .fill([x + column as f32, y, 1.0, height], color.argb() as u32);
                }
                let pos_x = ((state.hue / 360.0) * (width as f64 - 3.0)).round() as i32;
                ctx.draw.sprite_whole(
                    HUE_PICKER,
                    [x - 2.0 + pos_x as f32, y - 2.0, 7.0, 12.0],
                    None,
                );
                let color = mekanism_helpers::color::Color::hsv(state.hue, 1.0, 1.0);
                ctx.draw
                    .fill([x + pos_x as f32, y, 3.0, 8.0], color.argb() as u32);
            }
            PickerKind::Alpha => {
                if state.handles_alpha {
                    ctx.draw
                        .sprite_whole(TRANSPARENCY_GRID, [x, y, width, height], None);
                }
                // `drawAlphaBar`: one column per pixel, `ARGB.color(i / width, rgb)`.
                let rgb = state.color().rgb() as u32 & 0x00FF_FFFF;
                let columns = rect.width.max(1);
                for column in 0..columns {
                    let alpha = (column as f64 / columns as f64 * 255.0).floor() as u32;
                    ctx.draw
                        .fill([x + column as f32, y, 1.0, height], (alpha << 24) | rgb);
                }
                let pos_x = (state.alpha * (width as f64 - 3.0)).round() as i32;
                ctx.draw.sprite_whole(
                    HUE_PICKER,
                    [x - 2.0 + pos_x as f32, y - 2.0, 7.0, 12.0],
                    None,
                );
                ctx.draw
                    .sprite_whole(TRANSPARENCY_GRID, [x + pos_x as f32, y, 3.0, 8.0], None);
                ctx.draw
                    .fill([x + pos_x as f32, y, 3.0, 8.0], state.color().argb() as u32);
            }
        }
        if self.drawing == PickerDraw::Plain {
            return;
        }
        if self.kind == PickerKind::View {
            // `GuiColorView.updateTooltip`: the hex of the colour it shows.
            let hex = if state.handles_alpha {
                mekanism_util::text::text_utils::hex(false, 4, state.packed() as u32 as u64)
            } else {
                mekanism_util::text::text_utils::hex(false, 3, state.packed() as u32 as u64)
            };
            self.state.tooltip = Some(crate::geometry::Tooltip::line(Text::translate(
                lang::GENERIC_HEX,
                vec![Text::literal(hex)],
            )));
        }
    }

    /// `GuiPicker.onClick`: the picked value, then a drag.
    fn on_click(&mut self, _ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        self.set([click.x, click.y]);
        self.set_dragging(true);
    }

    fn mouse_dragged(&mut self, ctx: &mut InputCtx<'_>, drag: &crate::element::DragEvent) -> bool {
        let handled = self.dispatch_drag_children(ctx, drag);
        if self.is_dragging() {
            self.set([drag.x, drag.y]);
        }
        handled
    }
}

/// What a colour window's caller supplies (`GuiColorWindow`'s constructor): the colour it starts
/// from and the consumer every change reports to.
pub struct ColorInputs {
    /// The colour the pickers start on (`initialColor`).
    pub initial: mekanism_helpers::color::Color,
    /// What a change of colour reports, ARGB or RGB (`callback.accept(colorAsInt())`): a picker
    /// reports as it moves, the field as it parses, and the confirm button and the close once more.
    pub on_confirm: ColorConsumer,
    /// What an armour preview would show (`armorPreview`); the port draws no entity preview.
    pub has_armor_preview: bool,
}

impl Default for ColorInputs {
    fn default() -> Self {
        Self {
            initial: mekanism_helpers::color::Color::rgbai(255, 255, 255, 255),
            on_confirm: Box::new(|_color| {}),
            has_armor_preview: false,
        }
    }
}

/// The colour window (`GuiColorWindow`, `158` by `140`, or wider with alpha or an armour preview).
///
/// It is `InteractionStrategy.NONE`: nothing behind it reacts while it is open. The colour view is
/// a 39-pixel box at (7, 18) over a holder, the shade picker 100 by 80 at (51, 18), the hue bar
/// 144 by 8 at (7, 104) and — with alpha — the alpha bar at (7, 116); the field and the confirm
/// button sit at the window's bottom (`GuiColorWindow.java:76-104`).
pub struct ColorWindow;

impl ColorWindow {
    /// The window's size: `(158 + 26 if it handles alpha + 83 with an armour preview) by (140 +
    /// 12 if it handles alpha)` (`GuiColorWindow.java:66`).
    pub const fn size(handles_alpha: bool, has_armor_preview: bool) -> (i32, i32) {
        let width =
            (if handles_alpha { 184 } else { 158 }) + (if has_armor_preview { 83 } else { 0 });
        let height = if handles_alpha { 152 } else { 140 };
        (width, height)
    }

    /// The spec at `(x, y)` from white, reporting the edited colour to `consumer`
    /// (`GuiColorWindow(gui, x, y, handlesAlpha, initialColor, callback)`).
    pub fn spec(
        x: i32,
        y: i32,
        handles_alpha: bool,
        has_armor_preview: bool,
        consumer: ColorConsumer,
    ) -> WindowSpec {
        Self::with_inputs(
            x,
            y,
            handles_alpha,
            ColorInputs {
                has_armor_preview,
                on_confirm: consumer,
                ..ColorInputs::default()
            },
        )
    }

    /// The spec at `(x, y)` over the colour it edits.
    pub fn with_inputs(x: i32, y: i32, handles_alpha: bool, inputs: ColorInputs) -> WindowSpec {
        let ColorInputs {
            initial,
            on_confirm,
            has_armor_preview,
        } = inputs;
        // Every picker and the field report through the same closure, as `GuiColorPickerSlot`
        // hands its window one `IntConsumer` (`GuiColorPickerSlot.java:52-54`).
        let consumer: std::sync::Arc<std::sync::Mutex<ColorConsumer>> =
            std::sync::Arc::new(std::sync::Mutex::new(on_confirm));
        let (width, height) = Self::size(handles_alpha, has_armor_preview);
        let state: ColorCell = std::sync::Arc::new(std::sync::Mutex::new(ColorState::from_color(
            initial,
            handles_alpha,
        )));
        let extra_width = if handles_alpha { 26 } else { 0 };
        let extra_shade_width = if handles_alpha { 20 } else { 0 };
        let extra_view_width = extra_width - extra_shade_width;
        let mut spec = WindowSpec::new(WindowType::Color, x, y, width, height)
            .interaction(InteractionStrategy::None)
            .body(ColorWindowBody {
                state: std::sync::Arc::clone(&state),
                consumer: std::sync::Arc::clone(&consumer),
                handles_alpha,
            });
        // `new GuiElementHolder(gui, relativeX + 6, relativeY + 17, 41 + extraViewWidth, 82)` and
        // `new GuiColorView(gui, relativeX + 7, relativeY + 18, 39 + extraViewWidth, 80)`.
        spec = spec
            .child(Box::new(crate::widgets::ElementHolder::new(
                x + 6,
                y + 17,
                41 + extra_view_width,
                82,
            )))
            .child(Box::new(Picker::new(
                std::sync::Arc::clone(&state),
                std::sync::Arc::clone(&consumer),
                PickerKind::View,
                PickerDraw::Plain,
                Rect::new(x + 7, y + 18, 39 + extra_view_width, 80),
            )));
        // The shade picker's holder and the picker itself.
        spec = spec
            .child(Box::new(crate::widgets::ElementHolder::new(
                x + 50 + extra_view_width,
                y + 17,
                102 + extra_shade_width,
                82,
            )))
            .child(Box::new(Picker::new(
                std::sync::Arc::clone(&state),
                std::sync::Arc::clone(&consumer),
                PickerKind::Shade,
                PickerDraw::Selector,
                Rect::new(
                    x + 51 + extra_view_width,
                    y + 18,
                    100 + extra_shade_width,
                    80,
                ),
            )));
        // The hue bar's holder and the bar.
        spec = spec
            .child(Box::new(crate::widgets::ElementHolder::new(
                x + 6,
                y + 103,
                146 + extra_width,
                10,
            )))
            .child(Box::new(Picker::new(
                std::sync::Arc::clone(&state),
                std::sync::Arc::clone(&consumer),
                PickerKind::Hue,
                PickerDraw::Selector,
                Rect::new(x + 7, y + 104, 144 + extra_width, 8),
            )));
        // The alpha bar, only in a window that handles alpha.
        if handles_alpha {
            spec = spec
                .child(Box::new(crate::widgets::ElementHolder::new(
                    x + 6,
                    y + 115,
                    146 + extra_width,
                    10,
                )))
                .child(Box::new(Picker::new(
                    std::sync::Arc::clone(&state),
                    std::sync::Arc::clone(&consumer),
                    PickerKind::Alpha,
                    PickerDraw::Selector,
                    Rect::new(x + 7, y + 116, 144 + extra_width, 8),
                )));
        }
        // `new GuiTextField(gui, this, relativeX + 30 + textOffset, relativeY + height - 20,
        // 63 + extraWidth - textOffset, 12)`, validated to digits and commas and fed back into the
        // colour as it is typed.
        let text_offset = if handles_alpha { 6 } else { 0 };
        let mut field = crate::text_field::GuiTextField::new(Rect::new(
            x + 30 + text_offset,
            y + height - 20,
            63 + extra_width - text_offset,
            12,
        ));
        let initial_text = ColorState::from_color(initial, handles_alpha).text();
        field.set_text(&initial_text);
        field.set_input_validator(|c| c.is_ascii_digit() || c == ',');
        field.set_max_length(if handles_alpha { 15 } else { 11 });
        field.set_paste_transformer(|text| text.replace(' ', ""));
        let typed_state = std::sync::Arc::clone(&state);
        let typed_consumer = std::sync::Arc::clone(&consumer);
        field.set_responder(move |value| {
            let packed = match typed_state.lock() {
                Ok(mut state) => {
                    state.set_from_text(value);
                    state.packed()
                }
                Err(poisoned) => {
                    let mut state = poisoned.into_inner();
                    state.set_from_text(value);
                    state.packed()
                }
            };
            report(&typed_consumer, packed);
        });
        spec = spec.child(Box::new(field));
        // `new TranslationButton(gui, relativeX + 98 + extraWidth, relativeY + height - 21, 54,
        // 14, BUTTON_CONFIRM, …)`, which hands the colour to the callback and closes.
        let confirm_state = std::sync::Arc::clone(&state);
        let confirm_consumer = std::sync::Arc::clone(&consumer);
        spec.child(Box::new(crate::button::TranslationButton::translated(
            Rect::new(x + 98 + extra_width, y + height - 21, 54, 14),
            lang::BUTTON_CONFIRM,
            move |_host, _click| {
                let packed = match confirm_state.lock() {
                    Ok(state) => state.packed(),
                    Err(poisoned) => poisoned.into_inner().packed(),
                };
                report(&confirm_consumer, packed);
                true
            },
        )))
    }
}

/// What the colour window draws over its pickers: the title and the RGB/RGBA heading
/// (`GuiColorWindow.renderForeground`).
struct ColorWindowBody {
    state: ColorCell,
    consumer: std::sync::Arc<std::sync::Mutex<ColorConsumer>>,
    handles_alpha: bool,
}

impl WindowBody for ColorWindowBody {
    /// The window closes on the colour the pickers and the field left: it goes to the consumer once
    /// more, so a consumer that saves a setting keeps a drag's last value even when the player
    /// closes without pressing confirm (`GuiColorWindow.close`, which Java answers with
    /// `previewReset` only).
    fn on_close(&mut self, _host: &dyn ClientHost) {
        let packed = match self.state.lock() {
            Ok(state) => state.packed(),
            Err(poisoned) => poisoned.into_inner().packed(),
        };
        report(&self.consumer, packed);
    }

    fn render_foreground(
        &mut self,
        draw: &mut dyn DrawContext,
        window: WindowInfo,
        _mouse: [i32; 2],
    ) {
        window.draw_title_text(draw, &Text::translate(lang::COLOR_PICKER, Vec::new()), 6);
        // `ILangEntry entry = handlesAlpha ? MekanismLang.RGBA : MekanismLang.RGB;
        // drawScrollingString(…, 2, height - 18, TextAlignment.RIGHT, titleTextColor(),
        // textField.getRelativeX() - relativeX - 2, 2, false)`.
        let key = if self.handles_alpha {
            "gui.mekanism.rgba"
        } else {
            lang::RGB
        };
        let _ = &self.state;
        text::draw_scrolling_string(
            draw,
            &Text::translate(key, Vec::new()),
            window.rect.x + 2,
            window.rect.y + window.height() - 18,
            TextAlignment::Right,
            text::TEXT_TITLE,
            window.width() - 4,
            2,
            false,
            window.time_opened_ms,
        );
    }
}

/// `TextComponentUtil`'s on/off display (`BooleanStateDisplay.OnOff`): `gui.mekanism.on` and
/// `gui.mekanism.off`.
fn on_off(state: bool) -> Text {
    Text::translate(
        if state {
            "gui.mekanism.on"
        } else {
            "gui.mekanism.off"
        },
        Vec::new(),
    )
}

/// The eject line for the side configuration window (`MekanismLang.EJECT`/`NO_EJECT`).
fn eject_text(ejection: Option<bool>) -> Text {
    match ejection {
        Some(state) => Text::translate("gui.mekanism.eject", vec![on_off(state)]),
        None => Text::translate("configuration.mekanism.no_eject", Vec::new()),
    }
}

/// The language key of a transmission type (`TransmissionType.getTranslationKey`).
pub fn transmission_key(transmission: mekanism_components::TransmissionType) -> &'static str {
    match transmission {
        mekanism_components::TransmissionType::Energy => lang::TRANSMISSION_TYPE_ENERGY,
        mekanism_components::TransmissionType::Fluid => lang::TRANSMISSION_TYPE_FLUID,
        mekanism_components::TransmissionType::Chemical => lang::TRANSMISSION_TYPE_CHEMICALS,
        mekanism_components::TransmissionType::Item => lang::TRANSMISSION_TYPE_ITEM,
        mekanism_components::TransmissionType::Heat => lang::TRANSMISSION_TYPE_HEAT,
    }
}

#[cfg(test)]
mod body_tests {
    use super::*;
    use crate::element::LEFT_BUTTON;
    use crate::screen::ElementScreen;
    use mekanism_menus::selected_window::SelectedWindowData;
    use mod_api::testing::FakeHost;
    use std::sync::{Arc, Mutex};

    fn rects(spec: &WindowSpec) -> Vec<Rect> {
        spec.children
            .iter()
            .map(|child| Element::rect(child.as_ref()))
            .collect()
    }

    #[test]
    fn an_upgrade_window_puts_its_list_screen_bars_button_and_slots_where_mekanism_does() {
        // `GuiUpgradeWindow.java:46`: 198 wide, `76 + Math.max(18, 12 * rows)` high — 112 with the
        // common three rows.
        let spec = UpgradeWindow::with_inputs(0, 0, 3, UpgradeInputs::empty());
        assert_eq!((spec.width, spec.height), (198, 112));
        assert_eq!(UpgradeWindow::height(0), 94);
        assert_eq!(UpgradeWindow::height(12), 220);
        let rects = rects(&spec);
        // `new GuiUpgradeScrollList(gui, relativeX + 6, relativeY + 18, 50, …)`.
        assert_eq!(rects[0], Rect::new(6, 18, 50, 50));
        // `new GuiInnerScreen(gui, scrollList.getRelativeRight(), relativeY + 18, 59, 50)`.
        assert_eq!(rects[1], Rect::new(56, 18, 59, 50));
        // `new GuiProgress(…, INSTALLING, gui, rightScreen.getRelativeRight() + 3,
        // relativeY + 37)`, 10 by 14.
        assert_eq!(rects[2], Rect::new(118, 37, 10, 14));
        // `new GuiProgress(…, UNINSTALLING, …)` at y 58, 12 by 12.
        assert_eq!(rects[3], Rect::new(118, 58, 12, 12));
        // `new DigitalButton(gui, scrollList.getRelativeRight() + 1, relativeY + 54, 56, 12, …)`.
        assert_eq!(rects[4], Rect::new(57, 54, 56, 12));
        // The upgrade slot and the output slot, `GuiVirtualSlot` at (58, 18) and (58, 72).
        assert_eq!(rects[5], Rect::new(58, 18, 18, 18));
        assert_eq!(rects[6], Rect::new(58, 72, 18, 18));
    }

    #[test]
    fn a_crafting_window_is_124_by_80_with_nine_eighteen_pixel_slots() {
        // `GuiCraftingWindow.java:39`: `relativeX + 8 + column * 18, relativeY + 18 + row * 18` for
        // the nine grid slots; `:43`: `relativeX + 70, relativeY + 38` for the right arrow, whose
        // sprite is 22 by 15 (`GuiTexturedElement.java:33`), and whose element kind is
        // `TexturedElement::element_type`'s `"textured"`; `:44`: `relativeX + 100, relativeY + 36`
        // for the output slot; `:46`: `relativeX + width - 20, relativeY + height - 20`, 14 square,
        // for the clear button. Nothing is offset: the window's children are laid out from its own
        // corner, as `GuiElement`'s relative coordinates are.
        let spec = CraftingWindow::with_inputs(1, 0, 0, CraftingInputs::empty());
        assert_eq!((spec.width, spec.height), (124, 80));
        let children: Vec<(&'static str, Rect)> = spec
            .children
            .iter()
            .map(|child| (child.element_type(), Element::rect(child.as_ref())))
            .collect();
        let mut expected = Vec::new();
        for row in 0..3 {
            for column in 0..3 {
                expected.push((
                    "virtual_slot",
                    Rect::new(8 + column * 18, 18 + row * 18, 18, 18),
                ));
            }
        }
        expected.push(("textured", Rect::new(70, 38, 22, 15)));
        expected.push(("virtual_slot", Rect::new(100, 36, 18, 18)));
        expected.push(("image_button", Rect::new(104, 60, 14, 14)));
        assert_eq!(children, expected);
        // The window's identity is the crafting index the menu keys it by.
        assert_eq!(spec.data, SelectedWindowData::new(WindowType::Crafting, 1));
    }

    #[test]
    fn a_side_configuration_window_tabs_each_transmission_and_rings_the_middle_with_sides() {
        // `GuiSideConfiguration.java:76-113`: the first four transmissions hang off the left edge
        // at `-26`, every 28 pixels from y 2, the fifth off the right edge at the window's width;
        // the eject screen is at (38, 25), the eject button at (136, 6), the clear/increment pair
        // at (136, 95), and the six side buttons at their ring.
        let transmissions = vec![
            mekanism_components::TransmissionType::Item,
            mekanism_components::TransmissionType::Energy,
            mekanism_components::TransmissionType::Chemical,
            mekanism_components::TransmissionType::Fluid,
            mekanism_components::TransmissionType::Heat,
        ];
        let sides = SIDE_BUTTON_PLACES
            .iter()
            .map(|(side, _, _)| SideButton {
                side: *side,
                data_type: crate::element::shared(|| None),
                color: crate::element::shared(|| None),
                other_block: None,
                press: Box::new(|_host, _side, _click| true),
            })
            .collect();
        let inputs = SideConfigInputs {
            transmissions,
            ejection: Some(true),
            sides,
            ..SideConfigInputs::empty(mekanism_components::TransmissionType::Item)
        };
        let spec = SideConfigurationWindow::with_inputs(
            0,
            0,
            mekanism_components::TransmissionType::Item,
            Some(true),
            inputs,
        );
        assert_eq!((spec.width, spec.height), (156, 135));
        assert_eq!(spec.title_pad_end, 18);
        let side_rects = rects(&spec);
        assert_eq!(side_rects[0], Rect::new(38, 25, 80, 12));
        for index in 0..4 {
            assert_eq!(
                side_rects[1 + index],
                Rect::new(-26, 2 + 28 * index as i32, 26, 18)
            );
        }
        assert_eq!(side_rects[5], Rect::new(156, 2, 26, 18));
        assert_eq!(side_rects[6], Rect::new(136, 6, 14, 14));
        assert_eq!(side_rects[7], Rect::new(136, 95, 14, 14));
        // The six sides, in `addSideDataButton`'s order, are 22-pixel swatches.
        let places = [92, 46, 69, 92, 69, 69];
        let xs = [67, 67, 67, 44, 44, 90];
        for index in 0..6 {
            assert_eq!(
                side_rects[8 + index],
                Rect::new(xs[index], places[index], 22, 22),
                "side {index}"
            );
        }
        // With no transmission list the window still has the screen, its one tab and the two
        // buttons.
        let bare = SideConfigurationWindow::spec(
            0,
            0,
            mekanism_components::TransmissionType::Energy,
            None,
        );
        assert_eq!(rects(&bare).len(), 4);
    }

    #[test]
    fn a_transporter_configuration_window_places_its_slot_swatch_and_sides() {
        // `GuiTransporterConfig.java:33-55`: strict-input screen at (38, 15), slot at (111, 48),
        // exclamation button at (136, 6), colour swatch at (112, 49), and the six input sides.
        let spec =
            TransporterConfigWindow::with_inputs(0, 0, true, TransporterConfigInputs::empty(true));
        assert_eq!((spec.width, spec.height), (156, 119));
        let rects = rects(&spec);
        assert_eq!(rects[0], Rect::new(38, 15, 80, 12));
        assert_eq!(rects[1], Rect::new(111, 48, 18, 18));
        assert_eq!(rects[2], Rect::new(136, 6, 14, 14));
        assert_eq!(rects[3], Rect::new(112, 49, 16, 16));
    }

    #[test]
    fn the_helmet_options_place_three_swatches_two_sliders_and_the_compass() {
        // `GuiMekaSuitHelmetOptions.java:17-45`.
        let spec = MekaSuitHelmetOptions::with_inputs(0, 0, 0.5, 50, HelmetOptionsInputs::empty());
        assert_eq!((spec.width, spec.height), (140, 140));
        let rects = rects(&spec);
        assert_eq!(rects[0], Rect::new(12, 32, 18, 18));
        assert_eq!(rects[1], Rect::new(61, 32, 18, 18));
        assert_eq!(rects[2], Rect::new(110, 32, 18, 18));
        assert_eq!(rects[3], Rect::new(10, 62, 120, 12));
        assert_eq!(rects[4], Rect::new(10, 87, 120, 12));
        // `GuiScreenSwitch(gui, relativeX + 7, relativeY + 112, 126, …)` is 22 high.
        assert_eq!(rects[5], Rect::new(7, 112, 126, 22));
    }

    #[test]
    fn the_colour_window_widens_for_alpha_and_places_its_pickers() {
        // `GuiColorWindow.java:66-104`, without alpha: a 39-wide view at (7, 18), a 100 by 80
        // shade picker at (51, 18), a 144 by 8 hue bar at (7, 104) and the field at the bottom.
        let plain = ColorWindow::with_inputs(0, 0, false, ColorInputs::default());
        assert_eq!((plain.width, plain.height), (158, 140));
        let plain_rects = rects(&plain);
        assert_eq!(plain_rects[1], Rect::new(7, 18, 39, 80));
        assert_eq!(plain_rects[3], Rect::new(51, 18, 100, 80));
        assert_eq!(plain_rects[5], Rect::new(7, 104, 144, 8));
        // `extraWidth = 26`, `extraViewWidth = 6`: every part widens, and alpha adds a bar.
        let alpha = ColorWindow::with_inputs(0, 0, true, ColorInputs::default());
        assert_eq!((alpha.width, alpha.height), (184, 152));
        let alpha_rects = rects(&alpha);
        assert_eq!(alpha_rects[1], Rect::new(7, 18, 45, 80));
        assert_eq!(alpha_rects[3], Rect::new(57, 18, 120, 80));
        assert_eq!(alpha_rects[5], Rect::new(7, 104, 170, 8));
        assert_eq!(alpha_rects[7], Rect::new(7, 116, 170, 8));
        assert_eq!(ColorWindow::size(false, true), (241, 140));
    }

    #[test]
    fn a_colour_window_reports_the_colour_every_picker_lands_on() {
        // `GuiColorPickerSlot.java:52-54` hands the window one `IntConsumer`, which
        // `GuiColorWindow`'s pickers report through as they move (`set` -> `updateTextFromColor` /
        // `updateArmorPreview`) and which the confirm button reports `colorAsInt()` from.
        let seen: Arc<Mutex<Vec<i32>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let mut spec = ColorWindow::spec(
            0,
            0,
            true,
            false,
            Box::new(move |packed| {
                sink.lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(packed);
            }),
        );
        let host = &mut FakeHost::new();
        let mut screen = ElementScreen::new(crate::screen::ScreenFrame::new(
            125, 37, 176, 166, 427, 240, 1_000,
        ));
        // The shade picker is the window's fourth child at (57, 18), 120 by 80 with alpha.
        let shade = Element::rect(spec.children[3].as_ref());
        assert_eq!(shade, Rect::new(57, 18, 120, 80));
        let click =
            crate::element::ClickEvent::at_panel(shade.right() - 1, shade.y + 1, LEFT_BUTTON);
        let mut ctx = crate::element::InputCtx {
            host,
            screen: &mut screen,
            mouse: [click.x, click.y],
            window_hovering: None,
            window_scope: None,
        };
        Element::on_click(spec.children[3].as_mut(), &mut ctx, &click);
        // `GuiShadePicker.set`: saturation `(mouseX - getX()) / width`, value `1 - (mouseY - getY())
        // / height`, with the hue the window opened on (`GuiColorWindow.setColor` of white).
        let saturation = (shade.width - 1) as f64 / shade.width as f64;
        let value = 1.0 - 1.0 / shade.height as f64;
        let expected = mekanism_helpers::color::Color::hsv(0.0, saturation, value).argb();
        assert_eq!(*seen.lock().unwrap(), vec![expected]);
        // The confirm button is the last child; it reports the colour the window holds.
        let confirm = Element::rect(spec.children[9].as_ref());
        assert_eq!(confirm, Rect::new(124, 131, 54, 14));
        let click = crate::element::ClickEvent::at_panel(
            confirm.x + confirm.width / 2,
            confirm.y + confirm.height / 2,
            LEFT_BUTTON,
        );
        let mut ctx = crate::element::InputCtx {
            host,
            screen: &mut screen,
            mouse: [click.x, click.y],
            window_hovering: None,
            window_scope: None,
        };
        Element::on_click(spec.children[9].as_mut(), &mut ctx, &click);
        assert_eq!(*seen.lock().unwrap(), vec![expected, expected]);
    }

    #[test]
    fn moving_the_hue_bar_reports_the_colour_java_computes() {
        // `GuiHuePicker.set` (`GuiColorWindow.java:368-372`): `val = (mouseX - getX()) / width`,
        // `hue = clamp(val, 0, 1) * 360`, then `updateTextFromColor` and `updateArmorPreview` — the
        // window's `updatePreviewColor` (`:70-76`), which is the consumer `GuiColorPickerSlot` hands
        // it. The bar is 144 wide at (7, 104) in a window without alpha.
        let seen: Arc<Mutex<Vec<i32>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let mut spec = ColorWindow::with_inputs(
            0,
            0,
            false,
            ColorInputs {
                // Pure red: hue 0, saturation 1, value 1, so only the hue can move the answer.
                initial: mekanism_helpers::color::Color::hsv(0.0, 1.0, 1.0),
                on_confirm: Box::new(move |packed| {
                    sink.lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .push(packed);
                }),
                has_armor_preview: false,
            },
        );
        let hue = Element::rect(spec.children[5].as_ref());
        assert_eq!(hue, Rect::new(7, 104, 144, 8));
        let host = &mut FakeHost::new();
        let mut screen = ElementScreen::new(crate::screen::ScreenFrame::new(
            125, 37, 176, 166, 427, 240, 1_000,
        ));
        // A quarter along the bar is `clamp(36 / 144) * 360` = 90 degrees.
        let click = crate::element::ClickEvent::at_panel(hue.x + 36, hue.y + 2, LEFT_BUTTON);
        let mut ctx = crate::element::InputCtx {
            host,
            screen: &mut screen,
            mouse: [click.x, click.y],
            window_hovering: None,
            window_scope: None,
        };
        Element::on_click(spec.children[5].as_mut(), &mut ctx, &click);
        let expected = mekanism_helpers::color::Color::hsv(90.0, 1.0, 1.0).rgb();
        assert_eq!(*seen.lock().unwrap(), vec![expected]);
    }

    #[test]
    fn a_colour_state_reads_and_writes_the_field_text() {
        // `GuiColorWindow.updateTextFromColor`/`updateColorFromText`: `r,g,b[,a]`, each byte
        // checked, and a malformed text leaves the colour alone.
        let mut state =
            ColorState::from_color(mekanism_helpers::color::Color::rgbai(10, 20, 30, 40), true);
        assert_eq!(state.text(), "10,20,30,40");
        state.set_from_text("200,100,50,25");
        assert_eq!(state.text(), "200,100,50,25");
        // A byte out of range, a missing part and a non-number are all ignored.
        state.set_from_text("300,0,0,255");
        assert_eq!(state.text(), "200,100,50,25");
        state.set_from_text("1,2,3");
        assert_eq!(state.text(), "200,100,50,25");
        state.set_from_text("a,b,c,d");
        assert_eq!(state.text(), "200,100,50,25");
        // Without alpha the field has three parts and the packed colour has no alpha channel.
        let mut opaque =
            ColorState::from_color(mekanism_helpers::color::Color::rgbai(1, 2, 3, 255), false);
        assert_eq!(opaque.text(), "1,2,3");
        opaque.set_from_text("4,5,6,7");
        assert_eq!(opaque.text(), "1,2,3");
        assert_eq!(opaque.packed() >> 24, 0);
    }

    #[test]
    fn a_window_selection_is_the_data_the_menu_reads_back() {
        // `SelectedWindowData` is what `PacketWindowSelect` carries and the menu keys its window
        // by, so a window's spec must name itself exactly: a crafting window its index, a filter
        // chooser the unspecified window Java passes (`new SelectedWindowData(UNSPECIFIED, 0)`).
        let crafting = CraftingWindow::with_inputs(2, 0, 0, CraftingInputs::empty());
        assert_eq!(
            crafting.data,
            SelectedWindowData::new(WindowType::Crafting, 2)
        );
        let mut windows = mekanism_menus::selected_window::SelectedWindows::new();
        assert!(windows.set_client(Some(crafting.data)));
        assert_eq!(windows.client(), Some(crafting.data));
        let chooser = crate::window::filter::filter_select_spec(
            176,
            3,
            mekanism_menus::selected_window::WindowType::Unspecified,
        );
        assert_eq!(
            chooser.data,
            mekanism_menus::selected_window::SelectedWindowData::new(
                mekanism_menus::selected_window::WindowType::Unspecified,
                0
            )
        );
    }
}
