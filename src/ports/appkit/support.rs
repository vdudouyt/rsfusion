//! Small conversions shared by the AppKit backend and its widget modules.

use crate::tree::WidgetKind;
use crate::types::{Color, QueryKind, Rect};
use objc2::rc::Retained;
use objc2_app_kit::{NSColor, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

/// An autoreleased `NSString` for a Rust string.
pub(super) fn ns_string(text: &str) -> Retained<NSString> {
    NSString::from_str(text)
}

/// A portable colour as an AppKit colour.
pub(super) fn ns_color(color: Color) -> Retained<NSColor> {
    match color {
        Color::Custom(red, green, blue) => NSColor::colorWithCalibratedRed_green_blue_alpha(
            red as f64 / 255.0,
            green as f64 / 255.0,
            blue as f64 / 255.0,
            1.0,
        ),
        Color::White => NSColor::whiteColor(),
        Color::Red => NSColor::redColor(),
        Color::Green => NSColor::greenColor(),
        Color::Blue => NSColor::blueColor(),
        Color::Inherit | Color::Black => NSColor::blackColor(),
    }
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

/// The frame a single-line control should occupy inside the cell the layout
/// gave it.
///
/// AppKit's text controls draw their content at the top of a frame taller than
/// their native height, so a field stretched to a row's height (a row made tall
/// by the button beside it, say) shows its text floating near the top edge.
/// Keep the control at its natural height and centre it in the cell instead,
/// which is how Qt's fixed-height editors look.
pub(super) fn centered_frame(view: &NSView, rect: Rect, parent_height: f64) -> NSRect {
    let mut frame = ns_rect(rect, parent_height);
    let natural = view.intrinsicContentSize().height;
    if natural > 0.0 && frame.size.height > natural {
        frame.origin.y += (frame.size.height - natural) / 2.0;
        frame.size.height = natural;
    }
    frame
}
