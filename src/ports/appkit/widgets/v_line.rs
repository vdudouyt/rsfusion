//! `<VLine>` — a native `NSBox` separator.
//!
//! The same `NSBoxSeparator` control as [`super::h_line`]; only the frame the
//! layout hands out differs. A separator draws along the longer axis of its
//! rectangle, and `VLine` gets a narrow, tall one (the backend reports
//! `(2, 0)` as its hints), so the hairline stands vertical. Qt's `QFrame` with
//! `VLine`/`Sunken` is the analogue.
//!
//! There is nothing widget-specific to configure from a prop, so `apply`
//! leaves every message to the shared handler.

use super::super::AppKitBackend;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2_app_kit::{NSBox, NSBoxType, NSTitlePosition, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize};

pub(super) fn create(backend: &mut AppKitBackend, _id: EltId, parent: &NSView) -> Retained<NSView> {
    let line = NSBox::initWithFrame(
        backend.mtm().alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
    );
    line.setBoxType(NSBoxType::Separator);
    line.setTitlePosition(NSTitlePosition::NoTitle);
    parent.addSubview(&line);
    Retained::into_super(line)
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
