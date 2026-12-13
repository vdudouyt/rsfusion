use super::super::qmini::*;
use super::super::Qt5Backend;
use std::ffi::c_void;

pub(super) unsafe fn create(backend: &mut Qt5Backend, native_parent: *mut QWidget) -> *mut c_void {
    let bar = backend.alloc_child::<QProgressBar>();
    QProgressBar_init(bar, native_parent);
    QProgressBar_setRange(bar, 0, 100);
    QWidget_setMinimumSize(bar as *mut QWidget, 0, 1);
    bar as *mut c_void
}
