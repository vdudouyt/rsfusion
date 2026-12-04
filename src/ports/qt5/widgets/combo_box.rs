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
    let combo = backend.alloc_child::<QComboBox>();
    QComboBox_init(combo, native_parent);
    connect_combo_index_changed(combo, move |idx| {
        if (*self_ptr).suppress_echo || idx < 0 {
            return;
        }
        let text = (*self_ptr)
            .combo_options
            .get(&id)
            .and_then(|opts| opts.get(idx as usize))
            .cloned()
            .unwrap_or_default();
        (&mut *self_ptr).fire_event(id, Event::TextChanged(text));
    });
    combo as *mut c_void
}
