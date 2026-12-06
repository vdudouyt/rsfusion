use super::super::Win32Backend;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn vertical_style() -> WINDOW_STYLE {
    WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SBS_VERT as u32)
}

fn horizontal_style() -> WINDOW_STYLE {
    WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SBS_HORZ as u32)
}

fn make(backend: &Win32Backend, parent: HWND, horizontal: bool) -> HWND {
    super::stock_child(
        backend,
        parent,
        WC_SCROLLBAR,
        if horizontal {
            horizontal_style()
        } else {
            vertical_style()
        },
        WINDOW_EX_STYLE(0),
    )
}

pub(crate) fn create(backend: &Win32Backend, id: EltId, parent: HWND) -> HWND {
    // The declared orientation arrives as a property after creation; starting
    // vertical is the module's own default, exactly like the widget's.
    let hwnd = make(backend, parent, false);
    let _ = id;
    hwnd
}

fn is_horizontal(backend: &Win32Backend, id: EltId, _hwnd: HWND) -> bool {
    // `SBS_HORZ` is zero, so reading the style cannot distinguish the two
    // orientations; the module remembers the declared value instead.
    backend.orientations.get(&id).copied().unwrap_or(false)
}

fn apply_info(backend: &Win32Backend, id: EltId, hwnd: HWND) {
    let (lo, hi) = backend.ranges.get(&id).copied().unwrap_or((0, 100));
    let pos = backend
        .progress_values
        .get(&id)
        .copied()
        .unwrap_or(lo)
        .clamp(lo, hi);
    let page = backend.page_steps.get(&id).copied().unwrap_or(0);
    let si = SCROLLINFO {
        cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
        fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
        nMin: lo as i32,
        nMax: hi as i32,
        nPage: page.max(0) as u32,
        nPos: pos as i32,
        ..Default::default()
    };
    unsafe {
        SetScrollInfo(hwnd, SB_CTL, &si, true);
    }
}

pub(crate) fn apply(
    backend: &mut Win32Backend,
    id: EltId,
    hwnd: HWND,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Min, PropValue::Int(v)) => {
            let e = backend.ranges.entry(id).or_insert((0, 100));
            e.0 = *v;
            apply_info(backend, id, hwnd);
            true
        }
        (PropKind::Max, PropValue::Int(v)) => {
            let e = backend.ranges.entry(id).or_insert((0, 100));
            e.1 = *v;
            apply_info(backend, id, hwnd);
            true
        }
        (PropKind::Value, PropValue::Int(v)) => {
            backend.progress_values.insert(id, *v);
            apply_info(backend, id, hwnd);
            true
        }
        (PropKind::PageStep, PropValue::Int(v)) => {
            backend.page_steps.insert(id, *v);
            apply_info(backend, id, hwnd);
            true
        }
        (PropKind::Orientation, PropValue::Bool(horizontal)) => {
            let current = is_horizontal(backend, id, hwnd);
            backend.orientations.insert(id, *horizontal);
            if current == *horizontal {
                return true;
            }
            let parent = unsafe { GetParent(hwnd).unwrap_or_default() };
            if parent.0.is_null() {
                return true;
            }
            let new = make(backend, parent, *horizontal);
            backend.apply_control_font(new);
            backend.hwnd_ids.remove(&(hwnd.0 as usize));
            backend.hwnd_ids.insert(new.0 as usize, id);
            backend.widgets.insert(id, new);
            if let Some(rect) = backend.geometry.get(&id).copied() {
                backend.record_geometry(id, new, rect);
            }
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            apply_info(backend, id, new);
            true
        }
        _ => false,
    }
}

pub(crate) fn query(
    backend: &Win32Backend,
    id: EltId,
    _hwnd: HWND,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let scale = backend.scale();
    let logical = |w: i32, h: i32| {
        (
            super::super::support::physical_to_logical(w, scale),
            super::super::support::physical_to_logical(h, scale),
        )
    };
    let horizontal = backend.orientations.get(&id).copied().unwrap_or(false);
    if what == QueryKind::MinSizeHint {
        return Some(if horizontal {
            logical(60, 16)
        } else {
            logical(16, 60)
        });
    }
    Some(if horizontal {
        logical(100, 16)
    } else {
        logical(16, 100)
    })
}
