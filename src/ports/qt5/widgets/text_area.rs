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
    let edit = backend.alloc_child::<QPlainTextEdit>();
    QPlainTextEdit_init(edit, native_parent);
    let edit_ptr = edit;
    connect_text_changed(edit, move || {
        if (*self_ptr).suppress_echo {
            return;
        }
        let text = plain_text_edit_text(edit_ptr);
        (&mut *self_ptr).fire_event(id, Event::TextChanged(text));
    });
    edit as *mut c_void
}
