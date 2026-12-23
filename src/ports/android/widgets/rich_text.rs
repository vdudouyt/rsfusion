//! Native `<RichTextArea>` backed by a multiline `EditText` with HTML
//! round-tripping in `NativeWidgets.java`.

use super::super::bridge::HostRuntime;
use super::super::support;
use crate::types::{PropKind, PropValue, QueryKind};

pub(super) fn apply(
    host: &HostRuntime,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Text, PropValue::Text(text)) => {
            if let Err(err) = host.set_text(handle, text) {
                support::log_error(&format!("rich text setText failed: {err}"));
            }
            true
        }
        (PropKind::Placeholder, PropValue::Text(text)) => {
            if let Err(err) = host.set_placeholder(handle, text) {
                support::log_error(&format!("rich text setPlaceholder failed: {err}"));
            }
            true
        }
        _ => false,
    }
}

pub(super) fn query(what: QueryKind) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (240, 100),
        QueryKind::MinSizeHint => (120, 48),
    })
}
