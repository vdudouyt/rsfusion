//! Small conversions and diagnostics shared by the Android backend.

use crate::tree::WidgetKind;
use crate::types::{Color, QueryKind, Rect};
use std::ffi::CString;

const ANDROID_LOG_INFO: i32 = 4;
const ANDROID_LOG_WARN: i32 = 5;
const ANDROID_LOG_ERROR: i32 = 6;

extern "C" {
    fn __android_log_write(
        prio: i32,
        tag: *const std::os::raw::c_char,
        text: *const std::os::raw::c_char,
    ) -> i32;
}

fn log_to_logcat(prio: i32, message: &str) {
    // Rust stderr is not reliably captured by logcat for an app process, so
    // route the port's diagnostics through liblog (the same "rsfusion" tag the
    // Java host uses). The harness scripts grep that tag on failure.
    let clean = message.replace('\0', " ");
    let Ok(text) = CString::new(clean) else {
        return;
    };
    let tag = b"rsfusion\0";
    // SAFETY: both pointers are valid NUL-terminated C strings for the call.
    unsafe {
        let _ = __android_log_write(
            prio,
            tag.as_ptr() as *const std::os::raw::c_char,
            text.as_ptr(),
        );
    }
}

pub(super) fn log_info(message: &str) {
    log_to_logcat(ANDROID_LOG_INFO, message);
}

pub(super) fn log_warn(message: &str) {
    log_to_logcat(ANDROID_LOG_WARN, message);
}

pub(super) fn log_error(message: &str) {
    log_to_logcat(ANDROID_LOG_ERROR, message);
}

pub(super) fn dp_to_px(value: i32, density: f32) -> i32 {
    (value as f64 * density as f64).round() as i32
}

pub(super) fn px_to_dp_ceil(px: f64, density: f32) -> i32 {
    (px / density as f64).ceil().max(0.0) as i32
}

pub(super) fn px_to_dp_floor(px: f64, density: f32) -> i32 {
    (px / density as f64).floor().max(0.0) as i32
}

/// Convert a layout rectangle from density-independent units to pixels.
pub(super) fn rect_to_px(rect: Rect, density: f32) -> (i32, i32, i32, i32) {
    (
        dp_to_px(rect.x, density),
        dp_to_px(rect.y, density),
        dp_to_px(rect.width.max(0), density),
        dp_to_px(rect.height.max(0), density),
    )
}

/// Stable widget-kind ABI shared with `NativeUi.java`:
/// 0 = fallback, 1 = Window, 2 = Container, 3 = Button, 4 = Text.
pub(super) fn kind_code(kind: WidgetKind) -> i32 {
    match kind {
        WidgetKind::Window => 1,
        WidgetKind::Container => 2,
        WidgetKind::Button => 3,
        WidgetKind::Text => 4,
        _ => 0,
    }
}

/// Split an opaque portable colour into RGB, or `None` for `Inherit` (leave
/// the native widget's theme default alone).
pub(super) fn color_rgb(color: Color) -> Option<(u8, u8, u8)> {
    match color {
        Color::Inherit => None,
        Color::Black => Some((0, 0, 0)),
        Color::White => Some((255, 255, 255)),
        Color::Red => Some((255, 0, 0)),
        Color::Green => Some((0, 128, 0)),
        Color::Blue => Some((0, 0, 255)),
        Color::Custom(r, g, b) => Some((r, g, b)),
    }
}

/// Fallback hints in dp for widgets not yet backed by a real Android view (or
/// one that reports no measurement). Mirrors the iOS port's table.
pub(super) fn fallback_query(kind: Option<WidgetKind>, what: QueryKind) -> (i32, i32) {
    match what {
        QueryKind::SizeHint => match kind {
            Some(WidgetKind::Button) => (90, 48),
            Some(WidgetKind::TextField) => (150, 44),
            Some(WidgetKind::Table | WidgetKind::ListBox) => (200, 150),
            Some(WidgetKind::ScrollBar) => (20, 100),
            Some(WidgetKind::Spacer) => (0, 0),
            Some(WidgetKind::HLine) => (0, 2),
            Some(WidgetKind::VLine) => (2, 0),
            Some(WidgetKind::ProgressBar) => (100, 20),
            Some(WidgetKind::Slider) => (150, 20),
            _ => (100, 20),
        },
        QueryKind::MinSizeHint => match kind {
            Some(WidgetKind::Button) => (44, 48),
            Some(WidgetKind::Text | WidgetKind::Hyperlink) => (80, 20),
            Some(WidgetKind::Table | WidgetKind::ListBox) => (80, 60),
            Some(WidgetKind::ScrollBar) => (16, 60),
            Some(WidgetKind::Spacer) => (0, 0),
            Some(WidgetKind::HLine) => (0, 2),
            Some(WidgetKind::VLine) => (2, 0),
            _ => (40, 20),
        },
    }
}
