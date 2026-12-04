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
    let empty = QString::from_str("");
    let check = backend.alloc_child::<QCheckBox>();
    QCheckBox_init(check, &empty, native_parent);
    connect_toggled(check, move |checked| {
        if (*self_ptr).suppress_echo {
            return;
        }
        (&mut *self_ptr).fire_event(id, Event::CheckToggled(checked));
    });
    check as *mut c_void
}
