//! Native callback objects for the iOS port: the button target/action, the root
//! view controller's layout hook and the application delegate.
//!
//! All callbacks are main-thread-only. Every callback body is wrapped in
//! [`support::guard_callback`] so a Rust panic can never unwind into Objective-C.

use std::cell::Cell;

use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_foundation::{NSDictionary, NSObject, NSObjectProtocol};
use objc2_ui_kit::{
    UIApplication, UIApplicationDelegate, UIApplicationLaunchOptionsKey, UIScrollViewDelegate,
    UISlider, UISwitch, UITextField, UITextView, UITextViewDelegate, UIViewController,
};

use super::{support, IosBackend};
use crate::tree::Event;

/// A centralized raw-backend handle stored in Objective-C callback ivars.
///
/// The backend lives on the stack for the whole run. Its address is written
/// when the callback is installed and cleared when the backend is dropped (or
/// the widget it belongs to is destroyed), so a late callback sees zero and
/// returns without dereferencing anything.
pub(super) struct CallbackContext {
    backend: Cell<usize>,
}

impl CallbackContext {
    pub(super) fn null() -> Self {
        Self {
            backend: Cell::new(0),
        }
    }

    pub(super) fn new(backend: *mut IosBackend) -> Self {
        Self {
            backend: Cell::new(backend as usize),
        }
    }

    pub(super) fn set(&self, backend: *mut IosBackend) {
        self.backend.set(backend as usize);
    }

    pub(super) fn clear(&self) {
        self.backend.set(0);
    }

    pub(super) fn with<R>(&self, f: impl FnOnce(&mut IosBackend) -> R) -> Option<R> {
        let backend = self.backend.get();
        if backend == 0 {
            return None;
        }
        // SAFETY: the pointer was installed from `&mut IosBackend` / `*mut
        // IosBackend` on the main thread and is cleared in Drop before the
        // backend storage is released. All UIKit callbacks run on the main
        // thread, so no other borrow can be active.
        Some(f(unsafe { &mut *(backend as *mut IosBackend) }))
    }
}

pub(super) struct TargetIvars {
    context: CallbackContext,
}

define_class!(
    /// The `tap:` target of a UIButton.
    // SAFETY: NSObject has no subclassing requirements, the class has no `Drop`,
    // and UIKit drives the action on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TargetIvars]
    pub(super) struct ActionTarget;

    impl ActionTarget {
        #[unsafe(method(tap:))]
        fn tapped(&self, _sender: &AnyObject) {
            let object = self as *const Self as usize;
            support::guard_callback(|| {
                self.ivars().context.with(|backend| {
                    backend.fire_target_event(object, Event::Clicked);
                });
            });
        }
    }

    unsafe impl NSObjectProtocol for ActionTarget {}
);

impl ActionTarget {
    pub(super) fn new(mtm: MainThreadMarker, backend: *mut IosBackend) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TargetIvars {
            context: CallbackContext::new(backend),
        });
        unsafe { msg_send![super(this), init] }
    }

    pub(super) fn set_backend(&self, backend: *mut IosBackend) {
        self.ivars().context.set(backend);
    }

    pub(super) fn clear_backend(&self) {
        self.ivars().context.clear();
    }
}

/// The type-erased handle the backend keeps for every native callback object.
/// UIKit delegates, targets and actions are unretained/weak, so the backend owns
/// them and clears their backend pointer when the widget or backend goes away.
pub(super) trait BackendCallback {
    fn callback_ptr(&self) -> usize;
    fn attach_backend(&self, backend: *mut IosBackend);
    fn detach_backend(&self);
}

macro_rules! impl_backend_callback {
    ($ty:ty) => {
        impl crate::ports::ios::targets::BackendCallback for Retained<$ty> {
            fn callback_ptr(&self) -> usize {
                Retained::as_ptr(self) as usize
            }

            fn attach_backend(&self, backend: *mut IosBackend) {
                self.set_backend(backend);
            }

            fn detach_backend(&self) {
                self.clear_backend();
            }
        }
    };
}

pub(super) use impl_backend_callback;

impl_backend_callback!(ActionTarget);

// Reports `UITextField` edits made through `UIControlEvents::EditingChanged`.
define_class!(
    /// The `EditingChanged` target of a text field.
    // SAFETY: NSObject has no subclassing requirements, the class has no `Drop`,
    // and UIKit drives the action on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TargetIvars]
    pub(super) struct TextChangedTarget;

    impl TextChangedTarget {
        #[unsafe(method(textChanged:))]
        fn text_changed(&self, sender: &UITextField) {
            let object = self as *const Self as usize;
            support::guard_callback(|| {
                let text = sender
                    .text()
                    .map(|text| text.to_string())
                    .unwrap_or_default();
                self.ivars().context.with(|backend| {
                    if backend.is_echoing() {
                        return;
                    }
                    backend.fire_target_event(object, Event::TextChanged(text));
                });
            });
        }

        #[unsafe(method(editingDidBegin:))]
        fn editing_began(&self, sender: &UITextField) {
            let object = self as *const Self as usize;
            support::guard_callback(|| {
                self.ivars().context.with(|backend| {
                    if let Some(id) = backend.id_of_target(object) {
                        super::widgets::reapply_text_field_selection(backend, id, sender);
                    }
                });
            });
        }
    }

    unsafe impl NSObjectProtocol for TextChangedTarget {}
);

impl TextChangedTarget {
    pub(super) fn new(mtm: MainThreadMarker, backend: *mut IosBackend) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TargetIvars {
            context: CallbackContext::new(backend),
        });
        unsafe { msg_send![super(this), init] }
    }

    pub(super) fn set_backend(&self, backend: *mut IosBackend) {
        self.ivars().context.set(backend);
    }

    pub(super) fn clear_backend(&self) {
        self.ivars().context.clear();
    }
}

impl_backend_callback!(TextChangedTarget);

pub(super) struct DoneTargetIvars {
    field: Retained<UITextField>,
}

define_class!(
    /// Dismisses the keyboard of a composite numeric field from its accessory
    /// toolbar's Done button.
    // SAFETY: NSObject has no subclassing requirements, the class has no
    // `Drop`, and UIKit drives the bar button action on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DoneTargetIvars]
    pub(super) struct DoneTarget;

    impl DoneTarget {
        #[unsafe(method(done:))]
        fn done(&self, _sender: &AnyObject) {
            support::guard_callback(|| {
                let _ = self.ivars().field.resignFirstResponder();
            });
        }
    }

    unsafe impl NSObjectProtocol for DoneTarget {}
);

impl DoneTarget {
    pub(super) fn new(mtm: MainThreadMarker, field: &UITextField) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(DoneTargetIvars {
            field: field.retain(),
        });
        unsafe { msg_send![super(this), init] }
    }

    pub(super) fn set_backend(&self, _backend: *mut IosBackend) {}

    pub(super) fn clear_backend(&self) {}
}

impl_backend_callback!(DoneTarget);

define_class!(
    /// The `ValueChanged` target of a check box's switch.
    // SAFETY: NSObject has no subclassing requirements, the class has no `Drop`,
    // and UIKit drives the action on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TargetIvars]
    pub(super) struct CheckBoxTarget;

    impl CheckBoxTarget {
        #[unsafe(method(checkBoxChanged:))]
        fn toggled(&self, sender: &UISwitch) {
            let object = self as *const Self as usize;
            support::guard_callback(|| {
                let checked = sender.isOn();
                self.ivars().context.with(|backend| {
                    if backend.is_echoing() {
                        return;
                    }
                    backend.fire_target_event(object, Event::CheckToggled(checked));
                });
            });
        }
    }

    unsafe impl NSObjectProtocol for CheckBoxTarget {}
);

impl CheckBoxTarget {
    pub(super) fn new(mtm: MainThreadMarker, backend: *mut IosBackend) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TargetIvars {
            context: CallbackContext::new(backend),
        });
        unsafe { msg_send![super(this), init] }
    }

    pub(super) fn set_backend(&self, backend: *mut IosBackend) {
        self.ivars().context.set(backend);
    }

    pub(super) fn clear_backend(&self) {
        self.ivars().context.clear();
    }
}

impl_backend_callback!(CheckBoxTarget);

define_class!(
    /// The `ValueChanged` target of a slider.
    // SAFETY: NSObject has no subclassing requirements, the class has no `Drop`,
    // and UIKit drives the action on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TargetIvars]
    pub(super) struct SliderTarget;

    impl SliderTarget {
        #[unsafe(method(sliderChanged:))]
        fn value_changed(&self, sender: &UISlider) {
            let object = self as *const Self as usize;
            support::guard_callback(|| {
                // The widget model is integral, matching the AppKit and Qt5
                // slider ports, so the continuous float value is rounded.
                let value = sender.value().round() as i64;
                self.ivars().context.with(|backend| {
                    if backend.is_echoing() {
                        return;
                    }
                    backend.fire_target_event(object, Event::ValueChanged(value));
                });
            });
        }
    }

    unsafe impl NSObjectProtocol for SliderTarget {}
);

impl SliderTarget {
    pub(super) fn new(mtm: MainThreadMarker, backend: *mut IosBackend) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TargetIvars {
            context: CallbackContext::new(backend),
        });
        unsafe { msg_send![super(this), init] }
    }

    pub(super) fn set_backend(&self, backend: *mut IosBackend) {
        self.ivars().context.set(backend);
    }

    pub(super) fn clear_backend(&self) {
        self.ivars().context.clear();
    }
}

impl_backend_callback!(SliderTarget);

define_class!(
    /// Reports every user edit in a text area as `Event::TextChanged`.
    // SAFETY: NSObject has no subclassing requirements and the class has no
    // `Drop`; the protocols require main-thread-only use, which it declares.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TargetIvars]
    pub(super) struct TextAreaDelegate;

    impl TextAreaDelegate {
        #[unsafe(method(textViewDidChange:))]
        fn text_changed(&self, text_view: &UITextView) {
            let object = self as *const Self as usize;
            support::guard_callback(|| {
                let text = text_view.text().to_string();
                self.ivars().context.with(|backend| {
                    if backend.is_echoing() {
                        return;
                    }
                    backend.fire_target_event(object, Event::TextChanged(text));
                });
            });
        }
    }

    unsafe impl NSObjectProtocol for TextAreaDelegate {}
    unsafe impl UIScrollViewDelegate for TextAreaDelegate {}
    unsafe impl UITextViewDelegate for TextAreaDelegate {}
);

impl TextAreaDelegate {
    pub(super) fn new(mtm: MainThreadMarker, backend: *mut IosBackend) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TargetIvars {
            context: CallbackContext::new(backend),
        });
        unsafe { msg_send![super(this), init] }
    }

    pub(super) fn set_backend(&self, backend: *mut IosBackend) {
        self.ivars().context.set(backend);
    }

    pub(super) fn clear_backend(&self) {
        self.ivars().context.clear();
    }
}

impl_backend_callback!(TextAreaDelegate);

pub(super) struct ControllerIvars {
    context: CallbackContext,
}

define_class!(
    /// Root view controller: tracks safe-area layout changes and reports them to
    /// the backend so the content view stays inside the safe area and rotations
    /// re-run the layout.
    // SAFETY: UIViewController is main-thread-only, the class has no `Drop`, and
    // the callback context is cleared before the backend is dropped.
    #[unsafe(super(UIViewController))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ControllerIvars]
    pub(super) struct RootViewController;

    impl RootViewController {
        #[unsafe(method(viewDidLayoutSubviews))]
        fn view_did_layout_subviews(&self) {
            support::guard_callback(|| {
                self.ivars().context.with(|backend| backend.on_layout_change());
            });
        }
    }

    unsafe impl NSObjectProtocol for RootViewController {}
);

impl RootViewController {
    pub(super) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ControllerIvars {
            context: CallbackContext::null(),
        });
        unsafe { msg_send![super(this), init] }
    }

    pub(super) fn set_backend(&self, backend: *mut IosBackend) {
        self.ivars().context.set(backend);
    }

    pub(super) fn clear_backend(&self) {
        self.ivars().context.clear();
    }
}

define_class!(
    /// The minimal UIApplicationDelegate that lets UIKit finish launching and
    /// then schedules the rsfusion run on the main queue.
    // SAFETY: NSObject has no subclassing requirements; the class has no ivars
    // to initialize and no `Drop`; UIKit invokes the delegate on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ()]
    pub(super) struct AppDelegate;

    impl AppDelegate {
        #[unsafe(method_id(init))]
        fn init(this: Allocated<Self>) -> Retained<Self> {
            let this = this.set_ivars(());
            unsafe { msg_send![super(this), init] }
        }

        #[unsafe(method(application:didFinishLaunchingWithOptions:))]
        fn did_finish_launching(
            &self,
            _application: &UIApplication,
            _launch_options: Option<&NSDictionary<UIApplicationLaunchOptionsKey, AnyObject>>,
        ) -> bool {
            support::guard_callback(|| {
                // UIApplication does not retain its delegate; keep one strong
                // reference for the process lifetime while UIApplicationMain
                // runs.
                // SAFETY: `self` is a live Objective-C object during this
                // callback; `Retained::retain` increments its retain count and
                // returns an owned handle.
                if let Some(retained) =
                    unsafe { Retained::retain(self as *const Self as *mut Self) }
                {
                    super::keep_delegate_alive(retained);
                }
                super::dispatch_pending_run();
            });
            true
        }
    }

    unsafe impl NSObjectProtocol for AppDelegate {}
    unsafe impl UIApplicationDelegate for AppDelegate {}
);
