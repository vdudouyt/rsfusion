use super::object::*;
use super::slots::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QSpinBox {
    _data: [u8; SIZEOF_QSPINBOX],
}

/// Connect a QSpinBox's valueChanged(int) signal. Reuses the shared
/// `RustSlotObjectI1` (int arg) slot arity.
pub unsafe fn connect_spin_value_changed<F: Fn(c_int) + 'static>(spin: *mut QSpinBox, f: F) {
    let slot_obj = make_slot_object_i1(f);
    let signal_ptr = MemberFnPtr {
        ptr: QSpinBox_valueChanged as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        spin as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        spin as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QSpinBox_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}
extern "C" {

    // QSpinBox inherits both from QAbstractSpinBox; QDateEdit overrides sizeHint
    // in QDateTimeEdit but keeps the spin box's minimum.
    #[link_name = "_ZNK16QAbstractSpinBox8sizeHintEv"]
    pub fn QAbstractSpinBox_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK16QAbstractSpinBox15minimumSizeHintEv"]
    pub fn QAbstractSpinBox_minimumSizeHint(this: *const c_void) -> QSize;

    // ---- QSpinBox ----
    // QSpinBox(QWidget* parent = nullptr) (C1)
    #[link_name = "_ZN8QSpinBoxC1EP7QWidget"]
    pub fn QSpinBox_init(this: *mut QSpinBox, parent: *mut QWidget);

    // ~QSpinBox() (D1) — declared for parity; never called on the leaf path
    // (parent QWidget owns + frees it via the virtual delete).
    #[link_name = "_ZN8QSpinBoxD1Ev"]
    pub fn QSpinBox_destroy(this: *mut QSpinBox);

    // QSpinBox::setRange(int, int)
    #[link_name = "_ZN8QSpinBox8setRangeEii"]
    pub fn QSpinBox_setRange(this: *mut QSpinBox, min: c_int, max: c_int);

    // QSpinBox::setValue(int)
    #[link_name = "_ZN8QSpinBox8setValueEi"]
    pub fn QSpinBox_setValue(this: *mut QSpinBox, val: c_int);

    // QSpinBox::value() const
    #[link_name = "_ZNK8QSpinBox5valueEv"]
    pub fn QSpinBox_value(this: *const QSpinBox) -> c_int;

    // minimum()/maximum() const — read-side FFI for the driver's `range()`.
    #[link_name = "_ZNK8QSpinBox7minimumEv"]
    pub fn QSpinBox_minimum(this: *const QSpinBox) -> c_int;

    #[link_name = "_ZNK8QSpinBox7maximumEv"]
    pub fn QSpinBox_maximum(this: *const QSpinBox) -> c_int;

    // QSpinBox::valueChanged(int) signal address — the INT overload. The class
    // also declares valueChanged(const QString&); binding the `…Ei` symbol picks
    // the int member-fn pointer unambiguously (which is why we take the signal
    // by mangled symbol rather than &QSpinBox::valueChanged).
    #[link_name = "_ZN8QSpinBox12valueChangedEi"]
    pub fn QSpinBox_valueChanged(this: *mut c_void, val: c_int);

    // QSpinBox::staticMetaObject
    #[link_name = "_ZN8QSpinBox16staticMetaObjectE"]
    pub static QSpinBox_staticMetaObject: QMetaObject;
}
