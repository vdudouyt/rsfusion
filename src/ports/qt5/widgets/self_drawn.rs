use super::super::qmini::*;
use super::super::Qt5Backend;
use crate::tree::EltId;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

/// QWidget's vtable is copied once and its paintEvent slot is redirected to
/// `rust_paint_widget`. Qt then calls us inside the real paint event, which is
/// the only place a QPainter may be started on a widget.
static PAINT_VTABLE: OnceLock<usize> = OnceLock::new();

/// Maps a live native QWidget back to the backend element whose canvas it shows.
static PAINT_WIDGETS: OnceLock<Mutex<HashMap<usize, (usize, EltId)>>> = OnceLock::new();

const VTABLE_SLOTS: usize = 128;

fn paint_widgets() -> &'static Mutex<HashMap<usize, (usize, EltId)>> {
    PAINT_WIDGETS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) unsafe fn create(
    backend: &mut Qt5Backend,
    id: EltId,
    native_parent: *mut QWidget,
) -> *mut c_void {
    // A plain QWidget is only a paint surface here. Its paint event is replaced
    // with a Rust trampoline so the canvas can be drawn without a QLabel.
    let w = backend.alloc_child::<QWidget>();
    QWidget_init(w, native_parent, 0);
    install_paint_vtable(w);
    paint_widgets()
        .lock()
        .expect("paint widget registry poisoned")
        .insert(w as usize, (backend as *mut Qt5Backend as usize, id));
    w as *mut c_void
}

/// The backend is going away; drop every widget registration in one go.
pub(super) fn clear() {
    if let Some(registry) = PAINT_WIDGETS.get() {
        if let Ok(mut widgets) = registry.lock() {
            widgets.clear();
        }
    }
}

/// The widget is about to be deleted; its vtable trampoline must not find a
/// stale backend/element pair if Qt delivers anything while deletion is queued.
pub(super) fn forget(widget: *mut c_void) {
    if let Some(registry) = PAINT_WIDGETS.get() {
        if let Ok(mut widgets) = registry.lock() {
            widgets.remove(&(widget as usize));
        }
    }
}

unsafe fn install_paint_vtable(widget: *mut QWidget) {
    if let Some(&vtable) = PAINT_VTABLE.get() {
        *(widget as *mut *const usize) = vtable as *const usize;
        return;
    }

    let vptr = *(widget as *const *const usize);
    if vptr.is_null() {
        return;
    }
    let paint_event = QWidget_paintEvent as *const () as usize;
    let mut slots: Vec<usize> = (0..VTABLE_SLOTS).map(|i| *vptr.add(i)).collect();

    // Several QWidget event handlers are empty and the linker folds them to the
    // same address as paintEvent. Replace every such slot; the trampoline checks
    // the event type and ignores anything that is not a paint event, so the
    // other handlers retain their no-op behaviour.
    let mut replaced = false;
    for slot in &mut slots {
        if *slot == paint_event {
            *slot = rust_paint_widget as *const () as usize;
            replaced = true;
        }
    }
    if !replaced {
        return;
    }

    // One copy of the QWidget vtable serves every self-drawn widget. It lives
    // for the process; Qt only reads it, and the objects keep their own state.
    let vtable = Box::leak(slots.into_boxed_slice()).as_mut_ptr();
    let _ = PAINT_VTABLE.set(vtable as usize);
    *(widget as *mut *const usize) = vtable as *const usize;
}

unsafe extern "C" fn rust_paint_widget(widget: *mut QWidget, event: *mut c_void) {
    if event.is_null() {
        return;
    }
    let event_type = *((event as *const u8).add(OFFSET_QEVENT_T) as *const u16);
    if event_type != QT_EVENT_PAINT {
        return;
    }
    let target = paint_widgets()
        .lock()
        .ok()
        .and_then(|widgets| widgets.get(&(widget as usize)).copied());
    if let Some((backend, id)) = target {
        crate::panic_guard::guard(|| {
            (*(backend as *mut Qt5Backend)).paint_self_drawn(id, widget as *mut c_void);
        });
    }
}
