use super::super::Win32Backend;
use super::*;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, SelRange};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn create(backend: &Win32Backend, _id: EltId, parent: HWND) -> HWND {
    let style =
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE((ES_AUTOHSCROLL | ES_LEFT) as u32);
    super::stock_child(backend, parent, WC_EDIT, style, WS_EX_CLIENTEDGE)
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
