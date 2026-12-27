//! Small conversions and helpers shared by the iOS backend and its widgets.

use crate::tree::WidgetKind;
use crate::types::{Color, QueryKind, Rect};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::Message;
use objc2_core_foundation::{CGFloat, CGPoint, CGRect, CGSize};
use objc2_foundation::{NSNotification, NSString, NSValue};
use objc2_ui_kit::{NSTextAlignment, UIColor, UIKeyboardFrameEndUserInfoKey, UIView, UIWindow};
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
            Some(WidgetKind::Button) => (44, 32),
            Some(WidgetKind::Text | WidgetKind::Hyperlink) => (80, 20),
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
    centered_frame_in(view, ui_rect(rect))
}

/// Start from an already-computed UIKit frame and shrink its height to the
/// view's intrinsic height, centred vertically. Used by both the layout
/// Geometry prop and parent-owned child frames (table cells).
pub(super) fn centered_frame_in(view: &UIView, mut frame: CGRect) -> CGRect {
    let natural = view.intrinsicContentSize().height;
    if natural > 0.0 && frame.size.height > natural {
        frame.origin.y += (frame.size.height - natural) / 2.0;
        frame.size.height = natural;
    }
    frame
}

/// Retain an Objective-C receiver for the duration of a native callback.
///
/// UIKit's target/action and delegate references are often unretained. If a
/// callback destroys its own widget (and the backend then drops the object), a
/// local retain is what keeps `self` alive until the method frame returns.
pub(super) fn retain_receiver<T: Message>(object: &T) -> Option<Retained<T>> {
    // SAFETY: `object` is a live Objective-C object for the duration of this
    // call; `Retained::retain` increments its retain count and returns an owned
    // handle.
    unsafe { Retained::retain(object as *const T as *mut T) }
}

/// Run an Objective-C callback body without letting a Rust panic unwind into
/// Objective-C (which is undefined behaviour). Panics are reported to stderr by
/// `panic_guard::guard`. The scope also tells the backend's deferred teardown
/// logic that a native method frame is still active.
pub(super) fn guard_callback(f: impl FnOnce()) {
    let _scope = super::CallbackScope::enter();
    let _ = crate::panic_guard::guard(f);
}

/// Value-returning counterpart of [`guard_callback`]: catches panics, returns
/// `fallback` on failure, and participates in the callback-depth counter.
pub(super) fn guard_callback_value<R>(fallback: impl FnOnce() -> R, f: impl FnOnce() -> R) -> R {
    let _scope = super::CallbackScope::enter();
    crate::panic_guard::guard(f).unwrap_or_else(fallback)
}

/// Convert a rectangle in screen coordinates (as carried by UIKit keyboard
/// notifications) into `view`'s coordinate space.
pub(super) fn screen_rect_to_view(rect: CGRect, view: &UIView) -> CGRect {
    if let Some(window) = view.window() {
        // `fromWindow: nil` converts from the screen coordinate space into the
        // window's coordinate space; the second call converts from the window
        // into the view. This matters on split-screen / floating keyboards
        // where the window is not the whole screen.
        let in_window = window.convertRect_fromWindow(rect, None::<&UIWindow>);
        view.convertRect_fromView(in_window, Some(&window))
    } else {
        view.convertRect_fromView(rect, None)
    }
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
