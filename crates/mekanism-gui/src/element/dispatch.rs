// Ported from Mekanism (https://github.com/mekanism/Mekanism), MIT, Copyright (c) 2017-2025 Aidan C. Brady.

//! The input events elements take, as vanilla's `MouseButtonEvent`, `KeyEvent` and
//! `CharacterEvent` carry them (`GuiElement.java:433-475`), with the pointer already in panel
//! coordinates.

use crate::element::{LEFT_BUTTON, RIGHT_BUTTON};
use crate::screen::ScreenFrame;

/// GLFW's shift modifier bit (`InputConstants.MOD_SHIFT`).
pub const MOD_SHIFT: u32 = 1;
/// A pointer press or release (`MouseButtonEvent`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClickEvent {
    /// The pointer's x in panel coordinates.
    pub x: i32,
    /// The pointer's y in panel coordinates.
    pub y: i32,
    /// The GLFW button index: 0 left, 1 right, 2 middle.
    pub button: i32,
    /// GLFW's modifier bits.
    pub modifiers: u32,
    /// Whether vanilla counted this as a double click (250 ms, same screen, same button).
    pub double_click: bool,
}

impl ClickEvent {
    /// A press at `absolute` on `frame`, in panel coordinates.
    pub fn new(
        frame: ScreenFrame,
        absolute: [i32; 2],
        button: i32,
        modifiers: u32,
        double_click: bool,
    ) -> Self {
        let [x, y] = frame.to_panel(absolute);
        Self {
            x,
            y,
            button,
            modifiers,
            double_click,
        }
    }

    /// A press at `(x, y)` already in panel coordinates.
    pub const fn at_panel(x: i32, y: i32, button: i32) -> Self {
        Self {
            x,
            y,
            button,
            modifiers: 0,
            double_click: false,
        }
    }

    /// Whether Shift is held (`hasShiftDown`).
    pub const fn has_shift_down(&self) -> bool {
        self.modifiers & MOD_SHIFT != 0
    }

    /// Whether this is the left button (`InputConstants.MOUSE_BUTTON_LEFT`).
    pub const fn is_left(&self) -> bool {
        self.button == LEFT_BUTTON
    }

    /// Whether this is the right button (`InputConstants.MOUSE_BUTTON_RIGHT`).
    pub const fn is_right(&self) -> bool {
        self.button == RIGHT_BUTTON
    }

    /// Whether this is one of the two buttons Mekanism's tabs act on
    /// (`isValidClickButton`).
    pub const fn is_left_or_right(&self) -> bool {
        self.is_left() || self.is_right()
    }
}

/// Pointer motion while a button is held (`MouseButtonEvent` plus vanilla's deltas).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragEvent {
    /// The pointer's x in panel coordinates.
    pub x: i32,
    /// The pointer's y in panel coordinates.
    pub y: i32,
    /// The GLFW button index held.
    pub button: i32,
    /// How far the pointer moved since the last event, in GUI pixels.
    pub delta: [f64; 2],
    /// GLFW's modifier bits.
    pub modifiers: u32,
}

impl DragEvent {
    /// A drag at `absolute` on `frame`, in panel coordinates.
    pub fn new(
        frame: ScreenFrame,
        absolute: [i32; 2],
        button: i32,
        delta: [f64; 2],
        modifiers: u32,
    ) -> Self {
        let [x, y] = frame.to_panel(absolute);
        Self {
            x,
            y,
            button,
            delta,
            modifiers,
        }
    }
}

/// A wheel scroll (`mouseScrolled`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollEvent {
    /// The pointer's x in panel coordinates.
    pub x: i32,
    /// The pointer's y in panel coordinates.
    pub y: i32,
    /// Horizontal and vertical notches (`scrollX`, `scrollY`).
    pub scroll: [f64; 2],
    /// GLFW's modifier bits.
    pub modifiers: u32,
}

impl ScrollEvent {
    /// A scroll at `absolute` on `frame`, in panel coordinates.
    pub fn new(frame: ScreenFrame, absolute: [i32; 2], scroll: [f64; 2], modifiers: u32) -> Self {
        let [x, y] = frame.to_panel(absolute);
        Self {
            x,
            y,
            scroll,
            modifiers,
        }
    }
}

/// A key press (`KeyEvent`), with vanilla's key name (`key.keyboard.escape`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent<'a> {
    /// The key's vanilla name.
    pub key: &'a str,
    /// Whether this is the keyboard's auto-repeat.
    pub repeat: bool,
    /// GLFW's modifier bits.
    pub modifiers: u32,
}

impl<'a> KeyEvent<'a> {
    /// A press of `key` with no modifiers.
    pub const fn new(key: &'a str) -> Self {
        Self {
            key,
            repeat: false,
            modifiers: 0,
        }
    }

    /// Whether this is Escape (`event.isEscape()`), which closes an unpinned window.
    pub fn is_escape(&self) -> bool {
        self.key == crate::element::ESCAPE_KEY
    }
}

/// A typed character (`CharacterEvent`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CharEvent {
    /// The character.
    pub character: char,
    /// GLFW's modifier bits.
    pub modifiers: u32,
}

impl CharEvent {
    /// A typed `character` with no modifiers.
    pub const fn new(character: char) -> Self {
        Self {
            character,
            modifiers: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Rect;
    use crate::screen::ScreenFrame;

    fn frame() -> ScreenFrame {
        ScreenFrame {
            left: 100,
            top: 40,
            image_width: 176,
            image_height: 166,
            gui_width: 640,
            gui_height: 480,
            time_opened_ms: 0,
        }
    }

    #[test]
    fn a_press_is_stored_relative_to_the_panel() {
        let click = ClickEvent::new(frame(), [110, 45], LEFT_BUTTON, MOD_SHIFT, true);
        assert_eq!((click.x, click.y), (10, 5));
        assert!(click.has_shift_down());
        assert!(click.is_left());
        assert!(click.double_click);
        assert_eq!(
            frame().to_panel([100 + 176, 40 + 166]),
            [176, 166],
            "the panel's far corner is not clamped"
        );
        let _ = Rect::default();
    }

    #[test]
    fn escape_is_the_vanilla_key_name() {
        assert!(KeyEvent::new("key.keyboard.escape").is_escape());
        assert!(!KeyEvent::new("key.keyboard.e").is_escape());
    }
}
