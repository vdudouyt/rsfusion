//! `<TextField>` — an editable native `NSTextField`.
//!
//! The delegate reports every keystroke as `Event::TextChanged`; the backend
//! filters echoes of its own programmatic writes (see `suppress_echo`).

use super::super::{support, targets, AppKitBackend};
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
    backend: &mut AppKitBackend,
    _id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    // A row's height can exceed the field's native one (a taller button beside
    // it); the field itself must stay at its natural height, centred, or AppKit
    // draws its text against the top edge.
    if let (PropKind::Geometry, PropValue::Rect(rect)) = (prop, value) {
        view.setFrame(support::centered_frame(
            view,
            *rect,
            backend.content_height(),
        ));
        return true;
    }
    false
}
