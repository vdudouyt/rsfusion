//! Minimal FFI surface for `QDoubleSpinBox`.

use super::object::*;
use super::slots::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;
use std::os::raw::{c_double, c_int};

#[repr(C, align(8))]
pub struct QDoubleSpinBox {
    _data: [u8; SIZEOF_QDOUBLESPINBOX],
}

/// Slot wrapper for the `valueChanged(double)` signal. QSpinBox's `I1` slot
/// reads a 4-byte int, but a double is 8 bytes and arrives in an xmm register,
/// so it needs its own arity/type.
#[repr(C)]
pub struct RustSlotObjectD1 {
    pub ref_count: i32,
    pub _pad: u32,
    pub impl_fn: SlotImplFn,
    pub callback: *mut Box<dyn Fn(f64)>,
}

// Values of QtPrivate::QSlotObjectBase::ImplFn's `which` argument.
const SLOT_DESTROY: c_int = 0;
const SLOT_CALL: c_int = 1;
const SLOT_COMPARE: c_int = 2;

pub unsafe extern "C" fn rust_slot_impl_d1(
    which: c_int,
    this: *mut RustSlotObject,
    _receiver: *mut c_void,
    args: *mut *mut c_void,
    ret: *mut bool,
) {
    let this1 = this as *mut RustSlotObjectD1;
    match which {
        SLOT_CALL => {
            // args[0] is the return slot; args[1] points at the double argument.
            let arg1 = *(args.add(1) as *const *const f64);
            let cb = &*(*this1).callback;
            let a1 = *arg1;
            crate::panic_guard::guard(|| cb(a1));
        }
        SLOT_DESTROY => {
            let _ = Box::from_raw((*this1).callback);
            let _ = Box::from_raw(this1);
        }
        SLOT_COMPARE => {
            if !ret.is_null() {
                *ret = false;
            }
        }
        _ => {}
    }
}

fn make_slot_object_d1<F: Fn(f64) + 'static>(f: F) -> *mut RustSlotObject {
    let callback: Box<dyn Fn(f64)> = Box::new(f);
    let callback_ptr = Box::into_raw(Box::new(callback));
    let slot = Box::new(RustSlotObjectD1 {
        ref_count: 1,
        _pad: 0,
        impl_fn: rust_slot_impl_d1,
        callback: callback_ptr,
    });
    Box::into_raw(slot) as *mut RustSlotObject
}

/// Connect a QDoubleSpinBox's `valueChanged(double)` signal. The `…Ed`
/// overload is picked by mangled symbol because the class also declares
/// `valueChanged(const QString&)`.
pub unsafe fn connect_double_spin_value_changed<F: Fn(f64) + 'static>(
    spin: *mut QDoubleSpinBox,
    f: F,
) {
    let slot_obj = make_slot_object_d1(f);
    let signal_ptr = MemberFnPtr {
        ptr: QDoubleSpinBox_valueChanged as *const () as usize,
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
        &QDoubleSpinBox_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

extern "C" {

    // QDoubleSpinBox(QWidget* parent = nullptr) (C1)
    #[link_name = "_ZN14QDoubleSpinBoxC1EP7QWidget"]
    pub fn QDoubleSpinBox_init(this: *mut QDoubleSpinBox, parent: *mut QWidget);

    // ~QDoubleSpinBox() (D1) — declared for parity; never called on the leaf
    // path (parent QWidget owns + frees it via the virtual delete).
    #[link_name = "_ZN14QDoubleSpinBoxD1Ev"]
    pub fn QDoubleSpinBox_destroy(this: *mut QDoubleSpinBox);

    // QDoubleSpinBox::setRange(double, double)
    #[link_name = "_ZN14QDoubleSpinBox8setRangeEdd"]
    pub fn QDoubleSpinBox_setRange(this: *mut QDoubleSpinBox, min: c_double, max: c_double);

    // QDoubleSpinBox::setValue(double)
    #[link_name = "_ZN14QDoubleSpinBox8setValueEd"]
    pub fn QDoubleSpinBox_setValue(this: *mut QDoubleSpinBox, value: c_double);

    // QDoubleSpinBox::setDecimals(int)
    #[link_name = "_ZN14QDoubleSpinBox11setDecimalsEi"]
    pub fn QDoubleSpinBox_setDecimals(this: *mut QDoubleSpinBox, decimals: c_int);

    // minimum()/maximum() const — keep the untouched bound when only one side is set.
    #[link_name = "_ZNK14QDoubleSpinBox7minimumEv"]
    pub fn QDoubleSpinBox_minimum(this: *const QDoubleSpinBox) -> c_double;

    #[link_name = "_ZNK14QDoubleSpinBox7maximumEv"]
    pub fn QDoubleSpinBox_maximum(this: *const QDoubleSpinBox) -> c_double;

    // QDoubleSpinBox::valueChanged(double)
    #[link_name = "_ZN14QDoubleSpinBox12valueChangedEd"]
    pub fn QDoubleSpinBox_valueChanged(this: *mut c_void, val: c_double);

    // QDoubleSpinBox::staticMetaObject
    #[link_name = "_ZN14QDoubleSpinBox16staticMetaObjectE"]
    pub static QDoubleSpinBox_staticMetaObject: QMetaObject;
}
