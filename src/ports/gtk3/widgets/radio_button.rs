use super::super::callbacks;
use super::super::ffi::*;
use super::super::Gtk3Backend;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};

pub(super) unsafe fn create(
    backend: &mut Gtk3Backend,
    self_ptr: *mut Gtk3Backend,
    id: EltId,
) -> *mut GtkWidget {
    // Native radio grouping is disabled: the model owns exclusivity. Each
    // radio gets its own hidden group peer so it can be checked/unchecked
    // independently (a lone GtkRadioButton refuses to become inactive).
    let dummy = gtk_radio_button_new(std::ptr::null_mut());
    gtk_widget_set_no_show_all(dummy, 1);
    let group = gtk_radio_button_get_group(dummy);
    let radio = gtk_radio_button_new(group);
    gtk_button_set_always_show_image(radio, 1);
    backend.radio_dummies.insert(id, dummy);
    callbacks::connect_clicked(radio, self_ptr, id);
    radio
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
