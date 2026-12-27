//! `<Slider>` — a native `UISlider`.
//!
//! The range defaults to 0..99, matching the Qt5/AppKit ports. `ValueChanged`
//! is continuous while dragging and reports the rounded integer the model
//! expects, matching AppKit's slider event.

use super::super::{targets, IosBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::sel;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_ui_kit::{UIControlEvents, UISlider, UIView};

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    let mtm = backend.mtm();
    let slider = UISlider::initWithFrame(
        mtm.alloc::<UISlider>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    // Qt's QAbstractSlider starts at 0..99; UIKit's default is 0..1.
    slider.setMinimumValue(0.0);
    slider.setMaximumValue(99.0);
    slider.setContinuous(true);
    slider.setValue(0.0);

    let target = targets::SliderTarget::new(mtm, backend as *mut IosBackend);
    // SAFETY: `target` is retained by the backend for the widget's lifetime
    // and implements `sliderChanged:` on the main thread.
    unsafe {
        slider.addTarget_action_forControlEvents(
            Some(&target),
            sel!(sliderChanged:),
            UIControlEvents::ValueChanged,
        );
    }
    backend.retain_target(id, target);

    parent.addSubview(&slider);
    Retained::into_super(Retained::into_super(slider))
}

pub(super) fn apply(
    backend: &mut IosBackend,
    _id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(slider) = view.downcast_ref::<UISlider>() else {
        return false;
    };
    match (prop, value) {
        (PropKind::Min, PropValue::Int(v)) => {
            quiet(backend, || {
                set_range(slider, *v as f64, slider.maximumValue() as f64)
            });
            true
        }
        (PropKind::Min, PropValue::Float(v)) => {
            quiet(backend, || {
                set_range(slider, *v, slider.maximumValue() as f64)
            });
            true
        }
        (PropKind::Max, PropValue::Int(v)) => {
            quiet(backend, || {
                set_range(slider, slider.minimumValue() as f64, *v as f64)
            });
            true
        }
        (PropKind::Max, PropValue::Float(v)) => {
            quiet(backend, || {
                set_range(slider, slider.minimumValue() as f64, *v)
            });
            true
        }
        (PropKind::Value, PropValue::Int(v)) => {
            quiet(backend, || slider.setValue(*v as f32));
            true
        }
        (PropKind::Value, PropValue::Float(v)) => {
            quiet(backend, || slider.setValue(*v as f32));
            true
        }
        _ => false,
    }
}

fn quiet(backend: &mut IosBackend, write: impl FnOnce()) {
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    write();
    backend.suppress_echo = previous;
}

/// Move both bounds at once, leaving a valid range after each call, then clamp
/// the value the way the other ports do.
fn set_range(slider: &UISlider, low: f64, high: f64) {
    let high = high.max(low);
    if low > slider.maximumValue() as f64 {
        slider.setMaximumValue(high as f32);
        slider.setMinimumValue(low as f32);
    } else {
        slider.setMinimumValue(low as f32);
        slider.setMaximumValue(high as f32);
    }
    let value = (slider.value() as f64).clamp(low, high);
    slider.setValue(value as f32);
}

pub(super) fn query(
    _backend: &IosBackend,
    _id: EltId,
    view: &UIView,
    what: QueryKind,
) -> Option<(i32, i32)> {
    if view.downcast_ref::<UISlider>().is_none() {
        return None;
    }
    Some(match what {
        QueryKind::SizeHint => (150, 31),
        QueryKind::MinSizeHint => (40, 31),
    })
}
