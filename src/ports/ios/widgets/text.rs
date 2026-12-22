//! `<Text>` — a non-editable `UILabel`.

use super::super::{support, IosBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2_core_foundation::{CGRect, CGSize};
use objc2_ui_kit::{NSTextAlignment, UILabel, UIView};

pub(super) fn create(backend: &mut IosBackend, _id: EltId, parent: &UIView) -> Retained<UIView> {
    let label = UILabel::new(backend.mtm());
    label.setText(Some(&support::ns_string("")));
    label.setNumberOfLines(0);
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

/// Apply a frame to a label, measuring wrapped text against the assigned width
/// so a multi-line label keeps its height instead of using the single-line
/// intrinsic height that editors use.
pub(super) fn apply_frame(view: &UIView, mut frame: CGRect) {
    if let Some(label) = view.downcast_ref::<UILabel>() {
        let natural = label
            .sizeThatFits(CGSize::new(frame.size.width, f64::MAX))
            .height;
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
