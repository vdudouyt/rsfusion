//! Native Android Button measurement helpers (property logic in `native.rs`).

use super::super::bridge::HostRuntime;
use super::super::AndroidBackend;
use super::measured_query;
use crate::types::QueryKind;

pub(super) fn query(
    _backend: &AndroidBackend,
    host: &HostRuntime,
    density: f32,
    handle: u64,
    what: QueryKind,
) -> Option<(i32, i32)> {
    measured_query(host, density, handle, what, 2, 44)
}
