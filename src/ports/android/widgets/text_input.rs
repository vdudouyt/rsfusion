//! `<TextField>` (single-line EditText) and `<TextArea>` (multiline EditText).

use super::super::bridge::HostRuntime;
use super::super::support;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind, SelRange};

fn apply_edit_text(
    host: &HostRuntime,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
    allow_password: bool,
) -> bool {
    match (prop, value) {
        (PropKind::Text, PropValue::Text(text)) => {
            if let Err(err) = host.set_text(handle, text) {
                support::log_error(&format!("edit text setText failed: {err}"));
            }
            true
        }
        (PropKind::Placeholder, PropValue::Text(text)) => {
            if let Err(err) = host.set_placeholder(handle, text) {
                support::log_error(&format!("edit text setPlaceholder failed: {err}"));
            }
            true
        }
        (PropKind::Password, PropValue::Bool(password)) if allow_password => {
            if let Err(err) = host.set_password(handle, *password) {
                support::log_error(&format!("edit text setPassword failed: {err}"));
            }
            true
        }
        (PropKind::LeadingIcon, PropValue::Text(name)) => {
            let bytes = crate::icon::icon_bytes(name).unwrap_or(&[]);
            if let Err(err) = host.set_icon(handle, bytes) {
                support::log_error(&format!("text field setLeadingIcon failed: {err}"));
            }
            true
        }
        (PropKind::SelRange, PropValue::SelRange(range)) => {
            let (mode, start, end) = match range {
                SelRange::None => (0, 0, 0),
                SelRange::All => (1, 0, 0),
                SelRange::Range(start, end) => (
                    2,
                    (*start).min(i32::MAX as usize) as i32,
                    (*end).min(i32::MAX as usize) as i32,
                ),
            };
            if let Err(err) = host.set_sel_range(handle, mode, start, end) {
                support::log_error(&format!("text field setSelRange failed: {err}"));
            }
            true
        }
        _ => false,
    }
}

pub(super) fn apply_field(
    host: &HostRuntime,
    _id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    apply_edit_text(host, handle, prop, value, true)
}

pub(super) fn apply_area(
    host: &HostRuntime,
    _id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    apply_edit_text(host, handle, prop, value, false)
}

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
