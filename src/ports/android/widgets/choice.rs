//! CheckBox, RadioButton, ComboBox and ListBox.

use super::super::bridge::HostRuntime;
use super::super::support;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};

fn set_text(host: &HostRuntime, handle: u64, text: &str, what: &str) -> bool {
    if let Err(err) = host.set_text(handle, text) {
        support::log_error(&format!("{what} setText failed: {err}"));
    }
    true
}

fn set_icon(host: &HostRuntime, handle: u64, value: &PropValue, what: &str) -> bool {
    let PropValue::Text(name) = value else {
        return false;
    };
    let bytes = crate::icon::icon_bytes(name).unwrap_or(&[]);
    if let Err(err) = host.set_icon(handle, bytes) {
        support::log_error(&format!("{what} setIcon failed: {err}"));
    }
    true
}

fn set_icon_size(host: &HostRuntime, handle: u64, value: &PropValue, what: &str) -> bool {
    let PropValue::Int(size) = value else {
        return false;
    };
    let size = (*size).clamp(0, i32::MAX as i64) as i32;
    if let Err(err) = host.set_icon_size(handle, size) {
        support::log_error(&format!("{what} setIconSize failed: {err}"));
    }
    true
}

pub(super) fn apply_check_box(
    host: &HostRuntime,
    _id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Text, PropValue::Text(text)) => set_text(host, handle, text, "checkbox"),
        (PropKind::Icon, value) => set_icon(host, handle, value, "checkbox"),
        (PropKind::IconSize, value) => set_icon_size(host, handle, value, "checkbox"),
        (PropKind::Checked, PropValue::Bool(checked)) => {
            if let Err(err) = host.set_checked(handle, *checked) {
                support::log_error(&format!("checkbox setChecked failed: {err}"));
            }
            true
        }
        _ => false,
    }
}

pub(super) fn apply_radio(
    host: &HostRuntime,
    _id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Text, PropValue::Text(text)) => set_text(host, handle, text, "radio"),
        (PropKind::Icon, value) => set_icon(host, handle, value, "radio"),
        (PropKind::IconSize, value) => set_icon_size(host, handle, value, "radio"),
        (PropKind::Checked, PropValue::Bool(checked)) => {
            if let Err(err) = host.set_checked(handle, *checked) {
                support::log_error(&format!("radio setChecked failed: {err}"));
            }
            true
        }
        _ => false,
    }
}

pub(super) fn apply_combo(
    host: &HostRuntime,
    _id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Options, PropValue::Options(options)) => {
            if let Err(err) = host.set_options(handle, options) {
                support::log_error(&format!("combo setOptions failed: {err}"));
            }
            true
        }
        (PropKind::Text, PropValue::Text(text)) => set_text(host, handle, text, "combo"),
        (PropKind::Selection, PropValue::Selection(indices)) => {
            if let Err(err) = host.set_selection(handle, indices) {
                support::log_error(&format!("combo setSelection failed: {err}"));
            }
            true
        }
        _ => false,
    }
}

pub(super) fn apply_list(
    host: &HostRuntime,
    _id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Options, PropValue::Options(options)) => {
            if let Err(err) = host.set_options(handle, options) {
                support::log_error(&format!("list setOptions failed: {err}"));
            }
            true
        }
        (PropKind::Selection, PropValue::Selection(indices)) => {
            if let Err(err) = host.set_selection(handle, indices) {
                support::log_error(&format!("list setSelection failed: {err}"));
            }
            true
        }
        _ => false,
    }
}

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
