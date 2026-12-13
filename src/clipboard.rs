//! Reading and writing the system clipboard.

use crate::ports::with_services;

/// Replace the clipboard's text.
pub fn set_text(text: &str) {
    with_services(|s| s.set_clipboard_text(text));
}

/// Read the clipboard's text.
///
/// Returns `None` when the clipboard is unavailable or contains no text.
pub fn get_text() -> Option<String> {
    with_services(|s| s.get_clipboard_text())
}
