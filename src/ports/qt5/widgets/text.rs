use super::super::qmini::*;
use super::super::Qt5Backend;
use std::ffi::c_void;

pub(super) unsafe fn create(backend: &mut Qt5Backend, native_parent: *mut QWidget) -> *mut c_void {
    let empty = QString::from_str("");
    let label = backend.alloc_child::<QLabel>();
    QLabel_init(label, &empty, native_parent, 0);
    label as *mut c_void
}
