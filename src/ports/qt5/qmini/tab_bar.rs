use super::object::*;
use super::slots::*;
use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QTabBar {
    _data: [u8; SIZEOF_QTABBAR],
}

/// Connect a QTabBar's currentChanged(int) signal.
pub unsafe fn connect_tab_changed<F: Fn(c_int) + 'static>(tabs: *mut QTabBar, f: F) {
    let slot_obj = make_slot_object_i1(f);
    let signal_ptr = MemberFnPtr {
        ptr: QTabBar_currentChanged as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        tabs as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        tabs as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QTabBar_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}
extern "C" {

    #[link_name = "_ZNK7QTabBar8sizeHintEv"]
    pub fn QTabBar_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK7QTabBar15minimumSizeHintEv"]
    pub fn QTabBar_minimumSizeHint(this: *const c_void) -> QSize;

    // ---- QTabBar ----
    // QTabBar(QWidget* parent = nullptr)
    #[link_name = "_ZN7QTabBarC1EP7QWidget"]
    pub fn QTabBar_init(this: *mut QTabBar, parent: *mut QWidget);

    // QTabBar::addTab(const QString&) -> int
    #[link_name = "_ZN7QTabBar6addTabERK7QString"]
    pub fn QTabBar_addTab(this: *mut QTabBar, text: *const QString) -> c_int;

    // QTabBar::setCurrentIndex(int)
    #[link_name = "_ZN7QTabBar15setCurrentIndexEi"]
    pub fn QTabBar_setCurrentIndex(this: *mut QTabBar, index: c_int);

    // QTabBar::currentIndex() const
    #[link_name = "_ZNK7QTabBar12currentIndexEv"]
    pub fn QTabBar_currentIndex(this: *const QTabBar) -> c_int;

    // QTabBar::currentChanged(int) signal address
    #[link_name = "_ZN7QTabBar14currentChangedEi"]
    pub fn QTabBar_currentChanged(this: *mut c_void, index: c_int);

    // QTabBar::staticMetaObject
    #[link_name = "_ZN7QTabBar16staticMetaObjectE"]
    pub static QTabBar_staticMetaObject: QMetaObject;
}
