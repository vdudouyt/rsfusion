//! `<DoubleSpinBox>` — an `NSTextField` and an `NSStepper` in one `NSView`.
//!
//! The composite is the same one [`super::spin_box`] builds; the difference is
//! a decimal formatter, the `Decimals` prop and a floating-point model value.
//! The range starts at 0.0..99.99 with two decimals, matching
//! `QDoubleSpinBox`'s defaults.
//!
//! `Value` may arrive as either an integer or a float in markup, so both are
//! accepted. A user change reports `ValueChangedFloat`, and programmatic writes
//! are muted through the backend's echo flag.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use super::super::{support, AppKitBackend};
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSControlSize, NSControlTextEditingDelegate, NSStepper, NSTextAlignment, NSTextField,
    NSTextFieldDelegate, NSView,
};
use objc2_foundation::{
    NSLocale, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
};

/// The floating-point range, precision and current value of one spin box.
#[derive(Clone, Copy)]
struct DoubleSpinState {
    min: f64,
    max: f64,
    value: f64,
    decimals: usize,
}

impl Default for DoubleSpinState {
    fn default() -> Self {
        // `QDoubleSpinBox` starts at 0.00..99.99 with two decimals.
        Self {
            min: 0.0,
            max: 99.99,
            value: 0.0,
            decimals: 2,
        }
    }
}

impl DoubleSpinState {
    fn set_range(&mut self, low: f64, high: f64) {
        let low = if low.is_finite() { low } else { self.min };
        let high = if high.is_finite() { high } else { self.max };
        // `QDoubleSpinBox::setRange` collapses an inverted range onto the
        // minimum.
        let high = high.max(low);
        self.min = low;
        self.max = high;
        self.value = self.value.clamp(low, high);
    }

    fn text(&self) -> String {
        format!("{:.*}", self.decimals, self.value)
    }
}

thread_local! {
    /// One entry per live `DoubleSpinBox` node. An arena slot may be reused
    /// after a widget is destroyed, so `create` resets the entry.
    static DOUBLE_SPIN_BOXES: RefCell<HashMap<EltId, DoubleSpinState>> = RefCell::new(HashMap::new());
}

fn with_state<R>(id: EltId, f: impl FnOnce(&mut DoubleSpinState) -> R) -> R {
    DOUBLE_SPIN_BOXES.with(|boxes| f(boxes.borrow_mut().entry(id).or_default()))
}

/// Instance data of a double spin box's callback object.
pub(super) struct DoubleSpinBoxTargetIvars {
    backend: Cell<usize>,
    id: EltId,
}

impl DoubleSpinBoxTargetIvars {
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
    /// The stepper action and text-field delegate of one double spin box.
    // SAFETY: `NSObject` has no subclassing requirements and this class has no
    // `Drop`; every accessor is main-thread-driven by AppKit.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DoubleSpinBoxTargetIvars]
    struct DoubleSpinBoxTarget;

    impl DoubleSpinBoxTarget {
        #[unsafe(method(stepperChanged:))]
        fn stepper_changed(&self, sender: &NSStepper) {
            let id = self.ivars().id;
            let value = sender.doubleValue();
            self.ivars().with(|backend| {
                if backend.is_echoing() {
                    return;
                }
                commit(backend, id, value);
            });
        }

        #[unsafe(method(controlTextDidEndEditing:))]
        fn text_ended(&self, notification: &NSNotification) {
            let Some(object) = notification.object() else {
                return;
            };
            let field: Retained<NSTextField> = unsafe { Retained::cast_unchecked(object) };
            let text = field.stringValue().to_string();
            let id = self.ivars().id;
            self.ivars().with(|backend| {
                if backend.is_echoing() {
                    return;
                }
                match parse_field(&text) {
                    // Invalid input is reverted, not reported, the way
                    // `QAbstractSpinBox` treats a failed conversion.
                    Some(value) => commit(backend, id, value),
                    None => show(backend, id),
                }
            });
        }
    }

    unsafe impl NSObjectProtocol for DoubleSpinBoxTarget {}
    unsafe impl NSControlTextEditingDelegate for DoubleSpinBoxTarget {}
    unsafe impl NSTextFieldDelegate for DoubleSpinBoxTarget {}
);

impl DoubleSpinBoxTarget {
    fn new(mtm: MainThreadMarker, backend: *mut AppKitBackend, id: EltId) -> Retained<Self> {
        let this = mtm
            .alloc::<Self>()
            .set_ivars(DoubleSpinBoxTargetIvars::new(backend, id));
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    // An arena slot can be reused after its node is destroyed, so start every
    // new spin box from the Qt defaults.
    DOUBLE_SPIN_BOXES.with(|boxes| {
        boxes.borrow_mut().insert(id, DoubleSpinState::default());
    });

    let mtm = backend.mtm();
    let container = NSView::initWithFrame(
        mtm.alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
    );

    let field = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
    field.setAlignment(NSTextAlignment::Right);
    field.setBezeled(true);
    field.setDrawsBackground(true);
    field.setEditable(true);
    field.setSelectable(true);
    field.setControlSize(NSControlSize::Regular);
    let decimals = with_state(id, |state| state.decimals);
    install_formatter(backend, id, &field, decimals);

    let stepper = NSStepper::initWithFrame(
        mtm.alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
    );
    stepper.setMinValue(0.0);
    stepper.setMaxValue(99.99);
    stepper.setIncrement(1.0);
    stepper.setValueWraps(false);
    stepper.setAutorepeat(true);

    container.addSubview(&field);
    container.addSubview(&stepper);
    parent.addSubview(&container);

    let target = DoubleSpinBoxTarget::new(mtm, backend as *mut AppKitBackend, id);
    unsafe {
        stepper.setTarget(Some(&target));
        stepper.setAction(Some(sel!(stepperChanged:)));
        field.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    }
    backend.retain_target(id, target);

    show(backend, id);
    container
}

pub(super) fn apply(
    backend: &mut AppKitBackend,
    id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Min, value) => match as_f64(value) {
            Some(min) => {
                with_state(id, |state| state.set_range(min, state.max));
                show(backend, id);
                true
            }
            None => false,
        },
        (PropKind::Max, value) => match as_f64(value) {
            Some(max) => {
                with_state(id, |state| state.set_range(state.min, max));
                show(backend, id);
                true
            }
            None => false,
        },
        (PropKind::Value, value) => match as_f64(value) {
            Some(value) => {
                with_state(id, |state| {
                    if value.is_finite() {
                        state.value = value.clamp(state.min, state.max);
                    }
                });
                show(backend, id);
                true
            }
            None => false,
        },
        (PropKind::Decimals, PropValue::Int(decimals)) => {
            let decimals = (*decimals).clamp(0, 323) as usize;
            with_state(id, |state| state.decimals = decimals);
            if let Some((field, _)) = parts(view) {
                install_formatter(backend, id, &field, decimals);
            }
            show(backend, id);
            true
        }
        // The children must follow the container, so this module owns the
        // geometry update and the shared handler must not apply it again.
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            let frame = support::ns_rect(*rect, backend.content_height());
            view.setFrame(frame);
            layout(view);
            true
        }
        _ => false,
    }
}

/// A numeric bound may be written as `float` or `int` in markup.
fn as_f64(value: &PropValue) -> Option<f64> {
    match value {
        PropValue::Float(v) => Some(*v),
        PropValue::Int(v) => Some(*v as f64),
        _ => None,
    }
}

/// The text field and stepper of a container, in creation order.
fn parts(view: &NSView) -> Option<(Retained<NSTextField>, Retained<NSStepper>)> {
    let subviews = view.subviews();
    if subviews.count() < 2 {
        return None;
    }
    let field = subviews.objectAtIndex(0).downcast::<NSTextField>().ok()?;
    let stepper = subviews.objectAtIndex(1).downcast::<NSStepper>().ok()?;
    Some((field, stepper))
}

/// Split the container's frame between the field and the stepper.
fn layout(view: &NSView) {
    let Some((field, stepper)) = parts(view) else {
        return;
    };
    let bounds = view.bounds();
    let stepper_width = stepper.fittingSize().width.max(13.0).min(bounds.size.width);
    let field_width = (bounds.size.width - stepper_width).max(1.0);
    field.setFrame(NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(field_width, bounds.size.height),
    ));
    stepper.setFrame(NSRect::new(
        NSPoint::new(field_width, 0.0),
        NSSize::new(stepper_width, bounds.size.height),
    ));
}

/// Push the state into both native controls. Programmatic writes are muted.
fn show(backend: &mut AppKitBackend, id: EltId) {
    let Some(view) = backend.widgets.get(&id).cloned() else {
        return;
    };
    let Some((field, stepper)) = parts(&view) else {
        return;
    };
    let (min, max, value, text) = with_state(id, |state| {
        (state.min, state.max, state.value, state.text())
    });
    quiet(backend, || {
        stepper.setMinValue(min);
        stepper.setMaxValue(max);
        stepper.setDoubleValue(value);
        field.setStringValue(&support::ns_string(&text));
    });
}

/// Write `value` into the state and both controls, reporting a real change.
fn commit(backend: &mut AppKitBackend, id: EltId, value: f64) {
    if !value.is_finite() {
        show(backend, id);
        return;
    }
    let (value, changed) = with_state(id, |state| {
        let value = value.clamp(state.min, state.max);
        let changed = value != state.value;
        state.value = value;
        (value, changed)
    });
    show(backend, id);
    if changed {
        backend.fire_event(id, Event::ValueChangedFloat(value));
    }
}

fn parse_field(text: &str) -> Option<f64> {
    let text = text.trim().replace('\u{00a0}', "");
    text.parse::<f64>()
        .ok()
        .or_else(|| text.replace(',', ".").parse::<f64>().ok())
        .filter(|value| value.is_finite())
}

/// Run a programmatic write that must not be reported back as a user edit,
/// preserving the flag's previous value in case a write already nested us.
fn quiet(backend: &mut AppKitBackend, write: impl FnOnce()) {
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    write();
    backend.suppress_echo = previous;
}

/// Give the field a real `NSNumberFormatter` with the requested number of
/// fractional digits. The generated `objc2-foundation` bindings in this
/// manifest do not enable the `NSNumberFormatter` feature, so the class is
/// reached through the runtime; it is a standard Foundation class, not a
/// private one.
fn install_formatter(backend: &mut AppKitBackend, id: EltId, field: &NSTextField, decimals: usize) {
    let Some(class) = AnyClass::get(c"NSNumberFormatter") else {
        return;
    };
    let formatter: Retained<AnyObject> = unsafe { msg_send![class, new] };
    let locale = NSLocale::localeWithLocaleIdentifier(&NSString::from_str("en_US_POSIX"));
    unsafe {
        // NSNumberFormatterDecimalStyle, with a fixed dot decimal separator so
        // the Rust-side formatting and parsing agree with the field.
        let _: () = msg_send![&*formatter, setNumberStyle: 1usize];
        let _: () = msg_send![&*formatter, setLocale: &*locale];
        let _: () = msg_send![&*formatter, setUsesGroupingSeparator: false];
        let _: () = msg_send![&*formatter, setMinimumFractionDigits: decimals];
        let _: () = msg_send![&*formatter, setMaximumFractionDigits: decimals];
        let _: () = msg_send![&*formatter, setAllowsFloats: true];
        let _: () = msg_send![field, setFormatter: &*formatter];
    }
    backend.retain_target(id, formatter);
}
