//! Minimal FFI surface for `QToolBar`.
//!
//! `QToolBar` is a `QWidget`, so title/icon/visibility go through the existing
//! `QWidget` bindings; only the class's own entry points are declared here.

use super::menu::QAction;
use super::strings::QString;
use super::types::*;
use super::widget::QWidget;
use super::window::QMainWindow;
use std::os::raw::c_int;

#[repr(C, align(8))]
pub struct QToolBar {
    _data: [u8; SIZEOF_QTOOLBAR],
}

extern "C" {

    // ---- QToolBar ----
    /// QToolBar::QToolBar(QWidget* parent = nullptr)
    #[link_name = "_ZN8QToolBarC1EP7QWidget"]
    pub fn QToolBar_init(this: *mut QToolBar, parent: *mut QWidget);

    /// QToolBar::addAction(const QString& text) -> QAction*
    /// The returned action is owned by the toolbar; properties (icon, tooltip,
    /// shortcut, checkable state) are applied to it through the QAction FFI.
    #[link_name = "_ZN8QToolBar9addActionERK7QString"]
    pub fn QToolBar_addAction(this: *mut QToolBar, text: *const QString) -> *mut QAction;

    /// QToolBar::addSeparator() -> QAction*
    #[link_name = "_ZN8QToolBar12addSeparatorEv"]
    pub fn QToolBar_addSeparator(this: *mut QToolBar) -> *mut QAction;

    // ---- QMainWindow ----
    /// QMainWindow::addToolBar(Qt::ToolBarArea area, QToolBar* toolbar) —
    /// parents the bar to the window and places it in the requested area.
    #[link_name = "_ZN11QMainWindow10addToolBarEN2Qt11ToolBarAreaEP8QToolBar"]
    pub fn QMainWindow_addToolBar(this: *mut QMainWindow, area: c_int, toolbar: *mut QToolBar);
}
