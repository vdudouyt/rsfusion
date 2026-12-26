//! Widget construction for the GTK3 port.
//!
//! One `WidgetKind` lives in one file. Widgets are created as unparented GTK
//! widgets; the backend adds each one to the active window's `RsfFixed` content
//! container (or reparents splitter panes into the splitter's `GtkPaned`) and
//! wires GTK signals back into the shared event dispatch.

pub(super) mod button;
mod cell_model;
pub(super) mod check_box;
pub(super) mod combo_box;
pub(super) mod container;
pub(super) mod date_picker;
pub(super) mod double_spin_box;
pub(super) mod group_box;
pub(super) mod h_line;
pub(super) mod hyperlink;
pub(super) mod image;
pub(super) mod list_box;
pub(super) mod progress_bar;
pub(super) mod radio_button;
pub(super) mod rich_text_area;
pub(super) mod scroll_bar;
pub(super) mod self_drawn;
pub(super) mod slider;
pub(super) mod spacer;
pub(super) mod spin_box;
pub(super) mod splitter;
pub(super) mod tab_bar;
pub(super) mod table;
pub(super) mod text;
pub(super) mod text_area;
pub(super) mod text_field;
pub(super) mod time_picker;
pub(super) mod tree;
pub(super) mod v_line;
pub(super) mod window;

use super::ffi::GtkWidget;
use super::Gtk3Backend;
use crate::tree::{EltId, WidgetKind};

pub(super) unsafe fn create_window(backend: &mut Gtk3Backend, id: EltId) {
    window::create(backend, id);
}

pub(super) unsafe fn create(
    backend: &mut Gtk3Backend,
    self_ptr: *mut Gtk3Backend,
    id: EltId,
    kind: WidgetKind,
) -> *mut GtkWidget {
    match kind {
        WidgetKind::Window => unreachable!("window::create is called separately"),
        WidgetKind::Container => container::create(),
        WidgetKind::Button => button::create(self_ptr, id),
        WidgetKind::Text => text::create(backend, id),
        WidgetKind::Hyperlink => hyperlink::create(self_ptr, id),
        WidgetKind::CheckBox => check_box::create(self_ptr, id),
        WidgetKind::RadioButton => radio_button::create(backend, self_ptr, id),
        WidgetKind::Image => image::create(),
        WidgetKind::HLine => h_line::create(self_ptr, id),
        WidgetKind::VLine => v_line::create(self_ptr, id),
        WidgetKind::Spacer => spacer::create(),
        WidgetKind::SelfDrawn => self_drawn::create(backend, self_ptr, id),
        WidgetKind::TextField => text_field::create(self_ptr, id),
        WidgetKind::TextArea => text_area::create(backend, self_ptr, id),
        WidgetKind::RichTextArea => rich_text_area::create(backend, self_ptr, id),
        WidgetKind::ComboBox => combo_box::create(self_ptr, id),
        WidgetKind::ListBox => list_box::create(backend, self_ptr, id),
        WidgetKind::Slider => slider::create(backend, self_ptr, id),
        WidgetKind::SpinBox => spin_box::create(backend, self_ptr, id),
        WidgetKind::DoubleSpinBox => double_spin_box::create(backend, self_ptr, id),
        WidgetKind::ProgressBar => progress_bar::create(backend, self_ptr, id),
        WidgetKind::DatePicker => date_picker::create(backend, self_ptr, id),
        WidgetKind::TimePicker => time_picker::create(backend, self_ptr, id),
        WidgetKind::ScrollBar => scroll_bar::create(backend, self_ptr, id),
        WidgetKind::TabBar => tab_bar::create(backend, self_ptr, id),
        WidgetKind::GroupBox => group_box::create(),
        WidgetKind::Splitter => splitter::create(backend, self_ptr, id),
        WidgetKind::Table => table::create(backend, self_ptr, id),
        WidgetKind::Tree => tree::create(backend, self_ptr, id),
    }
}

/// The widget that should actually receive keyboard focus for `id`. Composite
/// widgets (TextArea, ListBox, DatePicker) forward focus to their inner
/// control; everything else is its own target.
pub(super) unsafe fn focus_target(
    backend: &Gtk3Backend,
    id: EltId,
    widget: *mut GtkWidget,
) -> *mut GtkWidget {
    use crate::tree::WidgetKind;
    match backend.kinds.get(&id).copied() {
        Some(WidgetKind::TextArea) => backend
            .text_areas
            .get(&id)
            .copied()
            .filter(|w| !w.is_null())
            .unwrap_or(widget),
        Some(WidgetKind::RichTextArea) => backend
            .rich_text_areas
            .get(&id)
            .copied()
            .filter(|w| !w.is_null())
            .unwrap_or(widget),
        Some(WidgetKind::ListBox) => backend
            .list_views
            .get(&id)
            .copied()
            .filter(|w| !w.is_null())
            .unwrap_or(widget),
        Some(WidgetKind::DatePicker) => backend
            .date_entries
            .get(&id)
            .copied()
            .filter(|w| !w.is_null())
            .unwrap_or(widget),
        Some(WidgetKind::Table) => backend
            .tables
            .get(&id)
            .map(|state| state.tree)
            .filter(|w| !w.is_null())
            .unwrap_or(widget),
        Some(WidgetKind::Tree) => backend
            .trees
            .get(&id)
            .map(|state| state.tree)
            .filter(|w| !w.is_null())
            .unwrap_or(widget),
        _ => widget,
    }
}
