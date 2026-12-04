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
    let tabs = backend.alloc_child::<QTabBar>();
    QTabBar_init(tabs, native_parent);
    connect_tab_changed(tabs, move |idx| {
        if (*self_ptr).suppress_echo || idx < 0 {
            return;
        }
        (&mut *self_ptr).fire_event(id, Event::TabChanged(idx as usize));
    });
    tabs as *mut c_void
}
