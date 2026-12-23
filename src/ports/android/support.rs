//! Small conversions and diagnostics shared by the Android backend.

use crate::canvas::FontSpec;
use crate::theme::{Palette, Theme};
use crate::tree::WidgetKind;
use crate::types::{Color, PropValue, QueryKind, Rect};
use std::collections::HashMap;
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

/// Stable widget-kind ABI shared with `NativeWidgets.java`.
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
    match color_rgb(color) {
        Some((r, g, b)) => (r, g, b, false),
        None => (0, 0, 0, true),
    }
}

pub(super) fn prop_number(value: &PropValue) -> Option<f64> {
    match value {
        PropValue::Int(v) => Some(*v as f64),
        PropValue::Float(v) => Some(*v),
        _ => None,
    }
}

/// Shared grid property codes for `NativeUi.setGridProp`.
pub(super) const GRID_PROP_HEADER: i32 = 0;
pub(super) const GRID_PROP_SHOW_GRID: i32 = 1;
pub(super) const GRID_PROP_WORD_WRAP: i32 = 2;
pub(super) const GRID_PROP_ROW_HEIGHT: i32 = 3;
pub(super) const GRID_PROP_NO_SELECTION: i32 = 4;
pub(super) const GRID_PROP_SCROLL_BAR: i32 = 5;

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
    names
        .into_iter()
        .filter_map(|name| crate::icon::icon_bytes(&name).map(|bytes| (name, bytes)))
        .collect()
}

/// Parse the Java `NativeTheme.snapshot()` wire string into a portable Theme
/// and scaled density. Returns `None` if required fields are malformed.
pub(super) fn parse_theme_snapshot(snapshot: &str) -> Option<(Theme, f32)> {
    let mut map: HashMap<&str, &str> = HashMap::new();
    for part in snapshot.split(';') {
        if let Some((key, value)) = part.split_once('=') {
            map.insert(key, value);
        }
    }
    if snapshot.trim().is_empty()
        || !map.contains_key("bg")
        || !map.contains_key("fg")
        || !map.contains_key("dark")
    {
        return None;
    }
    let color = |key: &str, fallback: Color| -> Color {
        map.get(key)
            .and_then(|v| v.parse::<i64>().ok())
            .map(|v| {
                let bits = v as u64 as u32;
                Color::Custom(
                    ((bits >> 16) & 0xff) as u8,
                    ((bits >> 8) & 0xff) as u8,
                    (bits & 0xff) as u8,
                )
            })
            .unwrap_or(fallback)
    };
    let dark = map
        .get("dark")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0)
        != 0;
    let fallback = if dark { Theme::dark() } else { Theme::light() };
    let palette = Palette {
        foreground: color("fg", fallback.palette.foreground),
        background: color("bg", fallback.palette.background),
        surface: color("surface", fallback.palette.surface),
        border: color("border", fallback.palette.border),
        muted_foreground: color("muted", fallback.palette.muted_foreground),
        accent: color("accent", fallback.palette.accent),
        selection: color("selection", fallback.palette.selection),
        link: color("link", fallback.palette.link),
        error: color("error", fallback.palette.error),
        success: color("success", fallback.palette.success),
    };
    let font_size = map
        .get("fontSize")
        .and_then(|v| v.parse::<f32>().ok())
        .unwrap_or(14.0)
        .round()
        .clamp(1.0, 128.0) as i32;
    let mono_size = map
        .get("monoSize")
        .and_then(|v| v.parse::<f32>().ok())
        .unwrap_or(font_size as f32)
        .round()
        .clamp(1.0, 128.0) as i32;
    let family = map
        .get("fontFamily")
        .filter(|v| !v.is_empty())
        .copied()
        .unwrap_or("sans-serif")
        .to_string();
    let mono_family = map
        .get("monoFamily")
        .filter(|v| !v.is_empty())
        .copied()
        .unwrap_or("monospace")
        .to_string();
    let scaled_density = map
        .get("scaledDensity")
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|v| *v > 0.0)
        .unwrap_or(1.0);
    let mut theme = Theme {
        palette,
        ui_font: FontSpec {
            family,
            size: font_size,
            bold: false,
            italic: false,
            underline: false,
        },
        monospace_font: FontSpec {
            family: mono_family,
            size: mono_size,
            bold: false,
            italic: false,
            underline: false,
        },
        dark,
    };
    if dark != theme.dark {
        theme.dark = dark;
    }
    Some((theme, scaled_density))
}

/// Pixel dimensions from a PNG's IHDR chunk (used for icon size hints).
pub(super) fn png_pixels(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || &bytes[..8] != SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((width, height))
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
            Some(WidgetKind::Table | WidgetKind::Tree | WidgetKind::ListBox) => (200, 150),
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
            Some(WidgetKind::Table | WidgetKind::Tree | WidgetKind::ListBox) => (80, 60),
            Some(WidgetKind::ScrollBar) => (16, 60),
            Some(WidgetKind::Spacer) => (0, 0),
            Some(WidgetKind::HLine) => (0, 2),
            Some(WidgetKind::VLine) => (2, 0),
            _ => (40, 20),
        },
    }
}
