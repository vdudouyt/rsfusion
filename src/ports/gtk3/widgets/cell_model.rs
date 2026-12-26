//! Shared column-spec parsing, legacy `\x01...\x02` cell markup parsing and
//! GtkTreeModel row preparation for the native Table and Tree views.

use super::super::ffi::*;
use super::super::support;
use crate::types::Color;
use std::ffi::CString;

#[derive(Clone, PartialEq)]
pub(crate) struct ColumnSpec {
    pub title: String,
    pub weight: i32,
    /// Fixed pixel width, or 0 to share the remaining width.
    pub width: i32,
    pub align_x: f32,
    pub pango_align: i32,
}

pub(crate) fn parse_align(align: Option<&str>) -> (f32, i32) {
    match align.map(str::trim) {
        Some("right") => (1.0, 2),
        Some("center") => (0.5, 1),
        _ => (0.0, 0),
    }
}

pub(crate) fn parse_columns(rows: &[Vec<String>]) -> Vec<ColumnSpec> {
    rows.iter()
        .map(|col| {
            let (align_x, pango_align) = parse_align(col.get(3).map(String::as_str));
            ColumnSpec {
                title: col.first().cloned().unwrap_or_default(),
                weight: col
                    .get(1)
                    .and_then(|w| w.trim().parse::<i32>().ok())
                    .filter(|w| *w > 0)
                    .unwrap_or(1),
                width: col
                    .get(2)
                    .and_then(|w| w.trim().parse::<i32>().ok())
                    .filter(|w| *w > 0)
                    .unwrap_or(0),
                align_x,
                pango_align,
            }
        })
        .collect()
}

/// Column widths matching the Qt/AppKit table logic: weighted columns split the
/// viewport, fixed widths are honoured, the last column takes any remainder when
/// everything fits, and an oversized fixed set keeps its widths so the scrolled
/// window can grow a horizontal scrollbar.
/// Weighted column layout with per-column minimum widths (reserved for full
/// header labels so "Size" etc. never ellipsize to "Siz"). Fixed-width columns
/// keep their declared width unless a header floor is larger; flexible columns
/// share the remaining width by weight. If the floors exceed the viewport the
/// columns sum to the floors and the scrolled window grows a horizontal bar.
pub(crate) fn fit_columns_min(
    specs: &[ColumnSpec],
    usable: i32,
    min_widths: &[i32],
) -> Vec<i32> {
    if specs.is_empty() || usable <= 0 {
        return vec![0; specs.len()];
    }
    let n = specs.len();
    let min_of = |i: usize| min_widths.get(i).copied().unwrap_or(0).max(0);
    let has_fixed = specs.iter().any(|s| s.width > 0);
    if !has_fixed {
        let total_min: i32 = (0..n).map(min_of).sum();
        if usable <= total_min {
            return (0..n)
                .map(|i| min_of(i).max(1))
                .collect();
        }
        let remaining = usable - total_min;
        let weights: Vec<i32> = specs.iter().map(|s| s.weight.max(0)).collect();
        let shares = crate::layout::column_widths(&weights, remaining);
        return (0..n)
            .map(|i| (min_of(i) + shares[i]).max(1))
            .collect();
    }
    let mut widths: Vec<i32> = specs
        .iter()
        .enumerate()
        .map(|(i, s)| s.width.max(0).max(min_of(i)))
        .collect();
    let fixed_total: i32 = specs
        .iter()
        .enumerate()
        .filter(|(_, s)| s.width > 0)
        .map(|(i, s)| s.width.max(min_of(i)))
        .sum();
    let flexible: Vec<usize> = specs
        .iter()
        .enumerate()
        .filter(|(_, s)| s.width <= 0)
        .map(|(i, _)| i)
        .collect();
    if !flexible.is_empty() {
        let flex_min_total: i32 = flexible.iter().map(|&i| min_of(i)).sum();
        let remaining = usable - fixed_total - flex_min_total;
        if remaining > 0 {
            let weights: Vec<i32> = flexible.iter().map(|&i| specs[i].weight.max(0)).collect();
            for (slot, w) in crate::layout::column_widths(&weights, remaining)
                .into_iter()
                .enumerate()
            {
                let i = flexible[slot];
                widths[i] = (min_of(i) + w).max(1);
            }
        } else {
            for &i in &flexible {
                widths[i] = min_of(i).max(100).max(1);
            }
        }
    }
    let total: i32 = widths.iter().sum();
    if total <= usable {
        if let Some(last) = widths.len().checked_sub(1) {
            widths[last] += usable - total;
        }
    }
    widths.into_iter().map(|w| w.max(1)).collect()
}

/// A cell string's optional decoration prefix, matching the Qt5 parser:
/// `\u{1}icon=…;fg=#rrggbb;bg=#rrggbb;bold=1;align=right;progress=123\u{2}text`.
#[derive(Clone, Default)]
pub(crate) struct CellMarkup {
    pub icon: Option<String>,
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    pub bold: bool,
    pub align: Option<(f32, i32)>,
    /// Tenths of a percent, 0..1000.
    pub progress: Option<i32>,
    pub disabled: bool,
    pub rowheight: Option<i32>,
    pub text: String,
}

fn parse_hex_color(value: &str) -> Option<Color> {
    let hex = value.trim().strip_prefix('#')?;
    let hex = if hex.len() == 8 { &hex[2..] } else { hex };
    if hex.len() != 6 {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some(Color::Custom(byte(0)?, byte(2)?, byte(4)?))
}

pub(crate) fn parse_cell_markup(raw: &str) -> CellMarkup {
    let Some(rest) = raw.strip_prefix('\u{1}') else {
        return CellMarkup {
            text: raw.to_string(),
            ..CellMarkup::default()
        };
    };
    let Some(end) = rest.find('\u{2}') else {
        return CellMarkup {
            text: raw.to_string(),
            ..CellMarkup::default()
        };
    };
    let mut markup = CellMarkup {
        text: rest[end + 1..].to_string(),
        ..CellMarkup::default()
    };
    for pair in rest[..end].split(';') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "icon" => markup.icon = Some(value.to_string()),
            "fg" => markup.fg = parse_hex_color(value),
            "bg" => markup.bg = parse_hex_color(value),
            "bold" => markup.bold = value == "1" || value == "true",
            "align" => markup.align = Some(parse_align(Some(value))),
            "progress" => {
                markup.progress = value.parse::<i32>().ok().map(|v| v.clamp(0, 1000))
            }
            "disabled" => markup.disabled = value == "1" || value == "true",
            "rowheight" => markup.rowheight = value.parse::<i32>().ok().filter(|v| *v > 0),
            _ => {}
        }
    }
    markup
}

pub(crate) fn color_hex(color: Color) -> Option<String> {
    support::color_rgb(color).map(|(r, g, b)| format!("#{r:02x}{g:02x}{b:02x}"))
}

/// Owned storage backing one `RsfCellData` row. The pointers in `cells` point
/// into `strings` and `icons`, which stay alive until `free_icons` (or Drop).
pub(crate) struct PreparedRow {
    pub cells: Vec<RsfCellData>,
    strings: Vec<CString>,
    icons: Vec<*mut GdkPixbuf>,
    pub row_height: i32,
    pub depth: i32,
    pub top: i32,
}

impl PreparedRow {
    pub fn free_icons(&mut self) {
        for icon in self.icons.drain(..) {
            unsafe { support::unref_pixbuf(icon) };
        }
    }
}

impl Drop for PreparedRow {
    fn drop(&mut self) {
        self.free_icons();
    }
}

pub(crate) fn prepare_rows(
    rows: &[Vec<String>],
    specs: &[ColumnSpec],
    global_fg: Color,
    global_bg: Color,
    default_row_height: i32,
    tree: bool,
) -> Vec<PreparedRow> {
    let mut out = Vec::with_capacity(rows.len());
    let dark_theme = crate::theme::cached_shared().dark;
    let mut stack_depth = 0usize;
    let mut tops: Vec<usize> = Vec::new();
    let mut next_top = 0usize;
    for (row_index, raw_row) in rows.iter().enumerate() {
        let (depth, raw_cells, top) = if tree {
            let requested = raw_row
                .first()
                .and_then(|d| d.trim().parse::<usize>().ok())
                .unwrap_or(0);
            let depth = requested.min(stack_depth);
            let top = if depth == 0 {
                let top = next_top;
                next_top += 1;
                top
            } else {
                tops.get(depth - 1).copied().unwrap_or(0)
            };
            stack_depth = depth + 1;
            tops.truncate(depth);
            tops.push(top);
            (depth, raw_row.get(1..).unwrap_or(&[]), top)
        } else {
            (0usize, raw_row.as_slice(), row_index)
        };

        let mut row = PreparedRow {
            cells: Vec::new(),
            strings: Vec::new(),
            icons: Vec::new(),
            row_height: default_row_height.max(1),
            depth: depth as i32,
            top: top as i32,
        };
        let mut row_height_override = None;
        for c in 0..raw_cells.len().max(specs.len()) {
            let raw = raw_cells.get(c).map(String::as_str).unwrap_or("");
            let markup = parse_cell_markup(raw);
            if let Some(h) = markup.rowheight {
                row_height_override = Some(h);
            }
            let spec = specs.get(c);
            let (align_x, pango_align) = markup
                .align
                .or_else(|| spec.map(|s| (s.align_x, s.pango_align)))
                .unwrap_or((0.0, 0));
            let explicit_fg = markup.fg.or(if global_fg != Color::Inherit { Some(global_fg) } else { None });
            let bg = markup.bg.or(if global_bg != Color::Inherit { Some(global_bg) } else { None });
            let fg = explicit_fg.or_else(|| {
                if dark_theme {
                    bg.map(support::contrast_color)
                } else {
                    None
                }
            });
            let fg_c = color_hex(fg.unwrap_or(Color::Inherit)).map(|s| support::cstring(&s));
            let bg_c = color_hex(bg.unwrap_or(Color::Inherit)).map(|s| support::cstring(&s));
            let text_c = support::cstring(&markup.text);
            let (progress_val, progress_text, show_progress, show_text) =
                if let Some(p) = markup.progress {
                    let pct = (p / 10).clamp(0, 100);
                    let label = format!("{pct}%");
                    (pct, Some(support::cstring(&label)), 1, 0)
                } else {
                    (0, None, 0, 1)
                };
            let icon_ptr = if show_progress == 0 {
                if let Some(name) = markup.icon.as_deref() {
                    let pb = unsafe { support::scaled_icon_pixbuf(name, 16) };
                    if !pb.is_null() {
                        row.icons.push(pb);
                        Some(pb)
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };
            let has_icon = if icon_ptr.is_some() { 1 } else { 0 };
            let text_ptr = text_c.as_ptr();
            let fg_ptr = fg_c.as_ref().map_or(std::ptr::null(), |s| s.as_ptr());
            let bg_ptr = bg_c.as_ref().map_or(std::ptr::null(), |s| s.as_ptr());
            let progress_ptr = progress_text
                .as_ref()
                .map_or(std::ptr::null(), |s| s.as_ptr());
            let data = RsfCellData {
                text: text_ptr,
                icon: icon_ptr.map_or(std::ptr::null(), |p| p as *const std::ffi::c_void),
                fg: fg_ptr,
                bg: bg_ptr,
                weight: if markup.bold { 700 } else { 400 },
                xalign: align_x,
                pango_align,
                show_text,
                progress: progress_val,
                progress_text: progress_ptr,
                show_progress,
                sensitive: if markup.disabled { 0 } else { 1 },
                has_icon,
            };
            row.strings.push(text_c);
            if let Some(s) = fg_c {
                row.strings.push(s);
            }
            if let Some(s) = bg_c {
                row.strings.push(s);
            }
            if let Some(s) = progress_text {
                row.strings.push(s);
            }
            row.cells.push(data);
        }
        if let Some(h) = row_height_override {
            row.row_height = h.max(1);
        }
        out.push(row);
    }
    out
}
