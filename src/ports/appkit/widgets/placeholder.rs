//! An empty native view, used as the placeholder for a widget kind that has
//! not been implemented on AppKit yet. It keeps the layout pass honest — a
//! widget that has no native counterpart still occupies its cell and can be
//! replaced file by file.

use super::super::AppKitBackend;
use crate::tree::EltId;
use objc2::rc::Retained;
use objc2_app_kit::NSView;
use objc2_foundation::{NSPoint, NSRect, NSSize};

pub(super) fn create(backend: &mut AppKitBackend, _id: EltId, parent: &NSView) -> Retained<NSView> {
    let view = NSView::initWithFrame(
        backend.mtm().alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
    );
    parent.addSubview(&view);
    view
}
