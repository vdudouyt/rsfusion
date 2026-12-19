use super::image::*;
use super::strings::*;
use super::types::*;
use std::ffi::c_void;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QWidget {
    _data: [u8; SIZEOF_QWIDGET],
}
extern "C" {
    // QWidget::palette() const -> const QPalette& (pointer to the widget's own).
    #[link_name = "_ZNK7QWidget7paletteEv"]
    pub fn QWidget_palette(this: *const c_void) -> *const QPalette;
    // QWidget::setPalette(const QPalette&) — copies internally.
    #[link_name = "_ZN7QWidget10setPaletteERK8QPalette"]
    pub fn QWidget_setPalette(this: *mut c_void, pal: *const QPalette);

    // QWidget
    #[link_name = "_ZN7QWidgetC1EPS_6QFlagsIN2Qt10WindowTypeEE"]
    pub fn QWidget_init(this: *mut QWidget, parent: *mut QWidget, flags: WindowFlags);

    #[link_name = "_ZN7QWidget4showEv"]
    pub fn QWidget_show(this: *mut QWidget);

    // QWidget::update() — schedule a paint event for the next event-loop turn.
    #[link_name = "_ZN7QWidget6updateEv"]
    pub fn QWidget_update(this: *mut QWidget);

    // QWidget::setAutoFillBackground(bool) — a plain QLabel only paints its
    // palette background when this is on.
    #[link_name = "_ZN7QWidget21setAutoFillBackgroundEb"]
    pub fn QWidget_setAutoFillBackground(this: *mut QWidget, enabled: bool);

    // QWidget virtual event handlers — imported so the self-drawn widget
    // vtable installer can locate their slots by value and replace them with
    // one Rust trampoline.
    #[link_name = "_ZN7QWidget10paintEventEP11QPaintEvent"]
    pub fn QWidget_paintEvent(this: *mut QWidget, event: *mut c_void);
    #[link_name = "_ZN7QWidget13keyPressEventEP9QKeyEvent"]
    pub fn QWidget_keyPressEvent(this: *mut QWidget, event: *mut c_void);
    #[link_name = "_ZN7QWidget15mousePressEventEP11QMouseEvent"]
    pub fn QWidget_mousePressEvent(this: *mut QWidget, event: *mut c_void);
    #[link_name = "_ZN7QWidget17mouseReleaseEventEP11QMouseEvent"]
    pub fn QWidget_mouseReleaseEvent(this: *mut QWidget, event: *mut c_void);
    #[link_name = "_ZN7QWidget14mouseMoveEventEP11QMouseEvent"]
    pub fn QWidget_mouseMoveEvent(this: *mut QWidget, event: *mut c_void);
    #[link_name = "_ZN7QWidget16inputMethodEventEP17QInputMethodEvent"]
    pub fn QWidget_inputMethodEvent(this: *mut QWidget, event: *mut c_void);
    #[link_name = "_ZN7QWidget10wheelEventEP11QWheelEvent"]
    pub fn QWidget_wheelEvent(this: *mut QWidget, event: *mut c_void);
    #[link_name = "_ZN7QWidget12focusInEventEP11QFocusEvent"]
    pub fn QWidget_focusInEvent(this: *mut QWidget, event: *mut c_void);
    #[link_name = "_ZN7QWidget13focusOutEventEP11QFocusEvent"]
    pub fn QWidget_focusOutEvent(this: *mut QWidget, event: *mut c_void);

    #[link_name = "_ZN7QWidget14setFocusPolicyEN2Qt11FocusPolicyE"]
    pub fn QWidget_setFocusPolicy(this: *mut QWidget, policy: c_int);
    #[link_name = "_ZN7QWidget8setFocusEN2Qt11FocusReasonE"]
    pub fn QWidget_setFocus(this: *mut QWidget, reason: c_int);
    #[link_name = "_ZNK7QWidget8hasFocusEv"]
    pub fn QWidget_hasFocus(this: *const QWidget) -> bool;

    /// QWidget::isAncestorOf(const QWidget*) const — true when `this` owns
    /// `child` in the native widget hierarchy (including focus proxies and
    /// internal editors).
    #[link_name = "_ZNK7QWidget12isAncestorOfEPKS_"]
    pub fn QWidget_isAncestorOf(this: *const QWidget, child: *const QWidget) -> bool;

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

    // QWidget::close() — slot
    #[link_name = "_ZN7QWidget5closeEv"]
    pub fn QWidget_close(this: *mut QWidget) -> bool;

    // QWidget::hide()
    #[link_name = "_ZN7QWidget4hideEv"]
    pub fn QWidget_hide(this: *mut QWidget);

    // QWidget::setEnabled(bool)
    #[link_name = "_ZN7QWidget10setEnabledEb"]
    pub fn QWidget_setEnabled(this: *mut QWidget, enabled: bool);

    // QWidget::setMinimumSize(int, int)
    #[link_name = "_ZN7QWidget14setMinimumSizeEii"]
    pub fn QWidget_setMinimumSize(this: *mut QWidget, w: c_int, h: c_int);

    // QWidget::setMaximumSize(int, int)
    #[link_name = "_ZN7QWidget14setMaximumSizeEii"]
    pub fn QWidget_setMaximumSize(this: *mut QWidget, w: c_int, h: c_int);

    /// QMenuBar::heightForWidth(int) const — used to know how much vertical
    /// space the bar will eat from the client area.
    #[link_name = "_ZNK7QWidget14heightForWidthEi"]
    pub fn QWidget_heightForWidth(this: *const QWidget, w: c_int) -> c_int;

    // QWidget::setToolTip(const QString&)
    // QWidget::setParent(QWidget*) — reparent without going through an item
    // view's index-widget machinery.
    #[link_name = "_ZN7QWidget9setParentEPS_"]
    pub fn QWidget_setParent(this: *mut QWidget, parent: *mut QWidget);

    #[link_name = "_ZN7QWidget10setToolTipERK7QString"]
    pub fn QWidget_setToolTip(this: *mut QWidget, tooltip: *const QString);

    // QWidget::setWindowIcon(const QIcon&)
    #[link_name = "_ZN7QWidget13setWindowIconERK5QIcon"]
    pub fn QWidget_setWindowIcon(this: *mut QWidget, icon: *const QIcon);
    // QWidget::setAttribute(Qt::WidgetAttribute, bool) — enable WA_MouseTracking
    // so move events arrive without a button held (setMouseTracking is inline).
    #[link_name = "_ZN7QWidget12setAttributeEN2Qt15WidgetAttributeEb"]
    pub fn QWidget_setAttribute(this: *mut QWidget, attr: c_int, on: bool);
}
