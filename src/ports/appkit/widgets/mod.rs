//! Widget construction for the AppKit port.
//!
//! One `WidgetKind` lives in one file, mirroring the Qt5 port. Each module
//! builds a single native view and returns it; this file owns the dispatch
//! table. `apply` lets a module consume the props whose meaning is specific to
//! its widget — return `true` once handled, `false` to fall through to the
//! shared vocabulary in [`super::AppKitBackend::apply_prop`].
//!
//! The contract a widget module implements:
//!
//! ```ignore
//! fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView>;
//! fn apply(backend: &mut AppKitBackend, id: EltId, view: &NSView,
//!          prop: PropKind, value: &PropValue) -> bool;
//! ```
//!
//! New files must be registered in both matches below. Nothing else in the
//! backend needs to change, which is what lets the widgets be written in
//! parallel.

pub(super) mod button;
mod check_box;
mod combo_box;
mod container;
mod date_picker;
mod double_spin_box;
mod group_box;
mod h_line;
mod hyperlink;
mod image;
mod list_box;
mod placeholder;
mod progress_bar;
mod radio_button;
mod rich_text_area;
mod scroll_bar;
mod self_drawn;
mod slider;
mod spacer;
mod spin_box;
mod splitter;
mod tab_bar;
mod table;
mod text;
mod text_area;
mod text_field;
mod time_picker;
mod tree;
mod v_line;
mod window;

use super::AppKitBackend;
use crate::tree::{EltId, WidgetKind};
use crate::types::{PropKind, PropValue, QueryKind, Rect};
use objc2::rc::Retained;
use objc2_app_kit::NSView;

pub(super) fn measure_text_canvas(
    font: &crate::canvas::FontSpec,
    text: &str,
) -> (i32, i32) {
    self_drawn::measure_text_canvas(font, text)
}

pub(super) fn font_metrics_canvas(
    font: &crate::canvas::FontSpec,
) -> crate::canvas::FontMetrics {
    self_drawn::font_metrics_canvas(font)
}

pub(super) fn create_window(backend: &mut AppKitBackend, id: EltId) {
    window::create(backend, id);
}

pub(super) fn create(
    backend: &mut AppKitBackend,
    id: EltId,
    parent: &NSView,
    kind: WidgetKind,
) -> Retained<NSView> {
    match kind {
        WidgetKind::Window => unreachable!("windows are created by the backend"),
        WidgetKind::Container => container::create(backend, id, parent),
        WidgetKind::Button => button::create(backend, id, parent),
        WidgetKind::Text => text::create(backend, id, parent),
        WidgetKind::TextField => text_field::create(backend, id, parent),
        WidgetKind::TextArea => text_area::create(backend, id, parent),
        WidgetKind::Table => table::create(backend, id, parent),
        WidgetKind::ComboBox => combo_box::create(backend, id, parent),
        WidgetKind::ListBox => list_box::create(backend, id, parent),
        WidgetKind::CheckBox => check_box::create(backend, id, parent),
        WidgetKind::RadioButton => radio_button::create(backend, id, parent),
        WidgetKind::ProgressBar => progress_bar::create(backend, id, parent),
        WidgetKind::TabBar => tab_bar::create(backend, id, parent),
        WidgetKind::Image => image::create(backend, id, parent),
        WidgetKind::Slider => slider::create(backend, id, parent),
        WidgetKind::SpinBox => spin_box::create(backend, id, parent),
        WidgetKind::DoubleSpinBox => double_spin_box::create(backend, id, parent),
        WidgetKind::DatePicker => date_picker::create(backend, id, parent),
        WidgetKind::TimePicker => time_picker::create(backend, id, parent),
        WidgetKind::HLine => h_line::create(backend, id, parent),
        WidgetKind::VLine => v_line::create(backend, id, parent),
        WidgetKind::Spacer => spacer::create(backend, id, parent),
        WidgetKind::GroupBox => group_box::create(backend, id, parent),
        WidgetKind::SelfDrawn => self_drawn::create(backend, id, parent),
        WidgetKind::Splitter => splitter::create(backend, id, parent),
        WidgetKind::Tree => tree::create(backend, id, parent),
        WidgetKind::RichTextArea => rich_text_area::create(backend, id, parent),
        WidgetKind::ScrollBar => scroll_bar::create(backend, id, parent),
        WidgetKind::Hyperlink => hyperlink::create(backend, id, parent),
    }
}

/// A widget that measures itself better than the generic
/// `fittingSize`/`intrinsicContentSize` path can. Returning `None` leaves the
/// measurement to the backend.
///
/// This exists for views whose size depends on state the backend cannot see:
/// a scroll bar's axis lives in its module (an `NSScroller` reports nothing
/// useful), and the table/tree will need the same hook for their column and
/// row layout.
pub(super) fn query(
    backend: &AppKitBackend,
    id: EltId,
    view: &NSView,
    what: QueryKind,
) -> Option<(i32, i32)> {
    match backend.kind_of(id) {
        Some(WidgetKind::ScrollBar) => scroll_bar::query(backend, id, view, what),
        Some(WidgetKind::TextArea) => text_area::query(backend, id, view, what),
        Some(WidgetKind::Table) => table::query(backend, id, view, what),
        Some(WidgetKind::Tree) => Some(match what {
            QueryKind::SizeHint => (200, 150),
            QueryKind::MinSizeHint => (80, 60),
        }),
        _ => None,
    }
}

/// Place a native child widget into a table cell, or drop a destroyed node's
/// cell bookkeeping. The table's side tables live in its own module.
pub(super) fn set_table_cell(
    backend: &mut AppKitBackend,
    table: EltId,
    child: EltId,
    row: usize,
    column: usize,
) {
    table::set_cell(backend, table, child, row, column);
}

pub(super) fn forget_self_drawn_widget(view: &NSView) {
    self_drawn::detach(view);
}

pub(super) fn clear_self_drawn() {
    self_drawn::clear();
}

pub(super) fn forget_table_widget(backend: &mut AppKitBackend, id: EltId) {
    table::forget(backend, id);
}

/// Move a child whose logical parent is a splitter into that split view, and
/// drop its bookkeeping again on destroy. The splitter module owns the side
/// tables and the frame/divider coordination.
pub(super) fn adopt_splitter_child(backend: &mut AppKitBackend, splitter: EltId, child: EltId) {
    splitter::adopt(backend, splitter, child);
}

pub(super) fn forget_splitter_widget(backend: &AppKitBackend, id: EltId) {
    splitter::forget(backend, id);
}

/// A pane's `Visible` changed: take it out of (or put it back into) the split
/// and let the remaining panes fill the space. The shared handler still
/// hides/shows the native view.
pub(super) fn set_splitter_pane_visible(backend: &AppKitBackend, id: EltId, visible: bool) -> bool {
    splitter::set_pane_visible(backend, id, visible)
}

/// Re-flip split view frames when the content height changed without the
/// splitter's own layout rectangle changing.
pub(super) fn refresh_splitter_frames(backend: &AppKitBackend) {
    splitter::refresh_frames(backend);
}

/// Consume a pane's window-absolute `Geometry` into its splitter's divider
/// positions. Returns true when `id` is an adopted pane.
pub(super) fn layout_splitter_pane(backend: &AppKitBackend, id: EltId, rect: Rect) -> bool {
    splitter::layout_pane(backend, id, rect)
}

pub(super) fn apply(
    backend: &mut AppKitBackend,
    id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match backend.kind_of(id) {
        Some(WidgetKind::Button) => button::apply(backend, id, view, prop, value),
        Some(WidgetKind::Text) => text::apply(backend, id, view, prop, value),
        Some(WidgetKind::TextField) => text_field::apply(backend, id, view, prop, value),
        Some(WidgetKind::Container) => container::apply(backend, id, view, prop, value),
        Some(WidgetKind::CheckBox) => check_box::apply(backend, id, view, prop, value),
        Some(WidgetKind::RadioButton) => radio_button::apply(backend, id, view, prop, value),
        Some(WidgetKind::ComboBox) => combo_box::apply(backend, id, view, prop, value),
        Some(WidgetKind::ListBox) => list_box::apply(backend, id, view, prop, value),
        Some(WidgetKind::Slider) => slider::apply(backend, id, view, prop, value),
        Some(WidgetKind::ProgressBar) => progress_bar::apply(backend, id, view, prop, value),
        Some(WidgetKind::SpinBox) => spin_box::apply(backend, id, view, prop, value),
        Some(WidgetKind::DoubleSpinBox) => double_spin_box::apply(backend, id, view, prop, value),
        Some(WidgetKind::DatePicker) => date_picker::apply(backend, id, view, prop, value),
        Some(WidgetKind::TimePicker) => time_picker::apply(backend, id, view, prop, value),
        Some(WidgetKind::TabBar) => tab_bar::apply(backend, id, view, prop, value),
        Some(WidgetKind::Table) => table::apply(backend, id, view, prop, value),
        Some(WidgetKind::Tree) => tree::apply(backend, id, view, prop, value),
        Some(WidgetKind::Splitter) => splitter::apply(backend, id, view, prop, value),
        Some(WidgetKind::TextArea) => text_area::apply(backend, id, view, prop, value),
        Some(WidgetKind::RichTextArea) => rich_text_area::apply(backend, id, view, prop, value),
        Some(WidgetKind::ScrollBar) => scroll_bar::apply(backend, id, view, prop, value),
        Some(WidgetKind::Image) => image::apply(backend, id, view, prop, value),
        Some(WidgetKind::GroupBox) => group_box::apply(backend, id, view, prop, value),
        Some(WidgetKind::Spacer) => spacer::apply(backend, id, view, prop, value),
        Some(WidgetKind::HLine) => h_line::apply(backend, id, view, prop, value),
        Some(WidgetKind::VLine) => v_line::apply(backend, id, view, prop, value),
        Some(WidgetKind::SelfDrawn) => self_drawn::apply(backend, id, view, prop, value),
        Some(WidgetKind::Hyperlink) => hyperlink::apply(backend, id, view, prop, value),
        Some(WidgetKind::Window) | None => false,
    }
}
