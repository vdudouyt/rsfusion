//! Native Android `Button` and its icon/flat/down properties.

use super::super::bridge::HostRuntime;
use super::super::support;
use super::measured_query;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};

const WIDTH_SLACK_DP: i32 = 2;
const MIN_WIDTH_DP: i32 = 44;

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
                support::log_error(&format!("button setText failed: {err}"));
            }
            true
        }
        (PropKind::Icon, PropValue::Text(name)) => {
            if let Some(bytes) = crate::icon::icon_bytes(name) {
                if let Err(err) = host.set_icon(handle, bytes) {
                    support::log_error(&format!("button setIcon failed: {err}"));
                }
            }
            true
        }
        (PropKind::IconSize, PropValue::Int(size)) => {
            let size = (*size).clamp(0, i32::MAX as i64) as i32;
            if let Err(err) = host.set_icon_size(handle, size) {
                support::log_error(&format!("button setIconSize failed: {err}"));
            }
            true
        }
        (PropKind::Flat, PropValue::Bool(flat)) => {
            if let Err(err) = host.set_flat(handle, *flat) {
                support::log_error(&format!("button setFlat failed: {err}"));
            }
            true
        }
        (PropKind::Down, PropValue::Bool(down)) => {
            if let Err(err) = host.set_down(handle, *down) {
                support::log_error(&format!("button setDown failed: {err}"));
            }
            true
        }
        // Android has no dialog-default styling; accept as a no-op.
        (PropKind::Default, PropValue::Bool(_)) => true,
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
