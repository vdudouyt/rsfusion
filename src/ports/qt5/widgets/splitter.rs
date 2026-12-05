use super::super::qmini::*;
use super::super::Qt5Backend;
use crate::tree::EltId;
use crate::types::{PropKind, PropValue};
use std::ffi::c_void;

/// A native `QSplitter` handle is thin but still comfortable to grab.
const HANDLE_WIDTH: i32 = 4;

pub(super) unsafe fn create(
    backend: &mut Qt5Backend,
    _self_ptr: *mut Qt5Backend,
    _id: EltId,
    native_parent: *mut QWidget,
) -> *mut c_void {
    let splitter = backend.alloc_child::<QSplitter>();
    QSplitter_init(splitter, native_parent);
    // Default vertical; the `horizontal` prop switches it when it arrives.
    QSplitter_setOrientation(splitter, 2);
    QSplitter_setChildrenCollapsible(splitter, false);
    QSplitter_setHandleWidth(splitter, HANDLE_WIDTH);
    splitter as *mut c_void
}

pub(crate) unsafe fn apply(
    _backend: &mut Qt5Backend,
    _id: EltId,
    widget: *mut c_void,
    kind: PropKind,
    value: &PropValue,
) -> bool {
    match (kind, value) {
        // `horizontal = true` means Qt::Horizontal, otherwise Qt::Vertical.
        (PropKind::Orientation, PropValue::Bool(horizontal)) => {
            let orientation = if *horizontal { 1 } else { 2 };
            QSplitter_setOrientation(widget as *mut QSplitter, orientation);
            true
        }
        _ => false,
    }
}

/// Adopt a newly-created logical child as a native pane.
///
/// `QSplitter` does not pick up widgets merely because they were parented to
/// it: `addWidget` is what inserts them in the splitter's own layout. The port
/// calls this for every child whose logical parent is a `Splitter`.
pub(crate) unsafe fn add_child(splitter: *mut c_void, child: *mut c_void) {
    if splitter.is_null() || child.is_null() {
        return;
    }
    QSplitter_addWidget(splitter as *mut QSplitter, child as *mut QWidget);
}
