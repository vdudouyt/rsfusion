use super::types::*;
use super::widget::*;
use std::ffi::c_void;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QFrame {
    _data: [u8; SIZEOF_QFRAME],
}

/// `QFrame::Shape::HLine` — a horizontal divider line.
pub const QFRAME_SHAPE_HLINE: c_int = 0x0004;
/// `QFrame::Shape::VLine` — a vertical divider line.
pub const QFRAME_SHAPE_VLINE: c_int = 0x0005;
/// `QFrame::Shadow::Sunken` — the classic sunken groove.
pub const QFRAME_SHADOW_SUNKEN: c_int = 0x0030;
extern "C" {

    #[link_name = "_ZNK6QFrame8sizeHintEv"]
    pub fn QFrame_sizeHint(this: *const c_void) -> QSize;

    // ---- QFrame (HLine divider) ----
    // QFrame(QWidget* parent = nullptr, Qt::WindowFlags f = Qt::WindowFlags())
    #[link_name = "_ZN6QFrameC1EP7QWidget6QFlagsIN2Qt10WindowTypeEE"]
    pub fn QFrame_init(this: *mut QFrame, parent: *mut QWidget, flags: WindowFlags);

    // QFrame::setFrameShape(QFrame::Shape) — HLine = 0x0004
    #[link_name = "_ZN6QFrame13setFrameShapeENS_5ShapeE"]
    pub fn QFrame_setFrameShape(this: *mut QFrame, shape: c_int);

    // QFrame::setFrameShadow(QFrame::Shadow) — Sunken = 0x0030
    #[link_name = "_ZN6QFrame14setFrameShadowENS_6ShadowE"]
    pub fn QFrame_setFrameShadow(this: *mut QFrame, shadow: c_int);
}
