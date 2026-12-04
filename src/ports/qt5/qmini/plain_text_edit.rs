use super::object::*;
use super::slots::*;
use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;

/// Opaque QPlainTextEdit (size probed by build.rs, == 48, same as QLineEdit).
#[repr(C, align(8))]
pub struct QPlainTextEdit {
    _data: [u8; SIZEOF_QPLAINTEXTEDIT],
}

/// Opaque QTextDocument — we only ever hold a `*mut` to it (owned by the edit).
#[repr(C)]
pub struct QTextDocument {
    _opaque: [u8; 0],
}

/// Read a QPlainTextEdit's plain text into a Rust String. `toPlainText()` is
/// inline in the header (no exported symbol) so we go through
/// `document()->toPlainText()`, whose QString return uses the Itanium sret
/// convention. Qt normalizes line endings to `\n`.
pub unsafe fn plain_text_edit_text(edit: *const QPlainTextEdit) -> String {
    let doc = QPlainTextEdit_document(edit);
    let mut qs = std::mem::MaybeUninit::<QString>::uninit();
    QTextDocument_toPlainText(qs.as_mut_ptr(), doc);
    qs.assume_init().to_string_lossy()
}

/// Connect a QPlainTextEdit's textChanged() (no-arg) signal to a Rust closure.
/// Reuses the existing no-arg `make_slot_object` (same as
/// `connect_selection_changed`); no new slot arity is introduced.
pub unsafe fn connect_text_changed<F: Fn() + 'static>(edit: *mut QPlainTextEdit, f: F) {
    let slot_obj = make_slot_object(f);
    let signal_ptr = MemberFnPtr {
        ptr: QPlainTextEdit_textChanged as *const () as usize,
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
        &QPlainTextEdit_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}
extern "C" {

    // ---- QPlainTextEdit ----
    // QPlainTextEdit(QWidget* parent = nullptr)  (C1 ctor)
    #[link_name = "_ZN14QPlainTextEditC1EP7QWidget"]
    pub fn QPlainTextEdit_init(this: *mut QPlainTextEdit, parent: *mut QWidget);

    // QPlainTextEdit::setPlainText(const QString&)
    #[link_name = "_ZN14QPlainTextEdit12setPlainTextERK7QString"]
    pub fn QPlainTextEdit_setPlainText(this: *mut QPlainTextEdit, text: *const QString);

    // QPlainTextEdit::document() const -> QTextDocument*
    #[link_name = "_ZNK14QPlainTextEdit8documentEv"]
    pub fn QPlainTextEdit_document(this: *const QPlainTextEdit) -> *mut QTextDocument;

    // QPlainTextEdit::setPlaceholderText(const QString&)
    #[link_name = "_ZN14QPlainTextEdit18setPlaceholderTextERK7QString"]
    pub fn QPlainTextEdit_setPlaceholderText(this: *mut QPlainTextEdit, text: *const QString);

    // QPlainTextEdit::textChanged() — signal, address taken for connectImpl
    #[link_name = "_ZN14QPlainTextEdit11textChangedEv"]
    pub fn QPlainTextEdit_textChanged(this: *mut c_void);

    // QPlainTextEdit::staticMetaObject
    #[link_name = "_ZN14QPlainTextEdit16staticMetaObjectE"]
    pub static QPlainTextEdit_staticMetaObject: QMetaObject;

    // QTextDocument::toPlainText() const -> QString (BY VALUE => sret; in libQt5Gui)
    #[link_name = "_ZNK13QTextDocument11toPlainTextEv"]
    pub fn QTextDocument_toPlainText(ret: *mut QString, this: *const QTextDocument);
}
