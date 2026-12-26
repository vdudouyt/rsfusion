use super::super::ffi::*;
use super::super::Gtk3Backend;
use crate::tree::EltId;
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
    _self_ptr: *mut Gtk3Backend,
    id: EltId,
) -> *mut GtkWidget {
    let bar = gtk_progress_bar_new();
    gtk_progress_bar_set_show_text(bar, 1);
    gtk_progress_bar_set_fraction(bar, 0.0);
    backend.int_ranges.insert(id, (0, 100));
    backend.progress_values.insert(id, 0);
    bar
}

unsafe fn sync_fraction(backend: &mut Gtk3Backend, id: EltId, bar: *mut GtkWidget) {
    let (lo, hi) = backend.int_ranges.get(&id).copied().unwrap_or((0, 100));
    let value = backend.progress_values.get(&id).copied().unwrap_or(0);
    let value = value.clamp(lo, hi);
    backend.progress_values.insert(id, value);
    let fraction = if hi > lo {
        (value - lo) as f64 / (hi - lo) as f64
    } else {
        0.0
    };
    gtk_progress_bar_set_fraction(bar, fraction.clamp(0.0, 1.0));
}

pub(crate) unsafe fn apply(
    backend: &mut Gtk3Backend,
    id: EltId,
    widget: *mut GtkWidget,
    kind: PropKind,
    value: &PropValue,
) -> bool {
    match (kind, value) {
        (PropKind::Progress, _) => {
            let Some(v) = as_i64(value) else {
                return false;
            };
            backend.progress_values.insert(id, v);
            sync_fraction(backend, id, widget);
            true
        }
        (PropKind::Min, _) | (PropKind::Max, _) => {
            let Some(v) = as_i64(value) else {
                return false;
            };
            let entry = backend.int_ranges.entry(id).or_insert((0, 100));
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
                _ => {}
            }
            sync_fraction(backend, id, widget);
            true
        }
        (PropKind::TextVisible, PropValue::Bool(visible)) => {
            gtk_progress_bar_set_show_text(widget, if *visible { 1 } else { 0 });
            true
        }
        _ => false,
    }
}
