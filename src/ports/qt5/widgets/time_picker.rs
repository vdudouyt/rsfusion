use super::super::qmini::*;
use super::super::Qt5Backend;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};
use std::ffi::c_void;

pub(super) unsafe fn create(
    backend: &mut Qt5Backend,
    self_ptr: *mut Qt5Backend,
    id: EltId,
    native_parent: *mut QWidget,
) -> *mut c_void {
    let edit = backend.alloc_child::<QTimeEdit>();
    QTimeEdit_init(edit, native_parent);
    let format = QString::from_str("HH:mm:ss");
    QDateTimeEdit_setDisplayFormat(edit, &format);
    connect_time_changed(edit, move |mds| {
        if (*self_ptr).suppress_echo {
            return;
        }
        let text = format_time(QTime { mds });
        (&mut *self_ptr).fire_event(id, Event::TextChanged(text));
    });
    edit as *mut c_void
}

pub(crate) unsafe fn apply(
    backend: &mut Qt5Backend,
    _id: EltId,
    widget: *mut c_void,
    kind: PropKind,
    value: &PropValue,
) -> bool {
    if let (PropKind::Text, PropValue::Text(text)) = (kind, value) {
        if let Some(time) = parse_time(text) {
            let was_suppressed = backend.suppress_echo;
            backend.suppress_echo = true;
            QDateTimeEdit_setTime(widget as *mut QTimeEdit, &time);
            backend.suppress_echo = was_suppressed;
        }
        return true;
    }
    false
}
