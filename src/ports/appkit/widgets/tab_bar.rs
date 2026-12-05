//! `<TabBar>` — a native `NSSegmentedControl` in single-selection mode.
//!
//! Qt uses a standalone `QTabBar`, and the tab *pages* are separate widgets
//! that the runner shows and hides on `Event::TabChanged`; the bar is the only
//! thing this module owns. The closest AppKit control for that shape is
//! `NSSegmentedControl` with `NSSegmentSwitchTrackingSelectOne`: it is a strip
//! of labels in which exactly one is current, and it reports a click through a
//! single target/action. `NSTabView` with `TopTabsBezelBorder` was the other
//! candidate, but it is a container: it brings its own page area and bezel
//! around the whole frame the layout gives the bar, and its `NSTabViewItem`s
//! want a content view each that WidgetLab would have to leave empty. The
//! segmented control is just the strip.
//!
//! `NSSegmentDistributionFit` keeps the segments at their natural width and
//! left-aligned, matching `QTabBar`; the default would stretch every tab
//! across the full bar.
//!
//! Messages: `Tabs` (an `Options` list) rebuilds the labels, `SelectedIndex`
//! selects one. Both are programmatic writes, so they run inside
//! [`quiet`] and the target ignores the action while the backend is echoing.
//! The model's index is also kept in a side table: rebuilding the segment
//! labels resets AppKit's own selection, and `SelectedIndex` may arrive
//! before the first `Tabs` on a fresh widget.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use super::super::{support, AppKitBackend};
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue};
use objc2::rc::Retained;
use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass};
use objc2_app_kit::{NSSegmentDistribution, NSSegmentSwitchTracking, NSSegmentedControl, NSView};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};

thread_local! {
    /// The last `SelectedIndex` each TabBar node was given, keyed by element.
    /// `EltId` is unique for the life of the process, so entries left behind
    /// by destroyed widgets are inert; the widget contract has no destroy
    /// hook to clear them from (the scroll bar keeps its range the same way).
    static TAB_SELECTED: RefCell<HashMap<EltId, i64>> = RefCell::new(HashMap::new());
}

/// Instance data of the tab bar's action target: the backend to re-enter,
/// stored as an integer like the other per-widget targets.
struct TabBarIvars {
    backend: Cell<usize>,
}

impl TabBarIvars {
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
    /// The `tabChanged:` target of one tab bar.
    // SAFETY: `NSObject` has no subclassing requirements and this class has no
    // `Drop`; every accessor is main-thread-driven by AppKit.
    #[unsafe(super(NSObject))]
    #[ivars = TabBarIvars]
    struct TabBarTarget;

    impl TabBarTarget {
        #[unsafe(method(tabChanged:))]
        fn tab_changed(&self, sender: &NSSegmentedControl) {
            let index = sender.selectedSegment();
            let object = self as *const Self as usize;
            self.ivars().with(|backend| {
                if backend.is_echoing() || index < 0 {
                    return;
                }
                backend.fire_target_event(object, Event::TabChanged(index as usize));
            });
        }
    }

    unsafe impl NSObjectProtocol for TabBarTarget {}
);

impl TabBarTarget {
    fn new(backend: *mut AppKitBackend) -> Retained<Self> {
        let this = Self::alloc().set_ivars(TabBarIvars::new(backend));
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    let bar = NSSegmentedControl::initWithFrame(
        backend.mtm().alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
    );
    // One current tab, and no momentary highlight: a click moves the
    // selection, it does not just flash the segment.
    bar.setTrackingMode(NSSegmentSwitchTracking::SelectOne);
    // Labels keep their natural width and sit left-aligned, like a QTabBar,
    // instead of being stretched over the whole layout frame.
    bar.setSegmentDistribution(NSSegmentDistribution::Fit);
    parent.addSubview(&bar);

    let target = TabBarTarget::new(backend as *mut AppKitBackend);
    unsafe {
        bar.setTarget(Some(&target));
        bar.setAction(Some(sel!(tabChanged:)));
    }
    backend.retain_target(id, target);

    Retained::into_super(Retained::into_super(bar))
}

pub(super) fn apply(
    backend: &mut AppKitBackend,
    id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(bar) = view.downcast_ref::<NSSegmentedControl>() else {
        return false;
    };

    match (prop, value) {
        (PropKind::Tabs, PropValue::Options(tabs)) => {
            let chosen = TAB_SELECTED.with(|selected| selected.borrow().get(&id).copied());
            let count = tabs.len() as i64;
            let selected = match chosen {
                // An explicitly cleared selection stays cleared.
                Some(index) if index < 0 => -1,
                Some(index) if index < count => index,
                // A model index past the end, or no `SelectedIndex` yet: Qt's
                // `addTab` leaves the first tab current.
                _ if count > 0 => 0,
                _ => -1,
            };
            quiet(backend, || {
                // Drop the old labels first: `setSegmentCount` grows the
                // segment list, it does not clear the existing labels.
                bar.setSegmentCount(0);
                bar.setSegmentCount(count as isize);
                for (index, label) in tabs.iter().enumerate() {
                    bar.setLabel_forSegment(&support::ns_string(label), index as isize);
                }
                bar.setSelectedSegment(selected as isize);
            });
            true
        }
        (PropKind::SelectedIndex, PropValue::Int(index)) => {
            let index = *index;
            TAB_SELECTED.with(|selected| {
                selected.borrow_mut().insert(id, index);
            });
            let count = bar.segmentCount() as i64;
            // Qt ignores an out-of-range `setCurrentIndex`; recording the
            // value above still lets a later `Tabs` rebuild honour it.
            if index < 0 {
                quiet(backend, || bar.setSelectedSegment(-1));
            } else if index < count {
                quiet(backend, || bar.setSelectedSegment(index as isize));
            }
            true
        }
        // Geometry, visibility, tooltip and the rest stay with the shared
        // handler.
        _ => false,
    }
}

/// Run a programmatic selection that must not be reported back as a user
/// switch, preserving the flag's previous value in case a write nested us.
fn quiet(backend: &mut AppKitBackend, write: impl FnOnce()) {
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    write();
    backend.suppress_echo = previous;
}
