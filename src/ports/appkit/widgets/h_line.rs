//! `<HLine>` — a native `NSBox` separator.
//!
//! `NSBox` in the `NSBoxSeparator` style is AppKit's separator control: it
//! draws a single hairline along the longer axis of its frame, using
//! `separatorColor` and following the effective appearance, so it needs no
//! custom `drawRect:`. The layout hands it a wide, two-point-tall rectangle
//! (the backend reports `(0, 2)` as its hints), which makes the line
//! horizontal. Qt's `QFrame` with `HLine`/`Sunken` is the analogue.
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
