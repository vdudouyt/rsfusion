//! `<CheckBox>` — a native `NSButton` with the switch (checkbox) type.
//!
//! The shared prop handling in [`super::super::AppKitBackend::apply_prop`]
//! already gives the button its title from `Text`. What is left here is the
//! two-way `Checked` message: `setState` for model → widget, and `clicked:`
//! for widget → model, reported as [`Event::CheckToggled`].
//!
//! A checkbox has no native group, so unlike the radio button below it can use
//! one fixed action selector for every instance (`CheckBoxTarget::clicked:`).

use std::cell::Cell;

use super::super::{support, AppKitBackend};
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2::{define_class, msg_send, AnyThread, DefinedClass};
use objc2_app_kit::{
    NSButton, NSButtonType, NSControlStateValueOff, NSControlStateValueOn, NSView,
};
use objc2_foundation::{NSObject, NSObjectProtocol};

/// The per-instance half of a checkbox target: a back-pointer to the backend,
/// stored as an integer so the class can stay `Send`-agnostic like the shared
/// targets in `targets.rs`.
struct CheckBoxIvars {
    backend: Cell<usize>,
}

impl CheckBoxIvars {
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
    /// The `clicked:` target of one checkbox.
    // SAFETY: `NSObject` has no subclassing requirements and this class has no
    // `Drop`; every accessor is main-thread-driven by AppKit.
    #[unsafe(super(NSObject))]
    #[ivars = CheckBoxIvars]
    struct CheckBoxTarget;

    impl CheckBoxTarget {
        #[unsafe(method(clicked:))]
        fn clicked(&self, sender: &NSButton) {
            let checked = sender.state() == NSControlStateValueOn;
            let object = self as *const Self as usize;
            self.ivars().with(|backend| {
                if backend.is_echoing() {
                    return;
                }
                backend.fire_target_event(object, Event::CheckToggled(checked));
            });
        }
    }

    unsafe impl NSObjectProtocol for CheckBoxTarget {}
);

impl CheckBoxTarget {
    fn new(backend: *mut AppKitBackend) -> Retained<Self> {
        let this = Self::alloc().set_ivars(CheckBoxIvars::new(backend));
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(&support::ns_string(""), None, None, backend.mtm())
    };
    button.setButtonType(NSButtonType::Switch);
    parent.addSubview(&button);

    let target = CheckBoxTarget::new(backend as *mut AppKitBackend);
    unsafe {
        button.setTarget(Some(&target));
        button.setAction(Some(objc2::sel!(clicked:)));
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
        // `Text` (the title) and every other shared message stay with the
        // backend's common prop handler.
        _ => false,
    }
}
