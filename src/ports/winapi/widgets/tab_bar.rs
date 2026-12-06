use super::super::{support, Win32Backend};
use super::*;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use windows::core::PWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn create(backend: &Win32Backend, _id: EltId, parent: HWND) -> HWND {
    let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(TCS_HOTTRACK);
    super::stock_child(backend, parent, WC_TABCONTROL, style, WINDOW_EX_STYLE(0))
}

pub(crate) fn apply(
    backend: &mut Win32Backend,
    id: EltId,
    hwnd: HWND,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Tabs, PropValue::Options(tabs)) => {
            send(hwnd, TCM_DELETEALLITEMS, 0, 0);
            for (i, tab) in tabs.iter().enumerate() {
                let mut buf = support::wide(tab);
                let mut item = TCITEMW {
                    mask: TCIF_TEXT,
                    pszText: PWSTR(buf.as_mut_ptr()),
                    cchTextMax: buf.len() as i32,
                    ..Default::default()
                };
                send(hwnd, TCM_INSERTITEMW, i, &mut item as *mut _ as isize);
            }
            if let Some(&index) = backend.tab_selected.get(&id) {
                send(hwnd, TCM_SETCURSEL, index as usize, 0);
            } else {
                send(hwnd, TCM_SETCURSEL, 0, 0);
            }
            true
        }
        (PropKind::SelectedIndex, PropValue::Int(index)) => {
            let index = (*index).max(0) as i32;
            backend.tab_selected.insert(id, index);
            send(hwnd, TCM_SETCURSEL, index as usize, 0);
            true
        }
        _ => false,
    }
}
