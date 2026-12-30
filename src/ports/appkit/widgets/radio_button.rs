//! `<RadioButton>` — a native `NSButton` with the radio type.
//!
//! Grouping in Rsfusion comes from the model, not from the widget tree: every
//! `<RadioButton rs-model="size" value="…">` is an alternative of one field, and
//! clicking one writes that alternative into the model; the update pass then
//! re-derives every button's `Checked` from its own `rs-model=`/`value=`. This is
//! the same rule the Qt5 port implements by switching `autoExclusive` off.
//!
//! AppKit cannot be told to "just not group": since macOS 10.8, any two
//! `NSButtonTypeRadio` buttons in the same superview **that share an action
//! selector** form one exclusive group — the target and even the target class
//! are irrelevant (verified on the build machine: two different target objects
//! and two different target classes still uncheck each other). The port keeps
//! every view flat under the window's content view, so without a workaround the
//! first click in one group would uncheck the selection in every other group;
//! that other group's model is not dirty, so no update would re-assert it.
//!
//! Therefore each radio gets an action selector of its own, derived from its
//! [`EltId`] (`rsfusionRadio<tree>_<node>:`). A single Rust IMP is registered
//! for each selector on the one `RadioButtonTarget` class; AppKit only compares
//! selectors, so two radios never look like a native group. `Event::Clicked`
//! is reported exactly like Qt's `connect_radio_clicked`.

use std::cell::Cell;
use std::ffi::CString;

use super::super::{support, AppKitBackend};
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{define_class, msg_send, AnyThread, ClassType, DefinedClass};
use objc2_app_kit::{
    NSButton, NSButtonType, NSControlStateValueOff, NSControlStateValueOn, NSView,
};
use objc2_foundation::{NSObject, NSObjectProtocol};

struct RadioIvars {
    backend: Cell<usize>,
}

impl RadioIvars {
    fn new(backend: *mut AppKitBackend) -> Self {
        Self {
            backend: Cell::new(backend as usize),
        }
    }

    fn with(&self, f: impl FnOnce(&mut AppKitBackend)) {
        let backend = self.backend.get();
        if backend == 0 {
            return;
        }
        f(unsafe { &mut *(backend as *mut AppKitBackend) });
    }
}

define_class!(
    /// The common class behind every radio's per-instance action selector.
    // SAFETY: `NSObject` has no subclassing requirements and this class has no
    // `Drop`; every accessor is main-thread-driven by AppKit.
    #[unsafe(super(NSObject))]
    #[ivars = RadioIvars]
    struct RadioButtonTarget;

    unsafe impl NSObjectProtocol for RadioButtonTarget {}
);

impl RadioButtonTarget {
    fn new(backend: *mut AppKitBackend) -> Retained<Self> {
        let this = Self::alloc().set_ivars(RadioIvars::new(backend));
        unsafe { msg_send![super(this), init] }
    }
}

/// The action body shared by every generated radio selector.
///
/// `this` is the `RadioButtonTarget` instance AppKit sent the action to; its
/// address is also the key the backend uses to find the element, exactly as for
/// the static `clicked:` targets in `targets.rs`.
unsafe extern "C-unwind" fn radio_clicked(
    this: *mut AnyObject,
    _cmd: Sel,
    _sender: *mut AnyObject,
) {
    // SAFETY: AppKit only sends these selectors to a `RadioButtonTarget`, and
    // the class's ivars are initialized before the object is given to a button.
    let target = unsafe { &*(this as *const RadioButtonTarget) };
    let object = this as usize;
    target.ivars().with(|backend| {
        if backend.is_echoing() {
            return;
        }
        backend.fire_target_event(object, Event::Clicked);
    });
}

/// Register a selector unique to `id` on `RadioButtonTarget` and return it.
///
/// Selector names are interned process-wide, so deriving the name from the
/// element identity keeps two live radios from ever sharing one. Re-creating a
/// widget with the same id simply re-adds the same method, which the runtime
/// ignores.
fn action_selector(id: EltId) -> Sel {
    let name = CString::new(format!("rsfusionRadio{}_{}:", id.tree(), id.raw()))
        .expect("generated selector name has no NUL");
    let selector = Sel::register(&name);
    let class = RadioButtonTarget::class() as *const AnyClass as *mut AnyClass;
    // `Imp` is the runtime's type-erased function pointer; the actual signature
    // is the one passed as the type encoding below.
    let imp: Imp = unsafe {
        std::mem::transmute::<unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject), Imp>(
            radio_clicked,
        )
    };
    unsafe {
        // `- (void)<selector>:(id)sender`
        objc2::ffi::class_addMethod(class, selector, imp, c"v@:@".as_ptr());
    }
    selector
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(&support::ns_string(""), None, None, backend.mtm())
    };
    button.setButtonType(NSButtonType::Radio);
    parent.addSubview(&button);

    let target = RadioButtonTarget::new(backend as *mut AppKitBackend);
    let action = action_selector(id);
    unsafe {
        button.setTarget(Some(&target));
        button.setAction(Some(action));
    }
    backend.retain_target(id, target);

    Retained::into_super(Retained::into_super(button))
}

pub(super) fn apply(
    _backend: &mut AppKitBackend,
    _id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    match (prop, value) {
        (PropKind::Checked, PropValue::Bool(checked)) => {
            if let Some(button) = view.downcast_ref::<NSButton>() {
                let state = if *checked {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                };
                button.setState(state);
            }
            true
        }
        // `Text` (the title) is handled by the shared prop code.
        _ => false,
    }
}
