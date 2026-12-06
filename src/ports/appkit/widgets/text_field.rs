//! `<TextField>` — an editable native `NSTextField`, or its secure subclass
//! when the template asks for `password=`.
//!
//! The delegate reports every keystroke as `Event::TextChanged`; the backend
//! filters echoes of its own programmatic writes (see `suppress_echo`).
//!
//! AppKit has no per-instance "mask the input" switch — masking is the class
//! itself (`NSSecureTextField`). The prop therefore rebuilds the field in
//! place, carrying the text, placeholder and frame across, and the backend's
//! widget map is pointed at the replacement so later props reach it.

use super::super::{support, targets, AppKitBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2::{msg_send, MainThreadMarker};
use objc2_app_kit::{NSSecureTextField, NSTextField, NSView};
use objc2_foundation::NSString;

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    let field = NSTextField::textFieldWithString(&NSString::from_str(""), backend.mtm());
    parent.addSubview(&field);
    targets::install_text_delegate(backend, id, &field);
    Retained::into_super(Retained::into_super(field))
}

pub(super) fn apply(
    backend: &mut AppKitBackend,
    id: EltId,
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

    if let (PropKind::Password, PropValue::Bool(secure)) = (prop, value) {
        let Some(field) = view.downcast_ref::<NSTextField>() else {
            return true;
        };
        let is_secure = view.downcast_ref::<NSSecureTextField>().is_some();
        if *secure != is_secure {
            replace(backend, id, field, *secure);
        }
        return true;
    }

    false
}

/// Swap the field for a secure or plain one, keeping everything the template
/// and the user have already put into it.
fn replace(
    backend: &mut AppKitBackend,
    id: EltId,
    old: &NSTextField,
    secure: bool,
) -> Retained<NSTextField> {
    let mtm = backend.mtm();
    let replacement: Retained<NSTextField> = if secure {
        let allocated = mtm.alloc::<NSSecureTextField>();
        let field: Retained<NSSecureTextField> =
            unsafe { msg_send![allocated, initWithFrame: old.frame()] };
        Retained::into_super(field)
    } else {
        let field: Retained<NSTextField> =
            NSTextField::textFieldWithString(&old.stringValue(), mtm);
        field.setFrame(old.frame());
        field
    };

    replacement.setStringValue(&old.stringValue());
    replacement.setPlaceholderString(old.placeholderString().as_deref());
    replacement.setAlignment(old.alignment());
    replacement.setBezeled(true);
    replacement.setDrawsBackground(true);
    replacement.setEditable(true);
    replacement.setSelectable(true);

    if let Some(parent) = unsafe { old.superview() } {
        parent.addSubview(&replacement);
        old.removeFromSuperview();
    }
    targets::install_text_delegate(backend, id, &replacement);

    let view: Retained<NSView> = Retained::into_super(Retained::into_super(replacement.clone()));
    backend.widgets.insert(id, view);
    replacement
}
