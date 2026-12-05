//! The context menu.
//!
//! Qt's `QMenu::exec` is synchronous; AppKit's
//! `popUpMenuPositioningItem:atLocation:inView:` is documented to start the
//! tracking loop and return. The selected item therefore arrives through a
//! target/action object, and dismissal through `NSMenuDelegate`. When the popup
//! returns before the menu has closed, a nested `NSApplication::run` keeps the
//! process alive until `menuDidClose:` calls `stop`; when the popup already
//! tracked the menu to completion that extra loop is skipped. This is the
//! synchronous handshake the port needs to match `QMenu::exec`.

use std::cell::Cell;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSEvent, NSMenu, NSMenuDelegate, NSMenuItem};
use objc2_foundation::{NSObject, NSObjectProtocol};

use super::super::support::ns_string;
use super::super::AppKitBackend;
use crate::menu::MenuItem;

/// Callback state shared between the menu delegate and the caller.
///
/// AppKit keeps `target` and `delegate` weak, so the one object
/// [`MenuDelegate`] is both: it receives the item action and the close
/// notification, and the caller holds the only strong reference.
struct MenuIvars {
    chosen: Rc<Cell<Option<usize>>>,
    closed: Rc<Cell<bool>>,
    waiting: Rc<Cell<bool>>,
}

define_class!(
    /// The target of every item and the menu's delegate for one popup.
    // SAFETY: NSObject has no subclassing requirements; the class declares
    // main-thread-only use, matching NSMenuDelegate's requirement.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = MenuIvars]
    struct MenuDelegate;

    impl MenuDelegate {
        #[unsafe(method(menuItemChosen:))]
        fn item_chosen(&self, sender: &NSMenuItem) {
            if let Ok(index) = usize::try_from(sender.tag()) {
                self.ivars().chosen.set(Some(index));
            }
        }
    }

    unsafe impl NSObjectProtocol for MenuDelegate {}

    impl MenuDelegate {
        #[unsafe(method(menuDidClose:))]
        fn menu_did_close(&self, _menu: &NSMenu) {
            self.ivars().closed.set(true);
            // Only stop the loop this module started. If the popup tracked the
            // menu itself, stopping here would also stop the caller's loop.
            if self.ivars().waiting.get() {
                if let Some(mtm) = MainThreadMarker::new() {
                    NSApplication::sharedApplication(mtm).stop(None);
                }
            }
        }
    }

    unsafe impl NSMenuDelegate for MenuDelegate {}
);

impl MenuDelegate {
    fn new(
        mtm: MainThreadMarker,
    ) -> (
        Retained<Self>,
        Rc<Cell<Option<usize>>>,
        Rc<Cell<bool>>,
        Rc<Cell<bool>>,
    ) {
        let chosen = Rc::new(Cell::new(None));
        let closed = Rc::new(Cell::new(false));
        let waiting = Rc::new(Cell::new(false));
        let this = mtm.alloc::<Self>().set_ivars(MenuIvars {
            chosen: Rc::clone(&chosen),
            closed: Rc::clone(&closed),
            waiting: Rc::clone(&waiting),
        });
        let delegate = unsafe { msg_send![super(this), init] };
        (delegate, chosen, closed, waiting)
    }
}

/// The delegate as the untyped object `setTarget:` expects.
fn as_any(delegate: &MenuDelegate) -> &AnyObject {
    // SAFETY: every Objective-C object is an AnyObject; the cast only erases
    // the concrete class.
    unsafe { &*(delegate as *const MenuDelegate as *const AnyObject) }
}

pub(super) fn show(backend: &AppKitBackend, items: &[MenuItem]) -> Option<usize> {
    let mtm = backend.mtm();
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);

    let (delegate, chosen, closed, waiting) = MenuDelegate::new(mtm);
    menu.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    for (index, item) in items.iter().enumerate() {
        let native = if item.separator {
            NSMenuItem::separatorItem(mtm)
        } else {
            let native = NSMenuItem::new(mtm);
            native.setTitle(&ns_string(&item.label));
            // SAFETY: the delegate outlives the menu and the item's action only
            // reads its own tag; AppKit's target/action properties are weak.
            unsafe {
                native.setTarget(Some(as_any(&delegate)));
                native.setAction(Some(sel!(menuItemChosen:)));
            }
            native.setTag(index as isize);
            native
        };
        menu.addItem(&native);
    }

    // `mouseLocation` is screen-absolute; the menu wants the content view's
    // own coordinate space.
    let screen = NSEvent::mouseLocation();
    let window_point = backend.main_window.convertPointFromScreen(screen);
    let view_point = backend
        .main_content
        .convertPoint_fromView(window_point, None);

    menu.popUpMenuPositioningItem_atLocation_inView(None, view_point, Some(&backend.main_content));

    // The popup is documented to return immediately; if the menu is already
    // closed it instead tracked synchronously, so there is nothing to wait for.
    if !closed.get() {
        waiting.set(true);
        NSApplication::sharedApplication(mtm).run();
        waiting.set(false);
    }

    chosen.get()
}
