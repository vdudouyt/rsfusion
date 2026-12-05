//! Native convenience dialogs (`QColorDialog`, `QFontDialog`, `QInputDialog`,
//! `QProgressDialog`). Kept out of `mod.rs` so each dialog's FFI and lifetime
//! handling lives beside its siblings.

use super::Qt5Backend;
use crate::types::{Color, Font};

mod color;
mod font;
mod input;
mod progress;

pub(super) fn color(backend: &mut Qt5Backend, initial: Color) -> Option<Color> {
    color::pick(backend, initial)
}

pub(super) fn font(backend: &mut Qt5Backend, initial: Font) -> Option<Font> {
    font::pick(backend, initial)
}

pub(super) fn input_text(
    backend: &mut Qt5Backend,
    title: &str,
    label: &str,
    initial: &str,
    password: bool,
) -> Option<String> {
    input::text(backend, title, label, initial, password)
}

pub(super) fn input_int(
    backend: &mut Qt5Backend,
    title: &str,
    label: &str,
    initial: i64,
    min: i64,
    max: i64,
    step: i64,
) -> Option<i64> {
    input::int(backend, title, label, initial, min, max, step)
}

pub(super) fn input_double(
    backend: &mut Qt5Backend,
    title: &str,
    label: &str,
    initial: f64,
    min: f64,
    max: f64,
    decimals: i32,
) -> Option<f64> {
    input::double(backend, title, label, initial, min, max, decimals)
}

pub(super) fn input_item(
    backend: &mut Qt5Backend,
    title: &str,
    label: &str,
    items: &[String],
    current: usize,
    editable: bool,
) -> Option<usize> {
    input::item(backend, title, label, items, current, editable)
}

pub(super) fn progress_open(
    backend: &mut Qt5Backend,
    title: &str,
    label: &str,
    min: i64,
    max: i64,
    cancelable: bool,
) -> u64 {
    progress::open(backend, title, label, min, max, cancelable)
}

pub(super) fn progress_set_value(backend: &mut Qt5Backend, id: u64, value: i64, label: &str) {
    progress::set_value(backend, id, value, label)
}

pub(super) fn progress_cancelled(backend: &Qt5Backend, id: u64) -> bool {
    progress::cancelled(backend, id)
}

pub(super) fn progress_close(backend: &mut Qt5Backend, id: u64) -> bool {
    progress::close(backend, id)
}
