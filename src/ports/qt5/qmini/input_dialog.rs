//! `QInputDialog` / `QStringList` FFI surface.
//!
//! The static helpers (`getText`, `getInt`, `getDouble`) are declared here,
//! along with enough of `QStringList` to drive the item dialog through an
//! instance. `QStringList` is just `QList<QString>`, whose only exported
//! operations are the raw `QListData` ones, so the wrapper below mirrors
//! `QList<T>`'s layout and ownership rules.

use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QInputDialog {
    _data: [u8; SIZEOF_QINPUTDIALOG],
}

/// Header of a `QListData` allocation: `DataHeaderSize` bytes, followed by the
/// pointer array. Kept private; callers only see [`QStringList`].
#[repr(C)]
struct QListDataHeader {
    ref_count: c_int,
    alloc: c_int,
    begin: c_int,
    end: c_int,
}

/// `QStringList`, i.e. `QList<QString>`: a single pointer to the shared data.
#[repr(C)]
pub struct QStringList {
    d: *mut c_void,
}

impl QStringList {
    /// An empty list backed by `QListData::shared_null`, like `QList()`.
    pub fn new() -> Self {
        Self { d: shared_null() }
    }

    /// An owned, empty list preallocated for `capacity` entries.
    pub fn with_capacity(capacity: usize) -> Self {
        let mut list = Self::new();
        unsafe {
            QListData_detach(
                &mut list as *mut QStringList as *mut c_void,
                capacity.min(c_int::MAX as usize) as c_int,
            );
        }
        list
    }

    /// Append `text`, moving the string into the list.
    ///
    /// `QList<T>` stores pointer-sized `T`s *inline* in its `void*` slots; it
    /// does not heap-allocate each element. `QListData::append` hands back the
    /// raw slot, so the QString is placed directly into it.
    pub fn push(&mut self, text: QString) {
        unsafe {
            let slot = QListData_append(self as *mut QStringList as *mut c_void, 1);
            std::ptr::write(slot as *mut QString, text);
        }
    }
}

impl Default for QStringList {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for QStringList {
    fn drop(&mut self) {
        unsafe {
            if self.d.is_null() {
                return;
            }
            let header = self.d as *mut QListDataHeader;
            let refs = (*header).ref_count;
            // -1 is `QListData::shared_null`, which is never freed.
            if refs == -1 {
                return;
            }
            (*header).ref_count = refs - 1;
            if refs > 1 {
                return;
            }

            // Last owner: destroy the inline QStrings and then release the
            // list data itself.
            let array = (self.d as *mut u8).add(std::mem::size_of::<QListDataHeader>());
            for i in (*header).begin..(*header).end {
                let slot =
                    array.add(i as usize * std::mem::size_of::<*mut c_void>()) as *mut QString;
                std::ptr::drop_in_place(slot);
            }
            QListData_dispose(self.d);
        }
    }
}

fn shared_null() -> *mut c_void {
    unsafe { &QLISTDATA_SHARED_NULL as *const QListDataHeader as *mut c_void }
}

extern "C" {
    // --- QListData (the engine behind QStringList) ---

    #[link_name = "_ZN9QListData11shared_nullE"]
    static QLISTDATA_SHARED_NULL: QListDataHeader;

    // QListData::detach(int alloc) — allocates owned data (begin/end preserved).
    #[link_name = "_ZN9QListData6detachEi"]
    pub fn QListData_detach(this: *mut c_void, alloc: c_int) -> *mut c_void;

    // QListData::append(int n) -> void** — slot for the new element(s).
    #[link_name = "_ZN9QListData6appendEi"]
    pub fn QListData_append(this: *mut c_void, n: c_int) -> *mut *mut c_void;

    // QListData::dispose(Data*) — frees the allocation.
    #[link_name = "_ZN9QListData7disposeEPNS_4DataE"]
    pub fn QListData_dispose(data: *mut c_void);

    // --- QInputDialog static helpers ---

    // static QString QInputDialog::getText(QWidget*, const QString&,
    //     const QString&, QLineEdit::EchoMode, const QString&, bool*,
    //     Qt::WindowFlags, Qt::InputMethodHints)
    #[link_name = "_ZN12QInputDialog7getTextEP7QWidgetRK7QStringS4_N9QLineEdit8EchoModeES4_Pb6QFlagsIN2Qt10WindowTypeEES8_INS9_15InputMethodHintEE"]
    pub fn QInputDialog_getText(
        ret: *mut QString,
        parent: *mut QWidget,
        title: *const QString,
        label: *const QString,
        echo_mode: c_int,
        text: *const QString,
        ok: *mut u8,
        flags: WindowFlags,
        hints: c_int,
    );

    // static int QInputDialog::getInt(QWidget*, const QString&, const QString&,
    //     int, int, int, int, bool*, Qt::WindowFlags)
    #[link_name = "_ZN12QInputDialog6getIntEP7QWidgetRK7QStringS4_iiiiPb6QFlagsIN2Qt10WindowTypeEE"]
    pub fn QInputDialog_getInt(
        parent: *mut QWidget,
        title: *const QString,
        label: *const QString,
        value: c_int,
        min: c_int,
        max: c_int,
        step: c_int,
        ok: *mut u8,
        flags: WindowFlags,
    ) -> c_int;

    // static double QInputDialog::getDouble(QWidget*, const QString&,
    //     const QString&, double, double, double, int, bool*, Qt::WindowFlags,
    //     double step)
    #[link_name = "_ZN12QInputDialog9getDoubleEP7QWidgetRK7QStringS4_dddiPb6QFlagsIN2Qt10WindowTypeEEd"]
    pub fn QInputDialog_getDouble(
        parent: *mut QWidget,
        title: *const QString,
        label: *const QString,
        value: f64,
        min: f64,
        max: f64,
        decimals: c_int,
        ok: *mut u8,
        flags: WindowFlags,
        step: f64,
    ) -> f64;

    // --- QInputDialog instance (used for the combo-box list mode) ---

    #[link_name = "_ZN12QInputDialogC1EP7QWidget6QFlagsIN2Qt10WindowTypeEE"]
    pub fn QInputDialog_init(this: *mut QInputDialog, parent: *mut QWidget, flags: WindowFlags);

    #[link_name = "_ZN12QInputDialog12setLabelTextERK7QString"]
    pub fn QInputDialog_setLabelText(this: *mut QInputDialog, text: *const QString);

    #[link_name = "_ZN12QInputDialog16setComboBoxItemsERK11QStringList"]
    pub fn QInputDialog_setComboBoxItems(this: *mut QInputDialog, items: *const QStringList);

    #[link_name = "_ZN12QInputDialog19setComboBoxEditableEb"]
    pub fn QInputDialog_setComboBoxEditable(this: *mut QInputDialog, editable: bool);

    #[link_name = "_ZN12QInputDialog12setTextValueERK7QString"]
    pub fn QInputDialog_setTextValue(this: *mut QInputDialog, text: *const QString);

    // QString QInputDialog::textValue() const — returned by value (sret).
    #[link_name = "_ZNK12QInputDialog9textValueEv"]
    pub fn QInputDialog_textValue(ret: *mut QString, this: *const QInputDialog);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_qstring_list_owns_and_drops_its_items() {
        // No QApplication is needed for QListData/QString; this exercises the
        // inline-element construction and the refcounted teardown.
        let mut list = QStringList::with_capacity(2);
        list.push(QString::from_str("one"));
        list.push(QString::from_str("two"));
        drop(list);
    }
}
