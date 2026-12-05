//! Minimal FFI surface for `QSplitter`.

use super::types::*;
use super::widget::*;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QSplitter {
    _data: [u8; SIZEOF_QSPLITTER],
}

extern "C" {
    // ---- QSplitter ----
    // QSplitter(QWidget* parent = nullptr) (C1)
    #[link_name = "_ZN9QSplitterC1EP7QWidget"]
    pub fn QSplitter_init(this: *mut QSplitter, parent: *mut QWidget);

    // ~QSplitter() (D1) — declared for parity; never called on the leaf path
    // (the parent QWidget owns + frees it via the virtual delete).
    #[link_name = "_ZN9QSplitterD1Ev"]
    pub fn QSplitter_destroy(this: *mut QSplitter);

    // QSplitter::setOrientation(Qt::Orientation)
    // Qt::Orientation: Horizontal = 1, Vertical = 2.
    #[link_name = "_ZN9QSplitter14setOrientationEN2Qt11OrientationE"]
    pub fn QSplitter_setOrientation(this: *mut QSplitter, orientation: c_int);

    // QSplitter::setChildrenCollapsible(bool)
    #[link_name = "_ZN9QSplitter22setChildrenCollapsibleEb"]
    pub fn QSplitter_setChildrenCollapsible(this: *mut QSplitter, collapsible: bool);

    // QSplitter::setHandleWidth(int)
    #[link_name = "_ZN9QSplitter14setHandleWidthEi"]
    pub fn QSplitter_setHandleWidth(this: *mut QSplitter, width: c_int);

    // QSplitter::addWidget(QWidget*) — inserts the widget as a new pane.
    #[link_name = "_ZN9QSplitter9addWidgetEP7QWidget"]
    pub fn QSplitter_addWidget(this: *mut QSplitter, widget: *mut QWidget);
}
