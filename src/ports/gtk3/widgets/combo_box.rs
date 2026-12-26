use super::super::callbacks;
use super::super::ffi::*;
use super::super::support;
use super::super::Gtk3Backend;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};

pub(super) unsafe fn create(self_ptr: *mut Gtk3Backend, id: EltId) -> *mut GtkWidget {
    let combo = gtk_combo_box_text_new();
    callbacks::connect_widget_changed(combo, self_ptr, id);
    combo
}

pub(crate) unsafe fn set_options(
    backend: &mut Gtk3Backend,
    id: EltId,
    combo: *mut GtkWidget,
    opts: &[String],
) {
    backend.options.insert(id, opts.to_vec());
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    gtk_combo_box_text_remove_all(combo);
    for opt in opts {
        let c = support::cstring(opt);
        gtk_combo_box_text_append_text(combo, c.as_ptr());
    }
    let desired = backend.texts.get(&id).cloned().unwrap_or_default();
    let active = opts
        .iter()
        .position(|opt| opt == &desired)
        .or_else(|| if opts.is_empty() { None } else { Some(0) });
    match active {
        Some(index) => gtk_combo_box_set_active(combo, index as i32),
        None => gtk_combo_box_set_active(combo, -1),
    }
    backend.suppress_echo = previous;
}

pub(crate) unsafe fn set_text(
    backend: &mut Gtk3Backend,
    id: EltId,
    combo: *mut GtkWidget,
    text: &str,
) {
    let Some(options) = backend.options.get(&id) else {
        return;
    };
    let Some(index) = options.iter().position(|option| option == text) else {
        return;
    };
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    gtk_combo_box_set_active(combo, index as i32);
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
        (PropKind::Options, PropValue::Options(options)) => {
            set_options(backend, id, widget, options);
            true
        }
        _ => false,
    }
}

pub(crate) unsafe fn on_changed(backend: &mut Gtk3Backend, id: EltId, combo: *mut GtkWidget) {
    let index = gtk_combo_box_get_active(combo);
    if index < 0 {
        return;
    }
    let text = backend
        .options
        .get(&id)
        .and_then(|options| options.get(index as usize))
        .cloned()
        .unwrap_or_default();
    backend.texts.insert(id, text.clone());
    backend.fire_event(id, Event::TextChanged(text));
}
