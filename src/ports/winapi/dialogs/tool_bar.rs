//! A lightweight native toolbar.
//!
//! The stock `ToolbarWindow32` leaves its background undefined when themed and
//! composed, so this port uses a plain child window with real BUTTON children.
//! That keeps the toolbar colour under our control, gives the buttons the same
//! Common Controls 6.0 look as the rest of the window, and makes the click path
//! a normal `WM_COMMAND`.

use super::super::{icons, sm, support, Win32Backend};
use crate::toolbar::ToolBarConfig;
use crate::tree::{EltId, Event};
use std::cell::RefCell;
use std::collections::HashMap;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const HEIGHT: i32 = 32;

struct Button {
    hwnd: HWND,
    action: Option<String>,
    separator: bool,
    width: i32,
}

struct State {
    root: EltId,
    buttons: Vec<Button>,
}

thread_local! {
    static BARS: RefCell<HashMap<usize, State>> = RefCell::new(HashMap::new());
}

fn child(
    backend: &Win32Backend,
    parent: HWND,
    class: PCWSTR,
    text: &str,
    style: WINDOW_STYLE,
) -> HWND {
    let t = support::wide(text);
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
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
        .expect("toolbar child")
    }
}

pub(crate) fn install(backend: &mut Win32Backend, root: EltId, config: &ToolBarConfig) {
    let empty = support::wide("");
    let toolbar = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            super::super::window::class_ptr(),
            PCWSTR(empty.as_ptr()),
            WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            Some(backend.main),
            None,
            Some(backend.hinstance),
            None,
        )
        .expect("CreateWindowExW(toolbar) failed")
    };
    backend
        .roles
        .insert(toolbar.0 as usize, super::super::Role::ToolBar);
    let mut buttons = Vec::new();
    for item in &config.items {
        if item.separator {
            let hwnd = child(
                backend,
                toolbar,
                WC_STATIC,
                "",
                WINDOW_STYLE(super::super::widgets::SS_ETCHEDVERT as u32),
            );
            buttons.push(Button {
                hwnd,
                action: None,
                separator: true,
                width: 7,
            });
            continue;
        }
        let checkable = item.checked.is_some();
        let style = if checkable {
            WINDOW_STYLE(BS_AUTOCHECKBOX as u32)
        } else {
            WINDOW_STYLE(BS_PUSHBUTTON as u32)
        };
        let label = item.label.clone();
        let hwnd = child(backend, toolbar, WC_BUTTON, &label, style | WS_TABSTOP);
        backend.apply_control_font(hwnd);
        if item.checked == Some(true) {
            sm(hwnd, BM_SETCHECK, WPARAM(BST_CHECKED.0 as usize), LPARAM(0));
        }
        let mut icon_width = 0;
        if let Some(name) = &item.icon {
            if let Some(image) = crate::icon::icon_bytes(name).and_then(icons::Rgba::from_png) {
                if let Some(icon) = image.to_icon() {
                    sm(
                        hwnd,
                        BM_SETIMAGE,
                        WPARAM(IMAGE_ICON.0 as usize),
                        LPARAM(icon.0 as isize),
                    );
                    backend.window_icons.push(icon);
                    icon_width = 22;
                }
            }
        }
        let width = {
            let mut size = windows::Win32::Foundation::SIZE::default();
            let dc = unsafe { GetDC(Some(hwnd)) };
            let font = backend.font_for(hwnd);
            unsafe {
                let old = SelectObject(dc, HGDIOBJ(font.0));
                let text = support::wide(&format!("  {label}  "));
                let _ = GetTextExtentPoint32W(dc, &text[..text.len() - 1], &mut size);
                SelectObject(dc, old);
                ReleaseDC(Some(hwnd), dc);
            }
            (size.cx + 18 + icon_width).max(48)
        };
        buttons.push(Button {
            hwnd,
            action: item.action.clone(),
            separator: false,
            width,
        });
    }
    let toolbar_width = if config.hidden {
        0
    } else {
        buttons.iter().map(|b| b.width).sum::<i32>() + 8
    };
    BARS.with(|b| {
        b.borrow_mut()
            .insert(toolbar.0 as usize, State { root, buttons });
    });
    backend.toolbar = Some(toolbar);
    backend.toolbar_width = toolbar_width;
    backend.toolbar_height = if config.hidden {
        unsafe {
            let _ = ShowWindow(toolbar, SW_HIDE);
        }
        0
    } else {
        support::logical_to_physical(HEIGHT, support::scale_of(backend.main))
    };
    layout(backend);
    super::super::window::resize_host(backend);
}

pub(crate) fn layout(backend: &Win32Backend) {
    let Some(toolbar) = backend.toolbar else {
        return;
    };
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(backend.main, &mut r);
    }
    let scale = support::scale_of(backend.main);
    let height = support::logical_to_physical(HEIGHT, scale);
    unsafe {
        let _ = SetWindowPos(
            toolbar,
            None,
            0,
            0,
            r.right - r.left,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    let buttons = BARS.with(|b| {
        b.borrow()
            .get(&(toolbar.0 as usize))
            .map(|s| {
                s.buttons
                    .iter()
                    .map(|b| (b.hwnd, b.separator, b.width))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    });
    let mut x = support::logical_to_physical(4, scale);
    let h = (height - support::logical_to_physical(4, scale)).max(1);
    let y = support::logical_to_physical(2, scale);
    for (hwnd, separator, width) in buttons {
        let w = support::logical_to_physical(width, scale);
        unsafe {
            let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        if separator {
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    x,
                    support::logical_to_physical(4, scale),
                    support::logical_to_physical(2, scale).max(1),
                    (height - support::logical_to_physical(8, scale)).max(1),
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
        x += w;
    }
}

pub(crate) fn paint(_backend: &Win32Backend, hwnd: HWND) -> windows::Win32::Foundation::LRESULT {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        FillRect(hdc, &r, GetSysColorBrush(COLOR_BTNFACE));
        let _ = EndPaint(hwnd, &ps);
    }
    windows::Win32::Foundation::LRESULT(0)
}

pub(crate) fn on_command(backend: &mut Win32Backend, hwnd: HWND, wparam: WPARAM, lparam: LPARAM) {
    if support::hiword(wparam.0) != BN_CLICKED {
        return;
    }
    let child = HWND(lparam.0 as *mut core::ffi::c_void);
    let found = BARS.with(|b| {
        b.borrow().get(&(hwnd.0 as usize)).and_then(|s| {
            s.buttons
                .iter()
                .find(|b| b.hwnd.0 as usize == child.0 as usize)
                .map(|b| (b.action.clone(), s.root))
        })
    });
    if let Some((Some(action), root)) = found {
        backend.fire_event(root, Event::MenuAction(action));
    }
}
