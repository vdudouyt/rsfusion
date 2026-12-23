//! Hyperlink, GroupBox, HLine, VLine and Spacer.

use super::super::bridge::HostRuntime;
use super::super::support;
use super::measured_query;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};

pub(super) fn apply_hyperlink(
    host: &HostRuntime,
    _id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Text, PropValue::Text(text)) => {
            if let Err(err) = host.set_text(handle, text) {
                support::log_error(&format!("hyperlink setText failed: {err}"));
            }
            true
        }
        // The runner reads href= from the widget tree when clicked; the native
        // TextView only needs link styling and the click callback.
        (PropKind::Href, PropValue::Text(_)) => true,
        _ => false,
    }
}

pub(super) fn apply_group_box(
    host: &HostRuntime,
    _id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Title, PropValue::Text(title)) | (PropKind::Text, PropValue::Text(title)) => {
            if let Err(err) = host.set_text(handle, title) {
                support::log_error(&format!("group box setTitle failed: {err}"));
            }
            true
        }
        _ => false,
    }
}

pub(super) fn apply_line(
    _host: &HostRuntime,
    _id: EltId,
    _handle: u64,
    _prop: PropKind,
    _value: &PropValue,
) -> bool {
    false
}

pub(super) fn query_hyperlink(
    host: &HostRuntime,
    density: f32,
    handle: u64,
    what: QueryKind,
) -> Option<(i32, i32)> {
    measured_query(host, density, handle, what, 2, 80)
}
