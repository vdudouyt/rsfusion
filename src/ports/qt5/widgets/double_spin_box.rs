use super::super::qmini::*;
use super::super::Qt5Backend;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};
use std::ffi::c_void;
use std::os::raw::c_int;

/// A numeric bound may be written as `float` or `int` in markup.
fn as_f64(value: &PropValue) -> Option<f64> {
    match value {
        PropValue::Float(v) => Some(*v),
        PropValue::Int(v) => Some(*v as f64),
        _ => None,
    }
}

pub(super) unsafe fn create(
    backend: &mut Qt5Backend,
    self_ptr: *mut Qt5Backend,
    id: EltId,
    native_parent: *mut QWidget,
) -> *mut c_void {
    let spin = backend.alloc_child::<QDoubleSpinBox>();
    QDoubleSpinBox_init(spin, native_parent);
    QDoubleSpinBox_setRange(spin, 0.0, 99.99);
    QDoubleSpinBox_setDecimals(spin, 2);
    connect_double_spin_value_changed(spin, move |v| {
        if (*self_ptr).suppress_echo {
            return;
        }
        (&mut *self_ptr).fire_event(id, Event::ValueChangedFloat(v));
    });
    spin as *mut c_void
}

pub(crate) unsafe fn apply(
    backend: &mut Qt5Backend,
    _id: EltId,
    widget: *mut c_void,
    kind: PropKind,
    value: &PropValue,
) -> bool {
    let spin = widget as *mut QDoubleSpinBox;
    match kind {
        PropKind::Min => match as_f64(value) {
            Some(min) => {
                let max = QDoubleSpinBox_maximum(spin);
                let was_suppressed = backend.suppress_echo;
                backend.suppress_echo = true;
                QDoubleSpinBox_setRange(spin, min, max);
                backend.suppress_echo = was_suppressed;
                true
            }
            None => false,
        },
        PropKind::Max => match as_f64(value) {
            Some(max) => {
                let min = QDoubleSpinBox_minimum(spin);
                let was_suppressed = backend.suppress_echo;
                backend.suppress_echo = true;
                QDoubleSpinBox_setRange(spin, min, max);
                backend.suppress_echo = was_suppressed;
                true
            }
            None => false,
        },
        // Qt's own accepted range; clamping keeps an out-of-range markup value
        // from wrapping through the C++ int.
        PropKind::Decimals => match value {
            PropValue::Int(decimals) => {
                let was_suppressed = backend.suppress_echo;
                backend.suppress_echo = true;
                QDoubleSpinBox_setDecimals(spin, (*decimals).clamp(0, 323) as c_int);
                backend.suppress_echo = was_suppressed;
                true
            }
            _ => false,
        },
        PropKind::Value => match as_f64(value) {
            Some(value) => {
                let was_suppressed = backend.suppress_echo;
                backend.suppress_echo = true;
                QDoubleSpinBox_setValue(spin, value);
                backend.suppress_echo = was_suppressed;
                true
            }
            None => false,
        },
        _ => false,
    }
}
