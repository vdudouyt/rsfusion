//! `<VLine>` — a vertical hairline separator.
//!
//! Like [`super::h_line`], the outer `UIView` is a clear layout cell and the
//! inner view draws a 1pt line in UIKit's separator color. The line is centered
//! even when the layout hands the widget a wide column, matching AppKit's
//! custom vertical-line view. The backend reports `(2, 0)` as its size hints.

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
        let thickness = 1.0_f64.min(width).max(0.0);
        let x = ((width - thickness) / 2.0).max(0.0);
        let line = subviews.objectAtIndex(0);
        line.setFrame(CGRect::new(
            CGPoint::new(x, 0.0),
            CGSize::new(thickness, height),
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
