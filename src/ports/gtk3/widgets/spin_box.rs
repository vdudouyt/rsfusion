use super::super::callbacks;
use super::super::ffi::*;
use super::super::Gtk3Backend;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};

fn as_i64(value: &PropValue) -> Option<i64> {
    match value {
        PropValue::Int(v) => Some(*v),
        PropValue::Float(v) if v.is_finite() => Some(v.round() as i64),
        _ => None,
    }
}

pub(super) unsafe fn create(
    backend: &mut Gtk3Backend,
    self_ptr: *mut Gtk3Backend,
    id: EltId,
) -> *mut GtkWidget {
    let spin = gtk_spin_button_new_with_range(0.0, 99.0, 1.0);
    gtk_spin_button_set_digits(spin, 0);
    gtk_spin_button_set_increments(spin, 1.0, 10.0);
    callbacks::connect_spin_value_changed(spin, self_ptr, id);
    backend.int_ranges.insert(id, (0, 99));
    spin
}

unsafe fn sync_display(backend: &mut Gtk3Backend, id: EltId, spin: *mut GtkWidget) {
    let (lo, hi) = backend.int_ranges.get(&id).copied().unwrap_or((0, 99));
    let current = gtk_spin_button_get_value_as_int(spin) as i64;
    let raw = *backend.requested_int_values.entry(id).or_insert(current);
    let (disp_lo, disp_hi) = (lo.min(hi), lo.max(hi));
    let clamped = raw.clamp(disp_lo, disp_hi);
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    gtk_spin_button_set_range(spin, disp_lo as f64, disp_hi as f64);
    gtk_spin_button_set_value(spin, clamped as f64);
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
        (PropKind::Min, _) | (PropKind::Max, _) | (PropKind::Value, _) => {
            let Some(v) = as_i64(value) else {
                return false;
            };
            let entry = backend.int_ranges.entry(id).or_insert((0, 99));
            match kind {
                PropKind::Min => {
                    entry.0 = v;
                    if entry.1 < v {
                        entry.1 = v;
                    }
                }
                PropKind::Max => {
                    entry.1 = v.max(entry.0);
                }
                PropKind::Value => {
                    backend.requested_int_values.insert(id, v);
                }
                _ => {}
            }
            sync_display(backend, id, widget);
            true
        }
        _ => false,
    }
}

pub(crate) unsafe fn on_value_changed(
    backend: &mut Gtk3Backend,
    id: EltId,
    spin: *mut GtkWidget,
) {
    let value = gtk_spin_button_get_value_as_int(spin) as i64;
    backend.requested_int_values.insert(id, value);
    backend.fire_event(id, Event::ValueChanged(value));
}
