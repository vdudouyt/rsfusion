//! `<ProgressBar>` — a `UIProgressView` in a composite view, with an optional
//! centered percentage `UILabel` controlled by `textvisible=`.
//!
//! Progress is output-only, with the portable 0..100 range; both `Int` and
//! `Float` values are clamped before mapping onto UIKit's 0..1 progress.

use super::super::{support, IosBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_ui_kit::{
    NSTextAlignment, UIColor, UIFont, UILabel, UIProgressView, UIProgressViewStyle, UIView,
};

pub(super) fn create(backend: &mut IosBackend, _id: EltId, parent: &UIView) -> Retained<UIView> {
    let mtm = backend.mtm();
    let container = UIView::initWithFrame(
        mtm.alloc::<UIView>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    let bar = UIProgressView::initWithProgressViewStyle(
        mtm.alloc::<UIProgressView>(),
        UIProgressViewStyle::Default,
    );
    bar.setProgress(0.0);
    let label = UILabel::new(mtm);
    label.setText(Some(&support::ns_string("0%")));
    label.setTextAlignment(NSTextAlignment::Center);
    // SAFETY: main-thread UIKit calls; UILabel has no internal locking.
    unsafe {
        label.setFont(Some(&UIFont::systemFontOfSize(12.0)));
        label.setTextColor(Some(&UIColor::labelColor()));
    }
    label.setHidden(true);

    container.addSubview(&bar);
    container.addSubview(&label);
    parent.addSubview(&container);
    container
}

fn bar_of(view: &UIView) -> Option<Retained<UIProgressView>> {
    let subviews = view.subviews();
    for index in 0..subviews.count() {
        if let Ok(found) = subviews.objectAtIndex(index).downcast::<UIProgressView>() {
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

pub(super) fn layout(view: &UIView) {
    let bounds = view.bounds();
    let width = bounds.size.width.max(0.0);
    let height = bounds.size.height.max(0.0);
    if let Some(bar) = bar_of(view) {
        let bar_height = height.min(4.0).max(0.0);
        let y = ((height - bar_height) / 2.0).max(0.0);
        bar.setFrame(CGRect::new(
            CGPoint::new(0.0, y),
            CGSize::new(width, bar_height),
        ));
    }
    if let Some(label) = label_of(view) {
        label.setFrame(CGRect::new(CGPoint::ZERO, CGSize::new(width, height)));
    }
}

pub(super) fn apply(
    _backend: &mut IosBackend,
    _id: EltId,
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
        (PropKind::Progress, PropValue::Int(v)) => {
            set_progress(view, *v as f64);
            true
        }
        (PropKind::Progress, PropValue::Float(v)) => {
            set_progress(view, *v);
            true
        }
        (PropKind::TextVisible, PropValue::Bool(visible)) => {
            if let Some(label) = label_of(view) {
                label.setHidden(!visible);
            }
            true
        }
        (PropKind::FgColor, PropValue::Color(color)) => {
            let tint = (*color != crate::types::Color::Inherit).then(|| support::ui_color(*color));
            if let Some(bar) = bar_of(view) {
                bar.setProgressTintColor(tint.as_deref());
            }
            if let Some(label) = label_of(view) {
                // SAFETY: main-thread UIKit call; UILabel has no locking.
                unsafe { label.setTextColor(tint.as_deref()) };
            }
            true
        }
        (PropKind::BgColor, PropValue::Color(color)) => {
            if *color == crate::types::Color::Inherit {
                view.setBackgroundColor(None);
            } else {
                view.setBackgroundColor(Some(&support::ui_color(*color)));
            }
            true
        }
        (PropKind::Enabled, PropValue::Bool(enabled)) => {
            view.setUserInteractionEnabled(*enabled);
            view.setAlpha(if *enabled { 1.0 } else { 0.4 });
            if let Some(label) = label_of(view) {
                label.setEnabled(*enabled);
            }
            true
        }
        _ => false,
    }
}

fn set_progress(view: &UIView, percent: f64) {
    let percent = if percent.is_finite() {
        percent.clamp(0.0, 100.0)
    } else {
        0.0
    };
    if let Some(bar) = bar_of(view) {
        bar.setProgress((percent / 100.0) as f32);
    }
    if let Some(label) = label_of(view) {
        label.setText(Some(&support::ns_string(&format!(
            "{}%",
            percent.round() as i64
        ))));
    }
}

pub(super) fn query(
    _backend: &IosBackend,
    _id: EltId,
    _view: &UIView,
    what: QueryKind,
) -> Option<(i32, i32)> {
    Some(match what {
        QueryKind::SizeHint => (100, 20),
        QueryKind::MinSizeHint => (40, 20),
    })
}
