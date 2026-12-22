//! Native UIKit convenience dialogs for the iOS port.
//!
//! Every synchronous Services dialog is adapted from UIKit's presentation
//! API by presenting a controller from the top-most view controller and
//! spinning the main `CFRunLoop` in short slices until the completion handler
//! writes its result. This mirrors the modal run loops of the AppKit port.
//!
//! In snapshot mode every dialog logs and returns immediately, matching the
//! AppKit harness behaviour so a capture cannot hang on an undismissed modal.

mod color;
mod common;
mod file;
mod font;
mod input;
mod menu;
mod progress;

use super::in_snapshot_mode;
use super::IosBackend;
use crate::menu::MenuItem;
use crate::ports::MsgBoxKind;
use crate::types::{Color, Font};
use std::path::PathBuf;

pub(super) fn msgbox(backend: &mut IosBackend, kind: MsgBoxKind, title: &str, msg: &str) {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: msgbox {title}: {msg}");
        return;
    }
    input::msgbox(backend, kind, title, msg);
}

pub(super) fn confirm(backend: &mut IosBackend, title: &str, msg: &str) -> bool {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: confirm {title}: {msg}");
        return false;
    }
    input::confirm(backend, title, msg)
}

pub(super) fn open_file(backend: &mut IosBackend, title: &str, filter: &str) -> Option<PathBuf> {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: open file dialog skipped");
        return None;
    }
    file::open(backend, title, filter)
}

pub(super) fn save_file(backend: &mut IosBackend, title: &str, filter: &str) -> Option<PathBuf> {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: save file dialog skipped");
        return None;
    }
    file::save(backend, title, filter)
}

pub(super) fn pick_directory(backend: &mut IosBackend, title: &str) -> Option<PathBuf> {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: directory dialog skipped");
        return None;
    }
    file::pick_directory(backend, title)
}

pub(super) fn show_context_menu(backend: &mut IosBackend, items: &[MenuItem]) -> Option<usize> {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: context menu skipped");
        return None;
    }
    menu::show(backend, items)
}

pub(super) fn color_dialog(backend: &mut IosBackend, initial: Color) -> Option<Color> {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: colour dialog skipped");
        return None;
    }
    color::pick(backend, initial)
}

pub(super) fn font_dialog(backend: &mut IosBackend, initial: Font) -> Option<Font> {
    if in_snapshot_mode() {
        eprintln!("rsfusion: snapshot: font dialog skipped");
        return None;
    }
    font::pick(backend, initial)
}

pub(super) fn input_text(
    backend: &mut IosBackend,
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
    backend: &mut IosBackend,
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
    backend: &mut IosBackend,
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
    backend: &mut IosBackend,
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
    backend: &mut IosBackend,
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
    if in_snapshot_mode() {
        return;
    }
    progress::set_value(id, value, label);
}

pub(super) fn progress_cancelled(id: u64) -> bool {
    if in_snapshot_mode() {
        return false;
    }
    progress::cancelled(id)
}

pub(super) fn progress_close(id: u64) -> bool {
    if in_snapshot_mode() {
        return false;
    }
    progress::close(id)
}

pub(super) fn close_progress_dialogs() {
    progress::close_all();
}

/// One short slice of the main run loop for the custom modal dialog loop.
pub(super) fn modal_slice(tick: u32) {
    common::slice(tick);
}

/// Dismiss a modal controller without animation and wait briefly for UIKit to
/// finish detaching it from its presenter.
pub(super) fn dismiss_controller(
    controller: &objc2_ui_kit::UIViewController,
    presenter: &objc2_ui_kit::UIViewController,
) {
    common::dismiss_controller(controller, presenter);
}
