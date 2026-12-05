//! `<ScrollBar>` — a native `NSScroller`.
//!
//! `NSScroller` speaks a 0..1 `doubleValue`, while WidgetLab's scroll bar
//! carries the integer `Min`/`Max`/`Value`/`PageStep` vocabulary of Qt's
//! `QScrollBar`. This module keeps the template-side range in a side table
//! (a `HashMap<EltId, ScrollBarState>`, owned by this file rather than by the
//! backend) and translates in both directions.
//!
//! Orientation: an `NSScroller` takes its axis from the shape of the frame it
//! is *created* with — wider than tall is horizontal, taller than wide is
//! vertical — and AppKit never revisits that decision when the frame is
//! resized. There is no public orientation setter, so a declared `horizontal=`
//! that differs from the default is handled by building a replacement scroller
//! in `Orientation` and swapping it into the backend's widget map. The layout
//! frame then only decides how much room the bar gets.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use super::super::AppKitBackend;
use crate::tree::{EltId, Event};
use crate::types::{PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass};
use objc2_app_kit::{NSScroller, NSScrollerPart, NSScrollerStyle, NSView};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize};

/// The integer range a template declared for one scroll bar, plus the last
/// value pushed into it. Kept beside the native view because `NSScroller` has
/// nowhere to store an arbitrary `min`/`max`/`page`.
struct ScrollBarState {
    min: i64,
    max: i64,
    page: i64,
    value: i64,
    /// `horizontal=` as declared. Defaults to vertical, like `QScrollBar`.
    horizontal: bool,
}

impl Default for ScrollBarState {
    fn default() -> Self {
        // Qt's `QScrollBar` starts at 0..100 with a page step of 10, vertical.
        Self {
            min: 0,
            max: 100,
            page: 10,
            value: 0,
            horizontal: false,
        }
    }
}

impl ScrollBarState {
    fn span(&self) -> i64 {
        (self.max - self.min).max(0)
    }

    /// The knob position `NSScroller` expects, in 0..1.
    fn position(&self) -> f64 {
        let span = self.span();
        if span == 0 {
            0.0
        } else {
            ((self.value - self.min) as f64 / span as f64).clamp(0.0, 1.0)
        }
    }

    /// `PageStep / (max - min + PageStep)` — the share of the track the knob
    /// occupies, so the scroll bar communicates how much of the content fits.
    fn knob_proportion(&self) -> f64 {
        let span = self.span() as f64;
        let page = self.page.max(0) as f64;
        if span <= 0.0 {
            1.0
        } else {
            (page / (span + page)).clamp(0.0, 1.0)
        }
    }

    fn value_at(&self, position: f64) -> i64 {
        let span = self.span();
        (self.min as f64 + position.clamp(0.0, 1.0) * span as f64).round() as i64
    }

    /// Map one action from the native scroller to a new template value. A knob
    /// drag reports the knob position; the page and line parts report the same
    /// place the Qt scroll bar moves to when its groove is clicked.
    // The line-step parts and their arrows are deprecated on macOS but still
    // delivered for legacy scrollers; there is no replacement for a widget that
    // is a scroll bar rather than part of a scroll view.
    #[allow(deprecated)]
    fn value_for_part(&self, part: NSScrollerPart, position: f64) -> Option<i64> {
        if part == NSScrollerPart::Knob || part == NSScrollerPart::KnobSlot {
            Some(self.value_at(position))
        } else if part == NSScrollerPart::DecrementPage {
            Some(self.value.saturating_sub(self.page.max(1)).max(self.min))
        } else if part == NSScrollerPart::IncrementPage {
            Some(self.value.saturating_add(self.page.max(1)).min(self.max))
        } else if part == NSScrollerPart::DecrementLine {
            Some(self.value.saturating_sub(1).max(self.min))
        } else if part == NSScrollerPart::IncrementLine {
            Some(self.value.saturating_add(1).min(self.max))
        } else {
            None
        }
    }
}

thread_local! {
    /// One entry per live `ScrollBar` node. `EltId` is unique for the lifetime
    /// of a process, so entries left behind by destroyed widgets are inert;
    /// there is no destroy hook in the widget contract to clear them from.
    static SCROLL_BARS: RefCell<HashMap<EltId, ScrollBarState>> = RefCell::new(HashMap::new());
}

fn with_state<R>(id: EltId, f: impl FnOnce(&mut ScrollBarState) -> R) -> R {
    SCROLL_BARS.with(|bars| f(bars.borrow_mut().entry(id).or_default()))
}

/// Instance data of the scroll bar's action target: the backend to re-enter
/// and the node whose integer range the 0..1 position has to be mapped back to.
pub(super) struct ScrollBarTargetIvars {
    backend: Cell<usize>,
    id: EltId,
}

impl ScrollBarTargetIvars {
    fn new(backend: *mut AppKitBackend, id: EltId) -> Self {
        Self {
            backend: Cell::new(backend as usize),
            id,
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
    /// The action target of a scroller; AppKit sends it while the user drags
    /// the knob or clicks in the track.
    // SAFETY: NSObject has no subclassing requirements and this class has no
    // `Drop`; every accessor is main-thread-driven by AppKit.
    #[unsafe(super(NSObject))]
    #[ivars = ScrollBarTargetIvars]
    pub(super) struct ScrollBarTarget;

    impl ScrollBarTarget {
        #[unsafe(method(scrolled:))]
        fn scrolled(&self, sender: &NSScroller) {
            let position = sender.doubleValue();
            let part = sender.hitPart();
            let id = self.ivars().id;
            self.ivars().with(|backend| {
                if backend.is_echoing() {
                    return;
                }
                let value = with_state(id, |state| state.value_for_part(part, position));
                if let Some(value) = value {
                    backend.fire_event(id, Event::ValueChanged(value));
                }
            });
        }
    }

    unsafe impl NSObjectProtocol for ScrollBarTarget {}
);

impl ScrollBarTarget {
    fn new(backend: *mut AppKitBackend, id: EltId) -> Retained<Self> {
        let this = Self::alloc().set_ivars(ScrollBarTargetIvars::new(backend, id));
        unsafe { msg_send![super(this), init] }
    }
}

/// The size a scroller of this axis asks for. `NSScroller` reports (0, 0), and
/// a horizontal bar laid out at the vertical default (20x100) leaves a tall
/// empty cell, so the module answers for it.
pub(super) fn query(
    _backend: &AppKitBackend,
    id: EltId,
    _view: &NSView,
    what: QueryKind,
) -> Option<(i32, i32)> {
    let horizontal = with_state(id, |state| state.horizontal);
    Some(match (what, horizontal) {
        (QueryKind::SizeHint, true) => (100, 16),
        (QueryKind::SizeHint, false) => (16, 100),
        (QueryKind::MinSizeHint, true) => (40, 16),
        (QueryKind::MinSizeHint, false) => (16, 40),
    })
}

pub(super) fn create(backend: &mut AppKitBackend, id: EltId, parent: &NSView) -> Retained<NSView> {
    // An arena slot can be reused after its node is destroyed, so start every
    // new scroll bar from the Qt defaults instead of inheriting the old entry.
    SCROLL_BARS.with(|bars| {
        bars.borrow_mut().insert(id, ScrollBarState::default());
    });

    // A vertical bar is `QScrollBar`'s default; a horizontal one is rebuilt as
    // soon as the template's `horizontal=` arrives.
    let scroller = new_scroller(backend, id, false);
    parent.addSubview(&scroller);
    sync(backend, &scroller, id);
    Retained::into_super(Retained::into_super(scroller))
}

pub(super) fn apply(
    backend: &mut AppKitBackend,
    id: EltId,
    view: &NSView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(scroller) = view.downcast_ref::<NSScroller>() else {
        return false;
    };

    match (prop, value) {
        (PropKind::Min, PropValue::Int(v)) => {
            with_state(id, |state| {
                state.min = *v;
                state.max = state.max.max(state.min);
                state.value = state.value.clamp(state.min, state.max);
            });
            sync(backend, scroller, id);
            true
        }
        (PropKind::Max, PropValue::Int(v)) => {
            with_state(id, |state| {
                state.max = (*v).max(state.min);
                state.value = state.value.clamp(state.min, state.max);
            });
            sync(backend, scroller, id);
            true
        }
        (PropKind::PageStep, PropValue::Int(v)) => {
            with_state(id, |state| state.page = (*v).max(0));
            sync(backend, scroller, id);
            true
        }
        (PropKind::Value, PropValue::Int(v)) => {
            with_state(id, |state| {
                state.value = (*v).clamp(state.min, state.max);
            });
            sync(backend, scroller, id);
            true
        }
        (PropKind::Orientation, PropValue::Bool(horizontal)) => {
            let changed = with_state(id, |state| {
                let changed = state.horizontal != *horizontal;
                state.horizontal = *horizontal;
                changed
            });
            if changed {
                rebuild(backend, id, scroller, *horizontal);
            }
            true
        }
        _ => false,
    }
}

/// A scroller of the requested axis, with its own action target retained by the
/// backend. The frame's shape is what fixes the axis, so it must be right here.
fn new_scroller(backend: &mut AppKitBackend, id: EltId, horizontal: bool) -> Retained<NSScroller> {
    let size = if horizontal {
        NSSize::new(100.0, 16.0)
    } else {
        NSSize::new(16.0, 100.0)
    };
    let scroller = NSScroller::initWithFrame(
        backend.mtm().alloc(),
        NSRect::new(NSPoint::new(0.0, 0.0), size),
    );
    // Qt reports every step of a drag; NSScroller only does so when continuous.
    scroller.setContinuous(true);
    // The system default is the overlay style, whose knob is invisible until
    // the user scrolls or hovers. A `QScrollBar` is always visible, and so is
    // the widget a template lays out explicitly, so ask for the legacy style.
    scroller.setScrollerStyle(NSScrollerStyle::Legacy);
    // A standalone `NSScroller` starts out disabled (a scroll view enables the
    // one it owns), and a disabled scroller draws no knob at all.
    scroller.setEnabled(true);

    let target = ScrollBarTarget::new(backend as *mut AppKitBackend, id);
    unsafe {
        scroller.setTarget(Some(&target));
        scroller.setAction(Some(sel!(scrolled:)));
    }
    backend.retain_target(id, target);
    scroller
}

/// Swap in a scroller of the other axis, keeping the frame the layout gave the
/// old one and the knob position the model gave the side table.
fn rebuild(backend: &mut AppKitBackend, id: EltId, old: &NSScroller, horizontal: bool) {
    let replacement = new_scroller(backend, id, horizontal);
    replacement.setFrame(old.frame());
    if let Some(parent) = unsafe { old.superview() } {
        parent.addSubview(&replacement);
    }
    old.removeFromSuperview();

    sync(backend, &replacement, id);

    // Later properties are looked up through the backend's map, so the new
    // view has to take the old one's place there too.
    let view: Retained<NSView> = Retained::into_super(Retained::into_super(replacement));
    backend.widgets.insert(id, view);
}

/// Push the side table's position and knob share into the native scroller.
/// Programmatic writes are muted: they are model updates, not user scrolling.
// `setFloatValue:knobProportion:` is the only setter that moves the knob rect;
// the separate `setDoubleValue`/`setKnobProportion` pair is deprecated too and
// does not. AppKit has no replacement for the one-shot call.
#[allow(deprecated)]
fn sync(backend: &mut AppKitBackend, scroller: &NSScroller, id: EltId) {
    let (position, proportion) =
        with_state(id, |state| (state.position(), state.knob_proportion()));
    quiet(backend, || {
        // The single-shot setter is what moves the knob; setting the value and
        // the proportion separately leaves the cell's knob rect untouched.
        scroller.setFloatValue_knobProportion(position as f32, proportion);
        NSView::setNeedsDisplay(scroller, true);
    });
}

/// Run a programmatic write that must not be reported back as a user scroll.
fn quiet(backend: &mut AppKitBackend, write: impl FnOnce()) {
    let previous = backend.suppress_echo;
    backend.suppress_echo = true;
    write();
    backend.suppress_echo = previous;
}
