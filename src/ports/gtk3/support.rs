//! Theme, font metrics, icon decoding, query hints and snapshot helpers for
//! the GTK3 port.

use super::ffi::*;
use crate::canvas::{FontMetrics, FontSpec};
use crate::types::{Color, QueryKind};
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};
use std::path::PathBuf;

pub fn cstring(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_else(|_| CString::new("").unwrap())
}

/// Readable foreground for text drawn on `bg`: black on light fills, white on
/// dark fills, using the WCAG relative-luminance threshold.
pub fn contrast_color(bg: Color) -> Color {
    let Some((r, g, b)) = color_rgb(bg) else {
        return Color::Black;
    };
    let linear = |v: u8| {
        let s = v as f32 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    let lum = 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
    if lum > 0.45 {
        Color::Black
    } else {
        Color::White
    }
}

pub fn color_rgb(color: Color) -> Option<(u8, u8, u8)> {
    match color {
        Color::Inherit => None,
        Color::Black => Some((0, 0, 0)),
        Color::White => Some((255, 255, 255)),
        Color::Red => Some((255, 0, 0)),
        Color::Green => Some((0, 255, 0)),
        Color::Blue => Some((0, 0, 255)),
        Color::Custom(r, g, b) => Some((r, g, b)),
    }
}

/// Foreground to actually paint when a widget/cell carries an explicit
/// background but inherits its foreground. In the dark theme an explicit light
/// fill would otherwise get the theme's light text and become unreadable, so
/// pick black/white by contrast against the fill. Light themes keep their
/// theme foreground (already dark on light fills).
pub fn effective_fg(fg: Color, bg: Color) -> Color {
    if fg != Color::Inherit {
        return fg;
    }
    if bg == Color::Inherit {
        return Color::Inherit;
    }
    if crate::theme::cached_shared().dark {
        contrast_color(bg)
    } else {
        Color::Inherit
    }
}

unsafe fn theme_color(role: c_int) -> Option<Color> {
    let (mut r, mut g, mut b) = (0i32, 0i32, 0i32);
    if rsf_gtk_theme_color(role, &mut r, &mut g, &mut b) == 1 {
        Some(Color::Custom(
            r.clamp(0, 255) as u8,
            g.clamp(0, 255) as u8,
            b.clamp(0, 255) as u8,
        ))
    } else {
        None
    }
}

pub fn theme_now() -> crate::theme::Theme {
    unsafe {
        let background =
            theme_color(0).unwrap_or_else(|| crate::theme::Palette::light().background);
        let dark = crate::theme::is_dark_color(background);
        let mut theme = if dark {
            crate::theme::Theme::dark()
        } else {
            crate::theme::Theme::light()
        };
        theme.palette.background = background;
        if let Some(c) = theme_color(1) {
            theme.palette.foreground = c;
        }
        if let Some(c) = theme_color(2) {
            theme.palette.surface = c;
        }
        theme.palette.border = theme_color(4).unwrap_or_else(|| {
            crate::theme::blend(theme.palette.foreground, theme.palette.background, 0.2)
        });
        let selection = theme_color(5).unwrap_or(theme.palette.selection);
        theme.palette.selection = selection;
        theme.palette.accent = theme_color(10)
            .or_else(|| theme_color(5))
            .unwrap_or(theme.palette.accent);
        theme.palette.link = theme_color(7)
            .or_else(|| theme_color(10))
            .unwrap_or(theme.palette.link);
        theme.palette.muted_foreground = theme_color(11).unwrap_or_else(|| {
            crate::theme::blend(theme.palette.foreground, theme.palette.background, 0.45)
        });
        if let Some(c) = theme_color(8) {
            theme.palette.error = c;
        }
        if let Some(c) = theme_color(9) {
            theme.palette.success = c;
        }
        if let Some(font) = theme_font(false) {
            theme.ui_font = font;
        }
        if let Some(font) = theme_font(true) {
            theme.monospace_font = font;
        }
        theme.dark = dark;
        theme
    }
}

/// Foreground colour that pairs with the theme's selection background. Uses
/// the theme's own selected-fg colour when exposed; otherwise contrast.
pub fn selection_fg_color() -> Color {
    unsafe {
        theme_color(6).unwrap_or_else(|| {
            let bg = theme_color(5).unwrap_or(crate::theme::Palette::light().selection);
            contrast_color(bg)
        })
    }
}

unsafe fn theme_font(fixed: bool) -> Option<FontSpec> {
    const CAP: usize = 512;
    let mut buf = [0u8; CAP];
    let mut pixel_size = 0i32;
    let n = rsf_gtk_theme_font(
        if fixed { 1 } else { 0 },
        buf.as_mut_ptr() as *mut c_char,
        CAP as c_int,
        &mut pixel_size,
    );
    if n <= 0 || n as usize >= CAP {
        return None;
    }
    let family = String::from_utf8_lossy(&buf[..n as usize]).into_owned();
    if family.is_empty() {
        return None;
    }
    Some(FontSpec {
        family,
        size: if pixel_size > 0 { pixel_size } else { 13 },
        bold: false,
        italic: false,
        underline: false,
    })
}

pub fn style_name() -> String {
    unsafe {
        let mut buf = [0u8; 256];
        let n = rsf_gtk_theme_name(buf.as_mut_ptr() as *mut c_char, buf.len() as c_int);
        if n <= 0 {
            return "unknown".to_string();
        }
        let len = (n as usize).min(buf.len().saturating_sub(1));
        let name = String::from_utf8_lossy(&buf[..len]).into_owned();
        if name.is_empty() {
            "unknown".to_string()
        } else {
            name
        }
    }
}

pub fn measure_text(font: &FontSpec, text: &str) -> (i32, i32) {
    let char_count = text.chars().count() as i32;
    unsafe {
        let family = cstring(&font.family);
        let text = cstring(text);
        let (mut w, mut h) = (0i32, 0i32);
        rsf_measure_text(
            family.as_ptr(),
            font.size,
            if font.bold { 1 } else { 0 },
            if font.italic { 1 } else { 0 },
            if font.underline { 1 } else { 0 },
            text.as_ptr(),
            &mut w,
            &mut h,
        );
        if h > 0 {
            (w.max(0), h)
        } else {
            let metrics = FontMetrics::fallback(font);
            let char_w = if font.family.eq_ignore_ascii_case("monospace") {
                (font.size.max(12) * 8 / 14).max(1)
            } else {
                (font.size.max(12) * 7 / 12).max(1)
            };
            (char_count * char_w, metrics.height)
        }
    }
}

pub fn font_metrics(font: &FontSpec) -> FontMetrics {
    unsafe {
        let family = cstring(&font.family);
        let (mut height, mut ascent, mut descent) = (0i32, 0i32, 0i32);
        let ok = rsf_font_metrics(
            family.as_ptr(),
            font.size,
            if font.bold { 1 } else { 0 },
            if font.italic { 1 } else { 0 },
            if font.underline { 1 } else { 0 },
            &mut height,
            &mut ascent,
            &mut descent,
        );
        if ok == 1 && height > 0 {
            FontMetrics {
                height,
                ascent,
                descent: descent.max(0),
            }
        } else {
            FontMetrics::fallback(font)
        }
    }
}

/// Decode PNG bytes into a newly referenced `GdkPixbuf`, or null on failure.
pub unsafe fn pixbuf_from_png(bytes: &[u8]) -> *mut GdkPixbuf {
    if bytes.is_empty() || bytes.len() > i32::MAX as usize {
        return std::ptr::null_mut();
    }
    rsf_pixbuf_from_png(bytes.as_ptr(), bytes.len() as c_int)
}

pub unsafe fn pixbuf_for_icon(name: &str) -> *mut GdkPixbuf {
    match crate::icon::icon_bytes(name) {
        Some(bytes) => pixbuf_from_png(bytes),
        None => std::ptr::null_mut(),
    }
}

pub unsafe fn unref_pixbuf(pixbuf: *mut GdkPixbuf) {
    if !pixbuf.is_null() {
        g_object_unref(pixbuf as *mut std::ffi::c_void);
    }
}

/// Decode an embedded icon and scale it to a square `size x size` pixbuf.
/// Returns a newly referenced pixbuf owned by the caller (or null).
pub unsafe fn scaled_icon_pixbuf(name: &str, size: i32) -> *mut GdkPixbuf {
    let raw = pixbuf_for_icon(name);
    if raw.is_null() {
        return std::ptr::null_mut();
    }
    let size = if size > 0 { size } else { 16 };
    let scaled = rsf_pixbuf_scale_square(raw, size);
    unref_pixbuf(raw);
    if scaled.is_null() {
        // Fall back to a fresh un-scaled copy if scaling somehow failed.
        return pixbuf_for_icon(name);
    }
    scaled
}

const FALLBACK_ICON_PNG: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/icons/dot.png"));

/// A newly referenced 16/24px fallback icon for chrome that has no declared
/// embedded icon and no window icon.
pub unsafe fn fallback_icon_pixbuf(size: i32) -> *mut GdkPixbuf {
    let raw = pixbuf_from_png(FALLBACK_ICON_PNG);
    if raw.is_null() {
        return std::ptr::null_mut();
    }
    let scaled = rsf_pixbuf_scale_square(raw, if size > 0 { size } else { 16 });
    if !scaled.is_null() {
        unref_pixbuf(raw);
        scaled
    } else {
        raw
    }
}

pub unsafe fn apply_button_icon(button: *mut GtkWidget, name: &str, size: i32) {
    if button.is_null() {
        return;
    }
    let pixbuf = scaled_icon_pixbuf(name, size);
    if pixbuf.is_null() {
        gtk_button_set_image(button, std::ptr::null_mut());
        return;
    }
    let image = gtk_image_new_from_pixbuf(pixbuf);
    unref_pixbuf(pixbuf);
    gtk_button_set_always_show_image(button, 1);
    gtk_button_set_image(button, image);
}

pub fn alignment_xy(align: &str) -> (f32, f32) {
    match align.trim() {
        "right" => (1.0, 0.5),
        "center" => (0.5, 0.5),
        _ => (0.0, 0.5),
    }
}

/// Apply a `SelRange` in characters to a GtkEntry (through GtkEditable).
pub unsafe fn apply_entry_sel_range(entry: *mut GtkWidget, range: crate::types::SelRange, text: &str) {
    let char_count = text.chars().count();
    match range {
        crate::types::SelRange::None => {
            let (mut start, mut end) = (0i32, 0i32);
            if rsf_gtk_entry_selection_bounds(entry, &mut start, &mut end) != 0 && start != end {
                // Collapse the existing selection at its end without moving an
                // already-collapsed caret.
                rsf_gtk_entry_select(entry, end, end);
            }
        }
        crate::types::SelRange::All => {
            rsf_gtk_entry_select(entry, 0, char_count as i32);
        }
        crate::types::SelRange::Range(start, end) => {
            let start = start.min(char_count);
            let end = end.min(char_count).max(start);
            if end > start {
                rsf_gtk_entry_select(entry, start as i32, end as i32);
            } else {
                rsf_gtk_entry_select(entry, start as i32, start as i32);
            }
        }
    }
}

/// The widget's own GTK preferred size, for the widget kinds whose native
/// measurement is meaningful. `None` for kinds whose natural size comes from
/// the core layout tree (containers/windows) or is not implemented yet.
pub unsafe fn native_hint(
    widget: *mut GtkWidget,
    kind: crate::tree::WidgetKind,
    what: QueryKind,
) -> Option<(i32, i32)> {
    use crate::tree::WidgetKind;
    // QAbstractScrollArea's default hints, matching the Qt/AppKit ports. Do not
    // ask the GtkTreeView itself: its preferred width is the sum of all column
    // widths, which would let a wide fixed-width table grow the window instead
    // of scrolling sideways.
    if matches!(kind, WidgetKind::Table | WidgetKind::Tree) {
        return Some(match what {
            QueryKind::SizeHint => (256, 192),
            QueryKind::MinSizeHint => (80, 60),
        });
    }
    match kind {
        WidgetKind::Button
        | WidgetKind::Text
        | WidgetKind::Image
        | WidgetKind::Hyperlink
        | WidgetKind::CheckBox
        | WidgetKind::RadioButton
        | WidgetKind::HLine
        | WidgetKind::VLine
        | WidgetKind::TextField
        | WidgetKind::TextArea
        | WidgetKind::RichTextArea
        | WidgetKind::ComboBox
        | WidgetKind::ListBox
        | WidgetKind::Slider
        | WidgetKind::SpinBox
        | WidgetKind::DoubleSpinBox
        | WidgetKind::ProgressBar
        | WidgetKind::DatePicker
        | WidgetKind::TimePicker
        | WidgetKind::ScrollBar
        | WidgetKind::TabBar
        | WidgetKind::GroupBox
        | WidgetKind::Splitter => {}
        _ => return None,
    }
    if widget.is_null() {
        return None;
    }
    let mut min = GtkRequisition::default();
    let mut nat = GtkRequisition::default();
    gtk_widget_get_preferred_size(widget, &mut min, &mut nat);
    let valid = |v: i32| v >= 0;
    if !valid(min.width) || !valid(min.height) || !valid(nat.width) || !valid(nat.height) {
        return None;
    }
    match what {
        QueryKind::SizeHint => Some((nat.width.max(min.width), nat.height.max(min.height))),
        QueryKind::MinSizeHint => Some((min.width, min.height)),
    }
}

pub fn fallback_query(
    kind: Option<crate::tree::WidgetKind>,
    text: &str,
    what: QueryKind,
) -> (i32, i32) {
    use crate::tree::WidgetKind;
    match what {
        QueryKind::SizeHint => match kind {
            Some(WidgetKind::Button) => (text.len() as i32 * 7 + 20, 28),
            Some(WidgetKind::TextField)
            | Some(WidgetKind::DoubleSpinBox)
            | Some(WidgetKind::TimePicker) => (120, 24),
            Some(WidgetKind::TextArea)
            | Some(WidgetKind::RichTextArea)
            | Some(WidgetKind::ListBox) => (180, 90),
            Some(WidgetKind::ComboBox) => (120, 28),
            Some(WidgetKind::Slider) => (140, 24),
            Some(WidgetKind::SpinBox) => (100, 28),
            Some(WidgetKind::ProgressBar) => (160, 18),
            Some(WidgetKind::DatePicker) => (130, 28),
            Some(WidgetKind::TabBar) => (120, 30),
            Some(WidgetKind::GroupBox) => (120, 40),
            Some(WidgetKind::Splitter) => (160, 80),
            Some(WidgetKind::Table) | Some(WidgetKind::Tree) => (200, 150),
            Some(WidgetKind::ScrollBar) => (20, 100),
            Some(WidgetKind::Spacer) => (0, 0),
            Some(WidgetKind::HLine) => (0, 1),
            Some(WidgetKind::VLine) => (1, 0),
            _ => (text.len() as i32 * 7 + 4, 20),
        },
        QueryKind::MinSizeHint => match kind {
            Some(WidgetKind::TextArea)
            | Some(WidgetKind::RichTextArea)
            | Some(WidgetKind::ListBox) => (120, 60),
            Some(WidgetKind::Table) | Some(WidgetKind::Tree) => (80, 60),
            Some(WidgetKind::ScrollBar) => (16, 60),
            Some(WidgetKind::Spacer) => (0, 0),
            Some(WidgetKind::HLine) => (0, 1),
            Some(WidgetKind::VLine) => (1, 0),
            _ => (40, 20),
        },
    }
}

pub unsafe fn set_widget_colors(widget: *mut GtkWidget, fg: Color, bg: Color) {
    if widget.is_null() {
        return;
    }
    let fg_rgb = color_rgb(fg);
    let bg_rgb = color_rgb(bg);
    let (fr, fgg, fb) = fg_rgb.unwrap_or((0, 0, 0));
    let (br, bgg, bb) = bg_rgb.unwrap_or((0, 0, 0));
    rsf_gtk_widget_set_colors(
        widget,
        if fg_rgb.is_some() { 1 } else { 0 },
        fr as c_int,
        fgg as c_int,
        fb as c_int,
        if bg_rgb.is_some() { 1 } else { 0 },
        br as c_int,
        bgg as c_int,
        bb as c_int,
    );
}

pub unsafe fn set_label_fg(widget: *mut GtkWidget, fg: Color) {
    if widget.is_null() {
        return;
    }
    if let Some((r, g, b)) = color_rgb(fg) {
        rsf_gtk_label_set_fg(
            widget,
            1,
            r as c_int,
            g as c_int,
            b as c_int,
        );
    } else {
        rsf_gtk_label_set_fg(widget, 0, 0, 0, 0);
    }
}

pub fn natural_button_size(
    text: Option<&str>,
    icon: Option<&str>,
    icon_size: i32,
    flat: bool,
) -> (i32, i32) {
    unsafe {
        let button = gtk_button_new();
        if let Some(text) = text {
            let label = cstring(text);
            gtk_button_set_label(button, label.as_ptr());
        }
        if let Some(name) = icon {
            let pixbuf = scaled_icon_pixbuf(name, icon_size);
            if !pixbuf.is_null() {
                let image = gtk_image_new_from_pixbuf(pixbuf);
                gtk_button_set_image(button, image);
                gtk_button_set_always_show_image(button, 1);
                unref_pixbuf(pixbuf);
            }
        }
        if flat {
            rsf_gtk_button_set_flat(button, 1);
        }
        let mut min = GtkRequisition::default();
        let mut nat = GtkRequisition::default();
        gtk_widget_get_preferred_size(button, &mut min, &mut nat);
        gtk_widget_destroy(button);
        (nat.width.max(min.width).max(0), nat.height.max(min.height).max(0))
    }
}

pub fn snapshot_path() -> Option<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if let Some(s) = arg.to_str() {
            if let Some(path) = s.strip_prefix("--rsfusion-snapshot=") {
                if !path.is_empty() {
                    return Some(PathBuf::from(path));
                }
            }
        }
        if arg == std::ffi::OsStr::new("--rsfusion-snapshot") {
            // Keep the following argument as OsString so non-UTF-8 paths work.
            return args.next().map(PathBuf::from);
        }
    }
    None
}

pub fn snapshot_delay_ms() -> u32 {
    std::env::var("RSFUSION_SNAPSHOT_DELAY")
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(600)
}

#[allow(dead_code)]
pub fn cstr_to_string(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() }
}
