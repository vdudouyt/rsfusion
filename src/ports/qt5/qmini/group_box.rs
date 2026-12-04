use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;

// QGroupBox : public QWidget holds only the shared d-pointer, so its size
// equals QWidget's (48 on this box). Reuse SIZEOF_QWIDGET rather than add a
// dedicated probe (both verified 48).
#[repr(C, align(8))]
pub struct QGroupBox {
    _data: [u8; SIZEOF_QWIDGET],
}
extern "C" {

    #[link_name = "_ZNK9QGroupBox15minimumSizeHintEv"]
    pub fn QGroupBox_minimumSizeHint(this: *const c_void) -> QSize;

    // ---- QGroupBox (titled frame) ----
    // QGroupBox(QWidget* parent = nullptr)
    #[link_name = "_ZN9QGroupBoxC1EP7QWidget"]
    pub fn QGroupBox_init(this: *mut QGroupBox, parent: *mut QWidget);

    // QGroupBox::setTitle(const QString&)
    #[link_name = "_ZN9QGroupBox8setTitleERK7QString"]
    pub fn QGroupBox_setTitle(this: *mut QGroupBox, title: *const QString);
}
