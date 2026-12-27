//! `<DoubleSpinBox>` — the decimal counterpart of [`super::spin_box`].
//!
//! The composite is a right-aligned `UITextField` with a `UIStepper`, decimal
//! keyboard and Done accessory. The model starts at 0.00..99.99 with two
//! decimals like `QDoubleSpinBox`. `Value`, `Min` and `Max` accept either
//! markup float or int values; user changes report
//! [`Event::ValueChangedFloat`].

use std::cell::RefCell;
use std::collections::HashMap;

use super::super::targets::{self, CallbackContext};
use super::super::{support, IosBackend};
use super::spin_box::configure_field;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSObject, NSObjectProtocol};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIControlEvents, UIKeyboardType, UIStepper, UITextField, UIView,
};

#[derive(Clone, Copy)]
struct DoubleSpinState {
    min: f64,
    max: f64,
    value: f64,
    decimals: usize,
}

impl Default for DoubleSpinState {
    fn default() -> Self {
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
    /// One entry per live DoubleSpinBox node.
    static DOUBLE_SPIN_BOXES: RefCell<HashMap<EltId, DoubleSpinState>> =
        RefCell::new(HashMap::new());
}

fn with_state<R>(id: EltId, f: impl FnOnce(&mut DoubleSpinState) -> R) -> R {
    DOUBLE_SPIN_BOXES.with(|boxes| f(boxes.borrow_mut().entry(id).or_default()))
}

pub(super) fn forget(id: EltId) {
    DOUBLE_SPIN_BOXES.with(|boxes| {
        boxes.borrow_mut().remove(&id);
    });
}

pub(super) fn clear() {
    DOUBLE_SPIN_BOXES.with(|boxes| boxes.borrow_mut().clear());
}

struct DoubleSpinBoxTargetIvars {
    context: CallbackContext,
    id: EltId,
}

define_class!(
    /// Stepper action and text-field end-editing target of one double spin box.
    // SAFETY: NSObject has no subclassing requirements, the class has no
    // `Drop`, and UIKit drives the actions on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DoubleSpinBoxTargetIvars]
    struct DoubleSpinBoxTarget;

    impl DoubleSpinBoxTarget {
        #[unsafe(method(stepperChanged:))]
        fn stepper_changed(&self, sender: &UIStepper) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let id = self.ivars().id;
                let value = sender.value();
                self.ivars().context.with(|backend| {
                    if backend.is_echoing() {
                        return;
                    }
                    commit(backend, id, value);
                });
            });
        }

        #[unsafe(method(textEnded:))]
        fn text_ended(&self, sender: &UITextField) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let id = self.ivars().id;
                let text = sender
                    .text()
                    .map(|text| text.to_string())
                    .unwrap_or_default();
                self.ivars().context.with(|backend| {
                    if backend.is_echoing() {
                        return;
                    }
                    match parse_field(&text) {
                        Some(value) => commit(backend, id, value),
                        None => show(backend, id),
                    }
                });
            });
        }

        #[unsafe(method(editingBegan:))]
        fn editing_began(&self, _sender: &UITextField) {
            let _retained_self = support::retain_receiver(self);
            let id = self.ivars().id;
            support::guard_callback(|| {
                self.ivars().context.defer(move |backend| {
                    backend.on_widget_focus_begin(id);
                });
            });
        }

        #[unsafe(method(editingEnded:))]
        fn editing_ended(&self, _sender: &UITextField) {
            let _retained_self = support::retain_receiver(self);
            let id = self.ivars().id;
            support::guard_callback(|| {
                self.ivars().context.defer(move |backend| {
                    backend.on_widget_focus_end(id);
                });
            });
        }
    }

    unsafe impl NSObjectProtocol for DoubleSpinBoxTarget {}
);

impl DoubleSpinBoxTarget {
    fn new(mtm: MainThreadMarker, backend: *mut IosBackend, id: EltId) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(DoubleSpinBoxTargetIvars {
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

targets::impl_backend_callback!(DoubleSpinBoxTarget);

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    forget(id);
    let mtm = backend.mtm();
    let container = UIView::initWithFrame(
        mtm.alloc::<UIView>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    let field = UITextField::initWithFrame(
        mtm.alloc::<UITextField>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    configure_field(backend, id, &field, UIKeyboardType::DecimalPad);
    let state = with_state(id, |state| *state);
    field.setText(Some(&support::ns_string(&state.text())));

    let stepper = UIStepper::initWithFrame(
        mtm.alloc::<UIStepper>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    stepper.setMinimumValue(0.0);
    stepper.setMaximumValue(99.99);
    stepper.setStepValue(1.0);
    stepper.setValue(0.0);
    stepper.setWraps(false);
    stepper.setAutorepeat(true);

    container.addSubview(&field);
    container.addSubview(&stepper);
    parent.addSubview(&container);

    let target = DoubleSpinBoxTarget::new(mtm, backend as *mut IosBackend, id);
    // SAFETY: `target` is retained by the backend for the widget's lifetime
    // and implements the text-field and stepper actions on the main thread.
    unsafe {
        field.addTarget_action_forControlEvents(
            Some(&target),
            sel!(textEnded:),
            UIControlEvents::EditingDidEnd | UIControlEvents::EditingDidEndOnExit,
        );
        field.addTarget_action_forControlEvents(
            Some(&target),
            sel!(editingBegan:),
            UIControlEvents::EditingDidBegin,
        );
        field.addTarget_action_forControlEvents(
            Some(&target),
            sel!(editingEnded:),
            UIControlEvents::EditingDidEnd,
        );
        stepper.addTarget_action_forControlEvents(
            Some(&target),
            sel!(stepperChanged:),
            UIControlEvents::ValueChanged,
        );
    }
    backend.retain_target(id, target);

    sync_controls(backend, &field, &stepper, state);
    layout(&container);
    container
}

fn field_of(view: &UIView) -> Option<Retained<UITextField>> {
    let subviews = view.subviews();
    for index in 0..subviews.count() {
        if let Ok(found) = subviews.objectAtIndex(index).downcast::<UITextField>() {
            return Some(found);
        }
    }
    None
}

fn stepper_of(view: &UIView) -> Option<Retained<UIStepper>> {
    let subviews = view.subviews();
    for index in 0..subviews.count() {
        if let Ok(found) = subviews.objectAtIndex(index).downcast::<UIStepper>() {
            return Some(found);
        }
    }
    None
}

fn parts(view: &UIView) -> Option<(Retained<UITextField>, Retained<UIStepper>)> {
    Some((field_of(view)?, stepper_of(view)?))
}

fn stepper_size(stepper: &UIStepper) -> CGSize {
    let intrinsic = stepper.intrinsicContentSize();
    if intrinsic.width > 0.0 && intrinsic.height > 0.0 {
        return intrinsic;
    }
    let fitted = stepper.sizeThatFits(CGSize::new(10_000.0, 10_000.0));
    if fitted.width > 0.0 && fitted.height > 0.0 {
        return fitted;
    }
    CGSize::new(94.0, 32.0)
}

pub(super) fn layout(view: &UIView) {
    let Some((field, stepper)) = parts(view) else {
        return;
    };
    let bounds = view.bounds();
    let width = bounds.size.width.max(0.0);
    let height = bounds.size.height.max(0.0);
    let stepper_width = stepper_size(&stepper).width.max(29.0).min(width);
    let field_width = (width - stepper_width).max(1.0);
    field.setFrame(CGRect::new(
        CGPoint::new(0.0, 0.0),
        CGSize::new(field_width, height),
    ));
    stepper.setFrame(CGRect::new(
        CGPoint::new(field_width, 0.0),
        CGSize::new(stepper_width, height),
    ));
}

fn sync_controls(
    backend: &mut IosBackend,
    field: &UITextField,
    stepper: &UIStepper,
    state: DoubleSpinState,
) {
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    stepper.setMinimumValue(state.min);
    stepper.setMaximumValue(state.max);
    stepper.setStepValue(1.0);
    stepper.setValue(state.value);
    field.setText(Some(&support::ns_string(&state.text())));
    backend.suppress_echo = previous;
}

fn show(backend: &mut IosBackend, id: EltId) {
    let Some(view) = backend.widgets.get(&id).cloned() else {
        return;
    };
    let Some((field, stepper)) = parts(&view) else {
        return;
    };
    let state = with_state(id, |state| *state);
    sync_controls(backend, &field, &stepper, state);
}

fn commit(backend: &mut IosBackend, id: EltId, value: f64) {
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

fn as_f64(value: &PropValue) -> Option<f64> {
    match value {
        PropValue::Float(v) => Some(*v),
        PropValue::Int(v) => Some(*v as f64),
        _ => None,
    }
}

pub(super) fn apply(
    backend: &mut IosBackend,
    id: EltId,
    view: &UIView,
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
            show(backend, id);
            true
        }
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            view.setFrame(support::ui_rect(*rect));
            layout(view);
            true
        }
        (PropKind::Enabled, PropValue::Bool(enabled)) => {
            if let Some((field, stepper)) = parts(view) {
                field.setEnabled(*enabled);
                stepper.setEnabled(*enabled);
            }
            view.setUserInteractionEnabled(*enabled);
            true
        }
        (PropKind::FgColor, PropValue::Color(color)) => {
            let ui_color = if *color == crate::types::Color::Inherit {
                None
            } else {
                Some(support::ui_color(*color))
            };
            if let Some((field, stepper)) = parts(view) {
                field.setTextColor(ui_color.as_deref());
                // SAFETY: main-thread UIKit call; the colour is retained for
                // the duration of the setter.
                unsafe {
                    stepper.setTintColor(ui_color.as_deref());
                }
            }
            true
        }
        (PropKind::BgColor, PropValue::Color(color)) => {
            let ui_color = if *color == crate::types::Color::Inherit {
                None
            } else {
                Some(support::ui_color(*color))
            };
            view.setBackgroundColor(ui_color.as_deref());
            if let Some((field, _)) = parts(view) {
                field.setBackgroundColor(ui_color.as_deref());
            }
            true
        }
        (PropKind::Tooltip, PropValue::Text(text)) => {
            let hint = support::ns_string(text);
            if let Some((field, stepper)) = parts(view) {
                field.setToolTip(Some(&hint));
                stepper.setToolTip(Some(&hint));
            }
            view.setAccessibilityHint(Some(&hint), backend.mtm());
            true
        }
        _ => false,
    }
}

pub(super) fn query(
    _backend: &IosBackend,
    _id: EltId,
    view: &UIView,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let (field, stepper) = parts(view)?;
    let field_size = field.sizeThatFits(CGSize::new(10_000.0, 10_000.0));
    let stepper_size = stepper_size(&stepper);
    let natural_width = if field_size.width.is_finite() {
        field_size.width.max(0.0)
    } else {
        0.0
    } + stepper_size.width;
    let width = match what {
        QueryKind::SizeHint => natural_width.max(150.0),
        QueryKind::MinSizeHint => 50.0,
    };
    let natural_height = field_size.height.max(stepper_size.height);
    let height = if natural_height.is_finite() && natural_height > 0.0 {
        natural_height
    } else {
        22.0
    };
    Some((width.round() as i32, height.round() as i32))
}
