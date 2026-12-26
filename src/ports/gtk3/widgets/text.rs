use super::super::ffi::*;
use super::super::support;
use super::super::Gtk3Backend;
use crate::tree::EltId;

pub(super) unsafe fn create(backend: &mut Gtk3Backend, id: EltId) -> *mut GtkWidget {
    let empty = support::cstring("");
    let label = gtk_label_new(empty.as_ptr());
    gtk_label_set_xalign(label, 0.0);
    gtk_label_set_yalign(label, 0.5);
    let event_box = gtk_event_box_new();
    gtk_event_box_set_visible_window(event_box, 1);
    gtk_container_add(event_box, label);
    backend.labels.insert(id, label);
    event_box
}

pub(crate) unsafe fn set_text(backend: &Gtk3Backend, id: EltId, text: &str) {
    if let Some(&label) = backend.labels.get(&id) {
        let c = support::cstring(text);
        gtk_label_set_text(label, c.as_ptr());
    }
}

pub(crate) fn alignment(align: &str) -> (f32, f32) {
    match align.trim() {
        "right" => (1.0, 0.5),
        "center" => (0.5, 0.5),
        _ => (0.0, 0.5),
    }
}

pub(crate) unsafe fn set_alignment(label: *mut GtkWidget, align: &str) {
    let (x, y) = alignment(align);
    gtk_label_set_xalign(label, x);
    gtk_label_set_yalign(label, y);
}
