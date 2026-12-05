//! The input dialogs `QInputDialog` provides: one-line text, integer, floating
//! point, and a choice from a list.

use crate::ports::with_services;

/// Ask for a line of text. `password` masks the input.
pub fn text(title: &str, label: &str, initial: &str, password: bool) -> Option<String> {
    with_services(|s| s.input_text(title, label, initial, password))
}

/// Ask for an integer in `min..=max`.
pub fn int(title: &str, label: &str, initial: i64, min: i64, max: i64, step: i64) -> Option<i64> {
    with_services(|s| s.input_int(title, label, initial, min, max, step))
}

/// Ask for a floating-point number in `min..=max`.
pub fn double(
    title: &str,
    label: &str,
    initial: f64,
    min: f64,
    max: f64,
    decimals: i32,
) -> Option<f64> {
    with_services(|s| s.input_double(title, label, initial, min, max, decimals))
}

/// Choose one entry from `items`. The return value is the chosen index.
pub fn item(
    title: &str,
    label: &str,
    items: &[String],
    current: usize,
    editable: bool,
) -> Option<usize> {
    with_services(|s| s.input_item(title, label, items, current, editable))
}
