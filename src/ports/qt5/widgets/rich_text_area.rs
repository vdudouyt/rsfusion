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
    let edit = backend.alloc_child::<QTextEdit>();
    QTextEdit_init(edit, native_parent);
    let edit_ptr = edit;
    connect_text_edit_text_changed(edit, move || {
        if (*self_ptr).suppress_echo {
            return;
        }
        let html = text_edit_html(edit_ptr);
        (&mut *self_ptr).fire_event(id, Event::TextChanged(html));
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
    match (kind, value) {
        (PropKind::Text, PropValue::Text(html)) => {
            let qs = QString::from_str(html);
            let was_suppressed = backend.suppress_echo;
            backend.suppress_echo = true;
            QTextEdit_setHtml(widget as *mut QTextEdit, &qs);
            backend.suppress_echo = was_suppressed;
            true
        }
        (PropKind::Placeholder, PropValue::Text(text)) => {
            let qs = QString::from_str(text);
            QTextEdit_setPlaceholderText(widget as *mut QTextEdit, &qs);
            true
        }
        // FgColor / BgColor / Geometry / Visible / Enabled / Tooltip fall
        // through to the shared dispatch, which handles them generically.
        _ => false,
    }
}
