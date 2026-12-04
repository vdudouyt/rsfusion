use super::super::qmini::*;
use super::super::Qt5Backend;
use std::ffi::c_void;

pub(super) unsafe fn create(backend: &mut Qt5Backend, native_parent: *mut QWidget) -> *mut c_void {
    let gb = backend.alloc_child::<QGroupBox>();
    QGroupBox_init(gb, native_parent);
    gb as *mut c_void
}
