use super::strings::*;
use super::types::*;
use std::ffi::c_void;
use std::os::raw::{c_char, c_int};

#[repr(C, align(8))]
pub struct QImage {
    _data: [u8; SIZEOF_QIMAGE],
}

#[repr(C, align(8))]
pub struct QPixmap {
    _data: [u8; SIZEOF_QPIXMAP],
}

#[repr(C, align(8))]
pub struct QIcon {
    _data: [u8; SIZEOF_QICON],
}
extern "C" {

    // ---- QImage / QPixmap / QIcon (icons + the Image widget) ----
    // QImage(const uchar* data, int w, int h, int bytesPerLine, Format,
    //        QImageCleanupFunction cleanup = nullptr, void* cleanupInfo = nullptr)
    // Format_RGBA8888 = 17.
    #[link_name = "_ZN6QImageC1EPKhiiiNS_6FormatEPFvPvES3_"]
    pub fn QImage_init(
        this: *mut QImage,
        data: *const u8,
        w: c_int,
        h: c_int,
        bytes_per_line: c_int,
        format: c_int,
        cleanup: *const c_void,
        cleanup_info: *const c_void,
    );

    // QImage::fromData(const uchar* data, int size, const char* format = nullptr)
    // — static, returns QImage by value (sret). With a null format it sniffs
    // the image format, so embedded PNG bytes can be decoded without a file.
    #[link_name = "_ZN6QImage8fromDataEPKhiPKc"]
    pub fn QImage_fromData(ret: *mut QImage, data: *const u8, size: c_int, format: *const c_char);

    #[link_name = "_ZN6QImageD1Ev"]
    pub fn QImage_destroy(this: *mut QImage);

    // QPixmap::fromImage(const QImage&, Qt::ImageConversionFlags = 0) -> QPixmap (sret)
    #[link_name = "_ZN7QPixmap9fromImageERK6QImage6QFlagsIN2Qt19ImageConversionFlagEE"]
    pub fn QPixmap_fromImage(ret: *mut QPixmap, image: *const QImage, flags: c_int);

    #[link_name = "_ZN7QPixmapD1Ev"]
    pub fn QPixmap_destroy(this: *mut QPixmap);

    // QIcon(const QPixmap&)
    #[link_name = "_ZN5QIconC1ERK7QPixmap"]
    pub fn QIcon_init(this: *mut QIcon, pixmap: *const QPixmap);

    // QIcon(const QString& fileName) — loads an icon straight from a file.
    #[link_name = "_ZN5QIconC1ERK7QString"]
    pub fn QIcon_initFile(this: *mut QIcon, file_name: *const QString);

    // QIcon::fromTheme(const QString&) -> QIcon (sret)
    #[link_name = "_ZN5QIcon9fromThemeERK7QString"]
    pub fn QIcon_fromTheme(ret: *mut QIcon, name: *const QString);

    // QIcon::setThemeName(const QString&) — the active icon theme. Setting it
    // clears QIconLoader's cache, so freshly resolved icons pick up the change.
    // Used to make freedesktop icon names resolve on bare/headless sessions
    // that have no configured icon theme (Qt would otherwise use hicolor).
    #[link_name = "_ZN5QIcon12setThemeNameERK7QString"]
    pub fn QIcon_setThemeName(name: *const QString);

    // QIcon::isNull() const
    #[link_name = "_ZNK5QIcon6isNullEv"]
    pub fn QIcon_isNull(this: *const QIcon) -> bool;

    #[link_name = "_ZN5QIconD1Ev"]
    pub fn QIcon_destroy(this: *mut QIcon);

    // ---- Canvas (self-drawn widgets): QPainter on a QImage ----
    // QImage(int w, int h, Format) — an owned surface (unlike QImage_init's
    // borrowed-bytes ctor above).
    #[link_name = "_ZN6QImageC1EiiNS_6FormatE"]
    pub fn QImage_initSized(this: *mut QImage, w: c_int, h: c_int, format: c_int);
    // QImage::fill(const QColor&)
    #[link_name = "_ZN6QImage4fillERK6QColor"]
    pub fn QImage_fill(this: *mut QImage, color: *const QColor);
}
