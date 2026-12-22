//! Small conversions and helpers shared by the iOS backend and its widgets.

use crate::tree::WidgetKind;
use crate::types::{Color, QueryKind, Rect};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::{NSNotification, NSString, NSValue};
use objc2_ui_kit::{NSTextAlignment, UIColor, UIKeyboardFrameEndUserInfoKey, UIView};
use std::ffi::c_void;
use std::ptr::NonNull;

/// An `NSString` for a Rust string.
pub(super) fn ns_string(text: &str) -> Retained<NSString> {
    NSString::from_str(text)
}

/// A portable colour as a UIKit colour.
pub(super) fn ui_color(color: Color) -> Retained<UIColor> {
    match color {
        Color::Custom(red, green, blue) => UIColor::colorWithRed_green_blue_alpha(
            red as CGFloat / 255.0,
            green as CGFloat / 255.0,
            blue as CGFloat / 255.0,
            1.0,
        ),
        Color::White => UIColor::whiteColor(),
        Color::Red => UIColor::redColor(),
        Color::Green => UIColor::greenColor(),
        Color::Blue => UIColor::blueColor(),
        Color::Inherit | Color::Black => UIColor::blackColor(),
    }
}

/// UIKit uses top-left points, exactly like the layout rectangles the runner
/// emits, so no vertical flip is needed here.
pub(super) fn ui_rect(rect: Rect) -> CGRect {
    CGRect::new(
        CGPoint::new(rect.x as CGFloat, rect.y as CGFloat),
        CGSize::new(rect.width.max(0) as CGFloat, rect.height.max(0) as CGFloat),
    )
}

/// Conservative hints for a widget that has no native view yet (or one whose
/// view reports nothing). Mirrors the other native ports' fallback table.
pub(super) fn fallback_query(kind: Option<WidgetKind>, what: QueryKind) -> (i32, i32) {
    match what {
        QueryKind::SizeHint => match kind {
            Some(WidgetKind::Button) => (90, 32),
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

/// Parse the portable `left`/`right`/`center` alignment spelling.
pub(super) fn parse_alignment(value: &str) -> NSTextAlignment {
    match value.trim().to_ascii_lowercase().as_str() {
        "center" | "centre" => NSTextAlignment::Center,
        "right" | "end" => NSTextAlignment::Right,
        "natural" => NSTextAlignment::Natural,
        _ => NSTextAlignment::Left,
    }
}

/// The pixel dimensions in a PNG's IHDR chunk. Embedded icons are PNGs, and
/// UIKit's `UIImage` does not expose the pixel dimensions of a 1x bitmap.
pub(super) fn png_pixels(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || &bytes[..8] != SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((width, height))
}

/// The frame a single-line label should occupy inside the cell the layout gave
/// it. UILabel draws its text vertically centred, but shrinking a stretched
/// label to its natural height keeps it from looking top-heavy beside a taller
/// row sibling.
pub(super) fn centered_frame(view: &UIView, rect: Rect) -> CGRect {
    let mut frame = ui_rect(rect);
    let natural = view.intrinsicContentSize().height;
    if natural > 0.0 && frame.size.height > natural {
        frame.origin.y += (frame.size.height - natural) / 2.0;
        frame.size.height = natural;
    }
    frame
}

/// Run an Objective-C callback body without letting a Rust panic unwind into
/// Objective-C (which is undefined behaviour). Panics are reported to stderr by
/// `panic_guard::guard`.
pub(super) fn guard_callback(f: impl FnOnce()) {
    let _ = crate::panic_guard::guard(f);
}

/// Extract the ending keyboard frame from a keyboard notification's
/// `userInfo`. UIKit stores it as an `NSValue`-boxed `CGRect` in screen
/// coordinates.
pub(super) fn keyboard_end_frame(notification: &NSNotification) -> Option<CGRect> {
    let info = notification.userInfo()?;
    // SAFETY: `UIKeyboardFrameEndUserInfoKey` is an immutable UIKit constant.
    let key: &NSString = unsafe { UIKeyboardFrameEndUserInfoKey };
    let value = info.objectForKey(unsafe { as_object(key) })?;
    let value = value.downcast_ref::<NSValue>()?;
    let mut frame = CGRect::new(CGPoint::ZERO, CGSize::ZERO);
    // SAFETY: the notification key is documented to carry a CGRect value, and
    // `frame` is a properly aligned, live out-pointer of exactly that size.
    unsafe {
        let out = NonNull::new_unchecked(&mut frame as *mut CGRect as *mut c_void);
        value.getValue_size(out, std::mem::size_of::<CGRect>());
    }
    Some(frame)
}

/// Erase the static type of an object for an untyped dictionary value.
///
/// # Safety
///
/// The returned reference borrows `object` and must not outlive it or be used
/// to call a method that the underlying object does not implement.
pub(super) unsafe fn as_object<T: objc2::Message>(object: &T) -> &AnyObject {
    unsafe { &*(object as *const T as *const AnyObject) }
}
