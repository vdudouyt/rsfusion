//! Minimal FFI surface for `QTextEdit` (rich text).

use super::object::*;
use super::slots::*;
use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;

/// Opaque QTextEdit (size probed by build.rs).
#[repr(C, align(8))]
pub struct QTextEdit {
    _data: [u8; SIZEOF_QTEXTEDIT],
}

/// Read a QTextEdit's content as HTML. `toHtml()` returns a QString by value,
/// so the Itanium sret convention applies: hidden return pointer first, then
/// `this`.
pub unsafe fn text_edit_html(edit: *const QTextEdit) -> String {
    let mut qs = std::mem::MaybeUninit::<QString>::uninit();
    QTextEdit_toHtml(qs.as_mut_ptr(), edit);
    qs.assume_init().to_string_lossy()
}

/// Connect a QTextEdit's textChanged() (no-arg) signal to a Rust closure.
/// Mirrors `connect_text_changed` for QPlainTextEdit.
pub unsafe fn connect_text_edit_text_changed<F: Fn() + 'static>(edit: *mut QTextEdit, f: F) {
    let slot_obj = make_slot_object(f);
    let signal_ptr = MemberFnPtr {
        ptr: QTextEdit_textChanged as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        edit as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        edit as *const c_void, // receiver = sender (NOT null)
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QTextEdit_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

extern "C" {

    // ---- QTextEdit ----
    // QTextEdit(QWidget* parent = nullptr)  (C1 ctor)
    #[link_name = "_ZN9QTextEditC1EP7QWidget"]
    pub fn QTextEdit_init(this: *mut QTextEdit, parent: *mut QWidget);

    // QTextEdit::setHtml(const QString&)
    #[link_name = "_ZN9QTextEdit7setHtmlERK7QString"]
    pub fn QTextEdit_setHtml(this: *mut QTextEdit, text: *const QString);

    // QTextEdit::toHtml() const -> QString (BY VALUE => sret)
    #[link_name = "_ZNK9QTextEdit6toHtmlEv"]
    pub fn QTextEdit_toHtml(ret: *mut QString, this: *const QTextEdit);

    // QTextEdit::setPlaceholderText(const QString&)
    #[link_name = "_ZN9QTextEdit18setPlaceholderTextERK7QString"]
    pub fn QTextEdit_setPlaceholderText(this: *mut QTextEdit, text: *const QString);

    // QTextEdit::textChanged() — signal, address taken for connectImpl
    #[link_name = "_ZN9QTextEdit11textChangedEv"]
    pub fn QTextEdit_textChanged(this: *mut c_void);

    // QTextEdit::staticMetaObject
    #[link_name = "_ZN9QTextEdit16staticMetaObjectE"]
    pub static QTextEdit_staticMetaObject: QMetaObject;
}
