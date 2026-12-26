use super::super::callbacks;
use super::super::ffi::*;
use super::super::support;
use super::super::Gtk3Backend;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue, SelRange};

pub(super) unsafe fn create(self_ptr: *mut Gtk3Backend, id: EltId) -> *mut GtkWidget {
    let entry = gtk_entry_new();
    callbacks::connect_widget_changed(entry, self_ptr, id);
    entry
}

pub(crate) unsafe fn set_text(
    backend: &mut Gtk3Backend,
    id: EltId,
    entry: *mut GtkWidget,
    text: &str,
) {
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    let c = support::cstring(text);
    gtk_entry_set_text(entry, c.as_ptr());
    if let Some(&range) = backend.sel_ranges.get(&id) {
        support::apply_entry_sel_range(entry, range, text);
    }
    backend.suppress_echo = previous;
}

pub(crate) unsafe fn apply(
    backend: &mut Gtk3Backend,
    id: EltId,
    widget: *mut GtkWidget,
    kind: PropKind,
    value: &PropValue,
) -> bool {
    match (kind, value) {
        (PropKind::Placeholder, PropValue::Text(text)) => {
            let c = support::cstring(text);
            gtk_entry_set_placeholder_text(widget, c.as_ptr());
            true
        }
        (PropKind::Password, PropValue::Bool(password)) => {
            gtk_entry_set_visibility(widget, if *password { 0 } else { 1 });
            true
        }
        (PropKind::LeadingIcon, PropValue::Text(name)) => {
            let pixbuf = support::scaled_icon_pixbuf(name, 16);
            rsf_gtk_entry_set_leading_icon(widget, pixbuf);
            if !pixbuf.is_null() {
                support::unref_pixbuf(pixbuf);
            }
            true
        }
        (PropKind::SelRange, PropValue::SelRange(range)) => {
            backend.sel_ranges.insert(id, *range);
            let text = support::cstr_to_string(gtk_entry_get_text(widget));
            support::apply_entry_sel_range(widget, *range, &text);
            true
        }
        _ => false,
    }
}

pub(crate) unsafe fn on_changed(backend: &mut Gtk3Backend, id: EltId, entry: *mut GtkWidget) {
    let text = support::cstr_to_string(gtk_entry_get_text(entry));
    backend.texts.insert(id, text.clone());
    backend.fire_event(id, Event::TextChanged(text));
    let _ = SelRange::None;
}
