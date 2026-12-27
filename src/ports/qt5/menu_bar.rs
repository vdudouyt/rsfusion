//! Native `QMenuBar` installation for `<MenuBar>` roots.
//!
//! The bar is created once per main window; the entries are copied into native
//! `QMenu`/`QAction` objects. A triggered action fires `Event::MenuAction` on
//! the view root, so menu and toolbar actions share one dispatch path.
//!
//! The item translation lives here rather than in the shared menu populator so
//! menu-bar entries can carry per-action tooltips, which Qt only shows when the
//! owning menu enables them.

use super::qmini::*;
use super::Qt5Backend;
use crate::menu::{MenuBarEntry, MenuItem};
use crate::tree::{EltId, Event};

pub(super) unsafe fn install(backend: &mut Qt5Backend, root: EltId, entries: &[MenuBarEntry]) {
    if backend.main_window.is_null() || entries.is_empty() {
        return;
    }
    let bar = backend.alloc_child::<QMenuBar>();
    QMenuBar_init(bar, backend.main_window as *mut QWidget);
    QMainWindow_setMenuBar(backend.main_window as *mut QMainWindow, bar);

    for entry in entries {
        let title = QString::from_str(&entry.label);
        let menu = QMenuBar_addMenu(bar, &title);
        if menu.is_null() {
            continue;
        }
        // Qt hides action tooltips in menus unless the menu opts in.
        QMenu_setToolTipsVisible(menu, true);
        populate_menu(backend, menu, &entry.items, root);
    }
}

/// Fill `menu` from `items`, recursing into submenus. Actions are fired on
/// `root`; a submenu's own action only opens the child menu.
unsafe fn populate_menu(
    backend: &mut Qt5Backend,
    menu: *mut QMenu,
    items: &[MenuItem],
    root: EltId,
) {
    let self_ptr: *mut Qt5Backend = backend;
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
            QMenu_setToolTipsVisible(submenu, true);
            let sub_action = QMenu_menuAction(submenu);
            if !sub_action.is_null() {
                apply_common(self_ptr, sub_action, item);
            }
            populate_menu(&mut *self_ptr, submenu, &item.children, root);
            continue;
        }

        // An entry with nothing to show (no label, icon, tooltip, shortcut,
        // state or action) would only add an empty row.
        let has_action = item
            .action
            .as_deref()
            .map_or(false, |name| !name.is_empty());
        if item.label.is_empty()
            && !has_action
            && item.icon.is_none()
            && item.tooltip.is_none()
            && item.shortcut.is_none()
            && item.checked.is_none()
        {
            continue;
        }

        let text = QString::from_str(&item.label);
        let action = QMenu_addAction(menu, &text);
        if action.is_null() {
            continue;
        }
        apply_common(self_ptr, action, item);

        if let Some(shortcut) = item
            .shortcut
            .as_deref()
            .filter(|s| !s.is_empty())
            .and_then(super::parse_shortcut_spec)
        {
            let seq = (*self_ptr).alloc_child::<QKeySequence>();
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

        // Empty action names are not routable; never connect them.
        if !has_action {
            continue;
        }
        let action_name = item.action.clone().unwrap_or_default();
        connect_action_triggered(action, move || {
            (&mut *self_ptr).fire_event(root, Event::MenuAction(action_name.clone()));
        });
    }
}

/// Icon and tooltip, shared by plain actions and a submenu's menu action.
unsafe fn apply_common(backend: *mut Qt5Backend, action: *mut QAction, item: &MenuItem) {
    if let Some(name) = item.icon.as_deref().filter(|name| !name.is_empty()) {
        let mut icon = (*backend).make_icon(name);
        QAction_setIcon(action, &icon);
        QIcon_destroy(&mut icon);
    }
    if let Some(tooltip) = item.tooltip.as_deref().filter(|tip| !tip.is_empty()) {
        let text = QString::from_str(tooltip);
        QAction_setToolTipText(action, &text);
    }
}
