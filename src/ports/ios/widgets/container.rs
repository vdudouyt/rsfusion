//! `<Container>` — a plain `UIView`. The native hierarchy is flat (all widgets
//! are siblings under the root content view), so a container only carries the
//! rectangle and background/clipping state the layout gives it.

use super::super::IosBackend;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_ui_kit::UIView;

pub(super) fn create(backend: &mut IosBackend, _id: EltId, parent: &UIView) -> Retained<UIView> {
    let view = UIView::initWithFrame(
        backend.mtm().alloc::<UIView>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    view.setClipsToBounds(true);
    parent.addSubview(&view);
    view
}

pub(super) fn apply(
    _backend: &mut IosBackend,
    _id: EltId,
    _view: &UIView,
    _prop: PropKind,
    _value: &PropValue,
) -> bool {
    false
}
