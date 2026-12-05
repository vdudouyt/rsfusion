//! `<Text>` — a non-editable `NSTextField` label.

use super::super::AppKitBackend;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2_app_kit::{NSTextField, NSView};
use objc2_foundation::NSString;

pub(super) fn create(backend: &mut AppKitBackend, _id: EltId, parent: &NSView) -> Retained<NSView> {
    let label = NSTextField::labelWithString(&NSString::from_str(""), backend.mtm());
    parent.addSubview(&label);
    Retained::into_super(Retained::into_super(label))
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
