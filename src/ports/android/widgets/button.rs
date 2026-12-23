//! Native Android `Button` with a click listener that posts a non-blocking
//! event into the Rust core thread's queue.

use super::super::bridge::HostRuntime;
use super::super::support;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};

const WIDTH_SLACK_DP: i32 = 2;
const MIN_WIDTH_DP: i32 = 44;

pub(super) fn create(host: &HostRuntime, handle: u64, parent: Option<u64>) -> Result<(), String> {
    host.create_view(handle, parent, 3)
}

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
        (PropKind::FgColor, PropValue::Color(color)) => {
            let (r, g, b, inherit) = match support::color_rgb(*color) {
                Some((r, g, b)) => (r, g, b, false),
                None => (0, 0, 0, true),
            };
            if let Err(err) = host.set_text_color_rgb(handle, r, g, b, inherit) {
                support::log_error(&format!("button foreground failed: {err}"));
            }
            true
        }
        (PropKind::BgColor, PropValue::Color(color)) => {
            let (r, g, b, inherit) = match support::color_rgb(*color) {
                Some((r, g, b)) => (r, g, b, false),
                None => (0, 0, 0, true),
            };
            if let Err(err) = host.set_background_rgb(handle, r, g, b, inherit) {
                support::log_error(&format!("button background failed: {err}"));
            }
            true
        }
        _ => false,
    }
}

pub(super) fn query(
    host: &HostRuntime,
    density: f32,
    handle: u64,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let (width_px, height_px) = host.measure_view_px(handle, what as i32).ok()?;
    if width_px <= 0 || height_px <= 0 {
        return None;
    }
    let width = support::px_to_dp_ceil(width_px as f64, density) + WIDTH_SLACK_DP;
    let height = support::px_to_dp_ceil(height_px as f64, density);
    Some(match what {
        QueryKind::SizeHint => (width, height),
        QueryKind::MinSizeHint => (width.min(MIN_WIDTH_DP), height),
    })
}
