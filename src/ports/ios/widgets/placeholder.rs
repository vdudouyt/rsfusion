//! An empty native view used for widget kinds that have not been implemented on
//! iOS yet. It still occupies its cell and accepts the shared Geometry, Visible,
//! Enabled and BgColor properties so the layout pass remains honest.

use super::super::IosBackend;
use crate::tree::EltId;
use objc2::rc::Retained;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_ui_kit::UIView;

pub(super) fn create(backend: &mut IosBackend, _id: EltId, parent: &UIView) -> Retained<UIView> {
    let view = UIView::initWithFrame(
        backend.mtm().alloc::<UIView>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    parent.addSubview(&view);
    view
}
