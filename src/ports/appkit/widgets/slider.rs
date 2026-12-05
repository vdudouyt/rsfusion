//! `<Slider>` — a native `NSSlider`.
//!
//! The native range defaults to 0..99, exactly like the Qt5 port's
//! `QAbstractSlider`. `valueChanged:` is a target/action pair; both `target`
//! and `action` are weak on `NSControl`, so the backend keeps the
//! [`SliderTarget`] alive (see [`AppKitBackend::retain_target`]).
//!
//! AppKit folds orientation into the slider itself: `setVertical` on modern
//! `NSSlider` replaces the old `NSSliderCell.orientation` property. The frame
//! the layout hands out still decides how much room the slider gets; vertical
//! only changes which way the knob travels inside it.

use std::cell::Cell;

use super::super::AppKitBackend;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass};
use objc2_app_kit::{NSSlider, NSView};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};

/// Instance data of the slider's action target.
pub(super) struct SliderTargetIvars {
    backend: Cell<usize>,
}

impl SliderTargetIvars {
    fn new(backend: *mut AppKitBackend) -> Self {
        Self {
            backend: Cell::new(backend as usize),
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
    /// The `valueChanged:` target of a slider.
    // SAFETY: NSObject has no subclassing requirements and this class has no
    // `Drop`; every accessor is main-thread-driven by AppKit.
    #[unsafe(super(NSObject))]
    #[ivars = SliderTargetIvars]
    pub(super) struct SliderTarget;

    impl SliderTarget {
        #[unsafe(method(valueChanged:))]
        fn value_changed(&self, slider: &NSSlider) {
            // NSSlider is backed by an `NSControl` that carries a double; Qt's
            // slider is integral, so round to the integer the model expects.
            let value = slider.doubleValue().round() as i64;
            let object = self as *const Self as usize;
            self.ivars().with(|backend| {
                if backend.is_echoing() {
                    return;
                }
                backend.fire_target_event(object, Event::ValueChanged(value));
            });
        }
    }

    unsafe impl NSObjectProtocol for SliderTarget {}
);

impl SliderTarget {
    fn new(backend: *mut AppKitBackend) -> Retained<Self> {
        let this = Self::alloc().set_ivars(SliderTargetIvars::new(backend));
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    let slider = NSSlider::initWithFrame(
        backend.mtm().alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
    );
    // Qt's `QAbstractSlider` starts at 0..99; AppKit's default is 0..1.
    slider.setMinValue(0.0);
    slider.setMaxValue(99.0);
    // Qt emits `valueChanged` while the user drags, not only on release.
    slider.setContinuous(true);
    parent.addSubview(&slider);

    let target = SliderTarget::new(backend as *mut AppKitBackend);
    unsafe {
        slider.setTarget(Some(&target));
        slider.setAction(Some(sel!(valueChanged:)));
    }
    backend.retain_target(id, target);

    Retained::into_super(Retained::into_super(slider))
}

pub(super) fn apply(
    backend: &mut AppKitBackend,
    _id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(slider) = view.downcast_ref::<NSSlider>() else {
        return false;
    };

    match (prop, value) {
        // Range writes clamp the current value and can therefore emit
        // `valueChanged`; that is a consequence of the model update, not a user
        // interaction, so mute the echo like the Qt5 port does.
        (PropKind::Min, PropValue::Int(v)) => {
            quiet(backend, || set_range(slider, *v as f64, slider.maxValue()));
            true
        }
        (PropKind::Min, PropValue::Float(v)) => {
            quiet(backend, || set_range(slider, *v, slider.maxValue()));
            true
        }
        (PropKind::Max, PropValue::Int(v)) => {
            quiet(backend, || set_range(slider, slider.minValue(), *v as f64));
            true
        }
        (PropKind::Max, PropValue::Float(v)) => {
            quiet(backend, || set_range(slider, slider.minValue(), *v));
            true
        }
        (PropKind::Value, PropValue::Int(v)) => {
            quiet(backend, || slider.setDoubleValue(*v as f64));
            true
        }
        (PropKind::Value, PropValue::Float(v)) => {
            quiet(backend, || slider.setDoubleValue(*v));
            true
        }
        (PropKind::Orientation, PropValue::Bool(horizontal)) => {
            slider.setVertical(!horizontal);
            true
        }
        _ => false,
    }
}

/// Run a programmatic write that must not be reported back as a user edit,
/// preserving the flag's previous value in case a write already nested us.
fn quiet(backend: &mut AppKitBackend, write: impl FnOnce()) {
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    write();
    backend.suppress_echo = previous;
}

/// Move both bounds at once, in the order that leaves the range valid after
/// each call, then clamp the value the way `QAbstractSlider::setRange` does.
/// A maximum below the minimum collapses the range onto the minimum.
fn set_range(slider: &NSSlider, low: f64, high: f64) {
    let high = high.max(low);
    if low > slider.maxValue() {
        slider.setMaxValue(high);
        slider.setMinValue(low);
    } else {
        slider.setMinValue(low);
        slider.setMaxValue(high);
    }
    slider.setDoubleValue(slider.doubleValue().clamp(low, high));
}
