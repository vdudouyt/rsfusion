//! `<DoubleSpinBox>` — TODO: native AppKit implementation.
//!
//! Until then this is an empty view that keeps the layout honest. The
//! contract is in `widgets/mod.rs`; the Qt5 port's `double_spin_box.rs` is the
//! behavioural reference.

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
