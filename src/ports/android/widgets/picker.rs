//! Native inline DatePicker and TimePicker.

use super::super::bridge::HostRuntime;
use super::super::support;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};

pub(super) fn apply_date(
    host: &HostRuntime,
    _id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Text, PropValue::Text(text)) => {
            if let Err(err) = host.set_text(handle, text) {
                support::log_error(&format!("date picker setText failed: {err}"));
            }
            true
        }
        // Min/Max are not handled by the iOS date picker either; accept as
        // no-ops rather than rejecting the prop.
        (PropKind::Min, _) | (PropKind::Max, _) => true,
        _ => false,
    }
}

pub(super) fn apply_time(
    host: &HostRuntime,
    _id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Text, PropValue::Text(text)) => {
            if let Err(err) = host.set_text(handle, text) {
                support::log_error(&format!("time picker setText failed: {err}"));
            }
            true
        }
        (PropKind::Min, _) | (PropKind::Max, _) => true,
        _ => false,
    }
}

fn query_picker(
    host: &HostRuntime,
    density: f32,
    handle: u64,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let (width_px, height_px) = host.measure_view_px(handle, what as i32).ok()?;
    let width = support::px_to_dp_ceil(width_px.max(0) as f64, density);
    let height = support::px_to_dp_ceil(height_px.max(0) as f64, density).max(48);
    Some(match what {
        QueryKind::SizeHint => (width.max(150), height),
        QueryKind::MinSizeHint => (50, height),
    })
}

pub(super) fn query_date(
    host: &HostRuntime,
    density: f32,
    handle: u64,
    what: QueryKind,
) -> Option<(i32, i32)> {
    query_picker(host, density, handle, what)
}

pub(super) fn query_time(
    host: &HostRuntime,
    density: f32,
    handle: u64,
    what: QueryKind,
) -> Option<(i32, i32)> {
    query_picker(host, density, handle, what)
}
