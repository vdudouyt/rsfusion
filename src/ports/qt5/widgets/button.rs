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
    let btn = backend.alloc_child::<QPushButton>();
    QPushButton_init(btn, &empty, native_parent);
    connect_clicked(btn, move || {
        if (*self_ptr).suppress_echo {
            return;
        }
        (&mut *self_ptr).fire_event(id, Event::Clicked);
    });
    btn as *mut c_void
}
