use super::super::Win32Backend;
use super::*;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, SelRange};
use std::cell::Cell;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    FillRect, GetDC, GetStockObject, GetTextMetricsW, GetWindowDC, ReleaseDC, SelectObject,
    DEFAULT_GUI_FONT, HBRUSH, HGDIOBJ, TEXTMETRICW,
};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    /// The EDIT class procedure behind every field's subclass.
    static EDIT_PROC: Cell<WNDPROC> = const { Cell::new(None) };
}

pub(crate) fn create(backend: &Win32Backend, _id: EltId, parent: HWND) -> HWND {
    let style =
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE((ES_AUTOHSCROLL | ES_LEFT) as u32);
    let hwnd = super::stock_child(backend, parent, WC_EDIT, style, WS_EX_CLIENTEDGE);
    unsafe {
        let old = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, edit_proc as *const () as isize);
        EDIT_PROC.with(|proc| proc.set(std::mem::transmute::<isize, WNDPROC>(old)));
    }
    hwnd
}

/// The line height of the control's current font, in physical pixels.
unsafe fn text_height(hwnd: HWND) -> i32 {
    let font = SendMessageW(hwnd, WM_GETFONT, None, None).0 as isize;
    let dc = GetDC(Some(hwnd));
    if dc.0.is_null() {
        return 0;
    }
    let font = if font == 0 {
        GetStockObject(DEFAULT_GUI_FONT)
    } else {
        HGDIOBJ(font as *mut core::ffi::c_void)
    };
    let old = SelectObject(dc, font);
    let mut metrics = TEXTMETRICW::default();
    let measured = GetTextMetricsW(dc, &mut metrics).as_bool();
    SelectObject(dc, old);
    ReleaseDC(Some(hwnd), dc);
    if measured {
        (metrics.tmHeight + metrics.tmExternalLeading).max(1)
    } else {
        0
    }
}

/// A single-line EDIT paints text at the top of its client area. When the
/// layout gives it more height than the font needs, shrink the client area
/// from the top by half the surplus so the text — and its cue banner — sit in
/// the middle. The strip that becomes non-client is background-painted before
/// the edit redraws its border.
unsafe extern "system" fn edit_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(old) = EDIT_PROC.with(|proc| proc.get()) else {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    };
    if msg != WM_NCCALCSIZE || lparam.0 == 0 {
        if msg == WM_NCPAINT {
            // The strip that WM_NCCALCSIZE took from the client is part of the
            // non-client area now; paint it with the field's own background
            // before letting the edit draw its border over the top.
            let dc = GetWindowDC(Some(hwnd));
            if !dc.0.is_null() {
                let mut window = RECT::default();
                let mut client = POINT { x: 0, y: 0 };
                if GetWindowRect(hwnd, &mut window).is_ok()
                    && ClientToScreen(hwnd, &mut client).as_bool()
                {
                    let top = client.y - window.top;
                    if top > 0 {
                        let brush = SendMessageW(
                            GetParent(hwnd).unwrap_or_default(),
                            WM_CTLCOLOREDIT,
                            Some(WPARAM(dc.0 as usize)),
                            Some(LPARAM(hwnd.0 as isize)),
                        );
                        let brush = if brush.0 != 0 {
                            HBRUSH(brush.0 as *mut core::ffi::c_void)
                        } else {
                            GetSysColorBrush(COLOR_WINDOW)
                        };
                        FillRect(
                            dc,
                            &RECT {
                                left: 0,
                                top: 0,
                                right: window.right - window.left,
                                bottom: top,
                            },
                            brush,
                        );
                    }
                }
                ReleaseDC(Some(hwnd), dc);
            }
        }
        return CallWindowProcW(Some(old), hwnd, msg, wparam, lparam);
    }

    let rect: *mut RECT = if wparam.0 != 0 {
        &mut (*(lparam.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0]
    } else {
        lparam.0 as *mut RECT
    };
    let result = CallWindowProcW(Some(old), hwnd, msg, wparam, lparam);
    let line = text_height(hwnd);
    if line > 0 {
        let rect = &mut *rect;
        let height = rect.bottom - rect.top;
        if height > line {
            rect.top += (height - line) / 2;
        }
    }
    result
}

pub(crate) fn apply(
    _backend: &mut Win32Backend,
    _id: EltId,
    hwnd: HWND,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Password, PropValue::Bool(password)) => {
            let ch = if *password { '*' as usize } else { 0 };
            send(hwnd, EM_SETPASSWORDCHAR, ch, 0);
            invalidate(hwnd);
            true
        }
        (PropKind::SelRange, PropValue::SelRange(range)) => {
            let (start, end) = match range {
                SelRange::None => (0, 0),
                SelRange::All => (0, -1),
                SelRange::Range(a, b) => (*a as isize, *b as isize),
            };
            send(hwnd, EM_SETSEL, start as usize, end);
            true
        }
        (PropKind::LeadingIcon, PropValue::Text(_)) => {
            // Reserve the leading edge so text does not sit under the icon.
            // The actual PNG is painted by the field's parent-side design pass.
            send(hwnd, EM_SETMARGINS, EC_LEFTMARGIN as usize, 22);
            true
        }
        _ => false,
    }
}
