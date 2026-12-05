//! `<TimePicker>` — a native `NSDatePicker` in its text-field-and-stepper
//! style, showing a single time of day.
//!
//! The model value is `HH:mm:ss`. `HH:mm` is accepted on input as well (seconds
//! default to zero), but the picker produces seconds because the Qt5 port sets
//! `QTimeEdit`'s display format to `HH:mm:ss` and formats changed times the same
//! way. Parsing and formatting go through a Gregorian `NSCalendar` in the local
//! time zone, and user changes report `TextChanged`.

use std::cell::Cell;

use super::super::AppKitBackend;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSDatePicker, NSDatePickerElementFlags, NSDatePickerMode, NSDatePickerStyle, NSView,
};
use objc2_foundation::{
    NSCalendar, NSCalendarIdentifierGregorian, NSCalendarUnit, NSDate, NSObject, NSObjectProtocol,
    NSPoint, NSRect, NSSize, NSTimeZone,
};

/// The fields one time picker spans, in the order the model prints them.
const TIME_UNITS: NSCalendarUnit = NSCalendarUnit::Hour
    .union(NSCalendarUnit::Minute)
    .union(NSCalendarUnit::Second);

/// Instance data of the time picker's `dateChanged:` target.
pub(super) struct TimePickerTargetIvars {
    backend: Cell<usize>,
    id: EltId,
}

impl TimePickerTargetIvars {
    fn new(backend: *mut AppKitBackend, id: EltId) -> Self {
        Self {
            backend: Cell::new(backend as usize),
            id,
        }
    }

    fn with(&self, f: impl FnOnce(&mut AppKitBackend)) {
        let backend = self.backend.get();
        if backend == 0 {
            return;
        }
        f(unsafe { &mut *(backend as *mut AppKitBackend) });
    }
}

define_class!(
    /// The `dateChanged:` target of one time picker.
    // SAFETY: `NSObject` has no subclassing requirements and this class has no
    // `Drop`; every accessor is main-thread-driven by AppKit.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TimePickerTargetIvars]
    struct TimePickerTarget;

    impl TimePickerTarget {
        #[unsafe(method(dateChanged:))]
        fn date_changed(&self, sender: &NSDatePicker) {
            let text = format_time(&sender.dateValue());
            self.ivars().with(|backend| {
                if backend.is_echoing() {
                    return;
                }
                backend.fire_event(self.ivars().id, Event::TextChanged(text));
            });
        }
    }

    unsafe impl NSObjectProtocol for TimePickerTarget {}
);

impl TimePickerTarget {
    fn new(mtm: MainThreadMarker, backend: *mut AppKitBackend, id: EltId) -> Retained<Self> {
        let this = mtm
            .alloc::<Self>()
            .set_ivars(TimePickerTargetIvars::new(backend, id));
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    let mtm = backend.mtm();
    let picker = NSDatePicker::initWithFrame(
        mtm.alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
    );
    picker.setDatePickerStyle(NSDatePickerStyle::TextFieldAndStepper);
    picker.setDatePickerMode(NSDatePickerMode::Single);
    picker.setDatePickerElements(NSDatePickerElementFlags::HourMinuteSecond);
    picker.setDateValue(&NSDate::date());
    parent.addSubview(&picker);

    let target = TimePickerTarget::new(mtm, backend as *mut AppKitBackend, id);
    unsafe {
        picker.setTarget(Some(&target));
        picker.setAction(Some(sel!(dateChanged:)));
    }
    backend.retain_target(id, target);

    Retained::into_super(Retained::into_super(picker))
}

pub(super) fn apply(
    backend: &mut AppKitBackend,
    _id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(picker) = view.downcast_ref::<NSDatePicker>() else {
        return false;
    };

    match (prop, value) {
        (PropKind::Text, PropValue::Text(text)) => {
            // An unparsable value is left on the current time, matching the
            // Qt port's handling of an invalid `QTime`.
            if let Some(time) = parse_time(text) {
                quiet(backend, || picker.setDateValue(&time));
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

/// Parse `HH:mm` or `HH:mm:ss` into the picker's date type. The date part is
/// arbitrary, because a time-only picker displays and reports only the clock
/// fields.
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

/// Render a time as `HH:mm:ss`, the format the Qt5 port produces.
fn format_time(date: &NSDate) -> String {
    let parts = calendar().components_fromDate(TIME_UNITS, date);
    format!(
        "{:02}:{:02}:{:02}",
        parts.hour(),
        parts.minute(),
        parts.second()
    )
}

/// Run a programmatic write that must not be reported back as a user edit.
fn quiet(backend: &mut AppKitBackend, write: impl FnOnce()) {
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    write();
    backend.suppress_echo = previous;
}
