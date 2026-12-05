//! Minimal FFI surface for `QTimeEdit`.
//!
//! `QTime` is a single 4-byte `mds` (milliseconds since midnight), trivially
//! copyable, so it is passed by reference to Qt and built/parsed on the Rust
//! side. No `QTime` constructor symbols are needed.

use super::object::*;
use super::slots::*;
use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;

#[repr(C, align(8))]
pub struct QTimeEdit {
    _data: [u8; SIZEOF_QTIMEEDIT],
}

/// QTime value type — a single `int` of milliseconds since midnight.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct QTime {
    pub mds: i32,
}

/// Parse a `"HH:mm"` or `"HH:mm:ss"` string into a `QTime`. Returns `None`
/// for anything malformed or out of range (hours 0–23, minutes/seconds 0–59).
pub fn parse_time(text: &str) -> Option<QTime> {
    let mut parts = text.trim().split(':');
    let h: i32 = parts.next()?.trim().parse().ok()?;
    let m: i32 = parts.next()?.trim().parse().ok()?;
    let s: i32 = match parts.next() {
        Some(sec) => sec.trim().parse().ok()?,
        None => 0,
    };
    if parts.next().is_some() {
        return None;
    }
    if !(0..24).contains(&h) || !(0..60).contains(&m) || !(0..60).contains(&s) {
        return None;
    }
    Some(QTime {
        mds: h * 3_600_000 + m * 60_000 + s * 1_000,
    })
}

/// Render a `QTime` as `"HH:mm:ss"` in Rust. A null/invalid time (mds < 0)
/// renders as midnight rather than wrapping around.
pub fn format_time(time: QTime) -> String {
    if time.mds < 0 {
        return "00:00:00".to_string();
    }
    let mds = time.mds % 86_400_000;
    let h = mds / 3_600_000;
    let m = (mds / 60_000) % 60;
    let s = (mds / 1_000) % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

/// Connect a QTimeEdit's `timeChanged(const QTime&)` signal. The closure
/// receives the `mds` read from the referenced QTime via the generic P1 slot.
pub unsafe fn connect_time_changed<F: Fn(i32) + 'static>(edit: *mut QTimeEdit, f: F) {
    let slot_obj = make_slot_object_p1(move |p: *const c_void| {
        if !p.is_null() {
            let mds = (*(p as *const QTime)).mds;
            f(mds);
        }
    });
    let signal_ptr = MemberFnPtr {
        ptr: QDateTimeEdit_timeChanged as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        edit as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        edit as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QDateTimeEdit_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

extern "C" {
    // ---- QTimeEdit ----
    // QTimeEdit(QWidget* parent = nullptr) (C1)
    #[link_name = "_ZN9QTimeEditC1EP7QWidget"]
    pub fn QTimeEdit_init(this: *mut QTimeEdit, parent: *mut QWidget);

    // QDateTimeEdit::setDisplayFormat(const QString&)
    #[link_name = "_ZN13QDateTimeEdit16setDisplayFormatERK7QString"]
    pub fn QDateTimeEdit_setDisplayFormat(this: *mut QTimeEdit, format: *const QString);

    // QDateTimeEdit::setTime(const QTime&) — pass by reference (a QTime ptr).
    #[link_name = "_ZN13QDateTimeEdit7setTimeERK5QTime"]
    pub fn QDateTimeEdit_setTime(this: *mut QTimeEdit, time: *const QTime);

    // QDateTimeEdit::time() const -> QTime (4-byte trivial, returned in EAX).
    #[link_name = "_ZNK13QDateTimeEdit4timeEv"]
    pub fn QDateTimeEdit_time(this: *const QTimeEdit) -> QTime;

    // QDateTimeEdit::timeChanged(const QTime&) signal address — args[1] is a
    // pointer to the referenced QTime.
    #[link_name = "_ZN13QDateTimeEdit11timeChangedERK5QTime"]
    pub fn QDateTimeEdit_timeChanged(this: *mut c_void, time: *const QTime);

    // QDateTimeEdit::staticMetaObject (timeChanged is declared on QDateTimeEdit).
    // Kept private: `date_edit` already re-exports this symbol under the same
    // name, and a second public re-export would be an ambiguous glob.
    #[link_name = "_ZN13QDateTimeEdit16staticMetaObjectE"]
    static QDateTimeEdit_staticMetaObject: QMetaObject;
}
