//! `<ScrollBar>` — a custom `UIView` drawing a system-colored track and thumb.
//!
//! UIKit has no standalone scroll bar control, so this is a small native view
//! with a pan gesture for dragging the thumb and a tap gesture for paging the
//! track. The integer `Min`/`Max`/`Value`/`PageStep` model lives in a side
//! table and maps to the 0..1 knob position and proportion the AppKit
//! `NSScroller` port uses. User changes report [`Event::ValueChanged`].

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use super::super::targets::{self, CallbackContext};
use super::super::{support, IosBackend};
use crate::tree::{EltId, Event};
use crate::types::{Color, PropKind, PropValue, QueryKind};
use objc2::rc::Retained;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSObject, NSObjectProtocol};
use objc2_ui_kit::{
    UIBezierPath, UIColor, UIGestureRecognizerState, UIPanGestureRecognizer,
    UITapGestureRecognizer, UIView, UIViewContentMode,
};

#[derive(Clone, Copy)]
struct ScrollBarState {
    min: i64,
    max: i64,
    page: i64,
    value: i64,
    /// `horizontal=` as declared. Defaults to vertical, like `QScrollBar`.
    horizontal: bool,
    /// Explicit thumb colour from `fgcolor=`, or `None` for the system color.
    fg: Option<Color>,
}

impl Default for ScrollBarState {
    fn default() -> Self {
        Self {
            min: 0,
            max: 100,
            page: 10,
            value: 0,
            horizontal: false,
            fg: None,
        }
    }
}

impl ScrollBarState {
    fn span(&self) -> i64 {
        (self.max - self.min).max(0)
    }

    fn position(&self) -> f64 {
        let span = self.span();
        if span == 0 {
            0.0
        } else {
            ((self.value - self.min) as f64 / span as f64).clamp(0.0, 1.0)
        }
    }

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

    fn page_value(&self, forward: bool) -> i64 {
        if forward {
            self.value.saturating_add(self.page.max(1)).min(self.max)
        } else {
            self.value.saturating_sub(self.page.max(1)).max(self.min)
        }
    }
}

thread_local! {
    /// One entry per live ScrollBar node, reset on create and removed on
    /// destroy.
    static SCROLL_BARS: RefCell<HashMap<EltId, ScrollBarState>> = RefCell::new(HashMap::new());
}

fn with_state<R>(id: EltId, f: impl FnOnce(&mut ScrollBarState) -> R) -> R {
    SCROLL_BARS.with(|bars| f(bars.borrow_mut().entry(id).or_default()))
}

pub(super) fn forget(id: EltId) {
    SCROLL_BARS.with(|bars| {
        bars.borrow_mut().remove(&id);
    });
}

pub(super) fn clear() {
    SCROLL_BARS.with(|bars| bars.borrow_mut().clear());
}

const TRACK_INSET: f64 = 2.0;

/// The track and thumb rectangles for the current state and view bounds.
fn geometry(bounds: CGRect, state: &ScrollBarState) -> (CGRect, CGRect) {
    let width = bounds.size.width.max(0.0);
    let height = bounds.size.height.max(0.0);
    let inset_x = TRACK_INSET.min(width / 2.0);
    let inset_y = TRACK_INSET.min(height / 2.0);
    let track = CGRect::new(
        CGPoint::new(inset_x, inset_y),
        CGSize::new(
            (width - 2.0 * inset_x).max(0.0),
            (height - 2.0 * inset_y).max(0.0),
        ),
    );
    let proportion = state.knob_proportion();
    let position = state.position();
    let (track_len, cross_origin, cross_len) = if state.horizontal {
        (track.size.width, track.origin.y, track.size.height)
    } else {
        (track.size.height, track.origin.x, track.size.width)
    };
    if track_len <= 0.0 || cross_len <= 0.0 {
        return (track, CGRect::new(CGPoint::ZERO, CGSize::ZERO));
    }
    let min_len = 16.0_f64.min(track_len);
    let thumb_len = (track_len * proportion).max(min_len).min(track_len);
    let travel = (track_len - thumb_len).max(0.0);
    let start = if state.horizontal {
        track.origin.x
    } else {
        track.origin.y
    } + position * travel;
    let thumb = if state.horizontal {
        CGRect::new(
            CGPoint::new(start, cross_origin),
            CGSize::new(thumb_len, cross_len),
        )
    } else {
        CGRect::new(
            CGPoint::new(cross_origin, start),
            CGSize::new(cross_len, thumb_len),
        )
    };
    (track, thumb)
}

struct ScrollBarViewIvars {
    id: EltId,
}

define_class!(
    /// The drawing surface of one scroll bar.
    // SAFETY: UIView is main-thread-only, the class has no `Drop`, and all
    // state lives in the scroll-bar side table.
    #[unsafe(super(UIView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ScrollBarViewIvars]
    struct ScrollBarView;

    impl ScrollBarView {
        #[unsafe(method(traitCollectionDidChange:))]
        fn trait_collection_did_change(
            &self,
            _previous: Option<&objc2_ui_kit::UITraitCollection>,
        ) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| self.setNeedsDisplay());
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _rect: CGRect) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let id = self.ivars().id;
                let Some(state) = SCROLL_BARS.with(|bars| bars.borrow().get(&id).copied()) else {
                    return;
                };
                let (track, thumb) = geometry(self.bounds(), &state);
                if track.size.width <= 0.0 || track.size.height <= 0.0 {
                    return;
                }
                let track_radius = track.size.width.min(track.size.height) / 2.0;
                let track_path =
                    UIBezierPath::bezierPathWithRoundedRect_cornerRadius(track, track_radius);
                let track_color = UIColor::systemFillColor();
                track_color.setFill();
                track_path.fill();

                if thumb.size.width > 0.0 && thumb.size.height > 0.0 {
                    let thumb_radius = thumb.size.width.min(thumb.size.height) / 2.0;
                    let thumb_path =
                        UIBezierPath::bezierPathWithRoundedRect_cornerRadius(thumb, thumb_radius);
                    let thumb_color = state
                        .fg
                        .map(support::ui_color)
                        .unwrap_or_else(UIColor::separatorColor);
                    thumb_color.setFill();
                    thumb_path.fill();
                }
            });
        }
    }

    unsafe impl NSObjectProtocol for ScrollBarView {}
);

impl ScrollBarView {
    fn new(mtm: MainThreadMarker, id: EltId) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ScrollBarViewIvars { id });
        unsafe {
            msg_send![
                super(this),
                initWithFrame: CGRect::new(CGPoint::ZERO, CGSize::ZERO)
            ]
        }
    }
}

struct ScrollBarTargetIvars {
    context: CallbackContext,
    id: EltId,
    grabbing: Cell<bool>,
    grab_offset: Cell<f64>,
    last_value: Cell<Option<i64>>,
}

define_class!(
    /// Gesture target for dragging the thumb and tapping the track.
    // SAFETY: NSObject has no subclassing requirements, the class has no
    // `Drop`, and UIKit drives gesture recognizers on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ScrollBarTargetIvars]
    struct ScrollBarTarget;

    impl ScrollBarTarget {
        #[unsafe(method(panChanged:))]
        fn pan_changed(&self, sender: &UIPanGestureRecognizer) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let id = self.ivars().id;
                let Some(view) = sender.view() else {
                    return;
                };
                let state = with_state(id, |state| *state);
                let (track, thumb) = geometry(view.bounds(), &state);
                let point = sender.locationInView(Some(&*view));
                let coordinate = if state.horizontal { point.x } else { point.y };
                let gesture_state = sender.state();

                if gesture_state == UIGestureRecognizerState::Began {
                    let inside = point.x >= thumb.origin.x
                        && point.x <= thumb.origin.x + thumb.size.width
                        && point.y >= thumb.origin.y
                        && point.y <= thumb.origin.y + thumb.size.height;
                    self.ivars().grabbing.set(inside);
                    self.ivars().last_value.set(Some(state.value));
                    if inside {
                        let thumb_start = if state.horizontal {
                            thumb.origin.x
                        } else {
                            thumb.origin.y
                        };
                        self.ivars().grab_offset.set(coordinate - thumb_start);
                    }
                    return;
                }
                if gesture_state == UIGestureRecognizerState::Changed {
                    if !self.ivars().grabbing.get() {
                        return;
                    }
                    let (track_start, track_len, thumb_len) = if state.horizontal {
                        (track.origin.x, track.size.width, thumb.size.width)
                    } else {
                        (track.origin.y, track.size.height, thumb.size.height)
                    };
                    let travel = (track_len - thumb_len).max(0.0);
                    let position = if travel > 0.0 {
                        ((coordinate - track_start - self.ivars().grab_offset.get()) / travel)
                            .clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let value = state.value_at(position);
                    if self.ivars().last_value.get() == Some(value) {
                        return;
                    }
                    // Move the thumb immediately; do not wait for the model
                    // echo (the widget may be unbound or the model may clamp).
                    with_state(id, |state| state.value = value);
                    view.setNeedsDisplay();
                    self.ivars().last_value.set(Some(value));
                    self.ivars().context.with(|backend| {
                        if backend.is_echoing() {
                            return;
                        }
                        backend.fire_event(id, Event::ValueChanged(value));
                    });
                    return;
                }
                if gesture_state == UIGestureRecognizerState::Ended
                    || gesture_state == UIGestureRecognizerState::Cancelled
                    || gesture_state == UIGestureRecognizerState::Failed
                {
                    self.ivars().grabbing.set(false);
                    self.ivars().last_value.set(None);
                }
            });
        }

        #[unsafe(method(trackTapped:))]
        fn track_tapped(&self, sender: &UITapGestureRecognizer) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let id = self.ivars().id;
                let Some(view) = sender.view() else {
                    return;
                };
                let state = with_state(id, |state| *state);
                let (_track, thumb) = geometry(view.bounds(), &state);
                let point = sender.locationInView(Some(&*view));
                let coordinate = if state.horizontal { point.x } else { point.y };
                let (thumb_start, thumb_end) = if state.horizontal {
                    (thumb.origin.x, thumb.origin.x + thumb.size.width)
                } else {
                    (thumb.origin.y, thumb.origin.y + thumb.size.height)
                };
                let value = if coordinate < thumb_start {
                    state.page_value(false)
                } else if coordinate > thumb_end {
                    state.page_value(true)
                } else {
                    return;
                };
                with_state(id, |state| state.value = value);
                view.setNeedsDisplay();
                self.ivars().context.with(|backend| {
                    if backend.is_echoing() {
                        return;
                    }
                    backend.fire_event(id, Event::ValueChanged(value));
                });
            });
        }
    }

    unsafe impl NSObjectProtocol for ScrollBarTarget {}
);

impl ScrollBarTarget {
    fn new(mtm: MainThreadMarker, backend: *mut IosBackend, id: EltId) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ScrollBarTargetIvars {
            context: CallbackContext::new(backend),
            id,
            grabbing: Cell::new(false),
            grab_offset: Cell::new(0.0),
            last_value: Cell::new(None),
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

targets::impl_backend_callback!(ScrollBarTarget);

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    forget(id);
    with_state(id, |_| {});
    let mtm = backend.mtm();
    let view = ScrollBarView::new(mtm, id);
    // The rounded track and thumb leave the corners and rest of the view
    // transparent; keep UIKit from creating an opaque black backing store.
    view.setOpaque(false);
    view.setBackgroundColor(Some(&UIColor::clearColor()));
    view.setContentMode(UIViewContentMode::Redraw);

    let target = ScrollBarTarget::new(mtm, backend as *mut IosBackend, id);
    // SAFETY: `target` is retained by the backend for the widget's lifetime
    // and implements the gesture actions on the main thread.
    let pan = unsafe {
        UIPanGestureRecognizer::initWithTarget_action(
            mtm.alloc::<UIPanGestureRecognizer>(),
            Some(&target),
            Some(sel!(panChanged:)),
        )
    };
    let tap = unsafe {
        UITapGestureRecognizer::initWithTarget_action(
            mtm.alloc::<UITapGestureRecognizer>(),
            Some(&target),
            Some(sel!(trackTapped:)),
        )
    };
    view.addGestureRecognizer(&pan);
    view.addGestureRecognizer(&tap);
    super::register_gesture_recognizer(&pan);
    super::register_gesture_recognizer(&tap);
    backend.retain_target(id, target);

    parent.addSubview(&view);
    Retained::into_super(view)
}

pub(super) fn apply(
    _backend: &mut IosBackend,
    id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    if view.downcast_ref::<ScrollBarView>().is_none() {
        return false;
    }
    match (prop, value) {
        (PropKind::Min, PropValue::Int(v)) => {
            with_state(id, |state| {
                state.min = *v;
                state.max = state.max.max(state.min);
                state.value = state.value.clamp(state.min, state.max);
            });
            view.setNeedsDisplay();
            true
        }
        (PropKind::Max, PropValue::Int(v)) => {
            with_state(id, |state| {
                state.max = (*v).max(state.min);
                state.value = state.value.clamp(state.min, state.max);
            });
            view.setNeedsDisplay();
            true
        }
        (PropKind::PageStep, PropValue::Int(v)) => {
            with_state(id, |state| state.page = (*v).max(0));
            view.setNeedsDisplay();
            true
        }
        (PropKind::Value, PropValue::Int(v)) => {
            with_state(id, |state| {
                state.value = (*v).clamp(state.min, state.max);
            });
            view.setNeedsDisplay();
            true
        }
        (PropKind::Orientation, PropValue::Bool(horizontal)) => {
            with_state(id, |state| state.horizontal = *horizontal);
            view.setNeedsDisplay();
            true
        }
        (PropKind::FgColor, PropValue::Color(color)) => {
            let fg = (*color != Color::Inherit).then_some(*color);
            with_state(id, |state| state.fg = fg);
            view.setNeedsDisplay();
            true
        }
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            view.setFrame(support::ui_rect(*rect));
            view.setNeedsDisplay();
            true
        }
        _ => false,
    }
}

pub(super) fn query(
    _backend: &IosBackend,
    id: EltId,
    _view: &UIView,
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
