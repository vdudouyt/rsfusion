use super::menu::*;
use super::object::*;
use super::slots::*;
use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QLineEdit {
    _data: [u8; SIZEOF_QLINEEDIT],
}

/// Connect a QLineEdit's textChanged(const QString&) signal to a NO-ARG Rust
/// closure. The signal carries a QString argument, but the slot object is a
/// zero-arg `make_slot_object` — a slot taking fewer args than the signal is
/// valid (the slot ignores the args array). Mirrors `connect_cell_pressed`.
pub unsafe fn connect_lineedit_text_changed<F: Fn() + 'static>(edit: *mut QLineEdit, f: F) {
    let slot_obj = make_slot_object(f);
    let signal_ptr = MemberFnPtr {
        ptr: QLineEdit_textChanged as *const () as usize,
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
        &QLineEdit_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QLineEdit's returnPressed() (no-arg) signal to a Rust closure.
/// Mirrors `connect_lineedit_text_changed`, swapping the signal pointer.
pub unsafe fn connect_lineedit_return_pressed<F: Fn() + 'static>(edit: *mut QLineEdit, f: F) {
    let slot_obj = make_slot_object(f);
    let signal_ptr = MemberFnPtr {
        ptr: QLineEdit_returnPressed as *const () as usize,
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
        &QLineEdit_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}
extern "C" {

    #[link_name = "_ZNK9QLineEdit8sizeHintEv"]
    pub fn QLineEdit_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK9QLineEdit15minimumSizeHintEv"]
    pub fn QLineEdit_minimumSizeHint(this: *const c_void) -> QSize;

    // QLineEdit
    #[link_name = "_ZN9QLineEditC1EP7QWidget"]
    pub fn QLineEdit_init(this: *mut QLineEdit, parent: *mut QWidget);

    #[link_name = "_ZN9QLineEdit7setTextERK7QString"]
    pub fn QLineEdit_setText(this: *mut QLineEdit, text: *const QString);

    #[link_name = "_ZNK9QLineEdit4textEv"]
    pub fn QLineEdit_text(ret: *mut QString, this: *const QLineEdit);

    #[link_name = "_ZN9QLineEdit18setPlaceholderTextERK7QString"]
    pub fn QLineEdit_setPlaceholderText(this: *mut QLineEdit, text: *const QString);

    // QLineEdit::placeholderText() const -> QString (BY VALUE => sret, like
    // QLineEdit_text). Read-side FFI for the test driver's `.placeholder()`.
    #[link_name = "_ZNK9QLineEdit15placeholderTextEv"]
    pub fn QLineEdit_placeholderText(ret: *mut QString, this: *const QLineEdit);

    // QLineEdit::addAction(QAction* action, ActionPosition position) — places an
    // icon-bearing action inside the field. LeadingPosition = 0.
    #[link_name = "_ZN9QLineEdit9addActionEP7QActionNS_14ActionPositionE"]
    pub fn QLineEdit_addAction(this: *mut QLineEdit, action: *mut QAction, position: c_int);

    // QLineEdit::setEchoMode(EchoMode)
    // EchoMode: Normal=0, NoEcho=1, Password=2, PasswordEchoOnEdit=3
    #[link_name = "_ZN9QLineEdit11setEchoModeENS_8EchoModeE"]
    pub fn QLineEdit_setEchoMode(this: *mut QLineEdit, mode: c_int);

    // QLineEdit::selectAll() / setSelection(start, length) / deselect() — the three
    // shapes a PropKind::SelRange arrives in. Positions count UTF-16 units, as
    // everything QString measures does. None of them emits textChanged.
    #[link_name = "_ZN9QLineEdit9selectAllEv"]
    pub fn QLineEdit_selectAll(this: *mut QLineEdit);

    #[link_name = "_ZN9QLineEdit12setSelectionEii"]
    pub fn QLineEdit_setSelection(this: *mut QLineEdit, start: c_int, length: c_int);

    #[link_name = "_ZN9QLineEdit8deselectEv"]
    pub fn QLineEdit_deselect(this: *mut QLineEdit);

    // QLineEdit::textChanged(const QString&) — signal, address taken for
    // connectImpl. Fires on every edit (typed or programmatic).
    #[link_name = "_ZN9QLineEdit11textChangedERK7QString"]
    pub fn QLineEdit_textChanged(this: *mut c_void, s: *const QString);

    // QLineEdit::returnPressed() — no-arg signal, fires when Enter is pressed in
    // the (single-line) field. QPlainTextEdit has no equivalent, so wiring this
    // never touches a multiline TextArea.
    #[link_name = "_ZN9QLineEdit13returnPressedEv"]
    pub fn QLineEdit_returnPressed(this: *mut c_void);

    // QLineEdit::staticMetaObject — needed for QObject::connectImpl.
    #[link_name = "_ZN9QLineEdit16staticMetaObjectE"]
    pub static QLineEdit_staticMetaObject: QMetaObject;
}
