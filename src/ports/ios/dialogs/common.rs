//! Shared helpers for the synchronous UIKit dialog adapters.

use std::cell::Cell;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{
    kCFRunLoopCommonModes, kCFRunLoopDefaultMode, CFRunLoop, CGPoint, CGRect, CGSize,
};
use objc2_foundation::{NSObject, NSObjectProtocol};
use objc2_ui_kit::{
    UIAdaptivePresentationControllerDelegate, UIAlertController, UIPresentationController,
    UIViewController,
};

use super::super::{support, BackendBusyGuard};

/// Single-slice spin used by all dialog loops. Running the inner run-loop pump
/// inside a callback-depth scope prevents nested run loops from dropping retired
/// ObjC receivers while their method frame is still on the stack.
pub(super) fn slice(tick: u32) {
    // SAFETY: these are immutable CoreFoundation mode constants; both refer to
    // the main thread's run loop, which every dialog runs on.
    let mode = unsafe {
        if tick & 1 == 0 {
            kCFRunLoopDefaultMode
        } else {
            kCFRunLoopCommonModes
        }
    };
    let _scope = super::super::CallbackScope::enter();
    CFRunLoop::run_in_mode(mode, 0.01, false);
}

struct DismissObserverIvars {
    done: Rc<Cell<bool>>,
}

define_class!(
    /// Presentation-controller delegate that resolves a modal dialog on an
    /// external dismissal (tap outside a popover, parent dismissal, ...).
    // SAFETY: NSObject has no subclassing requirements, the class has no `Drop`,
    // and UIKit invokes the delegate on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DismissObserverIvars]
    struct DismissObserver;

    impl DismissObserver {
        #[unsafe(method(presentationControllerDidDismiss:))]
        fn did_dismiss(&self, _controller: &UIPresentationController) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                self.ivars().done.set(true);
            });
        }
    }

    unsafe impl NSObjectProtocol for DismissObserver {}
    unsafe impl UIAdaptivePresentationControllerDelegate for DismissObserver {}
);

impl DismissObserver {
    fn new(mtm: MainThreadMarker, done: Rc<Cell<bool>>) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(DismissObserverIvars { done });
        unsafe { msg_send![super(this), init] }
    }
}

/// Wait for a just-presented controller to finish interacting. Exits when
/// `done` is set, when the controller is externally dismissed, when its
/// presenter leaves the window, or after a bounded timeout when presentation
/// itself failed. This makes every synchronous adapter loop finite.
pub(super) fn spin_presented(
    controller: &UIViewController,
    presenter: &UIViewController,
    done: &Cell<bool>,
) {
    let mut tick = 0u32;
    let presented_by_presenter = || {
        presenter
            .presentedViewController()
            .is_some_and(|presented| {
                &*presented as *const UIViewController == controller as *const UIViewController
            })
    };
    let mut saw_presented =
        controller.presentingViewController().is_some() || presented_by_presenter();
    let mut presenter_lost = 0u32;
    while !done.get() && !super::super::quit_requested() {
        let attached = controller.presentingViewController().is_some() || presented_by_presenter();
        if attached {
            saw_presented = true;
            presenter_lost = 0;
        } else if saw_presented {
            // Externally dismissed: resolve as cancelled.
            done.set(true);
            break;
        }
        if presenter
            .viewIfLoaded()
            .and_then(|view| view.window())
            .is_none()
        {
            presenter_lost += 1;
            if presenter_lost >= 3 {
                done.set(true);
                break;
            }
        } else {
            presenter_lost = 0;
        }
        if !saw_presented && tick >= 50 {
            // The presentation never took effect (invalid presenter, missing
            // window, ...); do not hang waiting for a completion that will not
            // arrive.
            done.set(true);
            break;
        }
        slice(tick);
        tick = tick.wrapping_add(1);
    }
}

/// Present a controller modally and wait for its `done` flag or an external
/// dismissal/failure. The caller remains responsible for reading its result
/// cell and dismissing the controller if it is still attached.
pub(super) fn present_and_wait(
    presenter: &UIViewController,
    controller: &UIViewController,
    done: Rc<Cell<bool>>,
) {
    let Some(mtm) = MainThreadMarker::new() else {
        done.set(true);
        return;
    };
    if presenter
        .viewIfLoaded()
        .and_then(|view| view.window())
        .is_none()
        || controller.presentingViewController().is_some()
        || presenter.presentedViewController().is_some()
    {
        done.set(true);
        return;
    }
    controller.setModalInPresentation(true);
    let observer = DismissObserver::new(mtm, Rc::clone(&done));
    let attach = || {
        // SAFETY: the delegate is retained on this stack frame for the whole
        // nested loop; the presentation controller stores it weakly.
        unsafe {
            if let Some(presentation) = controller.presentationController() {
                presentation.setDelegate(Some(ProtocolObject::from_ref(&*observer)));
            }
        }
    };
    // Force the view/presentation-controller to exist before presenting so the
    // dismissal delegate is installed even if the presentation fails midway.
    let _ = controller.view();
    attach();
    {
        let _busy = BackendBusyGuard::enter();
        presenter.presentViewController_animated_completion(controller, true, None);
    }
    attach();
    spin_presented(controller, presenter, &done);
    // SAFETY: clear the weak delegate before dropping the observer.
    unsafe {
        if let Some(presentation) = controller.presentationController() {
            presentation.setDelegate(None);
        }
    }
    drop(observer);
}

/// Dismiss `controller` without animation and pump a few short run-loop slices
/// until its presenter reports no presented controller. This keeps consecutive
/// dialogs from racing UIKit's presentation transition.
pub(super) fn dismiss_controller(controller: &UIViewController, presenter: &UIViewController) {
    if controller.presentingViewController().is_some() {
        controller.dismissViewControllerAnimated_completion(false, None);
    }
    // SAFETY: immutable CoreFoundation mode constant.
    let mode = unsafe { kCFRunLoopDefaultMode };
    for _ in 0..20 {
        if presenter.presentedViewController().is_none() || super::super::quit_requested() {
            break;
        }
        let _scope = super::super::CallbackScope::enter();
        CFRunLoop::run_in_mode(mode, 0.005, true);
    }
}

/// Pump pending run-loop work once so a modeless progress overlay repaints and
/// its Cancel button can react between two `set_value` calls.
pub(super) fn pump_once() {
    if super::super::quit_requested() {
        return;
    }
    // SAFETY: immutable CoreFoundation mode constant.
    let mode = unsafe { kCFRunLoopDefaultMode };
    let _scope = super::super::CallbackScope::enter();
    CFRunLoop::run_in_mode(mode, 0.001, true);
}

/// Anchor an action sheet's iPad popover to the presenter's content view. On
/// iPhone this is a no-op, and `popoverPresentationController` is nil.
pub(super) fn anchor_popover(alert: &UIAlertController, presenter: &UIViewController) {
    if let Some(popover) = alert.popoverPresentationController() {
        if let Some(view) = presenter.viewIfLoaded() {
            let bounds = view.bounds();
            popover.setSourceView(Some(&view));
            popover.setSourceRect(CGRect::new(
                CGPoint::new(bounds.size.width / 2.0, bounds.size.height / 2.0),
                CGSize::ZERO,
            ));
        }
    }
}
