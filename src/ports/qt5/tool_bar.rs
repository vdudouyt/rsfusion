//! Native `QToolBar` installation for `<ToolBar>` roots.
//!
//! The bar is created once per main window and parented to it, so Qt keeps it
//! alive with the window. Its items become native `QAction`s that fire
//! `Event::MenuAction` on the view root — the same dispatch path a menu bar,
//! context menu or tray menu uses. No stylesheets are involved: the toolbar
//! keeps Qt's native look.

use super::qmini::*;
use super::Qt5Backend;
use crate::menu::MenuItem;
use crate::toolbar::ToolBarConfig;
use crate::tree::{EltId, Event};
use std::os::raw::c_int;

pub(super) fn install(backend: &mut Qt5Backend, root: EltId, config: &ToolBarConfig) {
    if backend.main_window.is_null() {
        return;
    }
    unsafe { install_unsafe(backend, root, config) }
}

unsafe fn install_unsafe(backend: &mut Qt5Backend, root: EltId, config: &ToolBarConfig) {
    let bar = backend.alloc_child::<QToolBar>();
    QToolBar_init(bar, backend.main_window as *mut QWidget);

    // QMainWindow's toolbar context menu labels an entry with windowTitle().
    let title = QString::from_str(&config.label);
    QWidget_setWindowTitle(bar as *mut QWidget, &title);

    if let Some(name) = config.icon.as_deref().filter(|name| !name.is_empty()) {
        let mut icon = backend.make_icon(name);
        QWidget_setWindowIcon(bar as *mut QWidget, &icon);
        // Qt copied the icon; the local value is ours to release.
        QIcon_destroy(&mut icon);
    }

    // Who: `addToolBar` reparents the bar into the window's toolbar area.
    QMainWindow_addToolBar(
        backend.main_window as *mut QMainWindow,
        toolbar_area(&config.position),
        bar,
    );

    let self_ptr: *mut Qt5Backend = backend;
    populate_bar(self_ptr, bar, &config.items, root);

    if config.hidden {
        QWidget_hide(bar as *mut QWidget);
    } else {
        QWidget_show(bar as *mut QWidget);
    }
}

/// `Qt::ToolBarArea` from the declared `position`; anything unknown is top.
///
/// Qt's values are Left=0x1, Right=0x2, Top=0x4, Bottom=0x8. The 16/32 from
/// the original sketch are not valid `Qt::ToolBarArea` flags (the mask is
/// 0xf), so they are deliberately not used: passing them would leave the bar
/// with `NoToolBarArea` and unplaced.
fn toolbar_area(position: &str) -> c_int {
    match position {
        "bottom" => 0x8,
        "left" => 0x1,
        "right" => 0x2,
        _ => 0x4,
    }
}

/// Copy `items` onto `bar`, connecting each action back to the view root.
unsafe fn populate_bar(
    self_ptr: *mut Qt5Backend,
    bar: *mut QToolBar,
    items: &[MenuItem],
    root: EltId,
) {
    for item in items {
        if item.separator {
            QToolBar_addSeparator(bar);
            continue;
        }

        // An entry with nothing to show would only add an empty button.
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
        let action = QToolBar_addAction(bar, &text);
        if action.is_null() {
            continue;
        }

        if let Some(name) = item.icon.as_deref().filter(|name| !name.is_empty()) {
            let mut icon = (&*self_ptr).make_icon(name);
            QAction_setIcon(action, &icon);
            QIcon_destroy(&mut icon);
        }
        if let Some(tooltip) = item.tooltip.as_deref().filter(|tip| !tip.is_empty()) {
            let text = QString::from_str(tooltip);
            QAction_setToolTipText(action, &text);
        }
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
