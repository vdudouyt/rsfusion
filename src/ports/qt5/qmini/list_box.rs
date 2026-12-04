use super::object::*;
use super::slots::*;
use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QListWidget {
    _data: [u8; SIZEOF_QLISTWIDGET],
}

/// Opaque: we only ever hold a pointer returned by `takeItem` and delete it.
#[repr(C)]
pub struct QListWidgetItem {
    _private: [u8; 0],
}

/// Connect a QListWidget's currentRowChanged(int) signal. Reuses the shared
/// `RustSlotObjectI1` / `make_slot_object_i1` (int arg) slot arity.
pub unsafe fn connect_list_row_changed<F: Fn(c_int) + 'static>(list: *mut QListWidget, f: F) {
    let slot_obj = make_slot_object_i1(f);
    let signal_ptr = MemberFnPtr {
        ptr: QListWidget_currentRowChanged as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        list as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        list as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QListWidget_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}
extern "C" {

    // ---- QListWidget ----
    // QListWidget(QWidget* parent = nullptr) (C1)
    #[link_name = "_ZN11QListWidgetC1EP7QWidget"]
    pub fn QListWidget_init(this: *mut QListWidget, parent: *mut QWidget);

    // QListWidget::insertItem(int row, const QString& label)
    #[link_name = "_ZN11QListWidget10insertItemEiRK7QString"]
    pub fn QListWidget_insertItem(this: *mut QListWidget, row: c_int, label: *const QString);

    // QListWidget::takeItem(int row) -> QListWidgetItem*
    #[link_name = "_ZN11QListWidget8takeItemEi"]
    pub fn QListWidget_takeItem(this: *mut QListWidget, row: c_int) -> *mut QListWidgetItem;

    // QListWidget::setCurrentRow(int) — 13-char name length
    #[link_name = "_ZN11QListWidget13setCurrentRowEi"]
    pub fn QListWidget_setCurrentRow(this: *mut QListWidget, row: c_int);

    // QListWidget::currentRow() const -> int
    #[link_name = "_ZNK11QListWidget10currentRowEv"]
    pub fn QListWidget_currentRow(this: *const QListWidget) -> c_int;

    // QListWidget::clear()
    #[link_name = "_ZN11QListWidget5clearEv"]
    pub fn QListWidget_clear(this: *mut QListWidget);

    // QListWidget::currentRowChanged(int) signal address
    #[link_name = "_ZN11QListWidget17currentRowChangedEi"]
    pub fn QListWidget_currentRowChanged(this: *mut c_void, row: c_int);

    // QListWidget::staticMetaObject
    #[link_name = "_ZN11QListWidget16staticMetaObjectE"]
    pub static QListWidget_staticMetaObject: QMetaObject;

    // ~QListWidgetItem() — D0 deleting destructor (= `delete item`). Only ever
    // called on a pointer returned by takeItem (ownership transferred), once.
    #[link_name = "_ZN15QListWidgetItemD0Ev"]
    pub fn QListWidgetItem_delete(this: *mut QListWidgetItem);
}
