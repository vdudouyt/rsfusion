//! Native Haiku window chrome: menu bar, toolbars and tray fallback.
//!
//! All three build native libbe controls through the C++ shim. Actions fire
//! `Event::MenuAction(action)` on the view root key, and menu/toolbar/tray
//! shortcuts register into the shared per-window accelerator registry so a key
//! combination fires at most once.

use super::ffi;
use super::support;
use crate::menu::{MenuBarEntry, MenuItem};
use crate::toolbar::ToolBarConfig;
use crate::tray::TrayIconConfig;
use std::os::raw::c_char;

fn plain_label(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '&' {
            if chars.peek() == Some(&'&') {
                out.push('&');
                chars.next();
            }
        } else {
            out.push(ch);
        }
    }
    support::sanitize_label(&out)
}

fn icon_bytes(name: Option<&str>) -> Option<&'static [u8]> {
    let name = name.filter(|n| !n.is_empty())?;
    crate::icon::icon_bytes(name)
}

fn item_is_empty(item: &MenuItem) -> bool {
    let has_action = item
        .action
        .as_deref()
        .map_or(false, |name| !name.is_empty());
    item.label.is_empty()
        && !has_action
        && item.icon.is_none()
        && item.tooltip.is_none()
        && item.shortcut.is_none()
        && item.checked.is_none()
}

fn icon_ptr(data: Option<&[u8]>) -> (*const u8, i32) {
    match data {
        Some(bytes) if !bytes.is_empty() => (bytes.as_ptr(), bytes.len() as i32),
        _ => (std::ptr::null(), 0),
    }
}

unsafe fn populate_menu(menu: u64, window: u64, root: u64, items: &[MenuItem]) {
    for item in items {
        if item.separator {
            ffi::rsf_haiku_menu_add_separator(menu);
            continue;
        }
        if !item.children.is_empty() {
            let label = support::cstring(&plain_label(&item.label));
            let submenu = ffi::rsf_haiku_menu_create(window, root, label.as_ptr());
            populate_menu(submenu, window, root, &item.children);
            ffi::rsf_haiku_menu_add_submenu(menu, submenu);
            continue;
        }
        if item_is_empty(item) {
            continue;
        }
        let label = support::cstring(&plain_label(&item.label));
        let action = support::cstring(&support::sanitize_label(
            item.action.as_deref().unwrap_or(""),
        ));
        let shortcut = support::parse_shortcut(item.shortcut.as_deref());
        let tooltip = support::cstring(item.tooltip.as_deref().unwrap_or(""));
        let checked = item
            .checked
            .map(|value| if value { 1 } else { 0 })
            .unwrap_or(-1);
        let bytes = icon_bytes(item.icon.as_deref());
        let (ptr, len) = icon_ptr(bytes);
        ffi::rsf_haiku_menu_add_item(
            menu,
            window,
            root,
            label.as_ptr(),
            action.as_ptr(),
            checked,
            &shortcut,
            tooltip.as_ptr(),
            ptr,
            len,
        );
    }
}

pub(super) fn install_menu_bar(window: u64, root_key: u64, entries: &[MenuBarEntry]) {
    if window == 0 || root_key == 0 || entries.is_empty() {
        return;
    }
    unsafe {
        let bar = ffi::rsf_haiku_menubar_begin(window);
        if bar == 0 {
            return;
        }
        for entry in entries {
            let label = support::cstring(&plain_label(&entry.label));
            let menu = ffi::rsf_haiku_menu_create(window, root_key, label.as_ptr());
            if menu == 0 {
                continue;
            }
            populate_menu(menu, window, root_key, &entry.items);
            ffi::rsf_haiku_menubar_add_menu(bar, menu);
        }
        ffi::rsf_haiku_menubar_end(window, bar);
    }
}

pub(super) fn install_tool_bar(window: u64, root_key: u64, config: &ToolBarConfig) {
    if window == 0 || root_key == 0 {
        return;
    }
    unsafe {
        let label = support::cstring(&plain_label(&config.label));
        let position = support::cstring(&config.position);
        let bar_icon = icon_bytes(config.icon.as_deref());
        let (ip, il) = icon_ptr(bar_icon);
        let toolbar = ffi::rsf_haiku_toolbar_begin(
            window,
            root_key,
            label.as_ptr(),
            position.as_ptr(),
            if config.hidden { 1 } else { 0 },
            ip,
            il,
        );
        if toolbar == 0 {
            return;
        }
        for item in &config.items {
            if item.separator {
                ffi::rsf_haiku_toolbar_add_separator(toolbar);
                continue;
            }
            if item_is_empty(item) {
                continue;
            }
            let text = support::cstring(&plain_label(&item.label));
            let action = support::cstring(&support::sanitize_label(
            item.action.as_deref().unwrap_or(""),
        ));
            let shortcut_label =
                support::cstring(item.shortcut.as_deref().unwrap_or(""));
            let shortcut = support::parse_shortcut(item.shortcut.as_deref());
            let tooltip =
                support::cstring(item.tooltip.as_deref().unwrap_or(""));
            let checked = item
                .checked
                .map(|value| if value { 1 } else { 0 })
                .unwrap_or(-1);
            let bytes = icon_bytes(item.icon.as_deref());
            let (ptr, len) = icon_ptr(bytes);
            ffi::rsf_haiku_toolbar_add_item(
                toolbar,
                window,
                root_key,
                text.as_ptr(),
                action.as_ptr(),
                checked,
                shortcut_label.as_ptr(),
                &shortcut,
                tooltip.as_ptr(),
                ptr,
                len,
            );
        }
        ffi::rsf_haiku_toolbar_end(toolbar);
    }
}

pub(super) fn install_tray_icon(window: u64, root_key: u64, config: &TrayIconConfig) {
    if window == 0 || root_key == 0 {
        return;
    }
    unsafe {
        let tooltip = support::cstring(&config.tooltip);
        let icon = icon_bytes(config.icon.as_deref());
        let (ptr, len) = icon_ptr(icon);
        let tray =
            ffi::rsf_haiku_tray_begin(window, root_key, ptr, len, tooltip.as_ptr());
        if tray == 0 {
            return;
        }
        for item in &config.items {
            if item.separator {
                ffi::rsf_haiku_tray_add_separator(tray);
                continue;
            }
            if item_is_empty(item) {
                continue;
            }
            let label = support::cstring(&plain_label(&item.label));
            let action = support::cstring(&support::sanitize_label(
            item.action.as_deref().unwrap_or(""),
        ));
            let shortcut = support::parse_shortcut(item.shortcut.as_deref());
            let checked = item
                .checked
                .map(|value| if value { 1 } else { 0 })
                .unwrap_or(-1);
            let bytes = icon_bytes(item.icon.as_deref());
            let (iptr, ilen) = icon_ptr(bytes);
            ffi::rsf_haiku_tray_add_item(
                tray,
                window,
                root_key,
                label.as_ptr(),
                action.as_ptr(),
                checked,
                &shortcut,
                iptr,
                ilen,
            );
        }
        ffi::rsf_haiku_tray_end(tray, if config.visible { 1 } else { 0 });
    }
}

#[allow(dead_code)]
fn _unused(_: *const c_char) {}
