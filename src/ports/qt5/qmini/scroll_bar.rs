//! Minimal FFI surface for `QScrollBar`.
//!
//! `QScrollBar` derives from `QAbstractSlider`, so the range/value signal
//! plumbing already declared for the slider is reused from `slider.rs` rather
//! than redeclared here — qmini re-exports both modules with globs, and two
//! declarations of the same C++ symbol would become ambiguous at the call site.

use super::object::*;
use super::slots::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;
use std::os::raw::c_int;

// Shared QAbstractSlider entry points (declared once in `slider.rs`).
use super::slider::{QAbstractSlider_staticMetaObject, QAbstractSlider_valueChanged};

#[repr(C, align(8))]
pub struct QScrollBar {
    _data: [u8; SIZEOF_QSCROLLBAR],
}

/// Connect a QScrollBar's valueChanged(int) signal.
pub unsafe fn connect_scroll_bar_value_changed<F: Fn(c_int) + 'static>(
    scroll_bar: *mut QScrollBar,
    f: F,
) {
    let slot_obj = make_slot_object_i1(f);
    let signal_ptr = MemberFnPtr {
        ptr: QAbstractSlider_valueChanged as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        scroll_bar as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        scroll_bar as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QAbstractSlider_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

extern "C" {

    // ---- QScrollBar ----
    // QScrollBar(QWidget* parent = nullptr) (C1)
    #[link_name = "_ZN10QScrollBarC1EP7QWidget"]
    pub fn QScrollBar_init(this: *mut QScrollBar, parent: *mut QWidget);

    #[link_name = "_ZN10QScrollBarD1Ev"]
    pub fn QScrollBar_destroy(this: *mut QScrollBar);

    // ---- QAbstractSlider extras not needed by the slider driver ----

    #[link_name = "_ZN15QAbstractSlider11setPageStepEi"]
    pub fn QScrollBar_setPageStep(this: *mut QScrollBar, step: c_int);

    // Qt::Orientation: Horizontal = 1, Vertical = 2.
    #[link_name = "_ZN15QAbstractSlider14setOrientationEN2Qt11OrientationE"]
    pub fn QScrollBar_setOrientation(this: *mut QScrollBar, orientation: c_int);
}
