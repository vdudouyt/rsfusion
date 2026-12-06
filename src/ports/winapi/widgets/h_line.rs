use super::super::Win32Backend;
use super::*;
use crate::tree::EltId;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn create(backend: &Win32Backend, _id: EltId, parent: HWND) -> HWND {
    let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_ETCHEDHORZ as u32);
    super::stock_child(backend, parent, WC_STATIC, style, WINDOW_EX_STYLE(0))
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
