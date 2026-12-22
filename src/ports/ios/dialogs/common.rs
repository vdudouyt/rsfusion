//! Shared helpers for the synchronous UIKit dialog adapters.

use std::cell::Cell;

use objc2_core_foundation::{
    kCFRunLoopCommonModes, kCFRunLoopDefaultMode, CFRunLoop, CGPoint, CGRect, CGSize,
};
use objc2_ui_kit::{UIAlertController, UIViewController};

/// Spin the main run loop in short slices until `done` becomes true.
///
/// Alternating between default and common modes keeps UIKit animations, input
/// delivery and timer/network sources alive while a Services method waits for a
/// completion handler. Callers must drop any `RefCell` lookups before entering
/// this loop because UIKit callbacks can re-enter the backend.
pub(super) fn spin_until(done: &Cell<bool>) {
    let mut tick = 0u32;
    while !done.get() && !super::super::quit_requested() {
        slice(tick);
        tick = tick.wrapping_add(1);
    }
}

/// One short slice of the main run loop, alternating default and common modes.
/// Also used by the custom modal dialog loop in `IosBackend::exec_modal`.
pub(crate) fn slice(tick: u32) {
    // SAFETY: these are immutable CoreFoundation mode constants; both refer to
    // the main thread's run loop, which every dialog runs on.
    let mode = unsafe {
        if tick & 1 == 0 {
            kCFRunLoopDefaultMode
        } else {
            kCFRunLoopCommonModes
        }
    };
    CFRunLoop::run_in_mode(mode, 0.01, false);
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
