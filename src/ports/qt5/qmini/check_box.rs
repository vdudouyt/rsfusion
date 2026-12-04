use super::button::*;
use super::object::*;
use super::slots::*;
use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;

#[repr(C, align(8))]
pub struct QCheckBox {
    _data: [u8; SIZEOF_QCHECKBOX],
}

/// Connect a QCheckBox's toggled(bool) signal.
pub unsafe fn connect_toggled<F: Fn(bool) + 'static>(check: *mut QCheckBox, f: F) {
    let slot_obj = make_slot_object_b1(f);
    let signal_ptr = MemberFnPtr {
        ptr: QAbstractButton_toggled as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        check as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        check as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QAbstractButton_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}
extern "C" {

    #[link_name = "_ZNK9QCheckBox8sizeHintEv"]
    pub fn QCheckBox_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK9QCheckBox15minimumSizeHintEv"]
    pub fn QCheckBox_minimumSizeHint(this: *const c_void) -> QSize;

    // ---- QCheckBox ----
    // QCheckBox(const QString& text, QWidget* parent)
    #[link_name = "_ZN9QCheckBoxC1ERK7QStringP7QWidget"]
    pub fn QCheckBox_init(this: *mut QCheckBox, text: *const QString, parent: *mut QWidget);
}
