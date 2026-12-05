//! `QColorDialog` / `QColor` FFI surface used by the native colour chooser.

use super::strings::*;
use super::types::*;
use super::widget::*;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QColorDialog {
    _data: [u8; SIZEOF_QCOLORDIALOG],
}

extern "C" {

    // static QColor QColorDialog::getColor(const QColor &initial,
    //     QWidget *parent, const QString &title, ColorDialogOptions options)
    //
    // QColor is 16 trivially-copyable bytes, so the result is returned in
    // registers (RAX:RDX) rather than through a hidden sret pointer. The
    // overload taking `bool *ok` only exists from Qt 6, so cancellation is
    // reported by an invalid QColor instead.
    #[link_name = "_ZN12QColorDialog8getColorERK6QColorP7QWidgetRK7QString6QFlagsINS_17ColorDialogOptionEE"]
    pub fn QColorDialog_getColor(
        initial: *const QColor,
        parent: *mut QWidget,
        title: *const QString,
        options: c_int,
    ) -> QColor;

    // void QColor::getRgb(int *r, int *g, int *b, int *a = nullptr) const
    #[link_name = "_ZNK6QColor6getRgbEPiS0_S0_S0_"]
    pub fn QColor_getRgb(
        this: *const QColor,
        r: *mut c_int,
        g: *mut c_int,
        b: *mut c_int,
        a: *mut c_int,
    );
}
