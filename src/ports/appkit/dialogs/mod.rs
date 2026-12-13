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

mod color;
mod file;
mod font;
mod input;
mod menu;
mod progress;

use super::in_snapshot_mode;
use super::AppKitBackend;
use crate::menu::MenuItem;
use crate::types::{Color, Font};
use std::path::PathBuf;

pub(super) fn open_file(backend: &AppKitBackend, title: &str, filter: &str) -> Option<PathBuf> {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: open file dialog skipped");
        return None;
    }
    file::open(backend, title, filter)
}

pub(super) fn save_file(backend: &AppKitBackend, title: &str, filter: &str) -> Option<PathBuf> {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: save file dialog skipped");
        return None;
    }
    file::save(backend, title, filter)
}

pub(super) fn pick_directory(backend: &AppKitBackend, title: &str) -> Option<PathBuf> {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: directory dialog skipped");
        return None;
    }
    file::pick_directory(backend, title)
}

pub(super) fn set_clipboard_text(text: &str) {
    file::set_clipboard_text(text);
}

pub(super) fn get_clipboard_text() -> Option<String> {
    file::get_clipboard_text()
}

pub(super) fn show_context_menu(backend: &AppKitBackend, items: &[MenuItem]) -> Option<usize> {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: context menu skipped");
        return None;
    }
    menu::show(backend, items)
}

pub(super) fn color_dialog(backend: &AppKitBackend, initial: Color) -> Option<Color> {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: colour dialog skipped");
        return None;
    }
    color::pick(backend, initial)
}

pub(super) fn font_dialog(backend: &AppKitBackend, initial: Font) -> Option<Font> {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: font dialog skipped");
        return None;
    }
    font::pick(backend, initial)
}

pub(super) fn input_text(
    backend: &AppKitBackend,
    title: &str,
    label: &str,
    initial: &str,
    password: bool,
) -> Option<String> {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: text input skipped");
        return None;
    }
    input::text(backend, title, label, initial, password)
}

pub(super) fn input_int(
    backend: &AppKitBackend,
    title: &str,
    label: &str,
    initial: i64,
    min: i64,
    max: i64,
    step: i64,
) -> Option<i64> {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: integer input skipped");
        return None;
    }
    input::int(backend, title, label, initial, min, max, step)
}

pub(super) fn input_double(
    backend: &AppKitBackend,
    title: &str,
    label: &str,
    initial: f64,
    min: f64,
    max: f64,
    decimals: i32,
) -> Option<f64> {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: number input skipped");
        return None;
    }
    input::double(backend, title, label, initial, min, max, decimals)
}

pub(super) fn input_item(
    backend: &AppKitBackend,
    title: &str,
    label: &str,
    items: &[String],
    current: usize,
    editable: bool,
) -> Option<usize> {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: item input skipped");
        return None;
    }
    input::item(backend, title, label, items, current, editable)
}

pub(super) fn progress_open(
    backend: &AppKitBackend,
    title: &str,
    label: &str,
    min: i64,
    max: i64,
    cancelable: bool,
) -> u64 {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: progress dialog skipped");
        return 0;
    }
    progress::open(backend, title, label, min, max, cancelable)
}

pub(super) fn progress_set_value(id: u64, value: i64, label: &str) {
    progress::set_value(id, value, label);
}

pub(super) fn progress_cancelled(id: u64) -> bool {
    progress::cancelled(id)
}

pub(super) fn progress_close(id: u64) -> bool {
    progress::close(id)
}

pub(super) fn close_progress_dialogs() {
    progress::close_all();
}
