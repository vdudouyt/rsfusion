//! Small modal prompts: text/password, integer, floating point and item choice.
//!
//! These are ordinary top-level windows with the stock STATIC/EDIT/COMBOBOX/
//! BUTTON controls. The modal loop is hand-rolled because the prompt is not part
//! of a view tree; `IsDialogMessageW` supplies Tab, Enter and Esc behaviour.

use super::super::{sm, support, window, Win32Backend};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;

struct Parts {
    prompt: HWND,
    edit: HWND,
    combo: HWND,
    ok: HWND,
    cancel: HWND,
}

fn wide(s: &str) -> Vec<u16> {
    support::wide(s)
}

fn child(
    backend: &Win32Backend,
    parent: HWND,
    class: PCWSTR,
    text: &str,
    style: WINDOW_STYLE,
) -> HWND {
    let t = wide(text);
    unsafe {
        CreateWindowExW(
            WS_EX_CLIENTEDGE,
            class,
            PCWSTR(t.as_ptr()),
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
        .expect("input prompt child")
    }
}

fn build(
    backend: &mut Win32Backend,
    title: &str,
    label: &str,
    items: Option<(&[String], usize, bool)>,
    password: bool,
    initial: &str,
) -> Parts {
    let parent = backend.current_top();
    let scale = support::scale_of(parent);
    let lw = support::logical_to_physical(380, scale);
    let lh = support::logical_to_physical(150, scale);
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPSIBLINGS;
    let ex = WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT;
    let mut r = RECT {
        left: 0,
        top: 0,
        right: lw,
        bottom: lh,
    };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut r, style, false, ex, (scale * 96.0) as u32);
    }
    let outer_w = r.right - r.left;
    let outer_h = r.bottom - r.top;
    let mut pr = RECT::default();
    unsafe {
        let _ = GetWindowRect(parent, &mut pr);
    }
    let x = pr.left + ((pr.right - pr.left) - outer_w) / 2;
    let y = pr.top + ((pr.bottom - pr.top) - outer_h) / 2;
    let t = wide(title);
    let prompt = unsafe {
        CreateWindowExW(
            ex,
            window::class_ptr(),
            PCWSTR(t.as_ptr()),
            style,
            x,
            y,
            outer_w,
            outer_h,
            Some(parent),
            None,
            Some(backend.hinstance),
            None,
        )
        .expect("input prompt")
    };
    let px = |v: i32| support::logical_to_physical(v, scale);
    let label_hwnd = child(backend, prompt, WC_STATIC, label, WINDOW_STYLE(0));
    let (edit, combo) = if let Some((items, current, editable)) = items {
        let combo_style = if editable {
            CBS_DROPDOWN
        } else {
            CBS_DROPDOWNLIST
        };
        let combo = child(
            backend,
            prompt,
            WC_COMBOBOX,
            "",
            WINDOW_STYLE(combo_style as u32) | WS_VSCROLL,
        );
        for item in items {
            let w = wide(item);
            sm(combo, CB_ADDSTRING, WPARAM(0), LPARAM(w.as_ptr() as isize));
        }
        sm(
            combo,
            CB_SETCURSEL,
            WPARAM(current.min(items.len().saturating_sub(1))),
            LPARAM(0),
        );
        (HWND::default(), combo)
    } else {
        let edit_style = ES_AUTOHSCROLL | if password { ES_PASSWORD } else { 0 };
        let edit = child(
            backend,
            prompt,
            WC_EDIT,
            initial,
            WINDOW_STYLE(edit_style as u32),
        );
        (edit, HWND::default())
    };
    let ok = child(
        backend,
        prompt,
        WC_BUTTON,
        "OK",
        WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
    );
    let cancel = child(
        backend,
        prompt,
        WC_BUTTON,
        "Cancel",
        WINDOW_STYLE(BS_PUSHBUTTON as u32),
    );
    unsafe {
        let _ = SetWindowPos(
            label_hwnd,
            None,
            px(14),
            px(14),
            px(340),
            px(20),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let field = if edit.0.is_null() { combo } else { edit };
        let _ = SetWindowPos(
            field,
            None,
            px(14),
            px(40),
            px(340),
            px(24),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let _ = SetWindowPos(
            ok,
            None,
            px(210),
            px(82),
            px(70),
            px(26),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let _ = SetWindowPos(
            cancel,
            None,
            px(288),
            px(82),
            px(70),
            px(26),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let font = backend.font_for(prompt);
        for h in [prompt, label_hwnd, edit, combo, ok, cancel] {
            if !h.0.is_null() {
                sm(h, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
            }
        }
    }
    if backend.snapshot_path.is_some() {
        let delay = std::env::var("WIDGETLAB_SNAPSHOT_DELAY")
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(600);
        unsafe {
            SetTimer(Some(prompt), super::super::TIMER_SNAPSHOT, delay, None);
        }
    }
    Parts {
        prompt,
        edit,
        combo,
        ok,
        cancel,
    }
}

fn run(backend: &Win32Backend, parts: &Parts) -> bool {
    let parent = backend.current_top();
    unsafe {
        let _ = EnableWindow(parent, false);
        let _ = ShowWindow(parts.prompt, SW_SHOW);
        let _ = SetForegroundWindow(parts.prompt);
        let field = if parts.edit.0.is_null() {
            parts.combo
        } else {
            parts.edit
        };
        let _ = SetFocus(Some(field));
    }
    let mut accepted = false;
    unsafe {
        let mut msg = MSG::default();
        while IsWindow(Some(parts.prompt)).as_bool() {
            if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                break;
            }
            if msg.message == WM_COMMAND {
                let code = support::hiword(msg.wParam.0);
                if code == BN_CLICKED {
                    if msg.lParam.0 as usize == parts.ok.0 as usize {
                        accepted = true;
                        break;
                    }
                    if msg.lParam.0 as usize == parts.cancel.0 as usize {
                        break;
                    }
                }
            }
            if msg.message == WM_TIMER {
                DispatchMessageW(&msg);
                continue;
            }
            if !IsDialogMessageW(parts.prompt, &msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let _ = EnableWindow(parent, true);
        let _ = DestroyWindow(parts.prompt);
        let _ = SetForegroundWindow(parent);
    }
    accepted
}

pub(crate) fn text(
    backend: &mut Win32Backend,
    title: &str,
    label: &str,
    initial: &str,
    password: bool,
) -> Option<String> {
    let parts = build(backend, title, label, None, password, initial);
    if run(backend, &parts) {
        let len = unsafe { GetWindowTextLengthW(parts.edit) }.max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        let n = unsafe { GetWindowTextW(parts.edit, &mut buf) }.max(0) as usize;
        Some(String::from_utf16_lossy(&buf[..n]))
    } else {
        None
    }
}

pub(crate) fn int(
    backend: &mut Win32Backend,
    title: &str,
    label: &str,
    initial: i64,
    min: i64,
    max: i64,
    _step: i64,
) -> Option<i64> {
    let parts = build(backend, title, label, None, false, &initial.to_string());
    if run(backend, &parts) {
        let len = unsafe { GetWindowTextLengthW(parts.edit) }.max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        let n = unsafe { GetWindowTextW(parts.edit, &mut buf) }.max(0) as usize;
        let s = String::from_utf16_lossy(&buf[..n]);
        s.trim().parse::<i64>().ok().map(|v| v.clamp(min, max))
    } else {
        None
    }
}

pub(crate) fn double(
    backend: &mut Win32Backend,
    title: &str,
    label: &str,
    initial: f64,
    min: f64,
    max: f64,
    decimals: i32,
) -> Option<f64> {
    let seed = format!("{initial:.width$}", width = decimals.max(0) as usize);
    let parts = build(backend, title, label, None, false, &seed);
    if run(backend, &parts) {
        let len = unsafe { GetWindowTextLengthW(parts.edit) }.max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        let n = unsafe { GetWindowTextW(parts.edit, &mut buf) }.max(0) as usize;
        let s = String::from_utf16_lossy(&buf[..n]);
        s.trim().parse::<f64>().ok().map(|v| v.clamp(min, max))
    } else {
        None
    }
}

pub(crate) fn item(
    backend: &mut Win32Backend,
    title: &str,
    label: &str,
    items: &[String],
    current: usize,
    editable: bool,
) -> Option<usize> {
    let parts = build(
        backend,
        title,
        label,
        Some((items, current, editable)),
        false,
        "",
    );
    if run(backend, &parts) {
        let sel = sm(parts.combo, CB_GETCURSEL, WPARAM(0), LPARAM(0));
        (sel.0 >= 0).then_some(sel.0 as usize)
    } else {
        None
    }
}
