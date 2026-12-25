//! Native CheckBox / RadioButton / ComboBox / ListBox measurement helpers.

use super::super::bridge::HostRuntime;
use super::super::support;
use crate::types::QueryKind;

fn query_choice(
    host: &HostRuntime,
    density: f32,
    handle: u64,
    what: QueryKind,
    slack: i32,
    min_width: i32,
) -> Option<(i32, i32)> {
    let (width_px, height_px) = host.measure_view_px(handle, what as i32).ok()?;
    if width_px <= 0 || height_px <= 0 {
        return None;
    }
    let width = support::px_to_dp_ceil(width_px as f64, density).saturating_add(slack);
    let height = support::px_to_dp_ceil(height_px as f64, density).max(48);
    Some(match what {
        QueryKind::SizeHint => (width.max(80), height),
        QueryKind::MinSizeHint => (width.min(min_width), height),
    })
}

pub(super) fn query_check_box(
    host: &HostRuntime,
    density: f32,
    handle: u64,
    what: QueryKind,
) -> Option<(i32, i32)> {
    query_choice(host, density, handle, what, 1, 80)
}

pub(super) fn query_radio(
    host: &HostRuntime,
    density: f32,
    handle: u64,
    what: QueryKind,
) -> Option<(i32, i32)> {
    query_choice(host, density, handle, what, 2, 80)
}

pub(super) fn query_combo(
    host: &HostRuntime,
    density: f32,
    handle: u64,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let (width_px, height_px) = host.measure_view_px(handle, what as i32).ok()?;
    let width = support::px_to_dp_ceil(width_px.max(0) as f64, density);
    let height = support::px_to_dp_ceil(height_px.max(0) as f64, density).max(48);
    Some(match what {
        QueryKind::SizeHint => (width.max(120), height),
        QueryKind::MinSizeHint => (80, height),
    })
}

pub(super) fn query_list(what: QueryKind) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (200, 150),
        QueryKind::MinSizeHint => (80, 60),
    })
}
