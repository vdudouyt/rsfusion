//! Shared helpers for the synchronous UIKit dialog adapters.

use std::cell::Cell;
use std::rc::Rc;

use objc2_core_foundation::{
    kCFRunLoopDefaultMode, CFAbsoluteTimeGetCurrent, CFRunLoop, CGPoint, CGRect, CGSize,
};
use objc2_ui_kit::{UIAlertController, UIViewController};

use super::super::BackendBusyGuard;

/// Run one short default-mode slice of the main run loop. Running the inner
/// pump inside a callback-depth scope prevents nested run loops from dropping
/// retired ObjC receivers while their method frame is still on the stack.
/// `kCFRunLoopCommonModes` must never be passed to `run_in_mode`; the default
/// mode is itself a common mode, so common-mode sources/timers are serviced.
fn pump(seconds: f64, return_after_source_handled: bool) {
    // SAFETY: `kCFRunLoopDefaultMode` is an immutable CoreFoundation mode
    // constant for the main thread's run loop, which every dialog runs on.
    let mode = unsafe { kCFRunLoopDefaultMode };
    let _scope = super::super::CallbackScope::enter();
    CFRunLoop::run_in_mode(mode, seconds, return_after_source_handled);
}

/// Single default-mode slice used by all dialog loops.
pub(super) fn slice() {
    pump(0.01, false);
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
    let presented_by_presenter = || {
        presenter
            .presentedViewController()
            .is_some_and(|presented| {
                &*presented as *const UIViewController == controller as *const UIViewController
            })
    };
    let mut saw_presented =
        controller.presentingViewController().is_some() || presented_by_presenter();
    let started = CFAbsoluteTimeGetCurrent();
    let mut presenter_lost_since: Option<f64> = None;
    while !done.get() && !super::super::quit_requested() {
        let attached = controller.presentingViewController().is_some() || presented_by_presenter();
        if attached {
            saw_presented = true;
            presenter_lost_since = None;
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
            let lost_at = *presenter_lost_since.get_or_insert_with(|| CFAbsoluteTimeGetCurrent());
            if CFAbsoluteTimeGetCurrent() - lost_at >= 0.03 {
                done.set(true);
                break;
            }
        } else {
            presenter_lost_since = None;
        }
        let now = CFAbsoluteTimeGetCurrent();
        if !saw_presented && now - started >= 0.5 {
            // The presentation never took effect (invalid presenter, missing
            // window, ...); do not hang waiting for a completion that will not
            // arrive.
            done.set(true);
            break;
        }
        slice();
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
    // Do not install a delegate on the controller's presentation controller:
    // UIKit's private UIAlertController presentation controller asserts when
    // its delegate is replaced. `modalInPresentation` plus explicit Cancel
    // actions and the attachment/window checks in `spin_presented` cover every
    // dialog kind without touching that internal controller.
    controller.setModalInPresentation(true);
    {
        let _busy = BackendBusyGuard::enter();
        presenter.presentViewController_animated_completion(controller, true, None);
    }
    spin_presented(controller, presenter, &done);
}

/// Dismiss `controller` without animation and pump a few short run-loop slices
/// until its presenter reports no presented controller. This keeps consecutive
/// dialogs from racing UIKit's presentation transition.
pub(super) fn dismiss_controller(controller: &UIViewController, presenter: &UIViewController) {
    if controller.presentingViewController().is_some() {
        controller.dismissViewControllerAnimated_completion(false, None);
    }
    let started = CFAbsoluteTimeGetCurrent();
    for _ in 0..20 {
        if presenter.presentedViewController().is_none()
            || super::super::quit_requested()
            || CFAbsoluteTimeGetCurrent() - started >= 0.1
        {
            break;
        }
        pump(0.005, true);
    }
}

/// Pump pending run-loop work once so a modeless progress overlay repaints and
/// its Cancel button can react between two `set_value` calls.
pub(super) fn pump_once() {
    if super::super::quit_requested() {
        return;
    }
    pump(0.001, true);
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
