use super::super::{support, Win32Backend};
use super::*;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use windows::Win32::Foundation::{HWND, SYSTEMTIME};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn create(backend: &Win32Backend, _id: EltId, parent: HWND) -> HWND {
    let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(DTS_TIMEFORMAT as u32);
    let hwnd = super::stock_child(
        backend,
        parent,
        DATETIMEPICK_CLASSW,
        style,
        WINDOW_EX_STYLE(0),
    );
    let fmt = support::wide("HH:mm:ss");
    send(hwnd, DTM_SETFORMATW, 0, fmt.as_ptr() as isize);
    let now = SYSTEMTIME {
        wHour: 12,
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
        if let Some(st) = parse_time(text) {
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

pub(crate) fn parse_time(text: &str) -> Option<SYSTEMTIME> {
    let mut parts = text.split(':');
    let hour = parts.next()?.trim().parse().ok()?;
    let minute = parts.next()?.trim().parse().ok()?;
    let second = parts
        .next()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    Some(SYSTEMTIME {
        wHour: hour,
        wMinute: minute,
        wSecond: second,
        ..Default::default()
    })
}
