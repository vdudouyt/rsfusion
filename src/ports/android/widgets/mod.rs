//! Minimal native-widget set for the Android slice-0 backend.
//!
//! Every widget is a native Android View hosted as a flat sibling under the
//! activity's content FrameLayout. The Rust layout engine supplies
//! window-absolute rectangles in dp; `apply_geometry` converts them to pixels
//! using the density captured once in `AndroidBackend::new` before handing them
//! to Java.

pub(super) mod button;
pub(super) mod container;
pub(super) mod text;
pub(super) mod window;

use super::bridge::HostRuntime;
use super::{support, AndroidBackend};
use crate::tree::{EltId, WidgetKind};
use crate::types::{PropKind, PropValue, QueryKind};

pub(super) fn create(
    backend: &mut AndroidBackend,
    kind: WidgetKind,
    handle: u64,
    parent: Option<u64>,
) {
    let Some(host) = backend.host() else {
        support::log_error(&format!(
            "create {kind:?} (handle {handle}) skipped: Android host runtime is not bound"
        ));
        return;
    };
    let code = support::kind_code(kind);
    if code == 0 {
        support::log_warn(&format!(
            "unsupported widget kind {kind:?} in slice 0; creating placeholder view"
        ));
    }
    let result = match kind {
        WidgetKind::Window => window::create(host, handle),
        WidgetKind::Container => container::create(host, handle, parent),
        WidgetKind::Button => button::create(host, handle, parent),
        WidgetKind::Text => text::create(host, handle, parent),
        _ => host.create_view(handle, parent, code),
    };
    if let Err(err) = result {
        support::log_error(&format!(
            "create {kind:?} (handle {handle}) failed: {err} (density {})",
            backend.density()
        ));
    }
}

fn apply_geometry(host: &HostRuntime, handle: u64, rect: crate::types::Rect, density: f32) {
    let (x, y, width, height) = support::rect_to_px(rect, density);
    if let Err(err) = host.set_geometry_px(handle, x, y, width, height) {
        support::log_error(&format!("setGeometryPx(handle {handle}) failed: {err}"));
    }
}

pub(super) fn apply(
    backend: &mut AndroidBackend,
    id: EltId,
    handle: u64,
    kind: WidgetKind,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(host) = backend.host() else {
        return false;
    };
    match (prop, value) {
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            if kind != WidgetKind::Window {
                apply_geometry(host, handle, *rect, backend.density());
            }
            true
        }
        (PropKind::Visible, PropValue::Bool(visible)) => {
            if let Err(err) = host.set_visible(handle, *visible) {
                support::log_error(&format!("setVisible(handle {handle}) failed: {err}"));
            }
            true
        }
        (PropKind::Enabled, PropValue::Bool(enabled)) => {
            if let Err(err) = host.set_enabled(handle, *enabled) {
                support::log_error(&format!("setEnabled(handle {handle}) failed: {err}"));
            }
            true
        }
        _ => match kind {
            WidgetKind::Window => window::apply(host, prop, value),
            WidgetKind::Container => container::apply(host, handle, prop, value),
            WidgetKind::Button => button::apply(host, id, handle, prop, value),
            WidgetKind::Text => text::apply(host, id, handle, prop, value),
            _ => false,
        },
    }
}

pub(super) fn query(
    backend: &AndroidBackend,
    kind: WidgetKind,
    handle: u64,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let host = backend.host()?;
    match kind {
        WidgetKind::Button => button::query(host, backend.density(), handle, what),
        WidgetKind::Text => text::query(host, backend.density(), handle, what),
        _ => None,
    }
}
