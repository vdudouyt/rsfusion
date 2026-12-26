use super::super::callbacks;
use super::super::ffi::*;
use super::super::support;
use super::super::Gtk3Backend;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};

pub(super) unsafe fn create(self_ptr: *mut Gtk3Backend, id: EltId) -> *mut GtkWidget {
    let button = gtk_button_new();
    gtk_button_set_always_show_image(button, 1);
    callbacks::connect_clicked(button, self_ptr, id);
    button
}

pub(super) fn icon_size(backend: &Gtk3Backend, id: EltId) -> i32 {
    backend
        .icon_sizes
        .get(&id)
        .copied()
        .filter(|size| *size > 0)
        .unwrap_or(16)
}

pub(super) unsafe fn rebuild_icon(
    backend: &Gtk3Backend,
    id: EltId,
    widget: *mut GtkWidget,
    name: &str,
) {
    support::apply_button_icon(widget, name, icon_size(backend, id));
}

pub(crate) unsafe fn apply(
    backend: &mut Gtk3Backend,
    id: EltId,
    widget: *mut GtkWidget,
    kind: PropKind,
    value: &PropValue,
) -> bool {
    match (kind, value) {
        (PropKind::Flat, PropValue::Bool(flat)) => {
            rsf_gtk_button_set_flat(widget, if *flat { 1 } else { 0 });
            true
        }
        (PropKind::Down, PropValue::Bool(down)) => {
            rsf_gtk_button_set_down(widget, if *down { 1 } else { 0 });
            true
        }
        (PropKind::Icon, PropValue::Text(name)) => {
            if name.is_empty() {
                backend.icons.remove(&id);
            } else {
                backend.icons.insert(id, name.clone());
            }
            rebuild_icon(backend, id, widget, name);
            true
        }
        (PropKind::IconSize, PropValue::Int(size)) => {
            let size = (*size).clamp(0, i32::MAX as i64) as i32;
            let size = if size > 0 { size } else { 16 };
            backend.icon_sizes.insert(id, size);
            if let Some(name) = backend.icons.get(&id).cloned() {
                rebuild_icon(backend, id, widget, &name);
            }
            true
        }
        (PropKind::Default, PropValue::Bool(default)) => {
            let toplevel = gtk_widget_get_toplevel(widget);
            let key = toplevel as usize;
            if *default {
                gtk_widget_set_can_default(widget, 1);
                if !toplevel.is_null() {
                    if let Some(previous) = backend.default_buttons.insert(key, id) {
                        if previous != id {
                            if let Some(&previous_widget) = backend.widgets.get(&previous) {
                                if !previous_widget.is_null() {
                                    gtk_widget_set_can_default(previous_widget, 0);
                                }
                            }
                        }
                    }
                    gtk_window_set_default(toplevel, widget);
                }
            } else {
                gtk_widget_set_can_default(widget, 0);
                if !toplevel.is_null() {
                    if backend.default_buttons.get(&key) == Some(&id) {
                        gtk_window_set_default(toplevel, std::ptr::null_mut());
                        backend.default_buttons.remove(&key);
                    }
                } else {
                    backend.default_buttons.retain(|_, &mut button| button != id);
                }
            }
            true
        }
        _ => false,
    }
}
