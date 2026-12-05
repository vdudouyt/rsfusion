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

    // QIcon() — an explicitly empty icon.
    #[link_name = "_ZN5QIconC1Ev"]
    pub fn QIcon_initEmpty(this: *mut QIcon);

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
