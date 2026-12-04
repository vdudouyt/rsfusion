use super::types::*;
use super::widget::*;
use std::ffi::c_void;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QVBoxLayout {
    _data: [u8; SIZEOF_QVBOXLAYOUT],
}

#[repr(C, align(8))]
pub struct QHBoxLayout {
    _data: [u8; SIZEOF_QHBOXLAYOUT],
}
extern "C" {

    // QVBoxLayout
    #[link_name = "_ZN11QVBoxLayoutC1EP7QWidget"]
    pub fn QVBoxLayout_init(this: *mut QVBoxLayout, parent: *mut QWidget);

    // QHBoxLayout
    #[link_name = "_ZN11QHBoxLayoutC1EP7QWidget"]
    pub fn QHBoxLayout_init(this: *mut QHBoxLayout, parent: *mut QWidget);

    // QBoxLayout::addWidget
    #[link_name = "_ZN10QBoxLayout9addWidgetEP7QWidgeti6QFlagsIN2Qt13AlignmentFlagEE"]
    pub fn QBoxLayout_addWidget(
        this: *mut c_void,
        widget: *mut c_void,
        stretch: c_int,
        alignment: AlignmentFlags,
    );

    // QBoxLayout::setSpacing
    #[link_name = "_ZN10QBoxLayout10setSpacingEi"]
    pub fn QBoxLayout_setSpacing(this: *mut c_void, spacing: c_int);

    // QBoxLayout::setDirection(QBoxLayout::Direction) — 0=LeftToRight, 2=TopToBottom
    #[link_name = "_ZN10QBoxLayout13setDirectionENS_9DirectionE"]
    pub fn QBoxLayout_setDirection(this: *mut c_void, direction: c_int);
}
