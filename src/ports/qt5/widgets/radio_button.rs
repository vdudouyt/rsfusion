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
    let radio = backend.alloc_child::<QRadioButton>();
    QRadioButton_init(radio, &empty, native_parent);
    QAbstractButton_setAutoExclusive(radio as *mut c_void, false);
    connect_radio_clicked(radio, move || {
        if (*self_ptr).suppress_echo {
            return;
        }
        (&mut *self_ptr).fire_event(id, Event::Clicked);
    });
    radio as *mut c_void
}
