use super::object::*;
use super::slots::*;
use super::types::*;
use std::ffi::c_void;
use std::os::raw::c_int;

/// QHeaderView is opaque (we only take a pointer from horizontalHeader()).
#[repr(C)]
pub struct QHeaderView {
    _private: [u8; 0],
}

/// Connect a QHeaderView's sectionClicked(int) signal.
pub unsafe fn connect_section_clicked<F: Fn(c_int) + 'static>(header: *mut QHeaderView, f: F) {
    let slot_obj = make_slot_object_i1(f);
    let signal_ptr = MemberFnPtr {
        ptr: QHeaderView_sectionClicked as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        header as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        header as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QHeaderView_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}
extern "C" {

    // QHeaderView::setSectionsClickable(bool)
    #[link_name = "_ZN11QHeaderView20setSectionsClickableEb"]
    pub fn QHeaderView_setSectionsClickable(this: *mut QHeaderView, clickable: bool);

    // QHeaderView::setStretchLastSection(bool) — stretch last column to fill space
    #[link_name = "_ZN11QHeaderView21setStretchLastSectionEb"]
    pub fn QHeaderView_setStretchLastSection(this: *mut QHeaderView, stretch: bool);

    // QHeaderView::setDefaultSectionSize(int) — the row height for a vertical
    // header, which is how QTableView sizes its rows.
    #[link_name = "_ZN11QHeaderView21setDefaultSectionSizeEi"]
    pub fn QHeaderView_setDefaultSectionSize(this: *mut QHeaderView, size: c_int);

    // QHeaderView::setMinimumSectionSize(int) — the style's default minimum
    // (often 20+) otherwise clamps a requested 18px row up to 19.
    #[link_name = "_ZN11QHeaderView21setMinimumSectionSizeEi"]
    pub fn QHeaderView_setMinimumSectionSize(this: *mut QHeaderView, size: c_int);

    // QHeaderView::setSortIndicatorShown(bool)
    #[link_name = "_ZN11QHeaderView21setSortIndicatorShownEb"]
    pub fn QHeaderView_setSortIndicatorShown(this: *mut QHeaderView, shown: bool);

    // QHeaderView::setSortIndicator(int logicalIndex, Qt::SortOrder)
    #[link_name = "_ZN11QHeaderView16setSortIndicatorEiN2Qt9SortOrderE"]
    pub fn QHeaderView_setSortIndicator(this: *mut QHeaderView, index: c_int, order: c_int);

    // QHeaderView::sectionClicked(int) signal address
    #[link_name = "_ZN11QHeaderView14sectionClickedEi"]
    pub fn QHeaderView_sectionClicked(this: *mut c_void, index: c_int);

    // QHeaderView::staticMetaObject
    #[link_name = "_ZN11QHeaderView16staticMetaObjectE"]
    pub static QHeaderView_staticMetaObject: QMetaObject;
}
