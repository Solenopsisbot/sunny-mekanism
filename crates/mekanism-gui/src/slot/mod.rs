// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The GUI slots (`client/gui/element/slot`, 591 Java lines): the 18 by 18 slot art a machine's
//! screen draws where its menu has a slot, the overlay and warning art on top of it, the ghost
//! stack a recipe book shows in it, and the slots that only exist inside a popup window.
//!
//! | Mekanism | Here |
//! |---|---|
//! | `SlotType` | [`SlotType`]: the nine slot sprites, and the mapping from a side configuration's `DataType` |
//! | `GuiSlot` | [`GuiSlot`]: the slot art, its overlay, warning, validity or stored stack, its hover fill and its press |
//! | `GuiVirtualSlot` | [`window_slot::GuiVirtualSlot`] |
//! | `GuiSequencedSlotDisplay` | [`display::GuiSequencedSlotDisplay`] |
//!
//! A slot is **not** active: vanilla's menu draws the stack, and Mekanism's element only draws the
//! art under and over it, which is why a slot never takes a click unless a screen gives it one
//! (`GuiSlot.click`). Its own rectangle is 18 by 18 and its press box is one pixel in on every
//! side (`borderSize`, `GuiSlot.java:269-271`).

pub mod display;
pub mod window_slot;

pub use self::display::GuiSequencedSlotDisplay;
pub use self::window_slot::{GuiVirtualSlot, VirtualSlotKey, VirtualSlotView};

use crate::element::{ClickEvent, DrawCtx, Element, ElementState, InputCtx};
use crate::geometry::{Rect, Tooltip};
use mekanism_api::SupportsColorMap;
use mekanism_api::text::{EnumColor, HasTranslationKey, LangEntry, TextArg};
use mekanism_components::side_config::DataType;
use mekanism_inventory::SlotOverlay;
use mekanism_inventory::warning::{WarningSupplier, WarningType, compound_warning};
use mod_api::{ClientHost, ItemStack, Text};

/// Receives the replacement block's item identity, without copying its count or components.
pub type BlockDrop = Box<dyn FnMut(&mut dyn ClientHost, mod_api::ItemKey) + Send>;

/// The slot art (`SlotType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SlotType {
    /// The plain slot (`NORMAL`).
    Normal,
    /// A darker slot (`DARK`).
    Dark,
    /// The energy slot (`POWER`).
    Power,
    /// An extra slot (`EXTRA`).
    Extra,
    /// An input slot (`INPUT`).
    Input,
    /// A second input slot (`INPUT_2`).
    Input2,
    /// An output slot (`OUTPUT`).
    Output,
    /// A second output slot (`OUTPUT_2`).
    Output2,
    /// The slot inside a tab's holder strip (`INNER_HOLDER_SLOT`).
    InnerHolderSlot,
}

impl SlotType {
    /// Every slot type in declaration order (`SlotType.values()`).
    pub const ALL: [Self; 9] = [
        Self::Normal,
        Self::Dark,
        Self::Power,
        Self::Extra,
        Self::Input,
        Self::Input2,
        Self::Output,
        Self::Output2,
        Self::InnerHolderSlot,
    ];

    /// A slot is 18 by 18, one pixel of border and 16 of item (`SlotType.SLOT_SIZE`).
    pub const SLOT_SIZE: i32 = 18;

    /// The sprite's name (`Mekanism.rl("slot/" + texture)`).
    pub const fn texture(self) -> &'static str {
        match self {
            Self::Normal => "mekanism:slot/normal",
            Self::Dark => "mekanism:slot/dark",
            Self::Power => "mekanism:slot/power",
            Self::Extra => "mekanism:slot/extra",
            Self::Input => "mekanism:slot/input",
            Self::Input2 => "mekanism:slot/input_2",
            Self::Output => "mekanism:slot/output",
            Self::Output2 => "mekanism:slot/output_2",
            Self::InnerHolderSlot => "mekanism:slot/inner_holder_slot",
        }
    }

    /// The art a side's data type asks for (`SlotType.get(DataType)`).
    pub const fn from_data_type(data_type: DataType) -> Self {
        match data_type {
            DataType::Input | DataType::Input1 => Self::Input,
            DataType::Input2 => Self::Input2,
            DataType::Output | DataType::Output1 => Self::Output,
            DataType::Output2 => Self::Output2,
            DataType::Energy => Self::Power,
            DataType::Extra => Self::Extra,
            DataType::None | DataType::InputOutput => Self::Normal,
        }
    }
}

/// The warning sprite a slot switches to (`GuiSlot.WARNING`).
pub const WARNING_SPRITE: &str = "mekanism:slot/warning";
/// The colour a slot refuses with (`MekanismRenderer.getColorARGB(EnumColor.DARK_RED, 0.8F)`):
/// `ARGB.color(floor(0.8 * 255) = 204, 0xC9071F)`.
pub const INVALID_SLOT_COLOR: u32 = 0xCCC9_071F;
/// The hover fill (`GuiSlot.DEFAULT_HOVER_COLOR`).
pub const DEFAULT_HOVER_COLOR: u32 = 0x80FF_FFFF;
/// The red a ghost stack is drawn over (`GuiSlot.tryDrawGhost`'s `0x30FF0000`).
pub const GHOST_RED: u32 = 0x30FF_0000;
/// The white it is drawn over after it (`0x30FFFFFF`).
pub const GHOST_WHITE: u32 = 0x30FF_FFFF;

/// The stack a slot shows without a menu behind it (`Supplier<ItemStack>`); `None` is
/// `ItemStack.EMPTY`, which this API spells as an absent stack.
pub type StackSource = Box<dyn Fn() -> Option<ItemStack> + Send>;
/// The overlay a slot switches to each frame (`Supplier<@Nullable SlotOverlay>`).
pub type OverlaySource = Box<dyn Fn() -> Option<SlotOverlay> + Send>;
/// The colour a slot's overlay is tinted with (`IntSupplier`).
pub type OverlayColorSource = Box<dyn Fn() -> u32 + Send>;
/// A slot's hover lines (`Function<GuiSlot, List<Component>>`).
pub type HoverSource = Box<dyn Fn(&GuiSlot) -> Vec<Text> + Send>;
/// The side configuration data type a slot's inventory slot belongs to, as the screen's tile
/// answers it (`ConfigInfo.getSlotInfo(type)` and `InventorySlotInfo.hasSlot`), read each frame.
///
/// `None` while the player holds no configurator, while the machine configures nothing for this
/// slot, or while the slot is not part of the item configuration: the source is the screen's,
/// because the tile, the held stack and the hovered slot all live there
/// (`GuiSlot.updateTooltip`'s configurator branch, `GuiSlot.java:293-306`).
pub type SideSource = Box<dyn Fn() -> Option<DataType> + Send>;

/// A ghost stack in a slot, from the recipe book (`GhostSlot`): the stacks to cycle, whether the
/// slot is a recipe's result, and which of them to show.
pub struct GhostData {
    /// The stacks the recipe offers.
    pub stacks: Vec<ItemStack>,
    /// Whether this is a result slot, which changes the highlight (`isResultSlot`).
    pub is_result_slot: bool,
    /// Which stack to show (`SlotSelectTime.currentIndex`).
    pub index: Box<dyn Fn() -> usize + Send>,
}

impl GhostData {
    /// The stack shown this frame (`getCurrent`: `stacks.get(index % stacks.len())`).
    pub fn current(&self) -> Option<&ItemStack> {
        if self.stacks.is_empty() {
            return None;
        }
        let index = (self.index)() % self.stacks.len();
        self.stacks.get(index)
    }
}

/// `GuiSlot`: the slot art under a menu slot, with the overlay, warning, validity or stored stack
/// drawn over it, and the ghost stack a recipe book shows (`GuiSlot.java`).
pub struct GuiSlot {
    on_block_drop: Option<BlockDrop>,
    state: ElementState,
    slot_type: Option<SlotType>,
    validity_check: Option<StackSource>,
    stored_stack: Option<StackSource>,
    overlay: Option<SlotOverlay>,
    overlay_source: Option<OverlaySource>,
    overlay_color: Option<OverlayColorSource>,
    warning: Option<WarningSupplier>,
    on_hover: Option<HoverSource>,
    /// The side a configurator would add to the tooltip (`GuiSlot`'s configurator branch).
    side: Option<SideSource>,
    on_click: Option<crate::element::SlotClick>,
    ghost: Option<GhostData>,
    render_hover: bool,
    render_above_slots: bool,
    /// Java's hack for the precision sawmill's 3 by 3 output (`GuiSlot.bigOutputIndex`).
    pub big_output_index: i32,
}

impl GuiSlot {
    /// A slot with no art at `(x, y)`, used where the menu draws everything (`new GuiSlot(gui, x,
    /// y)`).
    pub fn bare(x: i32, y: i32) -> Self {
        Self::with_size(None, x, y, SlotType::SLOT_SIZE, SlotType::SLOT_SIZE)
    }

    /// A slot of `slot_type` at `(x, y)` (`new GuiSlot(type, gui, x, y)`).
    pub fn new(slot_type: SlotType, x: i32, y: i32) -> Self {
        Self::with_size(
            Some(slot_type),
            x,
            y,
            SlotType::SLOT_SIZE,
            SlotType::SLOT_SIZE,
        )
    }

    /// A slot of `slot_type` and any size (`new GuiSlot(type, gui, x, y, width, height)`).
    pub fn with_size(slot_type: Option<SlotType>, x: i32, y: i32, width: i32, height: i32) -> Self {
        let mut state = ElementState::new(Rect::new(x, y, width, height));
        // A slot's own press is the menu's (`active = false` in both constructors).
        state.active = false;
        Self {
            state,
            slot_type,
            validity_check: None,
            stored_stack: None,
            overlay: None,
            overlay_source: None,
            overlay_color: None,
            warning: None,
            on_hover: None,
            side: None,
            on_click: None,
            on_block_drop: None,
            ghost: None,
            render_hover: false,
            render_above_slots: false,
            big_output_index: 0,
        }
    }

    /// Shows `validity_check`'s stack in the slot's refusal colour while it is not empty
    /// (`validity`).
    pub fn validity(mut self, validity_check: StackSource) -> Self {
        self.validity_check = Some(validity_check);
        self
    }

    /// `GuiSlot.setGhostHandler(IGhostBlockItemConsumer)`.
    pub fn on_block_drop(mut self, action: BlockDrop) -> Self {
        self.on_block_drop = Some(action);
        self
    }

    /// Shows `stored_stack`'s stack, for a slot the menu does not draw (`stored`).
    pub fn stored(mut self, stored_stack: StackSource) -> Self {
        self.stored_stack = Some(stored_stack);
        self
    }

    /// Registers a warning condition the slot switches its art for, combined with any earlier one
    /// (`warning`, `ISupportsWarning.compound`).
    pub fn warning(mut self, warning_type: WarningType, supplier: WarningSupplier) -> Self {
        self.add_warning(warning_type, supplier);
        self
    }

    /// Registers a warning condition in place, for a holder that proxies one onto a slot it already
    /// built (`FilterButton.warning`'s `slot.warning(type, () -> hasWarning.test(getFilter()))`).
    pub fn add_warning(&mut self, _warning_type: WarningType, supplier: WarningSupplier) {
        self.warning = Some(compound_warning(self.warning.take(), supplier));
    }

    /// The lines a hover shows, which the slot shows as its tooltip (`hover`).
    pub fn hover(mut self, on_hover: HoverSource) -> Self {
        self.on_hover = Some(on_hover);
        self
    }

    /// Tells the slot which side a configurator would configure it on (`updateTooltip`'s
    /// configurator branch): a hover with no lines of its own then names the data type and its
    /// colour, as `Input (Dark Red)`.
    pub fn side(mut self, side: SideSource) -> Self {
        self.side = Some(side);
        self
    }

    /// Makes the slot take a press, with the default volume and sound (`click`).
    pub fn click(
        mut self,
        on_click: impl FnMut(&mut dyn ClientHost, &ClickEvent, bool) -> bool + Send + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(on_click));
        self
    }

    /// Makes the slot take a press with its own sound (`click(element, volume, sound)`).
    pub fn click_with(
        mut self,
        on_click: impl FnMut(&mut dyn ClientHost, &ClickEvent, bool) -> bool + Send + 'static,
        volume: f32,
        sound: &'static str,
    ) -> Self {
        self.state.click_sound = Some(sound);
        self.state.click_volume = volume;
        self.on_click = Some(Box::new(on_click));
        self
    }

    /// Draws `overlay` over the slot art (`with(SlotOverlay)`).
    pub fn with(mut self, overlay: SlotOverlay) -> Self {
        self.overlay = Some(overlay);
        self
    }

    /// Draws the overlay `overlay_source` answers each frame (`with(Supplier)`).
    pub fn with_overlay(mut self, overlay_source: OverlaySource) -> Self {
        self.overlay_source = Some(overlay_source);
        self
    }

    /// Tints the artwork's 16 by 16 area with `color` (`overlayColor`, the slot's own fill drawn
    /// in the foreground pass).
    pub fn overlay_color(mut self, color: Option<OverlayColorSource>) -> Self {
        self.overlay_color = color;
        self
    }

    /// Draws the vanilla hover fill under a hovered stack, which a virtual slot needs because
    /// vanilla does not draw it (`setRenderHover`).
    pub fn set_render_hover(mut self, render_hover: bool) -> Self {
        self.render_hover = render_hover;
        self
    }

    /// Draws the slot art in the above-items pass, so it covers what the menu drew
    /// (`setRenderAboveSlots`).
    pub fn set_render_above_slots(mut self) -> Self {
        self.render_above_slots = true;
        self
    }

    /// The slot's art, `None` for a slot the menu draws itself.
    pub const fn slot_type(&self) -> Option<SlotType> {
        self.slot_type
    }

    /// The overlay currently drawn.
    pub const fn overlay(&self) -> Option<SlotOverlay> {
        self.overlay
    }

    /// Whether the slot's warning condition holds (`warningSupplier.getAsBoolean()`).
    pub fn has_warning(&self) -> bool {
        self.warning.as_ref().is_some_and(|warning| warning())
    }

    /// The ghost stack from a recipe book, if one is shown (`ghostRecipeData`).
    pub const fn ghost(&self) -> Option<&GhostData> {
        self.ghost.as_ref()
    }

    /// Shows `ghost` (`setGhostData`). Java takes a `SlotDisplay` and resolves it with the recipe
    /// book's context; the resolver is package E12's, so the stacks arrive ready here.
    pub fn set_ghost_data(&mut self, ghost: GhostData) {
        self.ghost = Some(ghost);
    }

    /// Stops showing the ghost stack (`clearGhostData`).
    pub fn clear_ghost_data(&mut self) {
        self.ghost = None;
    }

    /// The slot's border, one pixel (`borderSize`).
    pub const fn border_size(&self) -> i32 {
        1
    }

    /// The stack the slot shows besides the menu's own: the validity check's refusal, or the
    /// stored stack (`drawContents`).
    fn shown_stack(&self) -> Option<(ItemStack, bool)> {
        if let Some(validity) = &self.validity_check {
            return validity().map(|stack| (stack, true));
        }
        (self.stored_stack.as_ref())?().map(|stack| (stack, false))
    }

    /// Draws the slot art, its overlay and its contents (`GuiSlot.draw`).
    fn draw(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.state.rect.to_f32();
        if let Some(slot_type) = self.slot_type {
            let sprite = if self.has_warning() {
                WARNING_SPRITE
            } else {
                slot_type.texture()
            };
            ctx.draw.sprite_whole(sprite, rect, None);
        }
        if let Some(source) = &self.overlay_source {
            self.overlay = source();
        }
        if let Some(overlay) = self.overlay {
            ctx.draw.sprite_whole(overlay.texture_id(), rect, None);
        }
        self.draw_contents(ctx);
    }

    /// Draws the ghost stack, else the validity or stored stack (`drawContents`).
    fn draw_contents(&mut self, ctx: &mut DrawCtx<'_>) {
        if self.try_draw_ghost(ctx) {
            return;
        }
        let Some((stack, invalid)) = self.shown_stack() else {
            return;
        };
        let x = self.state.rect.x + 1;
        let y = self.state.rect.y + 1;
        if invalid {
            ctx.draw
                .fill([x as f32, y as f32, 16.0, 16.0], INVALID_SLOT_COLOR);
        }
        ctx.draw
            .gui_draw_item_with(&stack, [x as f32, y as f32], None);
    }

    /// Draws the recipe book's ghost stack with its highlight (`tryDrawGhost`).
    ///
    /// Returns whether it drew, which stops the normal contents being drawn.
    fn try_draw_ghost(&mut self, ctx: &mut DrawCtx<'_>) -> bool {
        let Some(ghost) = &self.ghost else {
            return false;
        };
        let Some(current) = ghost.current().cloned() else {
            return false;
        };
        let x = self.state.rect.x + 1;
        let y = self.state.rect.y + 1;
        let sawmill = ghost.is_result_slot && self.slot_type.is_none();
        let highlight = if sawmill && self.big_output_index == 1 {
            // `GuiSlot.java:192-196`: the precision sawmill's output is 3 by 3, so its highlight
            // is drawn wider than a slot.
            [x as f32 - 4.0, y as f32 - 4.0, 40.0, 24.0]
        } else {
            [x as f32, y as f32, 16.0, 16.0]
        };
        ctx.draw.fill(highlight, GHOST_RED);
        ctx.draw
            .gui_draw_item_with(&current, [x as f32, y as f32], None);
        ctx.draw.fill(highlight, GHOST_WHITE);
        true
    }
}

impl Element for GuiSlot {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        "gui_slot"
    }

    /// The slot art and its contents, before the menu's own items (`renderWidget`).
    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        if !self.render_above_slots {
            self.draw(ctx);
        }
    }

    /// The same in the background pass, for a slot that covers the menu's items
    /// (`drawBackground`).
    fn draw_background(&mut self, ctx: &mut DrawCtx<'_>) {
        if self.render_above_slots {
            self.draw(ctx);
        }
    }

    fn renders_background_above_items(&self) -> bool {
        self.render_above_slots
    }

    /// The hover fill, the overlay's own colour and the tooltip (`renderForeground`).
    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        let hovered = ctx.windows_allow() && self.hit_test_panel(ctx.mouse);
        let x = self.state.rect.x + 1;
        let y = self.state.rect.y + 1;
        if self.render_hover && hovered {
            ctx.draw
                .fill([x as f32, y as f32, 16.0, 16.0], DEFAULT_HOVER_COLOR);
        }
        if let Some(color) = &self.overlay_color {
            let color = color();
            ctx.draw.fill([x as f32, y as f32, 16.0, 16.0], color);
        }
    }

    /// The hover lines the screen supplied, plus a ghost stack's own tooltip
    /// (`updateTooltip`, `renderToolTip`).
    ///
    /// A hover with no lines of its own names the side a configurator is about to configure while
    /// the player holds one (`GuiSlot.updateTooltip`, `GuiSlot.java:287-312`).
    fn update_tooltip(&mut self, _mouse: [i32; 2]) {
        let mut lines = match &self.on_hover {
            Some(hover) => hover(self),
            None => Vec::new(),
        };
        if lines.is_empty()
            && let Some(side) = &self.side
            && let Some(data_type) = side()
        {
            let color = data_type.color();
            lines = vec![
                mekanism_api::lang::MekanismLang::GenericWithParenthesis.translate_colored_args(
                    color,
                    &[
                        TextArg::from(data_type.translated_name()),
                        TextArg::from(color.name()),
                    ],
                ),
            ];
        }
        self.state.tooltip = (!lines.is_empty()).then(|| Tooltip::new(lines));
    }

    fn accept_ghost(
        &mut self,
        host: &mut dyn ClientHost,
        [x, y]: [i32; 2],
        item: mod_api::ItemKey,
    ) -> bool {
        let rect = self.rect();
        // GuiSlot.java:91 leaves slots inactive. GhostIngredientHandler.java:85–97
        // checks visibility and the registered ghost handler for a drop.
        if x <= rect.x || y <= rect.y || x >= rect.right() - 1 || y >= rect.bottom() - 1 {
            return false;
        }
        let Some(action) = &mut self.on_block_drop else {
            return false;
        };
        if host.item_block(item).is_none() {
            return false;
        }
        action(host, item);
        let _ = host.play_local_sound(&mod_api::SoundPlay::ui(crate::element::UI_BUTTON_CLICK), 0);
        true
    }

    /// The slot's own press first, then its children, as Java's override does
    /// (`GuiSlot.mouseClicked`).
    fn mouse_clicked(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) -> bool {
        let rect = self.state.rect;
        if self.on_click.is_some()
            && self.is_valid_click_button(click)
            && click.x > rect.x
            && click.y > rect.y
            && click.x < rect.right() - 1
            && click.y < rect.bottom() - 1
            && let Some(action) = self.on_click.as_mut()
            && action(ctx.host, click, click.double_click)
        {
            self.play_click_sound(ctx);
            return true;
        }
        self.dispatch_click_children(ctx, click)
    }

    // `isActive()` treats a slot with ghost data as active; D1's hit test never consults
    // `active`, so the recipe book's stack is hoverable either way.

    /// A slot keeps its ghost stack across a screen rebuild (`hasPersistentData`).
    fn has_persistent_data(&self) -> bool {
        self.ghost.is_some()
    }
}

/// `MekanismRenderer.getColorARGB(color, alpha)`: the colour with `alpha` as its alpha
/// (`GuiSlot.INVALID_SLOT_COLOR` and the filter rows' tint).
///
/// Vanilla's `ARGB.as8BitChannel(float)` is `Mth.floor(alpha * 255.0F)` in `f32`, so 0.3 floors to
/// 76 (`0x4C`); a fully opaque or fully transparent alpha is exact.
pub fn color_with_alpha(color: EnumColor, alpha: f32) -> u32 {
    let alpha = if alpha >= 1.0 {
        0xFF
    } else if alpha <= 0.0 {
        0x00
    } else {
        (alpha * 255.0_f32).floor() as u32
    };
    (alpha << 24) | (color.packed_color() & 0x00FF_FFFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_side_configured_slot_names_its_data_type_for_a_configurator() {
        // `GuiSlot.updateTooltip` (`GuiSlot.java:287-306`): a hover with no lines of its own shows
        // `GENERIC_WITH_PARENTHESIS(type, color.getName())`, coloured by `DataType.getColor()` —
        // an item input slot is `Input (Dark Red)`, `DataType.java:25-55`.
        let expected = mekanism_api::text::build(&[
            TextArg::TextColor(EnumColor::DarkRed.text_color()),
            TextArg::Text(Box::new(Text::translate(
                "generic.mekanism.with_parenthesis",
                vec![
                    Text::translate("side_data.mekanism.input", Vec::new()),
                    Text::translate("color.mekanism.dark_red", Vec::new()),
                ],
            ))),
        ]);
        let mut slot = GuiSlot::new(SlotType::Input, 4, 8).side(Box::new(|| Some(DataType::Input)));
        slot.update_tooltip([0, 0]);
        let tooltip = slot.state().tooltip.clone().expect("a side line");
        assert_eq!(tooltip.lines, vec![expected]);
        // A slot whose machine configures nothing keeps the empty tooltip.
        let mut quiet = GuiSlot::new(SlotType::Input, 4, 8).side(Box::new(|| None));
        quiet.update_tooltip([0, 0]);
        assert!(quiet.state().tooltip.is_none());
        // The slot's own hover lines win, as Java's `list.isEmpty()` checks.
        let mut own = GuiSlot::new(SlotType::Input, 4, 8)
            .hover(Box::new(|_| vec![Text::literal("stored")]))
            .side(Box::new(|| Some(DataType::Output)));
        own.update_tooltip([0, 0]);
        assert_eq!(
            own.state().tooltip.clone().expect("the hover line").lines,
            vec![Text::literal("stored")]
        );
        // A yellow extra slot names its own data type, not the item configuration's default.
        let mut extra =
            GuiSlot::new(SlotType::Extra, 4, 8).side(Box::new(|| Some(DataType::Extra)));
        extra.update_tooltip([0, 0]);
        let line = &extra.state().tooltip.clone().expect("a side line").lines[0];
        assert_eq!(
            line.style.color.as_deref(),
            Some(EnumColor::Yellow.text_color().to_hex_string().as_str())
        );
    }

    #[test]
    fn the_slot_art_follows_the_side_data_type() {
        // `SlotType.get`: both input types show the input sprite, both outputs the output one.
        assert_eq!(SlotType::from_data_type(DataType::Input), SlotType::Input);
        assert_eq!(SlotType::from_data_type(DataType::Input1), SlotType::Input);
        assert_eq!(SlotType::from_data_type(DataType::Input2), SlotType::Input2);
        assert_eq!(SlotType::from_data_type(DataType::Output), SlotType::Output);
        assert_eq!(
            SlotType::from_data_type(DataType::Output1),
            SlotType::Output
        );
        assert_eq!(
            SlotType::from_data_type(DataType::Output2),
            SlotType::Output2
        );
        assert_eq!(SlotType::from_data_type(DataType::Energy), SlotType::Power);
        assert_eq!(SlotType::from_data_type(DataType::Extra), SlotType::Extra);
        assert_eq!(SlotType::from_data_type(DataType::None), SlotType::Normal);
        assert_eq!(
            SlotType::from_data_type(DataType::InputOutput),
            SlotType::Normal
        );
        assert_eq!(SlotType::Input.texture(), "mekanism:slot/input");
        assert_eq!(SlotType::SLOT_SIZE, 18);
    }

    #[test]
    fn a_slot_is_not_active_and_presses_one_pixel_in() {
        let slot = GuiSlot::new(SlotType::Normal, 10, 20);
        assert!(!slot.state().active, "vanilla's menu draws the stack");
        assert_eq!(slot.state().rect, Rect::new(10, 20, 18, 18));
        assert_eq!(slot.border_size(), 1);
        // The refusal colour is `EnumColor.DARK_RED` (0xC9071F) at 0.8 alpha, which is 204.
        assert_eq!(INVALID_SLOT_COLOR, 0xCCC9_071F);
        assert_eq!(
            color_with_alpha(EnumColor::DarkRed, 0.8),
            INVALID_SLOT_COLOR
        );
    }

    #[test]
    fn an_empty_ghost_list_shows_nothing_and_keeps_the_slot_persistent() {
        let mut slot = GuiSlot::new(SlotType::Normal, 0, 0);
        slot.set_ghost_data(GhostData {
            stacks: Vec::new(),
            is_result_slot: false,
            index: Box::new(|| 0),
        });
        assert!(slot.ghost().expect("ghost data").current().is_none());
        assert!(slot.has_persistent_data());
        slot.clear_ghost_data();
        assert!(slot.ghost().is_none());
        assert!(!slot.has_persistent_data());
    }
}
