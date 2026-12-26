use super::super::callbacks;
use super::super::ffi::*;
use super::super::support;
use super::super::Gtk3Backend;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};

fn days_in_month(year: i32, month: i32) -> i32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

pub(crate) fn parse_date(text: &str) -> Option<(i32, i32, i32)> {
    let mut parts = text.trim().split('-');
    let year: i32 = parts.next()?.trim().parse().ok()?;
    let month: i32 = parts.next()?.trim().parse().ok()?;
    let day: i32 = parts.next()?.trim().parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    if day < 1 || day > days_in_month(year, month) {
        return None;
    }
    Some((year, month, day))
}

pub(crate) fn format_date((year, month, day): (i32, i32, i32)) -> String {
    format!("{year:04}-{month:02}-{day:02}")
}

pub(super) unsafe fn create(
    backend: &mut Gtk3Backend,
    self_ptr: *mut Gtk3Backend,
    id: EltId,
) -> *mut GtkWidget {
    let container = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    let entry = gtk_entry_new();
    gtk_entry_set_width_chars(entry, 10);
    gtk_widget_set_can_focus(entry, 1);
    gtk_box_pack_start(container, entry, 1, 1, 0);

    let button = gtk_menu_button_new();
    gtk_button_set_label(button, support::cstring("▾").as_ptr());
    let popover = gtk_popover_new(button);
    let calendar = gtk_calendar_new();
    gtk_container_add(popover, calendar);
    gtk_widget_show(calendar);
    gtk_menu_button_set_popover(button, popover);
    gtk_box_pack_start(container, button, 0, 0, 0);

    backend.date_entries.insert(id, entry);
    backend.date_calendars.insert(id, calendar);
    backend.date_popovers.insert(id, popover);
    callbacks::connect_widget_changed(entry, self_ptr, id);
    callbacks::connect_widget_activate(entry, self_ptr, id);
    callbacks::connect_widget_focus_out(entry, self_ptr, id);
    callbacks::connect_calendar_day_selected(calendar, self_ptr, id);
    container
}

unsafe fn set_entry_quiet(entry: *mut GtkWidget, text: &str) {
    let c = support::cstring(text);
    gtk_entry_set_text(entry, c.as_ptr());
}

unsafe fn set_calendar_quiet(calendar: *mut GtkWidget, year: i32, month: i32, day: i32) {
    if !calendar.is_null() {
        rsf_gtk_calendar_set_date(calendar, year, month, day);
    }
}

pub(crate) unsafe fn set_text(
    backend: &mut Gtk3Backend,
    id: EltId,
    _widget: *mut GtkWidget,
    text: &str,
) {
    let Some(date) = parse_date(text) else {
        return;
    };
    let iso = format_date(date);
    backend.texts.insert(id, iso.clone());
    if let Some(&entry) = backend.date_entries.get(&id) {
        let previous = backend.suppress_echo;
        backend.suppress_echo = true;
        set_entry_quiet(entry, &iso);
        if let Some(&calendar) = backend.date_calendars.get(&id) {
            set_calendar_quiet(calendar, date.0, date.1, date.2);
        }
        backend.suppress_echo = previous;
    }
}

unsafe fn commit(backend: &mut Gtk3Backend, id: EltId, entry: *mut GtkWidget) {
    let text = support::cstr_to_string(gtk_entry_get_text(entry));
    if let Some(date) = parse_date(&text) {
        let iso = format_date(date);
        let previous = backend.suppress_echo;
        backend.suppress_echo = true;
        set_entry_quiet(entry, &iso);
        if let Some(&calendar) = backend.date_calendars.get(&id) {
            set_calendar_quiet(calendar, date.0, date.1, date.2);
        }
        backend.suppress_echo = previous;
        if backend.texts.get(&id) != Some(&iso) {
            backend.texts.insert(id, iso.clone());
            backend.fire_event(id, Event::TextChanged(iso));
        }
    } else {
        let fallback = backend
            .texts
            .get(&id)
            .and_then(|s| parse_date(s))
            .map(format_date)
            .unwrap_or_default();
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
    let Some(date) = parse_date(&text) else {
        return;
    };
    let iso = format_date(date);
    if text.trim() != iso {
        return;
    }
    if backend.texts.get(&id) == Some(&iso) {
        return;
    }
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    if let Some(&calendar) = backend.date_calendars.get(&id) {
        set_calendar_quiet(calendar, date.0, date.1, date.2);
    }
    backend.suppress_echo = previous;
    backend.texts.insert(id, iso.clone());
    backend.fire_event(id, Event::TextChanged(iso));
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

pub(crate) unsafe fn on_day_selected(
    backend: &mut Gtk3Backend,
    id: EltId,
    calendar: *mut GtkWidget,
) {
    if backend.suppress_echo {
        return;
    }
    let (mut year, mut month, mut day) = (0i32, 0i32, 0i32);
    rsf_gtk_calendar_get_date(calendar, &mut year, &mut month, &mut day);
    let Some(date) = parse_date(&format!("{year:04}-{month:02}-{day:02}")) else {
        return;
    };
    let iso = format_date(date);
    if let Some(&entry) = backend.date_entries.get(&id) {
        let previous = backend.suppress_echo;
        backend.suppress_echo = true;
        set_entry_quiet(entry, &iso);
        backend.suppress_echo = previous;
    }
    if let Some(&popover) = backend.date_popovers.get(&id) {
        gtk_popover_popdown(popover);
    }
    if backend.texts.get(&id) != Some(&iso) {
        backend.texts.insert(id, iso.clone());
    }
    backend.fire_event(id, Event::TextChanged(iso));
}

pub(crate) fn apply(_kind: PropKind, _value: &PropValue) -> bool {
    false
}
