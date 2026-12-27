//! `<CheckBox>` — a composite `UIView` holding a `UISwitch` and a `UILabel`.
//!
//! The switch reports user changes as `Event::CheckToggled`; the model writes
//! `Checked` back, which updates the switch. Editing `Text` updates the label
//! and re-lays the composite out inside its assigned cell.

use super::super::{support, targets, IosBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::sel;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_ui_kit::{NSLineBreakMode, UIControlEvents, UILabel, UISwitch, UIView};

const SPACING: f64 = 6.0;

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    let mtm = backend.mtm();
    let container = UIView::initWithFrame(
        mtm.alloc::<UIView>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );

    let switch = UISwitch::new(mtm);
    switch.setOn(false);
    let label = UILabel::new(mtm);
    label.setText(Some(&support::ns_string("")));
    label.setNumberOfLines(1);
    label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);

    container.addSubview(&switch);
    container.addSubview(&label);

    let target = targets::CheckBoxTarget::new(mtm, backend as *mut IosBackend);
    // SAFETY: `target` is retained by the backend for the widget's lifetime
    // and implements `checkBoxChanged:` on the main thread.
    unsafe {
        switch.addTarget_action_forControlEvents(
            Some(&target),
            sel!(checkBoxChanged:),
            UIControlEvents::ValueChanged,
        );
    }
    backend.retain_target(id, target);

    parent.addSubview(&container);
    container
}

fn switch_of(view: &UIView) -> Option<Retained<UISwitch>> {
    let subviews = view.subviews();
    for index in 0..subviews.count() {
        if let Ok(found) = subviews.objectAtIndex(index).downcast::<UISwitch>() {
            return Some(found);
        }
    }
    None
}

fn label_of(view: &UIView) -> Option<Retained<UILabel>> {
    let subviews = view.subviews();
    for index in 0..subviews.count() {
        if let Ok(found) = subviews.objectAtIndex(index).downcast::<UILabel>() {
            return Some(found);
        }
    }
    None
}

fn switch_size(switch: &UISwitch) -> CGSize {
    let size = switch.intrinsicContentSize();
    if size.width > 0.0 && size.height > 0.0 {
        return size;
    }
    let fitted = switch.sizeThatFits(CGSize::new(10_000.0, 10_000.0));
    if fitted.width > 0.0 && fitted.height > 0.0 {
        return fitted;
    }
    CGSize::new(51.0, 31.0)
}

pub(super) fn layout(view: &UIView) {
    let bounds = view.bounds();
    let width = bounds.size.width.max(0.0);
    let height = bounds.size.height.max(0.0);
    let Some(switch) = switch_of(view) else {
        return;
    };
    let Some(label) = label_of(view) else {
        return;
    };
    let switch_size = switch_size(&switch);
    let switch_y = ((height - switch_size.height) / 2.0).max(0.0);
    switch.setFrame(CGRect::new(CGPoint::new(0.0, switch_y), switch_size));
    let text = label
        .text()
        .map(|text| text.to_string())
        .unwrap_or_default();
    let label_x = if text.is_empty() {
        0.0
    } else {
        switch_size.width + SPACING
    };
    let label_width = (width - label_x).max(0.0);
    label.setFrame(CGRect::new(
        CGPoint::new(label_x, 0.0),
        CGSize::new(label_width, height),
    ));
}

pub(super) fn apply(
    backend: &mut IosBackend,
    id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            view.setFrame(support::ui_rect(*rect));
            layout(view);
            true
        }
        (PropKind::Text, PropValue::Text(text)) => {
            backend.texts.insert(id, text.clone());
            if let Some(label) = label_of(view) {
                label.setText(Some(&support::ns_string(text)));
            }
            layout(view);
            true
        }
        (PropKind::Checked, PropValue::Bool(checked)) => {
            let previous = backend.suppress_echo;
            backend.suppress_echo = true;
            if let Some(switch) = switch_of(view) {
                switch.setOn(*checked);
            }
            backend.suppress_echo = previous;
            true
        }
        (PropKind::Enabled, PropValue::Bool(enabled)) => {
            if let Some(switch) = switch_of(view) {
                switch.setEnabled(*enabled);
            }
            if let Some(label) = label_of(view) {
                label.setEnabled(*enabled);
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
            if let Some(label) = label_of(view) {
                // SAFETY: main-thread UIKit call; UILabel has no locking.
                unsafe { label.setTextColor(ui_color.as_deref()) };
            }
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
    let switch = switch_of(view)?;
    let label = label_of(view)?;
    let switch_size = switch_size(&switch);
    let text = label
        .text()
        .map(|text| text.to_string())
        .unwrap_or_default();
    let mut width = switch_size.width;
    let mut min_width = switch_size.width;
    let mut height = switch_size.height;
    if !text.is_empty() {
        let label_size = label.sizeThatFits(CGSize::new(10_000.0, 10_000.0));
        let label_width = if label_size.width.is_finite() && label_size.width > 0.0 {
            label_size.width.ceil() + super::LABEL_WIDTH_SLACK
        } else {
            0.0
        };
        let label_height = if label_size.height.is_finite() && label_size.height > 0.0 {
            label_size.height.ceil()
        } else {
            0.0
        };
        width += SPACING + label_width;
        min_width += SPACING + label_size.width.min(44.0);
        height = height.max(label_height);
    }
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return None;
    }
    let width = width.ceil() as i32;
    let height = height.ceil() as i32;
    let min_width = min_width.ceil() as i32;
    Some(match what {
        QueryKind::SizeHint => (width, height),
        QueryKind::MinSizeHint => (width.min(min_width), height),
    })
}
