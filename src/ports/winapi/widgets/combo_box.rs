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
        | WINDOW_STYLE((CBS_DROPDOWNLIST | CBS_HASSTRINGS) as u32);
    super::stock_child(backend, parent, WC_COMBOBOX, style, WINDOW_EX_STYLE(0))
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
            send(hwnd, CB_RESETCONTENT, 0, 0);
            for opt in opts {
                let w = support::wide(opt);
                send(hwnd, CB_ADDSTRING, 0, w.as_ptr() as isize);
            }
            if let Some(text) = backend.texts.get(&id).cloned() {
                let w = support::wide(&text);
                send(hwnd, CB_SELECTSTRING, usize::MAX, w.as_ptr() as isize);
            } else {
                send(hwnd, CB_SETCURSEL, 0, 0);
            }
            true
        }
        (PropKind::Text, PropValue::Text(text)) => {
            backend.texts.insert(id, text.clone());
            let w = support::wide(text);
            send(hwnd, CB_SELECTSTRING, usize::MAX, w.as_ptr() as isize);
            true
        }
        _ => false,
    }
}
