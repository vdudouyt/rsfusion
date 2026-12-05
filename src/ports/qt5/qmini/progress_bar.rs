use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QProgressBar {
    _data: [u8; SIZEOF_QPROGRESSBAR],
}
extern "C" {

    #[link_name = "_ZNK12QProgressBar8sizeHintEv"]
    pub fn QProgressBar_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK12QProgressBar15minimumSizeHintEv"]
    pub fn QProgressBar_minimumSizeHint(this: *const c_void) -> QSize;

    // (QAbstractButton_setChecked / _isChecked / _clicked / _staticMetaObject
    // are declared with the QCheckBox / QPushButton bindings above and reused.)

    // ---- QProgressBar ----
    // QProgressBar(QWidget* parent = nullptr)
    #[link_name = "_ZN12QProgressBarC1EP7QWidget"]
    pub fn QProgressBar_init(this: *mut QProgressBar, parent: *mut QWidget);

    // QProgressBar::setRange(int, int)
    #[link_name = "_ZN12QProgressBar8setRangeEii"]
    pub fn QProgressBar_setRange(this: *mut QProgressBar, min: c_int, max: c_int);

    // QProgressBar::setValue(int)
    #[link_name = "_ZN12QProgressBar8setValueEi"]
    pub fn QProgressBar_setValue(this: *mut QProgressBar, value: c_int);

    // QProgressBar::setFormat(const QString&) — the text drawn inside the bar.
    #[link_name = "_ZN12QProgressBar9setFormatERK7QString"]
    pub fn QProgressBar_setFormat(this: *mut QProgressBar, format: *const QString);

    // QProgressBar::setTextVisible(bool)
    #[link_name = "_ZN12QProgressBar14setTextVisibleEb"]
    pub fn QProgressBar_setTextVisible(this: *mut QProgressBar, visible: bool);
}
