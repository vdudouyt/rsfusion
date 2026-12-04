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
    let list = backend.alloc_child::<QListWidget>();
    QListWidget_init(list, native_parent);
    connect_list_row_changed(list, move |row| {
        if (*self_ptr).suppress_echo || row < 0 {
            return;
        }
        (&mut *self_ptr).fire_event(id, Event::SelectionChanged(vec![row as usize]));
    });
    list as *mut c_void
}
