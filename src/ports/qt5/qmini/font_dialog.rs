//! `QFontDialog` / `QFont` FFI surface used by the native font chooser.

use super::strings::*;
use super::types::*;
use super::widget::*;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QFontDialog {
    _data: [u8; SIZEOF_QFONTDIALOG],
}

extern "C" {

    // --- QFont ---

    // QFont::QFont() — default ctor; the object is a value type, not heap
    // allocated. Callers must destroy it with `QFont_destroy`.
    #[link_name = "_ZN5QFontC1Ev"]
    pub fn QFont_init(this: *mut QFont);

    #[link_name = "_ZN5QFont9setFamilyERK7QString"]
    pub fn QFont_setFamily(this: *mut QFont, family: *const QString);

    #[link_name = "_ZN5QFont12setPointSizeEi"]
    pub fn QFont_setPointSize(this: *mut QFont, point_size: c_int);

    #[link_name = "_ZN5QFont12setPixelSizeEi"]
    pub fn QFont_setPixelSize(this: *mut QFont, pixel_size: c_int);

    // QFont::setStyle(QFont::Style) — StyleNormal = 0, StyleItalic = 1.
    // Qt's header-inline setItalic() forwards here.
    #[link_name = "_ZN5QFont8setStyleENS_5StyleE"]
    pub fn QFont_setStyle(this: *mut QFont, style: c_int);

    #[link_name = "_ZN5QFont12setUnderlineEb"]
    pub fn QFont_setUnderline(this: *mut QFont, enable: bool);

    #[link_name = "_ZN5QFont12setStrikeOutEb"]
    pub fn QFont_setStrikeOut(this: *mut QFont, enable: bool);

    // QString QFont::family() const — returns a QString by value (sret).
    #[link_name = "_ZNK5QFont6familyEv"]
    pub fn QFont_family(ret: *mut QString, this: *const QFont);

    #[link_name = "_ZNK5QFont9pointSizeEv"]
    pub fn QFont_pointSize(this: *const QFont) -> c_int;

    // QFont::weight() — Qt's header-inline bold() is `weight() > Medium`.
    #[link_name = "_ZNK5QFont6weightEv"]
    pub fn QFont_weight(this: *const QFont) -> c_int;

    // QFont::style() — Qt's header-inline italic() is `style() != StyleNormal`.
    #[link_name = "_ZNK5QFont5styleEv"]
    pub fn QFont_style(this: *const QFont) -> c_int;

    #[link_name = "_ZNK5QFont9underlineEv"]
    pub fn QFont_underline(this: *const QFont) -> bool;

    #[link_name = "_ZNK5QFont9strikeOutEv"]
    pub fn QFont_strikeOut(this: *const QFont) -> bool;

    // --- QFontDialog ---

    // static QFont QFontDialog::getFont(bool *ok, const QFont &initial,
    //     QWidget *parent, const QString &title, FontDialogOptions options)
    // Returns QFont by value (sret: hidden first pointer argument).
    #[link_name = "_ZN11QFontDialog7getFontEPbRK5QFontP7QWidgetRK7QString6QFlagsINS_16FontDialogOptionEE"]
    pub fn QFontDialog_getFont(
        ret: *mut QFont,
        ok: *mut bool,
        initial: *const QFont,
        parent: *mut QWidget,
        title: *const QString,
        options: c_int,
    );
}
