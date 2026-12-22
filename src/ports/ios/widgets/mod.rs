//! Widget construction and measurement for the iOS UIKit port.
//!
//! The widget model mirrors the AppKit port: each native view is a sibling
//! under the window's safe-area content view, and the layout pass assigns
//! window-absolute (top-left) rectangles in points.

pub(super) mod button;
mod container;
mod placeholder;
mod text;
mod window;

use super::IosBackend;
use crate::canvas::{FontMetrics, FontSpec};
use crate::tree::{EltId, WidgetKind};
use crate::types::{PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_core_foundation::{CGFloat, CGSize};
use objc2_foundation::{NSAttributedStringKey, NSDictionary};
use objc2_ui_kit::{
    NSFontAttributeName, NSStringDrawing, UIButton, UIFont, UIFontWeightBold, UIFontWeightRegular,
    UILabel, UIView,
};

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
        // Placeholders until their native UIKit implementations land:
        // TextField, TextArea, Table, ComboBox, CheckBox, ProgressBar, TabBar,
        // Image, Slider, RadioButton, SpinBox, Hyperlink, DatePicker, ListBox,
        // GroupBox, HLine, VLine, Spacer, SelfDrawn, Splitter, Tree,
        // RichTextArea, DoubleSpinBox, ScrollBar, TimePicker.
        WidgetKind::TextField
        | WidgetKind::TextArea
        | WidgetKind::Table
        | WidgetKind::ComboBox
        | WidgetKind::CheckBox
        | WidgetKind::ProgressBar
        | WidgetKind::TabBar
        | WidgetKind::Image
        | WidgetKind::Slider
        | WidgetKind::RadioButton
        | WidgetKind::SpinBox
        | WidgetKind::Hyperlink
        | WidgetKind::DatePicker
        | WidgetKind::ListBox
        | WidgetKind::GroupBox
        | WidgetKind::HLine
        | WidgetKind::VLine
        | WidgetKind::Spacer
        | WidgetKind::SelfDrawn
        | WidgetKind::Splitter
        | WidgetKind::Tree
        | WidgetKind::RichTextArea
        | WidgetKind::DoubleSpinBox
        | WidgetKind::ScrollBar
        | WidgetKind::TimePicker => placeholder::create(backend, id, parent),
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
        Some(WidgetKind::Container) => container::apply(backend, id, view, prop, value),
        // Placeholders and Window nodes fall through to the shared handler.
        Some(_) | None => false,
    }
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
            size_of(size, what)
        }
        Some(WidgetKind::Text) => {
            let label = view.downcast_ref::<UILabel>()?;
            let size = label.sizeThatFits(CGSize::new(10_000.0, 10_000.0));
            size_of(size, what)
        }
        _ => None,
    }
}

fn size_of(size: CGSize, what: QueryKind) -> Option<(i32, i32)> {
    let width = size.width.round() as i32;
    let height = size.height.round() as i32;
    if width <= 0 || height <= 0 {
        return None;
    }
    Some(match what {
        QueryKind::SizeHint => (width, height),
        QueryKind::MinSizeHint => (width, height),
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
