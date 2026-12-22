//! Native callback objects for the iOS port: the button target/action, the root
//! view controller's layout hook and the application delegate.
//!
//! All callbacks are main-thread-only. Every callback body is wrapped in
//! [`support::guard_callback`] so a Rust panic can never unwind into Objective-C.

use std::cell::{Cell, RefCell};

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_core_foundation::CGSize;
use objc2_foundation::{
    NSArray, NSDictionary, NSNotification, NSNumber, NSObject, NSObjectProtocol,
};
use objc2_ui_kit::{
    UIApplication, UIApplicationDelegate, UIApplicationLaunchOptionsKey, UIKeyCommand,
    UIScrollViewDelegate, UISlider, UISwitch, UITextField, UITextView, UITextViewDelegate,
    UITraitCollection, UITraitEnvironment, UIViewController, UIViewControllerTransitionCoordinator,
};

use super::{support, IosBackend};
use crate::tree::{EltId, Event};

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
        // UIKit owns these callback objects; refuse to touch the backend if a
        // notification or selector somehow arrives off the main thread.
        if MainThreadMarker::new().is_none() {
            return None;
        }
        let backend = self.backend.get();
        if backend == 0 {
            return None;
        }
        // SAFETY: the pointer was installed from `&mut IosBackend` / `*mut
        // IosBackend` on the main thread and is cleared in Drop before the
        // backend storage is released. Synchronous UIKit callbacks that can
        // arrive during a short backend borrow use `defer` instead; event
        // callbacks still re-enter through the shared runner contract documented
        // in `ports::ios`.
        Some(f(unsafe { &mut *(backend as *mut IosBackend) }))
    }

    /// Run `f` now when no short backend call is active, otherwise queue it on
    /// the backend's deferred main-queue queue with an alive check. Used for
    /// callbacks UIKit can invoke synchronously from inside a backend call
    /// (focus changes, layout, keyboard notifications, trait changes).
    pub(super) fn defer(&self, f: impl FnOnce(&mut IosBackend) + 'static) -> bool {
        if MainThreadMarker::new().is_none() {
            return false;
        }
        let backend = self.backend.get();
        if backend == 0 {
            return false;
        }
        super::defer_backend_call(backend as *mut IosBackend, f);
        true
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
            let _retained_self = support::retain_receiver(self);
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
            let _retained_self = support::retain_receiver(self);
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
                    if let Some(id) = backend.id_of_target(object) {
                        backend.texts.insert(id, text.clone());
                    }
                    backend.fire_target_event(object, Event::TextChanged(text));
                });
            });
        }

        #[unsafe(method(editingDidBegin:))]
        fn editing_began(&self, sender: &UITextField) {
            let _retained_self = support::retain_receiver(self);
            let object = self as *const Self as usize;
            let field = sender.retain();
            support::guard_callback(|| {
                self.ivars().context.defer(move |backend| {
                    if let Some(id) = backend.id_of_target(object) {
                        backend.on_widget_focus_begin(id);
                        super::widgets::reapply_text_field_selection(backend, id, &field);
                    }
                });
            });
        }

        #[unsafe(method(editingDidEnd:))]
        fn editing_ended(&self, _sender: &UITextField) {
            let _retained_self = support::retain_receiver(self);
            let object = self as *const Self as usize;
            support::guard_callback(|| {
                self.ivars().context.defer(move |backend| {
                    if let Some(id) = backend.id_of_target(object) {
                        backend.on_widget_focus_end(id);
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
            let _retained_self = support::retain_receiver(self);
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
            let _retained_self = support::retain_receiver(self);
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
            let _retained_self = support::retain_receiver(self);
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
            let _retained_self = support::retain_receiver(self);
            let object = self as *const Self as usize;
            support::guard_callback(|| {
                let text = text_view.text().to_string();
                self.ivars().context.with(|backend| {
                    if let Some(id) = backend.id_of_target(object) {
                        super::widgets::sync_text_placeholder(id);
                        if !backend.is_echoing() {
                            backend.texts.insert(id, text.clone());
                        }
                    }
                    if backend.is_echoing() {
                        return;
                    }
                    backend.fire_target_event(object, Event::TextChanged(text));
                });
            });
        }

        #[unsafe(method(textViewDidBeginEditing:))]
        fn text_view_began_editing(&self, _text_view: &UITextView) {
            let _retained_self = support::retain_receiver(self);
            let object = self as *const Self as usize;
            support::guard_callback(|| {
                self.ivars().context.defer(move |backend| {
                    if let Some(id) = backend.id_of_target(object) {
                        backend.on_widget_focus_begin(id);
                    }
                });
            });
        }

        #[unsafe(method(textViewDidEndEditing:))]
        fn text_view_ended_editing(&self, _text_view: &UITextView) {
            let _retained_self = support::retain_receiver(self);
            let object = self as *const Self as usize;
            support::guard_callback(|| {
                self.ivars().context.defer(move |backend| {
                    if let Some(id) = backend.id_of_target(object) {
                        backend.on_widget_focus_end(id);
                    }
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

/// Receives UIKit keyboard frame/show/hide notifications on the main thread
/// and forwards the ending frame to the backend for avoidance layout.
pub(super) struct KeyboardObserverIvars {
    context: CallbackContext,
}

define_class!(
    /// Selector-based observer for the keyboard notifications.
    // SAFETY: NSObject has no subclassing requirements, the class has no
    // `Drop`, and UIKit posts keyboard notifications on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = KeyboardObserverIvars]
    pub(super) struct KeyboardObserver;

    impl KeyboardObserver {
        #[unsafe(method(keyboardFrameChanged:))]
        fn frame_changed(&self, notification: &NSNotification) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let Some(frame) = support::keyboard_end_frame(notification) else {
                    return;
                };
                self.ivars()
                    .context
                    .defer(move |backend| backend.on_keyboard_frame(Some(frame)));
            });
        }

        #[unsafe(method(keyboardHidden:))]
        fn hidden(&self, _notification: &NSNotification) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                self.ivars()
                    .context
                    .defer(|backend| backend.on_keyboard_frame(None));
            });
        }
    }

    unsafe impl NSObjectProtocol for KeyboardObserver {}
);

impl KeyboardObserver {
    pub(super) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(KeyboardObserverIvars {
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

/// Dispatch a UIKeyCommand action to the backend. The command carries the
/// index of its binding in `propertyList`, so one fixed selector serves every
/// dynamic shortcut without generating selectors at runtime.
fn dispatch_key_command(sender: &UIKeyCommand, context: &CallbackContext) {
    support::guard_callback(|| {
        if MainThreadMarker::new().is_none() {
            return;
        }
        let Some(property) = sender.propertyList() else {
            return;
        };
        let Some(number) = property.downcast_ref::<NSNumber>() else {
            return;
        };
        let token = number.unsignedLongLongValue() as usize;
        let flags = sender.modifierFlags();
        context.with(|backend| backend.on_key_command(token, flags));
    });
}

pub(super) struct ControllerIvars {
    context: CallbackContext,
    commands: RefCell<Vec<Retained<UIKeyCommand>>>,
}

define_class!(
    /// Root view controller: tracks safe-area layout changes and reports them to
    /// the backend so the content view stays inside the safe area and rotations
    /// re-run the layout. It is also the responder that owns hardware keyboard
    /// commands for the main window.
    // SAFETY: UIViewController is main-thread-only, the class has no `Drop`, and
    // the callback context is cleared before the backend is dropped.
    #[unsafe(super(UIViewController))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ControllerIvars]
    pub(super) struct RootViewController;

    impl RootViewController {
        #[unsafe(method(viewDidLayoutSubviews))]
        fn view_did_layout_subviews(&self) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                self.ivars()
                    .context
                    .defer(|backend| backend.on_layout_change());
            });
        }

        #[unsafe(method(viewWillTransitionToSize:withTransitionCoordinator:))]
        fn view_will_transition_to_size(
            &self,
            _size: CGSize,
            _coordinator: &ProtocolObject<dyn UIViewControllerTransitionCoordinator>,
        ) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                self.ivars()
                    .context
                    .defer(|backend| backend.on_interface_orientation_change());
            });
        }

        #[unsafe(method(traitCollectionDidChange:))]
        fn trait_collection_did_change(&self, _previous: Option<&UITraitCollection>) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let traits = self.traitCollection();
                self.ivars()
                    .context
                    .defer(move |backend| backend.on_trait_collection_change(Some(&traits)));
            });
        }

        #[unsafe(method_id(keyCommands))]
        fn key_commands(&self) -> Retained<NSArray<UIKeyCommand>> {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback_value(
                || NSArray::from_retained_slice(&[]),
                || {
                    let commands = self.ivars().commands.try_borrow().ok();
                    match commands {
                        Some(commands) => NSArray::from_retained_slice(&commands),
                        None => NSArray::from_retained_slice(&[]),
                    }
                },
            )
        }

        #[unsafe(method(triggerKeyCommand:))]
        fn trigger_key_command(&self, sender: &UIKeyCommand) {
            let _retained_self = support::retain_receiver(self);
            dispatch_key_command(sender, &self.ivars().context);
        }
    }

    unsafe impl NSObjectProtocol for RootViewController {}
);

impl RootViewController {
    pub(super) fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ControllerIvars {
            context: CallbackContext::null(),
            commands: RefCell::new(Vec::new()),
        });
        unsafe { msg_send![super(this), init] }
    }

    pub(super) fn set_backend(&self, backend: *mut IosBackend) {
        self.ivars().context.set(backend);
    }

    pub(super) fn clear_backend(&self) {
        self.ivars().context.clear();
    }

    pub(super) fn set_key_commands(&self, commands: Vec<Retained<UIKeyCommand>>) {
        *self.ivars().commands.borrow_mut() = commands;
    }
}

pub(super) struct DialogControllerIvars {
    context: CallbackContext,
    id: EltId,
    commands: RefCell<Vec<Retained<UIKeyCommand>>>,
}

define_class!(
    /// Modal dialog view controller. It hosts the dialog's rsfusion content
    /// view and owns the same hardware-keyboard command set as the root
    /// controller, because UIKit builds the responder chain of a presented
    /// controller independently of the presenting one.
    // SAFETY: UIViewController is main-thread-only, the class has no `Drop`, and
    // the callback context is cleared before the backend or dialog is dropped.
    #[unsafe(super(UIViewController))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DialogControllerIvars]
    pub(super) struct DialogViewController;

    impl DialogViewController {
        #[unsafe(method(viewDidLayoutSubviews))]
        fn view_did_layout_subviews(&self) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let id = self.ivars().id;
                self.ivars()
                    .context
                    .defer(move |backend| backend.on_dialog_layout_change(id));
            });
        }

        #[unsafe(method(traitCollectionDidChange:))]
        fn trait_collection_did_change(&self, _previous: Option<&UITraitCollection>) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let traits = self.traitCollection();
                self.ivars()
                    .context
                    .defer(move |backend| backend.on_trait_collection_change(Some(&traits)));
            });
        }

        #[unsafe(method_id(keyCommands))]
        fn key_commands(&self) -> Retained<NSArray<UIKeyCommand>> {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback_value(
                || NSArray::from_retained_slice(&[]),
                || {
                    let commands = self.ivars().commands.try_borrow().ok();
                    match commands {
                        Some(commands) => NSArray::from_retained_slice(&commands),
                        None => NSArray::from_retained_slice(&[]),
                    }
                },
            )
        }

        #[unsafe(method(triggerKeyCommand:))]
        fn trigger_key_command(&self, sender: &UIKeyCommand) {
            let _retained_self = support::retain_receiver(self);
            dispatch_key_command(sender, &self.ivars().context);
        }
    }

    unsafe impl NSObjectProtocol for DialogViewController {}
);

impl DialogViewController {
    pub(super) fn new(
        mtm: MainThreadMarker,
        backend: *mut IosBackend,
        id: EltId,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(DialogControllerIvars {
            context: CallbackContext::new(backend),
            id,
            commands: RefCell::new(Vec::new()),
        });
        unsafe { msg_send![super(this), init] }
    }

    pub(super) fn set_backend(&self, backend: *mut IosBackend) {
        self.ivars().context.set(backend);
    }

    pub(super) fn clear_backend(&self) {
        self.ivars().context.clear();
    }

    pub(super) fn set_key_commands(&self, commands: Vec<Retained<UIKeyCommand>>) {
        *self.ivars().commands.borrow_mut() = commands;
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
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                // UIApplication does not retain its delegate; keep one strong
                // reference for the process lifetime while UIApplicationMain
                // runs.
                if let Some(retained) = support::retain_receiver(self) {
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
