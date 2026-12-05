//! `<DatePicker>` — a native `NSDatePicker` in its text-field-and-stepper
//! style, showing a single date.
//!
//! The model value is an ISO `YYYY-MM-DD` string. Parsing and formatting go
//! through a Gregorian `NSCalendar` in the local time zone, which is also what
//! the picker uses to display the date. A user change reports `TextChanged`
//! with the formatted date, and programmatic writes are echo-suppressed.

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

/// The fields one date picker spans, in the order the model prints them.
const DATE_UNITS: NSCalendarUnit = NSCalendarUnit::Year
    .union(NSCalendarUnit::Month)
    .union(NSCalendarUnit::Day);

/// Instance data of the date picker's `dateChanged:` target.
pub(super) struct DatePickerTargetIvars {
    backend: Cell<usize>,
    id: EltId,
}

impl DatePickerTargetIvars {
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
    /// The `dateChanged:` target of one date picker.
    // SAFETY: `NSObject` has no subclassing requirements and this class has no
    // `Drop`; every accessor is main-thread-driven by AppKit.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DatePickerTargetIvars]
    struct DatePickerTarget;

    impl DatePickerTarget {
        #[unsafe(method(dateChanged:))]
        fn date_changed(&self, sender: &NSDatePicker) {
            let text = format_date(&sender.dateValue());
            self.ivars().with(|backend| {
                if backend.is_echoing() {
                    return;
                }
                backend.fire_event(self.ivars().id, Event::TextChanged(text));
            });
        }
    }

    unsafe impl NSObjectProtocol for DatePickerTarget {}
);

impl DatePickerTarget {
    fn new(mtm: MainThreadMarker, backend: *mut AppKitBackend, id: EltId) -> Retained<Self> {
        let this = mtm
            .alloc::<Self>()
            .set_ivars(DatePickerTargetIvars::new(backend, id));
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
    picker.setDatePickerElements(NSDatePickerElementFlags::YearMonthDay);
    picker.setDateValue(&NSDate::date());
    parent.addSubview(&picker);

    let target = DatePickerTarget::new(mtm, backend as *mut AppKitBackend, id);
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
            // An unparsable value is left on the current date, like Qt leaves
            // an invalid `QDate` alone rather than clearing the editor.
            if let Some(date) = parse_date(text) {
                quiet(backend, || picker.setDateValue(&date));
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

/// Parse `YYYY-MM-DD` into the picker's date type.
fn parse_date(text: &str) -> Option<Retained<NSDate>> {
    let mut parts = text.trim().split('-');
    let year: i64 = parts.next()?.trim().parse().ok()?;
    let month: i64 = parts.next()?.trim().parse().ok()?;
    let day: i64 = parts.next()?.trim().parse().ok()?;
    if parts.next().is_some() || !(1..=9999).contains(&year) {
        return None;
    }
    let calendar = calendar();
    let date = calendar.dateWithEra_year_month_day_hour_minute_second_nanosecond(
        1,
        year as isize,
        month as isize,
        day as isize,
        12,
        0,
        0,
        0,
    )?;
    // `NSCalendar` normalises out-of-range components (February 31 becomes
    // March 3), so only accept a date that survives the round trip unchanged.
    let parts = calendar.components_fromDate(DATE_UNITS, &date);
    (parts.year() == year as isize
        && parts.month() == month as isize
        && parts.day() == day as isize)
        .then_some(date)
}

/// Render a date as the ISO `YYYY-MM-DD` string the model carries.
fn format_date(date: &NSDate) -> String {
    let parts = calendar().components_fromDate(DATE_UNITS, date);
    format!(
        "{:04}-{:02}-{:02}",
        parts.year(),
        parts.month(),
        parts.day()
    )
}

/// Run a programmatic write that must not be reported back as a user edit.
fn quiet(backend: &mut AppKitBackend, write: impl FnOnce()) {
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    write();
    backend.suppress_echo = previous;
}
