use std::os::raw::c_int;

// --- Sizes from build.rs (compile-time detected) ---
include!(concat!(env!("OUT_DIR"), "/qt5_sizes.rs"));

// --- Basic Qt types ---

#[repr(C)]
pub struct QSize {
    pub w: c_int,
    pub h: c_int,
}

/// QRect stores (x1, y1, x2, y2) where x2 = x + w - 1, y2 = y + h - 1.
#[repr(C)]
pub struct QRect {
    pub x1: c_int,
    pub y1: c_int,
    pub x2: c_int,
    pub y2: c_int,
}

/// QFont — opaque; only ever handed straight back to Qt. Sized by the build
/// probe (`SIZEOF_QFONT`) since we never touch its fields.
#[repr(C)]
pub struct QFont {
    _opaque: [u8; SIZEOF_QFONT],
}

/// QFontMetrics — opaque, sized by the build probe. Real metrics for a font,
/// so text is measured the way Qt will actually draw it.
#[repr(C)]
pub struct QFontMetrics {
    _opaque: [u8; SIZEOF_QFONTMETRICS],
}

// QColor / QBrush / QPalette — opaque value types, sized by the build probe.
// Used to set a TextField's text color the native (palette) way, without
// stylesheets (which would flip the widget to QSS rendering and drop its
// native look). QColor is trivially destructible; QBrush and QPalette hold a
// refcounted d-ptr, so their copies must be destroyed.
#[repr(C)]
pub struct QColor {
    _opaque: [u8; SIZEOF_QCOLOR],
}
#[repr(C)]
pub struct QBrush {
    _opaque: [u8; SIZEOF_QBRUSH],
}
#[repr(C)]
pub struct QPalette {
    _opaque: [u8; SIZEOF_QPALETTE],
}
/// QVariant — opaque value type used to push display data at a table item's
/// roles (text, icon, brushes, font, alignment).
#[repr(C)]
pub struct QVariant {
    _opaque: [u8; SIZEOF_QVARIANT],
}

// QPainter / QPen — opaque value types for the self-drawn widget canvas,
// sized by the build probe. The painter is begun on a QImage (a QPaintDevice)
// — pure exported symbols, no widget virtuals involved.
#[repr(C)]
pub struct QPainter {
    _opaque: [u8; SIZEOF_QPAINTER],
}
#[repr(C)]
pub struct QPen {
    _opaque: [u8; SIZEOF_QPEN],
}
/// QPointF — two doubles, by ABI.
#[repr(C)]
pub struct QPointF {
    pub x: f64,
    pub y: f64,
}
/// QRectF — four doubles (left, top, width, height), by ABI.
#[repr(C)]
pub struct QRectF {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}
/// QLine — four ints (x1, y1, x2, y2), by ABI.
#[repr(C)]
pub struct QLine {
    pub x1: c_int,
    pub y1: c_int,
    pub x2: c_int,
    pub y2: c_int,
}

/// Qt::WindowFlags — we just pass 0 for default.
pub type WindowFlags = c_int;

/// Qt::ConnectionType
#[repr(C)]
#[allow(dead_code)]
pub enum ConnectionType {
    AutoConnection = 0,
    DirectConnection = 1,
    QueuedConnection = 2,
    BlockingQueuedConnection = 4,
    UniqueConnection = 0x80,
}

/// Qt::AlignmentFlag
pub type AlignmentFlags = c_int;

/// Trivial 8-byte QPoint, returned in registers per Itanium ABI.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct QPoint {
    pub x: c_int,
    pub y: c_int,
}

// --- QMetaObject (opaque, we only need a pointer) ---
#[repr(C)]
pub struct QMetaObject {
    _opaque: [u8; 0],
}
