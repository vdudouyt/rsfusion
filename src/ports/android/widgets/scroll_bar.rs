//! Native `<ScrollBar>` backed by `ScrollBarView.java`.

use super::super::{support, AndroidBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};

pub(super) fn apply(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Orientation, PropValue::Bool(horizontal)) => {
            if let Some(host) = backend.host() {
                if let Err(err) = host.set_orientation(handle, *horizontal) {
                    support::log_error(&format!("scroll bar setOrientation failed: {err}"));
                }
            }
            backend.set_scroll_bar_horizontal(id, *horizontal);
            true
        }
        (PropKind::PageStep, PropValue::Int(page)) => {
            let Some(host) = backend.host() else {
                return false;
            };
            if let Err(err) = host.set_page_step(handle, *page) {
                support::log_error(&format!("scroll bar setPageStep failed: {err}"));
            }
            true
        }
        (PropKind::Min, value) => {
            let Some(number) = support::prop_number(value) else {
                return false;
            };
            let Some(host) = backend.host() else {
                return false;
            };
            if let Err(err) = host.set_min(handle, number, false) {
                support::log_error(&format!("scroll bar setMin failed: {err}"));
            }
            true
        }
        (PropKind::Max, value) => {
            let Some(number) = support::prop_number(value) else {
                return false;
            };
            let Some(host) = backend.host() else {
                return false;
            };
            if let Err(err) = host.set_max(handle, number, false) {
                support::log_error(&format!("scroll bar setMax failed: {err}"));
            }
            true
        }
        (PropKind::Value, value) => {
            let Some(number) = support::prop_number(value) else {
                return false;
            };
            let Some(host) = backend.host() else {
                return false;
            };
            if let Err(err) = host.set_value(handle, number, false) {
                support::log_error(&format!("scroll bar setValue failed: {err}"));
            }
            true
        }
        _ => false,
    }
}

pub(super) fn query(
    backend: &AndroidBackend,
    id: EltId,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let horizontal = backend.scroll_bar_horizontal(id);
    Some(match (what, horizontal) {
        (QueryKind::SizeHint, true) => (100, 16),
        (QueryKind::SizeHint, false) => (16, 100),
        (QueryKind::MinSizeHint, true) => (40, 16),
        (QueryKind::MinSizeHint, false) => (16, 40),
    })
}
