//! Native Android `TextView` for `<Text>` labels.

use super::super::bridge::HostRuntime;
use super::super::support;
use super::measured_query;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};

const WIDTH_SLACK_DP: i32 = 1;
const MIN_WIDTH_DP: i32 = 80;

pub(super) fn apply(
    host: &HostRuntime,
    _id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Text, PropValue::Text(text)) => {
            if let Err(err) = host.set_text(handle, text) {
                support::log_error(&format!("text setText failed: {err}"));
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
    measured_query(host, density, handle, what, WIDTH_SLACK_DP, MIN_WIDTH_DP)
}
