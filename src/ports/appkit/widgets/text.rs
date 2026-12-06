//! `<Text>` — a non-editable `NSTextField` label.

use super::super::{support, AppKitBackend};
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
    backend: &mut AppKitBackend,
    _id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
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
