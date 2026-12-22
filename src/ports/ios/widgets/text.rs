//! `<Text>` — a non-editable `UILabel`.

use super::super::{support, IosBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2_core_foundation::{CGRect, CGSize};
use objc2_ui_kit::{NSLineBreakMode, NSTextAlignment, UILabel, UIView};

/// A frame is considered tall enough when it is within this many points of the
/// fitted text height; UIKit rounds font metrics to whole points.
const FIT_TOLERANCE: f64 = 0.5;

pub(super) fn create(backend: &mut IosBackend, _id: EltId, parent: &UIView) -> Retained<UIView> {
    let label = UILabel::new(backend.mtm());
    label.setText(Some(&support::ns_string("")));
    label.setNumberOfLines(0);
    label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    parent.addSubview(&label);
    Retained::into_super(label)
}

fn parse_alignment(value: &str) -> NSTextAlignment {
    match value.trim().to_ascii_lowercase().as_str() {
        "center" | "centre" => NSTextAlignment::Center,
        "right" | "end" => NSTextAlignment::Right,
        "natural" => NSTextAlignment::Natural,
        _ => NSTextAlignment::Left,
    }
}

/// Configure a label to wrap within its assigned frame when the height can show
/// the wrapped text, or to keep as many word-wrapped lines as fit and ellipsize
/// the last one when it cannot. This keeps labels inside their pane/cell bounds
/// without globally clipping partially visible multiline labels. Returns the
/// full wrapped height at the frame's width.
fn configure_label(label: &UILabel, frame: CGRect) -> f64 {
    let width = frame.size.width.max(0.0);
    let height = frame.size.height.max(0.0);
    label.setNumberOfLines(0);
    label.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
    let wrapped = label.sizeThatFits(CGSize::new(width, f64::MAX)).height;
    let single_line = label.sizeThatFits(CGSize::new(100_000.0, f64::MAX)).height;
    let fits = wrapped.is_finite() && height + FIT_TOLERANCE >= wrapped;
    label.setLineBreakMode(if fits {
        NSLineBreakMode::ByWordWrapping
    } else {
        // With an unlimited line count UIKit wraps lines and truncates the
        // last visible line with an ellipsis when the frame runs out of height.
        NSLineBreakMode::ByTruncatingTail
    });
    // Clip when the full wrapped text fits (nothing can be lost), or when the
    // frame cannot hold even one line (so it cannot paint outside its bounds).
    // Partially visible multiline labels rely on tail truncation instead.
    label.setClipsToBounds(fits || height + FIT_TOLERANCE < single_line);
    wrapped
}

/// Prepare a label for a parent-owned frame without shrinking the frame, so a
/// background colour on the pane/cell still fills it.
pub(super) fn configure_frame(view: &UIView, frame: CGRect) {
    if let Some(label) = view.downcast_ref::<UILabel>() {
        let _ = configure_label(label, frame);
    }
}

/// Recompute wrapping after the text changed but the assigned frame did not.
pub(super) fn refresh(view: &UIView) {
    if let Some(label) = view.downcast_ref::<UILabel>() {
        let _ = configure_label(label, label.frame());
    }
}

/// Apply a frame to a label, measuring wrapped text against the assigned width
/// so a multi-line label keeps its height instead of using the single-line
/// intrinsic height that editors use.
pub(super) fn apply_frame(view: &UIView, mut frame: CGRect) {
    if let Some(label) = view.downcast_ref::<UILabel>() {
        let natural = configure_label(label, frame);
        if natural.is_finite() && natural > 0.0 && frame.size.height > natural {
            frame.origin.y += (frame.size.height - natural) / 2.0;
            frame.size.height = natural;
        }
    }
    view.setFrame(frame);
}

pub(super) fn apply(
    _backend: &mut IosBackend,
    _id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    if let (PropKind::Geometry, PropValue::Rect(rect)) = (prop, value) {
        apply_frame(view, support::ui_rect(*rect));
        return true;
    }
    let Some(label) = view.downcast_ref::<UILabel>() else {
        return false;
    };
    match (prop, value) {
        (PropKind::FgColor, PropValue::Color(color)) => {
            let ui_color = if *color == crate::types::Color::Inherit {
                None
            } else {
                Some(support::ui_color(*color))
            };
            // SAFETY: UIKit is main-thread-only and this runs on the main
            // thread inside `push_updates`; the objc2 binding marks property
            // setters unsafe only because UIKit has no internal locking.
            unsafe { label.setTextColor(ui_color.as_deref()) };
            true
        }
        (PropKind::Align, PropValue::Text(align)) => {
            label.setTextAlignment(parse_alignment(align));
            true
        }
        _ => false,
    }
}
