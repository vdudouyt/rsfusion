//! Small conversions and diagnostics shared by the Android backend.

use crate::tree::WidgetKind;
use crate::types::{Color, PropValue, QueryKind, Rect};
use std::ffi::CString;

macro_rules! lock_or_recover {
    ($mutex:expr $(,)?) => {
        $mutex.lock().unwrap_or_else(|e| e.into_inner())
    };
}
pub(crate) use lock_or_recover;

macro_rules! guard_if {
    (let Some($pat:pat) = $expr:expr, $ret:expr) => { if let Some($pat) = $expr { return $ret; } };
    (let Some($pat:pat) = $expr:expr) => { if let Some($pat) = $expr { return; } };
    (let Ok($pat:pat) = $expr:expr, $ret:expr) => { if let Ok($pat) = $expr { return $ret; } };
    (let Ok($pat:pat) = $expr:expr) => { if let Ok($pat) = $expr { return; } };
    ($cond:expr) => { if $cond { return; } };
    ($cond:expr, continue) => { if $cond { continue; } };
    ($cond:expr, break) => { if $cond { break; } };
    ($cond:expr, $ret:expr) => { if $cond { return $ret; } };
}

macro_rules! guard_some_ret {
    ($pat:pat = $expr:expr, continue) => { let Some($pat) = $expr else { continue; }; };
    ($pat:pat = $expr:expr, break) => { let Some($pat) = $expr else { break; }; };
    ($pat:pat = $expr:expr, $ret:expr) => { let Some($pat) = $expr else { return $ret; }; };
}

macro_rules! guard_ok_ret {
    ($pat:pat = $expr:expr, $ret:expr) => { let Ok($pat) = $expr else { return $ret; }; };
}

macro_rules! guard_some {
    ($pat:pat = $expr:expr) => { let Some($pat) = $expr else { return Default::default(); }; };
}

macro_rules! guard_ok {
    ($pat:pat = $expr:expr) => { let Ok($pat) = $expr else { return Default::default(); }; };
}

macro_rules! when {
    ($cond:expr, $($body:tt)*) => { if $cond { $($body)* } };
}

macro_rules! if_some {
    ($pat:pat = $expr:expr, $($body:tt)*) => { if let Some($pat) = $expr { $($body)* } };
}

macro_rules! if_ok {
    ($pat:pat = $expr:expr, $($body:tt)*) => { if let Ok($pat) = $expr { $($body)* } };
}

macro_rules! if_err {
    ($pat:pat = $expr:expr, $($body:tt)*) => { if let Err($pat) = $expr { $($body)* } };
}

pub(crate) use {guard_if, guard_ok, guard_ok_ret, guard_some, guard_some_ret, if_err, if_ok, if_some, when};

const ANDROID_LOG_INFO: i32 = 4;
const ANDROID_LOG_WARN: i32 = 5;
const ANDROID_LOG_ERROR: i32 = 6;

extern "C" {
    fn __android_log_write(prio: i32, tag: *const std::os::raw::c_char, text: *const std::os::raw::c_char) -> i32;
}

fn log_to_logcat(prio: i32, message: &str) {
    // Rust stderr is not reliably captured by logcat for an app process, so
    // route the port's diagnostics through liblog (the same "rsfusion" tag the
    // Java host uses). The harness scripts grep that tag on failure.
    let clean = message.replace('\0', " ");
    guard_ok!(text = CString::new(clean));
    let tag = b"rsfusion\0";
    // SAFETY: both pointers are valid NUL-terminated C strings for the call.
    unsafe {
        let _ = __android_log_write(prio, tag.as_ptr() as *const std::os::raw::c_char, text.as_ptr());
    }
}

pub(super) fn log_info(message: &str) { log_to_logcat(ANDROID_LOG_INFO, message); }

pub(super) fn log_warn(message: &str) { log_to_logcat(ANDROID_LOG_WARN, message); }

pub(super) fn log_error(message: &str) { log_to_logcat(ANDROID_LOG_ERROR, message); }

pub(super) fn dp_to_px(value: i32, density: f32) -> i32 { (value as f64 * density as f64).round() as i32 }

pub(super) fn px_to_dp_ceil(px: f64, density: f32) -> i32 { (px / density as f64).ceil().max(0.0) as i32 }

pub(super) fn px_to_dp_floor(px: f64, density: f32) -> i32 { (px / density as f64).floor().max(0.0) as i32 }

/// Convert a layout rectangle from density-independent units to pixels.
pub(super) fn rect_to_px(rect: Rect, density: f32) -> (i32, i32, i32, i32) {
    (dp_to_px(rect.x, density), dp_to_px(rect.y, density), dp_to_px(rect.width.max(0), density),
        dp_to_px(rect.height.max(0), density))
}

/// Explicit Android widget-kind ABI shared with `AndroidHost.java` and `bridge.rs`.
pub(super) fn kind_code(kind: WidgetKind) -> i32 {
    match kind {
        WidgetKind::Window => 1,
        WidgetKind::Container => 2,
        WidgetKind::Button => 3,
        WidgetKind::Text => 4,
        WidgetKind::TextField => 5,
        WidgetKind::TextArea => 6,
        WidgetKind::Table => 7,
        WidgetKind::ComboBox => 8,
        WidgetKind::CheckBox => 9,
        WidgetKind::ProgressBar => 10,
        WidgetKind::TabBar => 11,
        WidgetKind::Image => 12,
        WidgetKind::Slider => 13,
        WidgetKind::RadioButton => 14,
        WidgetKind::SpinBox => 15,
        WidgetKind::Hyperlink => 16,
        WidgetKind::DatePicker => 17,
        WidgetKind::ListBox => 18,
        WidgetKind::GroupBox => 19,
        WidgetKind::HLine => 20,
        WidgetKind::VLine => 21,
        WidgetKind::Spacer => 22,
        WidgetKind::SelfDrawn => 23,
        WidgetKind::Splitter => 24,
        WidgetKind::Tree => 25,
        WidgetKind::RichTextArea => 26,
        WidgetKind::DoubleSpinBox => 27,
        WidgetKind::ScrollBar => 28,
        WidgetKind::TimePicker => 29,
    }
}

pub(super) fn split_color(color: Color) -> (u8, u8, u8, bool) {
    match color_rgb(color) { Some((r, g, b)) => (r, g, b, false), None => (0, 0, 0, true), }
}

pub(super) fn prop_number(value: &PropValue) -> Option<f64> {
    match value { PropValue::Int(v) => Some(*v as f64), PropValue::Float(v) => Some(*v), _ => None, }
}


/// Resolve the cell-decoration `icon=` names used by table/tree markup into
/// embedded icon bytes forwarded to the Java grid views. Unknown icons are
/// ignored (the Java side falls back to text-only cells).
pub(super) fn collect_markup_icons(rows: &[Vec<String>]) -> Vec<(String, &'static [u8])> {
    let mut names: Vec<String> = Vec::new();
    for row in rows {
        for raw in row {
            let Some(rest) = raw.strip_prefix('\u{1}') else {
                continue;
            };
            let Some(end) = rest.find('\u{2}') else {
                continue;
            };
            for pair in rest[..end].split(';') {
                let Some((key, value)) = pair.split_once('=') else {
                    continue;
                };
                if key.trim() == "icon" {
                    let name = value.trim();
                    if !name.is_empty() && !names.iter().any(|existing| existing == name) {
                        names.push(name.to_string());
                    }
                }
            }
        }
    }
    names.into_iter().filter_map(|name| crate::icon::icon_bytes(&name).map(|bytes| (name, bytes))).collect()
}


/// Pixel dimensions from a PNG's IHDR chunk (used for icon size hints).
pub(super) fn png_pixels(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    guard_if!(bytes.len() < 24 || &bytes[..8] != SIGNATURE || &bytes[12..16] != b"IHDR", None);
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((width, height))
}

/// Split an opaque portable colour into RGB, or `None` for `Inherit` (leave
/// the native widget's theme default alone).
pub(super) fn color_rgb(color: Color) -> Option<(u8, u8, u8)> {
    match color {
        Color::Inherit => None, Color::Black => Some((0, 0, 0)), Color::White => Some((255, 255, 255)),
        Color::Red => Some((255, 0, 0)), Color::Green => Some((0, 128, 0)), Color::Blue => Some((0, 0, 255)),
        Color::Custom(r, g, b) => Some((r, g, b)),
    }
}

/// Fallback hints in dp for widgets with no native measurement (or not backed
/// by a native Android view). Mirrors the iOS port's table.
pub(super) fn fallback_query(kind: Option<WidgetKind>, what: QueryKind) -> (i32, i32) {
    match what {
        QueryKind::SizeHint => match kind {
            Some(WidgetKind::Button) => (90, 48), Some(WidgetKind::TextField) => (150, 44),
            Some(WidgetKind::Table | WidgetKind::Tree | WidgetKind::ListBox) => (200, 150),
            Some(WidgetKind::ScrollBar) => (20, 100), Some(WidgetKind::Spacer) => (0, 0),
            Some(WidgetKind::HLine) => (0, 2), Some(WidgetKind::VLine) => (2, 0),
            Some(WidgetKind::ProgressBar) => (100, 20), Some(WidgetKind::Slider) => (150, 20), _ => (100, 20),
        }, QueryKind::MinSizeHint => match kind {
            Some(WidgetKind::Button) => (44, 48), Some(WidgetKind::Text | WidgetKind::Hyperlink) => (80, 20),
            Some(WidgetKind::Table | WidgetKind::Tree | WidgetKind::ListBox) => (80, 60),
            Some(WidgetKind::ScrollBar) => (16, 60), Some(WidgetKind::Spacer) => (0, 0),
            Some(WidgetKind::HLine) => (0, 2), Some(WidgetKind::VLine) => (2, 0), _ => (40, 20),
        },
    }
}
