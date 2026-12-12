//! Native `NSApp.mainMenu` installation for `<MenuBar>` roots.
//!
//! macOS expects a menu bar to start with an application menu, so a leading
//! menu named after the app is synthesised with a single `Quit` item that
//! reports the opaque action string `"quit"`. Every declared `MenuBarEntry`
//! becomes one `NSMenu` under it; actions fire [`Event::MenuAction`] on the
//! view root, the same dispatch path the Qt5 port uses.
//!
//! AppKit does not use `&` mnemonic markers, so they are stripped from labels
//! before they reach `NSMenuItem`; `&&` still produces a literal ampersand.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::sel;
use objc2_app_kit::{
    NSControlStateValueOff, NSControlStateValueOn, NSEventModifierFlags, NSMenu, NSMenuItem,
    NSRunningApplication,
};
use objc2_foundation::MainThreadMarker;

use super::super::support::ns_string;
use super::super::AppKitBackend;
use super::{image_for_icon, keep, parse_key_equivalent, store_menu, ActionTarget};
use crate::menu::{MenuBarEntry, MenuItem};
use crate::tree::EltId;

/// The action a menu-bar Quit item reports. Action strings are opaque to the
/// port, so this is the same `"quit"` the demos already handle.
const QUIT_ACTION: &str = "quit";

/// Install the application menu when the view declared no `<MenuBar>`.
///
/// Every macOS application is expected to own at least the app menu, and its
/// Quit item is what makes Command-Q work. The action is the standard
/// `terminate:`, sent down the responder chain to `NSApplication`, so it does
/// not depend on the view handling a `"quit"` action string.
pub(crate) fn install_default(backend: &mut AppKitBackend) {
    if backend.app.mainMenu().is_some() {
        return;
    }
    let mtm = backend.mtm();
    let app_name = NSRunningApplication::currentApplication()
        .localizedName()
        .map(|name| name.to_string())
        .unwrap_or_else(|| "Rsfusion".to_string());

    let main_menu = NSMenu::new(mtm);
    main_menu.setAutoenablesItems(false);
    let app_item = NSMenuItem::new(mtm);
    app_item.setTitle(&ns_string(&app_name));
    let app_menu = NSMenu::new(mtm);
    app_menu.setTitle(&ns_string(&app_name));
    app_menu.setAutoenablesItems(false);

    let quit = NSMenuItem::new(mtm);
    quit.setTitle(&ns_string(&format!("Quit {app_name}")));
    // SAFETY: `terminate:` is implemented by `NSApplication`; the nil target
    // lets AppKit walk the responder chain to it.
    unsafe { quit.setAction(Some(sel!(terminate:))) };
    quit.setKeyEquivalent(&ns_string("q"));
    quit.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
    app_menu.addItem(&quit);

    app_item.setSubmenu(Some(&app_menu));
    main_menu.addItem(&app_item);
    backend.app.setMainMenu(Some(&main_menu));
    keep(main_menu);
}

pub(crate) fn install(backend: &mut AppKitBackend, root: EltId, entries: &[MenuBarEntry]) {
    if entries.is_empty() {
        return;
    }
    let mtm = backend.mtm();
    let targets = RefCell::new(Vec::new());

    let main_menu = NSMenu::new(mtm);
    // Menu items use explicit target/action pairs; automatic enabling would
    // also try to validate the synthetic Quit item against the responder
    // chain, which a bare AppKit process does not have.
    main_menu.setAutoenablesItems(false);

    let app_name = NSRunningApplication::currentApplication()
        .localizedName()
        .map(|name| name.to_string())
        .unwrap_or_else(|| "Rsfusion".to_string());

    // The mandatory application menu.
    let app_item = NSMenuItem::new(mtm);
    app_item.setTitle(&ns_string(&app_name));
    let app_menu = NSMenu::new(mtm);
    app_menu.setTitle(&ns_string(&app_name));
    app_menu.setAutoenablesItems(false);
    let quit = NSMenuItem::new(mtm);
    quit.setTitle(&ns_string(&format!("Quit {app_name}")));
    let target = ActionTarget::new(backend as *mut AppKitBackend, root, QUIT_ACTION.to_string());
    unsafe {
        quit.setTarget(Some(&target));
        quit.setAction(Some(sel!(fire:)));
    }
    quit.setKeyEquivalent(&ns_string("q"));
    quit.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
    app_menu.addItem(&quit);
    app_item.setSubmenu(Some(&app_menu));
    main_menu.addItem(&app_item);
    targets.borrow_mut().push(target);

    for entry in entries {
        let item = NSMenuItem::new(mtm);
        item.setTitle(&ns_string(&display_label(&entry.label)));
        let menu = NSMenu::new(mtm);
        menu.setTitle(&ns_string(&display_label(&entry.label)));
        menu.setAutoenablesItems(false);
        populate(
            backend as *mut AppKitBackend,
            mtm,
            &menu,
            &entry.items,
            root,
            &targets,
        );
        item.setSubmenu(Some(&menu));
        main_menu.addItem(&item);
    }

    backend.app.setMainMenu(Some(&main_menu));
    store_menu(root, main_menu);
    for target in targets.into_inner() {
        keep(target);
    }
}

/// Turn a Qt-style mnemonic label into the text AppKit should display.
fn display_label(label: &str) -> String {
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
    out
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
            native.setTitle(&ns_string(&display_label(&item.label)));
            decorate(mtm, &native, item);
            let submenu = NSMenu::new(mtm);
            submenu.setTitle(&ns_string(&display_label(&item.label)));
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
        native.setTitle(&ns_string(&display_label(&item.label)));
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

/// The parts a submenu's own item and a leaf share: image and hover help.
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
