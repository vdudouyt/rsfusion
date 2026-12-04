use super::super::qmini::*;
use super::super::Qt5Backend;
use crate::tree::{EltId, Event};
use std::ffi::c_void;

pub(super) unsafe fn create(
    backend: &mut Qt5Backend,
    self_ptr: *mut Qt5Backend,
    id: EltId,
    native_parent: *mut QWidget,
) -> *mut c_void {
    let spin = backend.alloc_child::<QSpinBox>();
    QSpinBox_init(spin, native_parent);
    QSpinBox_setRange(spin, 0, 99);
    connect_spin_value_changed(spin, move |v| {
        if (*self_ptr).suppress_echo {
            return;
        }
        (&mut *self_ptr).fire_event(id, Event::ValueChanged(v as i64));
    });
    spin as *mut c_void
}
