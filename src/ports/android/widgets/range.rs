//! Range and numeric widgets: ProgressBar, Slider, SpinBox, DoubleSpinBox.

use super::super::bridge::HostRuntime;
use super::super::support;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};

fn is_float(value: &PropValue) -> bool {
    matches!(value, PropValue::Float(_))
}

pub(super) fn apply_progress(
    host: &HostRuntime,
    _id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Progress, value) => {
            let Some(number) = support::prop_number(value) else {
                return false;
            };
            if let Err(err) = host.set_progress(handle, number, is_float(value)) {
                support::log_error(&format!("progress setProgress failed: {err}"));
            }
            true
        }
        (PropKind::Min, value) => {
            let Some(number) = support::prop_number(value) else {
                return false;
            };
            if let Err(err) = host.set_min(handle, number, is_float(value)) {
                support::log_error(&format!("progress setMin failed: {err}"));
            }
            true
        }
        (PropKind::Max, value) => {
            let Some(number) = support::prop_number(value) else {
                return false;
            };
            if let Err(err) = host.set_max(handle, number, is_float(value)) {
                support::log_error(&format!("progress setMax failed: {err}"));
            }
            true
        }
        (PropKind::TextVisible, PropValue::Bool(visible)) => {
            if let Err(err) = host.set_text_visible(handle, *visible) {
                support::log_error(&format!("progress setTextVisible failed: {err}"));
            }
            true
        }
        _ => false,
    }
}

pub(super) fn apply_slider(
    host: &HostRuntime,
    _id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(number) = support::prop_number(value) else {
        return false;
    };
    let result = match prop {
        PropKind::Min => host.set_min(handle, number, is_float(value)),
        PropKind::Max => host.set_max(handle, number, is_float(value)),
        PropKind::Value => host.set_value(handle, number, is_float(value)),
        _ => return false,
    };
    if let Err(err) = result {
        support::log_error(&format!("slider set property failed: {err}"));
    }
    true
}

pub(super) fn apply_spin(
    host: &HostRuntime,
    _id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(number) = support::prop_number(value) else {
        return false;
    };
    let result = match prop {
        PropKind::Min => host.set_min(handle, number, is_float(value)),
        PropKind::Max => host.set_max(handle, number, is_float(value)),
        PropKind::Value => host.set_value(handle, number, is_float(value)),
        _ => return false,
    };
    if let Err(err) = result {
        support::log_error(&format!("spinbox set property failed: {err}"));
    }
    true
}

pub(super) fn apply_double_spin(
    host: &HostRuntime,
    _id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Decimals, PropValue::Int(decimals)) => {
            let decimals = (*decimals).clamp(0, 20) as i32;
            if let Err(err) = host.set_decimals(handle, decimals) {
                support::log_error(&format!("double spinbox setDecimals failed: {err}"));
            }
            true
        }
        (PropKind::Min, value) => {
            let Some(number) = support::prop_number(value) else {
                return false;
            };
            if let Err(err) = host.set_min(handle, number, is_float(value)) {
                support::log_error(&format!("double spinbox setMin failed: {err}"));
            }
            true
        }
        (PropKind::Max, value) => {
            let Some(number) = support::prop_number(value) else {
                return false;
            };
            if let Err(err) = host.set_max(handle, number, is_float(value)) {
                support::log_error(&format!("double spinbox setMax failed: {err}"));
            }
            true
        }
        (PropKind::Value, value) => {
            let Some(number) = support::prop_number(value) else {
                return false;
            };
            if let Err(err) = host.set_value(handle, number, is_float(value)) {
                support::log_error(&format!("double spinbox setValue failed: {err}"));
            }
            true
        }
        _ => false,
    }
}

pub(super) fn query_progress(what: QueryKind) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (100, 20),
        QueryKind::MinSizeHint => (40, 20),
    })
}

pub(super) fn query_slider(what: QueryKind) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (150, 48),
        QueryKind::MinSizeHint => (40, 48),
    })
}

pub(super) fn query_spin(what: QueryKind) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (180, 48),
        QueryKind::MinSizeHint => (150, 48),
    })
}

pub(super) fn query_double_spin(what: QueryKind) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (180, 48),
        QueryKind::MinSizeHint => (150, 48),
    })
}
