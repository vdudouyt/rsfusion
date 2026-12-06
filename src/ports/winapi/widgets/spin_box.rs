//! Integer and floating-point spin boxes.
//!
//! A spin box is a plain container with an edit control and an up-down control.
//! The container is what layout moves; the module keeps the two children
//! arranged along its right edge. The up-down is buddy-linked to the edit, so
//! its arrows update the text and the usual `EN_CHANGE` path reports the value
//! exactly once.

use super::super::{Role, SpinParts, Win32Backend};
use super::*;
use crate::tree::{EltId, Event, WidgetKind};
use crate::types::{PropKind, PropValue};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn create(backend: &mut Win32Backend, id: EltId, parent: HWND, double: bool) -> HWND {
    let comp = own_child(backend, parent, WS_VISIBLE | WS_TABSTOP, WINDOW_EX_STYLE(0));
    backend.roles.insert(
        comp.0 as usize,
        if double { Role::DoubleSpin } else { Role::Spin },
    );
    let edit = super::stock_child(
        backend,
        comp,
        WC_EDIT,
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(ES_RIGHT as u32),
        WINDOW_EX_STYLE(0),
    );
    let updown = super::stock_child(
        backend,
        comp,
        UPDOWN_CLASSW,
        WS_CHILD
            | WS_VISIBLE
            | WINDOW_STYLE((UDS_ALIGNRIGHT | UDS_ARROWKEYS | UDS_SETBUDDYINT) as u32),
        WINDOW_EX_STYLE(0),
    );
    send(updown, UDM_SETBUDDY, edit.0 as usize, 0);
    send(updown, UDM_SETRANGE32, 0, 100);
    backend.hwnd_ids.insert(edit.0 as usize, id);
    backend.hwnd_ids.insert(updown.0 as usize, id);
    backend.spin_parts.insert(id, SpinParts { edit, updown });
    backend.texts.insert(id, "0".to_string());
    super::set_text_normal(edit, "0");
    backend.apply_control_font(edit);
    layout(backend, id, comp);
    let _ = double;
    comp
}

pub(crate) fn layout(backend: &mut Win32Backend, id: EltId, comp: HWND) {
    let Some(parts) = backend.spin_parts.get(&id) else {
        return;
    };
    let (edit, updown) = (parts.edit, parts.updown);
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(comp, &mut r);
    }
    let w = (r.right - r.left).max(0);
    let h = (r.bottom - r.top).max(0);
    let up_w = unsafe { GetSystemMetrics(SM_CXVSCROLL) };
    unsafe {
        let _ = SetWindowPos(
            edit,
            None,
            0,
            0,
            (w - up_w).max(0),
            h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let _ = SetWindowPos(
            updown,
            None,
            (w - up_w).max(0),
            0,
            up_w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub(crate) fn paint(_backend: &Win32Backend, hwnd: HWND) -> windows::Win32::Foundation::LRESULT {
    // The edit and up-down cover the composite; only the sliver between them
    // would otherwise be unpainted.
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        FillRect(hdc, &r, GetSysColorBrush(COLOR_WINDOW));
        let _ = EndPaint(hwnd, &ps);
    }
    windows::Win32::Foundation::LRESULT(0)
}

fn set_text(backend: &mut Win32Backend, id: EltId, text: &str) {
    if let Some(parts) = backend.spin_parts.get(&id) {
        let edit = parts.edit;
        backend.set_text_silent(edit, text);
    }
    backend.texts.insert(id, text.to_string());
}

pub(crate) fn apply(
    backend: &mut Win32Backend,
    id: EltId,
    _hwnd: HWND,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let double = backend.kinds.get(&id) == Some(&WidgetKind::DoubleSpinBox);
    match (prop, value) {
        (PropKind::Value, PropValue::Int(v)) => {
            if !double {
                set_text(backend, id, &v.to_string());
            }
            true
        }
        (PropKind::Value, PropValue::Float(v)) => {
            if double {
                let decimals = backend.decimals.get(&id).copied().unwrap_or(2).max(0);
                set_text(
                    backend,
                    id,
                    &format!("{v:.width$}", width = decimals as usize),
                );
            }
            true
        }
        (PropKind::Min, PropValue::Int(v)) => {
            let e = backend.ranges.entry(id).or_insert((0, 100));
            e.0 = *v;
            let (lo, hi) = *e;
            if let Some(parts) = backend.spin_parts.get(&id) {
                send(parts.updown, UDM_SETRANGE32, lo as usize, hi as isize);
            }
            true
        }
        (PropKind::Max, PropValue::Int(v)) => {
            let e = backend.ranges.entry(id).or_insert((0, 100));
            e.1 = *v;
            let (lo, hi) = *e;
            if let Some(parts) = backend.spin_parts.get(&id) {
                send(parts.updown, UDM_SETRANGE32, lo as usize, hi as isize);
            }
            true
        }
        (PropKind::Min, PropValue::Float(v)) => {
            let e = backend.ranges.entry(id).or_insert((0, 100));
            e.0 = *v as i64;
            let (lo, hi) = *e;
            if let Some(parts) = backend.spin_parts.get(&id) {
                send(parts.updown, UDM_SETRANGE32, lo as usize, hi as isize);
            }
            true
        }
        (PropKind::Max, PropValue::Float(v)) => {
            let e = backend.ranges.entry(id).or_insert((0, 100));
            e.1 = *v as i64;
            let (lo, hi) = *e;
            if let Some(parts) = backend.spin_parts.get(&id) {
                send(parts.updown, UDM_SETRANGE32, lo as usize, hi as isize);
            }
            true
        }
        (PropKind::Decimals, PropValue::Int(d)) => {
            backend.decimals.insert(id, *d as i32);
            if double {
                let text = backend.texts.get(&id).cloned().unwrap_or_default();
                if let Ok(v) = text.trim().parse::<f64>() {
                    let d = (*d as i32).max(0) as usize;
                    set_text(backend, id, &format!("{v:.d$}"));
                }
            }
            true
        }
        _ => false,
    }
}

pub(crate) fn on_command(backend: &mut Win32Backend, id: EltId, hwnd: HWND, code: u32) {
    if code != EN_CHANGE || backend.user_echo() {
        return;
    }
    let text = super::get_text(hwnd);
    let trimmed = text.trim();
    match backend.kinds.get(&id).copied() {
        Some(WidgetKind::SpinBox) => {
            if let Ok(v) = trimmed.parse::<i64>() {
                backend.texts.insert(id, text);
                backend.fire_event(id, Event::ValueChanged(v));
            }
        }
        Some(WidgetKind::DoubleSpinBox) => {
            if let Ok(v) = trimmed.parse::<f64>() {
                backend.texts.insert(id, text);
                backend.fire_event(id, Event::ValueChangedFloat(v));
            }
        }
        _ => {}
    }
}

pub(crate) fn on_notify(backend: &mut Win32Backend, id: EltId, _hwnd: HWND, code: u32) {
    if code == UDN_DELTAPOS {
        // The buddy edit receives EN_CHANGE and reports the value; doing it here
        // as well would deliver every arrow click twice.
        let _ = (backend, id);
    }
}

pub(crate) fn on_message(
    backend: &mut Win32Backend,
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    if let Some(&id) = backend.hwnd_ids.get(&(hwnd.0 as usize)) {
        if msg == WM_SIZE {
            layout(backend, id, hwnd);
            return windows::Win32::Foundation::LRESULT(0);
        }
        if let Some(parts) = backend.spin_parts.get(&id) {
            if hwnd == parts.edit && msg == WM_KEYDOWN {
                let vk = wparam.0 as u16;
                if vk == windows::Win32::UI::Input::KeyboardAndMouse::VK_UP.0
                    || vk == windows::Win32::UI::Input::KeyboardAndMouse::VK_DOWN.0
                {
                    // Let the up-down handle the arrow through its buddy.
                }
            }
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[allow(dead_code)]
fn maybe_clamp(v: f64, lo: i64, hi: i64) -> f64 {
    v.max(lo as f64).min(hi as f64)
}
