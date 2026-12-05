//! `<Spacer>` — a plain, empty `NSView`.
//!
//! A spacer draws nothing and takes no messages of its own; it only gives the
//! layout pass a cell to expand into. The backend reports its size hints as
//! `(0, 0)`, so it never asks for room, and its default policy is expanding on
//! both axes — exactly the role `QSpacerItem` plays in the Qt5 port.
//!
//! The view is still a real subview rather than an omission: the flat native
//! hierarchy has one view per node, and keeping the spacer there makes the
//! layout geometry and the native frame list line up.

use super::super::AppKitBackend;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2_app_kit::NSView;
use objc2_foundation::{NSPoint, NSRect, NSSize};

pub(super) fn create(backend: &mut AppKitBackend, _id: EltId, parent: &NSView) -> Retained<NSView> {
    let view = NSView::initWithFrame(
        backend.mtm().alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
    );
    parent.addSubview(&view);
    view
}

pub(super) fn apply(
    _backend: &mut AppKitBackend,
    _id: EltId,
    _view: &NSView,
    _prop: PropKind,
    _value: &PropValue,
) -> bool {
    // Nothing is specific to a spacer: geometry, visibility and the rest all
    // belong to the shared prop handler.
    false
}
