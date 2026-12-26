use super::super::callbacks;
use super::super::ffi::*;
use super::super::Gtk3Backend;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};

fn as_f64(value: &PropValue) -> Option<f64> {
    match value {
        PropValue::Float(v) => Some(*v),
        PropValue::Int(v) => Some(*v as f64),
        _ => None,
    }
}

pub(super) unsafe fn create(
    backend: &mut Gtk3Backend,
    self_ptr: *mut Gtk3Backend,
    id: EltId,
) -> *mut GtkWidget {
    let spin = gtk_spin_button_new_with_range(0.0, 99.99, 0.01);
    gtk_spin_button_set_digits(spin, 2);
    gtk_spin_button_set_increments(spin, 0.01, 0.1);
    callbacks::connect_spin_value_changed(spin, self_ptr, id);
    backend.float_ranges.insert(id, (0.0, 99.99));
    backend.decimals.insert(id, 2);
    spin
}

unsafe fn sync_display(backend: &mut Gtk3Backend, id: EltId, spin: *mut GtkWidget) {
    let (lo, hi) = backend.float_ranges.get(&id).copied().unwrap_or((0.0, 99.99));
    let current = gtk_spin_button_get_value(spin);
    let raw = *backend.requested_float_values.entry(id).or_insert(current);
    let (disp_lo, disp_hi) = if lo <= hi { (lo, hi) } else { (hi, lo) };
    let clamped = raw.clamp(disp_lo, disp_hi);
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    gtk_spin_button_set_range(spin, disp_lo, disp_hi);
    gtk_spin_button_set_value(spin, clamped);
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
            let Some(v) = as_f64(value) else {
                return false;
            };
            let entry = backend.float_ranges.entry(id).or_insert((0.0, 99.99));
            match kind {
                PropKind::Min => {
                    if v.is_finite() {
                        entry.0 = v;
                        if entry.1 < v {
                            entry.1 = v;
                        }
                    } else {
                        return false;
                    }
                }
                PropKind::Max => {
                    if v.is_finite() {
                        entry.1 = v.max(entry.0);
                    } else {
                        return false;
                    }
                }
                PropKind::Value => {
                    if !v.is_finite() {
                        return false;
                    }
                    backend.requested_float_values.insert(id, v);
                }
                _ => {}
            }
            sync_display(backend, id, widget);
            true
        }
        (PropKind::Decimals, PropValue::Int(decimals)) => {
            let decimals = (*decimals).clamp(0, 20) as i32;
            backend.decimals.insert(id, decimals);
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            gtk_spin_button_set_digits(widget, decimals);
            backend.suppress_echo = previous;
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
    let value = gtk_spin_button_get_value(spin);
    backend.requested_float_values.insert(id, value);
    backend.fire_event(id, Event::ValueChangedFloat(value));
}
