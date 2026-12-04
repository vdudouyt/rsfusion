use super::object::*;
use super::slots::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;

#[repr(C, align(8))]
pub struct QDateEdit {
    _data: [u8; SIZEOF_QDATEEDIT],
}

/// QDate value type — a single qint64 Julian Day Number. Trivially copyable
/// with a trivial destructor, so under the SysV/Itanium ABI it is passed and
/// returned in a register (RAX), NOT via sret (unlike QString). Built in Rust;
/// read `.jd` directly. The ISO⇔julian conversion is done in Rust (qt5/mod.rs),
/// so no QDate constructor symbol is needed.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct QDate {
    pub jd: i64,
}

/// Connect a QDateEdit's `dateChanged(const QDate&)` signal. The closure
/// receives the Julian Day Number of the newly-selected date (read from the
/// referenced QDate via the generic P1 pointer-arg slot).
pub unsafe fn connect_date_changed<F: Fn(i64) + 'static>(edit: *mut QDateEdit, f: F) {
    let slot_obj = make_slot_object_p1(move |p: *const c_void| {
        if !p.is_null() {
            let jd = (*(p as *const QDate)).jd;
            f(jd);
        }
    });
    let signal_ptr = MemberFnPtr {
        ptr: QDateTimeEdit_dateChanged as *const () as usize,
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
    #[link_name = "_ZNK13QDateTimeEdit8sizeHintEv"]
    pub fn QDateTimeEdit_sizeHint(this: *const c_void) -> QSize;

    // ---- QDateEdit / QDateTimeEdit ----
    // QDateEdit(QWidget* parent = nullptr)
    #[link_name = "_ZN9QDateEditC1EP7QWidget"]
    pub fn QDateEdit_init(this: *mut QDateEdit, parent: *mut QWidget);

    // QDateTimeEdit::setCalendarPopup(bool)
    #[link_name = "_ZN13QDateTimeEdit16setCalendarPopupEb"]
    pub fn QDateTimeEdit_setCalendarPopup(this: *mut QDateEdit, enable: bool);

    // QDateTimeEdit::setDate(const QDate&) — pass by reference (a QDate ptr).
    #[link_name = "_ZN13QDateTimeEdit7setDateERK5QDate"]
    pub fn QDateTimeEdit_setDate(this: *mut QDateEdit, date: *const QDate);

    // QDateTimeEdit::date() const -> QDate (8-byte trivial, returned in RAX).
    #[link_name = "_ZNK13QDateTimeEdit4dateEv"]
    pub fn QDateTimeEdit_date(this: *const QDateEdit) -> QDate;

    // QDateTimeEdit::dateChanged(const QDate&) signal address — args[1] is a
    // pointer to the referenced QDate.
    #[link_name = "_ZN13QDateTimeEdit11dateChangedERK5QDate"]
    pub fn QDateTimeEdit_dateChanged(this: *mut c_void, date: *const QDate);

    // QDateTimeEdit::staticMetaObject (dateChanged is declared on QDateTimeEdit).
    #[link_name = "_ZN13QDateTimeEdit16staticMetaObjectE"]
    pub static QDateTimeEdit_staticMetaObject: QMetaObject;
}
