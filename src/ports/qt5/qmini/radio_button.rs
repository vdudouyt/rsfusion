use super::button::*;
use super::object::*;
use super::slots::*;
use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;

// QRadioButton is a bare QAbstractButton subclass with no extra data members,
// so its layout is identical to QCheckBox (both verified == 48 bytes). Reuse
// SIZEOF_QCHECKBOX rather than adding a separate build.rs size probe.
#[repr(C, align(8))]
pub struct QRadioButton {
    _data: [u8; SIZEOF_QCHECKBOX],
}

/// Connect a QRadioButton's clicked(bool) signal to a 0-arg Rust closure.
/// Uses `clicked` (not `toggled`): with autoExclusive(false) a radio behaves
/// like a checkbox, so `toggled` would fire on re-click-toggle-off; `clicked`
/// + an unconditional `scalar.set(value)` + writeback re-asserting checked=true
/// gives correct radio semantics on re-click. The ignored `bool` arg is fine —
/// Qt permits a slot with fewer params (same trick as `connect_clicked`).
pub unsafe fn connect_radio_clicked<F: Fn() + 'static>(radio: *mut QRadioButton, f: F) {
    let slot_obj = make_slot_object(f);
    let signal_ptr = MemberFnPtr {
        ptr: QAbstractButton_clicked as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void, // sret
        radio as *const c_void,                         // sender
        &signal_ptr as *const MemberFnPtr as *const *mut c_void, // &signal
        radio as *const c_void,                         // receiver = sender
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QAbstractButton_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}
extern "C" {

    #[link_name = "_ZNK12QRadioButton8sizeHintEv"]
    pub fn QRadioButton_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK12QRadioButton15minimumSizeHintEv"]
    pub fn QRadioButton_minimumSizeHint(this: *const c_void) -> QSize;

    // ---- QRadioButton ----
    // QRadioButton(const QString& text, QWidget* parent)
    #[link_name = "_ZN12QRadioButtonC1ERK7QStringP7QWidget"]
    pub fn QRadioButton_init(this: *mut QRadioButton, text: *const QString, parent: *mut QWidget);
}
