use super::image::*;
use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QLabel {
    _data: [u8; SIZEOF_QLABEL],
}
extern "C" {

    #[link_name = "_ZNK6QLabel8sizeHintEv"]
    pub fn QLabel_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK6QLabel15minimumSizeHintEv"]
    pub fn QLabel_minimumSizeHint(this: *const c_void) -> QSize;

    // QLabel
    #[link_name = "_ZN6QLabelC1ERK7QStringP7QWidget6QFlagsIN2Qt10WindowTypeEE"]
    pub fn QLabel_init(
        this: *mut QLabel,
        text: *const QString,
        parent: *mut QWidget,
        flags: WindowFlags,
    );

    #[link_name = "_ZN6QLabel7setTextERK7QString"]
    pub fn QLabel_setText(this: *mut QLabel, text: *const QString);

    // QLabel::setAlignment(Qt::Alignment)
    #[link_name = "_ZN6QLabel12setAlignmentE6QFlagsIN2Qt13AlignmentFlagEE"]
    pub fn QLabel_setAlignment(this: *mut QLabel, alignment: c_int);

    // QLabel::setTextFormat(Qt::TextFormat)
    // Qt::TextFormat: PlainText=0, RichText=1, AutoText=2, MarkdownText=3
    #[link_name = "_ZN6QLabel13setTextFormatEN2Qt10TextFormatE"]
    pub fn QLabel_setTextFormat(this: *mut QLabel, format: c_int);

    // QLabel::setOpenExternalLinks(bool) — Qt opens the href in the browser
    // itself on click; no signal needed.
    #[link_name = "_ZN6QLabel20setOpenExternalLinksEb"]
    pub fn QLabel_setOpenExternalLinks(this: *mut QLabel, open: bool);

    // QLabel::setPixmap(const QPixmap&)
    #[link_name = "_ZN6QLabel9setPixmapERK7QPixmap"]
    pub fn QLabel_setPixmap(this: *mut QLabel, pixmap: *const QPixmap);
}
