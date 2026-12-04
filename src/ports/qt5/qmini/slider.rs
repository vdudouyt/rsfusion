use super::object::*;
use super::slots::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QSlider {
    _data: [u8; SIZEOF_QSLIDER],
}

/// Connect a QSlider's valueChanged(int) signal.
pub unsafe fn connect_slider_value_changed<F: Fn(c_int) + 'static>(slider: *mut QSlider, f: F) {
    let slot_obj = make_slot_object_i1(f);
    let signal_ptr = MemberFnPtr {
        ptr: QAbstractSlider_valueChanged as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        slider as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        slider as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QAbstractSlider_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}
extern "C" {

    #[link_name = "_ZNK7QSlider8sizeHintEv"]
    pub fn QSlider_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK7QSlider15minimumSizeHintEv"]
    pub fn QSlider_minimumSizeHint(this: *const c_void) -> QSize;

    // ---- QSlider / QAbstractSlider ----
    // QSlider(Qt::Orientation orientation, QWidget* parent = nullptr) (C1)
    // Qt::Orientation: Horizontal = 1, Vertical = 2.
    #[link_name = "_ZN7QSliderC1EN2Qt11OrientationEP7QWidget"]
    pub fn QSlider_init(this: *mut QSlider, orientation: c_int, parent: *mut QWidget);

    #[link_name = "_ZN7QSliderD1Ev"]
    pub fn QSlider_destroy(this: *mut QSlider);

    // setRange / setValue / value live on the QAbstractSlider base class.
    #[link_name = "_ZN15QAbstractSlider8setRangeEii"]
    pub fn QAbstractSlider_setRange(this: *mut QSlider, min: c_int, max: c_int);

    #[link_name = "_ZN15QAbstractSlider8setValueEi"]
    pub fn QAbstractSlider_setValue(this: *mut QSlider, value: c_int);

    #[link_name = "_ZNK15QAbstractSlider5valueEv"]
    pub fn QAbstractSlider_value(this: *const QSlider) -> c_int;

    // minimum()/maximum() const — read-side FFI for the driver's `range()`.
    #[link_name = "_ZNK15QAbstractSlider7minimumEv"]
    pub fn QAbstractSlider_minimum(this: *const QSlider) -> c_int;

    #[link_name = "_ZNK15QAbstractSlider7maximumEv"]
    pub fn QAbstractSlider_maximum(this: *const QSlider) -> c_int;

    // valueChanged(int) signal address (defined on QAbstractSlider).
    #[link_name = "_ZN15QAbstractSlider12valueChangedEi"]
    pub fn QAbstractSlider_valueChanged(this: *mut c_void, value: c_int);

    // QAbstractSlider::staticMetaObject — the class that DEFINES valueChanged,
    // so connectImpl computes the right signal index (mirrors connect_tab_changed,
    // which uses QTabBar's meta object for its sender).
    #[link_name = "_ZN15QAbstractSlider16staticMetaObjectE"]
    pub static QAbstractSlider_staticMetaObject: QMetaObject;
}
