//! `<HLine>` — a horizontal hairline separator.
//!
//! The outer `UIView` is a clear layout cell; the inner view is a 1pt line in
//! UIKit's appearance-aware separator color, vertically centered in whatever
//! height the layout gives it. The backend reports `(0, 2)` as its size hints.

use super::super::{support, IosBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_ui_kit::{UIColor, UIView};

pub(super) fn create(backend: &mut IosBackend, _id: EltId, parent: &UIView) -> Retained<UIView> {
    let mtm = backend.mtm();
    let container = UIView::initWithFrame(
        mtm.alloc::<UIView>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    let line = UIView::initWithFrame(
        mtm.alloc::<UIView>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    line.setBackgroundColor(Some(&UIColor::separatorColor()));
    container.addSubview(&line);
    parent.addSubview(&container);
    container
}

pub(super) fn apply_frame(view: &UIView, frame: CGRect) {
    view.setFrame(frame);
    let subviews = view.subviews();
    if subviews.count() > 0 {
        let width = frame.size.width.max(0.0);
        let height = frame.size.height.max(0.0);
        let thickness = 1.0_f64.min(height).max(0.0);
        let y = ((height - thickness) / 2.0).max(0.0);
        let line = subviews.objectAtIndex(0);
        line.setFrame(CGRect::new(
            CGPoint::new(0.0, y),
            CGSize::new(width, thickness),
        ));
    }
}

pub(super) fn apply(
    _backend: &mut IosBackend,
    _id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    if let (PropKind::Geometry, PropValue::Rect(rect)) = (prop, value) {
        apply_frame(view, support::ui_rect(*rect));
        return true;
    }
    false
}
