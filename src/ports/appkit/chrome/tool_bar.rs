//! Native `NSToolbar` installation for `<ToolBar>` roots.
//!
//! The toolbar is attached to the main window and fed by an
//! `NSToolbarDelegate`. Each `ToolBarConfig` entry becomes one toolbar item;
//! actions fire [`Event::MenuAction`] on the view root through the same
//! [`ActionTarget`] the menu bar uses.
//!
//! AppKit only has one toolbar position: inside the window's title bar at the
//! top. `ToolBarConfig.position` therefore cannot move it: `"bottom"`,
//! `"left"` and `"right"` are accepted without an error but stay top-aligned,
//! unlike Qt5's `QMainWindow::addToolBar(area, …)`.
//!
//! Separator entries use `NSToolbarSpaceItemIdentifier`, a system identifier
//! the toolbar synthesises itself when the delegate returns `nil`. (The older
//! `NSToolbarSeparatorItemIdentifier` is deprecated and ignored on every
//! supported macOS, so a fixed gap is the closest native equivalent of Qt's
//! `QToolBar::addSeparator`.)

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSButton, NSButtonType, NSCellImagePosition, NSControlStateValueOff, NSControlStateValueOn,
    NSToolbar, NSToolbarDelegate, NSToolbarDisplayMode, NSToolbarItem, NSToolbarItemIdentifier,
    NSToolbarSpaceItemIdentifier, NSWindowToolbarStyle,
};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSString};

use super::super::support::ns_string;
use super::super::AppKitBackend;
use super::{image_for_icon, keep, parse_key_equivalent, store_toolbar, ActionTarget};
use crate::menu::MenuItem;
use crate::toolbar::ToolBarConfig;
use crate::tree::EltId;

/// One toolbar row, already flattened to what the delegate needs.
struct ToolbarEntry {
    identifier: String,
    label: String,
    tooltip: Option<String>,
    icon: Option<String>,
    shortcut: Option<String>,
    checked: Option<bool>,
    action: Option<String>,
    separator: bool,
}

struct ToolbarIvars {
    backend: Cell<usize>,
    root: EltId,
    entries: Vec<ToolbarEntry>,
    /// `NSButton.target` is weak, so the delegate owns the action targets.
    targets: RefCell<Vec<Retained<AnyObject>>>,
}

define_class!(
    /// Supplies the toolbar's item list and builds one item per identifier.
    // SAFETY: `NSToolbarDelegate` requires main-thread-only use, which the
    // class declares. Ivar contents are plain Rust values plus retained
    // targets; there is no `Drop` that calls back into AppKit.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ToolbarIvars]
    struct ToolbarDelegate;

    impl ToolbarDelegate {
        #[unsafe(method_id(toolbarAllowedItemIdentifiers:))]
        fn allowed_identifiers(
            &self,
            _toolbar: &NSToolbar,
        ) -> Retained<NSArray<NSToolbarItemIdentifier>> {
            identifier_array(&self.ivars().entries)
        }

        #[unsafe(method_id(toolbarDefaultItemIdentifiers:))]
        fn default_identifiers(
            &self,
            _toolbar: &NSToolbar,
        ) -> Retained<NSArray<NSToolbarItemIdentifier>> {
            identifier_array(&self.ivars().entries)
        }

        #[unsafe(method_id(toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:))]
        fn item_for_identifier(
            &self,
            _toolbar: &NSToolbar,
            identifier: &NSToolbarItemIdentifier,
            _will_be_inserted: bool,
        ) -> Option<Retained<NSToolbarItem>> {
            // The `method_id` macro wraps the body itself, so early exits and
            // `?` must live in a closure of their own to keep the outer
            // expression's type `Option<Retained<…>>`.
            (|| -> Option<Retained<NSToolbarItem>> {
                let ivars = self.ivars();
                let identifier = identifier.to_string();
                let entry = ivars.entries.iter().find(|e| e.identifier == identifier)?;
                // Standard identifiers are synthesised by NSToolbar itself.
                if entry.separator {
                    return None;
                }

                let mtm = MainThreadMarker::new().expect("toolbar delegate runs on the main thread");
                let title = ns_string(&entry.label);

                // A button is used as the item's view so a toolbar with no icons
                // still shows its labels and can show a checked toggle.
                let button = unsafe {
                    NSButton::buttonWithTitle_target_action(
                        &title,
                        None,
                        None,
                        mtm,
                    )
                };
                if entry.checked.is_some() {
                    button.setButtonType(NSButtonType::PushOnPushOff);
                    button.setState(if entry.checked == Some(true) {
                        NSControlStateValueOn
                    } else {
                        NSControlStateValueOff
                    });
                }
                if let Some(name) = entry.icon.as_deref() {
                    if let Some(image) = image_for_icon(mtm, name) {
                        button.setImage(Some(&image));
                        button.setImagePosition(NSCellImagePosition::ImageLeft);
                    }
                }
                if let Some(tooltip) = entry.tooltip.as_deref().filter(|tip| !tip.is_empty()) {
                    button.setToolTip(Some(&ns_string(tooltip)));
                }
                if let Some(text) = entry.shortcut.as_deref() {
                    if let Some(key) = parse_key_equivalent(text) {
                        button.setKeyEquivalent(&ns_string(&key.key));
                        button.setKeyEquivalentModifierMask(key.modifiers);
                    }
                }

                if let Some(action) = entry.action.as_deref().filter(|name| !name.is_empty()) {
                    let target = ActionTarget::new(
                        ivars.backend.get() as *mut AppKitBackend,
                        ivars.root,
                        action.to_string(),
                    );
                    unsafe {
                        button.setTarget(Some(&target));
                        button.setAction(Some(objc2::sel!(fire:)));
                    }
                    let any: Retained<AnyObject> = unsafe { Retained::cast_unchecked(target) };
                    ivars.targets.borrow_mut().push(any);
                }

                let native =
                    NSToolbarItem::initWithItemIdentifier(mtm.alloc(), &ns_string(&identifier));
                native.setLabel(&title);
                native.setPaletteLabel(&title);
                if let Some(tooltip) = entry.tooltip.as_deref().filter(|tip| !tip.is_empty()) {
                    native.setToolTip(Some(&ns_string(tooltip)));
                }
                native.setView(Some(&button));
                Some(native)
            })()
        }
    }

    unsafe impl NSObjectProtocol for ToolbarDelegate {}
    unsafe impl NSToolbarDelegate for ToolbarDelegate {}
);

impl ToolbarDelegate {
    fn new(
        mtm: MainThreadMarker,
        backend: &AppKitBackend,
        root: EltId,
        entries: Vec<ToolbarEntry>,
    ) -> Retained<Self> {
        let ivars = ToolbarIvars {
            backend: Cell::new(backend as *const AppKitBackend as usize),
            root,
            entries,
            targets: RefCell::new(Vec::new()),
        };
        let this = mtm.alloc::<Self>().set_ivars(ivars);
        unsafe { msg_send![super(this), init] }
    }
}

pub(crate) fn install(backend: &mut AppKitBackend, root: EltId, config: &ToolBarConfig) {
    // AppKit can only attach the toolbar under the title bar. Anything else
    // is still shown there; the comment at the top of the module records why.
    if config.hidden {
        return;
    }
    let mtm = backend.mtm();
    let entries = config
        .items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| entry(index, item))
        .collect::<Vec<_>>();
    if entries.is_empty() {
        return;
    }

    let delegate = ToolbarDelegate::new(mtm, backend, root, entries);
    let identifier = NSString::from_str(&format!("com.widgetlab.toolbar.{}", root.raw()));
    let toolbar = NSToolbar::initWithIdentifier(mtm.alloc(), &identifier);
    toolbar.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // The items are custom buttons that already draw their labels, so the
    // toolbar must not draw a second label underneath them.
    toolbar.setDisplayMode(NSToolbarDisplayMode::IconOnly);

    backend.main_window.setToolbar(Some(&toolbar));
    backend
        .main_window
        .setToolbarStyle(NSWindowToolbarStyle::Unified);

    store_toolbar(root, toolbar);
    keep(delegate);
}

/// Flatten one declared item, or skip it the way the Qt port does.
fn entry(index: usize, item: &MenuItem) -> Option<ToolbarEntry> {
    if item.separator {
        // SAFETY: an immutable framework constant.
        let identifier = unsafe { NSToolbarSpaceItemIdentifier }.to_string();
        return Some(ToolbarEntry {
            identifier,
            label: String::new(),
            tooltip: None,
            icon: None,
            shortcut: None,
            checked: None,
            action: None,
            separator: true,
        });
    }

    let has_action = item.action.as_deref().is_some_and(|name| !name.is_empty());
    if item.label.is_empty()
        && !has_action
        && item.icon.is_none()
        && item.tooltip.is_none()
        && item.shortcut.is_none()
        && item.checked.is_none()
    {
        return None;
    }

    Some(ToolbarEntry {
        identifier: format!("com.widgetlab.toolbar.item.{index}"),
        label: item.label.clone(),
        tooltip: item.tooltip.clone(),
        icon: item.icon.clone(),
        shortcut: item.shortcut.clone(),
        checked: item.checked,
        action: item.action.clone(),
        separator: false,
    })
}

/// Build the identifier array the delegate methods return.
fn identifier_array(entries: &[ToolbarEntry]) -> Retained<NSArray<NSToolbarItemIdentifier>> {
    let identifiers: Vec<Retained<NSString>> = entries
        .iter()
        .map(|entry| NSString::from_str(&entry.identifier))
        .collect();
    let refs: Vec<&NSString> = identifiers.iter().map(|id| &**id).collect();
    NSArray::from_slice(&refs)
}
