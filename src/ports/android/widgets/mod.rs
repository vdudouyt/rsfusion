//! Native Android widget property dispatch and measurement helpers.
//!
//! Every widget is a native Android View hosted as a flat sibling under the
//! activity's content FrameLayout by `NativeWidgets.java`. The Rust layout
//! engine supplies window-absolute rectangles in dp; `apply_geometry` converts
//! them to pixels using the density captured once in `AndroidBackend::new`.
//!
//! Common props (geometry, enabled, colors, alignment, tooltip, focus) are
//! handled here and forwarded through the session-bound `HostRuntime`; widget
//! modules own their widget-specific props and size hints.

pub(super) mod button;
pub(super) mod choice;
pub(super) mod container;
pub(super) mod display;
pub(super) mod image;
pub(super) mod picker;
pub(super) mod range;
pub(super) mod rich_text;
pub(super) mod scroll_bar;
pub(super) mod self_drawn;
pub(super) mod splitter;
pub(super) mod table;
pub(super) mod tabs;
pub(super) mod text;
pub(super) mod text_input;
pub(super) mod tree;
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
    if let Err(err) = host.create_view(handle, parent, support::kind_code(kind)) {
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
        (PropKind::FgColor, PropValue::Color(color)) => {
            let (r, g, b, inherit) = support::split_color(*color);
            if let Err(err) = host.set_text_color_rgb(handle, r, g, b, inherit) {
                support::log_error(&format!("setTextColor(handle {handle}) failed: {err}"));
            }
            true
        }
        (PropKind::BgColor, PropValue::Color(color)) => {
            let (r, g, b, inherit) = support::split_color(*color);
            if let Err(err) = host.set_background_rgb(handle, r, g, b, inherit) {
                support::log_error(&format!("setBackground(handle {handle}) failed: {err}"));
            }
            true
        }
        (PropKind::Align, PropValue::Text(align)) => {
            if let Err(err) = host.set_align(handle, align) {
                support::log_error(&format!("setAlign(handle {handle}) failed: {err}"));
            }
            true
        }
        (PropKind::Tooltip, PropValue::Text(text)) => {
            if let Err(err) = host.set_tooltip(handle, text) {
                support::log_error(&format!("setTooltip(handle {handle}) failed: {err}"));
            }
            true
        }
        (PropKind::Focus, PropValue::Bool(focused)) => {
            if let Err(err) = host.set_focus(handle, *focused) {
                support::log_error(&format!("setFocus(handle {handle}) failed: {err}"));
            }
            true
        }
        _ => match kind {
            WidgetKind::Window => window::apply(host, prop, value),
            WidgetKind::Container => container::apply(host, handle, prop, value),
            WidgetKind::Button => button::apply(host, id, handle, prop, value),
            WidgetKind::Text => text::apply(host, id, handle, prop, value),
            WidgetKind::TextField => text_input::apply_field(host, id, handle, prop, value),
            WidgetKind::TextArea => text_input::apply_area(host, id, handle, prop, value),
            WidgetKind::CheckBox => choice::apply_check_box(host, id, handle, prop, value),
            WidgetKind::RadioButton => choice::apply_radio(host, id, handle, prop, value),
            WidgetKind::ComboBox => choice::apply_combo(host, id, handle, prop, value),
            WidgetKind::ListBox => choice::apply_list(host, id, handle, prop, value),
            WidgetKind::ProgressBar => range::apply_progress(host, id, handle, prop, value),
            WidgetKind::Slider => range::apply_slider(host, id, handle, prop, value),
            WidgetKind::SpinBox => range::apply_spin(host, id, handle, prop, value),
            WidgetKind::DoubleSpinBox => range::apply_double_spin(host, id, handle, prop, value),
            WidgetKind::DatePicker => picker::apply_date(host, id, handle, prop, value),
            WidgetKind::TimePicker => picker::apply_time(host, id, handle, prop, value),
            WidgetKind::Image => image::apply(backend, id, handle, prop, value),
            WidgetKind::Hyperlink => display::apply_hyperlink(host, id, handle, prop, value),
            WidgetKind::GroupBox => display::apply_group_box(host, id, handle, prop, value),
            WidgetKind::HLine => display::apply_line(host, id, handle, prop, value),
            WidgetKind::VLine => display::apply_line(host, id, handle, prop, value),
            WidgetKind::Spacer => false,
            WidgetKind::ScrollBar => scroll_bar::apply(backend, id, handle, prop, value),
            WidgetKind::TabBar => tabs::apply(host, handle, prop, value),
            WidgetKind::Splitter => splitter::apply(host, handle, prop, value),
            WidgetKind::SelfDrawn => self_drawn::apply(host, handle, prop, value),
            WidgetKind::RichTextArea => rich_text::apply(host, handle, prop, value),
            WidgetKind::Table => table::apply(host, handle, prop, value),
            WidgetKind::Tree => tree::apply(host, handle, prop, value),
        },
    }
}

pub(super) fn measured_query(
    host: &HostRuntime,
    density: f32,
    handle: u64,
    what: QueryKind,
    width_slack: i32,
    min_width: i32,
) -> Option<(i32, i32)> {
    let (width_px, height_px) = host.measure_view_px(handle, what as i32).ok()?;
    if width_px <= 0 || height_px <= 0 {
        return None;
    }
    let width = support::px_to_dp_ceil(width_px as f64, density).saturating_add(width_slack);
    let height = support::px_to_dp_ceil(height_px as f64, density);
    Some(match what {
        QueryKind::SizeHint => (width, height),
        QueryKind::MinSizeHint => (width.min(min_width), height),
    })
}

pub(super) fn query(
    backend: &AndroidBackend,
    id: EltId,
    kind: WidgetKind,
    handle: u64,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let host = backend.host()?;
    let density = backend.density();
    match kind {
        WidgetKind::Button => button::query(host, density, handle, what),
        WidgetKind::Text => text::query(host, density, handle, what),
        WidgetKind::TextField => text_input::query_field(host, density, handle, what),
        WidgetKind::TextArea => text_input::query_area(what),
        WidgetKind::CheckBox => choice::query_check_box(host, density, handle, what),
        WidgetKind::RadioButton => choice::query_radio(host, density, handle, what),
        WidgetKind::ComboBox => choice::query_combo(host, density, handle, what),
        WidgetKind::ListBox => choice::query_list(what),
        WidgetKind::ProgressBar => range::query_progress(what),
        WidgetKind::Slider => range::query_slider(what),
        WidgetKind::SpinBox => range::query_spin(what),
        WidgetKind::DoubleSpinBox => range::query_double_spin(what),
        WidgetKind::DatePicker => picker::query_date(host, density, handle, what),
        WidgetKind::TimePicker => picker::query_time(host, density, handle, what),
        WidgetKind::Image => image::query(backend, id, handle, what),
        WidgetKind::Hyperlink => display::query_hyperlink(host, density, handle, what),
        WidgetKind::ScrollBar => scroll_bar::query(backend, id, what),
        WidgetKind::TabBar => tabs::query(host, density, handle, what),
        WidgetKind::Splitter => splitter::query(what),
        WidgetKind::SelfDrawn => self_drawn::query(what),
        WidgetKind::RichTextArea => rich_text::query(what),
        WidgetKind::Table => table::query(what),
        WidgetKind::Tree => tree::query(what),
        _ => None,
    }
}
