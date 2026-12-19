//! Native callback objects: the target/action, text-field delegate and window
//! delegate classes the backend hands to AppKit.
//!
//! Each one carries a raw pointer to the backend and re-enters it through
//! [`AppKitBackend::fire_target_event`](super::AppKitBackend::fire_target_event).
//! They are declared `MainThreadOnly` because the protocols they implement
//! (`NSTextFieldDelegate`, `NSWindowDelegate`) are.
//!
//! `objc2` requires every protocol in the conformance chain to be named, so
//! the text delegate lists `NSControlTextEditingDelegate` explicitly even
//! though `NSTextFieldDelegate` implies it.

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSControlTextEditingDelegate, NSTextField, NSTextFieldDelegate, NSWindowDelegate,
};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSString};

use super::AppKitBackend;
use crate::tree::Event;

/// The instance data every callback object carries: the backend it belongs to.
pub(super) struct TargetIvars {
    backend: Cell<usize>,
}

impl TargetIvars {
    pub(super) fn new(backend: *mut AppKitBackend) -> Self {
        Self {
            backend: Cell::new(backend as usize),
        }
    }

    pub(super) fn with(&self, f: impl FnOnce(&mut AppKitBackend)) {
        let backend = self.backend.get();
        if backend == 0 {
            return;
        }
        f(unsafe { &mut *(backend as *mut AppKitBackend) });
    }
}

define_class!(
    /// The `clicked:` target of a push button.
    // SAFETY: NSObject has no subclassing requirements and this class has no
    // `Drop`; every accessor is main-thread-driven by AppKit.
    #[unsafe(super(NSObject))]
    #[ivars = TargetIvars]
    pub(super) struct ActionTarget;

    impl ActionTarget {
        #[unsafe(method(clicked:))]
        fn clicked(&self, _sender: &AnyObject) {
            let object = self as *const Self as usize;
            self.ivars().with(|backend| {
                backend.fire_target_event(object, Event::Clicked);
            });
        }
    }

    unsafe impl NSObjectProtocol for ActionTarget {}
);

impl ActionTarget {
    pub(super) fn new(backend: *mut AppKitBackend) -> Retained<Self> {
        let this = Self::alloc().set_ivars(TargetIvars::new(backend));
        unsafe { msg_send![super(this), init] }
    }
}

define_class!(
    /// Reports every keystroke in a text field as `Event::TextChanged`.
    // SAFETY: as above; the protocol requires main-thread-only use, which the
    // class declares.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TargetIvars]
    pub(super) struct TextFieldDelegate;

    impl TextFieldDelegate {
        #[unsafe(method(controlTextDidChange:))]
        fn text_changed(&self, notification: &NSNotification) {
            let Some(object) = notification.object() else {
                return;
            };
            let field: Retained<NSTextField> = unsafe { Retained::cast_unchecked(object) };
            let text = field.stringValue().to_string();
            let target = self as *const Self as usize;
            self.ivars().with(|backend| {
                if backend.is_echoing() {
                    return;
                }
                backend.fire_target_event(target, Event::TextChanged(text));
            });
        }
    }

    unsafe impl NSObjectProtocol for TextFieldDelegate {}
    unsafe impl NSControlTextEditingDelegate for TextFieldDelegate {}
    unsafe impl NSTextFieldDelegate for TextFieldDelegate {}
);

impl TextFieldDelegate {
    pub(super) fn new(mtm: MainThreadMarker, backend: *mut AppKitBackend) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TargetIvars::new(backend));
        unsafe { msg_send![super(this), init] }
    }
}

define_class!(
    /// Watches resizes and the close button of one window.
    // SAFETY: as above.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TargetIvars]
    pub(super) struct WindowDelegate;

    impl WindowDelegate {
        #[unsafe(method(windowDidResize:))]
        fn resized(&self, notification: &NSNotification) {
            let Some(window) = notification.object() else {
                return;
            };
            let window = Retained::as_ptr(&window) as usize;
            self.ivars()
                .with(|backend| backend.on_window_resize(window));
        }

        #[unsafe(method(windowWillClose:))]
        fn closing(&self, notification: &NSNotification) {
            let Some(window) = notification.object() else {
                return;
            };
            let window = Retained::as_ptr(&window) as usize;
            self.ivars().with(|backend| backend.on_window_close(window));
        }
    }

    unsafe impl NSObjectProtocol for WindowDelegate {}
    unsafe impl NSWindowDelegate for WindowDelegate {}
);

impl WindowDelegate {
    pub(super) fn new(
        mtm: MainThreadMarker,
        backend: *mut AppKitBackend,
        _id: crate::tree::EltId,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TargetIvars::new(backend));
        unsafe { msg_send![super(this), init] }
    }
}

/// Attach a text delegate to `field`, keeping it alive through the backend.
pub(super) fn install_text_delegate(
    backend: &mut AppKitBackend,
    id: crate::tree::EltId,
    field: &NSTextField,
) {
    let delegate = TextFieldDelegate::new(backend.mtm(), backend as *mut AppKitBackend);
    unsafe { field.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
    backend.retain_target(id, delegate);
}

/// Silence the "unused import" warning for `NSString` when the key-equivalent
/// helpers land with the menu work.
#[allow(dead_code)]
fn _string_type(_: Retained<NSString>) {}
