use super::super::callbacks;
use super::super::ffi::*;
use super::super::Gtk3Backend;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use std::ffi::c_void;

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
    let adjustment = gtk_adjustment_new(0.0, 0.0, 99.0, 1.0, 10.0, 0.0);
    let scale = gtk_scale_new(GTK_ORIENTATION_HORIZONTAL, adjustment);
    gtk_scale_set_draw_value(scale, 0);
    callbacks::connect_adjustment_changed(adjustment, self_ptr, id);
    backend.int_ranges.insert(id, (0, 99));
    scale
}

unsafe fn range_adjustment(scale: *mut GtkWidget) -> Option<*mut GtkAdjustment> {
    let adjustment = gtk_range_get_adjustment(scale);
    if adjustment.is_null() {
        None
    } else {
        Some(adjustment)
    }
}

/// Show the requested raw value clamped to the current bounds. The requested
/// value itself stays in `backend.requested_int_values`, so a bounds change
/// later can reveal the original value again.
pub(crate) unsafe fn sync_display(backend: &mut Gtk3Backend, id: EltId, scale: *mut GtkWidget) {
    let (lo, hi) = backend.int_ranges.get(&id).copied().unwrap_or((0, 99));
    let current = range_adjustment(scale)
        .map(|adj| gtk_adjustment_get_value(adj).round() as i64)
        .unwrap_or(lo);
    let raw = *backend.requested_int_values.entry(id).or_insert(current);
    let (disp_lo, disp_hi) = (lo.min(hi), lo.max(hi));
    let clamped = raw.clamp(disp_lo, disp_hi);
    let Some(adjustment) = range_adjustment(scale) else {
        return;
    };
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    gtk_adjustment_configure(
        adjustment,
        clamped as f64,
        disp_lo as f64,
        disp_hi as f64,
        1.0,
        10.0,
        0.0,
    );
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
        (PropKind::Orientation, PropValue::Bool(horizontal)) => {
            gtk_orientable_set_orientation(
                widget as *mut c_void,
                if *horizontal {
                    GTK_ORIENTATION_HORIZONTAL
                } else {
                    GTK_ORIENTATION_VERTICAL
                },
            );
            gtk_widget_queue_resize(widget);
            true
        }
        _ => false,
    }
}
