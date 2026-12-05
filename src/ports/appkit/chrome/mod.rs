//! Window chrome: the application menu bar, the window toolbar, the status-bar
//! (tray) item and the global keyboard shortcuts.
//!
//! All four are native AppKit objects that live as long as the application, not
//! as long as any one widget. The backend therefore has no widget to hang them
//! off, and instead keeps them in [`ChromeState`], a thread-local side table
//! keyed by the view root. AppKit's `target` and `delegate` properties are
//! weak, so the same table also retains every target/delegate object; dropping
//! one while a menu action is on the stack would deallocate live `self`.
//!
//! Dispatch is shared with the rest of the port: a menu, toolbar or tray action
//! fires [`Event::MenuAction`] and a shortcut fires [`Event::Shortcut`] on the
//! root node, exactly like the Qt5 port.

pub(super) mod menu_bar;
pub(super) mod shortcuts;
pub(super) mod tool_bar;
pub(super) mod tray;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AnyThread, DefinedClass, Message};
use objc2_app_kit::{NSEventModifierFlags, NSImage, NSMenu, NSStatusBar, NSStatusItem, NSToolbar};
use objc2_foundation::{MainThreadMarker, NSData, NSObject, NSObjectProtocol};

use super::AppKitBackend;
use crate::shortcut::Key;
use crate::tree::{EltId, Event};

/// Everything the chrome layer has to keep alive, keyed by view root.
#[derive(Default)]
struct ChromeState {
    menus: HashMap<EltId, Retained<NSMenu>>,
    toolbars: HashMap<EltId, Retained<NSToolbar>>,
    trays: HashMap<EltId, Retained<NSStatusItem>>,
    /// Targets and delegates handed to AppKit. The properties that point at
    /// them are weak, so this table is what actually owns them.
    retained: Vec<Retained<AnyObject>>,
    /// The token returned by `NSEvent`'s local key monitor. Installing a
    /// monitor twice would double-fire every shortcut, so the second install
    /// only replaces the bindings.
    key_monitor: Option<Retained<AnyObject>>,
}

thread_local! {
    static CHROME: RefCell<ChromeState> = RefCell::new(ChromeState::default());
}

/// Keep an AppKit target or delegate alive for the rest of the process.
pub(super) fn keep<T: Message>(object: Retained<T>) {
    // SAFETY: every object is a valid `AnyObject`; the table only provides
    // ownership, it never hands the object back out under the wrong type.
    let object: Retained<AnyObject> = unsafe { Retained::cast_unchecked(object) };
    CHROME.with(|chrome| chrome.borrow_mut().retained.push(object));
}

pub(super) fn store_menu(root: EltId, menu: Retained<NSMenu>) {
    CHROME.with(|chrome| {
        chrome.borrow_mut().menus.insert(root, menu);
    });
}

pub(super) fn store_toolbar(root: EltId, toolbar: Retained<NSToolbar>) {
    CHROME.with(|chrome| {
        chrome.borrow_mut().toolbars.insert(root, toolbar);
    });
}

pub(super) fn store_tray(root: EltId, item: Retained<NSStatusItem>) {
    CHROME.with(|chrome| {
        chrome.borrow_mut().trays.insert(root, item);
    });
}

/// Remember the local key monitor. Only the first one is installed; see
/// [`shortcuts::install`].
pub(super) fn store_key_monitor(token: Retained<AnyObject>) {
    CHROME.with(|chrome| {
        chrome.borrow_mut().key_monitor = Some(token);
    });
}

pub(super) fn has_key_monitor() -> bool {
    CHROME.with(|chrome| chrome.borrow().key_monitor.is_some())
}

/// Tear down the chrome that has a visible, user-facing lifetime.
///
/// Only the status items are removed: `quit` can itself be invoked from a
/// status-item action, so dropping the target objects that are currently on
/// the stack would free `self` mid-call. The menu bar, toolbar, targets and
/// key monitor are left for the process to reclaim.
pub(super) fn shutdown() {
    CHROME.with(|chrome| {
        let mut chrome = chrome.borrow_mut();
        let bar = NSStatusBar::systemStatusBar();
        for (_, item) in chrome.trays.drain() {
            bar.removeStatusItem(&item);
        }
    });
}

/// Decode an embedded icon (`crate::icon`) into an `NSImage`.
pub(super) fn image_for_icon(mtm: MainThreadMarker, name: &str) -> Option<Retained<NSImage>> {
    if name.is_empty() {
        return None;
    }
    let bytes = crate::icon::icon_bytes(name)?;
    let data = NSData::with_bytes(bytes);
    NSImage::initWithData(mtm.alloc(), &data)
}

/// The instance data of an action target: where the event goes and which
/// action string to report.
pub(super) struct ActionIvars {
    backend: Cell<usize>,
    root: EltId,
    action: String,
}

define_class!(
    /// The `fire:` target shared by menu items, toolbar buttons and tray-menu
    /// items. The action string is opaque to the port; it is handed straight
    /// back to the view.
    // SAFETY: `NSObject` has no subclassing requirements and this class has no
    // `Drop` beyond its `String` ivar; AppKit messages it from the main thread
    // only.
    #[unsafe(super(NSObject))]
    #[ivars = ActionIvars]
    pub(super) struct ActionTarget;

    impl ActionTarget {
        #[unsafe(method(fire:))]
        fn fire(&self, _sender: &AnyObject) {
            // Clone first: firing may quit the application and (in principle)
            // release the last handle to this object.
            let action = self.ivars().action.clone();
            let root = self.ivars().root;
            let backend = self.ivars().backend.get();
            if backend == 0 {
                return;
            }
            unsafe {
                (*(backend as *mut AppKitBackend)).fire_event(root, Event::MenuAction(action));
            }
        }
    }

    unsafe impl NSObjectProtocol for ActionTarget {}
);

impl ActionTarget {
    pub(super) fn new(backend: *mut AppKitBackend, root: EltId, action: String) -> Retained<Self> {
        let ivars = ActionIvars {
            backend: Cell::new(backend as usize),
            root,
            action,
        };
        let this = Self::alloc().set_ivars(ivars);
        unsafe { msg_send![super(this), init] }
    }
}

/// A menu/toolbar key equivalent decoded from the portable `"Ctrl+Shift+O"`
/// spelling that [`crate::shortcut`] uses.
pub(super) struct KeyEquivalent {
    pub(super) key: String,
    pub(super) modifiers: NSEventModifierFlags,
}

/// Parse `"Ctrl+O"`, `"Alt+F4"`, `"Shift+Z"`, `"Meta+Q"` into an AppKit key
/// equivalent.
///
/// The framework's `Ctrl` is the macOS Command key, matching Qt's portable
/// `QKeySequence` mapping; `Meta`/`Cmd` are accepted as synonyms. Apple's
/// option key is `Alt`. The returned key is lower-cased for letters so AppKit
/// can display it as the usual unshifted glyph while the Shift bit carries the
/// actual modifier.
pub(super) fn parse_key_equivalent(text: &str) -> Option<KeyEquivalent> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }

    let mut parts: Vec<&str> = text.split('+').collect();
    // `"Ctrl++"` splits into ["Ctrl", "", ""]: the trailing plus is the key,
    // not an empty segment.
    let key_text = if parts.len() > 1 && parts.last() == Some(&"") {
        parts.pop();
        parts.pop();
        "+"
    } else {
        parts.pop()?
    };
    let key = Key::parse(key_text)?;

    let mut modifiers = NSEventModifierFlags::empty();
    for part in parts {
        match part.trim() {
            "Ctrl" | "Control" | "Cmd" | "Command" | "Meta" => {
                modifiers.insert(NSEventModifierFlags::Command);
            }
            "Alt" | "Option" => {
                modifiers.insert(NSEventModifierFlags::Option);
            }
            "Shift" => {
                modifiers.insert(NSEventModifierFlags::Shift);
            }
            // Unknown modifier names are ignored, as Qt's portable parser
            // does; the key itself is what routes the action.
            _ => {}
        }
    }

    Some(KeyEquivalent {
        key: key_equivalent_string(key),
        modifiers,
    })
}

/// The single character AppKit expects in `setKeyEquivalent:`.
///
/// Non-character keys use the AppKit function-key code points (`NSUpArrow…`,
/// `NSF1…`), not the hardware key codes the event monitor matches on.
fn key_equivalent_string(key: Key) -> String {
    match key {
        Key::Char(c) => {
            if c.is_ascii_uppercase() {
                c.to_ascii_lowercase().to_string()
            } else {
                c.to_string()
            }
        }
        Key::Delete => "\u{7f}".to_string(),
        Key::Escape => "\u{1b}".to_string(),
        Key::Enter => "\r".to_string(),
        Key::Tab => "\t".to_string(),
        Key::Backspace => "\u{8}".to_string(),
        Key::Insert => "\u{f727}".to_string(),
        Key::Home => "\u{f729}".to_string(),
        Key::End => "\u{f72b}".to_string(),
        Key::PageUp => "\u{f72c}".to_string(),
        Key::PageDown => "\u{f72d}".to_string(),
        Key::Left => "\u{f702}".to_string(),
        Key::Right => "\u{f703}".to_string(),
        Key::Up => "\u{f700}".to_string(),
        Key::Down => "\u{f701}".to_string(),
        Key::F1 => "\u{f704}".to_string(),
        Key::F2 => "\u{f705}".to_string(),
        Key::F3 => "\u{f706}".to_string(),
        Key::F4 => "\u{f707}".to_string(),
        Key::F5 => "\u{f708}".to_string(),
        Key::F6 => "\u{f709}".to_string(),
        Key::F7 => "\u{f70a}".to_string(),
        Key::F8 => "\u{f70b}".to_string(),
        Key::F9 => "\u{f70c}".to_string(),
        Key::F10 => "\u{f70d}".to_string(),
        Key::F11 => "\u{f70e}".to_string(),
        Key::F12 => "\u{f70f}".to_string(),
    }
}
