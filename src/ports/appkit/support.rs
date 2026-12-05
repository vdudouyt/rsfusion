//! Small conversions shared by the AppKit backend and its widget modules.

use crate::tree::WidgetKind;
use crate::types::{QueryKind, Rect};
use objc2::rc::Retained;
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

/// An autoreleased `NSString` for a Rust string.
pub(super) fn ns_string(text: &str) -> Retained<NSString> {
    NSString::from_str(text)
}

/// Convert a layout rectangle (top-left origin, points) into AppKit's
/// bottom-left origin, relative to the content view `parent_height` tall.
///
/// This is the only place the two coordinate systems meet. Everything above
/// the port keeps speaking the layout's own convention.
pub(super) fn ns_rect(rect: Rect, parent_height: f64) -> NSRect {
    NSRect::new(
        NSPoint::new(rect.x as f64, parent_height - (rect.y + rect.height) as f64),
        NSSize::new(rect.width.max(0) as f64, rect.height.max(0) as f64),
    )
}

/// Conservative hints for a widget that has no native view yet (or one whose
/// view reports nothing). Mirrors the headless backend's table so an
/// unimplemented widget still occupies a sensible cell instead of collapsing.
pub(super) fn fallback_query(kind: Option<WidgetKind>, what: QueryKind) -> (i32, i32) {
    match what {
        QueryKind::SizeHint => match kind {
            Some(WidgetKind::Button) => (90, 28),
            Some(WidgetKind::TextField) => (150, 24),
            Some(WidgetKind::Table | WidgetKind::ListBox) => (200, 150),
            Some(WidgetKind::ScrollBar) => (20, 100),
            Some(WidgetKind::Spacer) => (0, 0),
            Some(WidgetKind::HLine) => (0, 2),
            Some(WidgetKind::VLine) => (2, 0),
            Some(WidgetKind::ProgressBar) => (100, 20),
            Some(WidgetKind::Slider) => (150, 20),
            _ => (100, 20),
        },
        QueryKind::MinSizeHint => match kind {
            Some(WidgetKind::Table | WidgetKind::ListBox) => (80, 60),
            Some(WidgetKind::ScrollBar) => (16, 60),
            Some(WidgetKind::Spacer) => (0, 0),
            Some(WidgetKind::HLine) => (0, 2),
            Some(WidgetKind::VLine) => (2, 0),
            _ => (40, 20),
        },
    }
}
