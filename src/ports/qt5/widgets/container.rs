use super::super::qmini::*;
use super::super::Qt5Backend;
use std::ffi::c_void;

pub(super) unsafe fn create(backend: &mut Qt5Backend, native_parent: *mut QWidget) -> *mut c_void {
    let w = backend.alloc_child::<QWidget>();
    QWidget_init(w, native_parent, 0);
    w as *mut c_void
}
