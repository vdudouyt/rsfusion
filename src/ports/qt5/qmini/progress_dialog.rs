//! `QProgressDialog` FFI surface.

use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QProgressDialog {
    _data: [u8; SIZEOF_QPROGRESSDIALOG],
}

extern "C" {
    // QProgressDialog(const QString& labelText, const QString& cancelButtonText,
    //                 int minimum, int maximum, QWidget* parent,
    //                 Qt::WindowFlags f = 0)
    #[link_name = "_ZN15QProgressDialogC1ERK7QStringS2_iiP7QWidget6QFlagsIN2Qt10WindowTypeEE"]
    pub fn QProgressDialog_init(
        this: *mut QProgressDialog,
        label: *const QString,
        cancel_button: *const QString,
        minimum: c_int,
        maximum: c_int,
        parent: *mut QWidget,
        flags: WindowFlags,
    );

    // QProgressDialog::setValue(int)
    #[link_name = "_ZN15QProgressDialog8setValueEi"]
    pub fn QProgressDialog_setValue(this: *mut QProgressDialog, value: c_int);

    // QProgressDialog::setLabelText(const QString&)
    #[link_name = "_ZN15QProgressDialog12setLabelTextERK7QString"]
    pub fn QProgressDialog_setLabelText(this: *mut QProgressDialog, text: *const QString);

    // QProgressDialog::setMinimumDuration(int)
    #[link_name = "_ZN15QProgressDialog18setMinimumDurationEi"]
    pub fn QProgressDialog_setMinimumDuration(this: *mut QProgressDialog, ms: c_int);

    // QProgressDialog::setAutoClose(bool)
    #[link_name = "_ZN15QProgressDialog12setAutoCloseEb"]
    pub fn QProgressDialog_setAutoClose(this: *mut QProgressDialog, close: bool);

    // QProgressDialog::setAutoReset(bool)
    #[link_name = "_ZN15QProgressDialog12setAutoResetEb"]
    pub fn QProgressDialog_setAutoReset(this: *mut QProgressDialog, reset: bool);

    // QProgressDialog::setCancelButton(QPushButton*) — null removes the button.
    #[link_name = "_ZN15QProgressDialog15setCancelButtonEP11QPushButton"]
    pub fn QProgressDialog_setCancelButton(this: *mut QProgressDialog, button: *mut c_void);

    // QProgressDialog::wasCanceled() const
    #[link_name = "_ZNK15QProgressDialog11wasCanceledEv"]
    pub fn QProgressDialog_wasCanceled(this: *const QProgressDialog) -> bool;

    // QProgressDialog::minimum() const / maximum() const — used to clamp updates.
    #[link_name = "_ZNK15QProgressDialog7minimumEv"]
    pub fn QProgressDialog_minimum(this: *const QProgressDialog) -> c_int;

    #[link_name = "_ZNK15QProgressDialog7maximumEv"]
    pub fn QProgressDialog_maximum(this: *const QProgressDialog) -> c_int;

    // QWidget::raise() — inherited by QProgressDialog, not declared in widget.rs.
    #[link_name = "_ZN7QWidget5raiseEv"]
    pub fn QWidget_raise(this: *mut QWidget);
}
