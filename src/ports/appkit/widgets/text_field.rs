//! `<TextField>` — an editable native `NSTextField`.
//!
//! The delegate reports every keystroke as `Event::TextChanged`; the backend
//! filters echoes of its own programmatic writes (see `suppress_echo`).

use super::super::{targets, AppKitBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2_app_kit::{NSTextField, NSView};
use objc2_foundation::NSString;

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    let field = NSTextField::textFieldWithString(&NSString::from_str(""), backend.mtm());
    parent.addSubview(&field);
    targets::install_text_delegate(backend, id, &field);
    Retained::into_super(Retained::into_super(field))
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
