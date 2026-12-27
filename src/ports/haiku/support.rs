//! Theme, font metrics, canvas serialization and query fallbacks for the
//! Haiku backend. All native calls here are plain C ABI calls into the shim.

use super::ffi::*;
use crate::canvas::{DrawCommand, FontMetrics, FontSpec};
use crate::theme::Theme;
use crate::types::{Color, QueryKind, SelRange};
use std::ffi::CString;
use std::os::raw::c_char;

pub fn snapshot_path() -> Option<std::path::PathBuf> {
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if let Some(s) = arg.to_str() {
            if let Some(path) = s.strip_prefix("--rsfusion-snapshot=") {
                if !path.is_empty() {
                    return Some(std::path::PathBuf::from(path));
                }
            }
        }
        if arg == std::ffi::OsStr::new("--rsfusion-snapshot") {
            return args.next().map(std::path::PathBuf::from);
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

/// Drop NULs and control characters that are invalid in native text buffers
/// while keeping ordinary whitespace controls (newline, carriage return, tab).
pub fn sanitize_text(s: &str) -> String {
    s.chars()
        .filter(|&c| c != '\0' && (!c.is_control() || matches!(c, '\n' | '\r' | '\t')))
        .collect()
}

/// Single-line label/action sanitizer: no NULs or any control characters.
pub fn sanitize_label(s: &str) -> String {
    s.chars()
        .filter(|&c| c != '\0' && !c.is_control())
        .collect()
}

pub fn cstring(s: &str) -> CString {
    CString::new(sanitize_text(s)).unwrap_or_else(|_| CString::new("").unwrap())
}

/// Flatten strings into a NUL/control-sanitized byte buffer plus per-item
/// `(offset, len)` spans, keeping offsets consistent with the sanitized bytes.
pub fn encode_spans(items: &[String]) -> (Vec<u8>, Vec<i32>) {
    let mut text = Vec::new();
    let mut spans = Vec::with_capacity(items.len() * 2);
    for item in items {
        let clean = sanitize_text(item);
        spans.push(text.len() as i32);
        spans.push(clean.len() as i32);
        text.extend_from_slice(clean.as_bytes());
    }
    (text, spans)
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

pub fn resolved_color_rgb(color: Color, fallback: Color) -> (u8, u8, u8) {
    color_rgb(color)
        .or_else(|| color_rgb(fallback))
        .unwrap_or((0, 0, 0))
}

fn theme_color(role: i32) -> Option<Color> {
    let (mut r, mut g, mut b) = (0i32, 0i32, 0i32);
    unsafe {
        rsf_haiku_theme_color(role, &mut r, &mut g, &mut b);
    }
    Some(Color::Custom(
        r.clamp(0, 255) as u8,
        g.clamp(0, 255) as u8,
        b.clamp(0, 255) as u8,
    ))
}

fn theme_font(fixed: bool) -> Option<FontSpec> {
    let mut buf = [0u8; 128];
    let (mut size, mut bold, mut italic, mut underline) = (0i32, 0i32, 0i32, 0i32);
    let ok = unsafe {
        rsf_haiku_theme_font(
            if fixed { 1 } else { 0 },
            buf.as_mut_ptr() as *mut c_char,
            buf.len() as i32,
            &mut size,
            &mut bold,
            &mut italic,
            &mut underline,
        )
    };
    if ok != 1 || size <= 0 {
        return None;
    }
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let family = String::from_utf8_lossy(&buf[..len]).into_owned();
    if family.is_empty() {
        return None;
    }
    Some(FontSpec {
        family,
        size,
        bold: bold != 0,
        italic: italic != 0,
        underline: underline != 0,
    })
}

pub fn theme_now() -> Theme {
    let background = theme_color(0).unwrap_or_else(|| crate::theme::Palette::light().background);
    let dark = crate::theme::is_dark_color(background);
    let mut theme = if dark {
        Theme::dark()
    } else {
        Theme::light()
    };
    theme.palette.background = background;
    if let Some(c) = theme_color(1) {
        theme.palette.foreground = c;
    }
    if let Some(c) = theme_color(2) {
        theme.palette.surface = c;
    }
    theme.palette.border = theme_color(3).unwrap_or_else(|| {
        crate::theme::blend(theme.palette.foreground, theme.palette.background, 0.2)
    });
    let selection = theme_color(4).unwrap_or(theme.palette.selection);
    theme.palette.selection = selection;
    theme.palette.accent = theme_color(5).unwrap_or(selection);
    theme.palette.link = theme_color(6).unwrap_or(theme.palette.link);
    theme.palette.muted_foreground = crate::theme::blend(
        theme.palette.foreground,
        theme.palette.background,
        0.45,
    );
    if let Some(c) = theme_color(7) {
        theme.palette.error = c;
    }
    if let Some(c) = theme_color(8) {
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

pub fn style_name() -> String {
    "haiku".to_string()
}

pub fn measure_text(font: &FontSpec, text: &str) -> (i32, i32) {
    let family = cstring(&font.family);
    let text = cstring(text);
    let (mut w, mut h) = (0i32, 0i32);
    unsafe {
        rsf_haiku_measure_text(
            family.as_ptr(),
            font.size,
            if font.bold { 1 } else { 0 },
            if font.italic { 1 } else { 0 },
            if font.underline { 1 } else { 0 },
            text.as_ptr(),
            &mut w,
            &mut h,
        );
    }
    if h > 0 {
        (w.max(0), h)
    } else {
        let metrics = FontMetrics::fallback(font);
        let char_count = text.to_bytes().len() as i32;
        let char_w = if font.family.eq_ignore_ascii_case("monospace") {
            (font.size.max(12) * 8 / 14).max(1)
        } else {
            (font.size.max(12) * 7 / 12).max(1)
        };
        (char_count * char_w, metrics.height)
    }
}

pub fn font_metrics(font: &FontSpec) -> FontMetrics {
    let family = cstring(&font.family);
    let (mut height, mut ascent, mut descent) = (0i32, 0i32, 0i32);
    let ok = unsafe {
        rsf_haiku_font_metrics(
            family.as_ptr(),
            font.size,
            if font.bold { 1 } else { 0 },
            if font.italic { 1 } else { 0 },
            if font.underline { 1 } else { 0 },
            &mut height,
            &mut ascent,
            &mut descent,
        )
    };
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

pub fn natural_button_size(
    text: Option<&str>,
    icon: Option<&str>,
    icon_size: i32,
    flat: bool,
) -> (i32, i32) {
    let text = cstring(text.unwrap_or(""));
    let icon_bytes = icon
        .filter(|name| !name.is_empty())
        .and_then(crate::icon::icon_bytes);
    let (icon_ptr, icon_len) = match icon_bytes {
        Some(bytes) if !bytes.is_empty() => (bytes.as_ptr(), bytes.len() as i32),
        _ => (std::ptr::null(), 0),
    };
    let (mut w, mut h) = (0i32, 0i32);
    unsafe {
        rsf_haiku_button_pref_size(
            text.as_ptr(),
            icon_ptr,
            icon_len,
            if icon_size > 0 { icon_size } else { 16 },
            if flat { 1 } else { 0 },
            &mut w,
            &mut h,
        );
    }
    if h > 0 {
        (w.max(if w > 0 { w } else { 80 }), h)
    } else {
        (100, 24)
    }
}

pub fn fallback_query(kind: Option<crate::tree::WidgetKind>, text: &str, what: QueryKind) -> (i32, i32) {
    use crate::tree::WidgetKind;
    match what {
        QueryKind::SizeHint => match kind {
            Some(WidgetKind::Button) => (text.chars().count() as i32 * 7 + 20, 28),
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
            _ => (text.chars().count() as i32 * 7 + 4, 20),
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

fn push_color_op(
    op: &mut HaikuDrawOp,
    color: Color,
    fallback: Color,
) {
    let (r, g, b) = resolved_color_rgb(color, fallback);
    op.r = r as i32;
    op.g = g as i32;
    op.b = b as i32;
    op.a = 255;
}

fn push_text(buf: &mut Vec<u8>, text: &str) -> (u32, u32) {
    let off = buf.len() as u32;
    buf.extend_from_slice(text.as_bytes());
    (off, text.len() as u32)
}

/// Serialize cached canvas draw commands into the flat op/text/data buffers
/// the C++ `RsfCanvasView::Draw` consumes. No Rust callback is ever invoked
/// from the window thread.
pub fn build_canvas_ops(
    commands: &[DrawCommand],
    theme: &Theme,
) -> (Vec<HaikuDrawOp>, Vec<u8>, Vec<u8>) {
    let mut ops: Vec<HaikuDrawOp> = Vec::new();
    let mut text_buf: Vec<u8> = Vec::new();
    let mut data_buf: Vec<u8> = Vec::new();

    let mut stroke = Color::Inherit;
    let mut fill = Color::Inherit;
    let mut stroke_width = 1i32;
    let mut current_font: Option<FontSpec> = None;

    {
        let mut op = HaikuDrawOp::default();
        op.kind = RSF_DRAW_CLEAR;
        push_color_op(&mut op, theme.palette.background, theme.palette.background);
        ops.push(op);
    }

    let push_font_op = |font: &FontSpec, ops: &mut Vec<HaikuDrawOp>, text_buf: &mut Vec<u8>| {
        let mut op = HaikuDrawOp::default();
        op.kind = RSF_DRAW_SET_FONT;
        op.font_size = font.size;
        op.font_bold = if font.bold { 1 } else { 0 };
        op.font_italic = if font.italic { 1 } else { 0 };
        op.font_underline = if font.underline { 1 } else { 0 };
        let (off, len) = push_text(text_buf, &font.family);
        op.text_off = off;
        op.text_len = len;
        ops.push(op);
    };

    for cmd in commands {
        match cmd {
            DrawCommand::Clear(c) => {
                let mut op = HaikuDrawOp::default();
                op.kind = RSF_DRAW_CLEAR;
                push_color_op(&mut op, *c, theme.palette.background);
                ops.push(op);
            }
            DrawCommand::SetColor(c) => stroke = *c,
            DrawCommand::SetFill(c) => fill = *c,
            DrawCommand::SetStrokeWidth(w) => stroke_width = (*w).max(1),
            DrawCommand::Line { x1, y1, x2, y2 } => {
                let mut op = HaikuDrawOp::default();
                op.kind = RSF_DRAW_LINE;
                op.x1 = *x1;
                op.y1 = *y1;
                op.x2 = *x2;
                op.y2 = *y2;
                op.stroke_width = stroke_width;
                push_color_op(&mut op, stroke, theme.palette.foreground);
                ops.push(op);
            }
            DrawCommand::Rect { x, y, w, h, fill: do_fill } => {
                let mut op = HaikuDrawOp::default();
                op.kind = RSF_DRAW_RECT;
                op.x = *x;
                op.y = *y;
                op.w = *w;
                op.h = *h;
                op.flags = if *do_fill { 1 } else { 0 };
                op.stroke_width = stroke_width;
                if *do_fill {
                    push_color_op(&mut op, fill, theme.palette.background);
                } else {
                    push_color_op(&mut op, stroke, theme.palette.foreground);
                }
                ops.push(op);
            }
            DrawCommand::Ellipse { x, y, w, h, fill: do_fill } => {
                let mut op = HaikuDrawOp::default();
                op.kind = RSF_DRAW_ELLIPSE;
                op.x = *x;
                op.y = *y;
                op.w = *w;
                op.h = *h;
                op.flags = if *do_fill { 1 } else { 0 };
                op.stroke_width = stroke_width;
                if *do_fill {
                    push_color_op(&mut op, fill, theme.palette.background);
                } else {
                    push_color_op(&mut op, stroke, theme.palette.foreground);
                }
                ops.push(op);
            }
            DrawCommand::RoundRect { x, y, w, h, radius, fill: do_fill } => {
                let mut op = HaikuDrawOp::default();
                op.kind = RSF_DRAW_ROUND_RECT;
                op.x = *x;
                op.y = *y;
                op.w = *w;
                op.h = *h;
                op.radius = *radius;
                op.flags = if *do_fill { 1 } else { 0 };
                op.stroke_width = stroke_width;
                if *do_fill {
                    push_color_op(&mut op, fill, theme.palette.background);
                } else {
                    push_color_op(&mut op, stroke, theme.palette.foreground);
                }
                ops.push(op);
            }
            DrawCommand::PushClip { x, y, w, h } => {
                let mut op = HaikuDrawOp::default();
                op.kind = RSF_DRAW_PUSH_CLIP;
                op.x = *x;
                op.y = *y;
                op.w = *w;
                op.h = *h;
                ops.push(op);
            }
            DrawCommand::PopClip => {
                let mut op = HaikuDrawOp::default();
                op.kind = RSF_DRAW_POP_CLIP;
                ops.push(op);
            }
            DrawCommand::Image { image, x, y, w, h } => {
                if image.is_empty() || *w <= 0 || *h <= 0 {
                    continue;
                }
                let mut op = HaikuDrawOp::default();
                op.kind = RSF_DRAW_IMAGE;
                op.x = *x;
                op.y = *y;
                op.w = *w;
                op.h = *h;
                op.image_w = image.width() as i32;
                op.image_h = image.height() as i32;
                op.data_off = data_buf.len() as u32;
                let rgba = image.rgba();
                op.data_len = rgba.len() as u32;
                data_buf.extend_from_slice(rgba);
                ops.push(op);
            }
            DrawCommand::SetFont(font) => {
                current_font = Some(font.clone());
                push_font_op(font, &mut ops, &mut text_buf);
            }
            DrawCommand::Text { x, y, text } => {
                let font = current_font
                    .clone()
                    .unwrap_or_else(|| theme.ui_font.clone());
                if current_font.is_none() {
                    push_font_op(&font, &mut ops, &mut text_buf);
                }
                let mut op = HaikuDrawOp::default();
                op.kind = RSF_DRAW_TEXT;
                op.x = *x;
                op.y = *y;
                push_color_op(&mut op, stroke, theme.palette.foreground);
                let (off, len) = push_text(&mut text_buf, text);
                op.text_off = off;
                op.text_len = len;
                ops.push(op);
            }
        }
    }
    (ops, text_buf, data_buf)
}

/// Flatten a row-major string grid into the flat UTF-8 buffer, per-cell
/// `(offset, len)` pairs and per-row cell counts used by the table/tree C ABI.
pub fn serialize_grid_rows(rows: &[Vec<String>]) -> (Vec<u8>, Vec<i32>, Vec<i32>) {
    let mut text = Vec::new();
    let mut cells = Vec::new();
    let mut row_lens = Vec::with_capacity(rows.len());
    for row in rows {
        row_lens.push(row.len() as i32);
        for cell in row {
            let clean: String = cell
                .chars()
                .filter(|&c| {
                    c == '\x01'
                        || c == '\x02'
                        || (c != '\0'
                            && (!c.is_control() || matches!(c, '\n' | '\r' | '\t')))
                })
                .collect();
            let off = text.len() as i32;
            let len = clean.len() as i32;
            text.extend_from_slice(clean.as_bytes());
            cells.push(off);
            cells.push(len);
        }
    }
    (text, cells, row_lens)
}

/// Collect distinct `icon=...` names from `\x01...\x02` legacy cell markup.
pub fn markup_icon_names(rows: &[Vec<String>]) -> Vec<String> {
    let mut out = Vec::new();
    for row in rows {
        for cell in row {
            let Some(rest) = cell.strip_prefix('\u{1}') else {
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
                    let value = value.trim();
                    if !value.is_empty() && !out.iter().any(|n: &String| n == value) {
                        out.push(value.to_string());
                    }
                }
            }
        }
    }
    out
}

fn key_wire(key: crate::shortcut::Key) -> (i32, i32) {
    use crate::shortcut::Key;
    match key {
        Key::Char(c) => (0, c as i32),
        Key::Delete => (1, 0),
        Key::Escape => (2, 0),
        Key::Enter => (3, 0),
        Key::Tab => (4, 0),
        Key::Backspace => (5, 0),
        Key::Insert => (6, 0),
        Key::Home => (7, 0),
        Key::End => (8, 0),
        Key::PageUp => (9, 0),
        Key::PageDown => (10, 0),
        Key::Left => (11, 0),
        Key::Right => (12, 0),
        Key::Up => (13, 0),
        Key::Down => (14, 0),
        Key::F1 => (15, 0),
        Key::F2 => (16, 0),
        Key::F3 => (17, 0),
        Key::F4 => (18, 0),
        Key::F5 => (19, 0),
        Key::F6 => (20, 0),
        Key::F7 => (21, 0),
        Key::F8 => (22, 0),
        Key::F9 => (23, 0),
        Key::F10 => (24, 0),
        Key::F11 => (25, 0),
        Key::F12 => (26, 0),
    }
}

/// Parse a textual menu/toolbar shortcut with the shared portable parser and
/// translate it into the shim's compact shortcut record.
pub fn parse_shortcut(text: Option<&str>) -> HaikuShortcut {
    let Some((key, modifiers)) = text.and_then(|text| crate::shortcut::parse_spec(text)) else {
        return HaikuShortcut::default();
    };
    let (key, codepoint) = key_wire(key);
    let mut mods = 0u32;
    if modifiers.ctrl {
        mods |= 1;
    }
    if modifiers.shift {
        mods |= 2;
    }
    if modifiers.alt {
        mods |= 4;
    }
    HaikuShortcut {
        valid: 1,
        key,
        codepoint,
        mods,
    }
}

/// Encode Rust shortcuts into the flat `(key, codepoint, mods, off, len)`
/// entries and action-buffer bytes consumed by the shim shortcut registry.
pub fn encode_shortcuts(shortcuts: &[crate::shortcut::Shortcut]) -> (Vec<i32>, Vec<u8>) {
    let mut entries = Vec::with_capacity(shortcuts.len() * 5);
    let mut actions = Vec::new();
    for shortcut in shortcuts {
        let (key, codepoint) = key_wire(shortcut.key);
        let mut mods = 0i32;
        if shortcut.mods.ctrl {
            mods |= 1;
        }
        if shortcut.mods.shift {
            mods |= 2;
        }
        if shortcut.mods.alt {
            mods |= 4;
        }
        let action = sanitize_label(shortcut.action.as_deref().unwrap_or(""));
        let off = actions.len() as i32;
        let len = action.len() as i32;
        actions.extend_from_slice(action.as_bytes());
        entries.push(key);
        entries.push(codepoint);
        entries.push(mods);
        entries.push(off);
        entries.push(len);
    }
    (entries, actions)
}

pub fn color_from_rgb(r: u8, g: u8, b: u8) -> Color {
    match (r, g, b) {
        (0, 0, 0) => Color::Black,
        (255, 255, 255) => Color::White,
        (255, 0, 0) => Color::Red,
        (0, 255, 0) => Color::Green,
        (0, 0, 255) => Color::Blue,
        (r, g, b) => Color::Custom(r, g, b),
    }
}

pub fn char_range_to_bytes(text: &str, range: SelRange) -> (i32, i32) {
    let total = text.len() as i32;
    match range {
        SelRange::None => (0, 0),
        SelRange::All => (0, total),
        SelRange::Range(start, end) => {
            if end <= start {
                return (0, 0);
            }
            let char_count = text.chars().count();
            let start = start.min(char_count);
            let end = end.min(char_count);
            if end <= start {
                return (0, 0);
            }
            let byte_at = |char_index: usize| -> i32 {
                text.char_indices()
                    .nth(char_index)
                    .map(|(byte, _)| byte as i32)
                    .unwrap_or(total)
            };
            (byte_at(start), byte_at(end))
        }
    }
}

// ---------------------------------------------------------------------------
// Date / time parsing and formatting (mirrors the GTK3 backend)
// ---------------------------------------------------------------------------

fn days_in_month(year: i32, month: i32) -> i32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

pub fn parse_date(text: &str) -> Option<(i32, i32, i32)> {
    let mut parts = text.trim().split('-');
    let year: i32 = parts.next()?.trim().parse().ok()?;
    let month: i32 = parts.next()?.trim().parse().ok()?;
    let day: i32 = parts.next()?.trim().parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    if day < 1 || day > days_in_month(year, month) {
        return None;
    }
    Some((year, month, day))
}

pub fn format_date((year, month, day): (i32, i32, i32)) -> String {
    format!("{year:04}-{month:02}-{day:02}")
}

pub fn parse_time(text: &str) -> Option<(u8, u8, u8)> {
    let mut parts = text.trim().split(':');
    let hour: i32 = parts.next()?.trim().parse().ok()?;
    let minute: i32 = parts.next()?.trim().parse().ok()?;
    let second: i32 = match parts.next() {
        Some(sec) => sec.trim().parse().ok()?,
        None => 0,
    };
    if parts.next().is_some() {
        return None;
    }
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) || !(0..60).contains(&second) {
        return None;
    }
    Some((hour as u8, minute as u8, second as u8))
}

pub fn format_time((hour, minute, second): (u8, u8, u8)) -> String {
    format!("{hour:02}:{minute:02}:{second:02}")
}

// ---------------------------------------------------------------------------
// Rich-text HTML import (minimal Qt/QTextEdit-compatible subset)
// ---------------------------------------------------------------------------

#[derive(Clone, PartialEq, Default)]
struct InlineStyle {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    href: Option<String>,
}

#[derive(Clone)]
enum Run {
    Text(String, InlineStyle),
    Break,
}

#[derive(Clone)]
struct Block {
    heading: u8,
    runs: Vec<Run>,
    keep_empty: bool,
}

#[derive(Clone)]
enum TagKind {
    Bold,
    Italic,
    Underline,
    Strike,
    Link(String),
}

struct ParseState {
    blocks: Vec<Block>,
    current: Option<Block>,
    inline_tags: Vec<TagKind>,
    pending_space: Option<InlineStyle>,
}

impl ParseState {
    fn new() -> Self {
        Self {
            blocks: Vec::new(),
            current: None,
            inline_tags: Vec::new(),
            pending_space: None,
        }
    }

    fn style(&self) -> InlineStyle {
        let mut style = InlineStyle::default();
        for tag in &self.inline_tags {
            match tag {
                TagKind::Bold => style.bold = true,
                TagKind::Italic => style.italic = true,
                TagKind::Underline => style.underline = true,
                TagKind::Strike => style.strike = true,
                TagKind::Link(href) => style.href = Some(href.clone()),
            }
        }
        style
    }

    fn flush_block(&mut self) {
        if let Some(block) = self.current.take() {
            if !block.runs.is_empty() || block.keep_empty {
                self.blocks.push(block);
            }
        }
        self.pending_space = None;
    }

    fn ensure_block(&mut self) -> &mut Block {
        if self.current.is_none() {
            self.current = Some(Block {
                heading: 0,
                runs: Vec::new(),
                keep_empty: false,
            });
        }
        self.current.as_mut().expect("current block")
    }

    fn has_content(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|block| !block.runs.is_empty())
    }

    fn open_block(&mut self, heading: u8, keep_empty: bool) {
        self.flush_block();
        self.current = Some(Block {
            heading,
            runs: Vec::new(),
            keep_empty,
        });
        self.pending_space = None;
    }

    fn close_block(&mut self) {
        self.flush_block();
    }

    fn push_text(&mut self, ch: char, style: InlineStyle) {
        let block = self.ensure_block();
        if let Some(Run::Text(text, prev)) = block.runs.last_mut() {
            if *prev == style {
                text.push(ch);
                return;
            }
        }
        let mut text = String::new();
        text.push(ch);
        block.runs.push(Run::Text(text, style));
    }

    fn add_text(&mut self, ch: char) {
        if ch == '\0' || (ch.is_control() && !matches!(ch, '\n' | '\r' | '\t')) {
            return;
        }
        let style = self.style();
        if ch.is_whitespace() && ch != '\u{00a0}' {
            if self.has_content() {
                self.pending_space = Some(style);
            }
            return;
        }
        if let Some(space_style) = self.pending_space.take() {
            if self.has_content()
                && !matches!(
                    self.current.as_ref().and_then(|b| b.runs.last()),
                    Some(Run::Break)
                )
            {
                let already_space = matches!(
                    self.current.as_ref().and_then(|b| b.runs.last()),
                    Some(Run::Text(text, _)) if text.ends_with(' ')
                );
                if !already_space {
                    self.push_text(' ', space_style);
                }
            }
        }
        self.push_text(ch, style);
    }

    fn add_break(&mut self) {
        let block = self.ensure_block();
        block.runs.push(Run::Break);
        self.pending_space = None;
    }

    fn push_inline(&mut self, tag: TagKind) {
        self.inline_tags.push(tag);
    }

    fn close_inline(&mut self, kind: &str) {
        let matches = |tag: &TagKind| match (kind, tag) {
            ("b", TagKind::Bold)
            | ("i", TagKind::Italic)
            | ("u", TagKind::Underline)
            | ("s", TagKind::Strike)
            | ("a", TagKind::Link(_)) => true,
            _ => false,
        };
        if let Some(pos) = self.inline_tags.iter().rposition(matches) {
            self.inline_tags.remove(pos);
        }
    }

    fn finish(mut self) -> Vec<Block> {
        self.flush_block();
        self.blocks
    }
}

fn decode_entity(chars: &[char], start: usize) -> Option<(char, usize)> {
    let mut i = start + 1;
    if i >= chars.len() {
        return None;
    }
    if chars[i] == '#' {
        i += 1;
        let hex = i < chars.len() && (chars[i] == 'x' || chars[i] == 'X');
        if hex {
            i += 1;
        }
        let mut value = 0u32;
        let digits_start = i;
        while i < chars.len() && chars[i] != ';' {
            let c = chars[i];
            let d = if hex {
                c.to_digit(16)
            } else {
                c.to_digit(10)
            };
            let Some(d) = d else {
                return None;
            };
            value = value.saturating_mul(if hex { 16 } else { 10 }).saturating_add(d);
            i += 1;
        }
        if i == digits_start || i >= chars.len() || chars[i] != ';' {
            return None;
        }
        let ch = char::from_u32(value)?;
        if ch == '\0' || (ch.is_control() && !matches!(ch, '\n' | '\r' | '\t')) {
            return None;
        }
        return Some((ch, i + 1));
    }
    let name_start = i;
    while i < chars.len() && chars[i] != ';' && chars[i].is_ascii_alphanumeric() {
        i += 1;
    }
    if i >= chars.len() || chars[i] != ';' || i == name_start {
        return None;
    }
    let name: String = chars[name_start..i].iter().collect();
    let decoded = match name.as_str() {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{00a0}',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "laquo" => '«',
        "raquo" => '»',
        _ => return None,
    };
    Some((decoded, i + 1))
}

fn decode_entities_text(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '&' {
            if let Some((ch, next)) = decode_entity(&chars, i) {
                out.push(ch);
                i = next;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

struct ParsedTag {
    closing: bool,
    name: String,
    href: Option<String>,
    self_closing: bool,
    next: usize,
}

fn parse_tag(chars: &[char], start: usize) -> Option<ParsedTag> {
    let mut i = start + 1;
    if i >= chars.len() {
        return None;
    }
    let closing = chars[i] == '/';
    if closing {
        i += 1;
    }
    if i >= chars.len() || !chars[i].is_ascii_alphabetic() {
        return None;
    }
    let name_start = i;
    while i < chars.len()
        && (chars[i].is_ascii_alphanumeric() || chars[i] == '-' || chars[i] == ':')
    {
        i += 1;
    }
    let name: String = chars[name_start..i]
        .iter()
        .collect::<String>()
        .to_ascii_lowercase();
    let mut href = None;
    let mut self_closing = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '>' {
            i += 1;
            break;
        }
        if c == '/' {
            if i + 1 < chars.len() && chars[i + 1] == '>' {
                self_closing = true;
                i += 2;
                break;
            }
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        let attr_start = i;
        while i < chars.len()
            && !chars[i].is_whitespace()
            && chars[i] != '='
            && chars[i] != '>'
            && !(chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '>')
        {
            i += 1;
        }
        let attr_name: String = chars[attr_start..i]
            .iter()
            .collect::<String>()
            .to_ascii_lowercase();
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < chars.len() && chars[i] == '=' {
            i += 1;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            if i < chars.len() && (chars[i] == '"' || chars[i] == '\'') {
                let quote = chars[i];
                i += 1;
                while i < chars.len() && chars[i] != quote {
                    value.push(chars[i]);
                    i += 1;
                }
                if i < chars.len() {
                    i += 1;
                }
            } else {
                while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '>' {
                    value.push(chars[i]);
                    i += 1;
                }
            }
        }
        if attr_name == "href" {
            href = Some(sanitize_text(&decode_entities_text(&value)));
        }
        if i >= chars.len() {
            break;
        }
    }
    if i > chars.len() {
        return None;
    }
    Some(ParsedTag {
        closing,
        name,
        href,
        self_closing,
        next: i,
    })
}

fn block_heading(name: &str) -> Option<(u8, bool)> {
    match name {
        "h1" => Some((1, true)),
        "h2" => Some((2, true)),
        "h3" => Some((3, true)),
        "p" | "li" | "blockquote" | "pre" => Some((0, true)),
        "div" => Some((0, false)),
        _ => None,
    }
}

fn parse_html(html: &str) -> Vec<Block> {
    let chars: Vec<char> = html.chars().collect();
    let mut state = ParseState::new();
    let mut skip: Option<(String, usize)> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '<' {
            if chars.get(i + 1) == Some(&'!')
                && chars.get(i + 2) == Some(&'-')
                && chars.get(i + 3) == Some(&'-')
            {
                i += 4;
                while i + 2 < chars.len()
                    && !(chars[i] == '-' && chars[i + 1] == '-' && chars[i + 2] == '>')
                {
                    i += 1;
                }
                i = (i + 3).min(chars.len());
                continue;
            }
            if chars.get(i + 1) == Some(&'!') || chars.get(i + 1) == Some(&'?') {
                i += 2;
                while i < chars.len() && chars[i] != '>' {
                    i += 1;
                }
                i = (i + 1).min(chars.len());
                continue;
            }
            if let Some(tag) = parse_tag(&chars, i) {
                i = tag.next;
                if let Some((skip_name, depth)) = skip.as_mut() {
                    if tag.name == *skip_name {
                        if tag.closing {
                            *depth = depth.saturating_sub(1);
                            if *depth == 0 {
                                skip = None;
                            }
                        } else if !tag.self_closing {
                            *depth += 1;
                        }
                    }
                    continue;
                }
                if !tag.closing
                    && matches!(tag.name.as_str(), "head" | "style" | "script" | "title")
                {
                    if !tag.self_closing {
                        skip = Some((tag.name, 1));
                    }
                    continue;
                }
                if tag.name == "br" {
                    state.add_break();
                    continue;
                }
                if let Some((heading, keep_empty)) = block_heading(&tag.name) {
                    if tag.closing {
                        state.close_block();
                    } else if !tag.self_closing {
                        state.open_block(heading, keep_empty);
                    }
                    continue;
                }
                match tag.name.as_str() {
                    "b" | "strong" => {
                        if tag.closing {
                            state.close_inline("b");
                        } else if !tag.self_closing {
                            state.push_inline(TagKind::Bold);
                        }
                    }
                    "i" | "em" => {
                        if tag.closing {
                            state.close_inline("i");
                        } else if !tag.self_closing {
                            state.push_inline(TagKind::Italic);
                        }
                    }
                    "u" | "ins" => {
                        if tag.closing {
                            state.close_inline("u");
                        } else if !tag.self_closing {
                            state.push_inline(TagKind::Underline);
                        }
                    }
                    "s" | "strike" | "del" => {
                        if tag.closing {
                            state.close_inline("s");
                        } else if !tag.self_closing {
                            state.push_inline(TagKind::Strike);
                        }
                    }
                    "a" => {
                        if tag.closing {
                            state.close_inline("a");
                        } else if !tag.self_closing {
                            state.push_inline(TagKind::Link(
                                tag.href.clone().unwrap_or_default(),
                            ));
                        }
                    }
                    _ => {}
                }
                continue;
            }
        }
        if c == '&' && skip.is_none() {
            if let Some((ch, next)) = decode_entity(&chars, i) {
                state.add_text(ch);
                i = next;
                continue;
            }
        }
        if skip.is_none() {
            state.add_text(c);
        }
        i += 1;
    }
    state.finish()
}

pub struct RichHtml {
    pub text: Vec<u8>,
    pub runs: Vec<HaikuRichRun>,
    pub href_buf: Vec<u8>,
}

pub fn parse_rich_html(html: &str) -> RichHtml {
    let blocks = parse_html(html);
    let mut text: Vec<u8> = Vec::new();
    let mut runs: Vec<HaikuRichRun> = Vec::new();
    let mut href_buf: Vec<u8> = Vec::new();
    for (bi, block) in blocks.iter().enumerate() {
        if bi > 0 {
            text.push(b'\n');
        }
        for run in &block.runs {
            match run {
                Run::Text(value, style) => {
                    let start = text.len() as i32;
                    text.extend_from_slice(value.as_bytes());
                    let end = text.len() as i32;
                    if end <= start {
                        continue;
                    }
                    let mut flags = 0;
                    if style.bold { flags |= 1; }
                    if style.italic { flags |= 2; }
                    if style.underline { flags |= 4; }
                    if style.strike { flags |= 8; }
                    let (href_off, href_len) = match style.href.as_ref() {
                        Some(href) => {
                            let href = sanitize_text(href);
                            if href.is_empty() {
                                (0, 0)
                            } else {
                                let off = href_buf.len() as i32;
                                href_buf.extend_from_slice(href.as_bytes());
                                (off, href.len() as i32)
                            }
                        }
                        None => (0, 0),
                    };
                    runs.push(HaikuRichRun {
                        start,
                        end,
                        flags,
                        heading: block.heading as i32,
                        href_off,
                        href_len,
                    });
                }
                Run::Break => {
                    let start = text.len() as i32;
                    text.push(b'\n');
                    runs.push(HaikuRichRun {
                        start,
                        end: start + 1,
                        flags: 16,
                        heading: 0,
                        href_off: 0,
                        href_len: 0,
                    });
                }
            }
        }
    }
    RichHtml {
        text,
        runs,
        href_buf,
    }
}

#[cfg(test)]
mod rich_tests {
    use super::*;

    fn plain(html: &str) -> String {
        String::from_utf8(parse_rich_html(html).text).unwrap()
    }

    #[test]
    fn parses_basic_html_blocks_and_inline_style() {
        let parsed = parse_rich_html("<h2>Hello</h2><p>This is <b>rich</b> &amp; <i>text</i>.</p>");
        assert_eq!(String::from_utf8(parsed.text).unwrap(), "Hello\nThis is rich & text.");
        assert!(parsed.runs.iter().any(|r| r.heading == 2 && r.start == 0));
        assert!(parsed.runs.iter().any(|r| r.flags & 1 != 0));
        assert!(parsed.runs.iter().any(|r| r.flags & 2 != 0));
    }

    #[test]
    fn parses_links_breaks_and_entities() {
        let parsed = parse_rich_html("<p>a<br>b &lt;c&gt; <a href=\"https://x/y?a=1&amp;b=2\">link</a></p>");
        assert_eq!(String::from_utf8(parsed.text).unwrap(), "a\nb <c> link");
        assert!(parsed.runs.iter().any(|r| r.flags == 16));
        let href = parsed.runs.iter().find(|r| r.href_len > 0).unwrap();
        let value = &parsed.href_buf[href.href_off as usize
            ..(href.href_off + href.href_len) as usize];
        assert_eq!(std::str::from_utf8(value).unwrap(), "https://x/y?a=1&b=2");
    }

    #[test]
    fn ignores_head_and_collapses_whitespace() {
        let html = "<html><head><style>p{color:red}</style></head><body><p>  hello\n   world  </p></body></html>";
        assert_eq!(plain(html), "hello world");
    }

    #[test]
    fn sanitizes_controls_in_text_spans_and_ranges() {
        assert_eq!(sanitize_text("a\0b\x01c\n\t"), "abc\n\t");
        assert_eq!(sanitize_label("a\0b\n\x1fc"), "abc");
        let (buf, spans) = encode_spans(&["a\0b".into(), "ç".into()]);
        assert_eq!(buf, "abç".as_bytes());
        assert_eq!(spans, vec![0, 2, 2, 2]);
        let parsed = parse_rich_html(
            "<p>a\0b\x01c <a href=\"x\0y\x01z\">link</a></p>",
        );
        assert_eq!(String::from_utf8(parsed.text).unwrap(), "abc link");
        assert_eq!(parsed.href_buf, b"xyz");
        assert_eq!(char_range_to_bytes("abc", SelRange::All), (0, 3));
        assert_eq!(char_range_to_bytes("héllo", SelRange::Range(1, 3)), (1, 4));
        assert_eq!(char_range_to_bytes("abc", SelRange::Range(3, 1)), (0, 0));
    }
}
