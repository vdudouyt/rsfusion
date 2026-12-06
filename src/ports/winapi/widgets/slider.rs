use super::super::Win32Backend;
use super::*;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn create(backend: &Win32Backend, _id: EltId, parent: HWND) -> HWND {
    let style =
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE((TBS_HORZ | TBS_AUTOTICKS) as u32);
    super::stock_child(backend, parent, TRACKBAR_CLASSW, style, WINDOW_EX_STYLE(0))
}

pub(crate) fn apply(
    backend: &mut Win32Backend,
    id: EltId,
    hwnd: HWND,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Min, PropValue::Int(v)) => {
            let entry = backend.ranges.entry(id).or_insert((0, 100));
            entry.0 = *v;
            let (lo, hi) = *entry;
            send(hwnd, TBM_SETRANGEMIN, 1, lo as isize);
            send(hwnd, TBM_SETRANGEMAX, 1, hi as isize);
            true
        }
        (PropKind::Max, PropValue::Int(v)) => {
            let entry = backend.ranges.entry(id).or_insert((0, 100));
            entry.1 = *v;
            let (lo, hi) = *entry;
            send(hwnd, TBM_SETRANGEMIN, 1, lo as isize);
            send(hwnd, TBM_SETRANGEMAX, 1, hi as isize);
            true
        }
        (PropKind::Value, PropValue::Int(v)) => {
            send(hwnd, TBM_SETPOS, 1, *v as isize);
            true
        }
        _ => false,
    }
}
