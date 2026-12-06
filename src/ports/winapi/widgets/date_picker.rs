use super::super::{support, Win32Backend};
use super::*;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use windows::Win32::Foundation::{HWND, SYSTEMTIME};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn create(backend: &Win32Backend, _id: EltId, parent: HWND) -> HWND {
    let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(DTS_SHORTDATEFORMAT as u32);
    let hwnd = super::stock_child(
        backend,
        parent,
        DATETIMEPICK_CLASSW,
        style,
        WINDOW_EX_STYLE(0),
    );
    let fmt = support::wide("yyyy-MM-dd");
    send(hwnd, DTM_SETFORMATW, 0, fmt.as_ptr() as isize);
    let now = SYSTEMTIME {
        wYear: 2026,
        wMonth: 1,
        wDay: 1,
        ..Default::default()
    };
    send(
        hwnd,
        DTM_SETSYSTEMTIME,
        GDT_VALID.0 as usize,
        &now as *const _ as isize,
    );
    hwnd
}

pub(crate) fn apply(
    backend: &mut Win32Backend,
    id: EltId,
    hwnd: HWND,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    if let (PropKind::Text, PropValue::Text(text)) = (prop, value) {
        backend.texts.insert(id, text.clone());
        if let Some(st) = parse_date(text) {
            send(
                hwnd,
                DTM_SETSYSTEMTIME,
                GDT_VALID.0 as usize,
                &st as *const _ as isize,
            );
            return true;
        }
    }
    false
}

pub(crate) fn parse_date(text: &str) -> Option<SYSTEMTIME> {
    let mut parts = text.split('-');
    let year = parts.next()?.trim().parse().ok()?;
    let month = parts.next()?.trim().parse().ok()?;
    let day = parts.next()?.trim().parse().ok()?;
    Some(SYSTEMTIME {
        wYear: year,
        wMonth: month,
        wDay: day,
        ..Default::default()
    })
}
