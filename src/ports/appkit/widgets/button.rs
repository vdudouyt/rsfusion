//! `<Button>` — a native `NSButton`.
//!
//! `clicked:` is a target/action pair. Both `target` and `action` are weak on
//! `NSControl`, so the backend keeps the `ActionTarget` alive (see
//! [`AppKitBackend::retain_target`]).

use super::super::{targets, AppKitBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2::sel;
use objc2_app_kit::{NSButton, NSView};
use objc2_foundation::NSString;

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(&NSString::from_str(""), None, None, backend.mtm())
    };
    parent.addSubview(&button);

    let target = targets::ActionTarget::new(backend as *mut AppKitBackend);
    unsafe {
        button.setTarget(Some(&target));
        button.setAction(Some(sel!(clicked:)));
    }
    backend.retain_target(id, target);

    Retained::into_super(Retained::into_super(button))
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
