//! `<Splitter>`: a native container that owns its panes and draws its handles.
//!
//! The core layout still emits window-absolute pane rectangles (the flat
//! hierarchy rule). The splitter consumes those, converts them to client
//! coordinates and, when the user has dragged a divider, overrides the
//! distribution with the manual boundary. Reparenting into the splitter is what
//! keeps the panes clipped and makes the gaps between them the splitter's own
//! paint surface, so the handles do not sit on top of the content.

use super::super::{support, Win32Backend};
use super::*;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, Rect};
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const HANDLE: i32 = 4;

#[derive(Default)]
struct SplitterState {
    horizontal: bool,
    panes: Vec<EltId>,
    rect: Rect,
    rects: HashMap<EltId, Rect>,
    manual: Option<i32>,
    dragging: bool,
}

thread_local! {
    static SPLITTERS: RefCell<HashMap<EltId, SplitterState>> = RefCell::new(HashMap::new());
    static PANES: RefCell<HashMap<EltId, EltId>> = RefCell::new(HashMap::new());
}

pub(crate) fn create(backend: &mut Win32Backend, id: EltId, parent: HWND) -> HWND {
    let hwnd = own_child(
        backend,
        parent,
        WS_VISIBLE | WS_CLIPCHILDREN,
        WINDOW_EX_STYLE(0),
    );
    backend
        .roles
        .insert(hwnd.0 as usize, super::super::Role::Splitter);
    SPLITTERS.with(|s| {
        s.borrow_mut().insert(
            id,
            SplitterState {
                horizontal: false,
                ..Default::default()
            },
        );
    });
    hwnd
}

/// Container panes keep their native children directly on the host (flat
/// hierarchy), so after geometry is committed each splitter's own HWND must be
/// lowered behind its host siblings or it paints over the entire window.
pub(crate) fn lower_all(backend: &Win32Backend) {
    let splitters: Vec<HWND> = backend
        .kinds
        .iter()
        .filter(|(_, kind)| **kind == crate::tree::WidgetKind::Splitter)
        .filter_map(|(id, _)| backend.widgets.get(id).copied())
        .collect();
    for hwnd in splitters {
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

pub(crate) fn add_child(backend: &mut Win32Backend, splitter: EltId, child: EltId, hwnd: HWND) {
    PANES.with(|p| p.borrow_mut().insert(child, splitter));
    SPLITTERS.with(|s| {
        if let Some(state) = s.borrow_mut().get_mut(&splitter) {
            if !state.panes.contains(&child) {
                state.panes.push(child);
            }
        }
    });
    if !hwnd.0.is_null() {
        if let Some(&table_hwnd) = backend.widgets.get(&splitter) {
            unsafe {
                let _ = SetParent(hwnd, Some(table_hwnd));
            }
        }
    }
}

pub(crate) fn is_pane(id: EltId) -> bool {
    PANES.with(|p| p.borrow().contains_key(&id))
}

pub(crate) fn layout_child(backend: &mut Win32Backend, id: EltId, rect: Rect) {
    let Some(splitter) = PANES.with(|p| p.borrow().get(&id).copied()) else {
        return;
    };
    let Some(&hwnd) = backend.widgets.get(&id) else {
        // Container pane: record its rect so the handle sits in the gap, while
        // its flat-hierarchy descendants keep their host-relative layout.
        SPLITTERS.with(|s| {
            if let Some(state) = s.borrow_mut().get_mut(&splitter) {
                state.rects.insert(id, rect);
            }
        });
        return;
    };
    let scale = backend.scale();
    let (local, splitter_rect) = SPLITTERS.with(|s| {
        let mut s = s.borrow_mut();
        let Some(state) = s.get_mut(&splitter) else {
            return (rect, Rect::default());
        };
        state.rects.insert(id, rect);
        let sr = state.rect;
        let mut local = Rect {
            x: rect.x - sr.x,
            y: rect.y - sr.y,
            width: rect.width,
            height: rect.height,
        };
        if state.panes.len() == 2 {
            if let Some(pos) = state.manual {
                let first = state.panes[0] == id;
                if state.horizontal {
                    if first {
                        local = Rect {
                            x: 0,
                            y: 0,
                            width: (pos - HANDLE / 2).max(0),
                            height: sr.height,
                        };
                    } else {
                        local = Rect {
                            x: pos + HANDLE / 2,
                            y: 0,
                            width: (sr.width - pos - HANDLE / 2).max(0),
                            height: sr.height,
                        };
                    }
                } else if first {
                    local = Rect {
                        x: 0,
                        y: 0,
                        width: sr.width,
                        height: (pos - HANDLE / 2).max(0),
                    };
                } else {
                    local = Rect {
                        x: 0,
                        y: pos + HANDLE / 2,
                        width: sr.width,
                        height: (sr.height - pos - HANDLE / 2).max(0),
                    };
                }
            }
        }
        (local, sr)
    });
    let _ = splitter_rect;
    let r = support::rect_to_native(local, scale);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            r.left,
            r.top,
            (r.right - r.left).max(0),
            (r.bottom - r.top).max(0),
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW,
        );
    }
}

pub(crate) fn apply(
    _backend: &mut Win32Backend,
    id: EltId,
    _hwnd: HWND,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Orientation, PropValue::Bool(horizontal)) => {
            SPLITTERS.with(|s| {
                if let Some(state) = s.borrow_mut().get_mut(&id) {
                    state.horizontal = *horizontal;
                    state.manual = None;
                }
            });
            true
        }
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            SPLITTERS.with(|s| {
                if let Some(state) = s.borrow_mut().get_mut(&id) {
                    state.rect = *rect;
                }
            });
            false
        }
        _ => false,
    }
}

pub(crate) fn on_size(_backend: &mut Win32Backend, _id: EltId, _hwnd: HWND) {}

pub(crate) fn forget(_backend: &mut Win32Backend, id: EltId) {
    PANES.with(|p| {
        p.borrow_mut().retain(|_, owner| *owner != id);
    });
    SPLITTERS.with(|s| {
        s.borrow_mut().remove(&id);
    });
}

pub(crate) fn paint(backend: &Win32Backend, hwnd: HWND) -> LRESULT {
    let Some(&id) = backend.hwnd_ids.get(&(hwnd.0 as usize)) else {
        return LRESULT(0);
    };
    let scale = support::scale_of(hwnd);
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        FillRect(hdc, &r, GetSysColorBrush(COLOR_BTNFACE));
        let (horizontal, pos) = SPLITTERS.with(|s| {
            let s = s.borrow();
            let Some(state) = s.get(&id) else {
                return (true, 0);
            };
            let pos = state.manual.unwrap_or_else(|| {
                if state.panes.len() >= 2 {
                    let first = state.panes[0];
                    let rect = state.rects.get(&first).copied().unwrap_or_default();
                    if state.horizontal {
                        rect.x + rect.width - state.rect.x
                    } else {
                        rect.y + rect.height - state.rect.y
                    }
                } else {
                    (if state.horizontal { r.right } else { r.bottom }) / 2
                }
            });
            (state.horizontal, pos)
        });
        let thickness = support::logical_to_physical(HANDLE, scale).max(2);
        let handle = if horizontal {
            RECT {
                left: support::logical_to_physical(pos, scale) - thickness / 2,
                top: 0,
                right: support::logical_to_physical(pos, scale) + thickness / 2,
                bottom: r.bottom,
            }
        } else {
            RECT {
                left: 0,
                top: support::logical_to_physical(pos, scale) - thickness / 2,
                right: r.right,
                bottom: support::logical_to_physical(pos, scale) + thickness / 2,
            }
        };
        FillRect(hdc, &handle, GetSysColorBrush(COLOR_3DSHADOW));
        let _ = EndPaint(hwnd, &ps);
    }
    LRESULT(0)
}

fn hit_handle(id: EltId, hwnd: HWND, x: i32, y: i32) -> bool {
    let scale = support::scale_of(hwnd);
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
    }
    let (horizontal, pos) = SPLITTERS.with(|s| {
        let s = s.borrow();
        let Some(state) = s.get(&id) else {
            return (true, 0);
        };
        let pos = state.manual.unwrap_or_else(|| {
            if state.panes.len() >= 2 {
                let first = state.panes[0];
                let rect = state.rects.get(&first).copied().unwrap_or_default();
                if state.horizontal {
                    rect.x + rect.width - state.rect.x
                } else {
                    rect.y + rect.height - state.rect.y
                }
            } else {
                (if state.horizontal { r.right } else { r.bottom }) / 2
            }
        });
        (state.horizontal, pos)
    });
    let p = support::logical_to_physical(pos, scale);
    let half = support::logical_to_physical(HANDLE / 2 + 2, scale).max(3);
    if horizontal {
        (x - p).abs() <= half
    } else {
        (y - p).abs() <= half
    }
}

pub(crate) fn on_message(
    backend: &mut Win32Backend,
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(&id) = backend.hwnd_ids.get(&(hwnd.0 as usize)) else {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    match msg {
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xffff) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
            if hit_handle(id, hwnd, x, y) {
                SPLITTERS.with(|s| {
                    if let Some(state) = s.borrow_mut().get_mut(&id) {
                        state.dragging = true;
                    }
                });
                unsafe {
                    SetCapture(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let dragging =
                SPLITTERS.with(|s| s.borrow().get(&id).map(|s| s.dragging).unwrap_or(false));
            if dragging {
                let x = (lparam.0 & 0xffff) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
                let scale = support::scale_of(hwnd);
                let mut r = RECT::default();
                unsafe {
                    let _ = GetClientRect(hwnd, &mut r);
                }
                let (horizontal, limit) = SPLITTERS.with(|s| {
                    let s = s.borrow();
                    (
                        s.get(&id).map(|s| s.horizontal).unwrap_or(true),
                        s.get(&id)
                            .map(|s| if s.horizontal { r.right } else { r.bottom })
                            .unwrap_or(0),
                    )
                });
                let value = if horizontal {
                    support::physical_to_logical(x, scale)
                } else {
                    support::physical_to_logical(y, scale)
                }
                .clamp(8, support::physical_to_logical(limit, scale) - 8);
                SPLITTERS.with(|s| {
                    if let Some(state) = s.borrow_mut().get_mut(&id) {
                        state.manual = Some(value);
                    }
                });
                relayout_panes(backend, id);
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let dragging =
                SPLITTERS.with(|s| s.borrow().get(&id).map(|s| s.dragging).unwrap_or(false));
            if dragging {
                SPLITTERS.with(|s| {
                    if let Some(state) = s.borrow_mut().get_mut(&id) {
                        state.dragging = false;
                    }
                });
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let horizontal =
                SPLITTERS.with(|s| s.borrow().get(&id).map(|s| s.horizontal).unwrap_or(true));
            unsafe {
                let cursor = LoadCursorW(None, if horizontal { IDC_SIZEWE } else { IDC_SIZENS })
                    .unwrap_or_default();
                SetCursor(Some(cursor));
            }
            LRESULT(1)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn relayout_panes(backend: &mut Win32Backend, id: EltId) {
    let panes = SPLITTERS.with(|s| {
        s.borrow()
            .get(&id)
            .map(|s| s.panes.clone())
            .unwrap_or_default()
    });
    for pane in panes {
        let rect = SPLITTERS.with(|s| {
            s.borrow()
                .get(&id)
                .and_then(|s| s.rects.get(&pane).copied())
        });
        if let Some(rect) = rect {
            layout_child(backend, pane, rect);
        }
    }
}
