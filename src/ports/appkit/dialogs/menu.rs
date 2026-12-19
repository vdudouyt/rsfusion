//! The context menu.
//!
//! Qt's `QMenu::exec` is synchronous: it returns the chosen index. AppKit has
//! exactly that shape in `+[NSMenu popUpContextMenu:withEvent:forView:]`, which
//! tracks the menu until the user chooses or dismisses it and only then
//! returns. The chosen item arrives through a target/action object while the
//! menu is being tracked.
//!
//! The earlier implementation used `popUpMenuPositioningItem:atLocation:inView:`
//! plus a nested `NSApplication::run` to wait for the dismiss notification.
//! Re-entering the application's run loop from inside an event handler is not
//! supported: `stop` unwinds whichever loop is running, which can end the
//! caller's loop as well. The class method above avoids the nested loop
//! entirely.

use std::cell::Cell;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass};
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType, NSMenu, NSMenuItem};
use objc2_foundation::{NSObject, NSObjectProtocol};

use super::super::support::ns_string;
use super::super::AppKitBackend;
use crate::menu::MenuItem;

/// The index the user picked, shared with the caller while the menu tracks.
struct MenuIvars {
    chosen: Rc<Cell<Option<usize>>>,
}

define_class!(
    /// The target of every item in one popup.
    // SAFETY: `NSObject` has no subclassing requirements and this class has no
    // `Drop`; it is only messaged from the main thread while the menu tracks.
    #[unsafe(super(NSObject))]
    #[ivars = MenuIvars]
    struct MenuTarget;

    impl MenuTarget {
        #[unsafe(method(menuItemChosen:))]
        fn item_chosen(&self, sender: &NSMenuItem) {
            if let Ok(index) = usize::try_from(sender.tag()) {
                self.ivars().chosen.set(Some(index));
            }
        }
    }

    unsafe impl NSObjectProtocol for MenuTarget {}
);

impl MenuTarget {
    fn new(chosen: Rc<Cell<Option<usize>>>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(MenuIvars { chosen });
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) fn show(backend: &AppKitBackend, items: &[MenuItem]) -> Option<usize> {
    let mtm = backend.mtm();
    let chosen = Rc::new(Cell::new(None));
    let target = MenuTarget::new(Rc::clone(&chosen));

    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    for (index, item) in items.iter().enumerate() {
        let native = if item.separator {
            NSMenuItem::separatorItem(mtm)
        } else {
            let native = NSMenuItem::new(mtm);
            native.setTitle(&ns_string(&item.label));
            unsafe {
                native.setTarget(Some(&target));
                native.setAction(Some(sel!(menuItemChosen:)));
            }
            native.setTag(index as isize);
            native
        };
        menu.addItem(&native);
    }

    // Parent the popup to the current top window: the main window normally,
    // or the innermost modal dialog while one is open (the same top-of-stack
    // rule shortcuts use). The event uses that window's number and view so a
    // dialog's menu stays above the modal dialog instead of the main window.
    let (window, view) = backend
        .window_stack
        .last()
        .and_then(|id| backend.windows.get(id))
        .map(|entry| (entry.window.clone(), entry.content.clone()))
        .unwrap_or_else(|| (backend.main_window.clone(), backend.main_content.clone()));

    // A context-menu event at the current mouse position is what the class
    // method expects; it uses the event's location to place the popup.
    let screen = NSEvent::mouseLocation();
    let window_point = window.convertPointFromScreen(screen);
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        NSEventType::RightMouseDown,
        window_point,
        NSEventModifierFlags::empty(),
        0.0,
        window.windowNumber(),
        None,
        0,
        1,
        1.0,
    );
    let Some(event) = event else {
        return None;
    };

    NSMenu::popUpContextMenu_withEvent_forView(&menu, &event, &view);
    chosen.get()
}
