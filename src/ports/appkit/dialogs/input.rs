//! One-line prompts: text/password, integer, floating point and item choice.
//!
//! `QInputDialog`'s four modes map onto an `NSAlert` with an accessory field.
//! The integer and floating-point modes pair the field with an `NSStepper`
//! whose target mirrors the stepper value into the field; the typed value is
//! parsed and clamped to the requested range on OK, since the formatter is not
//! allowed to silently reject the user's edit. The item mode is an
//! `NSPopUpButton` for a fixed choice and an editable `NSComboBox` otherwise.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSComboBox, NSPopUpButton, NSSecureTextField, NSStepper,
    NSTextField, NSView,
};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};

use super::super::support::ns_string;
use super::super::AppKitBackend;

/// The stepper's action target: mirrors the stepper value (which AppKit
/// clamps to its own min/max) into the text field beside it.
struct StepperIvars {
    field: RefCell<Option<Retained<NSTextField>>>,
}

define_class!(
    /// Copies a stepper's value into its companion text field.
    // SAFETY: NSObject has no subclassing requirements; the control is only
    // touched on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = StepperIvars]
    struct StepperTarget;

    impl StepperTarget {
        #[unsafe(method(stepperChanged:))]
        fn changed(&self, sender: &NSStepper) {
            if let Some(field) = self.ivars().field.borrow().as_ref() {
                field.setDoubleValue(sender.doubleValue());
            }
        }
    }

    unsafe impl NSObjectProtocol for StepperTarget {}
);

impl StepperTarget {
    fn new(mtm: MainThreadMarker, field: Retained<NSTextField>) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(StepperIvars {
            field: RefCell::new(Some(field)),
        });
        unsafe { msg_send![super(this), init] }
    }
}

/// The delegate as the untyped object `setTarget:` expects.
fn as_any<T: objc2::Message>(object: &T) -> &AnyObject {
    // SAFETY: every Objective-C object is an AnyObject; the cast only erases
    // the concrete class.
    unsafe { &*(object as *const T as *const AnyObject) }
}

pub(super) fn text(
    backend: &AppKitBackend,
    title: &str,
    label: &str,
    initial: &str,
    password: bool,
) -> Option<String> {
    let mtm = backend.mtm();
    let alert = prompt(title, label);
    let accessory = accessory_view(mtm, 280.0, 26.0);

    let field: Retained<NSTextField> = if password {
        let field = NSSecureTextField::initWithFrame(
            mtm.alloc(),
            NSRect::new(NSPoint::new(0.0, 1.0), NSSize::new(280.0, 24.0)),
        );
        field.setStringValue(&ns_string(initial));
        // Same object, viewed through its NSTextField superclass: the secure
        // behaviour lives in the subclass, all field accessors are inherited.
        unsafe { Retained::cast_unchecked(field) }
    } else {
        let field = NSTextField::textFieldWithString(&ns_string(initial), mtm);
        field.setFrame(NSRect::new(
            NSPoint::new(0.0, 1.0),
            NSSize::new(280.0, 24.0),
        ));
        field
    };
    accessory.addSubview(&field);
    alert.setAccessoryView(Some(&accessory));

    (alert.runModal() == NSAlertFirstButtonReturn).then(|| field.stringValue().to_string())
}

pub(super) fn int(
    backend: &AppKitBackend,
    title: &str,
    label: &str,
    initial: i64,
    min: i64,
    max: i64,
    step: i64,
) -> Option<i64> {
    let mtm = backend.mtm();
    let alert = prompt(title, label);
    let accessory = accessory_view(mtm, 280.0, 26.0);
    let (field, _stepper, _target) = numeric_field(
        mtm,
        &accessory,
        &initial.to_string(),
        initial as f64,
        min as f64,
        max as f64,
        if step > 0 { step as f64 } else { 1.0 },
    );
    alert.setAccessoryView(Some(&accessory));

    if alert.runModal() != NSAlertFirstButtonReturn {
        return None;
    }
    let entered = field
        .stringValue()
        .to_string()
        .trim()
        .parse::<i64>()
        .unwrap_or(initial);
    Some(clamp_i64(entered, min, max))
}

pub(super) fn double(
    backend: &AppKitBackend,
    title: &str,
    label: &str,
    initial: f64,
    min: f64,
    max: f64,
    decimals: i32,
) -> Option<f64> {
    let mtm = backend.mtm();
    let alert = prompt(title, label);
    let accessory = accessory_view(mtm, 280.0, 26.0);
    let text = format!("{:.*}", decimals.max(0) as usize, initial);
    let (field, _stepper, _target) = numeric_field(mtm, &accessory, &text, initial, min, max, 1.0);
    alert.setAccessoryView(Some(&accessory));

    if alert.runModal() != NSAlertFirstButtonReturn {
        return None;
    }
    let mut entered = field
        .stringValue()
        .to_string()
        .trim()
        .parse::<f64>()
        .unwrap_or(initial);
    if !entered.is_finite() {
        entered = initial;
    }
    Some(clamp_f64(entered, min, max))
}

pub(super) fn item(
    backend: &AppKitBackend,
    title: &str,
    label: &str,
    items: &[String],
    current: usize,
    editable: bool,
) -> Option<usize> {
    let mtm = backend.mtm();
    let alert = prompt(title, label);
    let accessory = accessory_view(mtm, 280.0, 26.0);

    if editable {
        let combo = NSComboBox::new(mtm);
        combo.setFrame(NSRect::new(
            NSPoint::new(0.0, 1.0),
            NSSize::new(280.0, 24.0),
        ));
        for item in items {
            let value = ns_string(item);
            // SAFETY: an NSString is a valid object value for the combo box,
            // which retains it.
            unsafe { combo.addItemWithObjectValue(as_any(&*value)) };
        }
        combo.setStringValue(&ns_string(items.get(current).map_or("", String::as_str)));
        accessory.addSubview(&combo);
        alert.setAccessoryView(Some(&accessory));

        if alert.runModal() != NSAlertFirstButtonReturn {
            return None;
        }
        let chosen = combo.stringValue().to_string();
        // Qt's helper maps an arbitrary typed value back onto `current`; the
        // public API only returns an index, so preserve that behaviour.
        Some(
            items
                .iter()
                .position(|item| item == &chosen)
                .unwrap_or(current),
        )
    } else {
        let popup = NSPopUpButton::new(mtm);
        popup.setFrame(NSRect::new(
            NSPoint::new(0.0, 1.0),
            NSSize::new(280.0, 26.0),
        ));
        let titles: Vec<Retained<NSString>> = items.iter().map(|item| ns_string(item)).collect();
        popup.addItemsWithTitles(&NSArray::from_retained_slice(&titles));
        if current < items.len() {
            popup.selectItemAtIndex(current as isize);
        }
        accessory.addSubview(&popup);
        alert.setAccessoryView(Some(&accessory));

        if alert.runModal() != NSAlertFirstButtonReturn {
            return None;
        }
        let index = popup.indexOfSelectedItem();
        usize::try_from(index).ok()
    }
}

fn prompt(title: &str, label: &str) -> Retained<NSAlert> {
    let mtm = MainThreadMarker::new().expect("dialogs run on the main thread");
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&ns_string(title));
    if !label.is_empty() {
        alert.setInformativeText(&ns_string(label));
    }
    alert.addButtonWithTitle(&ns_string("OK"));
    alert.addButtonWithTitle(&ns_string("Cancel"));
    alert
}

fn accessory_view(mtm: MainThreadMarker, width: f64, height: f64) -> Retained<NSView> {
    NSView::initWithFrame(
        mtm.alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
    )
}

/// Add a numeric field and a stepper to `accessory`. The caller keeps the
/// returned stepper and target alive for as long as the alert runs: AppKit
/// stores control targets weakly.
fn numeric_field(
    mtm: MainThreadMarker,
    accessory: &NSView,
    text: &str,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
) -> (
    Retained<NSTextField>,
    Retained<NSStepper>,
    Retained<StepperTarget>,
) {
    let field = NSTextField::textFieldWithString(&ns_string(text), mtm);
    field.setFrame(NSRect::new(
        NSPoint::new(0.0, 1.0),
        NSSize::new(232.0, 24.0),
    ));
    accessory.addSubview(&field);

    let stepper = NSStepper::new(mtm);
    stepper.setFrame(NSRect::new(
        NSPoint::new(238.0, 1.0),
        NSSize::new(20.0, 22.0),
    ));
    stepper.setMinValue(min);
    stepper.setMaxValue(max);
    stepper.setIncrement(step);
    stepper.setDoubleValue(value);
    stepper.setValueWraps(false);
    stepper.setAutorepeat(true);

    let target = StepperTarget::new(mtm, field.clone());
    unsafe {
        stepper.setTarget(Some(as_any(&*target)));
        stepper.setAction(Some(sel!(stepperChanged:)));
    }
    accessory.addSubview(&stepper);

    (field, stepper, target)
}

fn clamp_i64(value: i64, min: i64, max: i64) -> i64 {
    if min <= max {
        value.clamp(min, max)
    } else {
        value
    }
}

fn clamp_f64(value: f64, min: f64, max: f64) -> f64 {
    if min.is_finite() && max.is_finite() && min <= max {
        value.clamp(min, max)
    } else {
        value
    }
}
