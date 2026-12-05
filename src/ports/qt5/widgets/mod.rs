//! Widget construction for the Qt5 port.
//!
//! One `WidgetKind` lives in one file. Each module builds a single native
//! widget and wires its native signals back into the shared event handler;
//! this file only owns the dispatch table.

mod button;
mod check_box;
mod combo_box;
mod container;
mod date_picker;
mod group_box;
mod h_line;
mod hyperlink;
mod image;
mod list_box;
mod progress_bar;
mod radio_button;
mod self_drawn;
mod slider;
mod spacer;
mod spin_box;
mod tab_bar;
mod table;
mod text;
mod text_area;
mod text_field;
mod v_line;
mod window;

use super::qmini::QWidget;
use super::Qt5Backend;
use crate::tree::{EltId, WidgetKind};
use std::ffi::c_void;

pub(super) unsafe fn create_window(backend: &mut Qt5Backend, id: EltId) {
    window::create(backend, id);
}

pub(super) fn forget_self_drawn(widget: *mut c_void) {
    self_drawn::forget(widget);
}

pub(super) fn clear_self_drawn() {
    self_drawn::clear();
}

pub(super) unsafe fn create(
    backend: &mut Qt5Backend,
    self_ptr: *mut Qt5Backend,
    id: EltId,
    native_parent: *mut QWidget,
    kind: WidgetKind,
) -> *mut c_void {
    match kind {
        WidgetKind::Window => unreachable!("window::create is called separately"),
        WidgetKind::Container => container::create(backend, native_parent),
        WidgetKind::Button => button::create(backend, self_ptr, id, native_parent),
        WidgetKind::Text => text::create(backend, native_parent),
        WidgetKind::Hyperlink => hyperlink::create(backend, native_parent),
        WidgetKind::TextField => text_field::create(backend, self_ptr, id, native_parent),
        WidgetKind::TextArea => text_area::create(backend, self_ptr, id, native_parent),
        WidgetKind::Table => table::create(backend, self_ptr, id, native_parent),
        WidgetKind::ComboBox => combo_box::create(backend, self_ptr, id, native_parent),
        WidgetKind::ListBox => list_box::create(backend, self_ptr, id, native_parent),
        WidgetKind::CheckBox => check_box::create(backend, self_ptr, id, native_parent),
        WidgetKind::RadioButton => radio_button::create(backend, self_ptr, id, native_parent),
        WidgetKind::ProgressBar => progress_bar::create(backend, native_parent),
        WidgetKind::TabBar => tab_bar::create(backend, self_ptr, id, native_parent),
        WidgetKind::Image => image::create(backend, native_parent),
        WidgetKind::Slider => slider::create(backend, self_ptr, id, native_parent),
        WidgetKind::SpinBox => spin_box::create(backend, self_ptr, id, native_parent),
        WidgetKind::DatePicker => date_picker::create(backend, native_parent),
        WidgetKind::HLine => h_line::create(backend, native_parent),
        WidgetKind::VLine => v_line::create(backend, native_parent),
        WidgetKind::Spacer => spacer::create(backend, native_parent),
        WidgetKind::GroupBox => group_box::create(backend, native_parent),
        WidgetKind::SelfDrawn => self_drawn::create(backend, id, native_parent),
    }
}
