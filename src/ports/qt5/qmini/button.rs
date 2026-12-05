use super::image::*;
use super::object::*;
use super::slots::*;
use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;

#[repr(C, align(8))]
pub struct QPushButton {
    _data: [u8; SIZEOF_QPUSHBUTTON],
}

/// Connect a QPushButton's clicked(bool) signal to a Rust closure.
pub unsafe fn connect_clicked<F: Fn() + 'static>(button: *mut QPushButton, f: F) {
    let slot_obj = make_slot_object(f);

    // Build a member function pointer for QAbstractButton::clicked(bool)
    // In the GNU ABI, a pointer-to-member-function is { ptr, adj }.
    let signal_ptr = MemberFnPtr {
        ptr: QAbstractButton_clicked as *const () as usize,
        adj: 0,
    };

    // QMetaObject::Connection is returned via sret. We provide scratch space
    // and destroy it afterwards to release its internal refcount.
    let mut connection_storage = [0u8; 24]; // QMetaObject::Connection is typically 3 pointers

    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void, // sret
        button as *const c_void,                        // sender
        &signal_ptr as *const MemberFnPtr as *const *mut c_void, // &signal
        button as *const c_void,                        // context/receiver = sender
        std::ptr::null(),                               // slotPtr = nullptr (functor)
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(), // types
        &QAbstractButton_staticMetaObject,
    );

    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}
extern "C" {

    // ---- Per-class size hints ----
    // sizeHint()/minimumSizeHint() are virtual, and only the classes that
    // actually override them export a symbol; each widget kind is therefore
    // routed to its nearest overriding ancestor (a QTableWidget's hint comes
    // from QAbstractScrollArea, which is where the override lives). Binding the
    // QWidget base for everything would return QWidget's own hint — invalid for
    // a widget with no layout — instead of the class's real one.
    #[link_name = "_ZNK11QPushButton8sizeHintEv"]
    pub fn QPushButton_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK11QPushButton15minimumSizeHintEv"]
    pub fn QPushButton_minimumSizeHint(this: *const c_void) -> QSize;

    // QPushButton
    #[link_name = "_ZN11QPushButtonC1ERK7QStringP7QWidget"]
    pub fn QPushButton_init(this: *mut QPushButton, text: *const QString, parent: *mut QWidget);

    #[link_name = "_ZN11QPushButtonD1Ev"]
    pub fn QPushButton_destroy(this: *mut QPushButton);

    /// QPushButton::setDefault(bool) — inside a QDialog this is the button
    /// Enter/Return activates.
    #[link_name = "_ZN11QPushButton10setDefaultEb"]
    pub fn QPushButton_setDefault(this: *mut QPushButton, on: bool);

    /// QPushButton::setFlat(bool) — frameless until hovered.
    #[link_name = "_ZN11QPushButton7setFlatEb"]
    pub fn QPushButton_setFlat(this: *mut QPushButton, flat: bool);

    /// QAbstractButton::setDown(bool) — show the pressed state without a click.
    #[link_name = "_ZN15QAbstractButton7setDownEb"]
    pub fn QAbstractButton_setDown(this: *mut c_void, down: bool);

    /// QAbstractButton::setIconSize(const QSize&).
    #[link_name = "_ZN15QAbstractButton11setIconSizeERK5QSize"]
    pub fn QAbstractButton_setIconSize(this: *mut c_void, size: *const QSize);

    // QAbstractButton::click() — programmatically click a button: performs the
    // press+release and emits clicked(), which is what a Button's onclick is
    // connected to. Used to fire a dialog's default button on Enter.
    #[link_name = "_ZN15QAbstractButton5clickEv"]
    pub fn QAbstractButton_click(this: *mut c_void);

    // QAbstractButton::clicked signal (we need its address)
    #[link_name = "_ZN15QAbstractButton7clickedEb"]
    pub fn QAbstractButton_clicked(this: *mut c_void, checked: bool);

    // QAbstractButton::staticMetaObject
    #[link_name = "_ZN15QAbstractButton16staticMetaObjectE"]
    pub static QAbstractButton_staticMetaObject: QMetaObject;

    // QAbstractButton::setText(const QString&)
    #[link_name = "_ZN15QAbstractButton7setTextERK7QString"]
    pub fn QAbstractButton_setText(this: *mut QPushButton, text: *const QString);

    // QAbstractButton::setChecked(bool)
    #[link_name = "_ZN15QAbstractButton10setCheckedEb"]
    pub fn QAbstractButton_setChecked(this: *mut c_void, checked: bool);

    // QAbstractButton::isChecked() const
    #[link_name = "_ZNK15QAbstractButton9isCheckedEv"]
    pub fn QAbstractButton_isChecked(this: *const c_void) -> bool;

    // QAbstractButton::toggled(bool) signal address
    // (QAbstractButton_staticMetaObject is declared with the QPushButton
    // bindings above.)
    #[link_name = "_ZN15QAbstractButton7toggledEb"]
    pub fn QAbstractButton_toggled(this: *mut c_void, checked: bool);

    // QAbstractButton::setAutoExclusive(bool) — disable native grouping so
    // exclusivity stays purely model-driven (all radios share one parent window).
    #[link_name = "_ZN15QAbstractButton16setAutoExclusiveEb"]
    pub fn QAbstractButton_setAutoExclusive(this: *mut c_void, exclusive: bool);

    // QAbstractButton::setIcon(const QIcon&)
    #[link_name = "_ZN15QAbstractButton7setIconERK5QIcon"]
    pub fn QAbstractButton_setIcon(this: *mut QPushButton, icon: *const QIcon);
}
