//! DatePicker / TimePicker measurement helpers.

use super::super::bridge::HostRuntime;
use super::super::support;
use crate::types::QueryKind;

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
