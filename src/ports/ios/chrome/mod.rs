//! Window chrome for the iOS port: toolbar, keyboard shortcuts and documented
//! no-ops for the menu bar and tray icon.
//!
//! iOS has no application menu bar and no system tray, so [`menu_bar`] and
//! [`tray`] accept their declarations without creating any native object or
//! pretending that a second window exists. The toolbar is a native `UIToolbar`
//! attached inside the root view controller's view, above or below the
//! safe-area content view; [`tool_bar`] owns its items and action targets.
//!
//! All native targets are retained here because UIKit's target references are
//! unretained. [`shutdown`] detaches their backend pointers and removes the
//! toolbar view before the backend storage goes away.

pub(super) mod menu_bar;
pub(super) mod shortcuts;
pub(super) mod tool_bar;
pub(super) mod tray;

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSObject, NSObjectProtocol};
use objc2_ui_kit::{UIControl, UIControlEvents, UIToolbar, UIView};

use super::support;
use super::IosBackend;
use crate::shortcut::{Key, Modifiers};
use crate::tree::{EltId, Event};

/// Vertical placement of the native toolbar. `left`/`right` fall back to the
/// top edge; see [`tool_bar::install`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToolbarPosition {
    Top,
    Bottom,
}

/// Height of the toolbar inside the safe area, in points.
pub(super) const TOOLBAR_HEIGHT: f64 = 44.0;

/// A toolbar item's portable shortcut bound to its menu action.
#[derive(Clone)]
pub(super) struct ToolbarShortcut {
    pub(super) key: Key,
    pub(super) mods: Modifiers,
    pub(super) root: EltId,
    pub(super) action: String,
}

struct ToolbarState {
    bar: Retained<UIToolbar>,
    position: ToolbarPosition,
    targets: Vec<Retained<ActionTarget>>,
    shortcuts: Vec<ToolbarShortcut>,
}

thread_local! {
    /// The single main-window toolbar. There is one root view per app run,
    /// like the AppKit port's toolbar table.
    static TOOLBAR: RefCell<Option<ToolbarState>> = const { RefCell::new(None) };
}

/// The target of a toolbar button. The action string is opaque and fires
/// `Event::MenuAction` on the view root, matching the menu bar in the other
/// ports.
pub(super) struct ActionIvars {
    backend: Cell<usize>,
    root: EltId,
    action: String,
}

define_class!(
    /// `fire:` target shared by every toolbar item.
    // SAFETY: NSObject has no subclassing requirements, the class has no
    // `Drop`, and UIKit invokes the action on the main thread only.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ActionIvars]
    pub(super) struct ActionTarget;

    impl ActionTarget {
        #[unsafe(method(fire:))]
        fn fire(&self, _sender: &AnyObject) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                if MainThreadMarker::new().is_none() {
                    return;
                }
                let backend = self.ivars().backend.get();
                if backend == 0 {
                    return;
                }
                let root = self.ivars().root;
                let action = self.ivars().action.clone();
                // SAFETY: the pointer is installed on the main thread and
                // cleared in `shutdown`/`clear_toolbar` before the backend is
                // dropped; UIKit targets run on the main thread only.
                let backend = unsafe { &mut *(backend as *mut IosBackend) };
                backend.fire_event(root, Event::MenuAction(action));
            });
        }
    }

    unsafe impl NSObjectProtocol for ActionTarget {}
);

impl ActionTarget {
    pub(super) fn new(
        mtm: MainThreadMarker,
        backend: *mut IosBackend,
        root: EltId,
        action: String,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ActionIvars {
            backend: Cell::new(backend as usize),
            root,
            action,
        });
        unsafe { msg_send![super(this), init] }
    }

    fn clear_backend(&self) {
        self.ivars().backend.set(0);
    }
}

/// The space the toolbar reserves on the top or bottom of the main content
/// view, or `None` when no toolbar is installed.
pub(super) fn toolbar_layout() -> Option<(bool, f64)> {
    TOOLBAR.with(|toolbar| {
        toolbar
            .borrow()
            .as_ref()
            .map(|state| (state.position == ToolbarPosition::Top, TOOLBAR_HEIGHT))
    })
}

/// Position the installed toolbar inside `root_view`'s safe area.
pub(super) fn layout_toolbar(root_view: &UIView) {
    TOOLBAR.with(|toolbar| {
        let toolbar = toolbar.borrow();
        let Some(state) = toolbar.as_ref() else {
            return;
        };
        let bounds = root_view.bounds();
        let insets = root_view.safeAreaInsets();
        let x = bounds.origin.x + insets.left;
        let width = (bounds.size.width - insets.left - insets.right).max(0.0);
        let y = match state.position {
            ToolbarPosition::Top => bounds.origin.y + insets.top,
            ToolbarPosition::Bottom => {
                bounds.origin.y + bounds.size.height - insets.bottom - TOOLBAR_HEIGHT
            }
        };
        state.bar.setFrame(objc2_core_foundation::CGRect::new(
            objc2_core_foundation::CGPoint::new(x, y),
            objc2_core_foundation::CGSize::new(width, TOOLBAR_HEIGHT),
        ));
    });
}

/// The shortcuts declared by toolbar items on the main window.
pub(super) fn toolbar_shortcuts() -> Vec<ToolbarShortcut> {
    TOOLBAR.with(|toolbar| {
        toolbar
            .borrow()
            .as_ref()
            .map(|state| state.shortcuts.clone())
            .unwrap_or_default()
    })
}

/// Install (or replace) the main window toolbar.
pub(super) fn store_toolbar(
    root_view: &UIView,
    bar: Retained<UIToolbar>,
    position: ToolbarPosition,
    targets: Vec<Retained<ActionTarget>>,
    shortcuts: Vec<ToolbarShortcut>,
) {
    clear_toolbar();
    root_view.addSubview(&bar);
    TOOLBAR.with(|toolbar| {
        *toolbar.borrow_mut() = Some(ToolbarState {
            bar,
            position,
            targets,
            shortcuts,
        });
    });
}

/// Remove the toolbar and detach its action targets. Safe to call repeatedly.
pub(super) fn clear_toolbar() {
    let previous = TOOLBAR.with(|toolbar| toolbar.borrow_mut().take());
    if let Some(state) = previous {
        if let Some(items) = state.bar.items() {
            for index in 0..items.count() {
                let item = items.objectAtIndex(index);
                if let Some(custom) = item.customView() {
                    if let Some(control) = custom.downcast_ref::<UIControl>() {
                        // SAFETY: main-thread UIKit call; clears all target
                        // actions on the custom bar button before the target
                        // object is retired.
                        unsafe {
                            control.removeTarget_action_forControlEvents(
                                None,
                                None,
                                UIControlEvents::AllEvents,
                            );
                        }
                    }
                }
            }
        }
        for target in state.targets {
            target.clear_backend();
            super::retire_native_object(target);
        }
        state.bar.removeFromSuperview();
    }
}

/// Tear down all chrome owned by the backend.
pub(super) fn shutdown() {
    clear_toolbar();
    shortcuts::clear();
}
