//! Native `<TabBar>` backed by `TabBarView.java`.

use super::super::bridge::HostRuntime;
use super::super::support;
use crate::types::{PropKind, PropValue, QueryKind};

pub(super) fn apply(
    host: &HostRuntime,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Tabs, PropValue::Options(tabs)) => {
            if let Err(err) = host.set_options(handle, tabs) {
                support::log_error(&format!("tab bar setTabs failed: {err}"));
            }
            true
        }
        (PropKind::SelectedIndex, PropValue::Int(index)) => {
            let index = (*index).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            if let Err(err) = host.set_selected_index(handle, index) {
                support::log_error(&format!("tab bar setSelectedIndex failed: {err}"));
            }
            true
        }
        _ => false,
    }
}

pub(super) fn query(
    host: &HostRuntime,
    density: f32,
    handle: u64,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let (width_px, height_px) = host.measure_view_px(handle, what as i32).ok()?;
    let width = support::px_to_dp_ceil(width_px.max(0) as f64, density);
    let height = support::px_to_dp_ceil(height_px.max(0) as f64, density).max(48);
    Some(match what {
        QueryKind::SizeHint => (width.max(100), height),
        QueryKind::MinSizeHint => (40, height),
    })
}
