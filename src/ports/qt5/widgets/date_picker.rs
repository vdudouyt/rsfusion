use super::super::qmini::*;
use super::super::Qt5Backend;
use std::ffi::c_void;

pub(super) unsafe fn create(backend: &mut Qt5Backend, native_parent: *mut QWidget) -> *mut c_void {
    let edit = backend.alloc_child::<QDateEdit>();
    QDateEdit_init(edit, native_parent);
    QDateTimeEdit_setCalendarPopup(edit, true);
    edit as *mut c_void
}
