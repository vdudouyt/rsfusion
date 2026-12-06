use super::super::Win32Backend;
use super::*;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn create(backend: &Win32Backend, _id: EltId, parent: HWND) -> HWND {
    let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE((SS_LEFT | SS_NOPREFIX) as u32);
    super::stock_child(backend, parent, WC_STATIC, style, WINDOW_EX_STYLE(0))
}

pub(crate) fn apply(
    _backend: &mut Win32Backend,
    _id: EltId,
    hwnd: HWND,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    if let (PropKind::Align, PropValue::Text(align)) = (prop, value) {
        set_style_bits(
            hwnd,
            (SS_LEFT | SS_CENTER | SS_RIGHT | SS_CENTERIMAGE) as i32,
            false,
        );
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
