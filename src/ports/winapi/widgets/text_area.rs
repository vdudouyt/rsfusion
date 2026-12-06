use super::super::Win32Backend;
use crate::tree::EltId;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn create(backend: &Win32Backend, _id: EltId, parent: HWND) -> HWND {
    let style = WS_CHILD
        | WS_VISIBLE
        | WS_TABSTOP
        | WS_VSCROLL
        | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN | ES_LEFT) as u32);
    super::stock_child(backend, parent, WC_EDIT, style, WS_EX_CLIENTEDGE)
}

pub(crate) fn apply(
    _backend: &mut Win32Backend,
    _id: EltId,
    _hwnd: HWND,
    _prop: crate::types::PropKind,
    _value: &crate::types::PropValue,
) -> bool {
    false
}
