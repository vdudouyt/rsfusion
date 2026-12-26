use super::super::ffi::*;
use super::super::support;
use crate::types::PropValue;

pub(super) unsafe fn create() -> *mut GtkWidget {
    let empty = support::cstring("");
    let frame = gtk_frame_new(empty.as_ptr());
    gtk_frame_set_shadow_type(frame, GTK_SHADOW_ETCHED_IN);
    frame
}

pub(crate) unsafe fn set_title(frame: *mut GtkWidget, title: &str) {
    let c = support::cstring(title);
    gtk_frame_set_label(frame, c.as_ptr());
}

pub(crate) fn apply(_kind: crate::types::PropKind, _value: &PropValue) -> bool {
    false
}
