use super::super::Win32Backend;
use super::*;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use windows::Win32::Foundation::{HWND, RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    GetDC, GetStockObject, GetTextExtentPoint32W, ReleaseDC, SelectObject, DEFAULT_GUI_FONT,
    HGDIOBJ,
};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn create(backend: &Win32Backend, _id: EltId, parent: HWND) -> HWND {
    let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE((SS_LEFT | SS_NOPREFIX) as u32);
    super::stock_child(backend, parent, WC_STATIC, style, WINDOW_EX_STYLE(0))
}

/// Center a single line vertically, but leave a label that has to wrap alone.
/// `SS_CENTERIMAGE` would also stop the static control from wrapping, so it is
/// only turned on while the text fits on one line.
///
/// `width` is the target client width when the caller knows it; otherwise the
/// control's current client width is used.
pub(crate) fn sync_centerimage(hwnd: HWND, width: Option<i32>) {
    unsafe {
        let text = super::get_text(hwnd);
        let fits = !text.is_empty() && !text.contains(['\n', '\r']) && {
            let width = match width {
                Some(width) => width,
                None => {
                    let mut client = RECT::default();
                    if GetClientRect(hwnd, &mut client).is_err() {
                        return;
                    }
                    client.right - client.left
                }
            };
            let dc = GetDC(Some(hwnd));
            if dc.0.is_null() {
                false
            } else {
                let font = sm(hwnd, WM_GETFONT, WPARAM(0), LPARAM(0)).0;
                let font = if font == 0 {
                    GetStockObject(DEFAULT_GUI_FONT)
                } else {
                    HGDIOBJ(font as *mut core::ffi::c_void)
                };
                let old = SelectObject(dc, font);
                let wide = support::wide(&text);
                let mut size = SIZE::default();
                let measured =
                    GetTextExtentPoint32W(dc, &wide[..wide.len().saturating_sub(1)], &mut size)
                        .as_bool();
                SelectObject(dc, old);
                ReleaseDC(Some(hwnd), dc);
                measured && size.cx <= width
            }
        };
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let centered = style & (SS_CENTERIMAGE as u32) != 0;
        if centered != fits {
            set_style_bits(hwnd, SS_CENTERIMAGE as i32, fits);
            invalidate(hwnd);
        }
    }
}

pub(crate) fn apply(
    _backend: &mut Win32Backend,
    _id: EltId,
    hwnd: HWND,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    if let (PropKind::Align, PropValue::Text(align)) = (prop, value) {
        set_style_bits(hwnd, (SS_LEFT | SS_CENTER | SS_RIGHT) as i32, false);
        let bits = match align.as_str() {
            "center" => SS_CENTER,
            "right" => SS_RIGHT,
            _ => SS_LEFT,
        };
        set_style_bits(hwnd, bits as i32, true);
        invalidate(hwnd);
        return true;
    }
    false
}
