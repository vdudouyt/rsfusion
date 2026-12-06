//! `<ProgressBar>` painted by the port itself so `textvisible=` can show the
//! percentage. The stock control has no text capability.

use super::super::{support, Role, Win32Backend};
use super::grid;
use super::*;
use crate::tree::EltId;
use crate::types::{Color, PropKind, PropValue};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn create(backend: &mut Win32Backend, id: EltId, parent: HWND) -> HWND {
    let hwnd = own_child(backend, parent, WS_VISIBLE, WINDOW_EX_STYLE(0));
    backend
        .roles
        .insert(hwnd.0 as usize, Role::Progress);
    backend.progress_values.insert(id, 0);
    backend.progress_text.insert(id, true);
    hwnd
}

pub(crate) fn apply(
    backend: &mut Win32Backend,
    id: EltId,
    hwnd: HWND,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Progress, PropValue::Int(v)) => {
            backend.progress_values.insert(id, (*v).clamp(0, 100));
            invalidate(hwnd);
            true
        }
        (PropKind::TextVisible, PropValue::Bool(visible)) => {
            backend.progress_text.insert(id, *visible);
            invalidate(hwnd);
            true
        }
        _ => false,
    }
}

pub(crate) fn paint(backend: &Win32Backend, hwnd: HWND) -> LRESULT {
    let Some(&id) = backend.hwnd_ids.get(&(hwnd.0 as usize)) else {
        return LRESULT(0);
    };
    unsafe {
        let (hdc, ps, mem, bmp, old) = backend.begin_paint(hwnd);
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        let (fg, bg) = backend.colors.get(&id).copied().unwrap_or_default();
        let background = if bg == Color::Inherit {
            COLORREF(GetSysColor(COLOR_3DFACE))
        } else {
            support::colorref(bg).unwrap_or(COLORREF(GetSysColor(COLOR_3DFACE)))
        };
        let brush = CreateSolidBrush(background);
        FillRect(mem, &r, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));

        let mut inner = r;
        inner.left += 1;
        inner.top += 1;
        inner.right -= 1;
        inner.bottom -= 1;
        FillRect(mem, &inner, GetSysColorBrush(COLOR_WINDOW));
        FrameRect(mem, &r, GetSysColorBrush(COLOR_3DSHADOW));

        let value = backend.progress_values.get(&id).copied().unwrap_or(0);
        let mut bar = inner;
        bar.right = bar.left + (inner.right - inner.left) * value as i32 / 100;
        let bar_color = CreateSolidBrush(COLORREF(0x2da44e));
        FillRect(mem, &bar, bar_color);
        let _ = DeleteObject(HGDIOBJ(bar_color.0));

        if backend.progress_text.get(&id).copied().unwrap_or(false) {
            grid::draw_text_cell(
                hwnd,
                mem,
                r,
                &format!("{value}%"),
                "center",
                if fg == Color::Inherit {
                    Color::Black
                } else {
                    fg
                },
                false,
                false,
                false,
            );
        }
        backend.end_paint(hwnd, hdc, &ps, mem, bmp, old);
    }
    LRESULT(0)
}

pub(crate) fn on_size(_backend: &mut Win32Backend, hwnd: HWND) {
    invalidate(hwnd);
}

pub(crate) fn on_message(
    _backend: &mut Win32Backend,
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
