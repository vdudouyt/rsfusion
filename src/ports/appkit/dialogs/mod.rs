//! Native convenience dialogs for the AppKit port.
//!
//! AppKit has a direct equivalent for the file panels and the text/number/item
//! prompts; those use the framework control as-is. Its colour and font
//! choosers (`NSColorPanel`, `NSFontPanel`/`NSFontManager`) are shared,
//! application-wide, non-modal windows, while the [`Services`] contract is a
//! modal call that returns the chosen value. Those two are therefore adapted
//! into a modal `NSAlert` with an accessory view — see [`color`] and [`font`]
//! for the exact deviations.
//!
//! Every dialog returns immediately in snapshot mode. The screenshot harness
//! never dismisses a modal loop, so showing one would hang the capture.

mod file;
mod menu;

use super::in_snapshot_mode;
use super::AppKitBackend;
use crate::menu::MenuItem;
use std::path::PathBuf;

pub(super) fn open_file(backend: &AppKitBackend, title: &str, filter: &str) -> Option<PathBuf> {
    if in_snapshot_mode() {
        eprintln!("widgetlab: snapshot: open file dialog skipped");
        return None;
    }
    file::open(backend, title, filter)
}

pub(super) fn save_file(backend: &AppKitBackend, title: &str, filter: &str) -> Option<PathBuf> {
    if in_snapshot_mode() {
        eprintln!("widgetlab: snapshot: save file dialog skipped");
        return None;
    }
    file::save(backend, title, filter)
}

pub(super) fn pick_directory(backend: &AppKitBackend, title: &str) -> Option<PathBuf> {
    if in_snapshot_mode() {
        eprintln!("widgetlab: snapshot: directory dialog skipped");
        return None;
    }
    file::pick_directory(backend, title)
}

pub(super) fn set_clipboard_text(text: &str) {
    file::set_clipboard_text(text);
}

pub(super) fn show_context_menu(backend: &AppKitBackend, items: &[MenuItem]) -> Option<usize> {
    if in_snapshot_mode() {
        eprintln!("widgetlab: snapshot: context menu skipped");
        return None;
    }
    menu::show(backend, items)
}
