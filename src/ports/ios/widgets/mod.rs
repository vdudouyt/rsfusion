//! Widget construction and measurement for the iOS UIKit port.
//!
//! The widget model mirrors the AppKit port: each native view is a sibling
//! under the window's safe-area content view, and the layout pass assigns
//! window-absolute (top-left) rectangles in points.

pub(super) mod button;
mod check_box;
mod combo_box;
mod container;
mod date_picker;
mod double_spin_box;
mod grid;
mod group_box;
mod h_line;
mod hyperlink;
mod image;
mod list_box;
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

use super::IosBackend;
use crate::canvas::{FontMetrics, FontSpec};
use crate::tree::{EltId, WidgetKind};
use crate::types::{PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::MainThreadMarker;
use objc2_core_foundation::{CGFloat, CGRect, CGSize};
use objc2_foundation::{NSAttributedStringKey, NSDictionary};
use objc2_ui_kit::{
    NSFontAttributeName, NSStringDrawing, UIButton, UIControl, UIControlEvents, UIFont,
    UIFontWeightBold, UIFontWeightRegular, UIGestureRecognizer, UILabel, UIScrollView, UITableView,
    UITextField, UITextView, UIView,
};
use std::cell::RefCell;
use std::collections::HashSet;

/// Extra width added to fitted label hints so a frame exactly as wide as a
/// fractional `sizeThatFits` result never wraps or truncates its last word.
pub(super) const LABEL_WIDTH_SLACK: f64 = 1.0;
/// Boundary slack for UIButton configuration titles (which include insets).
pub(super) const BUTTON_WIDTH_SLACK: f64 = 2.0;

thread_local! {
    /// Gesture recognizers created by rsfusion, keyed by their pointer
    /// addresses. UIKit installs internal recognizers of its own (notably
    /// `UIScrollView.panGestureRecognizer`) that must never be detached.
    static OWNED_GESTURE_RECOGNIZERS: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
}

/// Record a gesture recognizer owned by rsfusion so teardown can detach only
/// our own recognizers and leave UIKit internals untouched.
pub(super) fn register_gesture_recognizer(recognizer: &UIGestureRecognizer) {
    let ptr = recognizer as *const UIGestureRecognizer as usize;
    OWNED_GESTURE_RECOGNIZERS.with(|owned| {
        owned.borrow_mut().insert(ptr);
    });
}

pub(super) fn create_window(backend: &mut IosBackend, id: EltId) {
    window::create(backend, id);
}

pub(super) fn create(
    backend: &mut IosBackend,
    id: EltId,
    parent: &UIView,
    kind: WidgetKind,
) -> Retained<UIView> {
    match kind {
        WidgetKind::Window => unreachable!("windows are created by the backend"),
        WidgetKind::Container => container::create(backend, id, parent),
        WidgetKind::Button => button::create(backend, id, parent),
        WidgetKind::Text => text::create(backend, id, parent),
        WidgetKind::TextField => text_field::create(backend, id, parent),
        WidgetKind::TextArea => text_area::create(backend, id, parent),
        WidgetKind::CheckBox => check_box::create(backend, id, parent),
        WidgetKind::RadioButton => radio_button::create(backend, id, parent),
        WidgetKind::ProgressBar => progress_bar::create(backend, id, parent),
        WidgetKind::Image => image::create(backend, id, parent),
        WidgetKind::Slider => slider::create(backend, id, parent),
        WidgetKind::Hyperlink => hyperlink::create(backend, id, parent),
        WidgetKind::GroupBox => group_box::create(backend, id, parent),
        WidgetKind::HLine => h_line::create(backend, id, parent),
        WidgetKind::VLine => v_line::create(backend, id, parent),
        WidgetKind::Spacer => spacer::create(backend, id, parent),
        WidgetKind::ComboBox => combo_box::create(backend, id, parent),
        WidgetKind::ListBox => list_box::create(backend, id, parent),
        WidgetKind::TabBar => tab_bar::create(backend, id, parent),
        WidgetKind::SpinBox => spin_box::create(backend, id, parent),
        WidgetKind::DoubleSpinBox => double_spin_box::create(backend, id, parent),
        WidgetKind::DatePicker => date_picker::create(backend, id, parent),
        WidgetKind::TimePicker => time_picker::create(backend, id, parent),
        WidgetKind::ScrollBar => scroll_bar::create(backend, id, parent),
        WidgetKind::SelfDrawn => self_drawn::create(backend, id, parent),
        WidgetKind::Splitter => splitter::create(backend, id, parent),
        WidgetKind::RichTextArea => rich_text_area::create(backend, id, parent),
        WidgetKind::Table => table::create(backend, id, parent),
        WidgetKind::Tree => tree::create(backend, id, parent),
    }
}

pub(super) fn apply(
    backend: &mut IosBackend,
    id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match backend.kind_of(id) {
        Some(WidgetKind::Button) => button::apply(backend, id, view, prop, value),
        Some(WidgetKind::Text) => text::apply(backend, id, view, prop, value),
        Some(WidgetKind::TextField) => text_field::apply(backend, id, view, prop, value),
        Some(WidgetKind::TextArea) => text_area::apply(backend, id, view, prop, value),
        Some(WidgetKind::Container) => container::apply(backend, id, view, prop, value),
        Some(WidgetKind::CheckBox) => check_box::apply(backend, id, view, prop, value),
        Some(WidgetKind::RadioButton) => radio_button::apply(backend, id, view, prop, value),
        Some(WidgetKind::ProgressBar) => progress_bar::apply(backend, id, view, prop, value),
        Some(WidgetKind::Slider) => slider::apply(backend, id, view, prop, value),
        Some(WidgetKind::Hyperlink) => hyperlink::apply(backend, id, view, prop, value),
        Some(WidgetKind::Image) => image::apply(backend, id, view, prop, value),
        Some(WidgetKind::GroupBox) => group_box::apply(backend, id, view, prop, value),
        Some(WidgetKind::HLine) => h_line::apply(backend, id, view, prop, value),
        Some(WidgetKind::VLine) => v_line::apply(backend, id, view, prop, value),
        Some(WidgetKind::Spacer) => spacer::apply(backend, id, view, prop, value),
        Some(WidgetKind::ComboBox) => combo_box::apply(backend, id, view, prop, value),
        Some(WidgetKind::ListBox) => list_box::apply(backend, id, view, prop, value),
        Some(WidgetKind::TabBar) => tab_bar::apply(backend, id, view, prop, value),
        Some(WidgetKind::SpinBox) => spin_box::apply(backend, id, view, prop, value),
        Some(WidgetKind::DoubleSpinBox) => double_spin_box::apply(backend, id, view, prop, value),
        Some(WidgetKind::DatePicker) => date_picker::apply(backend, id, view, prop, value),
        Some(WidgetKind::TimePicker) => time_picker::apply(backend, id, view, prop, value),
        Some(WidgetKind::ScrollBar) => scroll_bar::apply(backend, id, view, prop, value),
        Some(WidgetKind::SelfDrawn) => self_drawn::apply(backend, id, view, prop, value),
        Some(WidgetKind::Splitter) => splitter::apply(backend, id, view, prop, value),
        Some(WidgetKind::RichTextArea) => rich_text_area::apply(backend, id, view, prop, value),
        Some(WidgetKind::Table) => table::apply(backend, id, view, prop, value),
        Some(WidgetKind::Tree) => tree::apply(backend, id, view, prop, value),
        // Window nodes fall through to the shared handler.
        Some(_) | None => false,
    }
}

/// Move a child whose logical parent is a splitter into the splitter view.
pub(super) fn adopt_splitter_child(backend: &mut IosBackend, splitter: EltId, child: EltId) {
    splitter::adopt(backend, splitter, child);
}

/// Drop splitter bookkeeping on destroy (and let remaining panes refill space).
pub(super) fn forget_splitter_widget(backend: &IosBackend, id: EltId) {
    splitter::forget(backend, id);
}

/// A pane's `Visible` changed: hide/show it without giving up its share.
pub(super) fn set_splitter_pane_visible(backend: &IosBackend, id: EltId, visible: bool) -> bool {
    splitter::set_pane_visible(backend, id, visible)
}

/// Re-apply splitter layouts after geometry changes.
pub(super) fn refresh_splitter_frames(backend: &IosBackend) {
    splitter::refresh_frames(backend);
}

/// Consume a pane's window-absolute `Geometry` into its splitter's shares.
pub(super) fn layout_splitter_pane(
    backend: &IosBackend,
    id: EltId,
    rect: crate::types::Rect,
) -> bool {
    splitter::layout_pane(backend, id, rect)
}

/// Re-assert a text field's stored selection when editing begins.
pub(super) fn reapply_text_field_selection(backend: &IosBackend, id: EltId, field: &UITextField) {
    text_field::reapply_selection(backend, id, field);
}

/// Refresh a Text label's wrapping after its text changed in place.
pub(super) fn refresh_text(id: EltId, view: &UIView) {
    text::refresh(id, view);
}

/// Place a widget whose frame is owned by a parent (a table cell, a splitter
/// pane) instead of arriving through the normal Geometry prop. Runs the same
/// internal layout its Geometry handler does so composite widgets keep their
/// child controls in sync.
pub(super) fn set_widget_frame(backend: &IosBackend, id: EltId, view: &UIView, frame: CGRect) {
    match backend.kind_of(id) {
        // Labels owned by a parent (table cells, splitter panes) keep the full
        // cell so an explicit `bgcolor=` fills it; UILabel already centres its
        // text vertically, matching the AppKit/Qt cell-widget frames.
        Some(WidgetKind::Text) => {
            text::configure_frame(id, view, frame);
            view.setFrame(frame);
        }
        Some(WidgetKind::TextField | WidgetKind::ComboBox) => {
            view.setFrame(super::support::centered_frame_in(view, frame));
        }
        Some(WidgetKind::TextArea | WidgetKind::RichTextArea) => {
            view.setFrame(frame);
            if let Some(text_view) = view.downcast_ref::<UITextView>() {
                text_area::layout_placeholder_public(id, text_view);
            }
        }
        Some(WidgetKind::ProgressBar) => {
            view.setFrame(frame);
            progress_bar::layout(view);
        }
        Some(WidgetKind::CheckBox) => {
            view.setFrame(frame);
            check_box::layout(view);
        }
        Some(WidgetKind::GroupBox) => {
            view.setFrame(frame);
            group_box::layout(view);
        }
        Some(WidgetKind::SpinBox) => {
            view.setFrame(frame);
            spin_box::layout(view);
        }
        Some(WidgetKind::DoubleSpinBox) => {
            view.setFrame(frame);
            double_spin_box::layout(view);
        }
        Some(WidgetKind::HLine) => h_line::apply_frame(view, frame),
        Some(WidgetKind::VLine) => v_line::apply_frame(view, frame),
        Some(WidgetKind::ScrollBar) => {
            view.setFrame(frame);
            view.setNeedsDisplay();
        }
        Some(WidgetKind::Image) => {
            view.setFrame(frame);
            image::layout_fallback_label(view);
        }
        Some(WidgetKind::Table) => {
            view.setFrame(frame);
            table::layout_if_table(backend, id, view);
        }
        Some(WidgetKind::Tree) => {
            view.setFrame(frame);
            tree::layout_if_tree(backend, id, view);
        }
        _ => view.setFrame(frame),
    }
}

/// Place a native child widget into a table cell.
pub(super) fn set_table_cell(
    backend: &mut IosBackend,
    table: EltId,
    child: EltId,
    row: usize,
    column: usize,
) {
    table::set_cell(backend, table, child, row, column);
}

/// Drop per-widget side-table entries when a node is destroyed.
pub(super) fn forget_widget(backend: &mut IosBackend, id: EltId) {
    table::forget(backend, id);
    tree::forget(id);
    image::forget(id);
    hyperlink::forget(id);
    radio_button::forget(id);
    combo_box::forget(id);
    list_box::forget(id);
    tab_bar::forget(id);
    spin_box::forget(id);
    double_spin_box::forget(id);
    scroll_bar::forget(id);
    button::forget(id);
    text_area::forget_placeholder(id);
    text::forget(id);
    self_drawn::forget(id);
}

/// Refresh a text area's placeholder visibility after a user or programmatic
/// text change.
pub(super) fn sync_text_placeholder(id: EltId) {
    text_area::sync_placeholder(id);
}

/// Detach native views whose callback ivars point back at the backend, and
/// clear delegates/targets/gesture recognizers installed on UIKit objects before
/// the retained callback objects are dropped. Recurses into composite widgets
/// so nested controls (spin-box fields, check-box switches, table cell widgets)
/// are covered as well.
pub(super) fn detach_view(view: &UIView) {
    if MainThreadMarker::new().is_none() {
        return;
    }
    detach_view_inner(view);
}

fn detach_view_inner(view: &UIView) {
    self_drawn::detach(view);

    if let Some(control) = view.downcast_ref::<UIControl>() {
        // SAFETY: main-thread UIKit call; `nil` target/action clears every
        // target-action pair registered for all events on this control.
        unsafe {
            control.removeTarget_action_forControlEvents(None, None, UIControlEvents::AllEvents);
        }
    }
    if let Some(table) = view.downcast_ref::<UITableView>() {
        table.setDataSource(None);
    }
    if let Some(scroll) = view.downcast_ref::<UIScrollView>() {
        // SAFETY: main-thread UIKit call; nil clears the scroll/table delegate.
        unsafe { scroll.setDelegate(None) };
    }
    if let Some(text_view) = view.downcast_ref::<UITextView>() {
        // SAFETY: main-thread UIKit call; nil clears the text-view delegate.
        unsafe { text_view.setDelegate(None) };
    }
    if let Some(field) = view.downcast_ref::<UITextField>() {
        field.setDelegate(None);
        field.setInputAccessoryView(None);
    }
    if let Some(recognizers) = view.gestureRecognizers() {
        // Only detach recognizers rsfusion installed. UIKit's own recognizers
        // (for example a UIScrollView's built-in pan recognizer) reject
        // clearing their delegate.
        for index in 0..recognizers.count() {
            let recognizer = recognizers.objectAtIndex(index);
            let ptr = Retained::as_ptr(&recognizer) as usize;
            let owned = OWNED_GESTURE_RECOGNIZERS.with(|owned| owned.borrow_mut().remove(&ptr));
            if owned {
                recognizer.setDelegate(None);
                view.removeGestureRecognizer(&recognizer);
            }
        }
    }
    let subviews = view.subviews();
    for index in 0..subviews.count() {
        detach_view_inner(&subviews.objectAtIndex(index));
    }
}

/// Clear every widget side table when the backend shuts down.
pub(super) fn clear_side_tables() {
    OWNED_GESTURE_RECOGNIZERS.with(|owned| owned.borrow_mut().clear());
    table::clear();
    tree::clear();
    image::clear();
    hyperlink::clear();
    radio_button::clear();
    combo_box::clear();
    list_box::clear();
    tab_bar::clear();
    spin_box::clear();
    double_spin_box::clear();
    scroll_bar::clear();
    button::clear();
    text_area::clear_placeholders();
    text::clear();
    self_drawn::clear();
    splitter::clear();
}

/// Widget-specific measurement; returning `None` lets the backend fall back to
/// `fallback_query`.
pub(super) fn query(
    backend: &IosBackend,
    id: EltId,
    view: &UIView,
    what: QueryKind,
) -> Option<(i32, i32)> {
    match backend.kind_of(id) {
        Some(WidgetKind::Button) => {
            let button = view.downcast_ref::<UIButton>()?;
            let size = button.sizeThatFits(CGSize::new(10_000.0, 10_000.0));
            size_of(size, what, 44, BUTTON_WIDTH_SLACK)
        }
        Some(WidgetKind::Text) => {
            let label = view.downcast_ref::<UILabel>()?;
            let size = label.sizeThatFits(CGSize::new(10_000.0, 10_000.0));
            size_of(size, what, 80, LABEL_WIDTH_SLACK)
        }
        Some(WidgetKind::TextField) => text_field::query(backend, id, view, what),
        Some(WidgetKind::TextArea) => text_area::query(backend, id, view, what),
        Some(WidgetKind::CheckBox) => check_box::query(backend, id, view, what),
        Some(WidgetKind::RadioButton) => radio_button::query(backend, id, view, what),
        Some(WidgetKind::Slider) => slider::query(backend, id, view, what),
        Some(WidgetKind::ProgressBar) => progress_bar::query(backend, id, view, what),
        Some(WidgetKind::Hyperlink) => hyperlink::query(backend, id, view, what),
        Some(WidgetKind::Image) => image::query(backend, id, view, what),
        Some(WidgetKind::ComboBox) => combo_box::query(backend, id, view, what),
        Some(WidgetKind::ListBox) => list_box::query(backend, id, view, what),
        Some(WidgetKind::TabBar) => tab_bar::query(backend, id, view, what),
        Some(WidgetKind::SpinBox) => spin_box::query(backend, id, view, what),
        Some(WidgetKind::DoubleSpinBox) => double_spin_box::query(backend, id, view, what),
        Some(WidgetKind::DatePicker) => date_picker::query(backend, id, view, what),
        Some(WidgetKind::TimePicker) => time_picker::query(backend, id, view, what),
        Some(WidgetKind::ScrollBar) => scroll_bar::query(backend, id, view, what),
        Some(WidgetKind::RichTextArea) => rich_text_area::query(backend, id, view, what),
        Some(WidgetKind::Table) => table::query(backend, id, view, what),
        Some(WidgetKind::Tree) => tree::query(backend, id, view, what),
        Some(WidgetKind::Splitter) => splitter::query(backend, id, view, what),
        Some(WidgetKind::SelfDrawn) => self_drawn::query(backend, id, view, what),
        _ => None,
    }
}

/// Turn a UIKit fitted size into a layout hint. Both dimensions are rounded up
/// and `width_slack` is added to the width so fractional text metrics never
/// make a frame one subpixel too narrow (which shows up as a truncated last
/// word on iOS). `min_width` is the usable shrink floor for mobile layouts:
/// long text/buttons can narrow to keep the viewport intact while their
/// measured height stays unchanged. A widget that is naturally narrower than
/// the floor keeps its natural width.
pub(super) fn size_of(
    size: CGSize,
    what: QueryKind,
    min_width: i32,
    width_slack: f64,
) -> Option<(i32, i32)> {
    if !size.width.is_finite()
        || !size.height.is_finite()
        || size.width <= 0.0
        || size.height <= 0.0
    {
        return None;
    }
    let slack = if width_slack.is_finite() && width_slack > 0.0 {
        width_slack.ceil() as i32
    } else {
        0
    };
    let width = (size.width.ceil() as i32).saturating_add(slack);
    let height = size.height.ceil() as i32;
    if width <= 0 || height <= 0 {
        return None;
    }
    Some(match what {
        QueryKind::SizeHint => (width, height),
        QueryKind::MinSizeHint => (width.min(min_width), height),
    })
}

fn canvas_font(spec: &FontSpec) -> Retained<UIFont> {
    let size = if spec.size > 0 {
        spec.size as CGFloat
    } else {
        17.0
    };
    let family = spec.family.trim();
    let generic = family.is_empty()
        || family.eq_ignore_ascii_case("sans-serif")
        || family.eq_ignore_ascii_case("system")
        || family.starts_with('.');
    if family.eq_ignore_ascii_case("monospace") {
        // SAFETY: these are immutable system constants exported by UIKit.
        let weight = if spec.bold {
            unsafe { UIFontWeightBold }
        } else {
            unsafe { UIFontWeightRegular }
        };
        return UIFont::monospacedSystemFontOfSize_weight(size, weight);
    }
    if !generic {
        if let Some(font) = UIFont::fontWithName_size(&super::support::ns_string(family), size) {
            return font;
        }
    }
    if spec.bold {
        UIFont::boldSystemFontOfSize(size)
    } else if spec.italic {
        UIFont::italicSystemFontOfSize(size)
    } else {
        UIFont::systemFontOfSize(size)
    }
}

pub(super) fn font_metrics_canvas(spec: &FontSpec) -> FontMetrics {
    if objc2::MainThreadMarker::new().is_none() {
        return FontMetrics::fallback(spec);
    }
    let font = canvas_font(spec);
    // SAFETY: UIKit font metrics are main-thread-only and we verified the
    // thread above; the objc2 binding marks these getters unsafe for that
    // reason.
    let ascent = unsafe { font.ascender() }.max(0.0);
    let descent = (-unsafe { font.descender() }).max(0.0);
    let leading = unsafe { font.leading() }.max(0.0);
    let height = (ascent + descent + leading).ceil().max(1.0) as i32;
    FontMetrics {
        height,
        ascent: ascent.ceil() as i32,
        descent: descent.ceil() as i32,
    }
}

pub(super) fn measure_text_canvas(spec: &FontSpec, text: &str) -> (i32, i32) {
    if objc2::MainThreadMarker::new().is_none() {
        let metrics = FontMetrics::fallback(spec);
        let char_w = (spec.size.max(12) * 7 / 12).max(1);
        return (text.chars().count() as i32 * char_w, metrics.height);
    }
    let font = canvas_font(spec);
    // SAFETY: `as_object` only erases the static type for the duration of the
    // dictionary lookup; the font outlives the dictionary. The attribute key is
    // an immutable UIKit system constant.
    let font_object: &AnyObject = unsafe { super::support::as_object(&*font) };
    let font_key: &NSAttributedStringKey = unsafe { NSFontAttributeName };
    let attributes: Retained<NSDictionary<NSAttributedStringKey, AnyObject>> =
        NSDictionary::from_slices(&[font_key], &[font_object]);
    let string = super::support::ns_string(text);
    // SAFETY: the attributes dictionary has the UIKit font attribute key with a
    // UIFont value, and this runs on the main thread.
    let size = unsafe { string.sizeWithAttributes(Some(&attributes)) };
    let height = font_metrics_canvas(spec).height;
    (size.width.ceil() as i32, height)
}
