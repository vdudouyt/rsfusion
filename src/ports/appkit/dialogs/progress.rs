//! Modeless progress window table.
//!
//! Qt's `QProgressDialog` is a modeless widget that the caller polls for
//! cancellation. This module creates a small `NSWindow` with a bar
//! `NSProgressIndicator` and a label, keyed by the `u64` handle the public API
//! sees. Closing the red button marks the entry cancelled; `close` removes and
//! destroys it.
//!
//! `set_value` pumps pending events before returning. Qt's implementation calls
//! `processEvents`, and without the equivalent a caller looping on the UI
//! thread would never let AppKit paint the bar or deliver the Cancel click.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSEventMask, NSProgressIndicator, NSProgressIndicatorStyle,
    NSTextField, NSWindow, NSWindowDelegate, NSWindowStyleMask,
};
use objc2_foundation::{
    NSDate, NSDefaultRunLoopMode, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect,
    NSSize,
};

use super::super::support::ns_string;
use super::super::AppKitBackend;

struct TableEntry {
    window: Retained<NSWindow>,
    indicator: Retained<NSProgressIndicator>,
    label: Retained<NSTextField>,
    min: i64,
    max: i64,
    cancelled: Rc<Cell<bool>>,
    /// `NSWindow.delegate` is weak; keep the delegate alive with the entry.
    _delegate: Retained<ProgressWindowDelegate>,
}

thread_local! {
    /// Open progress windows, keyed by the handle handed to the public API.
    static DIALOGS: RefCell<HashMap<u64, TableEntry>> = RefCell::new(HashMap::new());
    /// Handle counter; 0 is reserved as "no dialog".
    static NEXT_ID: Cell<u64> = const { Cell::new(1) };
}

struct DelegateIvars {
    cancelled: Rc<Cell<bool>>,
}

define_class!(
    /// Watches the progress window's close button.
    // SAFETY: NSObject has no subclassing requirements; NSWindowDelegate is
    // main-thread-only, which the class declares.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DelegateIvars]
    struct ProgressWindowDelegate;

    impl ProgressWindowDelegate {
        #[unsafe(method(windowWillClose:))]
        fn closing(&self, _notification: &NSNotification) {
            self.ivars().cancelled.set(true);
        }
    }

    unsafe impl NSObjectProtocol for ProgressWindowDelegate {}
    unsafe impl NSWindowDelegate for ProgressWindowDelegate {}
);

impl ProgressWindowDelegate {
    fn new(mtm: MainThreadMarker, cancelled: Rc<Cell<bool>>) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(DelegateIvars { cancelled });
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) fn open(
    backend: &AppKitBackend,
    title: &str,
    label: &str,
    min: i64,
    max: i64,
    cancelable: bool,
) -> u64 {
    let mtm = backend.mtm();
    let style = if cancelable {
        NSWindowStyleMask::Titled | NSWindowStyleMask::Closable
    } else {
        NSWindowStyleMask::Titled
    };
    // SAFETY: the window is constructed and only ever touched on the main
    // thread, and `releasedWhenClosed` is cleared so `Retained` owns it.
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            mtm.alloc(),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(360.0, 110.0)),
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&ns_string(title));
    window.center();

    let content = window
        .contentView()
        .expect("progress window has a content view");

    let label_field = NSTextField::labelWithString(&ns_string(label), mtm);
    label_field.setFrame(NSRect::new(
        NSPoint::new(12.0, 70.0),
        NSSize::new(336.0, 20.0),
    ));
    content.addSubview(&label_field);

    let indicator = NSProgressIndicator::new(mtm);
    indicator.setStyle(NSProgressIndicatorStyle::Bar);
    indicator.setIndeterminate(false);
    indicator.setMinValue(min as f64);
    indicator.setMaxValue(max as f64);
    indicator.setDoubleValue(min as f64);
    indicator.setFrame(NSRect::new(
        NSPoint::new(12.0, 38.0),
        NSSize::new(336.0, 20.0),
    ));
    content.addSubview(&indicator);

    let cancelled = Rc::new(Cell::new(false));
    let delegate = ProgressWindowDelegate::new(mtm, Rc::clone(&cancelled));
    window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    window.orderFront(None);

    let id = NEXT_ID.with(|next| {
        let id = next.get();
        next.set(id.wrapping_add(1).max(1));
        id
    });
    DIALOGS.with(|dialogs| {
        dialogs.borrow_mut().insert(
            id,
            TableEntry {
                window,
                indicator,
                label: label_field,
                min,
                max,
                cancelled,
                _delegate: delegate,
            },
        );
    });
    id
}

pub(super) fn set_value(id: u64, value: i64, label: &str) {
    // Clone what is needed and release the table borrow before pumping events:
    // the Cancel click can re-enter `close`.
    let parts = DIALOGS.with(|dialogs| {
        dialogs.borrow().get(&id).map(|entry| {
            (
                entry.window.clone(),
                entry.indicator.clone(),
                entry.label.clone(),
                entry.min,
                entry.max,
            )
        })
    });
    let Some((window, indicator, label_field, min, max)) = parts else {
        return;
    };

    let value = if min <= max {
        value.clamp(min, max)
    } else {
        value
    };
    indicator.setDoubleValue(value as f64);
    if !label.is_empty() {
        label_field.setStringValue(&ns_string(label));
    }

    window.displayIfNeeded();
    pump_events();
    window.displayIfNeeded();
}

pub(super) fn cancelled(id: u64) -> bool {
    DIALOGS.with(|dialogs| {
        dialogs
            .borrow()
            .get(&id)
            .is_some_and(|entry| entry.cancelled.get())
    })
}

pub(super) fn close(id: u64) -> bool {
    let entry = DIALOGS.with(|dialogs| dialogs.borrow_mut().remove(&id));
    let Some(entry) = entry else {
        return false;
    };
    let cancelled = entry.cancelled.get();
    entry.window.setDelegate(None);
    entry.window.close();
    cancelled
}

pub(super) fn close_all() {
    let entries: Vec<TableEntry> = DIALOGS.with(|dialogs| {
        dialogs
            .borrow_mut()
            .drain()
            .map(|(_, entry)| entry)
            .collect()
    });
    for entry in entries {
        entry.window.setDelegate(None);
        entry.window.close();
    }
}

/// Drain queued AppKit events without waiting. This is the port's equivalent of
/// Qt's `QCoreApplication::processEvents`: it lets the window paint and the
/// Cancel button react between two `set_value` calls.
fn pump_events() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let now = NSDate::distantPast();
    while let Some(event) = app.nextEventMatchingMask_untilDate_inMode_dequeue(
        NSEventMask::Any,
        Some(&now),
        // SAFETY: NSDefaultRunLoopMode is an AppKit-owned immutable constant.
        unsafe { NSDefaultRunLoopMode },
        true,
    ) {
        app.sendEvent(&event);
    }
}
