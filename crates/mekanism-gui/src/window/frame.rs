// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The close and pin buttons of a window's frame (`GuiCloseButton`, `GuiPinButton`).
//!
//! They live here because the frame needs them: package D3's `GuiCloseButton` and `GuiPinButton`
//! are the same two elements with their language entries, and should reuse this one. The close
//! button is an 8x8 image button at `(relativeX + 6, relativeY + 6)` showing
//! `mekanism:button/close`; the pin button is 16x8 at `(relativeX + 16, relativeY + 6)` showing
//! `mekanism:button/unpinned` or `mekanism:button/pinned` (`GuiPinButton.java:9-18`).

use super::WindowRequest;
use crate::element::{ClickEvent, DrawCtx, Element, ElementState, InputCtx};
use crate::geometry::{Rect, Tooltip};
use crate::lang;
use mod_api::Text;

/// What a frame button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowButtonAction {
    /// Close the window the button is in (`window::close`).
    Close,
    /// Flip the window's pin (`window::togglePinned`).
    Pin,
}

/// A window frame button.
pub struct WindowButton {
    state: ElementState,
    action: WindowButtonAction,
}

impl WindowButton {
    /// A close button at `rect`.
    pub fn close(rect: Rect) -> Self {
        Self {
            state: ElementState::new(rect),
            action: WindowButtonAction::Close,
        }
    }

    /// A pin button at `rect`.
    pub fn pin(rect: Rect) -> Self {
        Self {
            state: ElementState::new(rect),
            action: WindowButtonAction::Pin,
        }
    }

    /// What the button does.
    pub const fn action(&self) -> WindowButtonAction {
        self.action
    }

    /// The sprite for this button in this frame: the pin's two states are `pinned` and
    /// `unpinned`; the close button has one.
    fn sprite(&self, pinned: bool) -> &'static str {
        match self.action {
            WindowButtonAction::Close => "mekanism:button/close",
            WindowButtonAction::Pin => {
                if pinned {
                    "mekanism:button/pinned"
                } else {
                    "mekanism:button/unpinned"
                }
            }
        }
    }
}

impl Element for WindowButton {
    fn state(&self) -> &ElementState {
        &self.state
    }

    fn state_mut(&mut self) -> &mut ElementState {
        &mut self.state
    }

    fn element_type(&self) -> &'static str {
        match self.action {
            WindowButtonAction::Close => "close_button",
            WindowButtonAction::Pin => "pin_button",
        }
    }

    fn render_widget(&mut self, ctx: &mut DrawCtx<'_>) {
        let rect = self.state.rect;
        ctx.draw.sprite_whole(
            self.sprite(ctx.window_pinned),
            [
                rect.x as f32,
                rect.y as f32,
                rect.width as f32,
                rect.height as f32,
            ],
            None,
        );
    }

    fn on_click(&mut self, ctx: &mut InputCtx<'_>, _click: &ClickEvent) {
        let Some(scope) = ctx.window_scope else {
            return;
        };
        ctx.screen.request(match self.action {
            WindowButtonAction::Close => WindowRequest::Close(scope),
            WindowButtonAction::Pin => WindowRequest::TogglePin(scope),
        });
    }

    /// The frame button's tooltip: `gui.mekanism.close` for the close button, and
    /// `gui.mekanism.unpin` or `gui.mekanism.pin` for the pin button depending on the window's
    /// state (`GuiCloseButton`'s and `GuiPinButton`'s `setTooltip`).
    fn render_tooltip(&mut self, ctx: &mut DrawCtx<'_>) {
        if !self.state.visible || !self.hit_test_panel(ctx.mouse) {
            return;
        }
        let key = match self.action {
            WindowButtonAction::Close => lang::CLOSE,
            WindowButtonAction::Pin => {
                if ctx.window_pinned {
                    lang::UNPIN
                } else {
                    lang::PIN
                }
            }
        };
        let rect = self.state.rect;
        let tooltip = Tooltip::line(Text::translate(key, Vec::new()));
        if let Err(error) = ctx
            .draw
            .gui_tooltip(&tooltip.lines, [rect.x as f32, rect.y as f32])
        {
            log::error!("mekanism: could not draw window button tooltip: {error:?}");
        }
    }
}
