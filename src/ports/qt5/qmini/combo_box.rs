use super::object::*;
use super::slots::*;
use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QComboBox {
    _data: [u8; SIZEOF_QCOMBOBOX],
}

/// Connect a QComboBox's currentIndexChanged(int) signal.
pub unsafe fn connect_combo_index_changed<F: Fn(c_int) + 'static>(combo: *mut QComboBox, f: F) {
    let slot_obj = make_slot_object_i1(f);
    let signal_ptr = MemberFnPtr {
        ptr: QComboBox_currentIndexChanged as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        combo as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        combo as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QComboBox_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}
extern "C" {

    #[link_name = "_ZNK9QComboBox8sizeHintEv"]
    pub fn QComboBox_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK9QComboBox15minimumSizeHintEv"]
    pub fn QComboBox_minimumSizeHint(this: *const c_void) -> QSize;

    // QComboBox::currentIndex() const
    #[link_name = "_ZNK9QComboBox12currentIndexEv"]
    pub fn QComboBox_currentIndex(this: *mut QComboBox) -> c_int;

    // ---- QComboBox ----
    // QComboBox(QWidget* parent = nullptr)
    #[link_name = "_ZN9QComboBoxC1EP7QWidget"]
    pub fn QComboBox_init(this: *mut QComboBox, parent: *mut QWidget);

    // QComboBox::~QComboBox()
    #[link_name = "_ZN9QComboBoxD1Ev"]
    pub fn QComboBox_destroy(this: *mut QComboBox);

    // QComboBox::insertItem(int index, const QIcon&, const QString&, const QVariant&)
    // We pass zeroed 8-byte QIcon and 16-byte QVariant for default-constructed values.
    #[link_name = "_ZN9QComboBox10insertItemEiRK5QIconRK7QStringRK8QVariant"]
    pub fn QComboBox_insertItem(
        this: *mut QComboBox,
        index: c_int,
        icon: *const u8,
        text: *const QString,
        variant: *const u8,
    );

    // QComboBox::count() const
    #[link_name = "_ZNK9QComboBox5countEv"]
    pub fn QComboBox_count(this: *const QComboBox) -> c_int;

    // QComboBox::setCurrentIndex(int)
    #[link_name = "_ZN9QComboBox15setCurrentIndexEi"]
    pub fn QComboBox_setCurrentIndex(this: *mut QComboBox, index: c_int);

    // QComboBox::setCurrentText(const QString&)
    #[link_name = "_ZN9QComboBox14setCurrentTextERK7QString"]
    pub fn QComboBox_setCurrentText(this: *mut QComboBox, text: *const QString);

    // QComboBox::currentIndexChanged(int) signal address
    #[link_name = "_ZN9QComboBox19currentIndexChangedEi"]
    pub fn QComboBox_currentIndexChanged(this: *mut c_void, index: c_int);

    // QComboBox::staticMetaObject
    #[link_name = "_ZN9QComboBox16staticMetaObjectE"]
    pub static QComboBox_staticMetaObject: QMetaObject;
}
