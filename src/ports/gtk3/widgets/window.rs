use super::super::callbacks;
use super::super::ffi::*;
use super::super::{shortcuts, Gtk3Backend, WindowEntry};
use crate::tree::{EltId, WidgetKind};

pub(super) unsafe fn create(backend: &mut Gtk3Backend, id: EltId) {
    // The main window belongs to the first/root tree. A view rooted at a
    // plain container has no Window node at all, so a later dialog's Window
    // (a different tree tag) must never be mistaken for the main window.
    let is_main = backend.root_id == Some(id);
    if is_main {
        let window = backend.main_window;
        let content = backend.main_content;
        backend.widgets.insert(id, window);
        backend.kinds.insert(id, WidgetKind::Window);
        backend.widget_window.insert(id, id);
        backend.main_content_node = Some(id);
        backend.window_stack.push(WindowEntry {
            node: id,
            window,
            content,
            is_main: true,
            on_screen: false,
            last_size: None,
            desired_content_size: None,
        });
        // Main-window delete/map/content-size handlers are connected once in
        // show_window so rootless views are safe too.
    } else {
        // Custom modal dialog: a plain GtkWindow hosting the RsfFixed content
        // directly, with no GtkDialog padding/action area. That keeps the
        // declared content geometry exact and gives the whole client area to
        // the layout engine.
        let dialog = gtk_window_new(GTK_WINDOW_TOPLEVEL);
        let parent = backend
            .window_stack
            .last()
            .map(|entry| entry.window)
            .unwrap_or(backend.main_window);
        if !parent.is_null() {
            gtk_window_set_transient_for(dialog, parent);
        }
        gtk_window_set_modal(dialog, 1);
        gtk_window_set_destroy_with_parent(dialog, 1);
        gtk_window_set_position(dialog, GTK_WIN_POS_CENTER_ON_PARENT);
        if !backend.window_icon.is_null() {
            gtk_window_set_icon(dialog, backend.window_icon);
        }
        let content = rsf_fixed_new();
        gtk_container_add(dialog, content);
        gtk_widget_show(content);
        backend.widgets.insert(id, dialog);
        backend.kinds.insert(id, WidgetKind::Window);
        backend.widget_window.insert(id, id);
        backend.window_stack.push(WindowEntry {
            node: id,
            window: dialog,
            content,
            is_main: false,
            on_screen: false,
            last_size: None,
            desired_content_size: None,
        });
        let self_ptr = backend as *mut Gtk3Backend;
        callbacks::connect_window_signals(dialog, self_ptr, false, Some(id));
        callbacks::connect_content_signals(content, self_ptr, id);
        shortcuts::attach_window_controller(self_ptr, dialog);
    }
}
