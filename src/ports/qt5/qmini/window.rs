use super::menu::*;
use super::types::*;
use super::widget::*;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QMainWindow {
    _data: [u8; SIZEOF_QMAINWINDOW],
}

#[repr(C, align(8))]
pub struct QDialog {
    _data: [u8; SIZEOF_QDIALOG],
}
extern "C" {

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

    #[link_name = "_ZNK11QMainWindow7menuBarEv"]
    pub fn QMainWindow_menuBar(this: *const QMainWindow) -> *mut QMenuBar;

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
}
