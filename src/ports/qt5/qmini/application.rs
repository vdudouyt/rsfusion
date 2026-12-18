use super::image::QIcon;
use super::strings::*;
use super::types::*;
use super::widget::*;
use std::ffi::c_void;
use std::os::raw::{c_char, c_int};

// --- Opaque Qt object storage ---
// Qt objects are allocated inline as byte arrays of the correct size.
// The actual C++ object lives inside these bytes after calling the constructor.

#[repr(C, align(8))]
pub struct QApplication {
    _data: [u8; SIZEOF_QAPPLICATION],
}

/// Inline QEvent storage. Allocated via `cpp_operator_new(SIZEOF_QEVENT)`
/// then handed to `QCoreApplication::postEvent`, which takes ownership.
#[repr(C, align(8))]
pub struct QEvent {
    _data: [u8; SIZEOF_QEVENT],
}
extern "C" {

    // --- Fonts: real metrics, so layout matches what Qt draws ---

    // QApplication::font() — static, returns QFont by value (sret).
    #[link_name = "_ZN12QApplication4fontEv"]
    pub fn QApplication_font(ret: *mut QFont);

    // QFont::setWeight(int) — QFont::setBold is header-inline and calls this;
    // Weight::Bold is 75.
    #[link_name = "_ZN5QFont9setWeightEi"]
    pub fn QFont_setWeight(this: *mut QFont, weight: c_int);

    // QApplication
    #[link_name = "_ZN12QApplicationC1ERiPPci"]
    pub fn QApplication_init(
        this: *mut QApplication,
        argc: *mut c_int,
        argv: *mut *mut c_char,
        flags: c_int,
    );

    #[link_name = "_ZN12QApplication4execEv"]
    pub fn QApplication_exec(this: *mut QApplication) -> c_int;

    /// QApplication::style() — static, returns the application-wide QStyle.
    #[link_name = "_ZN12QApplication5styleEv"]
    pub fn QApplication_style() -> *mut c_void;

    /// QApplication::setWindowIcon(const QIcon&) — static. Sets the default
    /// icon for windows and the taskbar entry.
    #[link_name = "_ZN12QApplication13setWindowIconERK5QIcon"]
    pub fn QApplication_setWindowIcon(icon: *const QIcon);

    // QApplication::focusWidget() -> QWidget* — the widget with keyboard focus
    // (null if none). Used to suppress plain-key shortcuts while a text input
    // is being typed into.
    #[link_name = "_ZN12QApplication11focusWidgetEv"]
    pub fn QApplication_focusWidget() -> *mut QWidget;

    #[link_name = "_ZN12QApplicationD2Ev"]
    pub fn QApplication_destroy(this: *mut QApplication);

    /// QCoreApplication::quit() — asks the application event loop to stop.
    #[link_name = "_ZN16QCoreApplication4quitEv"]
    pub fn QCoreApplication_quit();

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

    // QString QClipboard::text(QClipboard::Mode) const — returns QString by
    // value (sret), with mode 0 = Clipboard.
    #[link_name = "_ZNK10QClipboard4textENS_4ModeE"]
    pub fn QClipboard_text(ret: *mut QString, this: *const c_void, mode: c_int);

    // --- Theme introspection helpers (qt_helpers.cpp) ---
    // Resolved palette colour of `widget` (or the application palette when
    // null) for a QPalette::ColorRole. Returns 1 when valid.
    pub fn rsf_qt_theme_color(
        widget: *const c_void,
        role: c_int,
        r: *mut c_int,
        g: *mut c_int,
        b: *mut c_int,
    ) -> c_int;
    // Family (UTF-8) and pixel size of the system UI (`fixed == 0`) or
    // fixed-pitch (`fixed != 0`) font. Returns the full UTF-8 byte length.
    pub fn rsf_qt_theme_font(
        fixed: c_int,
        out: *mut c_char,
        cap: c_int,
        pixel_size: *mut c_int,
    ) -> c_int;

    /// QCursor::pos() -> QPoint (8-byte trivial, returned in rax)
    #[link_name = "_ZN7QCursor3posEv"]
    pub fn QCursor_pos() -> QPoint;
}
