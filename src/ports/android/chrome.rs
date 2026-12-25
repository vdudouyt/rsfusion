//! Window chrome helpers for the Android port: portable shortcut parsing and
//! wire encodings shared with the Java key-interception tables.
//!
//! Android has no application menu bar or system tray, so those declarations
//! are documented no-ops like iOS. The main window owns one native
//! `android.widget.Toolbar`; toolbar item shortcuts are parsed here into the
//! same portable `(Key, Modifiers)` pair used by window and widget shortcuts.

use crate::shortcut::{Key, Modifiers};

/// Canonical key token sent to Java key matching. Named keys use the same
/// spelling as the Java Android key map; character keys send their character
/// (ASCII letters are compared case-insensitively on both sides).
pub(super) fn key_wire(key: Key) -> String {
    match key {
        Key::Char(c) => c.to_string(),
        Key::Delete => "Delete".to_string(),
        Key::Escape => "Escape".to_string(),
        Key::Enter => "Enter".to_string(),
        Key::Tab => "Tab".to_string(),
        Key::Backspace => "Backspace".to_string(),
        Key::Insert => "Insert".to_string(),
        Key::Home => "Home".to_string(),
        Key::End => "End".to_string(),
        Key::PageUp => "PageUp".to_string(),
        Key::PageDown => "PageDown".to_string(),
        Key::Left => "Left".to_string(),
        Key::Right => "Right".to_string(),
        Key::Up => "Up".to_string(),
        Key::Down => "Down".to_string(),
        Key::F1 => "F1".to_string(),
        Key::F2 => "F2".to_string(),
        Key::F3 => "F3".to_string(),
        Key::F4 => "F4".to_string(),
        Key::F5 => "F5".to_string(),
        Key::F6 => "F6".to_string(),
        Key::F7 => "F7".to_string(),
        Key::F8 => "F8".to_string(),
        Key::F9 => "F9".to_string(),
        Key::F10 => "F10".to_string(),
        Key::F11 => "F11".to_string(),
        Key::F12 => "F12".to_string(),
    }
}

/// Portable modifier bits shared with `AndroidHost.java` and `bridge.rs`.
pub(super) fn mods_bits(mods: Modifiers) -> i32 {
    (if mods.ctrl { 1 } else { 0 })
        | (if mods.shift { 2 } else { 0 })
        | (if mods.alt { 4 } else { 0 })
}

/// Parse a toolbar/menu shortcut spelling using the shared portable parser
/// (escaped-plus handling, Shift character intent and Meta/Cmd aliases).
pub(super) fn parse_shortcut_spec(text: &str) -> Option<(Key, Modifiers)> {
    crate::shortcut::parse_spec(text)
}

/// One toolbar item shortcut bound to a `MenuAction` on the main view root.
#[derive(Clone, Debug)]
pub(super) struct ToolbarShortcut {
    pub key: Key,
    pub mods: Modifiers,
    pub action: String,
}
