use super::super::{support, Win32Backend};
use super::*;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn create(backend: &Win32Backend, _id: EltId, parent: HWND) -> HWND {
    let style = WS_CHILD
        | WS_VISIBLE
        | WS_TABSTOP
        | WS_VSCROLL
        | WINDOW_STYLE((LBS_NOTIFY | LBS_NOINTEGRALHEIGHT | LBS_HASSTRINGS) as u32);
    super::stock_child(backend, parent, WC_LISTBOX, style, WS_EX_CLIENTEDGE)
}

pub(crate) fn apply(
    backend: &mut Win32Backend,
    id: EltId,
    hwnd: HWND,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Options, PropValue::Options(opts)) => {
            backend.options.insert(id, opts.clone());
            send(hwnd, LB_RESETCONTENT, 0, 0);
            for opt in opts {
                let w = support::wide(opt);
                send(hwnd, LB_ADDSTRING, 0, w.as_ptr() as isize);
            }
            true
        }
        (PropKind::Selection, PropValue::Selection(rows)) => {
            send(hwnd, LB_SETSEL, 0, -1);
            for &row in rows {
                send(hwnd, LB_SETSEL, 1, row as isize);
            }
            if let Some(&row) = rows.first() {
                send(hwnd, LB_SETCARETINDEX, row, 0);
            }
            true
        }
        _ => false,
    }
}
