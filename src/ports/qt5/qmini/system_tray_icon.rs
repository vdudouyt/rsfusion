//! Minimal FFI surface for `QSystemTrayIcon` (and the two helpers the tray
//! installer needs that live outside the class: the application's default icon
//! and a QAction tooltip).

use super::image::QIcon;
use super::menu::{QAction, QMenu};
use super::strings::QString;
use super::types::*;
use std::ffi::c_void;

#[repr(C, align(8))]
pub struct QSystemTrayIcon {
    _data: [u8; SIZEOF_QSYSTEMTRAYICON],
}

extern "C" {

    // ---- QSystemTrayIcon ----
    /// QSystemTrayIcon::QSystemTrayIcon(QObject* parent = nullptr)
    #[link_name = "_ZN15QSystemTrayIconC1EP7QObject"]
    pub fn QSystemTrayIcon_init(this: *mut QSystemTrayIcon, parent: *mut c_void);

    /// QSystemTrayIcon::setIcon(const QIcon&) — copies the icon.
    #[link_name = "_ZN15QSystemTrayIcon7setIconERK5QIcon"]
    pub fn QSystemTrayIcon_setIcon(this: *mut QSystemTrayIcon, icon: *const QIcon);

    /// QSystemTrayIcon::setToolTip(const QString&) — hover text.
    #[link_name = "_ZN15QSystemTrayIcon10setToolTipERK7QString"]
    pub fn QSystemTrayIcon_setToolTip(this: *mut QSystemTrayIcon, tooltip: *const QString);

    /// QSystemTrayIcon::setContextMenu(QMenu*) — the menu shown on right click.
    #[link_name = "_ZN15QSystemTrayIcon14setContextMenuEP5QMenu"]
    pub fn QSystemTrayIcon_setContextMenu(this: *mut QSystemTrayIcon, menu: *mut QMenu);

    /// QSystemTrayIcon::setVisible(bool). `show()`/`hide()` are header-inline
    /// wrappers around this slot, so this is the exported entry point.
    #[link_name = "_ZN15QSystemTrayIcon10setVisibleEb"]
    pub fn QSystemTrayIcon_setVisible(this: *mut QSystemTrayIcon, visible: bool);

    /// QSystemTrayIcon::isSystemTrayAvailable() — false under headless QPA
    /// plugins, where a show() must be a no-op rather than a failure.
    #[link_name = "_ZN15QSystemTrayIcon21isSystemTrayAvailableEv"]
    pub fn QSystemTrayIcon_isSystemTrayAvailable() -> bool;

    /// QApplication::windowIcon() — static, returns QIcon by value (sret).
    /// The fallback when the declared tray icon cannot be decoded.
    #[link_name = "_ZN12QApplication10windowIconEv"]
    pub fn QApplication_windowIcon(ret: *mut QIcon);

    /// QAction::setToolTip(const QString&) — hover help for a tray entry.
    #[link_name = "_ZN7QAction10setToolTipERK7QString"]
    pub fn QAction_setToolTip(this: *mut QAction, tip: *const QString);
}
