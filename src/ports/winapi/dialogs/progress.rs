//! Modeless progress windows.

use super::super::{sm, support, window, Win32Backend};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows::Win32::UI::WindowsAndMessaging::*;

struct State {
    hwnd: HWND,
    label: HWND,
    bar: HWND,
    cancel_button: HWND,
    cancelled: bool,
}

thread_local! {
    static DIALOGS: RefCell<HashMap<u64, State>> = RefCell::new(HashMap::new());
    static BY_HWND: RefCell<HashMap<usize, u64>> = RefCell::new(HashMap::new());
    static NEXT: Cell<u64> = const { Cell::new(1) };
}

fn child(backend: &Win32Backend, parent: HWND, class: PCWSTR, style: WINDOW_STYLE) -> HWND {
    let empty = support::wide("");
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            PCWSTR(empty.as_ptr()),
            style | WS_CHILD | WS_VISIBLE,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(backend.hinstance),
            None,
        )
        .expect("progress child")
    }
}

pub(crate) fn open(
    backend: &mut Win32Backend,
    title: &str,
    label: &str,
    min: i64,
    max: i64,
    cancelable: bool,
) -> u64 {
    let parent = backend.current_top();
    let scale = support::scale_of(parent);
    let lw = support::logical_to_physical(360, scale);
    let lh = support::logical_to_physical(130, scale);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPSIBLINGS;
    let ex = WS_EX_DLGMODALFRAME;
    let mut r = RECT {
        left: 0,
        top: 0,
        right: lw,
        bottom: lh,
    };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut r, style, false, ex, (scale * 96.0) as u32);
    }
    let mut pr = RECT::default();
    unsafe {
        let _ = GetWindowRect(parent, &mut pr);
    }
    let x = pr.left + ((pr.right - pr.left) - (r.right - r.left)) / 2;
    let y = pr.top + ((pr.bottom - pr.top) - (r.bottom - r.top)) / 2;
    let t = support::wide(title);
    let hwnd = unsafe {
        CreateWindowExW(
            ex,
            window::class_ptr(),
            PCWSTR(t.as_ptr()),
            style,
            x,
            y,
            r.right - r.left,
            r.bottom - r.top,
            Some(parent),
            None,
            Some(backend.hinstance),
            None,
        )
        .expect("progress window")
    };
    backend
        .roles
        .insert(hwnd.0 as usize, super::super::Role::ProgressDialog);
    let px = |v: i32| support::logical_to_physical(v, scale);
    let label_hwnd = child(backend, hwnd, WC_STATIC, WINDOW_STYLE(0));
    let bar = child(backend, hwnd, PROGRESS_CLASSW, WINDOW_STYLE(PBS_SMOOTH));
    let cancel_button = if cancelable {
        child(backend, hwnd, WC_BUTTON, WINDOW_STYLE(BS_PUSHBUTTON as u32))
    } else {
        HWND::default()
    };
    let font = backend.font_for(hwnd);
    unsafe {
        let _ = SetWindowPos(
            label_hwnd,
            None,
            px(14),
            px(14),
            px(330),
            px(20),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let _ = SetWindowPos(
            bar,
            None,
            px(14),
            px(42),
            px(330),
            px(22),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        if !cancel_button.0.is_null() {
            let _ = SetWindowPos(
                cancel_button,
                None,
                px(274),
                px(78),
                px(70),
                px(26),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            let c = support::wide("Cancel");
            let _ = SetWindowTextW(cancel_button, PCWSTR(c.as_ptr()));
        }
        let l = support::wide(label);
        let _ = SetWindowTextW(label_hwnd, PCWSTR(l.as_ptr()));
        for h in [label_hwnd, bar, cancel_button] {
            if !h.0.is_null() {
                sm(h, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
            }
        }
        sm(
            bar,
            PBM_SETRANGE32,
            WPARAM(min.clamp(0, i32::MAX as i64) as usize),
            LPARAM(max.clamp(0, i32::MAX as i64) as isize),
        );
        sm(bar, PBM_SETPOS, WPARAM(min.max(0) as usize), LPARAM(0));
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
    let id = NEXT.with(|n| {
        let id = n.get();
        n.set(id.wrapping_add(1).max(1));
        id
    });
    BY_HWND.with(|m| m.borrow_mut().insert(hwnd.0 as usize, id));
    DIALOGS.with(|d| {
        d.borrow_mut().insert(
            id,
            State {
                hwnd,
                label: label_hwnd,
                bar,
                cancel_button,
                cancelled: false,
            },
        )
    });
    id
}

pub(crate) fn set_value(id: u64, value: i64, label: &str) {
    DIALOGS.with(|d| {
        let d = d.borrow();
        let Some(state) = d.get(&id) else {
            return;
        };
        unsafe {
            sm(
                state.bar,
                PBM_SETPOS,
                WPARAM(value.max(0) as usize),
                LPARAM(0),
            );
            if !label.is_empty() {
                let l = support::wide(label);
                let _ = SetWindowTextW(state.label, PCWSTR(l.as_ptr()));
            }
        }
    });
}

pub(crate) fn cancelled(id: u64) -> bool {
    DIALOGS.with(|d| d.borrow().get(&id).map(|s| s.cancelled).unwrap_or(false))
}

pub(crate) fn close(id: u64) -> bool {
    let state = DIALOGS.with(|d| d.borrow_mut().remove(&id));
    let Some(state) = state else {
        return false;
    };
    BY_HWND.with(|m| m.borrow_mut().remove(&(state.hwnd.0 as usize)));
    unsafe {
        let _ = DestroyWindow(state.hwnd);
    }
    state.cancelled
}

pub(crate) fn on_command(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) {
    let id = BY_HWND.with(|m| m.borrow().get(&(hwnd.0 as usize)).copied());
    let Some(id) = id else {
        return;
    };
    if support::hiword(wparam.0) != BN_CLICKED {
        return;
    }
    DIALOGS.with(|d| {
        if let Some(state) = d.borrow_mut().get_mut(&id) {
            if lparam.0 as usize == state.cancel_button.0 as usize {
                state.cancelled = true;
            }
        }
    });
}

pub(crate) fn on_close(hwnd: HWND) {
    let id = BY_HWND.with(|m| m.borrow().get(&(hwnd.0 as usize)).copied());
    if let Some(id) = id {
        DIALOGS.with(|d| {
            if let Some(state) = d.borrow_mut().get_mut(&id) {
                state.cancelled = true;
            }
        });
        let _ = close(id);
    }
}

pub(crate) fn close_all() {
    let ids: Vec<u64> = DIALOGS.with(|d| d.borrow().keys().copied().collect());
    for id in ids {
        let _ = close(id);
    }
}
