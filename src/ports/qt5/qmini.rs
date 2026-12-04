//! QMini — minimal direct FFI bindings to Qt5 using mangled C++ symbols.
//! No C++ wrapper code, no bindgen — just raw extern declarations with
//! #[link_name] attributes pointing at the mangled ABI symbols.

#![allow(non_snake_case, non_camel_case_types, dead_code, improper_ctypes)]

use std::ffi::c_void;
use std::os::raw::{c_char, c_int};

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

/// QString is 8 bytes: a single pointer to QStringData (QTypedArrayData<ushort>).
#[repr(C)]
pub struct QString {
    pub d: *mut c_void,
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

// --- Opaque Qt object storage ---
// Qt objects are allocated inline as byte arrays of the correct size.
// The actual C++ object lives inside these bytes after calling the constructor.

#[repr(C, align(8))]
pub struct QApplication {
    _data: [u8; SIZEOF_QAPPLICATION],
}

#[repr(C, align(8))]
pub struct QWidget {
    _data: [u8; SIZEOF_QWIDGET],
}

#[repr(C, align(8))]
pub struct QMainWindow {
    _data: [u8; SIZEOF_QMAINWINDOW],
}

#[repr(C, align(8))]
pub struct QDialog {
    _data: [u8; SIZEOF_QDIALOG],
}

#[repr(C, align(8))]
pub struct QPushButton {
    _data: [u8; SIZEOF_QPUSHBUTTON],
}

#[repr(C, align(8))]
pub struct QLabel {
    _data: [u8; SIZEOF_QLABEL],
}

#[repr(C, align(8))]
pub struct QLineEdit {
    _data: [u8; SIZEOF_QLINEEDIT],
}

/// Opaque QPlainTextEdit (size probed by build.rs, == 48, same as QLineEdit).
#[repr(C, align(8))]
pub struct QPlainTextEdit {
    _data: [u8; SIZEOF_QPLAINTEXTEDIT],
}

/// Opaque QTextDocument — we only ever hold a `*mut` to it (owned by the edit).
#[repr(C)]
pub struct QTextDocument {
    _opaque: [u8; 0],
}

#[repr(C, align(8))]
pub struct QVBoxLayout {
    _data: [u8; SIZEOF_QVBOXLAYOUT],
}

#[repr(C, align(8))]
pub struct QHBoxLayout {
    _data: [u8; SIZEOF_QHBOXLAYOUT],
}

#[repr(C, align(8))]
pub struct QTableWidget {
    _data: [u8; SIZEOF_QTABLEWIDGET],
}

#[repr(C, align(8))]
pub struct QTableWidgetItem {
    _data: [u8; SIZEOF_QTABLEWIDGETITEM],
}

#[repr(C, align(8))]
pub struct QComboBox {
    _data: [u8; SIZEOF_QCOMBOBOX],
}

#[repr(C, align(8))]
pub struct QListWidget {
    _data: [u8; SIZEOF_QLISTWIDGET],
}

/// Opaque: we only ever hold a pointer returned by `takeItem` and delete it.
#[repr(C)]
pub struct QListWidgetItem {
    _private: [u8; 0],
}

#[repr(C, align(8))]
pub struct QCheckBox {
    _data: [u8; SIZEOF_QCHECKBOX],
}

// QRadioButton is a bare QAbstractButton subclass with no extra data members,
// so its layout is identical to QCheckBox (both verified == 48 bytes). Reuse
// SIZEOF_QCHECKBOX rather than adding a separate build.rs size probe.
#[repr(C, align(8))]
pub struct QRadioButton {
    _data: [u8; SIZEOF_QCHECKBOX],
}

#[repr(C, align(8))]
pub struct QProgressBar {
    _data: [u8; SIZEOF_QPROGRESSBAR],
}

#[repr(C, align(8))]
pub struct QFrame {
    _data: [u8; SIZEOF_QFRAME],
}

/// `QFrame::Shape::HLine` — a horizontal divider line.
pub const QFRAME_SHAPE_HLINE: c_int = 0x0004;
/// `QFrame::Shadow::Sunken` — the classic sunken groove.
pub const QFRAME_SHADOW_SUNKEN: c_int = 0x0030;

// QGroupBox : public QWidget holds only the shared d-pointer, so its size
// equals QWidget's (48 on this box). Reuse SIZEOF_QWIDGET rather than add a
// dedicated probe (both verified 48).
#[repr(C, align(8))]
pub struct QGroupBox {
    _data: [u8; SIZEOF_QWIDGET],
}

#[repr(C, align(8))]
pub struct QSlider {
    _data: [u8; SIZEOF_QSLIDER],
}

#[repr(C, align(8))]
pub struct QSpinBox {
    _data: [u8; SIZEOF_QSPINBOX],
}

#[repr(C, align(8))]
pub struct QDateEdit {
    _data: [u8; SIZEOF_QDATEEDIT],
}

/// QDate value type — a single qint64 Julian Day Number. Trivially copyable
/// with a trivial destructor, so under the SysV/Itanium ABI it is passed and
/// returned in a register (RAX), NOT via sret (unlike QString). Built in Rust;
/// read `.jd` directly. The ISO⇔julian conversion is done in Rust (qt5/mod.rs),
/// so no QDate constructor symbol is needed.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct QDate {
    pub jd: i64,
}

#[repr(C, align(8))]
pub struct QTabBar {
    _data: [u8; SIZEOF_QTABBAR],
}

/// QHeaderView is opaque (we only take a pointer from horizontalHeader()).
#[repr(C)]
pub struct QHeaderView {
    _private: [u8; 0],
}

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

/// QTableWidgetSelectionRange(top, left, bottom, right) — a trivial 4-int
/// value type with an inline constructor, so we build it field-wise.
#[repr(C)]
pub struct QTableWidgetSelectionRange {
    pub top: c_int,
    pub left: c_int,
    pub bottom: c_int,
    pub right: c_int,
}

#[repr(C, align(8))]
pub struct QMenu {
    _data: [u8; SIZEOF_QMENU],
}

/// Inline QEvent storage. Allocated via `cpp_operator_new(SIZEOF_QEVENT)`
/// then handed to `QCoreApplication::postEvent`, which takes ownership.
#[repr(C, align(8))]
pub struct QEvent {
    _data: [u8; SIZEOF_QEVENT],
}

#[repr(C, align(8))]
pub struct QMenuBar {
    _data: [u8; SIZEOF_QMENUBAR],
}

/// Opaque QAction* (we never need to access its memory directly).
#[repr(C)]
pub struct QAction {
    _opaque: [u8; 0],
}

#[repr(C, align(8))]
pub struct QShortcut {
    _data: [u8; SIZEOF_QSHORTCUT],
}

#[repr(C, align(8))]
pub struct QKeySequence {
    _data: [u8; SIZEOF_QKEYSEQUENCE],
}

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

// --- QSlotObjectBase-compatible struct for Rust callbacks ---

/// ImplFn matches QtPrivate::QSlotObjectBase::ImplFn
pub type SlotImplFn = unsafe extern "C" fn(
    which: c_int,
    this: *mut RustSlotObject,
    receiver: *mut c_void,
    args: *mut *mut c_void,
    ret: *mut bool,
);

/// Our custom QSlotObjectBase-compatible struct.
/// Layout must match: QAtomicInt (4 bytes) + padding (4 bytes) + ImplFn (8 bytes)
/// then our extra payload after that.
#[repr(C)]
pub struct RustSlotObject {
    pub ref_count: i32,       // QAtomicInt at offset 0
    pub _pad: u32,            // padding to align impl_fn at offset 8
    pub impl_fn: SlotImplFn,  // function pointer at offset 8
    pub callback: *mut Box<dyn Fn()>, // our Rust closure, at offset 16
}

/// Operations for QSlotObjectBase::ImplFn
const SLOT_DESTROY: c_int = 0;
const SLOT_CALL: c_int = 1;
const SLOT_COMPARE: c_int = 2;

/// Slot object that takes two int arguments (e.g. for `cellPressed(int,int)`).
#[repr(C)]
pub struct RustSlotObjectI2 {
    pub ref_count: i32,
    pub _pad: u32,
    pub impl_fn: SlotImplFn,
    pub callback: *mut Box<dyn Fn(c_int, c_int)>,
}

/// Impl function for slots that read two int args from `args[1..3]`.
/// Per Itanium ABI, `args[0]` is the return slot (null for void) and
/// subsequent entries are pointers to the actual argument values.
pub unsafe extern "C" fn rust_slot_impl_i2(
    which: c_int,
    this: *mut RustSlotObject,
    _receiver: *mut c_void,
    args: *mut *mut c_void,
    ret: *mut bool,
) {
    // Reinterpret as RustSlotObjectI2 (compatible layout up to and including impl_fn).
    let this2 = this as *mut RustSlotObjectI2;
    match which {
        SLOT_CALL => {
            let arg1 = *(args.add(1) as *const *const c_int);
            let arg2 = *(args.add(2) as *const *const c_int);
            let cb = &*(*this2).callback;
            let (a1, a2) = (*arg1, *arg2);
            crate::panic_guard::guard(|| cb(a1, a2));
        }
        SLOT_DESTROY => {
            let _ = Box::from_raw((*this2).callback);
            let _ = Box::from_raw(this2);
        }
        SLOT_COMPARE => {
            if !ret.is_null() {
                *ret = false;
            }
        }
        _ => {}
    }
}

/// The impl function that Qt calls on our RustSlotObject.
pub unsafe extern "C" fn rust_slot_impl(
    which: c_int,
    this: *mut RustSlotObject,
    _receiver: *mut c_void,
    _args: *mut *mut c_void,
    ret: *mut bool,
) {
    match which {
        SLOT_CALL => {
            // Qt calls this trampoline; a panic must not unwind past here into
            // C++. Catch it, keep the app alive, surface it in a message box.
            let cb = &*(*this).callback;
            crate::panic_guard::guard(|| cb());
        }
        SLOT_DESTROY => {
            // Drop the boxed closure
            let _ = Box::from_raw((*this).callback);
            // Free the RustSlotObject itself
            let _ = Box::from_raw(this);
        }
        SLOT_COMPARE => {
            // We never need to compare; return false
            if !ret.is_null() {
                *ret = false;
            }
        }
        _ => {}
    }
}

/// GNU ABI member function pointer representation (non-virtual).
#[repr(C)]
pub struct MemberFnPtr {
    pub ptr: usize, // address of the function
    pub adj: usize, // 0 for non-virtual
}

// --- Extern declarations ---

extern "C" {
    // C++ global operator new / operator delete — used for child objects
    // so that Qt's `delete` in parent destructors is properly matched.
    #[link_name = "_Znwm"]
    pub fn cpp_operator_new(size: usize) -> *mut u8;
    #[link_name = "_ZdlPv"]
    pub fn cpp_operator_delete(ptr: *mut u8);

    // QString::fromUtf8_helper — static method that returns QString by value.
    // In the Itanium C++ ABI, non-trivially-destructible types are returned via
    // a hidden first pointer parameter (sret). We model this explicitly.
    #[link_name = "_ZN7QString15fromUtf8_helperEPKci"]
    pub fn QString_fromUtf8(ret: *mut QString, data: *const c_char, size: c_int);

    // --- Fonts: real metrics, so layout matches what Qt draws ---

    // QApplication::font() — static, returns QFont by value (sret).
    #[link_name = "_ZN12QApplication4fontEv"]
    pub fn QApplication_font(ret: *mut QFont);

    #[link_name = "_ZN5QFontD1Ev"]
    pub fn QFont_destroy(this: *mut QFont);

    // QFontMetrics::QFontMetrics(const QFont &)
    #[link_name = "_ZN12QFontMetricsC1ERK5QFont"]
    pub fn QFontMetrics_init(this: *mut QFontMetrics, font: *const QFont);

    #[link_name = "_ZN12QFontMetricsD1Ev"]
    pub fn QFontMetrics_destroy(this: *mut QFontMetrics);

    // Width of `text` in pixels. Pass len = -1 for the whole string.
    #[link_name = "_ZNK12QFontMetrics17horizontalAdvanceERK7QStringi"]
    pub fn QFontMetrics_horizontalAdvance(
        this: *const QFontMetrics,
        text: *const QString,
        len: c_int,
    ) -> c_int;

    // Baseline-to-baseline distance: what QLabel advances per line, so it is
    // the height to budget per line (QFontMetrics::height() omits the leading).
    #[link_name = "_ZNK12QFontMetrics11lineSpacingEv"]
    pub fn QFontMetrics_lineSpacing(this: *const QFontMetrics) -> c_int;

    // QArrayData::deallocate — for freeing QStrings
    #[link_name = "_ZN10QArrayData10deallocateEPS_mm"]
    pub fn QArrayData_deallocate(data: *mut c_void, obj_size: usize, alignment: usize);

    // QApplication
    #[link_name = "_ZN12QApplicationC1ERiPPci"]
    pub fn QApplication_init(this: *mut QApplication, argc: *mut c_int, argv: *mut *mut c_char, flags: c_int);

    #[link_name = "_ZN12QApplication4execEv"]
    pub fn QApplication_exec(this: *mut QApplication) -> c_int;

    // QApplication::focusWidget() -> QWidget* — the widget with keyboard focus
    // (null if none). Used to suppress plain-key shortcuts while a text input
    // is being typed into.
    #[link_name = "_ZN12QApplication11focusWidgetEv"]
    pub fn QApplication_focusWidget() -> *mut QWidget;

    // --- Native text color via QPalette (no stylesheets) ---
    // QColor(QRgb) — construct from a packed 0xAARRGGBB uint.
    #[link_name = "_ZN6QColorC1Ej"]
    pub fn QColor_initRgba(this: *mut QColor, rgba: u32);
    // QBrush(const QColor&, Qt::BrushStyle) — SolidPattern = 1.
    #[link_name = "_ZN6QBrushC1ERK6QColorN2Qt10BrushStyleE"]
    pub fn QBrush_initColor(this: *mut QBrush, color: *const QColor, style: c_int);
    #[link_name = "_ZN6QBrushD1Ev"]
    pub fn QBrush_destroy(this: *mut QBrush);
    // QWidget::palette() const -> const QPalette& (pointer to the widget's own).
    #[link_name = "_ZNK7QWidget7paletteEv"]
    pub fn QWidget_palette(this: *const c_void) -> *const QPalette;
    // QPalette(const QPalette&) copy ctor / default ctor / dtor.
    #[link_name = "_ZN8QPaletteC1ERKS_"]
    pub fn QPalette_initCopy(this: *mut QPalette, other: *const QPalette);
    #[link_name = "_ZN8QPaletteC1Ev"]
    pub fn QPalette_initDefault(this: *mut QPalette);
    #[link_name = "_ZN8QPaletteD1Ev"]
    pub fn QPalette_destroy(this: *mut QPalette);
    // QPalette::setBrush(ColorGroup, ColorRole, const QBrush&) — group All = 5.
    #[link_name = "_ZN8QPalette8setBrushENS_10ColorGroupENS_9ColorRoleERK6QBrush"]
    pub fn QPalette_setBrush(this: *mut QPalette, group: c_int, role: c_int, brush: *const QBrush);
    // QWidget::setPalette(const QPalette&) — copies internally.
    #[link_name = "_ZN7QWidget10setPaletteERK8QPalette"]
    pub fn QWidget_setPalette(this: *mut c_void, pal: *const QPalette);

    #[link_name = "_ZN12QApplicationD2Ev"]
    pub fn QApplication_destroy(this: *mut QApplication);

    // QWidget
    #[link_name = "_ZN7QWidgetC1EPS_6QFlagsIN2Qt10WindowTypeEE"]
    pub fn QWidget_init(this: *mut QWidget, parent: *mut QWidget, flags: WindowFlags);

    #[link_name = "_ZN7QWidget4showEv"]
    pub fn QWidget_show(this: *mut QWidget);

    #[link_name = "_ZN7QWidget6resizeERK5QSize"]
    pub fn QWidget_resize(this: *mut QWidget, size: *const QSize);

    #[link_name = "_ZN7QWidget14setWindowTitleERK7QString"]
    pub fn QWidget_setWindowTitle(this: *mut QWidget, title: *const QString);

    // QWidget::windowTitle() const -> QString (BY VALUE => sret). Read-side FFI
    // for the test driver's `window_title()`.
    #[link_name = "_ZNK7QWidget11windowTitleEv"]
    pub fn QWidget_windowTitle(ret: *mut QString, this: *const QWidget);

    // QWidget::frameGeometry() const → QRect (trivial 16 bytes, returned in
    // rax+rdx like contentsRect). For a child widget (no window frame) this
    // equals geometry() — geometry() itself is header-inline (unexported), so we
    // read frameGeometry for the driver's `rect()`.
    #[link_name = "_ZNK7QWidget13frameGeometryEv"]
    pub fn QWidget_frameGeometry(this: *const QWidget) -> QRect;

    #[link_name = "_ZN7QWidget9setLayoutEP7QLayout"]
    pub fn QWidget_setLayout(this: *mut QWidget, layout: *mut c_void);

    #[link_name = "_ZN7QWidgetD1Ev"]
    pub fn QWidget_destroy(this: *mut QWidget);

    // QWidget::sizeHint() const → QSize (trivial, returned in rax)
    #[link_name = "_ZNK7QWidget8sizeHintEv"]
    pub fn QWidget_sizeHint(this: *const QWidget) -> QSize;

    // QWidget::minimumSizeHint() const → QSize — the floor a widget may be
    // shrunk to, as opposed to sizeHint()'s recommended size.
    #[link_name = "_ZNK7QWidget15minimumSizeHintEv"]
    pub fn QWidget_minimumSizeHint(this: *const QWidget) -> QSize;

    // ---- Per-class size hints ----
    // sizeHint()/minimumSizeHint() are virtual, and only the classes that
    // actually override them export a symbol; each widget kind is therefore
    // routed to its nearest overriding ancestor (a QTableWidget's hint comes
    // from QAbstractScrollArea, which is where the override lives). Binding the
    // QWidget base for everything would return QWidget's own hint — invalid for
    // a widget with no layout — instead of the class's real one.
    #[link_name = "_ZNK11QPushButton8sizeHintEv"]
    pub fn QPushButton_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK11QPushButton15minimumSizeHintEv"]
    pub fn QPushButton_minimumSizeHint(this: *const c_void) -> QSize;

    #[link_name = "_ZNK6QLabel8sizeHintEv"]
    pub fn QLabel_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK6QLabel15minimumSizeHintEv"]
    pub fn QLabel_minimumSizeHint(this: *const c_void) -> QSize;

    #[link_name = "_ZNK9QLineEdit8sizeHintEv"]
    pub fn QLineEdit_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK9QLineEdit15minimumSizeHintEv"]
    pub fn QLineEdit_minimumSizeHint(this: *const c_void) -> QSize;

    // QTableWidget / QListWidget / QPlainTextEdit all inherit their hints here.
    #[link_name = "_ZNK19QAbstractScrollArea8sizeHintEv"]
    pub fn QAbstractScrollArea_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK19QAbstractScrollArea15minimumSizeHintEv"]
    pub fn QAbstractScrollArea_minimumSizeHint(this: *const c_void) -> QSize;

    #[link_name = "_ZNK9QComboBox8sizeHintEv"]
    pub fn QComboBox_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK9QComboBox15minimumSizeHintEv"]
    pub fn QComboBox_minimumSizeHint(this: *const c_void) -> QSize;

    #[link_name = "_ZNK9QCheckBox8sizeHintEv"]
    pub fn QCheckBox_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK9QCheckBox15minimumSizeHintEv"]
    pub fn QCheckBox_minimumSizeHint(this: *const c_void) -> QSize;

    #[link_name = "_ZNK12QRadioButton8sizeHintEv"]
    pub fn QRadioButton_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK12QRadioButton15minimumSizeHintEv"]
    pub fn QRadioButton_minimumSizeHint(this: *const c_void) -> QSize;

    #[link_name = "_ZNK12QProgressBar8sizeHintEv"]
    pub fn QProgressBar_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK12QProgressBar15minimumSizeHintEv"]
    pub fn QProgressBar_minimumSizeHint(this: *const c_void) -> QSize;

    #[link_name = "_ZNK7QSlider8sizeHintEv"]
    pub fn QSlider_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK7QSlider15minimumSizeHintEv"]
    pub fn QSlider_minimumSizeHint(this: *const c_void) -> QSize;

    // QSpinBox inherits both from QAbstractSpinBox; QDateEdit overrides sizeHint
    // in QDateTimeEdit but keeps the spin box's minimum.
    #[link_name = "_ZNK16QAbstractSpinBox8sizeHintEv"]
    pub fn QAbstractSpinBox_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK16QAbstractSpinBox15minimumSizeHintEv"]
    pub fn QAbstractSpinBox_minimumSizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK13QDateTimeEdit8sizeHintEv"]
    pub fn QDateTimeEdit_sizeHint(this: *const c_void) -> QSize;

    #[link_name = "_ZNK7QTabBar8sizeHintEv"]
    pub fn QTabBar_sizeHint(this: *const c_void) -> QSize;
    #[link_name = "_ZNK7QTabBar15minimumSizeHintEv"]
    pub fn QTabBar_minimumSizeHint(this: *const c_void) -> QSize;

    #[link_name = "_ZNK6QFrame8sizeHintEv"]
    pub fn QFrame_sizeHint(this: *const c_void) -> QSize;

    #[link_name = "_ZNK9QGroupBox15minimumSizeHintEv"]
    pub fn QGroupBox_minimumSizeHint(this: *const c_void) -> QSize;

    // QWidget::contentsRect() const → QRect (trivial 16 bytes, returned in rax+rdx)
    #[link_name = "_ZNK7QWidget12contentsRectEv"]
    pub fn QWidget_contentsRect(this: *const QWidget) -> QRect;

    // QWidget::setGeometry(const QRect&)
    #[link_name = "_ZN7QWidget11setGeometryERK5QRect"]
    pub fn QWidget_setGeometry(this: *mut QWidget, rect: *const QRect);

    // QWidget::adjustSize()
    #[link_name = "_ZN7QWidget10adjustSizeEv"]
    pub fn QWidget_adjustSize(this: *mut QWidget);

    // QWidget::isVisibleTo(const QWidget*) const — isVisibleTo(nullptr) == isVisible()
    #[link_name = "_ZNK7QWidget11isVisibleToEPKS_"]
    pub fn QWidget_isVisibleTo(this: *const QWidget, ancestor: *const QWidget) -> bool;

    // QWidget::setWindowFlags(Qt::WindowFlags)
    #[link_name = "_ZN7QWidget14setWindowFlagsE6QFlagsIN2Qt10WindowTypeEE"]
    pub fn QWidget_setWindowFlags(this: *mut QWidget, flags: WindowFlags);

    // QWidget::setWindowModality(Qt::WindowModality)
    // Modality enum: NonModal=0, WindowModal=1, ApplicationModal=2
    #[link_name = "_ZN7QWidget17setWindowModalityEN2Qt14WindowModalityE"]
    pub fn QWidget_setWindowModality(this: *mut QWidget, modality: c_int);

    // QWidget::setContextMenuPolicy(Qt::ContextMenuPolicy) — policy 1 =
    // CustomContextMenu (emits customContextMenuRequested instead of a default
    // menu). Symbol length prefix is 20 (nm-verified against libQt5Widgets).
    #[link_name = "_ZN7QWidget20setContextMenuPolicyEN2Qt17ContextMenuPolicyE"]
    pub fn QWidget_setContextMenuPolicy(this: *mut QWidget, policy: c_int);

    // QWidget::customContextMenuRequested(const QPoint&) signal — the QPoint is
    // in the table's coordinates (rowAt maps it directly, as the original C++
    // qhostman does). Prefix 26 (verified).
    #[link_name = "_ZN7QWidget26customContextMenuRequestedERK6QPoint"]
    pub fn QWidget_customContextMenuRequested(this: *mut c_void, pos: *const QPoint);

    // QTableView::rowAt(int y) const — maps a y coordinate to a row index, or
    // -1 if none (empty area below the last row).
    #[link_name = "_ZNK10QTableView5rowAtEi"]
    pub fn QTableView_rowAt(this: *const c_void, y: c_int) -> c_int;

    // QWidget::close() — slot
    #[link_name = "_ZN7QWidget5closeEv"]
    pub fn QWidget_close(this: *mut QWidget) -> bool;

    // QWidget::hide()
    #[link_name = "_ZN7QWidget4hideEv"]
    pub fn QWidget_hide(this: *mut QWidget);

    /// QObject::deleteLater() — schedules deletion via the next event loop
    /// iteration. Safe to call from inside a slot or destructor.
    #[link_name = "_ZN7QObject11deleteLaterEv"]
    pub fn QObject_deleteLater(this: *mut QWidget);

    // QPushButton
    #[link_name = "_ZN11QPushButtonC1ERK7QStringP7QWidget"]
    pub fn QPushButton_init(this: *mut QPushButton, text: *const QString, parent: *mut QWidget);

    #[link_name = "_ZN11QPushButtonD1Ev"]
    pub fn QPushButton_destroy(this: *mut QPushButton);

    /// QPushButton::setDefault(bool) — inside a QDialog this is the button
    /// Enter/Return activates.
    #[link_name = "_ZN11QPushButton10setDefaultEb"]
    pub fn QPushButton_setDefault(this: *mut QPushButton, on: bool);

    // QLabel
    #[link_name = "_ZN6QLabelC1ERK7QStringP7QWidget6QFlagsIN2Qt10WindowTypeEE"]
    pub fn QLabel_init(this: *mut QLabel, text: *const QString, parent: *mut QWidget, flags: WindowFlags);

    #[link_name = "_ZN6QLabel7setTextERK7QString"]
    pub fn QLabel_setText(this: *mut QLabel, text: *const QString);

    // QLabel::setTextFormat(Qt::TextFormat)
    // Qt::TextFormat: PlainText=0, RichText=1, AutoText=2, MarkdownText=3
    #[link_name = "_ZN6QLabel13setTextFormatEN2Qt10TextFormatE"]
    pub fn QLabel_setTextFormat(this: *mut QLabel, format: c_int);

    // QLabel::setOpenExternalLinks(bool) — Qt opens the href in the browser
    // itself on click; no signal needed.
    #[link_name = "_ZN6QLabel20setOpenExternalLinksEb"]
    pub fn QLabel_setOpenExternalLinks(this: *mut QLabel, open: bool);

    // QLineEdit
    #[link_name = "_ZN9QLineEditC1EP7QWidget"]
    pub fn QLineEdit_init(this: *mut QLineEdit, parent: *mut QWidget);

    #[link_name = "_ZN9QLineEdit7setTextERK7QString"]
    pub fn QLineEdit_setText(this: *mut QLineEdit, text: *const QString);

    #[link_name = "_ZNK9QLineEdit4textEv"]
    pub fn QLineEdit_text(ret: *mut QString, this: *const QLineEdit);

    #[link_name = "_ZN9QLineEdit18setPlaceholderTextERK7QString"]
    pub fn QLineEdit_setPlaceholderText(this: *mut QLineEdit, text: *const QString);

    // QLineEdit::placeholderText() const -> QString (BY VALUE => sret, like
    // QLineEdit_text). Read-side FFI for the test driver's `.placeholder()`.
    #[link_name = "_ZNK9QLineEdit15placeholderTextEv"]
    pub fn QLineEdit_placeholderText(ret: *mut QString, this: *const QLineEdit);

    // QLineEdit::setEchoMode(EchoMode)
    // EchoMode: Normal=0, NoEcho=1, Password=2, PasswordEchoOnEdit=3
    #[link_name = "_ZN9QLineEdit11setEchoModeENS_8EchoModeE"]
    pub fn QLineEdit_setEchoMode(this: *mut QLineEdit, mode: c_int);

    // QLineEdit::selectAll() / setSelection(start, length) / deselect() — the three
    // shapes a PropKind::SelRange arrives in. Positions count UTF-16 units, as
    // everything QString measures does. None of them emits textChanged.
    #[link_name = "_ZN9QLineEdit9selectAllEv"]
    pub fn QLineEdit_selectAll(this: *mut QLineEdit);

    #[link_name = "_ZN9QLineEdit12setSelectionEii"]
    pub fn QLineEdit_setSelection(this: *mut QLineEdit, start: c_int, length: c_int);

    #[link_name = "_ZN9QLineEdit8deselectEv"]
    pub fn QLineEdit_deselect(this: *mut QLineEdit);

    // QLineEdit::textChanged(const QString&) — signal, address taken for
    // connectImpl. Fires on every edit (typed or programmatic).
    #[link_name = "_ZN9QLineEdit11textChangedERK7QString"]
    pub fn QLineEdit_textChanged(this: *mut c_void, s: *const QString);

    // QLineEdit::returnPressed() — no-arg signal, fires when Enter is pressed in
    // the (single-line) field. QPlainTextEdit has no equivalent, so wiring this
    // never touches a multiline TextArea.
    #[link_name = "_ZN9QLineEdit13returnPressedEv"]
    pub fn QLineEdit_returnPressed(this: *mut c_void);

    // QLineEdit::staticMetaObject — needed for QObject::connectImpl.
    #[link_name = "_ZN9QLineEdit16staticMetaObjectE"]
    pub static QLineEdit_staticMetaObject: QMetaObject;

    // QAbstractButton::click() — programmatically click a button: performs the
    // press+release and emits clicked(), which is what a Button's onclick is
    // connected to. Used to fire a dialog's default button on Enter.
    #[link_name = "_ZN15QAbstractButton5clickEv"]
    pub fn QAbstractButton_click(this: *mut c_void);

    // ---- QPlainTextEdit ----
    // QPlainTextEdit(QWidget* parent = nullptr)  (C1 ctor)
    #[link_name = "_ZN14QPlainTextEditC1EP7QWidget"]
    pub fn QPlainTextEdit_init(this: *mut QPlainTextEdit, parent: *mut QWidget);

    // QPlainTextEdit::setPlainText(const QString&)
    #[link_name = "_ZN14QPlainTextEdit12setPlainTextERK7QString"]
    pub fn QPlainTextEdit_setPlainText(this: *mut QPlainTextEdit, text: *const QString);

    // QPlainTextEdit::document() const -> QTextDocument*
    #[link_name = "_ZNK14QPlainTextEdit8documentEv"]
    pub fn QPlainTextEdit_document(this: *const QPlainTextEdit) -> *mut QTextDocument;

    // QPlainTextEdit::setPlaceholderText(const QString&)
    #[link_name = "_ZN14QPlainTextEdit18setPlaceholderTextERK7QString"]
    pub fn QPlainTextEdit_setPlaceholderText(this: *mut QPlainTextEdit, text: *const QString);

    // QPlainTextEdit::textChanged() — signal, address taken for connectImpl
    #[link_name = "_ZN14QPlainTextEdit11textChangedEv"]
    pub fn QPlainTextEdit_textChanged(this: *mut c_void);

    // QPlainTextEdit::staticMetaObject
    #[link_name = "_ZN14QPlainTextEdit16staticMetaObjectE"]
    pub static QPlainTextEdit_staticMetaObject: QMetaObject;

    // QTextDocument::toPlainText() const -> QString (BY VALUE => sret; in libQt5Gui)
    #[link_name = "_ZNK13QTextDocument11toPlainTextEv"]
    pub fn QTextDocument_toPlainText(ret: *mut QString, this: *const QTextDocument);

    // QVBoxLayout
    #[link_name = "_ZN11QVBoxLayoutC1EP7QWidget"]
    pub fn QVBoxLayout_init(this: *mut QVBoxLayout, parent: *mut QWidget);

    // QHBoxLayout
    #[link_name = "_ZN11QHBoxLayoutC1EP7QWidget"]
    pub fn QHBoxLayout_init(this: *mut QHBoxLayout, parent: *mut QWidget);

    // QBoxLayout::addWidget
    #[link_name = "_ZN10QBoxLayout9addWidgetEP7QWidgeti6QFlagsIN2Qt13AlignmentFlagEE"]
    pub fn QBoxLayout_addWidget(this: *mut c_void, widget: *mut c_void, stretch: c_int, alignment: AlignmentFlags);

    // QBoxLayout::setSpacing
    #[link_name = "_ZN10QBoxLayout10setSpacingEi"]
    pub fn QBoxLayout_setSpacing(this: *mut c_void, spacing: c_int);

    // QBoxLayout::setDirection(QBoxLayout::Direction) — 0=LeftToRight, 2=TopToBottom
    #[link_name = "_ZN10QBoxLayout13setDirectionENS_9DirectionE"]
    pub fn QBoxLayout_setDirection(this: *mut c_void, direction: c_int);

    // QObject::connectImpl (public static version)
    // Returns QMetaObject::Connection by value (non-trivial → sret in Itanium ABI).
    // We model the sret pointer as an explicit first parameter.
    #[link_name = "_ZN7QObject11connectImplEPKS_PPvS1_S3_PN9QtPrivate15QSlotObjectBaseEN2Qt14ConnectionTypeEPKiPK11QMetaObject"]
    pub fn QObject_connectImpl(
        ret: *mut c_void, // hidden sret: QMetaObject::Connection
        sender: *const c_void,
        signal: *const *mut c_void, // pointer to member fn pointer
        receiver: *const c_void,    // context object (usually same as sender)
        slot: *const *mut c_void,   // nullptr for functor-based slots
        slot_obj: *mut RustSlotObject,
        conn_type: ConnectionType,
        types: *const c_int,
        sender_meta: *const QMetaObject,
    );

    // QAbstractButton::clicked signal (we need its address)
    #[link_name = "_ZN15QAbstractButton7clickedEb"]
    pub fn QAbstractButton_clicked(this: *mut c_void, checked: bool);

    // QAbstractButton::staticMetaObject
    #[link_name = "_ZN15QAbstractButton16staticMetaObjectE"]
    pub static QAbstractButton_staticMetaObject: QMetaObject;

    // QMetaObject::Connection::~Connection()
    #[link_name = "_ZN11QMetaObject10ConnectionD1Ev"]
    pub fn QMetaObjectConnection_destroy(this: *mut c_void);

    /// QCoreApplication::processEvents(QFlags<QEventLoop::ProcessEventsFlag>)
    /// — single-arg overload that HONORS the WaitForMoreEvents flag (0x04)
    /// and blocks until at least one event arrives. Returns bool (we
    /// ignore the return).
    ///
    /// Do NOT use the two-arg `processEvents(flags, maxtime)` overload:
    /// in Qt 5.15 it internally strips WaitForMoreEvents and busy-loops
    /// until maxtime expires, pegging the CPU. The post-event wake
    /// primitive (`QCoreApplication::postEvent`) makes the timeout
    /// unnecessary anyway — any send from a background thread or any UI
    /// event will return processEvents immediately.
    #[link_name = "_ZN16QCoreApplication13processEventsE6QFlagsIN10QEventLoop17ProcessEventsFlagEE"]
    pub fn QCoreApplication_processEvents(flags: c_int) -> bool;

    /// QCoreApplication::sendPostedEvents(QObject* receiver, int event_type).
    /// Static. With receiver = null and event_type = QEvent::DeferredDelete
    /// (52), this immediately delivers all pending DeferredDelete events, i.e.
    /// it drains `deleteLater()`s. Our manual `processEvents` loop (never
    /// `exec()`) otherwise leaves deferred deletes undrained, so widgets queued
    /// for deletion linger.
    #[link_name = "_ZN16QCoreApplication16sendPostedEventsEP7QObjecti"]
    pub fn QCoreApplication_sendPostedEvents(receiver: *mut QWidget, event_type: c_int);

    /// QEvent::QEvent(QEvent::Type type) — Type::User = 1000.
    #[link_name = "_ZN6QEventC1ENS_4TypeE"]
    pub fn QEvent_init(this: *mut QEvent, ty: c_int);

    /// QCoreApplication::postEvent(QObject* receiver, QEvent* event, int priority).
    /// Static, thread-safe. Qt takes ownership of `event` and deletes it
    /// after delivery; priority = 0 (Qt::NormalEventPriority). Posting an
    /// event also wakes the receiver thread's blocked event loop, which is
    /// what we want for cross-thread MPSC delivery.
    #[link_name = "_ZN16QCoreApplication9postEventEP7QObjectP6QEventi"]
    pub fn QCoreApplication_postEvent(receiver: *mut QWidget, event: *mut QEvent, priority: c_int);

    // QMessageBox static methods — return StandardButton (int, register — no sret)
    #[link_name = "_ZN11QMessageBox11informationEP7QWidgetRK7QStringS4_6QFlagsINS_14StandardButtonEES6_"]
    pub fn QMessageBox_information(parent: *mut QWidget, title: &QString, text: &QString, buttons: c_int, default_button: c_int) -> c_int;

    #[link_name = "_ZN11QMessageBox7warningEP7QWidgetRK7QStringS4_6QFlagsINS_14StandardButtonEES6_"]
    pub fn QMessageBox_warning(parent: *mut QWidget, title: &QString, text: &QString, buttons: c_int, default_button: c_int) -> c_int;

    #[link_name = "_ZN11QMessageBox8criticalEP7QWidgetRK7QStringS4_6QFlagsINS_14StandardButtonEES6_"]
    pub fn QMessageBox_critical(parent: *mut QWidget, title: &QString, text: &QString, buttons: c_int, default_button: c_int) -> c_int;

    #[link_name = "_ZN11QMessageBox8questionEP7QWidgetRK7QStringS4_6QFlagsINS_14StandardButtonEES6_"]
    pub fn QMessageBox_question(parent: *mut QWidget, title: &QString, text: &QString, buttons: c_int, default_button: c_int) -> c_int;

    // ---- QFileDialog (static helpers) ----
    // All return QString by value (sret: hidden first pointer arg). Signature:
    //   getOpenFileName(QWidget* parent, const QString& caption, const QString& dir,
    //                   const QString& filter, QString* selectedFilter, Options)
    #[link_name = "_ZN11QFileDialog15getOpenFileNameEP7QWidgetRK7QStringS4_S4_PS2_6QFlagsINS_6OptionEE"]
    pub fn QFileDialog_getOpenFileName(
        ret: *mut QString, parent: *mut QWidget, caption: &QString, dir: &QString,
        filter: &QString, selected_filter: *mut QString, options: c_int);

    #[link_name = "_ZN11QFileDialog15getSaveFileNameEP7QWidgetRK7QStringS4_S4_PS2_6QFlagsINS_6OptionEE"]
    pub fn QFileDialog_getSaveFileName(
        ret: *mut QString, parent: *mut QWidget, caption: &QString, dir: &QString,
        filter: &QString, selected_filter: *mut QString, options: c_int);

    // getExistingDirectory(QWidget* parent, const QString& caption, const QString& dir, Options)
    #[link_name = "_ZN11QFileDialog20getExistingDirectoryEP7QWidgetRK7QStringS4_6QFlagsINS_6OptionEE"]
    pub fn QFileDialog_getExistingDirectory(
        ret: *mut QString, parent: *mut QWidget, caption: &QString, dir: &QString,
        options: c_int);

    // ---- QTableWidget ----
    // QTableWidget(int rows, int columns, QWidget* parent = nullptr)
    #[link_name = "_ZN12QTableWidgetC1EiiP7QWidget"]
    pub fn QTableWidget_init(this: *mut QTableWidget, rows: c_int, columns: c_int, parent: *mut QWidget);

    #[link_name = "_ZN12QTableWidgetD1Ev"]
    pub fn QTableWidget_destroy(this: *mut QTableWidget);

    // QTableWidget::setItem(int row, int column, QTableWidgetItem* item)
    #[link_name = "_ZN12QTableWidget7setItemEiiP16QTableWidgetItem"]
    pub fn QTableWidget_setItem(this: *mut QTableWidget, row: c_int, column: c_int, item: *mut QTableWidgetItem);

    // QTableWidget::setHorizontalHeaderItem(int column, QTableWidgetItem* item)
    #[link_name = "_ZN12QTableWidget23setHorizontalHeaderItemEiP16QTableWidgetItem"]
    pub fn QTableWidget_setHorizontalHeaderItem(this: *mut QTableWidget, column: c_int, item: *mut QTableWidgetItem);

    // QTableWidget::setRowCount(int)
    #[link_name = "_ZN12QTableWidget11setRowCountEi"]
    pub fn QTableWidget_setRowCount(this: *mut QTableWidget, rows: c_int);

    // QTableWidget::setColumnCount(int)
    #[link_name = "_ZN12QTableWidget14setColumnCountEi"]
    pub fn QTableWidget_setColumnCount(this: *mut QTableWidget, cols: c_int);

    // QTableWidget::clearContents()
    #[link_name = "_ZN12QTableWidget13clearContentsEv"]
    pub fn QTableWidget_clearContents(this: *mut QTableWidget);

    // QWidget::setMinimumSize(int, int)
    #[link_name = "_ZN7QWidget14setMinimumSizeEii"]
    pub fn QWidget_setMinimumSize(this: *mut QWidget, w: c_int, h: c_int);

    // QWidget::setMaximumSize(int, int)
    #[link_name = "_ZN7QWidget14setMaximumSizeEii"]
    pub fn QWidget_setMaximumSize(this: *mut QWidget, w: c_int, h: c_int);

    // QAbstractButton::setText(const QString&)
    #[link_name = "_ZN15QAbstractButton7setTextERK7QString"]
    pub fn QAbstractButton_setText(this: *mut QPushButton, text: *const QString);

    // QComboBox::currentIndex() const
    #[link_name = "_ZNK9QComboBox12currentIndexEv"]
    pub fn QComboBox_currentIndex(this: *mut QComboBox) -> c_int;

    // QTableWidget::insertRow(int)
    #[link_name = "_ZN12QTableWidget9insertRowEi"]
    pub fn QTableWidget_insertRow(this: *mut QTableWidget, row: c_int);

    // QTableWidget::setCellWidget(int row, int col, QWidget*)
    #[link_name = "_ZN12QTableWidget13setCellWidgetEiiP7QWidget"]
    pub fn QTableWidget_setCellWidget(this: *mut QTableWidget, row: c_int, col: c_int, widget: *mut QWidget);

    // QTableWidget::cellWidget(int row, int col) const -> QWidget*
    // Used to write a changed checkbox-column Collection<bool> back into the
    // live per-cell QCheckBox without rebuilding the row.
    #[link_name = "_ZNK12QTableWidget10cellWidgetEii"]
    pub fn QTableWidget_cellWidget(this: *const QTableWidget, row: c_int, col: c_int) -> *mut QWidget;

    // QTableWidget::item(int, int) const -> QTableWidgetItem*
    #[link_name = "_ZNK12QTableWidget4itemEii"]
    pub fn QTableWidget_item(this: *const QTableWidget, row: c_int, col: c_int) -> *mut QTableWidgetItem;

    // QTableWidget::scrollToItem(const QTableWidgetItem*, QAbstractItemView::ScrollHint)
    // hint 0 = EnsureVisible. Scrolls a programmatically-selected row into view.
    #[link_name = "_ZN12QTableWidget12scrollToItemEPK16QTableWidgetItemN17QAbstractItemView10ScrollHintE"]
    pub fn QTableWidget_scrollToItem(this: *mut QTableWidget, item: *const QTableWidgetItem, hint: c_int);

    // QTableWidgetItem::isSelected() const
    #[link_name = "_ZNK16QTableWidgetItem10isSelectedEv"]
    pub fn QTableWidgetItem_isSelected(this: *const QTableWidgetItem) -> bool;

    // QTableWidget::setRangeSelected(const QTableWidgetSelectionRange&, bool)
    #[link_name = "_ZN12QTableWidget16setRangeSelectedERK26QTableWidgetSelectionRangeb"]
    pub fn QTableWidget_setRangeSelected(this: *mut QTableWidget, range: *const QTableWidgetSelectionRange, select: bool);

    // QAbstractItemView::clearSelection()
    #[link_name = "_ZN17QAbstractItemView14clearSelectionEv"]
    pub fn QAbstractItemView_clearSelection(this: *mut c_void);

    // QTableWidget::rowCount() const -> int
    #[link_name = "_ZNK12QTableWidget8rowCountEv"]
    pub fn QTableWidget_rowCount(this: *const QTableWidget) -> c_int;

    // QTableWidget::columnCount() const -> int
    #[link_name = "_ZNK12QTableWidget11columnCountEv"]
    pub fn QTableWidget_columnCount(this: *const QTableWidget) -> c_int;

    // QTableWidget::currentRow() const -> int. `-1` when nothing is current, which
    // is what `itemSelectionChanged` reports through: the signal carries no argument.
    #[link_name = "_ZNK12QTableWidget10currentRowEv"]
    pub fn QTableWidget_currentRow(this: *const QTableWidget) -> c_int;

    // QTableWidget::itemSelectionChanged() signal
    #[link_name = "_ZN12QTableWidget20itemSelectionChangedEv"]
    pub fn QTableWidget_itemSelectionChanged(this: *mut c_void);

    // QTableView::horizontalHeader() const -> QHeaderView*
    #[link_name = "_ZNK10QTableView16horizontalHeaderEv"]
    pub fn QTableView_horizontalHeader(this: *const QTableWidget) -> *mut QHeaderView;

    // QTableView::verticalHeader() const -> QHeaderView*
    #[link_name = "_ZNK10QTableView14verticalHeaderEv"]
    pub fn QTableView_verticalHeader(this: *const QTableWidget) -> *mut QHeaderView;

    // QTableView::setColumnWidth(int column, int width)
    #[link_name = "_ZN10QTableView14setColumnWidthEii"]
    pub fn QTableView_setColumnWidth(this: *mut QTableWidget, column: c_int, width: c_int);

    // QTableView::resizeColumnToContents(int column) — size a column to its
    // widest cell/header (mirrors the original qhostman's resizeColumnsToContents).
    #[link_name = "_ZN10QTableView22resizeColumnToContentsEi"]
    pub fn QTableView_resizeColumnToContents(this: *mut QTableWidget, column: c_int);

    // QAbstractScrollArea::viewport() const — the area left for content once the
    // frame and the scrollbars have taken theirs, which is the width a table's
    // columns actually have to divide. `QWidget::width()` is inline in the header
    // and exports no symbol, so its size comes from `contentsRect` instead.
    #[link_name = "_ZNK19QAbstractScrollArea8viewportEv"]
    pub fn QAbstractScrollArea_viewport(this: *const c_void) -> *mut QWidget;

    // QAbstractScrollArea::setHorizontalScrollBarPolicy(Qt::ScrollBarPolicy) — the
    // weighted columns are cut to the width there is, so a horizontal scrollbar can
    // only ever be Qt disagreeing with us by a rounding pixel. Told never to show it.
    #[link_name = "_ZN19QAbstractScrollArea28setHorizontalScrollBarPolicyEN2Qt15ScrollBarPolicyE"]
    pub fn QAbstractScrollArea_setHorizontalScrollBarPolicy(this: *mut c_void, policy: c_int);

    // QHeaderView::setSectionsClickable(bool)
    #[link_name = "_ZN11QHeaderView20setSectionsClickableEb"]
    pub fn QHeaderView_setSectionsClickable(this: *mut QHeaderView, clickable: bool);

    // QHeaderView::setStretchLastSection(bool) — stretch last column to fill space
    #[link_name = "_ZN11QHeaderView21setStretchLastSectionEb"]
    pub fn QHeaderView_setStretchLastSection(this: *mut QHeaderView, stretch: bool);

    // QHeaderView::setSortIndicatorShown(bool)
    #[link_name = "_ZN11QHeaderView21setSortIndicatorShownEb"]
    pub fn QHeaderView_setSortIndicatorShown(this: *mut QHeaderView, shown: bool);

    // QHeaderView::setSortIndicator(int logicalIndex, Qt::SortOrder)
    #[link_name = "_ZN11QHeaderView16setSortIndicatorEiN2Qt9SortOrderE"]
    pub fn QHeaderView_setSortIndicator(this: *mut QHeaderView, index: c_int, order: c_int);

    // QHeaderView::sectionClicked(int) signal address
    #[link_name = "_ZN11QHeaderView14sectionClickedEi"]
    pub fn QHeaderView_sectionClicked(this: *mut c_void, index: c_int);

    // QHeaderView::staticMetaObject
    #[link_name = "_ZN11QHeaderView16staticMetaObjectE"]
    pub static QHeaderView_staticMetaObject: QMetaObject;

    // QTableWidget::removeRow(int)
    #[link_name = "_ZN12QTableWidget9removeRowEi"]
    pub fn QTableWidget_removeRow(this: *mut QTableWidget, row: c_int);

    // ---- QTableWidgetItem ----
    // QTableWidgetItem(const QString& text, int type = 0)
    #[link_name = "_ZN16QTableWidgetItemC1ERK7QStringi"]
    pub fn QTableWidgetItem_init(this: *mut QTableWidgetItem, text: *const QString, item_type: c_int);

    // ---- QAbstractItemView (base class methods) ----
    // setEditTriggers(EditTriggers) — pass 0 for NoEditTriggers (read-only)
    #[link_name = "_ZN17QAbstractItemView15setEditTriggersE6QFlagsINS_11EditTriggerEE"]
    pub fn QAbstractItemView_setEditTriggers(this: *mut c_void, triggers: c_int);

    // setSelectionBehavior(SelectionBehavior)
    // SelectItems=0, SelectRows=1, SelectColumns=2
    #[link_name = "_ZN17QAbstractItemView20setSelectionBehaviorENS_17SelectionBehaviorE"]
    pub fn QAbstractItemView_setSelectionBehavior(this: *mut c_void, behavior: c_int);

    // setSelectionMode(SelectionMode)
    // NoSelection=0, SingleSelection=1, MultiSelection=2
    #[link_name = "_ZN17QAbstractItemView16setSelectionModeENS_13SelectionModeE"]
    pub fn QAbstractItemView_setSelectionMode(this: *mut c_void, mode: c_int);

    // QTableWidget::cellPressed(int row, int col) signal address
    #[link_name = "_ZN12QTableWidget11cellPressedEii"]
    pub fn QTableWidget_cellPressed(this: *mut c_void, row: c_int, col: c_int);

    // QTableWidget::cellDoubleClicked(int row, int col) signal address
    #[link_name = "_ZN12QTableWidget17cellDoubleClickedEii"]
    pub fn QTableWidget_cellDoubleClicked(this: *mut c_void, r: c_int, c: c_int);

    // QTableWidget::staticMetaObject
    #[link_name = "_ZN12QTableWidget16staticMetaObjectE"]
    pub static QTableWidget_staticMetaObject: QMetaObject;

    // QGuiApplication::mouseButtons() — static method, returns Qt::MouseButtons (int).
    // Used to detect right-click in cellPressed handlers.
    #[link_name = "_ZN15QGuiApplication12mouseButtonsEv"]
    pub fn QGuiApplication_mouseButtons() -> c_int;

    // QGuiApplication::clipboard() — static method, returns the app-wide
    // QClipboard* (owned by Qt; never freed by us).
    #[link_name = "_ZN15QGuiApplication9clipboardEv"]
    pub fn QGuiApplication_clipboard() -> *mut c_void;

    // QClipboard::setText(const QString&, QClipboard::Mode) — mode 0 = Clipboard.
    #[link_name = "_ZN10QClipboard7setTextERK7QStringNS_4ModeE"]
    pub fn QClipboard_setText(this: *mut c_void, text: *const QString, mode: c_int);

    // ---- QMenu / QAction / QCursor ----
    #[link_name = "_ZN5QMenuC1EP7QWidget"]
    pub fn QMenu_init(this: *mut QMenu, parent: *mut QWidget);

    #[link_name = "_ZN5QMenuD1Ev"]
    pub fn QMenu_destroy(this: *mut QMenu);

    /// addAction(const QString&) -> QAction*
    #[link_name = "_ZN5QMenu9addActionERK7QString"]
    pub fn QMenu_addAction(this: *mut QMenu, text: *const QString) -> *mut QAction;

    /// addSeparator() -> QAction*
    #[link_name = "_ZN5QMenu12addSeparatorEv"]
    pub fn QMenu_addSeparator(this: *mut QMenu) -> *mut QAction;

    /// exec(const QPoint&, QAction* = nullptr) -> QAction*
    #[link_name = "_ZN5QMenu4execERK6QPointP7QAction"]
    pub fn QMenu_exec(this: *mut QMenu, point: *const QPoint, default_action: *mut QAction) -> *mut QAction;

    /// QAction::triggered(bool) signal address — used by Connect helpers.
    #[link_name = "_ZN7QAction9triggeredEb"]
    pub fn QAction_triggered(this: *mut c_void, checked: bool);

    /// QAction::staticMetaObject — needed for QObject::connectImpl.
    #[link_name = "_ZN7QAction16staticMetaObjectE"]
    pub static QAction_staticMetaObject: QMetaObject;

    /// QCursor::pos() -> QPoint (8-byte trivial, returned in rax)
    #[link_name = "_ZN7QCursor3posEv"]
    pub fn QCursor_pos() -> QPoint;

    // ---- QMainWindow ----
    /// QMainWindow::QMainWindow(QWidget* parent = nullptr, Qt::WindowFlags = 0)
    #[link_name = "_ZN11QMainWindowC1EP7QWidget6QFlagsIN2Qt10WindowTypeEE"]
    pub fn QMainWindow_init(this: *mut QMainWindow, parent: *mut QWidget, flags: c_int);

    /// QMainWindow::~QMainWindow()
    #[link_name = "_ZN11QMainWindowD1Ev"]
    pub fn QMainWindow_destroy(this: *mut QMainWindow);

    /// QMainWindow::setMenuBar(QMenuBar*) — installs the menu bar across the
    /// top of the main window. Reparents `bar` and arranges layout so the
    /// central widget gets the rest of the client area.
    #[link_name = "_ZN11QMainWindow10setMenuBarEP8QMenuBar"]
    pub fn QMainWindow_setMenuBar(this: *mut QMainWindow, bar: *mut QMenuBar);

    /// QMainWindow::setCentralWidget(QWidget*) — installs the content widget.
    #[link_name = "_ZN11QMainWindow16setCentralWidgetEP7QWidget"]
    pub fn QMainWindow_setCentralWidget(this: *mut QMainWindow, widget: *mut QWidget);

    // ---- QDialog ----
    // Modal windows are real QDialogs, so Qt supplies the behaviour a bare
    // QWidget cannot: Esc rejects, Enter clicks the default button, the window
    // manager's close button rejects, and exec() owns a properly nested
    // QEventLoop (unlike re-entering QApplication::exec, which is refused when
    // a loop is already running and tears down every loop on exit).
    /// QDialog::QDialog(QWidget* parent = nullptr, Qt::WindowFlags = 0)
    #[link_name = "_ZN7QDialogC1EP7QWidget6QFlagsIN2Qt10WindowTypeEE"]
    pub fn QDialog_init(this: *mut QDialog, parent: *mut QWidget, flags: c_int);

    /// QDialog::exec() -> int — shows the dialog application-modal and runs its
    /// own event loop until done(); returns the result code (1 = accepted).
    #[link_name = "_ZN7QDialog4execEv"]
    pub fn QDialog_exec(this: *mut QDialog) -> c_int;

    /// QDialog::done(int) — hides the dialog and exits its exec() loop with the
    /// given result code. Safe to call from inside a widget signal handler.
    #[link_name = "_ZN7QDialog4doneEi"]
    pub fn QDialog_done(this: *mut QDialog, result: c_int);

    // ---- QMenuBar ----
    /// QMenuBar::QMenuBar(QWidget* parent = nullptr)
    #[link_name = "_ZN8QMenuBarC1EP7QWidget"]
    pub fn QMenuBar_init(this: *mut QMenuBar, parent: *mut QWidget);

    /// QMenuBar::~QMenuBar()
    #[link_name = "_ZN8QMenuBarD1Ev"]
    pub fn QMenuBar_destroy(this: *mut QMenuBar);

    /// QMenuBar::addMenu(const QString& title) -> QMenu*
    /// Creates and returns a new QMenu owned by the menu bar.
    #[link_name = "_ZN8QMenuBar7addMenuERK7QString"]
    pub fn QMenuBar_addMenu(this: *mut QMenuBar, title: *const QString) -> *mut QMenu;

    /// QMenuBar::heightForWidth(int) const — used to know how much vertical
    /// space the bar will eat from the client area.
    #[link_name = "_ZNK7QWidget14heightForWidthEi"]
    pub fn QWidget_heightForWidth(this: *const QWidget, w: c_int) -> c_int;

    // ---- QShortcut / QKeySequence ----
    #[link_name = "_ZN12QKeySequenceC1ERK7QStringNS_14SequenceFormatE"]
    pub fn QKeySequence_initFromString(this: *mut QKeySequence, text: *const QString, format: c_int);

    /// QKeySequence(int k1, int k2, int k3, int k4) — each int is a Qt::Key
    /// OR'd with modifier flags. Zeros for unused slots.
    #[link_name = "_ZN12QKeySequenceC1Eiiii"]
    pub fn QKeySequence_initFromInts(this: *mut QKeySequence, k1: c_int, k2: c_int, k3: c_int, k4: c_int);

    #[link_name = "_ZN12QKeySequenceD1Ev"]
    pub fn QKeySequence_destroy(this: *mut QKeySequence);

    /// QShortcut(const QKeySequence&, QWidget* parent, const char*, const char*, Qt::ShortcutContext)
    #[link_name = "_ZN9QShortcutC1ERK12QKeySequenceP7QWidgetPKcS6_N2Qt15ShortcutContextE"]
    pub fn QShortcut_init(this: *mut QShortcut,
        seq: *const QKeySequence,
        parent: *mut QWidget,
        member1: *const c_char,
        member2: *const c_char,
        context: c_int);

    #[link_name = "_ZN9QShortcutD1Ev"]
    pub fn QShortcut_destroy(this: *mut QShortcut);

    /// QShortcut::activated() signal address
    #[link_name = "_ZN9QShortcut9activatedEv"]
    pub fn QShortcut_activated(this: *mut c_void);

    /// QShortcut::staticMetaObject
    #[link_name = "_ZN9QShortcut16staticMetaObjectE"]
    pub static QShortcut_staticMetaObject: QMetaObject;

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
    pub fn QComboBox_insertItem(this: *mut QComboBox, index: c_int,
        icon: *const u8, text: *const QString, variant: *const u8);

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

    // ---- QListWidget ----
    // QListWidget(QWidget* parent = nullptr) (C1)
    #[link_name = "_ZN11QListWidgetC1EP7QWidget"]
    pub fn QListWidget_init(this: *mut QListWidget, parent: *mut QWidget);

    // QListWidget::insertItem(int row, const QString& label)
    #[link_name = "_ZN11QListWidget10insertItemEiRK7QString"]
    pub fn QListWidget_insertItem(this: *mut QListWidget, row: c_int, label: *const QString);

    // QListWidget::takeItem(int row) -> QListWidgetItem*
    #[link_name = "_ZN11QListWidget8takeItemEi"]
    pub fn QListWidget_takeItem(this: *mut QListWidget, row: c_int) -> *mut QListWidgetItem;

    // QListWidget::setCurrentRow(int) — 13-char name length
    #[link_name = "_ZN11QListWidget13setCurrentRowEi"]
    pub fn QListWidget_setCurrentRow(this: *mut QListWidget, row: c_int);

    // QListWidget::currentRow() const -> int
    #[link_name = "_ZNK11QListWidget10currentRowEv"]
    pub fn QListWidget_currentRow(this: *const QListWidget) -> c_int;

    // QListWidget::clear()
    #[link_name = "_ZN11QListWidget5clearEv"]
    pub fn QListWidget_clear(this: *mut QListWidget);

    // QListWidget::currentRowChanged(int) signal address
    #[link_name = "_ZN11QListWidget17currentRowChangedEi"]
    pub fn QListWidget_currentRowChanged(this: *mut c_void, row: c_int);

    // QListWidget::staticMetaObject
    #[link_name = "_ZN11QListWidget16staticMetaObjectE"]
    pub static QListWidget_staticMetaObject: QMetaObject;

    // ~QListWidgetItem() — D0 deleting destructor (= `delete item`). Only ever
    // called on a pointer returned by takeItem (ownership transferred), once.
    #[link_name = "_ZN15QListWidgetItemD0Ev"]
    pub fn QListWidgetItem_delete(this: *mut QListWidgetItem);

    // ---- QCheckBox ----
    // QCheckBox(const QString& text, QWidget* parent)
    #[link_name = "_ZN9QCheckBoxC1ERK7QStringP7QWidget"]
    pub fn QCheckBox_init(this: *mut QCheckBox, text: *const QString, parent: *mut QWidget);

    // QAbstractButton::setChecked(bool)
    #[link_name = "_ZN15QAbstractButton10setCheckedEb"]
    pub fn QAbstractButton_setChecked(this: *mut c_void, checked: bool);

    // QAbstractButton::isChecked() const
    #[link_name = "_ZNK15QAbstractButton9isCheckedEv"]
    pub fn QAbstractButton_isChecked(this: *const c_void) -> bool;

    // QAbstractButton::toggled(bool) signal address
    // (QAbstractButton_staticMetaObject is declared with the QPushButton
    // bindings above.)
    #[link_name = "_ZN15QAbstractButton7toggledEb"]
    pub fn QAbstractButton_toggled(this: *mut c_void, checked: bool);

    // ---- QRadioButton ----
    // QRadioButton(const QString& text, QWidget* parent)
    #[link_name = "_ZN12QRadioButtonC1ERK7QStringP7QWidget"]
    pub fn QRadioButton_init(this: *mut QRadioButton, text: *const QString, parent: *mut QWidget);

    // QAbstractButton::setAutoExclusive(bool) — disable native grouping so
    // exclusivity stays purely model-driven (all radios share one parent window).
    #[link_name = "_ZN15QAbstractButton16setAutoExclusiveEb"]
    pub fn QAbstractButton_setAutoExclusive(this: *mut c_void, exclusive: bool);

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

    // ---- QFrame (HLine divider) ----
    // QFrame(QWidget* parent = nullptr, Qt::WindowFlags f = Qt::WindowFlags())
    #[link_name = "_ZN6QFrameC1EP7QWidget6QFlagsIN2Qt10WindowTypeEE"]
    pub fn QFrame_init(this: *mut QFrame, parent: *mut QWidget, flags: WindowFlags);

    // QFrame::setFrameShape(QFrame::Shape) — HLine = 0x0004
    #[link_name = "_ZN6QFrame13setFrameShapeENS_5ShapeE"]
    pub fn QFrame_setFrameShape(this: *mut QFrame, shape: c_int);

    // QFrame::setFrameShadow(QFrame::Shadow) — Sunken = 0x0030
    #[link_name = "_ZN6QFrame14setFrameShadowENS_6ShadowE"]
    pub fn QFrame_setFrameShadow(this: *mut QFrame, shadow: c_int);

    // ---- QGroupBox (titled frame) ----
    // QGroupBox(QWidget* parent = nullptr)
    #[link_name = "_ZN9QGroupBoxC1EP7QWidget"]
    pub fn QGroupBox_init(this: *mut QGroupBox, parent: *mut QWidget);

    // QGroupBox::setTitle(const QString&)
    #[link_name = "_ZN9QGroupBox8setTitleERK7QString"]
    pub fn QGroupBox_setTitle(this: *mut QGroupBox, title: *const QString);

    // ---- QSlider / QAbstractSlider ----
    // QSlider(Qt::Orientation orientation, QWidget* parent = nullptr) (C1)
    // Qt::Orientation: Horizontal = 1, Vertical = 2.
    #[link_name = "_ZN7QSliderC1EN2Qt11OrientationEP7QWidget"]
    pub fn QSlider_init(this: *mut QSlider, orientation: c_int, parent: *mut QWidget);

    #[link_name = "_ZN7QSliderD1Ev"]
    pub fn QSlider_destroy(this: *mut QSlider);

    // setRange / setValue / value live on the QAbstractSlider base class.
    #[link_name = "_ZN15QAbstractSlider8setRangeEii"]
    pub fn QAbstractSlider_setRange(this: *mut QSlider, min: c_int, max: c_int);

    #[link_name = "_ZN15QAbstractSlider8setValueEi"]
    pub fn QAbstractSlider_setValue(this: *mut QSlider, value: c_int);

    #[link_name = "_ZNK15QAbstractSlider5valueEv"]
    pub fn QAbstractSlider_value(this: *const QSlider) -> c_int;

    // minimum()/maximum() const — read-side FFI for the driver's `range()`.
    #[link_name = "_ZNK15QAbstractSlider7minimumEv"]
    pub fn QAbstractSlider_minimum(this: *const QSlider) -> c_int;

    #[link_name = "_ZNK15QAbstractSlider7maximumEv"]
    pub fn QAbstractSlider_maximum(this: *const QSlider) -> c_int;

    // valueChanged(int) signal address (defined on QAbstractSlider).
    #[link_name = "_ZN15QAbstractSlider12valueChangedEi"]
    pub fn QAbstractSlider_valueChanged(this: *mut c_void, value: c_int);

    // QAbstractSlider::staticMetaObject — the class that DEFINES valueChanged,
    // so connectImpl computes the right signal index (mirrors connect_tab_changed,
    // which uses QTabBar's meta object for its sender).
    #[link_name = "_ZN15QAbstractSlider16staticMetaObjectE"]
    pub static QAbstractSlider_staticMetaObject: QMetaObject;

    // ---- QSpinBox ----
    // QSpinBox(QWidget* parent = nullptr) (C1)
    #[link_name = "_ZN8QSpinBoxC1EP7QWidget"]
    pub fn QSpinBox_init(this: *mut QSpinBox, parent: *mut QWidget);

    // ~QSpinBox() (D1) — declared for parity; never called on the leaf path
    // (parent QWidget owns + frees it via the virtual delete).
    #[link_name = "_ZN8QSpinBoxD1Ev"]
    pub fn QSpinBox_destroy(this: *mut QSpinBox);

    // QSpinBox::setRange(int, int)
    #[link_name = "_ZN8QSpinBox8setRangeEii"]
    pub fn QSpinBox_setRange(this: *mut QSpinBox, min: c_int, max: c_int);

    // QSpinBox::setValue(int)
    #[link_name = "_ZN8QSpinBox8setValueEi"]
    pub fn QSpinBox_setValue(this: *mut QSpinBox, val: c_int);

    // QSpinBox::value() const
    #[link_name = "_ZNK8QSpinBox5valueEv"]
    pub fn QSpinBox_value(this: *const QSpinBox) -> c_int;

    // minimum()/maximum() const — read-side FFI for the driver's `range()`.
    #[link_name = "_ZNK8QSpinBox7minimumEv"]
    pub fn QSpinBox_minimum(this: *const QSpinBox) -> c_int;

    #[link_name = "_ZNK8QSpinBox7maximumEv"]
    pub fn QSpinBox_maximum(this: *const QSpinBox) -> c_int;

    // QSpinBox::valueChanged(int) signal address — the INT overload. The class
    // also declares valueChanged(const QString&); binding the `…Ei` symbol picks
    // the int member-fn pointer unambiguously (which is why we take the signal
    // by mangled symbol rather than &QSpinBox::valueChanged).
    #[link_name = "_ZN8QSpinBox12valueChangedEi"]
    pub fn QSpinBox_valueChanged(this: *mut c_void, val: c_int);

    // QSpinBox::staticMetaObject
    #[link_name = "_ZN8QSpinBox16staticMetaObjectE"]
    pub static QSpinBox_staticMetaObject: QMetaObject;

    // ---- QDateEdit / QDateTimeEdit ----
    // QDateEdit(QWidget* parent = nullptr)
    #[link_name = "_ZN9QDateEditC1EP7QWidget"]
    pub fn QDateEdit_init(this: *mut QDateEdit, parent: *mut QWidget);

    // QDateTimeEdit::setCalendarPopup(bool)
    #[link_name = "_ZN13QDateTimeEdit16setCalendarPopupEb"]
    pub fn QDateTimeEdit_setCalendarPopup(this: *mut QDateEdit, enable: bool);

    // QDateTimeEdit::setDate(const QDate&) — pass by reference (a QDate ptr).
    #[link_name = "_ZN13QDateTimeEdit7setDateERK5QDate"]
    pub fn QDateTimeEdit_setDate(this: *mut QDateEdit, date: *const QDate);

    // QDateTimeEdit::date() const -> QDate (8-byte trivial, returned in RAX).
    #[link_name = "_ZNK13QDateTimeEdit4dateEv"]
    pub fn QDateTimeEdit_date(this: *const QDateEdit) -> QDate;

    // QDateTimeEdit::dateChanged(const QDate&) signal address — args[1] is a
    // pointer to the referenced QDate.
    #[link_name = "_ZN13QDateTimeEdit11dateChangedERK5QDate"]
    pub fn QDateTimeEdit_dateChanged(this: *mut c_void, date: *const QDate);

    // QDateTimeEdit::staticMetaObject (dateChanged is declared on QDateTimeEdit).
    #[link_name = "_ZN13QDateTimeEdit16staticMetaObjectE"]
    pub static QDateTimeEdit_staticMetaObject: QMetaObject;

    // ---- QTabBar ----
    // QTabBar(QWidget* parent = nullptr)
    #[link_name = "_ZN7QTabBarC1EP7QWidget"]
    pub fn QTabBar_init(this: *mut QTabBar, parent: *mut QWidget);

    // QTabBar::addTab(const QString&) -> int
    #[link_name = "_ZN7QTabBar6addTabERK7QString"]
    pub fn QTabBar_addTab(this: *mut QTabBar, text: *const QString) -> c_int;

    // QTabBar::setCurrentIndex(int)
    #[link_name = "_ZN7QTabBar15setCurrentIndexEi"]
    pub fn QTabBar_setCurrentIndex(this: *mut QTabBar, index: c_int);

    // QTabBar::currentIndex() const
    #[link_name = "_ZNK7QTabBar12currentIndexEv"]
    pub fn QTabBar_currentIndex(this: *const QTabBar) -> c_int;

    // QTabBar::currentChanged(int) signal address
    #[link_name = "_ZN7QTabBar14currentChangedEi"]
    pub fn QTabBar_currentChanged(this: *mut c_void, index: c_int);

    // QTabBar::staticMetaObject
    #[link_name = "_ZN7QTabBar16staticMetaObjectE"]
    pub static QTabBar_staticMetaObject: QMetaObject;

    // ---- QImage / QPixmap / QIcon (icons + the Image widget) ----
    // QImage(const uchar* data, int w, int h, int bytesPerLine, Format,
    //        QImageCleanupFunction cleanup = nullptr, void* cleanupInfo = nullptr)
    // Format_RGBA8888 = 17.
    #[link_name = "_ZN6QImageC1EPKhiiiNS_6FormatEPFvPvES3_"]
    pub fn QImage_init(this: *mut QImage, data: *const u8, w: c_int, h: c_int,
        bytes_per_line: c_int, format: c_int, cleanup: *const c_void, cleanup_info: *const c_void);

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

    // QLabel::setPixmap(const QPixmap&)
    #[link_name = "_ZN6QLabel9setPixmapERK7QPixmap"]
    pub fn QLabel_setPixmap(this: *mut QLabel, pixmap: *const QPixmap);

    // QWidget::setWindowIcon(const QIcon&)
    #[link_name = "_ZN7QWidget13setWindowIconERK5QIcon"]
    pub fn QWidget_setWindowIcon(this: *mut QWidget, icon: *const QIcon);

    // QAbstractButton::setIcon(const QIcon&)
    #[link_name = "_ZN15QAbstractButton7setIconERK5QIcon"]
    pub fn QAbstractButton_setIcon(this: *mut QPushButton, icon: *const QIcon);

    // ---- Canvas (self-drawn widgets): QPainter on a QImage ----
    // QImage(int w, int h, Format) — an owned surface (unlike QImage_init's
    // borrowed-bytes ctor above).
    #[link_name = "_ZN6QImageC1EiiNS_6FormatE"]
    pub fn QImage_initSized(this: *mut QImage, w: c_int, h: c_int, format: c_int);
    // QImage::fill(const QColor&)
    #[link_name = "_ZN6QImage4fillERK6QColor"]
    pub fn QImage_fill(this: *mut QImage, color: *const QColor);

    #[link_name = "_ZN8QPainterC1Ev"]
    pub fn QPainter_init(this: *mut QPainter);
    // begin(QPaintDevice*) — a QImage* casts directly (QPaintDevice is its
    // only base, offset 0).
    #[link_name = "_ZN8QPainter5beginEP12QPaintDevice"]
    pub fn QPainter_begin(this: *mut QPainter, device: *mut c_void) -> bool;
    #[link_name = "_ZN8QPainter3endEv"]
    pub fn QPainter_end(this: *mut QPainter) -> bool;
    #[link_name = "_ZN8QPainterD1Ev"]
    pub fn QPainter_destroy(this: *mut QPainter);
    #[link_name = "_ZN8QPainter6setPenERK6QColor"]
    pub fn QPainter_setPenColor(this: *mut QPainter, color: *const QColor);
    #[link_name = "_ZN8QPainter6setPenERK4QPen"]
    pub fn QPainter_setPen(this: *mut QPainter, pen: *const QPen);
    #[link_name = "_ZN8QPainter8setBrushERK6QBrush"]
    pub fn QPainter_setBrush(this: *mut QPainter, brush: *const QBrush);
    // fillRect(const QRect&, const QColor&) — no brush dance needed.
    #[link_name = "_ZN8QPainter8fillRectERK5QRectRK6QColor"]
    pub fn QPainter_fillRect(this: *mut QPainter, rect: *const QRect, color: *const QColor);
    // The exported array forms (count = 1); scalar drawLine/drawRect are
    // header-inline in Qt5 and have no symbol to bind.
    #[link_name = "_ZN8QPainter9drawLinesEPK5QLinei"]
    pub fn QPainter_drawLines(this: *mut QPainter, lines: *const QLine, count: c_int);
    #[link_name = "_ZN8QPainter9drawRectsEPK5QRecti"]
    pub fn QPainter_drawRects(this: *mut QPainter, rects: *const QRect, count: c_int);
    #[link_name = "_ZN8QPainter11drawEllipseERK5QRect"]
    pub fn QPainter_drawEllipse(this: *mut QPainter, rect: *const QRect);
    // drawText(const QPointF&, const QString&) — y is the BASELINE (the
    // canvas API converts from top-of-line via QFontMetrics::ascent).
    #[link_name = "_ZN8QPainter8drawTextERK7QPointFRK7QString"]
    pub fn QPainter_drawText(this: *mut QPainter, pos: *const QPointF, text: *const QString);
    #[link_name = "_ZN8QPainter7setFontERK5QFont"]
    pub fn QPainter_setFont(this: *mut QPainter, font: *const QFont);

    // QPen(const QColor&) + setWidth — stroke width for line/rect/ellipse.
    #[link_name = "_ZN4QPenC1ERK6QColor"]
    pub fn QPen_initColor(this: *mut QPen, color: *const QColor);
    #[link_name = "_ZN4QPen8setWidthEi"]
    pub fn QPen_setWidth(this: *mut QPen, width: c_int);
    #[link_name = "_ZN4QPenD1Ev"]
    pub fn QPen_destroy(this: *mut QPen);

    // QBrush() default = Qt::NoBrush — outline-only shapes.
    #[link_name = "_ZN6QBrushC1Ev"]
    pub fn QBrush_initDefault(this: *mut QBrush);

    // QFontMetrics::ascent() — top-of-line → baseline conversion.
    #[link_name = "_ZNK12QFontMetrics6ascentEv"]
    pub fn QFontMetrics_ascent(this: *const QFontMetrics) -> c_int;

    // ---- Canvas mouse events (fabricated event-filter QObject) ----
    // QObject(QObject* parent = nullptr) — installs Qt's real vtable.
    #[link_name = "_ZN7QObjectC1EPS_"]
    pub fn QObject_init(this: *mut QObject, parent: *mut QObject);
    // QObject::installEventFilter(QObject*) — a QWidget* is a QObject* (primary
    // base, offset 0), matching how the code already passes widgets as objects
    // (e.g. QObject_deleteLater).
    #[link_name = "_ZN7QObject18installEventFilterEPS_"]
    pub fn QObject_installEventFilter(this: *mut c_void, filter: *mut QObject);
    // QWidget::setAttribute(Qt::WidgetAttribute, bool) — enable WA_MouseTracking
    // so move events arrive without a button held (setMouseTracking is inline).
    #[link_name = "_ZN7QWidget12setAttributeEN2Qt15WidgetAttributeEb"]
    pub fn QWidget_setAttribute(this: *mut QWidget, attr: c_int, on: bool);
}

// QObject storage for the fabricated event-filter object (sized by the probe).
#[repr(C, align(8))]
pub struct QObject {
    _data: [u8; SIZEOF_QOBJECT],
}

extern "C" {
    // The real QObject vtable data (offset-to-top word first). We copy it and
    // repoint one slot; the object's own ctor-installed vptr points 16 bytes
    // in (past offset-to-top + typeinfo).
    #[link_name = "_ZTV7QObject"]
    pub static QOBJECT_VTABLE: usize;
    // QObject::eventFilter default impl — imported ONLY to take its address, so
    // the fabricated-vtable code can locate the eventFilter slot by value
    // instead of hardcoding an index (CLAUDE.md wrong-ordinal trap).
    #[link_name = "_ZN7QObject11eventFilterEPS_P6QEvent"]
    pub fn QObject_eventFilter_default(this: *mut QObject, watched: *mut QObject, event: *mut QEvent) -> bool;

    /// `~QObject` — the complete-object destructor, which unhooks the object from
    /// everything watching it and frees the `QObjectPrivate` the constructor made.
    /// It does not free the storage: that came from `operator new` here, so it goes
    /// back through `cpp_operator_delete`.
    #[link_name = "_ZN7QObjectD1Ev"]
    pub fn QObject_destroy(this: *mut QObject);
}

// --- Event filter (fabricated vtable) ---

/// A QObject that reports the events delivered to another object.
///
/// Qt has no signal for "this widget was resized", only the virtual
/// `QObject::eventFilter` hook — and without moc we cannot subclass QObject in
/// C++. So we construct a real QObject (Qt installs its own vtable), copy that
/// vtable, repoint the `eventFilter` slot at a Rust trampoline, and give the
/// object the copy. Qt sees an ordinary QObject; every event it filters reaches
/// the closure.
///
/// The QObject must come first: Qt is handed this pointer as a `QObject*`.
#[repr(C)]
struct FilterObject {
    obj: QObject,
    callback: *mut Box<dyn FnMut(*mut c_void, u16)>,
}

/// How many vtable slots to copy. QObject has ~13; copying a generous fixed
/// count means the copy always covers them. Slots past the real end are never
/// called — Qt only dispatches the ones QObject declares.
const VTABLE_SLOTS: usize = 32;

/// Qt calls this in place of `QObject::eventFilter`.
unsafe extern "C" fn rust_event_filter_impl(
    this: *mut QObject,
    watched: *mut QObject,
    event: *mut QEvent,
) -> bool {
    if !event.is_null() {
        // QEvent::t (the type) sits at a probed offset — never a guessed one.
        let ty = *((event as *const u8).add(OFFSET_QEVENT_T) as *const u16);
        let filter = this as *mut FilterObject;
        let cb = &mut *(*filter).callback;
        // A panic must not unwind into C++.
        crate::panic_guard::guard(|| cb(watched as *mut c_void, ty));
    }
    // Never consume: the widget still has to handle its own events.
    false
}

/// A filter and the two allocations it points at, kept together because only the
/// code that made them knows how to give them back: a vtable that is a copy rather
/// than Qt's own, and a closure Qt has no idea it is holding. Handing back a bare
/// `QObject*` would leave a caller no way to free either.
pub struct EventFilter {
    obj: *mut QObject,
    vtable: *mut [usize],
    callback: *mut Box<dyn FnMut(*mut c_void, u16)>,
}

impl EventFilter {
    /// The `QObject*` Qt is given. Borrowed, never owned: freeing it is
    /// [`destroy`](EventFilter::destroy)'s business.
    pub fn as_ptr(&self) -> *mut QObject {
        self.obj
    }

    /// Take the filter and everything under it back.
    ///
    /// Call it while the objects it watches are still alive, so `~QObject` unhooks
    /// itself from lists that still exist. The vtable pointer comes from this
    /// struct and never from the object: a C++ destructor rewrites an object's
    /// vptr as it runs, so reading it afterwards would hand back Qt's real vtable
    /// — and freeing that would take the process with it.
    pub unsafe fn destroy(self) {
        QObject_destroy(self.obj);
        drop(Box::from_raw(self.callback));
        drop(Box::from_raw(self.vtable));
        cpp_operator_delete(self.obj as *mut u8);
    }
}

/// Build a filter object that reports `(watched, event type)` for every object
/// it is installed on. One object serves every window — install it with
/// [`install_event_filter`] — so watching another window costs nothing.
///
/// Returns `None` if the `eventFilter` slot could not be located, in which case
/// the caller simply gets no events.
pub unsafe fn make_event_filter<F: FnMut(*mut c_void, u16) + 'static>(f: F) -> Option<EventFilter> {
    let filter = cpp_operator_new(std::mem::size_of::<FilterObject>()) as *mut FilterObject;
    std::ptr::write_bytes(filter as *mut u8, 0, std::mem::size_of::<FilterObject>());
    QObject_init(filter as *mut QObject, std::ptr::null_mut());

    // Giving up after the object is built means giving it back too — a filter
    // nobody is returned is a filter nobody can free.
    let abandon = || {
        QObject_destroy(filter as *mut QObject);
        cpp_operator_delete(filter as *mut u8);
        None
    };

    // The constructor installed Qt's vtable pointer at offset 0.
    let vptr = *(filter as *const *const usize);
    if vptr.is_null() {
        return abandon();
    }

    let mut slots: Vec<usize> = (0..VTABLE_SLOTS).map(|i| *vptr.add(i)).collect();

    // Locate `eventFilter` by the value of QObject's own implementation rather
    // than by an ordinal, which shifts between Qt builds.
    let default_impl = QObject_eventFilter_default as *const () as usize;
    let Some(idx) = slots.iter().position(|&slot| slot == default_impl) else {
        return abandon();
    };
    slots[idx] = rust_event_filter_impl as *const () as usize;

    // The vtable and the closure outlive the object, so the pointers to them are
    // kept rather than leaked: `EventFilter` is what can hand all three back.
    let vtable = Box::into_raw(slots.into_boxed_slice());
    *(filter as *mut *const usize) = vtable as *const usize;

    let callback: Box<Box<dyn FnMut(*mut c_void, u16)>> = Box::new(Box::new(f));
    let callback = Box::into_raw(callback);
    (*filter).callback = callback;

    Some(EventFilter { obj: filter as *mut QObject, vtable, callback })
}

/// Route `watched`'s events through a filter built by [`make_event_filter`].
pub unsafe fn install_event_filter(watched: *mut c_void, filter: *mut QObject) {
    QObject_installEventFilter(watched, filter);
}

// --- Helper functions ---

impl QString {
    /// Create a QString from a Rust &str.
    pub fn from_str(s: &str) -> QString {
        unsafe {
            let mut qs = std::mem::MaybeUninit::<QString>::uninit();
            QString_fromUtf8(qs.as_mut_ptr(), s.as_ptr() as *const c_char, s.len() as c_int);
            qs.assume_init()
        }
    }

    /// Read the UTF-16 content and convert to a Rust String.
    pub unsafe fn to_string_lossy(&self) -> String {
        if self.d.is_null() {
            return String::new();
        }
        let data = self.d as *const u8;
        // QArrayData layout (64-bit): ref(4) + size(4) + alloc(4) + pad(4) + offset(8)
        let size = *(data.add(4) as *const i32);
        if size <= 0 {
            return String::new();
        }
        let str_offset = *(data.add(16) as *const isize);
        let utf16_ptr = (data as *const u8).offset(str_offset) as *const u16;
        let utf16_slice = std::slice::from_raw_parts(utf16_ptr, size as usize);
        String::from_utf16_lossy(utf16_slice)
    }
}

impl Drop for QString {
    fn drop(&mut self) {
        unsafe {
            if !self.d.is_null() {
                let ref_ptr = self.d as *mut i32;
                let ref_count = *ref_ptr;
                // ref_count == -1 means static/immortal (e.g. shared_null);
                // never decrement or deallocate those.
                if ref_count >= 0 {
                    let new_ref = ref_count - 1;
                    *ref_ptr = new_ref;
                    if new_ref <= 0 {
                        QArrayData_deallocate(self.d, 2, 2);
                    }
                }
            }
        }
    }
}

/// Create a RustSlotObject that wraps a Rust closure, suitable for passing
/// to QObject::connectImpl as a QSlotObjectBase*.
pub fn make_slot_object<F: Fn() + 'static>(f: F) -> *mut RustSlotObject {
    let callback: Box<dyn Fn()> = Box::new(f);
    let callback_ptr = Box::into_raw(Box::new(callback));

    let slot = Box::new(RustSlotObject {
        ref_count: 1,
        _pad: 0,
        impl_fn: rust_slot_impl,
        callback: callback_ptr,
    });

    Box::into_raw(slot)
}

/// Create a RustSlotObjectI2 wrapping a 2-int closure.
pub fn make_slot_object_i2<F: Fn(c_int, c_int) + 'static>(f: F) -> *mut RustSlotObject {
    let callback: Box<dyn Fn(c_int, c_int)> = Box::new(f);
    let callback_ptr = Box::into_raw(Box::new(callback));
    let slot = Box::new(RustSlotObjectI2 {
        ref_count: 1,
        _pad: 0,
        impl_fn: rust_slot_impl_i2,
        callback: callback_ptr,
    });
    Box::into_raw(slot) as *mut RustSlotObject
}

/// Slot wrapper for single-int signals like `QComboBox::currentIndexChanged(int)`.
#[repr(C)]
pub struct RustSlotObjectI1 {
    pub ref_count: i32,
    pub _pad: u32,
    pub impl_fn: SlotImplFn,
    pub callback: *mut Box<dyn Fn(c_int)>,
}

pub unsafe extern "C" fn rust_slot_impl_i1(
    which: c_int,
    this: *mut RustSlotObject,
    _receiver: *mut c_void,
    args: *mut *mut c_void,
    ret: *mut bool,
) {
    let this1 = this as *mut RustSlotObjectI1;
    match which {
        SLOT_CALL => {
            let arg1 = *(args.add(1) as *const *const c_int);
            let cb = &*(*this1).callback;
            let a1 = *arg1;
            crate::panic_guard::guard(|| cb(a1));
        }
        SLOT_DESTROY => {
            let _ = Box::from_raw((*this1).callback);
            let _ = Box::from_raw(this1);
        }
        SLOT_COMPARE => {
            if !ret.is_null() {
                *ret = false;
            }
        }
        _ => {}
    }
}

pub fn make_slot_object_i1<F: Fn(c_int) + 'static>(f: F) -> *mut RustSlotObject {
    let callback: Box<dyn Fn(c_int)> = Box::new(f);
    let callback_ptr = Box::into_raw(Box::new(callback));
    let slot = Box::new(RustSlotObjectI1 {
        ref_count: 1,
        _pad: 0,
        impl_fn: rust_slot_impl_i1,
        callback: callback_ptr,
    });
    Box::into_raw(slot) as *mut RustSlotObject
}

/// Slot wrapper for single-bool signals like `QAbstractButton::toggled(bool)`.
/// A distinct type from I1: bool is 1 byte, so the argument must be read as
/// `*const bool`, never as a 4-byte int.
#[repr(C)]
pub struct RustSlotObjectB1 {
    pub ref_count: i32,
    pub _pad: u32,
    pub impl_fn: SlotImplFn,
    pub callback: *mut Box<dyn Fn(bool)>,
}

pub unsafe extern "C" fn rust_slot_impl_b1(
    which: c_int,
    this: *mut RustSlotObject,
    _receiver: *mut c_void,
    args: *mut *mut c_void,
    ret: *mut bool,
) {
    let this1 = this as *mut RustSlotObjectB1;
    match which {
        SLOT_CALL => {
            let arg1 = *(args.add(1) as *const *const bool);
            let cb = &*(*this1).callback;
            let a1 = *arg1;
            crate::panic_guard::guard(|| cb(a1));
        }
        SLOT_DESTROY => {
            let _ = Box::from_raw((*this1).callback);
            let _ = Box::from_raw(this1);
        }
        SLOT_COMPARE => {
            if !ret.is_null() {
                *ret = false;
            }
        }
        _ => {}
    }
}

pub fn make_slot_object_b1<F: Fn(bool) + 'static>(f: F) -> *mut RustSlotObject {
    let callback: Box<dyn Fn(bool)> = Box::new(f);
    let callback_ptr = Box::into_raw(Box::new(callback));
    let slot = Box::new(RustSlotObjectB1 {
        ref_count: 1,
        _pad: 0,
        impl_fn: rust_slot_impl_b1,
        callback: callback_ptr,
    });
    Box::into_raw(slot) as *mut RustSlotObject
}

/// Slot wrapper for a single value-reference signal argument (e.g.
/// `dateChanged(const QDate&)`). Hands the raw `args[1]` pointer — which points
/// at the referenced value object — to the closure, which casts it. Generic:
/// serves any future value-reference signal (QColor&, QTime&, QDateTime&, …).
#[repr(C)]
pub struct RustSlotObjectP1 {
    pub ref_count: i32,
    pub _pad: u32,
    pub impl_fn: SlotImplFn,
    pub callback: *mut Box<dyn Fn(*const c_void)>,
}

pub unsafe extern "C" fn rust_slot_impl_p1(
    which: c_int,
    this: *mut RustSlotObject,
    _receiver: *mut c_void,
    args: *mut *mut c_void,
    ret: *mut bool,
) {
    let this1 = this as *mut RustSlotObjectP1;
    match which {
        SLOT_CALL => {
            // args[1] itself IS the pointer to the referenced value object
            // (the reference is passed as a pointer). Hand it to the closure.
            let arg1 = *(args.add(1) as *const *const c_void);
            let cb = &*(*this1).callback;
            crate::panic_guard::guard(|| cb(arg1));
        }
        SLOT_DESTROY => {
            let _ = Box::from_raw((*this1).callback);
            let _ = Box::from_raw(this1);
        }
        SLOT_COMPARE => {
            if !ret.is_null() {
                *ret = false;
            }
        }
        _ => {}
    }
}

pub fn make_slot_object_p1<F: Fn(*const c_void) + 'static>(f: F) -> *mut RustSlotObject {
    let callback: Box<dyn Fn(*const c_void)> = Box::new(f);
    let callback_ptr = Box::into_raw(Box::new(callback));
    let slot = Box::new(RustSlotObjectP1 {
        ref_count: 1,
        _pad: 0,
        impl_fn: rust_slot_impl_p1,
        callback: callback_ptr,
    });
    Box::into_raw(slot) as *mut RustSlotObject
}

/// Connect a QCheckBox's toggled(bool) signal.
pub unsafe fn connect_toggled<F: Fn(bool) + 'static>(check: *mut QCheckBox, f: F) {
    let slot_obj = make_slot_object_b1(f);
    let signal_ptr = MemberFnPtr {
        ptr: QAbstractButton_toggled as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        check as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        check as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QAbstractButton_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QTabBar's currentChanged(int) signal.
pub unsafe fn connect_tab_changed<F: Fn(c_int) + 'static>(tabs: *mut QTabBar, f: F) {
    let slot_obj = make_slot_object_i1(f);
    let signal_ptr = MemberFnPtr {
        ptr: QTabBar_currentChanged as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        tabs as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        tabs as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QTabBar_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QSlider's valueChanged(int) signal.
pub unsafe fn connect_slider_value_changed<F: Fn(c_int) + 'static>(slider: *mut QSlider, f: F) {
    let slot_obj = make_slot_object_i1(f);
    let signal_ptr = MemberFnPtr {
        ptr: QAbstractSlider_valueChanged as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        slider as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        slider as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QAbstractSlider_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QSpinBox's valueChanged(int) signal. Reuses the shared
/// `RustSlotObjectI1` (int arg) slot arity.
pub unsafe fn connect_spin_value_changed<F: Fn(c_int) + 'static>(spin: *mut QSpinBox, f: F) {
    let slot_obj = make_slot_object_i1(f);
    let signal_ptr = MemberFnPtr {
        ptr: QSpinBox_valueChanged as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        spin as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        spin as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QSpinBox_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QDateEdit's `dateChanged(const QDate&)` signal. The closure
/// receives the Julian Day Number of the newly-selected date (read from the
/// referenced QDate via the generic P1 pointer-arg slot).
pub unsafe fn connect_date_changed<F: Fn(i64) + 'static>(edit: *mut QDateEdit, f: F) {
    let slot_obj = make_slot_object_p1(move |p: *const c_void| {
        if !p.is_null() {
            let jd = (*(p as *const QDate)).jd;
            f(jd);
        }
    });
    let signal_ptr = MemberFnPtr {
        ptr: QDateTimeEdit_dateChanged as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        edit as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        edit as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QDateTimeEdit_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QHeaderView's sectionClicked(int) signal.
pub unsafe fn connect_section_clicked<F: Fn(c_int) + 'static>(header: *mut QHeaderView, f: F) {
    let slot_obj = make_slot_object_i1(f);
    let signal_ptr = MemberFnPtr {
        ptr: QHeaderView_sectionClicked as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        header as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        header as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QHeaderView_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Read a QPlainTextEdit's plain text into a Rust String. `toPlainText()` is
/// inline in the header (no exported symbol) so we go through
/// `document()->toPlainText()`, whose QString return uses the Itanium sret
/// convention. Qt normalizes line endings to `\n`.
pub unsafe fn plain_text_edit_text(edit: *const QPlainTextEdit) -> String {
    let doc = QPlainTextEdit_document(edit);
    let mut qs = std::mem::MaybeUninit::<QString>::uninit();
    QTextDocument_toPlainText(qs.as_mut_ptr(), doc);
    qs.assume_init().to_string_lossy()
}

/// Connect a QPlainTextEdit's textChanged() (no-arg) signal to a Rust closure.
/// Reuses the existing no-arg `make_slot_object` (same as
/// `connect_selection_changed`); no new slot arity is introduced.
pub unsafe fn connect_text_changed<F: Fn() + 'static>(edit: *mut QPlainTextEdit, f: F) {
    let slot_obj = make_slot_object(f);
    let signal_ptr = MemberFnPtr {
        ptr: QPlainTextEdit_textChanged as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        edit as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        edit as *const c_void, // receiver = sender (NOT null)
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QPlainTextEdit_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QTableWidget's itemSelectionChanged() signal (zero-arg).
pub unsafe fn connect_selection_changed<F: Fn() + 'static>(table: *mut QTableWidget, f: F) {
    let slot_obj = make_slot_object(f);
    let signal_ptr = MemberFnPtr {
        ptr: QTableWidget_itemSelectionChanged as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        table as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        table as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QTableWidget_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QComboBox's currentIndexChanged(int) signal.
pub unsafe fn connect_combo_index_changed<F: Fn(c_int) + 'static>(
    combo: *mut QComboBox,
    f: F,
) {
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

/// Connect a QListWidget's currentRowChanged(int) signal. Reuses the shared
/// `RustSlotObjectI1` / `make_slot_object_i1` (int arg) slot arity.
pub unsafe fn connect_list_row_changed<F: Fn(c_int) + 'static>(list: *mut QListWidget, f: F) {
    let slot_obj = make_slot_object_i1(f);
    let signal_ptr = MemberFnPtr {
        ptr: QListWidget_currentRowChanged as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        list as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        list as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QListWidget_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QTableWidget's cellPressed(int,int) signal to a Rust closure.
pub unsafe fn connect_cell_pressed<F: Fn(c_int, c_int) + 'static>(
    table: *mut QTableWidget,
    f: F,
) {
    let slot_obj = make_slot_object_i2(f);
    let signal_ptr = MemberFnPtr {
        ptr: QTableWidget_cellPressed as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        table as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        table as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QTableWidget_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QTableWidget's customContextMenuRequested(const QPoint&) signal
/// (inherited from QWidget). The closure receives the point's (x, y) in the
/// widget's coordinates. Requires the widget's context-menu policy to be
/// Qt::CustomContextMenu — enum value **3**, not 1 (which is DefaultContextMenu
/// and routes to contextMenuEvent() without ever emitting this signal). Uses
/// the P1 pointer slot (the QPoint arrives by reference) and the table's own
/// staticMetaObject for signal-index resolution.
pub unsafe fn connect_custom_context_menu<F: Fn(c_int, c_int) + 'static>(
    widget: *mut c_void,
    f: F,
) {
    let slot_obj = make_slot_object_p1(move |p: *const c_void| {
        if !p.is_null() {
            let pt = &*(p as *const QPoint);
            f(pt.x, pt.y);
        }
    });
    let signal_ptr = MemberFnPtr {
        ptr: QWidget_customContextMenuRequested as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        widget as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        widget as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QTableWidget_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QTableWidget's cellDoubleClicked(int,int) signal to a Rust
/// closure. Verbatim copy of `connect_cell_pressed` with the signal ptr swapped.
pub unsafe fn connect_cell_double_clicked<F: Fn(c_int, c_int) + 'static>(
    table: *mut QTableWidget,
    f: F,
) {
    let slot_obj = make_slot_object_i2(f);
    let signal_ptr = MemberFnPtr {
        ptr: QTableWidget_cellDoubleClicked as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        table as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        table as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QTableWidget_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QLineEdit's textChanged(const QString&) signal to a NO-ARG Rust
/// closure. The signal carries a QString argument, but the slot object is a
/// zero-arg `make_slot_object` — a slot taking fewer args than the signal is
/// valid (the slot ignores the args array). Mirrors `connect_cell_pressed`.
pub unsafe fn connect_lineedit_text_changed<F: Fn() + 'static>(edit: *mut QLineEdit, f: F) {
    let slot_obj = make_slot_object(f);
    let signal_ptr = MemberFnPtr {
        ptr: QLineEdit_textChanged as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        edit as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        edit as *const c_void, // receiver = sender (NOT null)
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QLineEdit_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QLineEdit's returnPressed() (no-arg) signal to a Rust closure.
/// Mirrors `connect_lineedit_text_changed`, swapping the signal pointer.
pub unsafe fn connect_lineedit_return_pressed<F: Fn() + 'static>(edit: *mut QLineEdit, f: F) {
    let slot_obj = make_slot_object(f);
    let signal_ptr = MemberFnPtr {
        ptr: QLineEdit_returnPressed as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        edit as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        edit as *const c_void, // receiver = sender (NOT null)
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QLineEdit_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QShortcut's activated() signal to a Rust closure.
pub unsafe fn connect_shortcut_activated<F: Fn() + 'static>(shortcut: *mut QShortcut, f: F) {
    let slot_obj = make_slot_object(f);
    let signal_ptr = MemberFnPtr {
        ptr: QShortcut_activated as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        shortcut as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        shortcut as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QShortcut_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QAction's triggered(bool) signal to a Rust closure.
/// Used by menu bar / context menu items so the action runs when the user
/// picks the entry.
pub unsafe fn connect_action_triggered<F: Fn() + 'static>(action: *mut QAction, f: F) {
    let slot_obj = make_slot_object(f);
    let signal_ptr = MemberFnPtr {
        ptr: QAction_triggered as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void,
        action as *const c_void,
        &signal_ptr as *const MemberFnPtr as *const *mut c_void,
        action as *const c_void,
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QAction_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QRadioButton's clicked(bool) signal to a 0-arg Rust closure.
/// Uses `clicked` (not `toggled`): with autoExclusive(false) a radio behaves
/// like a checkbox, so `toggled` would fire on re-click-toggle-off; `clicked`
/// + an unconditional `scalar.set(value)` + writeback re-asserting checked=true
/// gives correct radio semantics on re-click. The ignored `bool` arg is fine —
/// Qt permits a slot with fewer params (same trick as `connect_clicked`).
pub unsafe fn connect_radio_clicked<F: Fn() + 'static>(radio: *mut QRadioButton, f: F) {
    let slot_obj = make_slot_object(f);
    let signal_ptr = MemberFnPtr {
        ptr: QAbstractButton_clicked as *const () as usize,
        adj: 0,
    };
    let mut connection_storage = [0u8; 24];
    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void, // sret
        radio as *const c_void,                         // sender
        &signal_ptr as *const MemberFnPtr as *const *mut c_void, // &signal
        radio as *const c_void,                         // receiver = sender
        std::ptr::null(),
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),
        &QAbstractButton_staticMetaObject,
    );
    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}

/// Connect a QPushButton's clicked(bool) signal to a Rust closure.
pub unsafe fn connect_clicked<F: Fn() + 'static>(button: *mut QPushButton, f: F) {
    let slot_obj = make_slot_object(f);

    // Build a member function pointer for QAbstractButton::clicked(bool)
    // In the GNU ABI, a pointer-to-member-function is { ptr, adj }.
    let signal_ptr = MemberFnPtr {
        ptr: QAbstractButton_clicked as *const () as usize,
        adj: 0,
    };

    // QMetaObject::Connection is returned via sret. We provide scratch space
    // and destroy it afterwards to release its internal refcount.
    let mut connection_storage = [0u8; 24]; // QMetaObject::Connection is typically 3 pointers

    QObject_connectImpl(
        connection_storage.as_mut_ptr() as *mut c_void, // sret
        button as *const c_void,                        // sender
        &signal_ptr as *const MemberFnPtr as *const *mut c_void, // &signal
        button as *const c_void,                        // context/receiver = sender
        std::ptr::null(),                               // slotPtr = nullptr (functor)
        slot_obj,
        ConnectionType::DirectConnection,
        std::ptr::null(),                               // types
        &QAbstractButton_staticMetaObject,
    );

    QMetaObjectConnection_destroy(connection_storage.as_mut_ptr() as *mut c_void);
}
