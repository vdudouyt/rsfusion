//! `<Splitter>` — a custom `UIView` container with divider-drag panes.
//!
//! UIKit has no `NSSplitView`, so this view owns its logical child panes the
//! same way the AppKit port's `NSSplitView` does. The backend calls [`adopt`]
//! for every child whose logical parent is a splitter; the pane's `UIView` is
//! reparented into this container and its window-absolute `Geometry` is
//! consumed by [`layout_pane`] instead of being written as a frame.
//!
//! Pane sizes are represented as relative shares derived from the first
//! complete set of layout rectangles. A pan gesture on the divider hit zone
//! updates the shares directly, hiding a pane with `Visible = false` gives its
//! space to the remaining panes while keeping its share, and resizing scales
//! the shares until the user drags. Dividers are drawn as thin system-colored
//! separators. No rsfusion event is emitted for a drag, matching AppKit.
//!
//! The state mirrors the AppKit splitter semantics while dropping AppKit's
//! bottom-left frame flipping: UIKit frames are already top-left point
//! rectangles.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use super::super::targets::{self, CallbackContext};
use super::super::{support, IosBackend};
use crate::tree::EltId;
use crate::types::{PropKind, PropValue, QueryKind, Rect};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSObject, NSObjectProtocol};
use objc2_ui_kit::{
    UIBezierPath, UIColor, UIGestureRecognizer, UIGestureRecognizerDelegate,
    UIGestureRecognizerState, UIPanGestureRecognizer, UIView,
};

/// The smallest slice of a split a divider may leave for a pane, in points.
const MIN_PANE: f64 = 8.0;
/// Width of the drawn separator between two panes.
const DIVIDER_THICKNESS: f64 = 1.0;
/// Extra touch slop on either side of a divider, in points.
const DIVIDER_HIT_SLOP: f64 = 8.0;
/// A difference below half a point is not a drag.
const POSITION_EPSILON: f64 = 0.5;

/// The drawing surface of one splitter, and the view its panes live in.
struct SplitterViewIvars {
    id: EltId,
}

define_class!(
    /// A native container view: owns pane subviews and draws the dividers.
    // SAFETY: `UIView` is main-thread-only, the class has no `Drop`, and the
    // splitter bookkeeping lives in the thread-local side table.
    #[unsafe(super(UIView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = SplitterViewIvars]
    struct SplitterView;

    impl SplitterView {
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
                let Some((vertical, applied, axis)) = SUPPORT.with(|support| {
                    let support = support.borrow();
                    let state = support.splitters.get(&id)?;
                    Some((state.vertical, state.applied.clone(), state.axis))
                }) else {
                    return;
                };
                if axis <= 0.0 || applied.is_empty() {
                    return;
                }
                let bounds = self.bounds();
                let width = bounds.size.width;
                let height = bounds.size.height;
                if width <= 0.0 || height <= 0.0 {
                    return;
                }
                UIColor::separatorColor().setFill();
                for position in applied {
                    let rect = if vertical {
                        CGRect::new(
                            CGPoint::new(position, bounds.origin.y),
                            CGSize::new(DIVIDER_THICKNESS, height),
                        )
                    } else {
                        CGRect::new(
                            CGPoint::new(bounds.origin.x, position),
                            CGSize::new(width, DIVIDER_THICKNESS),
                        )
                    };
                    UIBezierPath::bezierPathWithRect(rect).fill();
                }
            });
        }
    }

    unsafe impl NSObjectProtocol for SplitterView {}
);

impl SplitterView {
    fn new(mtm: MainThreadMarker, id: EltId) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(SplitterViewIvars { id });
        unsafe {
            msg_send![
                super(this),
                initWithFrame: CGRect::new(CGPoint::ZERO, CGSize::ZERO)
            ]
        }
    }
}

/// One splitter's panes, shares and last laid-out divider positions.
#[derive(Default)]
struct SplitterState {
    /// Pane element ids in creation/layout order.
    panes: Vec<EltId>,
    /// Last window-absolute rectangle each pane was given by the layout.
    rects: HashMap<EltId, Rect>,
    /// Whether layout rectangles have been turned into shares yet.
    positioned: bool,
    /// Set once the user drags a divider.
    dragged: bool,
    /// Relative share of each pane, kept for hidden panes too.
    weights: HashMap<EltId, f64>,
    /// Panes currently hidden with `Visible = false`.
    hidden: HashSet<EltId>,
    /// Last written divider positions in splitter coordinates.
    applied: Vec<f64>,
    /// Splitter axis length `applied` was computed for.
    axis: f64,
    /// `true` for `horizontal = true` panes side by side (vertical dividers).
    vertical: bool,
    /// Last layout rectangle of the splitter itself.
    layout_rect: Option<Rect>,
}

#[derive(Default)]
struct SplitSupport {
    splitters: HashMap<EltId, SplitterState>,
    /// Reverse lookup: pane -> owning splitter.
    pane_parent: HashMap<EltId, EltId>,
}

thread_local! {
    static SUPPORT: RefCell<SplitSupport> = RefCell::new(SplitSupport::default());
}

pub(super) fn clear() {
    SUPPORT.with(|support| {
        let mut support = support.borrow_mut();
        support.splitters.clear();
        support.pane_parent.clear();
    });
}

pub(super) fn create(backend: &mut IosBackend, id: EltId, parent: &UIView) -> Retained<UIView> {
    SUPPORT.with(|support| {
        let mut support = support.borrow_mut();
        support
            .pane_parent
            .retain(|&pane, &mut splitter| pane != id && splitter != id);
        support.splitters.insert(id, SplitterState::default());
    });

    let mtm = backend.mtm();
    let view = SplitterView::new(mtm, id);
    // Dividers are only a few points wide; the rest of the splitter must let
    // the window/theme background show through instead of an opaque black
    // backing store.
    view.setOpaque(false);
    view.setBackgroundColor(Some(&UIColor::clearColor()));
    view.setClipsToBounds(true);
    view.setAutoresizesSubviews(false);

    let target = SplitterTarget::new(mtm, backend as *mut IosBackend, id);
    // SAFETY: `target` is retained by the backend for the widget's lifetime
    // and implements the gesture action and delegate protocol on the main
    // thread; `UIPanGestureRecognizer` does not retain its target/delegate.
    let pan = unsafe {
        UIPanGestureRecognizer::initWithTarget_action(
            mtm.alloc::<UIPanGestureRecognizer>(),
            Some(&target),
            Some(sel!(panChanged:)),
        )
    };
    pan.setMinimumNumberOfTouches(1);
    pan.setMaximumNumberOfTouches(1);
    // `target` implements `UIGestureRecognizerDelegate` on the main thread
    // and is retained by the backend.
    pan.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    view.addGestureRecognizer(&pan);
    super::register_gesture_recognizer(&pan);
    backend.retain_target(id, target);

    parent.addSubview(&view);
    Retained::into_super(view)
}

/// Move a freshly created logical child of `splitter` into the splitter view.
pub(super) fn adopt(backend: &mut IosBackend, splitter: EltId, child: EltId) {
    if SUPPORT.with(|support| support.borrow().pane_parent.contains_key(&child)) {
        return;
    }
    let Some(splitter_view) = backend.widgets.get(&splitter).cloned() else {
        return;
    };
    let Some(child_view) = backend.widgets.get(&child).cloned() else {
        return;
    };
    let Some(split_view) = splitter_view.downcast_ref::<SplitterView>() else {
        return;
    };

    let positioned = SUPPORT.with(|support| {
        let mut support = support.borrow_mut();
        let Some(state) = support.splitters.get_mut(&splitter) else {
            return false;
        };
        let weight = mean_weight(state).unwrap_or(1.0);
        state.panes.push(child);
        state.rects.remove(&child);
        state.hidden.remove(&child);
        state.weights.insert(child, weight);
        let positioned = state.positioned;
        support.pane_parent.insert(child, splitter);
        positioned
    });

    child_view.removeFromSuperview();
    // A pane's content must stay inside its pane rectangle: labels wrap or
    // truncate within the pane width and never paint across the divider.
    child_view.setClipsToBounds(true);
    split_view.addSubview(&child_view);
    child_view.setHidden(!backend.widget_effectively_visible(child));
    if positioned {
        reapply(backend, splitter, split_view, false);
    }
}

/// Drop splitter bookkeeping for a destroyed node; remaining panes refill the
/// gap left by a destroyed pane.
pub(super) fn forget(backend: &IosBackend, id: EltId) {
    let parent = SUPPORT.with(|support| {
        let mut support = support.borrow_mut();
        let parent = support.pane_parent.remove(&id);
        if let Some(splitter) = parent {
            if let Some(state) = support.splitters.get_mut(&splitter) {
                state.panes.retain(|&pane| pane != id);
                state.rects.remove(&id);
                state.weights.remove(&id);
                state.hidden.remove(&id);
            }
        }
        if let Some(state) = support.splitters.remove(&id) {
            for pane in state.panes {
                support.pane_parent.remove(&pane);
            }
        }
        parent
    });

    if let Some(splitter) = parent {
        if let Some(view) = backend.widgets.get(&splitter) {
            if let Some(split_view) = view.downcast_ref::<SplitterView>() {
                if let Some(pane_view) = backend.widgets.get(&id) {
                    pane_view.removeFromSuperview();
                }
                reapply(backend, splitter, split_view, false);
            }
        }
    }
}

/// Hide or show `pane` and let the rest of the split take or give back its
/// space; the pane's share stays in the side table.
pub(super) fn set_pane_visible(backend: &IosBackend, pane: EltId, visible: bool) -> bool {
    let Some(splitter) = SUPPORT.with(|support| support.borrow().pane_parent.get(&pane).copied())
    else {
        return false;
    };
    let Some(splitter_view) = backend.widgets.get(&splitter) else {
        return false;
    };
    let Some(split_view) = splitter_view.downcast_ref::<SplitterView>() else {
        return false;
    };
    let Some(pane_view) = backend.widgets.get(&pane) else {
        return false;
    };

    let found = SUPPORT.with(|support| {
        let mut support = support.borrow_mut();
        let Some(state) = support.splitters.get_mut(&splitter) else {
            return false;
        };
        if !state.panes.iter().any(|&other| other == pane) {
            return false;
        }
        if visible {
            state.hidden.remove(&pane);
            if !state.weights.contains_key(&pane) {
                let weight = mean_weight(state).unwrap_or(1.0);
                state.weights.insert(pane, weight);
            }
        } else {
            state.hidden.insert(pane);
        }
        true
    });
    if !found {
        return true;
    }

    pane_view.setHidden(!visible);
    reapply(backend, splitter, split_view, false);
    true
}

/// Re-apply pending splits after geometry changes, including nested splitters
/// whose own layout rectangles arrived before the outer splitter gave them a
/// usable frame.
pub(super) fn refresh_frames(backend: &IosBackend) {
    let pending: Vec<(EltId, Retained<UIView>)> = SUPPORT.with(|support| {
        let support = support.borrow();
        support
            .splitters
            .iter()
            .filter_map(|(&id, state)| {
                let view = backend.widgets.get(&id)?.clone();
                let split_view = view.downcast_ref::<SplitterView>()?;
                let axis = axis_length(split_view, state.vertical);
                if axis <= 0.0 {
                    return None;
                }
                if state.positioned && (state.axis - axis).abs() < POSITION_EPSILON {
                    return None;
                }
                Some((id, view))
            })
            .collect()
    });

    for (id, view) in pending {
        if let Some(split_view) = view.downcast_ref::<SplitterView>() {
            reapply(backend, id, split_view, false);
        }
    }
}

/// Consume the `Geometry` of a splitter's pane.
pub(super) fn layout_pane(backend: &IosBackend, id: EltId, rect: Rect) -> bool {
    let Some(splitter) = SUPPORT.with(|support| support.borrow().pane_parent.get(&id).copied())
    else {
        return false;
    };
    let Some(splitter_view) = backend.widgets.get(&splitter).cloned() else {
        return false;
    };
    let Some(split_view) = splitter_view.downcast_ref::<SplitterView>() else {
        return false;
    };

    SUPPORT.with(|support| {
        let mut support = support.borrow_mut();
        if let Some(state) = support.splitters.get_mut(&splitter) {
            state.rects.insert(id, rect);
            if !state.dragged && state.positioned && layout_rects_match_axis(state, split_view) {
                derive_weights_from_rects(state);
            }
        }
    });
    reapply(backend, splitter, split_view, true);
    true
}

pub(super) fn apply(
    backend: &mut IosBackend,
    id: EltId,
    view: &UIView,
    prop: PropKind,
    value: &PropValue,
) -> bool {
    let Some(split_view) = view.downcast_ref::<SplitterView>() else {
        return false;
    };

    match (prop, value) {
        (PropKind::Orientation, PropValue::Bool(horizontal)) => {
            SUPPORT.with(|support| {
                if let Some(state) = support.borrow_mut().splitters.get_mut(&id) {
                    state.vertical = *horizontal;
                    state.positioned = false;
                    state.dragged = false;
                    state.applied.clear();
                }
            });
            reapply(backend, id, split_view, false);
            true
        }
        (PropKind::Geometry, PropValue::Rect(rect)) => {
            reapply(backend, id, split_view, true);
            split_view.setFrame(support::ui_rect(*rect));
            SUPPORT.with(|support| {
                if let Some(state) = support.borrow_mut().splitters.get_mut(&id) {
                    state.layout_rect = Some(*rect);
                }
            });
            reapply(backend, id, split_view, false);
            true
        }
        _ => false,
    }
}

pub(super) fn query(
    _backend: &IosBackend,
    _id: EltId,
    _view: &UIView,
    _what: QueryKind,
) -> Option<(i32, i32)> {
    None
}

struct Plan {
    panes: Vec<EltId>,
    widths: Vec<f64>,
    vertical: bool,
}

fn reapply(backend: &IosBackend, id: EltId, split_view: &SplitterView, allow_capture: bool) {
    let plan = SUPPORT.with(|support| {
        let mut support = support.borrow_mut();
        let state = support.splitters.get_mut(&id)?;
        let visible = visible_panes(state);
        if visible.is_empty() {
            return None;
        }
        if visible.len() == 1 {
            state.applied.clear();
            return Some(Plan {
                panes: visible,
                widths: vec![axis_length(split_view, state.vertical)],
                vertical: state.vertical,
            });
        }
        let widths = plan_widths(backend, state, split_view, allow_capture)?;
        let vertical = state.vertical;
        Some(Plan {
            panes: visible,
            widths,
            vertical,
        })
    });

    let Some(plan) = plan else {
        return;
    };
    apply_frames(
        backend,
        split_view,
        &plan.panes,
        &plan.widths,
        plan.vertical,
    );

    let (actual, axis) = SUPPORT.with(|support| {
        let mut support = support.borrow_mut();
        let Some(state) = support.splitters.get_mut(&id) else {
            return (Vec::new(), 0.0);
        };
        let axis = axis_length(split_view, state.vertical);
        (read_positions(backend, state, split_view), axis)
    });
    SUPPORT.with(|support| {
        if let Some(state) = support.borrow_mut().splitters.get_mut(&id) {
            state.applied = actual;
            state.axis = axis;
        }
    });
    split_view.setNeedsDisplay();
}

fn apply_frames(
    backend: &IosBackend,
    split_view: &SplitterView,
    panes: &[EltId],
    widths: &[f64],
    vertical: bool,
) {
    let bounds = split_view.bounds();
    let cross = if vertical {
        bounds.size.height
    } else {
        bounds.size.width
    };
    let mut cursor = if vertical {
        bounds.origin.x
    } else {
        bounds.origin.y
    };
    for (index, (pane, width)) in panes.iter().zip(widths).enumerate() {
        if index > 0 {
            cursor += DIVIDER_THICKNESS;
        }
        if let Some(view) = backend.widgets.get(pane) {
            if let Some(nested) = view.downcast_ref::<SplitterView>() {
                reapply(backend, *pane, nested, true);
            }
            let origin = if vertical {
                CGPoint::new(cursor, bounds.origin.y)
            } else {
                CGPoint::new(bounds.origin.x, cursor)
            };
            let size = if vertical {
                CGSize::new(*width, cross)
            } else {
                CGSize::new(cross, *width)
            };
            super::set_widget_frame(backend, *pane, view, CGRect::new(origin, size));
            if let Some(nested) = view.downcast_ref::<SplitterView>() {
                reapply(backend, *pane, nested, false);
            }
        }
        cursor += width;
    }
}

fn plan_widths(
    backend: &IosBackend,
    state: &mut SplitterState,
    split_view: &SplitterView,
    allow_capture: bool,
) -> Option<Vec<f64>> {
    let axis = axis_length(split_view, state.vertical);
    if axis <= 0.0 {
        return None;
    }
    let visible = visible_panes(state);
    if visible.len() < 2 {
        return None;
    }

    if !state.positioned {
        if !visible.iter().all(|pane| state.rects.contains_key(pane)) {
            return None;
        }
        derive_weights_from_rects(state);
        state.positioned = true;
        state.applied.clear();
    } else if allow_capture && (axis - state.axis).abs() < POSITION_EPSILON {
        let current = read_positions(backend, state, split_view);
        if !positions_equal(&current, &state.applied) {
            capture_weights(backend, state, split_view);
        }
    }

    let available = (axis - DIVIDER_THICKNESS * (visible.len() - 1) as f64).max(0.0);
    let total: f64 = visible.iter().map(|pane| weight_of(state, *pane)).sum();
    Some(
        visible
            .iter()
            .map(|pane| weight_of(state, *pane) / total * available)
            .collect(),
    )
}

fn capture_weights(backend: &IosBackend, state: &mut SplitterState, split_view: &SplitterView) {
    state.dragged = true;
    let vertical = state.vertical;
    for pane in visible_panes(state) {
        let Some(view) = backend.widgets.get(&pane) else {
            continue;
        };
        let frame = view.frame();
        let extent = if vertical {
            frame.size.width
        } else {
            frame.size.height
        };
        if extent > 0.0 {
            state.weights.insert(pane, extent);
        }
    }
    let _ = split_view;
}

fn layout_rects_match_axis(state: &SplitterState, split_view: &SplitterView) -> bool {
    let visible = visible_panes(state);
    if visible.len() < 2 {
        return false;
    }
    let vertical = state.vertical;
    let mut start = f64::INFINITY;
    let mut end = f64::NEG_INFINITY;
    for pane in visible {
        let Some(rect) = state.rects.get(&pane) else {
            return false;
        };
        let (a, b) = if vertical {
            (rect.x as f64, (rect.x + rect.width) as f64)
        } else {
            (rect.y as f64, (rect.y + rect.height) as f64)
        };
        start = start.min(a);
        end = end.max(b);
    }
    ((end - start) - axis_length(split_view, vertical)).abs() <= 1.0
}

fn derive_weights_from_rects(state: &mut SplitterState) {
    let vertical = state.vertical;
    for pane in visible_panes(state) {
        let Some(rect) = state.rects.get(&pane).copied() else {
            continue;
        };
        let extent = if vertical { rect.width } else { rect.height } as f64;
        if extent > 0.0 {
            state.weights.insert(pane, extent);
        }
    }
}

fn visible_panes(state: &SplitterState) -> Vec<EltId> {
    state
        .panes
        .iter()
        .copied()
        .filter(|pane| !state.hidden.contains(pane))
        .collect()
}

fn mean_weight(state: &SplitterState) -> Option<f64> {
    if state.weights.is_empty() {
        return None;
    }
    let sum: f64 = state.weights.values().sum();
    Some(sum / state.weights.len() as f64)
}

fn weight_of(state: &SplitterState, pane: EltId) -> f64 {
    state.weights.get(&pane).copied().unwrap_or(1.0).max(0.1)
}

fn axis_length(split_view: &SplitterView, vertical: bool) -> f64 {
    let frame = split_view.frame();
    if vertical {
        frame.size.width
    } else {
        frame.size.height
    }
}

fn read_positions(
    backend: &IosBackend,
    state: &SplitterState,
    _split_view: &SplitterView,
) -> Vec<f64> {
    let vertical = state.vertical;
    let mut visible = visible_panes(state);
    visible.pop();
    visible
        .iter()
        .filter_map(|pane| {
            let frame = backend.widgets.get(pane)?.frame();
            Some(if vertical {
                frame.origin.x + frame.size.width
            } else {
                frame.origin.y + frame.size.height
            })
        })
        .collect()
}

fn positions_equal(left: &[f64], right: &[f64]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(left, right)| (left - right).abs() < POSITION_EPSILON)
}

/// Find the divider nearest `point` if it is inside its touch slop.
fn divider_at(id: EltId, point: CGPoint) -> Option<usize> {
    SUPPORT.with(|support| {
        let support = support.borrow();
        let state = support.splitters.get(&id)?;
        if state.applied.is_empty() {
            return None;
        }
        let coordinate = if state.vertical { point.x } else { point.y };
        state
            .applied
            .iter()
            .enumerate()
            .filter_map(|(index, &position)| {
                let start = position - DIVIDER_HIT_SLOP;
                let end = position + DIVIDER_THICKNESS + DIVIDER_HIT_SLOP;
                if coordinate >= start && coordinate <= end {
                    let center = position + DIVIDER_THICKNESS / 2.0;
                    Some((index, (coordinate - center).abs()))
                } else {
                    None
                }
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(index, _)| index)
    })
}

fn current_visible_widths(
    backend: &IosBackend,
    id: EltId,
    split_view: &SplitterView,
) -> Option<(Vec<EltId>, Vec<f64>)> {
    let (vertical, panes, weights) = SUPPORT.with(|support| {
        let support = support.borrow();
        let state = support.splitters.get(&id)?;
        let panes = visible_panes(state);
        if panes.len() < 2 {
            return None;
        }
        let weights = panes
            .iter()
            .map(|pane| weight_of(state, *pane))
            .collect::<Vec<_>>();
        Some((state.vertical, panes, weights))
    })?;
    let axis = axis_length(split_view, vertical);
    let available = (axis - DIVIDER_THICKNESS * (panes.len() - 1) as f64).max(0.0);
    let total: f64 = weights.iter().sum();
    let mut widths = Vec::with_capacity(panes.len());
    for (index, pane) in panes.iter().enumerate() {
        let mut width = 0.0;
        if let Some(view) = backend.widgets.get(pane) {
            let frame = view.frame();
            width = if vertical {
                frame.size.width
            } else {
                frame.size.height
            };
        }
        if width <= 0.0 {
            width = if total > 0.0 {
                weights[index] / total * available
            } else {
                0.0
            };
        }
        widths.push(width);
    }
    Some((panes, widths))
}

fn drag_divider(
    backend: &IosBackend,
    id: EltId,
    split_view: &SplitterView,
    divider: usize,
    initial_panes: &[EltId],
    initial_widths: &[f64],
    delta: f64,
) {
    if divider + 1 >= initial_widths.len() || initial_panes.len() != initial_widths.len() {
        return;
    }
    let left = initial_widths[divider];
    let right = initial_widths[divider + 1];
    let pair = left + right;
    if pair <= 2.0 * MIN_PANE {
        return;
    }
    let new_left = (left + delta).clamp(MIN_PANE, pair - MIN_PANE);
    let new_right = pair - new_left;
    let mut widths = initial_widths.to_vec();
    widths[divider] = new_left;
    widths[divider + 1] = new_right;

    let vertical = SUPPORT.with(|support| {
        let mut support = support.borrow_mut();
        let Some(state) = support.splitters.get_mut(&id) else {
            return None;
        };
        if visible_panes(state) != initial_panes {
            return None;
        }
        for (pane, width) in initial_panes.iter().zip(widths.iter()) {
            if *width > 0.0 {
                state.weights.insert(*pane, *width);
            }
        }
        state.positioned = true;
        state.dragged = true;
        Some(state.vertical)
    });
    if vertical.is_some() {
        reapply(backend, id, split_view, false);
    }
}

struct SplitterTargetIvars {
    context: CallbackContext,
    id: EltId,
    active: Cell<Option<usize>>,
    initial_panes: RefCell<Vec<EltId>>,
    initial_widths: RefCell<Vec<f64>>,
}

define_class!(
    /// Pan gesture target and delegate for dragging the splitter's dividers.
    // SAFETY: NSObject has no subclassing requirements, the class has no
    // `Drop`, and UIKit drives gesture recognizers on the main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = SplitterTargetIvars]
    struct SplitterTarget;

    impl SplitterTarget {
        #[unsafe(method(panChanged:))]
        fn pan_changed(&self, sender: &UIPanGestureRecognizer) {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback(|| {
                let id = self.ivars().id;
                let Some(view) = sender.view() else {
                    return;
                };
                let Some(split_view) = view.downcast_ref::<SplitterView>() else {
                    return;
                };
                let gesture_state = sender.state();
                if gesture_state == UIGestureRecognizerState::Began {
                    let point = sender.locationInView(Some(&*view));
                    let divider = divider_at(id, point);
                    self.ivars().active.set(divider);
                    if divider.is_some() {
                        let data = self.ivars().context.with(|backend| {
                            current_visible_widths(backend, id, split_view)
                        });
                        if let Some((panes, widths)) = data.flatten() {
                            *self.ivars().initial_panes.borrow_mut() = panes;
                            *self.ivars().initial_widths.borrow_mut() = widths;
                        } else {
                            self.ivars().active.set(None);
                        }
                    }
                    return;
                }
                if gesture_state == UIGestureRecognizerState::Changed {
                    let Some(divider) = self.ivars().active.get() else {
                        return;
                    };
                    let translation = sender.translationInView(Some(&*view));
                    let vertical = SUPPORT.with(|support| {
                        support
                            .borrow()
                            .splitters
                            .get(&id)
                            .map(|state| state.vertical)
                            .unwrap_or(false)
                    });
                    let delta = if vertical { translation.x } else { translation.y };
                    let panes = self.ivars().initial_panes.borrow().clone();
                    let widths = self.ivars().initial_widths.borrow().clone();
                    self.ivars().context.with(|backend| {
                        drag_divider(backend, id, split_view, divider, &panes, &widths, delta);
                    });
                    return;
                }
                if gesture_state == UIGestureRecognizerState::Ended
                    || gesture_state == UIGestureRecognizerState::Cancelled
                    || gesture_state == UIGestureRecognizerState::Failed
                {
                    self.ivars().active.set(None);
                    self.ivars().initial_panes.borrow_mut().clear();
                    self.ivars().initial_widths.borrow_mut().clear();
                }
            });
        }
    }

    unsafe impl UIGestureRecognizerDelegate for SplitterTarget {
        #[unsafe(method(gestureRecognizerShouldBegin:))]
        fn should_begin(&self, recognizer: &UIGestureRecognizer) -> bool {
            let _retained_self = support::retain_receiver(self);
            support::guard_callback_value(|| false, || {
                let id = self.ivars().id;
                let Some(view) = recognizer.view() else {
                    return false;
                };
                let Some(_) = view.downcast_ref::<SplitterView>() else {
                    return false;
                };
                let point = recognizer.locationInView(Some(&*view));
                divider_at(id, point).is_some()
            })
        }
    }

    unsafe impl NSObjectProtocol for SplitterTarget {}
);

impl SplitterTarget {
    fn new(mtm: MainThreadMarker, backend: *mut IosBackend, id: EltId) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(SplitterTargetIvars {
            context: CallbackContext::new(backend),
            id,
            active: Cell::new(None),
            initial_panes: RefCell::new(Vec::new()),
            initial_widths: RefCell::new(Vec::new()),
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

targets::impl_backend_callback!(SplitterTarget);
