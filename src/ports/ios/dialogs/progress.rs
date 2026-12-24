//! Modeless progress overlays inside the main window.
//!
//! A progress dialog is a small card (`UILabel`, `UIProgressView` and an
//! optional Cancel `UIButton`) added to the main content view and keyed by the
//! `u64` handle the public API sees. `set_value` updates the controls and
//! pumps one short run-loop slice so UIKit paints and the Cancel button can
//! react while the caller's loop keeps running on the UI thread.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSObject, NSObjectProtocol};
use objc2_ui_kit::{
    NSObjectUIAccessibility, UIButton, UIButtonConfiguration, UIButtonType, UIColor,
    UIControlEvents, UILabel, UIProgressView, UIProgressViewStyle, UIView, UIViewAutoresizing,
};

use super::super::{support, IosBackend};

struct CancelIvars {
    cancelled: Rc<Cell<bool>>,
}

define_class!(
    /// Cancel-button target. It carries no backend pointer, only the shared
    /// cancellation cell owned by the progress entry.
    // SAFETY: NSObject has no subclassing requirements, the class has no
    // `Drop`, and UIKit invokes the action on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = CancelIvars]
    struct ProgressCancelTarget;

    impl ProgressCancelTarget {
        #[unsafe(method(cancelTapped:))]
        fn cancel_tapped(&self, _sender: &AnyObject) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                self.ivars().cancelled.set(true);
            });
        }
    }

    unsafe impl NSObjectProtocol for ProgressCancelTarget {}
);

impl ProgressCancelTarget {
    fn new(mtm: MainThreadMarker, cancelled: Rc<Cell<bool>>) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(CancelIvars { cancelled });
        unsafe { msg_send![super(this), init] }
    }
}

struct TableEntry {
    overlay: Retained<UIView>,
    label: Retained<UILabel>,
    progress: Retained<UIProgressView>,
    _cancel_target: Option<Retained<ProgressCancelTarget>>,
    min: i64,
    max: i64,
    cancelled: Rc<Cell<bool>>,
}

thread_local! {
    static DIALOGS: RefCell<HashMap<u64, TableEntry>> = RefCell::new(HashMap::new());
    static NEXT_ID: Cell<u64> = const { Cell::new(1) };
}

pub(super) fn open(
    backend: &mut IosBackend,
    title: &str,
    label: &str,
    min: i64,
    max: i64,
    cancelable: bool,
) -> u64 {
    let mtm = backend.mtm();
    let parent = backend.main_content_view();
    let bounds = parent.bounds();
    let parent_width = if bounds.size.width > 0.0 {
        bounds.size.width
    } else {
        320.0
    };
    let parent_height = if bounds.size.height > 0.0 {
        bounds.size.height
    } else {
        480.0
    };
    let width = (parent_width - 40.0).clamp(220.0, 340.0);
    let height = if cancelable { 116.0 } else { 78.0 };

    let overlay = UIView::initWithFrame(
        mtm.alloc::<UIView>(),
        CGRect::new(
            CGPoint::new((parent_width - width) / 2.0, (parent_height - height) / 2.0),
            CGSize::new(width, height),
        ),
    );
    overlay.setBackgroundColor(Some(&UIColor::secondarySystemBackgroundColor()));
    overlay.setAutoresizingMask(
        UIViewAutoresizing::FlexibleLeftMargin
            | UIViewAutoresizing::FlexibleRightMargin
            | UIViewAutoresizing::FlexibleTopMargin
            | UIViewAutoresizing::FlexibleBottomMargin,
    );
    if !title.is_empty() {
        overlay.setAccessibilityLabel(Some(&support::ns_string(title)), mtm);
    }

    let label_field = UILabel::new(mtm);
    label_field.setText(Some(&support::ns_string(label)));
    label_field.setNumberOfLines(1);
    label_field.setFrame(CGRect::new(
        CGPoint::new(16.0, 12.0),
        CGSize::new((width - 32.0).max(0.0), 22.0),
    ));
    overlay.addSubview(&label_field);

    let progress = UIProgressView::initWithFrame(
        mtm.alloc::<UIProgressView>(),
        CGRect::new(
            CGPoint::new(16.0, 44.0),
            CGSize::new((width - 32.0).max(0.0), 8.0),
        ),
    );
    progress.setProgressViewStyle(UIProgressViewStyle::Default);
    let fraction = fraction(min, max, min);
    progress.setProgress(fraction);
    overlay.addSubview(&progress);

    let cancelled = Rc::new(Cell::new(false));
    let cancel_target = if cancelable {
        let target = ProgressCancelTarget::new(mtm, Rc::clone(&cancelled));
        let button = UIButton::buttonWithType(UIButtonType::System, mtm);
        let config = UIButtonConfiguration::filledButtonConfiguration(mtm);
        config.setTitle(Some(&support::ns_string("Cancel")));
        button.setConfiguration(Some(&config));
        button.setFrame(CGRect::new(
            CGPoint::new(width - 16.0 - 92.0, 68.0),
            CGSize::new(92.0, 34.0),
        ));
        // SAFETY: the target is stored in the entry until the overlay is
        // removed and implements `cancelTapped:` on the main thread.
        unsafe {
            button.addTarget_action_forControlEvents(
                Some(&target),
                sel!(cancelTapped:),
                UIControlEvents::TouchUpInside,
            );
        }
        overlay.addSubview(&button);
        Some(target)
    } else {
        None
    };

    parent.addSubview(&overlay);

    let id = NEXT_ID.with(|next| {
        let id = next.get();
        next.set(id.wrapping_add(1).max(1));
        id
    });
    DIALOGS.with(|dialogs| {
        dialogs.borrow_mut().insert(
            id,
            TableEntry {
                overlay,
                label: label_field,
                progress,
                _cancel_target: cancel_target,
                min,
                max,
                cancelled,
            },
        );
    });
    id
}

pub(super) fn set_value(id: u64, value: i64, label: &str) {
    let parts = DIALOGS.with(|dialogs| {
        dialogs.borrow().get(&id).map(|entry| {
            (
                entry.progress.clone(),
                entry.label.clone(),
                entry.min,
                entry.max,
            )
        })
    });
    let Some((progress, label_field, min, max)) = parts else {
        return;
    };
    let value = if min <= max {
        value.clamp(min, max)
    } else {
        value
    };
    progress.setProgress(fraction(min, max, value));
    if !label.is_empty() {
        label_field.setText(Some(&support::ns_string(label)));
    }
    super::common::pump_once();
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
    entry.overlay.removeFromSuperview();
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
        entry.overlay.removeFromSuperview();
    }
}

fn fraction(min: i64, max: i64, value: i64) -> f32 {
    if max > min {
        ((value - min) as f64 / (max - min) as f64).clamp(0.0, 1.0) as f32
    } else if value >= max {
        1.0
    } else {
        0.0
    }
}
