//! Native Android TextView measurement helpers.

use super::super::bridge::HostRuntime;
use super::measured_query;
use crate::types::QueryKind;

pub(super) fn query(
    host: &HostRuntime,
    density: f32,
    handle: u64,
    what: QueryKind,
) -> Option<(i32, i32)> {
    measured_query(host, density, handle, what, 1, 80)
}
