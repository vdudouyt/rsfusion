use std::ffi::c_void;
use std::os::raw::c_int;

// --- QSlotObjectBase-compatible struct for Rust callbacks ---

/// ImplFn matches QtPrivate::QSlotObjectBase::ImplFn
pub type SlotImplFn = unsafe extern "C" fn(
    which: c_int,
    this: *mut RustSlotObject,
    receiver: *mut c_void,
    args: *mut *mut c_void,
    ret: *mut bool,
);

/// Our custom QSlotObjectBase-compatible struct.
/// Layout must match: QAtomicInt (4 bytes) + padding (4 bytes) + ImplFn (8 bytes)
/// then our extra payload after that.
#[repr(C)]
pub struct RustSlotObject {
    pub ref_count: i32,               // QAtomicInt at offset 0
    pub _pad: u32,                    // padding to align impl_fn at offset 8
    pub impl_fn: SlotImplFn,          // function pointer at offset 8
    pub callback: *mut Box<dyn Fn()>, // our Rust closure, at offset 16
}

/// Operations for QSlotObjectBase::ImplFn
const SLOT_DESTROY: c_int = 0;
const SLOT_CALL: c_int = 1;
const SLOT_COMPARE: c_int = 2;

/// Slot object that takes two int arguments (e.g. for `cellPressed(int,int)`).
#[repr(C)]
pub struct RustSlotObjectI2 {
    pub ref_count: i32,
    pub _pad: u32,
    pub impl_fn: SlotImplFn,
    pub callback: *mut Box<dyn Fn(c_int, c_int)>,
}

/// Impl function for slots that read two int args from `args[1..3]`.
/// Per Itanium ABI, `args[0]` is the return slot (null for void) and
/// subsequent entries are pointers to the actual argument values.
pub unsafe extern "C" fn rust_slot_impl_i2(
    which: c_int,
    this: *mut RustSlotObject,
    _receiver: *mut c_void,
    args: *mut *mut c_void,
    ret: *mut bool,
) {
    // Reinterpret as RustSlotObjectI2 (compatible layout up to and including impl_fn).
    let this2 = this as *mut RustSlotObjectI2;
    match which {
        SLOT_CALL => {
            let arg1 = *(args.add(1) as *const *const c_int);
            let arg2 = *(args.add(2) as *const *const c_int);
            let cb = &*(*this2).callback;
            let (a1, a2) = (*arg1, *arg2);
            crate::panic_guard::guard(|| cb(a1, a2));
        }
        SLOT_DESTROY => {
            let _ = Box::from_raw((*this2).callback);
            let _ = Box::from_raw(this2);
        }
        SLOT_COMPARE => {
            if !ret.is_null() {
                *ret = false;
            }
        }
        _ => {}
    }
}

/// The impl function that Qt calls on our RustSlotObject.
pub unsafe extern "C" fn rust_slot_impl(
    which: c_int,
    this: *mut RustSlotObject,
    _receiver: *mut c_void,
    _args: *mut *mut c_void,
    ret: *mut bool,
) {
    match which {
        SLOT_CALL => {
            // Qt calls this trampoline; a panic must not unwind past here into
            // C++. Catch it, keep the app alive, surface it in a message box.
            let cb = &*(*this).callback;
            crate::panic_guard::guard(|| cb());
        }
        SLOT_DESTROY => {
            // Drop the boxed closure
            let _ = Box::from_raw((*this).callback);
            // Free the RustSlotObject itself
            let _ = Box::from_raw(this);
        }
        SLOT_COMPARE => {
            // We never need to compare; return false
            if !ret.is_null() {
                *ret = false;
            }
        }
        _ => {}
    }
}

/// GNU ABI member function pointer representation (non-virtual).
#[repr(C)]
pub struct MemberFnPtr {
    pub ptr: usize, // address of the function
    pub adj: usize, // 0 for non-virtual
}

/// Create a RustSlotObject that wraps a Rust closure, suitable for passing
/// to QObject::connectImpl as a QSlotObjectBase*.
pub fn make_slot_object<F: Fn() + 'static>(f: F) -> *mut RustSlotObject {
    let callback: Box<dyn Fn()> = Box::new(f);
    let callback_ptr = Box::into_raw(Box::new(callback));

    let slot = Box::new(RustSlotObject {
        ref_count: 1,
        _pad: 0,
        impl_fn: rust_slot_impl,
        callback: callback_ptr,
    });

    Box::into_raw(slot)
}

/// Create a RustSlotObjectI2 wrapping a 2-int closure.
pub fn make_slot_object_i2<F: Fn(c_int, c_int) + 'static>(f: F) -> *mut RustSlotObject {
    let callback: Box<dyn Fn(c_int, c_int)> = Box::new(f);
    let callback_ptr = Box::into_raw(Box::new(callback));
    let slot = Box::new(RustSlotObjectI2 {
        ref_count: 1,
        _pad: 0,
        impl_fn: rust_slot_impl_i2,
        callback: callback_ptr,
    });
    Box::into_raw(slot) as *mut RustSlotObject
}

/// Slot wrapper for single-int signals like `QComboBox::currentIndexChanged(int)`.
#[repr(C)]
pub struct RustSlotObjectI1 {
    pub ref_count: i32,
    pub _pad: u32,
    pub impl_fn: SlotImplFn,
    pub callback: *mut Box<dyn Fn(c_int)>,
}

pub unsafe extern "C" fn rust_slot_impl_i1(
    which: c_int,
    this: *mut RustSlotObject,
    _receiver: *mut c_void,
    args: *mut *mut c_void,
    ret: *mut bool,
) {
    let this1 = this as *mut RustSlotObjectI1;
    match which {
        SLOT_CALL => {
            let arg1 = *(args.add(1) as *const *const c_int);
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

pub fn make_slot_object_i1<F: Fn(c_int) + 'static>(f: F) -> *mut RustSlotObject {
    let callback: Box<dyn Fn(c_int)> = Box::new(f);
    let callback_ptr = Box::into_raw(Box::new(callback));
    let slot = Box::new(RustSlotObjectI1 {
        ref_count: 1,
        _pad: 0,
        impl_fn: rust_slot_impl_i1,
        callback: callback_ptr,
    });
    Box::into_raw(slot) as *mut RustSlotObject
}

/// Slot wrapper for single-bool signals like `QAbstractButton::toggled(bool)`.
/// A distinct type from I1: bool is 1 byte, so the argument must be read as
/// `*const bool`, never as a 4-byte int.
#[repr(C)]
pub struct RustSlotObjectB1 {
    pub ref_count: i32,
    pub _pad: u32,
    pub impl_fn: SlotImplFn,
    pub callback: *mut Box<dyn Fn(bool)>,
}

pub unsafe extern "C" fn rust_slot_impl_b1(
    which: c_int,
    this: *mut RustSlotObject,
    _receiver: *mut c_void,
    args: *mut *mut c_void,
    ret: *mut bool,
) {
    let this1 = this as *mut RustSlotObjectB1;
    match which {
        SLOT_CALL => {
            let arg1 = *(args.add(1) as *const *const bool);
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

pub fn make_slot_object_b1<F: Fn(bool) + 'static>(f: F) -> *mut RustSlotObject {
    let callback: Box<dyn Fn(bool)> = Box::new(f);
    let callback_ptr = Box::into_raw(Box::new(callback));
    let slot = Box::new(RustSlotObjectB1 {
        ref_count: 1,
        _pad: 0,
        impl_fn: rust_slot_impl_b1,
        callback: callback_ptr,
    });
    Box::into_raw(slot) as *mut RustSlotObject
}

/// Slot wrapper for a single value-reference signal argument (e.g.
/// `dateChanged(const QDate&)`). Hands the raw `args[1]` pointer — which points
/// at the referenced value object — to the closure, which casts it. Generic:
/// serves any future value-reference signal (QColor&, QTime&, QDateTime&, …).
#[repr(C)]
pub struct RustSlotObjectP1 {
    pub ref_count: i32,
    pub _pad: u32,
    pub impl_fn: SlotImplFn,
    pub callback: *mut Box<dyn Fn(*const c_void)>,
}

pub unsafe extern "C" fn rust_slot_impl_p1(
    which: c_int,
    this: *mut RustSlotObject,
    _receiver: *mut c_void,
    args: *mut *mut c_void,
    ret: *mut bool,
) {
    let this1 = this as *mut RustSlotObjectP1;
    match which {
        SLOT_CALL => {
            // args[1] itself IS the pointer to the referenced value object
            // (the reference is passed as a pointer). Hand it to the closure.
            let arg1 = *(args.add(1) as *const *const c_void);
            let cb = &*(*this1).callback;
            crate::panic_guard::guard(|| cb(arg1));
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

pub fn make_slot_object_p1<F: Fn(*const c_void) + 'static>(f: F) -> *mut RustSlotObject {
    let callback: Box<dyn Fn(*const c_void)> = Box::new(f);
    let callback_ptr = Box::into_raw(Box::new(callback));
    let slot = Box::new(RustSlotObjectP1 {
        ref_count: 1,
        _pad: 0,
        impl_fn: rust_slot_impl_p1,
        callback: callback_ptr,
    });
    Box::into_raw(slot) as *mut RustSlotObject
}
