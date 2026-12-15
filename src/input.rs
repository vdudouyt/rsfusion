//! Platform-neutral keyboard, text-input and pointer events for self-drawn
//! widgets.
//!
//! The ports translate their native event streams into these types. Printable
//! text deliberately arrives after the OS keyboard layout, dead-key handling and
//! input method (IME) have run, so a widget never has to reimplement platform
//! input rules.

use crate::shortcut::Key;

/// Keyboard modifiers carried by an [`InputEvent`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputModifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}

/// A key press translated from a native key event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    /// The logical key. Printable keys carry the character produced by the
    /// active keyboard layout when the port can provide one.
    pub key: Key,
    pub modifiers: InputModifiers,
    /// Text produced by this key press. This may contain more than one
    /// character on platforms that deliver composed text with a key event.
    pub text: String,
    pub repeat: bool,
}

impl KeyEvent {
    pub fn new(key: Key) -> Self {
        Self {
            key,
            modifiers: InputModifiers::default(),
            text: String::new(),
            repeat: false,
        }
    }

    pub fn with_modifiers(mut self, modifiers: InputModifiers) -> Self {
        self.modifiers = modifiers;
        self
    }

    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    Other,
}

/// Events delivered to a focused [`SelfDrawn`](crate::canvas::SelfDrawn) widget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputEvent {
    /// A key press. Widgets in a modal editor can use `key` for commands and
    /// `text` for printable insertion.
    Key(KeyEvent),
    /// Text committed by the platform input method or composed from a layout.
    Text(String),
    /// In-progress IME composition text. An empty string clears the preedit.
    Preedit { text: String, cursor: Option<usize> },
    /// Keyboard focus gained or lost.
    Focus(bool),
    MouseDown { x: i32, y: i32, button: MouseButton },
    MouseUp { x: i32, y: i32, button: MouseButton },
    MouseMove { x: i32, y: i32 },
    MouseEnter,
    MouseLeave,
    /// Wheel movement in notches. Positive `delta_y` scrolls up.
    Wheel { x: i32, y: i32, delta_x: i32, delta_y: i32 },
}
