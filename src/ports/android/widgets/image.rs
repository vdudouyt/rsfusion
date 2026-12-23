//! `<Image>` — embedded icon bytes decoded by Android BitmapFactory/ImageView,
//! with a text fallback when the source is not in the view icon table.

use super::super::bridge::HostRuntime;
use super::super::{support, AndroidBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};

#[derive(Clone, Default)]
pub(in crate::ports::android) struct ImageState {
    pub(in crate::ports::android) source: String,
    pub(in crate::ports::android) icon_size: i32,
    pub(in crate::ports::android) bytes: Option<&'static [u8]>,
}

fn show(host: &HostRuntime, handle: u64, state: &ImageState) {
    if let Err(err) = host.set_image(handle, &state.source, state.bytes) {
        support::log_error(&format!("image setImage failed: {err}"));
    }
}

pub(super) fn apply(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Text, PropValue::Text(source)) => {
            let icon_size = backend
                .image_states
                .get(&id)
                .map(|state| state.icon_size)
                .unwrap_or(0);
            let state = ImageState {
                source: source.clone(),
                icon_size,
                bytes: crate::icon::icon_bytes(source),
            };
            backend.image_states.insert(id, state.clone());
            if let Some(host) = backend.host() {
                show(host, handle, &state);
            }
            true
        }
        (PropKind::IconSize, PropValue::Int(size)) => {
            let size = (*size).clamp(0, i32::MAX as i64) as i32;
            let state = backend.image_states.entry(id).or_default().clone();
            let updated = ImageState {
                icon_size: size,
                ..state
            };
            backend.image_states.insert(id, updated.clone());
            if let Some(host) = backend.host() {
                if let Err(err) = host.set_icon_size(handle, size) {
                    support::log_error(&format!("image setIconSize failed: {err}"));
                }
            }
            true
        }
        _ => false,
    }
}

pub(super) fn query(
    backend: &AndroidBackend,
    id: EltId,
    handle: u64,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let state = backend.image_states.get(&id)?;
    if let Some(bytes) = state.bytes {
        if state.icon_size > 0 {
            return Some((state.icon_size, state.icon_size));
        }
        if let Some((width, height)) = support::png_pixels(bytes) {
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
    if state.source.is_empty() {
        return None;
    }
    let font = backend.ui_font();
    let (width, height) = super::super::android_measure_text(&font, &state.source);
    (width > 0 && height > 0).then_some((width, height))
}
