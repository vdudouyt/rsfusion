//! `<Container>` — a plain `NSView` that groups children for the layout pass.
//!
//! The port keeps a flat native hierarchy, so the container is a sibling of
//! its own children rather than their native parent; it only exists to give
//! the layout a rectangle and to be a drawing surface for background colours
//! later on.

use super::super::AppKitBackend;
use super::placeholder;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2_app_kit::NSView;

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    placeholder::create(backend, id, parent)
}

pub(super) fn apply(
    _backend: &mut AppKitBackend,
    _id: EltId,
    _view: &NSView,
    _prop: PropKind,
    _value: &PropValue,
) -> bool {
    false
}
