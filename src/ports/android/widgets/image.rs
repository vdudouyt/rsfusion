//! Image size hint helper (widget logic lives in `native.rs`).

use super::super::{support, AndroidBackend};
use crate::tree::EltId;
use crate::types::QueryKind;

pub(super) fn query(
    backend: &AndroidBackend,
    id: EltId,
    handle: u64,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let state = backend.widget_states.get(&id)?;
    let source = state.image_source.clone();
    let icon_size = state.icon_size_dp;
    if !state.image_bytes.is_empty() {
        if icon_size > 0 {
            return Some((icon_size, icon_size));
        }
        if let Some((width, height)) = support::png_pixels(&state.image_bytes) {
            return Some((
                width.max(1).min(i32::MAX as u32) as i32,
                height.max(1).min(i32::MAX as u32) as i32,
            ));
        }
        if let Some(host) = backend.host() {
            if let Ok((width_px, height_px)) = host.measure_view_px(handle, what as i32) {
                if width_px > 0 && height_px > 0 {
                    return Some((
                        support::px_to_dp_ceil(width_px as f64, backend.density()),
                        support::px_to_dp_ceil(height_px as f64, backend.density()),
                    ));
                }
            }
        }
    }
    if source.is_empty() {
        return None;
    }
    let font = backend.ui_font();
    let (width, height) = super::super::android_measure_text(&font, &source);
    (width > 0 && height > 0).then_some((width, height))
}
