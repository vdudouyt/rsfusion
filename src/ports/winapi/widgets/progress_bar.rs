use super::super::Win32Backend;
use super::*;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn create(backend: &Win32Backend, _id: EltId, parent: HWND) -> HWND {
    let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(PBS_SMOOTH);
    let hwnd = super::stock_child(backend, parent, PROGRESS_CLASSW, style, WINDOW_EX_STYLE(0));
    send(hwnd, PBM_SETRANGE32, 0, 100);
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
            backend.progress_values.insert(id, *v);
            send(hwnd, PBM_SETPOS, (*v).clamp(0, 100) as usize, 0);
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
