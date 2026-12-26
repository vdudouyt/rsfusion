use super::super::callbacks;
use super::super::ffi::*;
use super::super::support;
use super::super::Gtk3Backend;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};

pub(super) unsafe fn create(
    backend: &mut Gtk3Backend,
    self_ptr: *mut Gtk3Backend,
    id: EltId,
) -> *mut GtkWidget {
    let scrolled = gtk_scrolled_window_new(std::ptr::null_mut(), std::ptr::null_mut());
    gtk_scrolled_window_set_policy(scrolled, GTK_POLICY_AUTOMATIC, GTK_POLICY_AUTOMATIC);
    gtk_scrolled_window_set_shadow_type(scrolled, GTK_SHADOW_ETCHED_IN);
    gtk_widget_set_size_request(scrolled, 120, 60);

    let store = rsf_gtk_list_store_new_text();
    let tree = gtk_tree_view_new_with_model(store);
    if !store.is_null() {
        g_object_unref(store);
    }
    rsf_gtk_list_view_setup(tree);
    gtk_widget_set_can_focus(tree, 1);
    gtk_container_add(scrolled, tree);

    backend.list_views.insert(id, tree);
    callbacks::connect_list_selection(tree, self_ptr, id);
    scrolled
}

unsafe fn apply_selection(
    backend: &Gtk3Backend,
    id: EltId,
    tree: *mut GtkWidget,
    rows: &[usize],
) {
    let count = backend.options.get(&id).map(|o| o.len()).unwrap_or(0);
    let filtered: Vec<i32> = rows
        .iter()
        .copied()
        .filter(|row| *row < count)
        .map(|row| row as i32)
        .collect();
    rsf_gtk_list_view_select_rows(tree, filtered.as_ptr(), filtered.len() as i32);
}

pub(crate) unsafe fn apply(
    backend: &mut Gtk3Backend,
    id: EltId,
    widget: *mut GtkWidget,
    kind: PropKind,
    value: &PropValue,
) -> bool {
    let _ = widget;
    let Some(&tree) = backend.list_views.get(&id) else {
        return false;
    };
    match (kind, value) {
        (PropKind::Options, PropValue::Options(options)) => {
            backend.options.insert(id, options.clone());
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            rsf_gtk_list_view_clear(tree);
            for option in options {
                let c = support::cstring(option);
                rsf_gtk_list_view_append(tree, c.as_ptr());
            }
            if let Some(rows) = backend.selections.get(&id).cloned() {
                apply_selection(backend, id, tree, &rows);
            }
            backend.suppress_echo = previous;
            true
        }
        (PropKind::Selection, PropValue::Selection(rows)) => {
            backend.selections.insert(id, rows.clone());
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            apply_selection(backend, id, tree, rows);
            backend.suppress_echo = previous;
            true
        }
        _ => false,
    }
}

pub(crate) unsafe fn on_selection_changed(backend: &mut Gtk3Backend, id: EltId) {
    if backend.suppress_echo {
        return;
    }
    let Some(&tree) = backend.list_views.get(&id) else {
        return;
    };
    let mut rows = [0i32; 64];
    let count = rsf_gtk_list_view_selected_rows(tree, rows.as_mut_ptr(), rows.len() as i32);
    let selected: Vec<usize> = rows[..count.max(0) as usize]
        .iter()
        .filter(|row| **row >= 0)
        .map(|row| *row as usize)
        .collect();
    backend.fire_event(id, Event::SelectionChanged(selected));
}
