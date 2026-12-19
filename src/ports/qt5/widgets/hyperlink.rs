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
    let label = backend.alloc_child::<QLabel>();
    QLabel_init(label, &empty, native_parent, 0);
    QLabel_setTextFormat(label, 1);
    QLabel_setOpenExternalLinks(label, false);
    connect_link_activated(label, move || {
        if (*self_ptr).suppress_echo {
            return;
        }
        (&mut *self_ptr).fire_event(id, Event::Clicked);
    });
    label as *mut c_void
}
