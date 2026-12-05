//! `<ProgressBar>` — a native `NSProgressIndicator` in its bar style.
//!
//! Progress is output-only on every port: the template feeds it through the
//! one-way `progress=` binding, and no action is installed on the native view.
//! The range starts at 0..100, matching the Qt5 port's `QProgressBar`.

use super::super::AppKitBackend;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2_app_kit::{NSProgressIndicator, NSProgressIndicatorStyle, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize};

pub(super) fn create(backend: &mut AppKitBackend, _id: EltId, parent: &NSView) -> Retained<NSView> {
    let bar = NSProgressIndicator::initWithFrame(
        backend.mtm().alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
    );
    bar.setStyle(NSProgressIndicatorStyle::Bar);
    // A spinner has no meaningful value; a determinate bar is what a template
    // binds `progress=` to.
    bar.setIndeterminate(false);
    bar.setMinValue(0.0);
    bar.setMaxValue(100.0);
    parent.addSubview(&bar);
    Retained::into_super(bar)
}

pub(super) fn apply(
    _backend: &mut AppKitBackend,
    _id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(bar) = view.downcast_ref::<NSProgressIndicator>() else {
        return false;
    };

    match (prop, value) {
        (PropKind::Progress, PropValue::Int(v)) => {
            bar.setDoubleValue(*v as f64);
            true
        }
        (PropKind::Progress, PropValue::Float(v)) => {
            bar.setDoubleValue(*v);
            true
        }
        (PropKind::Min, PropValue::Int(v)) => {
            set_range(bar, *v as f64, bar.maxValue());
            true
        }
        (PropKind::Min, PropValue::Float(v)) => {
            set_range(bar, *v, bar.maxValue());
            true
        }
        (PropKind::Max, PropValue::Int(v)) => {
            set_range(bar, bar.minValue(), *v as f64);
            true
        }
        (PropKind::Max, PropValue::Float(v)) => {
            set_range(bar, bar.minValue(), *v);
            true
        }
        _ => false,
    }
}

/// Apply both bounds in whichever order keeps the intermediate range valid,
/// then clamp the value the way `QProgressBar::setRange` does.
fn set_range(bar: &NSProgressIndicator, low: f64, high: f64) {
    let high = high.max(low);
    if low > bar.maxValue() {
        bar.setMaxValue(high);
        bar.setMinValue(low);
    } else {
        bar.setMinValue(low);
        bar.setMaxValue(high);
    }
    bar.setDoubleValue(bar.doubleValue().clamp(low, high));
}
