//! Native `QSystemTrayIcon` installation for `<TrayIcon>` roots.
//!
//! The icon is parented to the main window (so Qt owns it for as long as the
//! window lives) and carries a `QMenu` built from the declared menu items.
//! Every triggered entry fires `Event::MenuAction` on the view root, the same
//! dispatch path a menu bar or context menu uses.

use super::qmini::*;
use super::Qt5Backend;
use crate::menu::MenuItem;
use crate::tray::TrayIconConfig;
use crate::tree::{EltId, Event};
use std::mem::MaybeUninit;

pub(super) fn install(backend: &mut Qt5Backend, root: EltId, config: &TrayIconConfig) {
    unsafe { install_unsafe(backend, root, config) }
}

unsafe fn install_unsafe(backend: &mut Qt5Backend, root: EltId, config: &TrayIconConfig) {
    let main_window = backend.main_window;

    let tray = backend.alloc_child::<QSystemTrayIcon>();
    QSystemTrayIcon_init(tray, main_window);

    let mut icon = resolve_icon(backend, config.icon.as_deref());
    QSystemTrayIcon_setIcon(tray, &icon);
    // Qt copied the icon; the local value is ours to release.
    QIcon_destroy(&mut icon);

    if !config.tooltip.is_empty() {
        let tooltip = QString::from_str(&config.tooltip);
        QSystemTrayIcon_setToolTip(tray, &tooltip);
    }

    let menu = backend.alloc_child::<QMenu>();
    QMenu_init(menu, main_window as *mut QWidget);
    let self_ptr: *mut Qt5Backend = backend;
    populate_menu(self_ptr, menu, &config.items, root);
    QSystemTrayIcon_setContextMenu(tray, menu);

    // `show()` is an inline wrapper around setVisible(true); headless QPA
    // plugins simply have no tray to host it, which setVisible tolerates.
    if config.visible && QSystemTrayIcon_isSystemTrayAvailable() {
        QSystemTrayIcon_setVisible(tray, true);
    }
}

/// The declared icon, or the application's window icon, or an explicitly empty
/// icon. The result is owned by the caller.
unsafe fn resolve_icon(backend: &Qt5Backend, name: Option<&str>) -> QIcon {
    if let Some(name) = name {
        let mut icon = backend.make_icon(name);
        if !QIcon_isNull(&icon) {
            return icon;
        }
        QIcon_destroy(&mut icon);
    }

    let mut fallback = MaybeUninit::<QIcon>::uninit();
    QApplication_windowIcon(fallback.as_mut_ptr());
    let mut fallback = fallback.assume_init();
    if !QIcon_isNull(&fallback) {
        return fallback;
    }
    QIcon_destroy(&mut fallback);

    let mut empty = MaybeUninit::<QIcon>::uninit();
    QIcon_initEmpty(empty.as_mut_ptr());
    empty.assume_init()
}

/// Copy `items` into `menu`, connecting each action back to the view root.
/// Submenus recurse; each level is added to its parent the same way.
unsafe fn populate_menu(
    self_ptr: *mut Qt5Backend,
    menu: *mut QMenu,
    items: &[MenuItem],
    root: EltId,
) {
    for item in items {
        if item.separator {
            QMenu_addSeparator(menu);
            continue;
        }

        if !item.children.is_empty() {
            let text = QString::from_str(&item.label);
            let submenu = QMenu_addMenu(menu, &text);
            if submenu.is_null() {
                continue;
            }
            let action = QMenu_menuAction(submenu);
            decorate_action(self_ptr, action, item);
            populate_menu(self_ptr, submenu, &item.children, root);
            continue;
        }

        let text = QString::from_str(&item.label);
        let action = QMenu_addAction(menu, &text);
        if action.is_null() {
            continue;
        }
        decorate_action(self_ptr, action, item);

        if let Some(shortcut) = item.shortcut.as_deref().and_then(super::parse_shortcut_spec) {
            let seq = (&*self_ptr).alloc_child::<QKeySequence>();
            let seq_text = QString::from_str(&shortcut);
            QKeySequence_initFromString(seq, &seq_text, 1); // PortableText
            QAction_setShortcut(action, seq);
            // QAction copied it; nothing parents the value type.
            QKeySequence_destroy(seq);
            cpp_operator_delete(seq as *mut u8);
        }

        if let Some(checked) = item.checked {
            QAction_setCheckable(action, true);
            QAction_setChecked(action, checked);
        }

        if let Some(name) = &item.action {
            let action_name = name.clone();
            connect_action_triggered(action, move || {
                (&mut *self_ptr).fire_event(root, Event::MenuAction(action_name.clone()));
            });
        }
    }
}

/// Apply the decoration an item carries to the action that represents it:
/// its icon and its hover tooltip. Checkable state and the trigger signal
/// belong to leaf actions and are applied by `populate_menu`.
unsafe fn decorate_action(self_ptr: *mut Qt5Backend, action: *mut QAction, item: &MenuItem) {
    if action.is_null() {
        return;
    }
    if let Some(name) = &item.icon {
        let mut icon = (&*self_ptr).make_icon(name);
        QAction_setIcon(action, &icon);
        QIcon_destroy(&mut icon);
    }
    if let Some(tooltip) = &item.tooltip {
        let text = QString::from_str(tooltip);
        QAction_setToolTip(action, &text);
    }
}
