// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The buttons a machine's own screen adds: the chemical tank's dump mode and the side
//! configuration's colour swatch with the block that faces it (`GuiGasMode`, `SideDataButton`).
//!
//! Both read the machine's state through a supplier the screen owns. The dump mode asks the server
//! to step it through [`crate::packets::send_gui_interaction`]; the side swatch's press goes
//! through the closures the screen passes, because package C5's `MekClickType` is not public
//! outside its crate yet (`docs/gaps/port-d3.md`).

use super::{BasicColorButton, MekanismImageButton};
use crate::element::{ClickEvent, DrawCtx, Element, ElementState, InputCtx};
use crate::geometry::{Rect, TextAlignment};
use crate::packets;
use crate::text;
use mekanism_api::RelativeSide;
use mekanism_api::lang::MekanismLang;
use mekanism_api::text::{EnumColor, HasTranslationKey, LangEntry, TextArg};
use mekanism_components::side_config::DataType;
use mekanism_util::chemical::DumpMode;
use mod_api::{BlockPos, ClientHost, ItemStack, Text};
use std::sync::Arc;

/// The idle sprite (`GuiGasMode.IDLE`).
pub const GAS_MODE_IDLE: &str = "mekanism:chemical_mode/idle";
/// The "dump excess" sprite (`GuiGasMode.EXCESS`).
pub const GAS_MODE_DUMP_EXCESS: &str = "mekanism:chemical_mode/dump_excess";
/// The "dump" sprite (`GuiGasMode.DUMP`).
pub const GAS_MODE_DUMP: &str = "mekanism:chemical_mode/dump";
/// The button's size (`GuiGasMode`'s 10 pixels).
pub const GAS_MODE_SIZE: i32 = 10;
/// The width of the label beside the button (`GuiGasMode`'s 69).
pub const GAS_MODE_LABEL_WIDTH: i32 = 69;

/// The text a dump mode shows beside its button (`GasMode.getTextComponent`).
pub const fn gas_mode_text(mode: DumpMode) -> MekanismLang {
    match mode {
        DumpMode::Idle => MekanismLang::Idle,
        DumpMode::DumpingExcess => MekanismLang::DumpingExcess,
        DumpMode::Dumping => MekanismLang::Dumping,
    }
}

/// `GuiGasMode`: the chemical tank's dump mode, a 10 by 10 button whose sprite follows the mode
/// and whose label sits 69 pixels on the side the window says (`GuiGasMode.java`).
///
/// A press asks the server to step the mode: `GuiInteraction.GAS_MODE_BUTTON` with the tank's
/// index as its argument.
pub struct GuiGasMode {
    button: MekanismImageButton,
    text_side: TextAlignment,
    mode: Arc<dyn Fn() -> DumpMode + Send + Sync>,
}

impl GuiGasMode {
    /// A dump-mode button at `(x, y)` for `pos`' tank `tank`, with its label on the left when
    /// `left` (`GuiGasMode(gui, x, y, left, gasModeSupplier, pos, tank)`).
    pub fn new(
        x: i32,
        y: i32,
        left: bool,
        mode: impl Fn() -> DumpMode + Send + Sync + 'static,
        pos: BlockPos,
        tank: i32,
    ) -> Self {
        Self::with_tooltips(x, y, left, mode, pos, tank, None, None)
    }

    /// The same, with the two tooltips the machine's screen builds (`GuiGasMode`'s
    /// nine-argument constructor): one while dumping excess, one while dumping.
    #[allow(clippy::too_many_arguments)]
    pub fn with_tooltips(
        x: i32,
        y: i32,
        left: bool,
        mode: impl Fn() -> DumpMode + Send + Sync + 'static,
        pos: BlockPos,
        tank: i32,
        dump_excess: Option<Text>,
        dump: Option<Text>,
    ) -> Self {
        let mode: Arc<dyn Fn() -> DumpMode + Send + Sync> = Arc::new(mode);
        let sprite_mode = Arc::clone(&mode);
        let button = MekanismImageButton::new(
            Rect::new(x, y, GAS_MODE_SIZE, GAS_MODE_SIZE),
            Box::new(move || match sprite_mode() {
                DumpMode::DumpingExcess => GAS_MODE_DUMP_EXCESS,
                DumpMode::Dumping => GAS_MODE_DUMP,
                DumpMode::Idle => GAS_MODE_IDLE,
            }),
            move |host, _click| {
                packets::send_gui_interaction(
                    host,
                    pos,
                    mekanism_network::to_server::gui::GuiInteraction::GasModeButton,
                    tank,
                )
            },
            None,
        );
        let tooltip_mode = Arc::clone(&mode);
        let button = button.map_base(|base| {
            base.set_tooltip_source(Box::new(move || {
                let text = match tooltip_mode() {
                    DumpMode::Idle => return None,
                    DumpMode::DumpingExcess => dump_excess.clone(),
                    DumpMode::Dumping => dump.clone(),
                };
                text.map(crate::geometry::Tooltip::line)
            }))
        });
        Self {
            button,
            text_side: if left {
                TextAlignment::Right
            } else {
                TextAlignment::Left
            },
            mode,
        }
    }

    /// The button this one holds.
    pub const fn base(&self) -> &MekanismImageButton {
        &self.button
    }

    /// The mode drawn this frame.
    pub fn mode(&self) -> DumpMode {
        (self.mode)()
    }

    /// The sprite for the current mode (`getResource`).
    pub fn sprite(&self) -> &'static str {
        match self.mode() {
            DumpMode::DumpingExcess => GAS_MODE_DUMP_EXCESS,
            DumpMode::Dumping => GAS_MODE_DUMP,
            DumpMode::Idle => GAS_MODE_IDLE,
        }
    }
}

impl Element for GuiGasMode {
    fn state(&self) -> &ElementState {
        Element::state(&self.button)
    }

    fn state_mut(&mut self) -> &mut ElementState {
        Element::state_mut(&mut self.button)
    }

    fn element_type(&self) -> &'static str {
        "gas_mode_button"
    }

    fn message(&self) -> Option<Text> {
        Element::message(&self.button)
    }

    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        Element::is_valid_click_button(&self.button, click)
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        Element::on_click(&mut self.button, ctx, click);
    }

    fn key_pressed(
        &mut self,
        ctx: &mut InputCtx<'_>,
        key: &str,
        repeat: bool,
        modifiers: u32,
    ) -> bool {
        Element::key_pressed(&mut self.button, ctx, key, repeat, modifiers)
    }

    fn tick(&mut self) {
        Element::tick(&mut self.button);
    }

    /// The mode's sprite under the mode's name, which sits 69 pixels to the left of the button or
    /// from its right edge (`GuiGasMode.renderForeground`).
    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.button.base().button_rect();
        ctx.draw.sprite_whole(self.sprite(), rect.to_f32(), None);
        let start = if self.text_side == TextAlignment::Right {
            -GAS_MODE_LABEL_WIDTH
        } else {
            rect.width
        };
        text::draw_scrolling_string(
            ctx.draw,
            &gas_mode_text(self.mode()).translate(),
            rect.x + start,
            rect.y + 1,
            self.text_side,
            text::TEXT_TITLE,
            GAS_MODE_LABEL_WIDTH,
            2,
            false,
            ctx.frame.time_opened_ms,
        );
    }

    fn update_tooltip(&mut self, mouse: [i32; 2]) {
        Element::update_tooltip(&mut self.button, mouse);
    }
}

/// The block facing a side, as a side swatch draws and names it (`otherBlockItem` and its hover
/// name).
#[derive(Clone, Debug)]
pub struct FacingBlock {
    /// The stack the block's clone form makes (`getCloneItemStack`).
    pub stack: ItemStack,
    /// Its hover name, resolved by the screen that read the world (`getHoverName`).
    pub name: Text,
}

/// `SideDataButton`: a 22 by 22 swatch for one side of a side configuration, showing the block
/// that faces it, with a tooltip naming the side, its data type and that block
/// (`SideDataButton.java`).
///
/// The block facing the side is read once when the window opens, as Java's constructor does; the
/// screen passes it in, because reading the world is the screen's (package D4's) and not an
/// element's.
pub struct SideDataButton {
    button: BasicColorButton,
    slot_pos: RelativeSide,
    data_type: super::SharedSource<Option<DataType>>,
    display_data_type: bool,
    other_block: Option<FacingBlock>,
}

impl SideDataButton {
    /// The swatch's size (`SideDataButton`'s 22).
    pub const SIZE: i32 = 22;

    /// A side swatch at `(x, y)` (`new SideDataButton(gui, x, y, slotPos, dataTypeSupplier,
    /// colorSupplier, tile, packetCreator, displayDataType)`).
    ///
    /// The arguments are Java's constructor's, one for one.
    #[allow(clippy::too_many_arguments)]
    ///
    /// `other_block` is the block on that side, `None` when the side is air or its world is not
    /// loaded. A left click is told whether Shift was held, a right click is not, matching
    /// `MekClickType.left(event.hasShiftDown())` and `MekClickType.RIGHT`.
    pub fn new(
        x: i32,
        y: i32,
        slot_pos: RelativeSide,
        data_type: super::SharedSource<Option<DataType>>,
        color: super::SharedSource<Option<EnumColor>>,
        other_block: Option<FacingBlock>,
        on_left: impl FnMut(&mut dyn ClientHost, bool) -> bool + Send + 'static,
        on_right: impl FnMut(&mut dyn ClientHost) -> bool + Send + 'static,
    ) -> Self {
        let data_type_for_color = data_type.clone();
        let mut on_left = on_left;
        let mut on_right = on_right;
        let button = BasicColorButton::new(
            x,
            y,
            Self::SIZE,
            super::shared(move || {
                if data_type_for_color().is_some() {
                    color()
                } else {
                    None
                }
            }),
            move |host, click| on_left(host, click.has_shift_down()),
            Some(Box::new(move |host, _click| on_right(host))),
        );
        Self {
            button,
            slot_pos,
            data_type,
            display_data_type: false,
            other_block,
        }
    }

    /// The same swatch, showing the data type's own colour in its tooltip instead of the colour
    /// swatch's (`displayDataType`).
    pub fn showing_data_type(mut self) -> Self {
        self.display_data_type = true;
        self
    }

    /// The button this one holds.
    pub const fn base(&self) -> &BasicColorButton {
        &self.button
    }

    /// The side this swatch configures.
    pub const fn side(&self) -> RelativeSide {
        self.slot_pos
    }

    /// The data type shown, `None` while the side accepts nothing (`getDataType`).
    pub fn data_type(&self) -> Option<DataType> {
        (self.data_type)()
    }

    /// The block facing the side, if there is one.
    pub const fn other_block(&self) -> Option<&FacingBlock> {
        self.other_block.as_ref()
    }

    /// The tooltip lines for the current state, empty when the side accepts nothing
    /// (`updateTooltip`). Java rebuilds the list and compares it before setting the tooltip; the
    /// element framework rebuilds a dynamic tooltip every frame anyway.
    pub fn tooltip_lines(&self) -> Vec<Text> {
        let Some(data_type) = self.data_type() else {
            return Vec::new();
        };
        let mut lines = vec![self.slot_pos.lang_entry().translate()];
        lines.push(if self.display_data_type {
            // `TextComponentUtil.build(dataType.getColor(), dataType)`: the name in its colour.
            mekanism_api::text::build(&[
                TextArg::EnumColor(data_type.color()),
                TextArg::from(data_type.translated_name()),
            ])
        } else {
            match self.button.color() {
                Some(color) => color.colored_name(),
                None => MekanismLang::None.translate(),
            }
        });
        if let Some(block) = &self.other_block {
            lines.push(block.name.clone());
        }
        lines
    }
}

impl Element for SideDataButton {
    fn state(&self) -> &ElementState {
        Element::state(&self.button)
    }

    fn state_mut(&mut self) -> &mut ElementState {
        Element::state_mut(&mut self.button)
    }

    fn element_type(&self) -> &'static str {
        "side_data_button"
    }

    fn message(&self) -> Option<Text> {
        Element::message(&self.button)
    }

    fn is_valid_click_button(&self, click: &ClickEvent) -> bool {
        Element::is_valid_click_button(&self.button, click)
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, click: &ClickEvent) {
        Element::on_click(&mut self.button, ctx, click);
    }

    fn key_pressed(
        &mut self,
        ctx: &mut InputCtx<'_>,
        key: &str,
        repeat: bool,
        modifiers: u32,
    ) -> bool {
        Element::key_pressed(&mut self.button, ctx, key, repeat, modifiers)
    }

    fn tick(&mut self) {
        Element::tick(&mut self.button);
    }

    /// The block that faces the side, over the tinted swatch (`SideDataButton.drawBackground`).
    fn render_foreground(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.button.base().button_rect();
        if let Some(block) = &self.other_block {
            let at = [rect.x as f32 + 3.0, rect.y as f32 + 3.0];
            ctx.draw.gui_draw_item_with(&block.stack, at, None);
        }
    }

    fn update_tooltip(&mut self, mouse: [i32; 2]) {
        let lines = self.tooltip_lines();
        Element::state_mut(&mut self.button).tooltip =
            (!lines.is_empty()).then(|| crate::geometry::Tooltip::new(lines));
        Element::update_tooltip(&mut self.button, mouse);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dump_mode_names_its_own_language_key() {
        // `GasMode.getTextComponent()`: `chemical_mode.mekanism.idle` and its two siblings.
        use mekanism_api::text::HasTranslationKey;
        assert_eq!(
            gas_mode_text(DumpMode::Idle).translation_key(),
            "chemical_mode.mekanism.idle"
        );
        assert_eq!(
            gas_mode_text(DumpMode::DumpingExcess).translation_key(),
            "chemical_mode.mekanism.dumping_excess"
        );
        assert_eq!(
            gas_mode_text(DumpMode::Dumping).translation_key(),
            "chemical_mode.mekanism.dumping"
        );
        // The data types' keys come from `DataType`'s own `MekanismLang` entry
        // (`DataType.java:22-31`, `getTranslationKey`).
        assert_eq!(
            DataType::Input1.translation_key(),
            "side_data.mekanism.input_1"
        );
        assert_eq!(
            DataType::Energy.translation_key(),
            "side_data.mekanism.energy"
        );
    }
}
