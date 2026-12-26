use super::super::callbacks;
use super::super::ffi::*;
use super::super::Gtk3Backend;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use std::ffi::c_void;

#[derive(Clone, Copy)]
pub(crate) struct ScrollBarState {
    pub horizontal: bool,
    pub page_step: i64,
}

fn adjustment_of(bar: *mut GtkWidget) -> *mut GtkAdjustment {
    unsafe { gtk_range_get_adjustment(bar) }
}

/// Apply the current raw range/value to the native adjustment. The displayed
/// value is clamped to the visible range, while the requested raw value stays
/// in `backend.requested_int_values` so a later bounds change can re-reveal it.
unsafe fn configure(backend: &mut Gtk3Backend, id: EltId, bar: *mut GtkWidget) {
    let adjustment = adjustment_of(bar);
    if adjustment.is_null() {
        return;
    }
    let (lo, hi) = backend.int_ranges.get(&id).copied().unwrap_or((0, 100));
    let page = backend
        .scroll_bars
        .get(&id)
        .map(|s| s.page_step.max(1))
        .unwrap_or(10);
    let current = gtk_adjustment_get_value(adjustment).round() as i64;
    let raw = *backend.requested_int_values.entry(id).or_insert(current);
    let (disp_lo, disp_hi) = (lo.min(hi), lo.max(hi));
    let clamped = raw.clamp(disp_lo, disp_hi);
    // GtkAdjustment's maximum value is upper - page_size. Qt's QScrollBar
    // maximum is reachable, so upper is max + page to let the thumb reach both
    // ends of the track.
    let upper = disp_hi + page;
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    gtk_adjustment_configure(
        adjustment,
        clamped as f64,
        disp_lo as f64,
        upper as f64,
        1.0,
        page as f64,
        page as f64,
    );
    backend.suppress_echo = previous;
}

pub(super) unsafe fn create(
    backend: &mut Gtk3Backend,
    self_ptr: *mut Gtk3Backend,
    id: EltId,
) -> *mut GtkWidget {
    let adjustment = gtk_adjustment_new(0.0, 0.0, 110.0, 1.0, 10.0, 10.0);
    let bar = gtk_scrollbar_new(GTK_ORIENTATION_VERTICAL, adjustment);
    callbacks::connect_adjustment_changed(adjustment, self_ptr, id);
    backend.int_ranges.insert(id, (0, 100));
    backend
        .scroll_bars
        .insert(id, ScrollBarState { horizontal: false, page_step: 10 });
    bar
}

pub(crate) unsafe fn apply(
    backend: &mut Gtk3Backend,
    id: EltId,
    widget: *mut GtkWidget,
    kind: PropKind,
    value: &PropValue,
) -> bool {
    match (kind, value) {
        (PropKind::Min, PropValue::Int(v)) => {
            let entry = backend.int_ranges.entry(id).or_insert((0, 100));
            entry.0 = *v;
            if entry.1 < entry.0 {
                entry.1 = entry.0;
            }
            configure(backend, id, widget);
            true
        }
        (PropKind::Max, PropValue::Int(v)) => {
            let entry = backend.int_ranges.entry(id).or_insert((0, 100));
            entry.1 = (*v).max(entry.0);
            configure(backend, id, widget);
            true
        }
        (PropKind::PageStep, PropValue::Int(v)) => {
            let page = (*v).max(1);
            backend
                .scroll_bars
                .entry(id)
                .or_insert(ScrollBarState { horizontal: false, page_step: 10 })
                .page_step = page;
            configure(backend, id, widget);
            true
        }
        (PropKind::Orientation, PropValue::Bool(horizontal)) => {
            let state = backend
                .scroll_bars
                .entry(id)
                .or_insert(ScrollBarState { horizontal: false, page_step: 10 });
            let changed = state.horizontal != *horizontal;
            state.horizontal = *horizontal;
            if changed {
                gtk_orientable_set_orientation(
                    widget as *mut c_void,
                    if *horizontal {
                        GTK_ORIENTATION_HORIZONTAL
                    } else {
                        GTK_ORIENTATION_VERTICAL
                    },
                );
                gtk_widget_queue_resize(widget);
                configure(backend, id, widget);
            }
            true
        }
        (PropKind::Value, PropValue::Int(v)) => {
            backend.requested_int_values.insert(id, *v);
            configure(backend, id, widget);
            true
        }
        _ => false,
    }
}
