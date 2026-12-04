use super::object::*;
use super::slots::*;
use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;
use std::os::raw::{c_char, c_int};

#[repr(C, align(8))]
pub struct QShortcut {
    _data: [u8; SIZEOF_QSHORTCUT],
}

#[repr(C, align(8))]
pub struct QKeySequence {
    _data: [u8; SIZEOF_QKEYSEQUENCE],
}

/// Connect a QShortcut's activated() signal to a Rust closure.
pub unsafe fn connect_shortcut_activated<F: Fn() + 'static>(shortcut: *mut QShortcut, f: F) {
    let slot_obj = make_slot_object(f);
    let signal_ptr = MemberFnPtr {
        ptr: QShortcut_activated as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        shortcut as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        shortcut as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QShortcut_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}
extern "C" {

    // ---- QShortcut / QKeySequence ----
    #[link_name = "_ZN12QKeySequenceC1ERK7QStringNS_14SequenceFormatE"]
    pub fn QKeySequence_initFromString(
        this: *mut QKeySequence,
        text: *const QString,
        format: c_int,
    );

    /// QKeySequence(int k1, int k2, int k3, int k4) — each int is a Qt::Key
    /// OR'd with modifier flags. Zeros for unused slots.
    #[link_name = "_ZN12QKeySequenceC1Eiiii"]
    pub fn QKeySequence_initFromInts(
        this: *mut QKeySequence,
        k1: c_int,
        k2: c_int,
        k3: c_int,
        k4: c_int,
    );

    #[link_name = "_ZN12QKeySequenceD1Ev"]
    pub fn QKeySequence_destroy(this: *mut QKeySequence);

    /// QShortcut(const QKeySequence&, QWidget* parent, const char*, const char*, Qt::ShortcutContext)
    #[link_name = "_ZN9QShortcutC1ERK12QKeySequenceP7QWidgetPKcS6_N2Qt15ShortcutContextE"]
    pub fn QShortcut_init(
        this: *mut QShortcut,
        seq: *const QKeySequence,
        parent: *mut QWidget,
        member1: *const c_char,
        member2: *const c_char,
        context: c_int,
    );

    #[link_name = "_ZN9QShortcutD1Ev"]
    pub fn QShortcut_destroy(this: *mut QShortcut);

    /// QShortcut::activated() signal address
    #[link_name = "_ZN9QShortcut9activatedEv"]
    pub fn QShortcut_activated(this: *mut c_void);

    /// QShortcut::staticMetaObject
    #[link_name = "_ZN9QShortcut16staticMetaObjectE"]
    pub static QShortcut_staticMetaObject: QMetaObject;
}
