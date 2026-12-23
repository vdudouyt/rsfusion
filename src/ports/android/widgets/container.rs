//! Containers are transparent native FrameLayouts. Layout is flat in the Java
//! host (containers do not own their children's views), so a container only
//! carries its background rectangle behind its descendants.

use super::super::bridge::HostRuntime;
use super::super::support;

pub(super) fn create(host: &HostRuntime, handle: u64, parent: Option<u64>) -> Result<(), String> {
    host.create_view(handle, parent, 2)
}

pub(super) fn apply(
    host: &HostRuntime,
    handle: u64,
    prop: crate::types::PropKind,
    value: &crate::types::PropValue,
) -> bool {
    match (prop, value) {
        (crate::types::PropKind::BgColor, crate::types::PropValue::Color(color)) => {
            let (r, g, b, inherit) = match support::color_rgb(*color) {
                Some((r, g, b)) => (r, g, b, false),
                None => (0, 0, 0, true),
            };
            if let Err(err) = host.set_background_rgb(handle, r, g, b, inherit) {
                support::log_error(&format!("container background failed: {err}"));
            }
            true
        }
        _ => false,
    }
}
