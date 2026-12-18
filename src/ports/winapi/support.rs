//! Small conversions shared by the Win32 port: UTF-16 strings, DPI scaling,
//! geometry, colours and the low/high word unpacking Win32 messages use.

use crate::types::{Color, Rect};
use std::cell::Cell;
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::{GetDC, ReleaseDC, HDC};
use windows::Win32::UI::HiDpi::GetDpiForWindow;

/// A null-terminated UTF-16 buffer. The caller keeps it alive for the duration
/// of the API call and hands [`PCWSTR`] the pointer.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Read a UTF-16 string from a pointer and length. Used for edit-control text,
/// which returns a length rather than a terminator.
pub unsafe fn string_from_utf16(ptr: *const u16, len: usize) -> String {
    if ptr.is_null() || len == 0 {
        return String::new();
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
}

pub fn loword(v: usize) -> u32 {
    (v as u32) & 0xffff
}

pub fn hiword(v: usize) -> u32 {
    ((v as u32) >> 16) & 0xffff
}

thread_local! {
    /// Scale of the Win32 window currently receiving events/drawing. Canvas
    /// text measurement uses this from its backend-free resolver so it matches
    /// the window's own DPI without borrowing the backend.
    static CURRENT_SCALE: Cell<f32> = const { Cell::new(0.0) };
}

pub(super) fn set_current_scale(scale: f32) {
    if scale.is_finite() && scale > 0.0 {
        CURRENT_SCALE.with(|cell| cell.set(scale));
    }
}

pub(super) fn current_scale() -> f32 {
    let scale = CURRENT_SCALE.with(|cell| cell.get());
    if scale > 0.0 {
        scale
    } else {
        screen_scale()
    }
}

/// Logical-to-physical scale for a window. 1.0 at 96 DPI.
pub fn scale_of(hwnd: HWND) -> f32 {
    if hwnd.0.is_null() {
        return 1.0;
    }
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        1.0
    } else {
        dpi as f32 / 96.0
    }
}

/// The scale the desktop uses before a window exists (used by the pre-show
/// `natural_button_size` query).
pub fn screen_scale() -> f32 {
    unsafe {
        let dc = GetDC(None);
        if dc.0.is_null() {
            return 1.0;
        }
        let dpi = windows::Win32::Graphics::Gdi::GetDeviceCaps(
            Some(dc),
            windows::Win32::Graphics::Gdi::LOGPIXELSX,
        );
        ReleaseDC(None, dc);
        if dpi == 0 {
            1.0
        } else {
            dpi as f32 / 96.0
        }
    }
}

pub fn logical_to_physical(v: i32, scale: f32) -> i32 {
    (v as f32 * scale).round() as i32
}

pub fn physical_to_logical(v: i32, scale: f32) -> i32 {
    if scale <= 0.0 {
        return v;
    }
    (v as f32 / scale).round() as i32
}

pub fn rect_to_native(r: Rect, scale: f32) -> RECT {
    RECT {
        left: logical_to_physical(r.x, scale),
        top: logical_to_physical(r.y, scale),
        right: logical_to_physical(r.x + r.width, scale),
        bottom: logical_to_physical(r.y + r.height, scale),
    }
}

pub fn colorref(c: Color) -> Option<COLORREF> {
    match c {
        Color::Inherit => None,
        Color::Black => Some(COLORREF(0x000000)),
        Color::White => Some(COLORREF(0xffffff)),
        Color::Red => Some(COLORREF(0x0000ff)),
        Color::Green => Some(COLORREF(0x008000)),
        Color::Blue => Some(COLORREF(0xff0000)),
        Color::Custom(r, g, b) => Some(COLORREF(
            (r as u32) | ((g as u32) << 8) | ((b as u32) << 16),
        )),
    }
}

pub fn color_from_ref(c: COLORREF) -> Color {
    let v = c.0;
    Color::Custom(
        (v & 0xff) as u8,
        ((v >> 8) & 0xff) as u8,
        ((v >> 16) & 0xff) as u8,
    )
}

/// A measuring DC for the desktop. Used before a control exists; callers
/// release it through [`release_screen_dc`].
pub fn screen_dc() -> HDC {
    unsafe { GetDC(None) }
}

pub fn release_screen_dc(dc: HDC) {
    unsafe {
        ReleaseDC(None, dc);
    }
}
