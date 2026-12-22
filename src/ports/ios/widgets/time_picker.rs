//! `<TimePicker>` — a compact `UIDatePicker` showing a single time of day.
//!
//! The model carries `HH:mm:ss` (and accepts `HH:mm` with zero seconds),
//! matching the AppKit port. Parsing and formatting use a Gregorian
//! `NSCalendar` in the local time zone; user changes report
//! [`Event::TextChanged`].

use super::super::targets::{self, CallbackContext};
use super::super::{support, IosBackend};
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSCalendar, NSCalendarIdentifierGregorian, NSCalendarUnit, NSDate, NSObject, NSObjectProtocol,
    NSTimeZone,
};
use objc2_ui_kit::{UIDatePicker, UIDatePickerMode, UIDatePickerStyle, UIView};

const TIME_UNITS: NSCalendarUnit = NSCalendarUnit::Hour
    .union(NSCalendarUnit::Minute)
    .union(NSCalendarUnit::Second);

struct TimePickerTargetIvars {
    context: CallbackContext,
    id: EltId,
}

define_class!(
    /// The value-changed target of one time picker.
    // SAFETY: NSObject has no subclassing requirements, the class has no
    // `Drop`, and UIKit drives the control action on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TimePickerTargetIvars]
    struct TimePickerTarget;

    impl TimePickerTarget {
        #[unsafe(method(timeChanged:))]
        fn time_changed(&self, sender: &UIDatePicker) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let id = self.ivars().id;
                let text = format_time(&sender.date());
                self.ivars().context.with(|backend| {
                    if backend.is_echoing() {
                        return;
                    }
                    backend.fire_event(id, Event::TextChanged(text));
                });
            });
        }
    }

    unsafe impl NSObjectProtocol for TimePickerTarget {}
);

impl TimePickerTarget {
    fn new(mtm: MainThreadMarker, backend: *mut IosBackend, id: EltId) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TimePickerTargetIvars {
            context: CallbackContext::new(backend),
            id,
        });
        unsafe { msg_send![super(this), init] }
    }

    fn set_backend(&self, backend: *mut IosBackend) {
        self.ivars().context.set(backend);
    }

    fn clear_backend(&self) {
        self.ivars().context.clear();
    }
}

targets::impl_backend_callback!(TimePickerTarget);

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    let mtm = backend.mtm();
    let picker = UIDatePicker::initWithFrame(
        mtm.alloc::<UIDatePicker>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    picker.setPreferredDatePickerStyle(UIDatePickerStyle::Compact);
    picker.setDatePickerMode(UIDatePickerMode::Time);
    let calendar = calendar();
    picker.setCalendar(Some(&calendar));
    let time_zone = NSTimeZone::localTimeZone();
    picker.setTimeZone(Some(&time_zone));
    picker.setDate(&NSDate::date());

    let target = TimePickerTarget::new(mtm, backend as *mut IosBackend, id);
    // SAFETY: `target` is retained by the backend for the widget's lifetime
    // and implements `timeChanged:` on the main thread.
    unsafe {
        picker.addTarget_action_forControlEvents(
            Some(&target),
            sel!(timeChanged:),
            objc2_ui_kit::UIControlEvents::ValueChanged,
        );
    }
    backend.retain_target(id, target);

    parent.addSubview(&picker);
    Retained::into_super(Retained::into_super(picker))
}

pub(super) fn apply(
    backend: &mut IosBackend,
    _id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(picker) = view.downcast_ref::<UIDatePicker>() else {
        return false;
    };

    match (prop, value) {
        (PropKind::Text, PropValue::Text(text)) => {
            // An unparsable time leaves the current value alone.
            if let Some(time) = parse_time(text) {
                quiet(backend, || picker.setDate(&time));
            }
            true
        }
        (PropKind::FgColor, PropValue::Color(color)) => {
            let ui_color = if *color == crate::types::Color::Inherit {
                None
            } else {
                Some(support::ui_color(*color))
            };
            // SAFETY: main-thread UIKit call; the colour is retained for the
            // duration of the setter.
            unsafe {
                picker.setTintColor(ui_color.as_deref());
            }
            true
        }
        _ => false,
    }
}

/// A Gregorian calendar in the local time zone, matching what the picker shows.
fn calendar() -> Retained<NSCalendar> {
    let identifier = unsafe { NSCalendarIdentifierGregorian };
    let calendar = NSCalendar::calendarWithIdentifier(identifier)
        .expect("the Gregorian calendar is always available");
    calendar.setTimeZone(&NSTimeZone::localTimeZone());
    calendar
}

/// Parse `HH:mm` or `HH:mm:ss` into the picker's date type.
fn parse_time(text: &str) -> Option<Retained<NSDate>> {
    let mut parts = text.trim().split(':');
    let hour: i64 = parts.next()?.trim().parse().ok()?;
    let minute: i64 = parts.next()?.trim().parse().ok()?;
    let second: i64 = match parts.next() {
        Some(seconds) => seconds.trim().parse().ok()?,
        None => 0,
    };
    if parts.next().is_some()
        || !(0..24).contains(&hour)
        || !(0..60).contains(&minute)
        || !(0..60).contains(&second)
    {
        return None;
    }
    calendar().dateWithEra_year_month_day_hour_minute_second_nanosecond(
        1,
        2000,
        1,
        1,
        hour as isize,
        minute as isize,
        second as isize,
        0,
    )
}

/// Render a time as `HH:mm:ss`.
fn format_time(date: &NSDate) -> String {
    let parts = calendar().components_fromDate(TIME_UNITS, date);
    format!(
        "{:02}:{:02}:{:02}",
        parts.hour(),
        parts.minute(),
        parts.second()
    )
}

fn quiet(backend: &mut IosBackend, write: impl FnOnce()) {
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    write();
    backend.suppress_echo = previous;
}

pub(super) fn query(
    _backend: &IosBackend,
    _id: EltId,
    view: &UIView,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let picker = view.downcast_ref::<UIDatePicker>()?;
    let fitted = picker.sizeThatFits(CGSize::new(10_000.0, 10_000.0));
    let intrinsic = picker.intrinsicContentSize();
    let natural_width = fitted.width.max(intrinsic.width);
    let natural_height = fitted.height.max(intrinsic.height);
    let width = match what {
        QueryKind::SizeHint => natural_width.max(150.0),
        QueryKind::MinSizeHint => 50.0,
    };
    let height = if natural_height.is_finite() && natural_height > 0.0 {
        natural_height
    } else {
        22.0
    };
    Some((width.round() as i32, height.round() as i32))
}
