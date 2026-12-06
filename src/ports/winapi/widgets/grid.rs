//! Shared drawing and parsing for the custom `<Table>` and `<Tree>` controls.
//!
//! Both are owner-painted windows with a fixed header, weighted columns, a
//! per-row height and the same `\x01key=value;…\x02text` cell markup. Keeping
//! the renderer here means the two controls only differ in how they build the
//! visible row list.

use super::super::{icons, support};
use crate::types::Color;
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::SetScrollInfo;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, Default)]
pub(crate) struct CellMarkup {
    pub text: String,
    pub icon: Option<String>,
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    pub bold: bool,
    pub align: Option<String>,
    pub progress: Option<i32>,
    pub disabled: bool,
    pub row_height: Option<i32>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ColumnSpec {
    pub name: String,
    pub weight: i32,
    pub width: i32,
    pub align: String,
}

pub(crate) fn parse_columns(rows: &[Vec<String>]) -> Vec<ColumnSpec> {
    rows.iter()
        .map(|c| ColumnSpec {
            name: c.first().cloned().unwrap_or_default(),
            weight: c
                .get(1)
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(1)
                .max(1),
            width: c
                .get(2)
                .and_then(|v| v.trim().parse().ok())
                .filter(|w| *w > 0)
                .unwrap_or(0),
            align: c.get(3).cloned().unwrap_or_default(),
        })
        .collect()
}

pub(crate) fn parse_cell_markup(raw: &str) -> CellMarkup {
    let mut out = CellMarkup {
        text: raw.to_string(),
        ..Default::default()
    };
    if !raw.starts_with('\u{1}') {
        return out;
    }
    let Some(end) = raw.find('\u{2}') else {
        return out;
    };
    let spec = &raw[1..end];
    out.text = raw[end + 1..].to_string();
    for part in spec.split(';') {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        match key {
            "icon" => out.icon = Some(value.to_string()),
            "fg" => out.fg = parse_hex(value),
            "bg" => out.bg = parse_hex(value),
            "bold" => out.bold = value == "1" || value == "true",
            "align" => out.align = Some(value.to_string()),
            "progress" => out.progress = value.trim().parse().ok(),
            "disabled" => out.disabled = value == "1" || value == "true",
            "rowheight" => out.row_height = value.trim().parse().ok(),
            _ => {}
        }
    }
    out
}

fn parse_hex(value: &str) -> Option<Color> {
    let v = value.trim().trim_start_matches('#');
    let v = if v.len() == 8 { &v[2..] } else { v };
    if v.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&v[0..2], 16).ok()?;
    let g = u8::from_str_radix(&v[2..4], 16).ok()?;
    let b = u8::from_str_radix(&v[4..6], 16).ok()?;
    Some(Color::Custom(r, g, b))
}

/// Divide `total` between the columns: fixed widths first, then the weighted
/// ones share what is left. A width of zero in both places is treated as one
/// weight so a malformed `<Column>` still gets a usable slice.
pub(crate) fn column_widths(specs: &[ColumnSpec], total: i32) -> Vec<i32> {
    let total = total.max(0);
    let fixed: i32 = specs.iter().map(|c| c.width.max(0)).sum();
    let weight_sum: i32 = specs
        .iter()
        .filter(|c| c.width <= 0)
        .map(|c| c.weight.max(1))
        .sum::<i32>()
        .max(1);
    let remaining = (total - fixed).max(0);
    let mut widths: Vec<i32> = specs
        .iter()
        .map(|c| {
            if c.width > 0 {
                c.width
            } else {
                remaining * c.weight.max(1) / weight_sum
            }
        })
        .collect();
    if !widths.is_empty() {
        let used: i32 = widths.iter().sum();
        let last = widths.len() - 1;
        widths[last] += total - used;
        for w in &mut widths {
            *w = (*w).max(0);
        }
    }
    widths
}

thread_local! {
    static FONTS: RefCell<HashMap<(u32, bool), HFONT>> = RefCell::new(HashMap::new());
    static ICONS: RefCell<HashMap<String, HICON>> = RefCell::new(HashMap::new());
}

pub(crate) fn font_for(hwnd: HWND, bold: bool) -> HFONT {
    let dpi = unsafe {
        let d = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd);
        if d == 0 {
            96
        } else {
            d
        }
    };
    FONTS.with(|fonts| {
        if let Some(&f) = fonts.borrow().get(&(dpi, bold)) {
            return f;
        }
        let mut ncm = NONCLIENTMETRICSW {
            cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        unsafe {
            let _ = windows::Win32::UI::HiDpi::SystemParametersInfoForDpi(
                SPI_GETNONCLIENTMETRICS.0,
                ncm.cbSize,
                Some(&mut ncm as *mut _ as *mut core::ffi::c_void),
                0,
                dpi,
            );
        }
        if bold {
            ncm.lfMessageFont.lfWeight = FW_BOLD.0 as i32;
        }
        let f = unsafe { CreateFontIndirectW(&ncm.lfMessageFont) };
        fonts.borrow_mut().insert((dpi, bold), f);
        f
    })
}

fn color(c: Option<Color>, fallback: COLORREF) -> COLORREF {
    c.and_then(support::colorref).unwrap_or(fallback)
}

fn align_of(markup: &CellMarkup, column: &ColumnSpec) -> u32 {
    match markup.align.as_deref().or(Some(column.align.as_str())) {
        Some("center") => DT_CENTER.0,
        Some("right") => DT_RIGHT.0,
        _ => DT_LEFT.0,
    }
}

pub(crate) fn draw_text_cell(
    hwnd: HWND,
    hdc: HDC,
    rect: RECT,
    text: &str,
    align: &str,
    fg: Color,
    bold: bool,
    disabled: bool,
    selected: bool,
) {
    unsafe {
        SetBkMode(hdc, TRANSPARENT);
        let fg = if disabled {
            COLORREF(0x808080)
        } else if selected {
            COLORREF(GetSysColor(COLOR_HIGHLIGHTTEXT))
        } else {
            color(Some(fg), COLORREF(GetSysColor(COLOR_WINDOWTEXT)))
        };
        SetTextColor(hdc, fg);
        let font = font_for(hwnd, bold);
        let old = SelectObject(hdc, HGDIOBJ(font.0));
        let mut r = RECT {
            left: rect.left + 4,
            top: rect.top,
            right: rect.right - 4,
            bottom: rect.bottom,
        };
        let flags = DRAW_TEXT_FORMAT(
            align_of(
                &CellMarkup {
                    align: Some(align.to_string()),
                    ..Default::default()
                },
                &ColumnSpec::default(),
            ) | DT_SINGLELINE.0
                | DT_VCENTER.0
                | DT_END_ELLIPSIS.0
                | DT_NOPREFIX.0,
        );
        let mut wide = support::wide(text);
        let n = wide.len().saturating_sub(1);
        DrawTextW(hdc, &mut wide[..n], &mut r, flags);
        SelectObject(hdc, old);
    }
}

pub(crate) fn fill(hdc: HDC, rect: RECT, c: Color) {
    unsafe {
        let brush = CreateSolidBrush(color(Some(c), COLORREF(0xffffff)));
        FillRect(hdc, &rect, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

pub(crate) fn draw_icon(hdc: HDC, name: &str, rect: RECT, scale: f32) {
    let icon = ICONS.with(|cache| {
        if let Some(&icon) = cache.borrow().get(name) {
            return Some(icon);
        }
        let bytes = crate::icon::icon_bytes(name)?;
        let image = icons::Rgba::from_png(bytes)?;
        let icon = image.to_icon()?;
        cache.borrow_mut().insert(name.to_string(), icon);
        Some(icon)
    });
    if let Some(icon) = icon {
        let size = support::logical_to_physical(16, scale).max(12);
        let x = rect.left + 4;
        let y = rect.top + ((rect.bottom - rect.top) - size) / 2;
        unsafe {
            let _ = DrawIconEx(hdc, x, y, icon, size, size, 0, None, DI_NORMAL);
        }
    }
}

pub(crate) fn draw_progress(hdc: HDC, rect: RECT, pct: i32, scale: f32) {
    let pad = support::logical_to_physical(2, scale);
    let r = RECT {
        left: rect.left + pad,
        top: rect.top + pad,
        right: rect.right - pad,
        bottom: rect.bottom - pad,
    };
    fill(hdc, r, Color::Custom(0xe8, 0xe8, 0xe8));
    let pct = pct.clamp(0, 100);
    let mut bar = r;
    bar.right = bar.left + (r.right - r.left) * pct / 100;
    fill(hdc, bar, Color::Custom(0x2d, 0xa4, 0x4e));
    unsafe {
        FrameRect(hdc, &r, GetSysColorBrush(COLOR_3DSHADOW));
    }
}

pub(crate) fn header_height(hwnd: HWND, scale: f32) -> i32 {
    let _ = hwnd;
    support::logical_to_physical(24, scale)
}

pub(crate) fn row_height(default: i32, scale: f32) -> i32 {
    support::logical_to_physical(if default > 0 { default } else { 24 }, scale)
}

pub(crate) fn set_scroll(hwnd: HWND, total: i32, page: i32, pos: i32) -> i32 {
    let max = (total - 1).max(0);
    let pos = pos.clamp(0, (total - page).max(0));
    let si = SCROLLINFO {
        cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
        fMask: SIF_RANGE | SIF_PAGE | SIF_POS | SIF_DISABLENOSCROLL,
        nMin: 0,
        nMax: max,
        nPage: page.max(0) as u32,
        nPos: pos,
        ..Default::default()
    };
    unsafe {
        let _ = SetScrollInfo(hwnd, SB_VERT, &si, true);
    }
    pos
}
