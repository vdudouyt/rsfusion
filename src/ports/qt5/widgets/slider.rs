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
    let slider = backend.alloc_child::<QSlider>();
    QSlider_init(slider, 1, native_parent);
    QAbstractSlider_setRange(slider, 0, 99);
    connect_slider_value_changed(slider, move |v| {
        if (*self_ptr).suppress_echo {
            return;
        }
        (&mut *self_ptr).fire_event(id, Event::ValueChanged(v as i64));
    });
    slider as *mut c_void
}
