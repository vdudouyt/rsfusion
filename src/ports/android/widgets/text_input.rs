//! Native Android EditText measurement helpers.

use super::super::bridge::HostRuntime;
use super::super::support;
use crate::types::QueryKind;

pub(super) fn query_field(
    host: &HostRuntime,
    density: f32,
    handle: u64,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let (width_px, height_px) = host.measure_view_px(handle, what as i32).ok()?;
    let width = support::px_to_dp_ceil(width_px.max(0) as f64, density);
    let height = support::px_to_dp_ceil(height_px.max(0) as f64, density).max(24);
    Some(match what {
        QueryKind::SizeHint => (width.max(150), height),
        QueryKind::MinSizeHint => (50, height),
    })
}

pub(super) fn query_area(what: QueryKind) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (240, 100),
        QueryKind::MinSizeHint => (120, 48),
    })
}
