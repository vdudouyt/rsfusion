use super::super::callbacks;
use super::super::ffi::*;
use super::super::Gtk3Backend;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};

pub(super) unsafe fn create(self_ptr: *mut Gtk3Backend, id: EltId) -> *mut GtkWidget {
    let check = gtk_check_button_new();
    gtk_button_set_always_show_image(check, 1);
    callbacks::connect_check_toggled(check, self_ptr, id);
    check
}

pub(crate) unsafe fn apply(
    backend: &mut Gtk3Backend,
    id: EltId,
    widget: *mut GtkWidget,
    kind: PropKind,
    value: &PropValue,
) -> bool {
    match (kind, value) {
        (PropKind::Icon, PropValue::Text(name)) => {
            if name.is_empty() {
                backend.icons.remove(&id);
            } else {
                backend.icons.insert(id, name.clone());
            }
            super::button::rebuild_icon(backend, id, widget, name);
            true
        }
        (PropKind::IconSize, PropValue::Int(size)) => {
            let size = (*size).clamp(0, i32::MAX as i64) as i32;
            let size = if size > 0 { size } else { 16 };
            backend.icon_sizes.insert(id, size);
            if let Some(name) = backend.icons.get(&id).cloned() {
                super::button::rebuild_icon(backend, id, widget, &name);
            }
            true
        }
        _ => false,
    }
}
