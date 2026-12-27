//! `<TabBar>` — a single-selection `UISegmentedControl`.
//!
//! `Tabs` rebuilds the segments. The model's last `SelectedIndex` is kept in a
//! side table because rebuilding the labels resets UIKit's selection, and an
//! index may arrive before the first `Tabs` update. Programmatic writes run
//! inside the echo guard; a user change reports [`Event::TabChanged`].

use std::cell::RefCell;
use std::collections::HashMap;

use super::super::targets::{self, CallbackContext};
use super::super::{support, IosBackend};
use crate::tree::{EltId, Event};
use crate::types::{Color, PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSAttributedStringKey, NSDictionary, NSObject, NSObjectProtocol};
use objc2_ui_kit::{NSForegroundColorAttributeName, UIControlEvents, UISegmentedControl, UIView};

thread_local! {
    /// Last `SelectedIndex` sent by the model for each TabBar node.
    static TAB_SELECTED: RefCell<HashMap<EltId, i64>> = RefCell::new(HashMap::new());
}

pub(super) fn forget(id: EltId) {
    TAB_SELECTED.with(|selected| {
        selected.borrow_mut().remove(&id);
    });
}

pub(super) fn clear() {
    TAB_SELECTED.with(|selected| selected.borrow_mut().clear());
}

struct TabBarIvars {
    context: CallbackContext,
}

define_class!(
    /// The `tabChanged:` target of a segmented tab bar.
    // SAFETY: NSObject has no subclassing requirements, the class has no
    // `Drop`, and UIKit drives the control action on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TabBarIvars]
    struct TabBarTarget;

    impl TabBarTarget {
        #[unsafe(method(tabChanged:))]
        fn tab_changed(&self, sender: &UISegmentedControl) {
            let _retained_self = support::retain_receiver(self);
            let object = self as *const Self as usize;
            support::guard_callback(|| {
                let index = sender.selectedSegmentIndex();
                if index < 0 {
                    return;
                }
                self.ivars().context.with(|backend| {
                    if backend.is_echoing() {
                        return;
                    }
                    if let Some(id) = backend.id_of_target(object) {
                        TAB_SELECTED.with(|selected| {
                            selected.borrow_mut().insert(id, index as i64);
                        });
                    }
                    backend.fire_target_event(object, Event::TabChanged(index as usize));
                });
            });
        }
    }

    unsafe impl NSObjectProtocol for TabBarTarget {}
);

impl TabBarTarget {
    fn new(mtm: MainThreadMarker, backend: *mut IosBackend) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TabBarIvars {
            context: CallbackContext::new(backend),
        });
        unsafe { msg_send![super(this), init] }
    }

    fn set_backend(&self, backend: *mut IosBackend) {
        self.ivars().context.set(backend);
    }

    fn clear_backend(&self) {
        self.ivars().context.clear();
    }
}

targets::impl_backend_callback!(TabBarTarget);

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    forget(id);
    let mtm = backend.mtm();
    let bar = UISegmentedControl::initWithFrame(
        mtm.alloc::<UISegmentedControl>(),
        CGRect::new(CGPoint::ZERO, CGSize::ZERO),
    );
    bar.setMomentary(false);
    bar.setApportionsSegmentWidthsByContent(true);

    let target = TabBarTarget::new(mtm, backend as *mut IosBackend);
    // SAFETY: `target` is retained by the backend for the widget's lifetime
    // and implements `tabChanged:` on the main thread.
    unsafe {
        bar.addTarget_action_forControlEvents(
            Some(&target),
            sel!(tabChanged:),
            UIControlEvents::ValueChanged,
        );
    }
    backend.retain_target(id, target);

    parent.addSubview(&bar);
    Retained::into_super(Retained::into_super(bar))
}

fn quiet(backend: &mut IosBackend, write: impl FnOnce()) {
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    write();
    backend.suppress_echo = previous;
}

pub(super) fn apply(
    backend: &mut IosBackend,
    id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(bar) = view.downcast_ref::<UISegmentedControl>() else {
        return false;
    };

    match (prop, value) {
        (PropKind::Tabs, PropValue::Options(tabs)) => {
            let chosen = TAB_SELECTED.with(|selected| selected.borrow().get(&id).copied());
            let count = tabs.len() as i64;
            let selected = match chosen {
                Some(index) if index < 0 => -1,
                Some(index) if index < count => index,
                _ if count > 0 => 0,
                _ => -1,
            };
            TAB_SELECTED.with(|stored| {
                stored.borrow_mut().insert(id, selected);
            });
            quiet(backend, || {
                bar.removeAllSegments();
                for (index, label) in tabs.iter().enumerate() {
                    bar.insertSegmentWithTitle_atIndex_animated(
                        Some(&support::ns_string(label)),
                        index,
                        false,
                    );
                }
                bar.setSelectedSegmentIndex(selected as isize);
            });
            true
        }
        (PropKind::SelectedIndex, PropValue::Int(index)) => {
            let index = *index;
            TAB_SELECTED.with(|selected| {
                selected.borrow_mut().insert(id, index);
            });
            let count = bar.numberOfSegments() as i64;
            if index < 0 {
                quiet(backend, || bar.setSelectedSegmentIndex(-1));
            } else if index < count {
                quiet(backend, || bar.setSelectedSegmentIndex(index as isize));
            }
            true
        }
        (PropKind::FgColor, PropValue::Color(color)) => {
            let attributes = if *color == Color::Inherit {
                None
            } else {
                let ui_color = support::ui_color(*color);
                let color_object: &AnyObject = unsafe { support::as_object(&*ui_color) };
                let key: &NSAttributedStringKey = unsafe { NSForegroundColorAttributeName };
                let dictionary: Retained<NSDictionary<NSAttributedStringKey, AnyObject>> =
                    NSDictionary::from_slices(&[key], &[color_object]);
                Some(dictionary)
            };
            // SAFETY: main-thread UIKit call; the dictionary carries a valid
            // foreground-colour attribute.
            unsafe {
                bar.setTitleTextAttributes_forState(
                    attributes.as_deref(),
                    objc2_ui_kit::UIControlState::Normal,
                );
                bar.setTitleTextAttributes_forState(
                    attributes.as_deref(),
                    objc2_ui_kit::UIControlState::Selected,
                );
            }
            true
        }
        (PropKind::Enabled, PropValue::Bool(enabled)) => {
            bar.setEnabled(*enabled);
            true
        }
        _ => false,
    }
}

pub(super) fn query(
    _backend: &IosBackend,
    _id: EltId,
    view: &UIView,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let bar = view.downcast_ref::<UISegmentedControl>()?;
    let fitted = bar.sizeThatFits(CGSize::new(10_000.0, 10_000.0));
    let intrinsic = bar.intrinsicContentSize();
    let width = fitted.width.max(intrinsic.width);
    let height = fitted.height.max(intrinsic.height);
    let natural_width = if width.is_finite() && width > 0.0 {
        width
    } else {
        100.0
    };
    let natural_height = if height.is_finite() && height > 0.0 {
        height
    } else {
        20.0
    };
    let width = match what {
        QueryKind::SizeHint => natural_width.max(100.0),
        QueryKind::MinSizeHint => 40.0,
    };
    Some((width.round() as i32, natural_height.round() as i32))
}
