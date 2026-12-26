use super::super::callbacks;
use super::super::ffi::*;
use super::super::support;
use super::super::Gtk3Backend;
use crate::tree::{EltId, Event};
use crate::types::{Color, PropKind, PropValue};
use std::ffi::c_void;

pub(super) unsafe fn create(
    backend: &mut Gtk3Backend,
    self_ptr: *mut Gtk3Backend,
    id: EltId,
) -> *mut GtkWidget {
    let scrolled = gtk_scrolled_window_new(std::ptr::null_mut(), std::ptr::null_mut());
    gtk_scrolled_window_set_policy(scrolled, GTK_POLICY_AUTOMATIC, GTK_POLICY_AUTOMATIC);
    gtk_scrolled_window_set_shadow_type(scrolled, GTK_SHADOW_ETCHED_IN);
    // A sensible floor for an empty multi-line editor (matching the other
    // ports' size hints) while still expanding to whatever geometry it gets.
    gtk_widget_set_size_request(scrolled, 120, 60);

    let view = gtk_text_view_new();
    gtk_text_view_set_wrap_mode(view, GTK_WRAP_WORD_CHAR);
    gtk_text_view_set_left_margin(view, 4);
    gtk_text_view_set_right_margin(view, 4);
    gtk_text_view_set_top_margin(view, 4);
    gtk_text_view_set_bottom_margin(view, 4);
    gtk_widget_set_can_focus(view, 1);
    gtk_container_add(scrolled, view);

    backend.text_areas.insert(id, view);
    callbacks::connect_text_area_changed(view, self_ptr, id);
    callbacks::connect_text_area_draw(view, self_ptr, id);
    scrolled
}

pub(crate) unsafe fn set_text(
    backend: &mut Gtk3Backend,
    id: EltId,
    scrolled: *mut GtkWidget,
    text: &str,
) {
    let _ = scrolled;
    let Some(&view) = backend.text_areas.get(&id) else {
        return;
    };
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    let c = support::cstring(text);
    rsf_gtk_text_view_set_text(view, c.as_ptr());
    backend.suppress_echo = previous;
    gtk_widget_queue_draw(view);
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
            backend.placeholders.insert(id, text.clone());
            if let Some(&view) = backend.text_areas.get(&id) {
                gtk_widget_queue_draw(view);
            }
            true
        }
        _ => {
            let _ = widget;
            false
        }
    }
}

pub(crate) unsafe fn on_changed(backend: &mut Gtk3Backend, id: EltId) {
    if backend.suppress_echo {
        return;
    }
    let Some(&view) = backend.text_areas.get(&id) else {
        return;
    };
    let ptr = rsf_gtk_text_view_get_text(view);
    let text = if ptr.is_null() {
        String::new()
    } else {
        let s = support::cstr_to_string(ptr);
        g_free(ptr as *mut c_void);
        s
    };
    backend.texts.insert(id, text.clone());
    gtk_widget_queue_draw(view);
    backend.fire_event(id, Event::TextChanged(text));
}

pub(crate) unsafe fn on_draw(
    backend: &Gtk3Backend,
    id: EltId,
    view: *mut GtkWidget,
    cr: *mut cairo_t,
) {
    let Some(placeholder) = backend.placeholders.get(&id) else {
        return;
    };
    if placeholder.is_empty() || rsf_gtk_text_view_is_empty(view) == 0 {
        return;
    }
    let theme = crate::theme::cached_shared();
    let explicit = backend
        .colors
        .get(&id)
        .map(|pair| pair.0)
        .filter(|c| *c != Color::Inherit);
    let color = explicit.unwrap_or(theme.palette.muted_foreground);
    if let Some((r, g, b)) = support::color_rgb(color) {
        cairo_set_source_rgba(
            cr,
            r as f64 / 255.0,
            g as f64 / 255.0,
            b as f64 / 255.0,
            1.0,
        );
    }
    let font = &theme.ui_font;
    let family = support::cstring(&font.family);
    let text = support::cstring(placeholder);
    let metrics = support::font_metrics(font);
    let baseline = 6.0 + metrics.ascent as f64;
    rsf_cairo_draw_text(
        cr,
        family.as_ptr(),
        font.size,
        if font.bold { 1 } else { 0 },
        if font.italic { 1 } else { 0 },
        if font.underline { 1 } else { 0 },
        6.0,
        baseline,
        text.as_ptr(),
    );
}
