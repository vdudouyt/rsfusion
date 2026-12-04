use super::super::qmini::*;
use super::super::Qt5Backend;
use crate::tree::{EltId, Event};
use std::ffi::c_void;
use std::mem::MaybeUninit;

pub(super) unsafe fn create(
    backend: &mut Qt5Backend,
    self_ptr: *mut Qt5Backend,
    id: EltId,
    native_parent: *mut QWidget,
) -> *mut c_void {
    let edit = backend.alloc_child::<QLineEdit>();
    QLineEdit_init(edit, native_parent);
    connect_lineedit_text_changed(edit, move || {
        if (*self_ptr).suppress_echo {
            return;
        }
        let mut qs = MaybeUninit::<QString>::uninit();
        QLineEdit_text(qs.as_mut_ptr(), edit);
        let text = qs.assume_init().to_string_lossy();
        (&mut *self_ptr).fire_event(id, Event::TextChanged(text));
    });
    edit as *mut c_void
}
