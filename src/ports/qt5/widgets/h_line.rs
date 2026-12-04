use super::super::qmini::*;
use super::super::Qt5Backend;
use std::ffi::c_void;

pub(super) unsafe fn create(backend: &mut Qt5Backend, native_parent: *mut QWidget) -> *mut c_void {
    let frame = backend.alloc_child::<QFrame>();
    QFrame_init(frame, native_parent, 0);
    QFrame_setFrameShape(frame, QFRAME_SHAPE_HLINE);
    QFrame_setFrameShadow(frame, QFRAME_SHADOW_SUNKEN);
    frame as *mut c_void
}
