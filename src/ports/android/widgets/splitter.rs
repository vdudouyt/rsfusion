//! Native `<Splitter>`; the Java `SplitterView` owns pane adoption, clipping,
//! divider dragging and shares, while Rust forwards orientation and geometry.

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
        (PropKind::Orientation, PropValue::Bool(horizontal)) => {
            if let Err(err) = host.set_orientation(handle, *horizontal) {
                support::log_error(&format!("splitter setOrientation failed: {err}"));
            }
            true
        }
        _ => false,
    }
}

pub(super) fn query(_what: QueryKind) -> Option<(i32, i32)> {
    None
}
