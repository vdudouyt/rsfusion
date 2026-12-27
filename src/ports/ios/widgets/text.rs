//! `<Text>` — a non-editable `UILabel`.

use super::super::{support, IosBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2_core_foundation::{CGRect, CGSize};
use objc2_foundation::NSInteger;
use objc2_ui_kit::{NSLineBreakMode, NSTextAlignment, UILabel, UIView};
use std::cell::RefCell;
use std::collections::HashMap;

/// A frame is considered tall enough when it is within this many points of the
/// fitted text height; UIKit rounds font metrics to whole points.
const FIT_TOLERANCE: f64 = 0.5;
/// Smallest scale a single-line label may shrink to before truncating, so a
/// long shortcut hint can stay readable without painting outside its frame.
const MIN_FIT_SCALE: f64 = 0.75;

#[derive(Clone, Copy)]
struct AssignedFrame {
    frame: CGRect,
    /// `true` for normal layout labels whose native frame is shrunk to the
    /// fitted text height and centred; `false` for parent-owned pane/cell
    /// labels that must fill the whole assigned rectangle.
    shrink_to_fit: bool,
}

thread_local! {
    /// Last layout rectangle assigned to each Text label. `apply_frame` shrinks
    /// the native label to its fitted height to centre it, so refreshing after
    /// an in-place text/font change must wrap against the *assigned* frame, not
    /// the shrunken one.
    static ASSIGNED_FRAMES: RefCell<HashMap<EltId, AssignedFrame>> = RefCell::new(HashMap::new());
}

fn remember_frame(id: EltId, frame: CGRect, shrink_to_fit: bool) {
    ASSIGNED_FRAMES.with(|frames| {
        frames.borrow_mut().insert(
            id,
            AssignedFrame {
                frame,
                shrink_to_fit,
            },
        );
    });
}

fn assigned_frame(id: EltId) -> Option<AssignedFrame> {
    ASSIGNED_FRAMES.with(|frames| frames.borrow().get(&id).copied())
}

pub(super) fn forget(id: EltId) {
    ASSIGNED_FRAMES.with(|frames| {
        frames.borrow_mut().remove(&id);
    });
}

pub(super) fn clear() {
    ASSIGNED_FRAMES.with(|frames| frames.borrow_mut().clear());
}

pub(super) fn create(backend: &mut IosBackend, _id: EltId, parent: &UIView) -> Retained<UIView> {
    let label = UILabel::new(backend.mtm());
    label.setText(Some(&support::ns_string("")));
    label.setNumberOfLines(0);
    label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    label.setClipsToBounds(true);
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

fn font_line_height(label: &UILabel) -> f64 {
    // SAFETY: UIKit is main-thread-only and Text labels are configured on the
    // main thread; the binding marks UIFont accessors unsafe for that reason.
    label
        .font()
        .map(|font| unsafe { font.lineHeight() })
        .unwrap_or(0.0)
}

/// Configure a label's deterministic line count and truncation from its
/// assigned frame and current font. The label always clips to its frame; when
/// the frame is tall enough for the wrapped text it wraps normally, otherwise
/// it is limited to the number of lines that fit and ellipsizes the last one.
/// Returns the full wrapped height at the frame's width.
fn configure_label(label: &UILabel, frame: CGRect) -> f64 {
    let width = frame.size.width.max(0.0);
    let height = frame.size.height.max(0.0);
    label.setClipsToBounds(true);
    label.setAdjustsFontSizeToFitWidth(false);
    label.setMinimumScaleFactor(1.0);
    label.setNumberOfLines(0);
    label.setLineBreakMode(NSLineBreakMode::ByWordWrapping);

    let wrapped = label.sizeThatFits(CGSize::new(width, f64::MAX)).height;
    if width <= 0.0 || height <= 0.0 || !wrapped.is_finite() || wrapped <= 0.0 {
        // An empty frame can show nothing; keep one clipped line so UIKit does
        // not lay out or paint outside the bounds.
        label.setNumberOfLines(1);
        label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        return wrapped;
    }

    let single_size = label.sizeThatFits(CGSize::new(100_000.0, f64::MAX));
    let measured_line_height = font_line_height(label);
    let line_height = if measured_line_height.is_finite() && measured_line_height > 0.0 {
        measured_line_height
    } else {
        single_size.height
    };
    let line_height = if line_height.is_finite() && line_height > 0.0 {
        line_height
    } else {
        1.0
    };

    // UIKit returns fractional wrapped heights while layout frames are whole
    // points; discount the rounding slop before counting lines, then scale the
    // fit tolerance with the line count so e.g. two 20.287pt lines fit a 40pt
    // frame instead of being truncated to one line.
    let total_lines = ((wrapped - FIT_TOLERANCE).max(0.0) / line_height)
        .ceil()
        .max(1.0) as usize;
    let tolerance = FIT_TOLERANCE * total_lines.max(1) as f64;
    let fitting_lines = ((height + tolerance) / line_height).floor().max(0.0) as usize;
    if fitting_lines >= total_lines {
        label.setNumberOfLines(0);
        label.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
    } else if fitting_lines <= 1 {
        label.setNumberOfLines(1);
        label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        // If the text is one soft-wrapped paragraph that would overflow only
        // slightly, let UIKit scale it down within the same clipped frame so
        // the whole line stays readable (shortcut hints); never shrink so far
        // that it becomes unreadable, in which case tail truncation wins.
        let soft_single_line = single_size.height <= line_height + FIT_TOLERANCE;
        if fitting_lines == 1 && soft_single_line && single_size.width > width && width > 0.0 {
            let scale = width / single_size.width;
            if scale.is_finite() && scale >= MIN_FIT_SCALE {
                label.setAdjustsFontSizeToFitWidth(true);
                label.setMinimumScaleFactor(MIN_FIT_SCALE);
            }
        }
    } else {
        label.setNumberOfLines(fitting_lines as NSInteger);
        label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    }
    wrapped
}

/// Prepare a label for a parent-owned frame without shrinking the frame, so a
/// background colour on the pane/cell still fills it.
pub(super) fn configure_frame(id: EltId, view: &UIView, frame: CGRect) {
    if let Some(label) = view.downcast_ref::<UILabel>() {
        remember_frame(id, frame, false);
        let _ = configure_label(label, frame);
    }
}

/// Recompute wrapping after the text or font changed but the assigned frame
/// did not (the layout pass only sends changed Geometry props).
pub(super) fn refresh(id: EltId, view: &UIView) {
    if let Some(label) = view.downcast_ref::<UILabel>() {
        if let Some(assigned) = assigned_frame(id) {
            if assigned.shrink_to_fit {
                apply_frame(id, view, assigned.frame);
            } else {
                let _ = configure_label(label, assigned.frame);
            }
        } else {
            let _ = configure_label(label, label.frame());
        }
    }
}

/// Apply a frame to a label, measuring wrapped text against the assigned width
/// so a multi-line label keeps its height instead of using the single-line
/// intrinsic height that editors use.
pub(super) fn apply_frame(id: EltId, view: &UIView, mut frame: CGRect) {
    if let Some(label) = view.downcast_ref::<UILabel>() {
        remember_frame(id, frame, true);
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
    id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    if let (PropKind::Geometry, PropValue::Rect(rect)) = (prop, value) {
        apply_frame(id, view, support::ui_rect(*rect));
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
