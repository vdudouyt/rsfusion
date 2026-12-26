use super::super::ffi::*;
use super::super::support;
use super::super::Gtk3Backend;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};

pub(super) unsafe fn create() -> *mut GtkWidget {
    let event_box = gtk_event_box_new();
    gtk_event_box_set_visible_window(event_box, 1);
    let empty = support::cstring("");
    let label = gtk_label_new(empty.as_ptr());
    gtk_label_set_xalign(label, 0.0);
    gtk_label_set_yalign(label, 0.5);
    gtk_container_add(event_box, label);
    event_box
}

unsafe fn apply_alignment_to_child(child: *mut GtkWidget, align: &str) {
    if child.is_null() {
        return;
    }
    let (x, y) = support::alignment_xy(align);
    if rsf_gtk_is_label(child) != 0 {
        gtk_label_set_xalign(child, x);
        gtk_label_set_yalign(child, y);
    } else {
        // GtkImage is a GtkMisc: xalign/yalign align the pixbuf inside the
        // allocation it receives from the event box.
        rsf_gtk_image_set_alignment(child, x, y);
    }
}

pub(crate) unsafe fn set_text(
    backend: &mut Gtk3Backend,
    id: EltId,
    event_box: *mut GtkWidget,
    name: &str,
) {
    let old = gtk_bin_get_child(event_box);
    let replacement: *mut GtkWidget;
    let pixbuf = support::pixbuf_for_icon(name);
    if !pixbuf.is_null() {
        replacement = gtk_image_new_from_pixbuf(pixbuf);
        support::unref_pixbuf(pixbuf);
    } else {
        let c = support::cstring(name);
        replacement = gtk_label_new(c.as_ptr());
        gtk_label_set_xalign(replacement, 0.0);
        gtk_label_set_yalign(replacement, 0.5);
    }
    if !old.is_null() {
        gtk_container_remove(event_box, old);
    }
    gtk_container_add(event_box, replacement);
    gtk_widget_show_all(replacement);
    let align = backend
        .aligns
        .get(&id)
        .cloned()
        .unwrap_or_else(|| "left".to_string());
    apply_alignment_to_child(replacement, &align);
    // The child was replaced; reapply the widget's stored foreground (to the
    // new label, if any) and background.
    let (fg, bg) = backend
        .colors
        .get(&id)
        .copied()
        .unwrap_or((crate::types::Color::Inherit, crate::types::Color::Inherit));
    support::set_label_fg(event_box, fg);
    support::set_widget_colors(event_box, crate::types::Color::Inherit, bg);
}

pub(crate) unsafe fn apply(
    backend: &mut Gtk3Backend,
    id: EltId,
    widget: *mut GtkWidget,
    kind: PropKind,
    value: &PropValue,
) -> bool {
    match (kind, value) {
        (PropKind::Text, PropValue::Text(name)) => {
            set_text(backend, id, widget, name);
            true
        }
        (PropKind::Align, PropValue::Text(align)) => {
            backend.aligns.insert(id, align.clone());
            let child = gtk_bin_get_child(widget);
            apply_alignment_to_child(child, align);
            true
        }
        _ => false,
    }
}
