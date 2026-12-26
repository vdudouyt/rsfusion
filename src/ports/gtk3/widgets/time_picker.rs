use super::super::callbacks;
use super::super::ffi::*;
use super::super::support;
use super::super::Gtk3Backend;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};

pub(crate) fn parse_time(text: &str) -> Option<(u8, u8, u8)> {
    let mut parts = text.trim().split(':');
    let hour: i32 = parts.next()?.trim().parse().ok()?;
    let minute: i32 = parts.next()?.trim().parse().ok()?;
    let second: i32 = match parts.next() {
        Some(sec) => sec.trim().parse().ok()?,
        None => 0,
    };
    if parts.next().is_some() {
        return None;
    }
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) || !(0..60).contains(&second) {
        return None;
    }
    Some((hour as u8, minute as u8, second as u8))
}

pub(crate) fn format_time((hour, minute, second): (u8, u8, u8)) -> String {
    format!("{hour:02}:{minute:02}:{second:02}")
}

pub(super) unsafe fn create(
    backend: &mut Gtk3Backend,
    self_ptr: *mut Gtk3Backend,
    id: EltId,
) -> *mut GtkWidget {
    let entry = gtk_entry_new();
    gtk_entry_set_width_chars(entry, 10);
    gtk_widget_set_can_focus(entry, 1);
    let initial = format_time((0, 0, 0));
    let c = support::cstring(&initial);
    gtk_entry_set_text(entry, c.as_ptr());
    backend.time_values.insert(id, (0, 0, 0));
    backend.texts.insert(id, initial);
    callbacks::connect_widget_changed(entry, self_ptr, id);
    callbacks::connect_widget_activate(entry, self_ptr, id);
    callbacks::connect_widget_focus_out(entry, self_ptr, id);
    entry
}

unsafe fn set_entry_quiet(entry: *mut GtkWidget, text: &str) {
    let c = support::cstring(text);
    gtk_entry_set_text(entry, c.as_ptr());
}

pub(crate) unsafe fn set_text(
    backend: &mut Gtk3Backend,
    id: EltId,
    widget: *mut GtkWidget,
    text: &str,
) {
    let Some(time) = parse_time(text) else {
        return;
    };
    let formatted = format_time(time);
    backend.time_values.insert(id, time);
    backend.texts.insert(id, formatted.clone());
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    set_entry_quiet(widget, &formatted);
    backend.suppress_echo = previous;
}

fn strict_time_text(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 8 && bytes[2] == b':' && bytes[5] == b':'
}

unsafe fn commit(backend: &mut Gtk3Backend, id: EltId, entry: *mut GtkWidget) {
    let text = support::cstr_to_string(gtk_entry_get_text(entry));
    if let Some(time) = parse_time(&text) {
        let formatted = format_time(time);
        backend.time_values.insert(id, time);
        let changed = backend.texts.get(&id) != Some(&formatted);
        let previous = backend.suppress_echo;
        backend.suppress_echo = true;
        set_entry_quiet(entry, &formatted);
        backend.suppress_echo = previous;
        if changed {
            backend.texts.insert(id, formatted.clone());
            backend.fire_event(id, Event::TextChanged(formatted));
        }
    } else {
        let fallback = backend
            .time_values
            .get(&id)
            .copied()
            .map(format_time)
            .unwrap_or_else(|| "00:00:00".to_string());
        let previous = backend.suppress_echo;
        backend.suppress_echo = true;
        set_entry_quiet(entry, &fallback);
        backend.suppress_echo = previous;
    }
}

pub(crate) unsafe fn on_entry_changed(
    backend: &mut Gtk3Backend,
    id: EltId,
    entry: *mut GtkWidget,
) {
    if backend.suppress_echo {
        return;
    }
    let text = support::cstr_to_string(gtk_entry_get_text(entry));
    if !strict_time_text(&text) {
        return;
    }
    let Some(time) = parse_time(&text) else {
        return;
    };
    let formatted = format_time(time);
    if backend.texts.get(&id) == Some(&formatted) {
        return;
    }
    backend.time_values.insert(id, time);
    backend.texts.insert(id, formatted.clone());
    backend.fire_event(id, Event::TextChanged(formatted));
}

pub(crate) unsafe fn on_entry_activate(
    backend: &mut Gtk3Backend,
    id: EltId,
    entry: *mut GtkWidget,
) {
    if backend.suppress_echo {
        return;
    }
    commit(backend, id, entry);
}

pub(crate) unsafe fn on_entry_focus_out(
    backend: &mut Gtk3Backend,
    id: EltId,
    entry: *mut GtkWidget,
) {
    if backend.suppress_echo {
        return;
    }
    commit(backend, id, entry);
}

pub(crate) fn apply(_kind: PropKind, _value: &PropValue) -> bool {
    false
}
