//! Native `NSStatusItem` installation for `<TrayIcon>` roots.
//!
//! The item lives in the system status bar for as long as the application
//! runs; [`super::shutdown`] removes it when the app quits. Its button shows
//! the declared icon (or the application icon when the config names none),
//! with the configured tooltip. The item's menu reuses the same [`MenuItem`]
//! translation as the menu bar, and every action fires [`Event::MenuAction`]
//! on the root.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::sel;
use objc2_app_kit::{
    NSControlStateValueOff, NSControlStateValueOn, NSImage, NSMenu, NSMenuItem, NSStatusBar,
    NSVariableStatusItemLength,
};
use objc2_foundation::{MainThreadMarker, NSSize};

use super::super::support::ns_string;
use super::super::AppKitBackend;
use super::{image_for_icon, keep, parse_key_equivalent, store_tray, ActionTarget};
use crate::menu::MenuItem;
use crate::tray::TrayIconConfig;
use crate::tree::EltId;

pub(crate) fn install(backend: &mut AppKitBackend, root: EltId, config: &TrayIconConfig) {
    let mtm = backend.mtm();
    let targets = RefCell::new(Vec::new());

    let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);

    if let Some(button) = item.button(mtm) {
        match resolve_icon(backend, mtm, config.icon.as_deref()) {
            Some(image) => button.setImage(Some(&image)),
            // No embedded icon and no application icon: a short title keeps
            // the status item visible and clickable.
            None => button.setTitle(&ns_string("W")),
        }
        if !config.tooltip.is_empty() {
            button.setToolTip(Some(&ns_string(&config.tooltip)));
        }
    }

    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    populate(
        backend as *mut AppKitBackend,
        mtm,
        &menu,
        &config.items,
        root,
        &targets,
    );
    item.setMenu(Some(&menu));
    item.setVisible(config.visible);

    store_tray(root, item);
    for target in targets.into_inner() {
        keep(target);
    }
}

/// The declared icon, or the application icon scaled to status-bar size.
fn resolve_icon(
    backend: &AppKitBackend,
    mtm: MainThreadMarker,
    name: Option<&str>,
) -> Option<Retained<NSImage>> {
    if let Some(name) = name.filter(|name| !name.is_empty()) {
        if let Some(image) = image_for_icon(mtm, name) {
            return Some(image);
        }
    }

    // Copy through TIFF data so resizing does not change the application's
    // own icon image.
    let icon = backend.app.applicationIconImage()?;
    let data = icon.TIFFRepresentation()?;
    let image = NSImage::initWithData(mtm.alloc(), &data)?;
    image.setSize(NSSize::new(18.0, 18.0));
    Some(image)
}

/// Fill `menu` from `items`, recursing into submenus.
fn populate(
    backend: *mut AppKitBackend,
    mtm: MainThreadMarker,
    menu: &NSMenu,
    items: &[MenuItem],
    root: EltId,
    targets: &RefCell<Vec<Retained<ActionTarget>>>,
) {
    for item in items {
        if item.separator {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
            continue;
        }

        if !item.children.is_empty() {
            let native = NSMenuItem::new(mtm);
            native.setTitle(&ns_string(&item.label));
            decorate(mtm, &native, item);
            let submenu = NSMenu::new(mtm);
            submenu.setTitle(&ns_string(&item.label));
            submenu.setAutoenablesItems(false);
            populate(backend, mtm, &submenu, &item.children, root, targets);
            native.setSubmenu(Some(&submenu));
            menu.addItem(&native);
            continue;
        }

        // An entry with nothing to show would only add an empty row.
        let has_action = item.action.as_deref().is_some_and(|name| !name.is_empty());
        if item.label.is_empty()
            && !has_action
            && item.icon.is_none()
            && item.tooltip.is_none()
            && item.shortcut.is_none()
            && item.checked.is_none()
        {
            continue;
        }

        let native = NSMenuItem::new(mtm);
        native.setTitle(&ns_string(&item.label));
        decorate(mtm, &native, item);

        if let Some(text) = item.shortcut.as_deref() {
            if let Some(key) = parse_key_equivalent(text) {
                native.setKeyEquivalent(&ns_string(&key.key));
                native.setKeyEquivalentModifierMask(key.modifiers);
            }
        }
        if let Some(checked) = item.checked {
            native.setState(if checked {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
        }

        if let Some(action) = item.action.as_deref().filter(|name| !name.is_empty()) {
            let target = ActionTarget::new(backend, root, action.to_string());
            unsafe {
                native.setTarget(Some(&target));
                native.setAction(Some(sel!(fire:)));
            }
            targets.borrow_mut().push(target);
        }
        menu.addItem(&native);
    }
}

fn decorate(mtm: MainThreadMarker, native: &NSMenuItem, item: &MenuItem) {
    if let Some(name) = item.icon.as_deref() {
        if let Some(image) = image_for_icon(mtm, name) {
            native.setImage(Some(&image));
        }
    }
    if let Some(tooltip) = item.tooltip.as_deref().filter(|tip| !tip.is_empty()) {
        native.setToolTip(Some(&ns_string(tooltip)));
    }
}
