//! Window nodes. The main window is backed by the activity's content
//! FrameLayout in the Java host; this module forwards title updates and accepts
//! the layout-only properties the runner sends to the root node.

use super::super::bridge::HostRuntime;
use super::super::support;

pub(super) fn create(host: &HostRuntime, handle: u64) -> Result<(), String> {
    // The Java host maps the Window handle onto its content root; calling
    // createView keeps the mapping uniform with every other node.
    host.create_view(handle, None, 1)
}

pub(super) fn apply(
    host: &HostRuntime,
    prop: crate::types::PropKind,
    value: &crate::types::PropValue,
) -> bool {
    match (prop, value) {
        (crate::types::PropKind::Title, crate::types::PropValue::Text(title)) => {
            if let Err(err) = host.set_window_title(title) {
                support::log_error(&format!("setWindowTitle failed: {err}"));
            }
            true
        }
        (crate::types::PropKind::Geometry, _) | (crate::types::PropKind::MinimumSize, _) => true,
        _ => false,
    }
}
