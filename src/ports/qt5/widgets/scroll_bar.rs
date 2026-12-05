use super::super::qmini::*;
use super::super::Qt5Backend;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};
use std::ffi::c_void;
use std::os::raw::c_int;

pub(super) unsafe fn create(
    backend: &mut Qt5Backend,
    self_ptr: *mut Qt5Backend,
    id: EltId,
    native_parent: *mut QWidget,
) -> *mut c_void {
    let bar = backend.alloc_child::<QScrollBar>();
    QScrollBar_init(bar, native_parent);
    // QScrollBar and QSlider share QAbstractSlider; the shared FFI entry points
    // are typed for QSlider, so call them through that pointer view.
    QAbstractSlider_setRange(bar as *mut QSlider, 0, 100);
    QScrollBar_setPageStep(bar, 10);
    connect_scroll_bar_value_changed(bar, move |v| {
        if (*self_ptr).suppress_echo {
            return;
        }
        (&mut *self_ptr).fire_event(id, Event::ValueChanged(v as i64));
    });
    bar as *mut c_void
}

pub(crate) unsafe fn apply(
    backend: &mut Qt5Backend,
    _id: EltId,
    widget: *mut c_void,
    kind: PropKind,
    value: &PropValue,
) -> bool {
    let bar = widget as *mut QScrollBar;
    match (kind, value) {
        // The shared dispatcher owns Slider/SpinBox/ProgressBar ranges only, so
        // the scroll bar keeps the bound that is not being set by reading the
        // native one back.
        (PropKind::Min, PropValue::Int(v)) => {
            let max = QAbstractSlider_maximum(bar as *const QSlider);
            set_range(backend, bar, *v as c_int, max);
            true
        }
        (PropKind::Max, PropValue::Int(v)) => {
            let min = QAbstractSlider_minimum(bar as *const QSlider);
            set_range(backend, bar, min, *v as c_int);
            true
        }
        (PropKind::PageStep, PropValue::Int(v)) => {
            let prev = backend.suppress_echo;
            backend.suppress_echo = true;
            QScrollBar_setPageStep(bar, *v as c_int);
            backend.suppress_echo = prev;
            true
        }
        (PropKind::Orientation, PropValue::Bool(horizontal)) => {
            // Qt::Orientation: Horizontal = 1, Vertical = 2.
            QScrollBar_setOrientation(bar, if *horizontal { 1 } else { 2 });
            true
        }
        (PropKind::Value, PropValue::Int(v)) => {
            let prev = backend.suppress_echo;
            backend.suppress_echo = true;
            QAbstractSlider_setValue(bar as *mut QSlider, *v as c_int);
            backend.suppress_echo = prev;
            true
        }
        _ => false,
    }
}

/// `setRange` clamps the current value, which emits `valueChanged`; that is a
/// consequence of the model update, not a user interaction, so mute the echo.
unsafe fn set_range(backend: &mut Qt5Backend, bar: *mut QScrollBar, min: c_int, max: c_int) {
    let prev = backend.suppress_echo;
    backend.suppress_echo = true;
    QAbstractSlider_setRange(bar as *mut QSlider, min, max);
    backend.suppress_echo = prev;
}
