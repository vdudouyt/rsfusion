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
    let notebook = gtk_notebook_new();
    gtk_notebook_set_show_border(notebook, 0);
    gtk_notebook_set_scrollable(notebook, 0);
    callbacks::connect_notebook_switch_page(notebook, self_ptr, id);
    backend.tab_selected.insert(id, 0);
    notebook
}

unsafe fn apply_selected(backend: &mut Gtk3Backend, id: EltId, notebook: *mut GtkWidget) {
    let count = gtk_notebook_get_n_pages(notebook);
    if count <= 0 {
        return;
    }
    let requested = backend.tab_selected.get(&id).copied().unwrap_or(0);
    let index = requested.clamp(0, count as i64 - 1) as i32;
    backend.tab_selected.insert(id, index as i64);
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    gtk_notebook_set_current_page(notebook, index);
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
        (PropKind::Tabs, PropValue::Options(tabs)) => {
            backend.options.insert(id, tabs.clone());
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            while gtk_notebook_get_n_pages(widget) > 0 {
                let page = gtk_notebook_get_nth_page(widget, 0);
                gtk_notebook_remove_page(widget, 0);
                if !page.is_null() {
                    gtk_widget_destroy(page);
                }
            }
            for tab in tabs {
                let page = gtk_drawing_area_new();
                let label = gtk_label_new(support::cstring(tab).as_ptr());
                gtk_widget_show(page);
                gtk_widget_show(label);
                gtk_notebook_append_page(widget, page, label);
            }
            backend.suppress_echo = previous;
            apply_selected(backend, id, widget);
            true
        }
        (PropKind::SelectedIndex, PropValue::Int(index)) => {
            backend.tab_selected.insert(id, *index);
            apply_selected(backend, id, widget);
            true
        }
        _ => false,
    }
}

pub(crate) unsafe fn on_switch_page(backend: &mut Gtk3Backend, id: EltId, page: usize) {
    backend.tab_selected.insert(id, page as i64);
    backend.fire_event(id, Event::TabChanged(page));
}
