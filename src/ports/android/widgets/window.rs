//! Main window properties: title, layout-only hints and accepted no-ops.

use super::super::bridge::HostRuntime;
use super::super::support;
use crate::types::{PropKind, PropValue};

pub(super) fn apply(host: &HostRuntime, handle: u64, prop: PropKind, value: &PropValue) -> bool {
    match (prop, value) {
        (PropKind::Title, PropValue::Text(title)) => {
            if let Err(err) = host.set_window_title(handle, title) {
                support::log_error(&format!("setWindowTitle failed: {err}"));
            }
            true
        }
        (PropKind::Geometry, _) | (PropKind::MinimumSize, _) => true,
        _ => false,
    }
}
